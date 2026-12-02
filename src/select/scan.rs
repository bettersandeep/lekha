//! The order in which SQLite 3.46.1 reads the rows of each table of a `SELECT`: `Read`.
//!
//! SQL promises no order of the rows with no `ORDER BY`. SQLite reads a table with an `INTEGER
//! PRIMARY KEY` in the order of the key, and its planner can read an index in place of the
//! table: then the rows come in the order of the index. `reads` gives the order where the
//! measurements show one rule, and `Read::Unknown` where they do not: a cut of a `LIMIT` there
//! stays the error of the module `limit`. The engine does not copy the planner of SQLite. It
//! follows the measured forms of one table with one index on one column, and no other.
//! Measurements: `docs/sqlite-measurements.md`, section `mod scan`.

use std::cmp::Ordering;

use super::order::compare_keys;
use super::tables::{Item, Table, Type};
use super::tree::{After, Expr, Id, Start, Tree};
use super::value::Cell;
use crate::Error;
use crate::lexer::Token;

/// The order in which SQLite 3.46.1 reads the rows of one table of a `SELECT`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Read {
    /// The order of the inserts: a table with no `INTEGER PRIMARY KEY` and no index.
    Inserted,
    /// The order of the `INTEGER PRIMARY KEY`.
    Key,
    /// The order of the index on the column `column`: its values, NULL first, or with
    /// `descending` the other way with NULL last, and then the key.
    Index { column: usize, descending: bool },
    /// No measured rule.
    Unknown,
}

impl Read {
    /// True for an order that the measurements show.
    pub(super) fn known(self) -> bool {
        self != Read::Unknown
    }
}

/// The order of each table of `picked`. A table with no index: the order of the inserts or of
/// the key. One table with an `INTEGER PRIMARY KEY` and one index on one column, in a `SELECT`
/// with no `GROUP BY`, no aggregate function, no `DISTINCT` and no `ORDER BY` (`plain`): the
/// rule of `classify`. Each other table: `Read::Unknown`. Two tables or more with a `WHERE`
/// have no rule either: the caller checks it.
/// Measurements: `docs/sqlite-measurements.md`, section `mod scan`.
pub(super) fn reads(
    tree: &Tree<'_>,
    picked: &[&Table],
    filter: Option<Id>,
    items: &[Item],
    plain: bool,
) -> Vec<Read> {
    let alone = picked.len() == 1;
    picked
        .iter()
        .map(|table| match (table.primary_key, table.indexes.len()) {
            (None, 0) => Read::Inserted,
            (Some(_), 0) => Read::Key,
            (Some(key), 1) if alone && plain => classify(tree, table, key, filter, items),
            _ => Read::Unknown,
        })
        .collect()
}

/// The terms of the `WHERE` on one column that SQLite can read an index or the key with.
#[derive(Default)]
struct Bounds {
    /// `= <constant>`, or `IS NULL` on the column of the index.
    equal: bool,
    /// `IN ( <constants> )`.
    list: bool,
    /// `>`, `>=` or the low end of a `BETWEEN`.
    lower: bool,
    /// `<`, `<=` or the high end of a `BETWEEN`.
    upper: bool,
    /// `IS NOT NULL` on the column of the index.
    not_null: bool,
}

impl Bounds {
    fn any(&self) -> bool {
        self.equal || self.list || self.lower || self.upper || self.not_null
    }

    /// The number of ends of a range: 0, 1 or 2.
    fn ends(&self) -> u8 {
        u8::from(self.lower) + u8::from(self.upper)
    }

    /// Only one end of a range, and no other term.
    fn one(&self) -> bool {
        !self.list && !self.not_null && self.ends() == 1
    }

    /// The two ends of a range, and no other term.
    fn two(&self) -> bool {
        !self.list && !self.not_null && self.ends() == 2
    }

    /// Only an `IN`.
    fn only_list(&self) -> bool {
        self.list && !self.not_null && self.ends() == 0
    }

    /// Only an `IS NOT NULL`.
    fn only_not_null(&self) -> bool {
        self.not_null && !self.list && self.ends() == 0
    }
}

/// What one term of the `AND`s of a `WHERE` is for the index and the key.
enum Term {
    /// It names neither the key nor the column of the index.
    Other,
    /// It names one of them in a form that SQLite reads no index with: measured.
    Filter,
    /// It names one of them in a form that SQLite can read an index or the key with.
    Usable { on_key: bool, bound: Bound },
    /// A form that is not measured.
    Unknown,
}

#[derive(Clone, Copy)]
enum Bound {
    Equal,
    List,
    Lower,
    Upper,
    Both,
    NotNull,
}

/// The rule of the measurements for one table with an `INTEGER PRIMARY KEY` at `key` and one
/// index, read with no `ORDER BY`:
/// - an index of more than one column, on the key, on a text column, or whose direction is not
///   known, and a term that is not measured (`term_of`): no rule;
/// - `= <constant>` on the key, or `= <constant>` or `IS NULL` on the column of the index: the
///   rows have one key or one value of the index, so the order of the key;
/// - a term on the column of the index (`<`, `<=`, `>`, `>=`, `BETWEEN`, `IN`) and none on the
///   key: the order of the index; `IS NOT NULL` alone gives it when the index has each column
///   that the statement reads, and the order of the key if not;
/// - a term on the key and none on the column of the index: the order of the key;
/// - terms on both: the combinations of `mixed`;
/// - no such term: the order of the index when it has each column that the statement reads
///   and the table has 3 columns or more, and the order of the key if not.
///
/// Measurements: `docs/sqlite-measurements.md`, section `mod scan`.
fn classify(
    tree: &Tree<'_>,
    table: &Table,
    key: usize,
    filter: Option<Id>,
    items: &[Item],
) -> Read {
    let Some(index) = table.indexes.first() else {
        return Read::Unknown;
    };
    let [Some(descending)] = table.descending.as_slice() else {
        return Read::Unknown;
    };
    let &[column] = index.columns() else {
        return Read::Unknown;
    };
    // SQLite gives an `INTEGER` and a `FLOAT` column the same width when it weighs an index
    // against the table. A text column has a width of its declared type, which this engine
    // does not keep: no rule.
    let numeric = matches!(table.types.get(column), Some(Type::Integer | Type::Float));
    if column == key || !numeric {
        return Read::Unknown;
    }
    let index_order = Read::Index {
        column,
        descending: *descending,
    };
    // The columns that the statement reads: SQLite reads the index alone when it has each one.
    let Some(used) = used_columns(tree, table.columns.len(), filter, items) else {
        return Read::Unknown;
    };
    let covering = used
        .iter()
        .enumerate()
        .all(|(at, used)| !used || at == key || at == column);
    let wide = table.columns.len() >= 3;
    let mut key_terms = Bounds::default();
    let mut index_terms = Bounds::default();
    for term in conjuncts(tree, filter) {
        match term_of(tree, term, key, column) {
            Term::Other | Term::Filter => {}
            Term::Unknown => return Read::Unknown,
            Term::Usable { on_key, bound } => match on_key {
                true => add(&mut key_terms, bound),
                false => add(&mut index_terms, bound),
            },
        }
    }
    let (on_key, on_index) = (key_terms, index_terms);
    if on_key.equal || on_index.equal {
        return Read::Key;
    }
    match (on_key.any(), on_index.any()) {
        (false, false) if covering && wide => index_order,
        (false, false) | (true, false) => Read::Key,
        (false, true) if on_index.list || on_index.ends() > 0 || covering => index_order,
        (false, true) => Read::Key,
        (true, true) => mixed(&on_key, &on_index, covering, wide, index_order),
    }
}

/// Terms on the key and on the column of the index together, with no `=`: the combinations
/// that the measurements show, and no rule for each other one. With a range on each column,
/// SQLite 3.46.1 reads the narrower of the two: the key on a table of 2 columns, and the index
/// that has each column that the statement reads on a table of 3 columns or more.
/// Measurements: `docs/sqlite-measurements.md`, section `mod scan`.
fn mixed(on_key: &Bounds, on_index: &Bounds, covering: bool, wide: bool, index: Read) -> Read {
    let key_one = on_key.one();
    let key_range = key_one || on_key.two() || on_key.only_list();
    // The index: shapes 55, 66, 75 and 78, then 54 and 79, then 74.
    let list = on_index.only_list() && covering;
    let narrow = on_index.one() && covering && wide;
    // The key, on a table of 2 columns: shapes 17, 18, 24, 65, 76, 77 and 80, then 73.
    let one_each = key_range && on_index.one();
    let not_null = key_one && on_index.only_not_null();
    if key_one && (on_index.two() || list || narrow) {
        index
    } else if !wide && (one_each || not_null) {
        Read::Key
    } else {
        Read::Unknown
    }
}

fn add(bounds: &mut Bounds, bound: Bound) {
    match bound {
        Bound::Equal => bounds.equal = true,
        Bound::List => bounds.list = true,
        Bound::Lower => bounds.lower = true,
        Bound::Upper => bounds.upper = true,
        Bound::Both => {
            bounds.lower = true;
            bounds.upper = true;
        }
        Bound::NotNull => bounds.not_null = true,
    }
}

/// The expressions inside `root`, `root` too, with no recursion.
fn nodes(tree: &Tree<'_>, root: Id) -> Vec<Id> {
    let mut todo = vec![root];
    let mut all = Vec::new();
    while let Some(id) = todo.pop() {
        all.push(id);
        tree.parts(id, &mut todo);
    }
    all
}

/// For each column of the table, true when the items or the `WHERE` read it, also in a
/// subquery. `None` for an `IN ( <select> )`: its tree does not list the columns that it reads.
fn used_columns(
    tree: &Tree<'_>,
    width: usize,
    filter: Option<Id>,
    items: &[Item],
) -> Option<Vec<bool>> {
    let mut used = vec![false; width];
    let mut mark = |column: usize| {
        if let Some(entry) = used.get_mut(column) {
            *entry = true;
        }
    };
    let mut roots: Vec<Id> = filter.into_iter().collect();
    for item in items {
        match item {
            Item::Columns(columns) => columns.iter().for_each(|column| mark(*column)),
            Item::Expr(id) => roots.push(*id),
        }
    }
    for root in roots {
        for id in nodes(tree, root) {
            match tree.get(id) {
                Expr::Start(Start::Column { index, .. }) => mark(*index),
                Expr::Start(Start::Subquery { outer, .. }) => {
                    outer.iter().for_each(|column| mark(*column));
                }
                Expr::After {
                    rest: After::InSelect { .. },
                    ..
                } => return None,
                _ => {}
            }
        }
    }
    Some(used)
}

/// The terms of the `AND`s of the `WHERE`.
fn conjuncts(tree: &Tree<'_>, filter: Option<Id>) -> Vec<Id> {
    let mut todo: Vec<Id> = filter.into_iter().collect();
    let mut terms = Vec::new();
    while let Some(id) = todo.pop() {
        match tree.get(id) {
            Expr::After {
                left,
                rest: After::And(right),
            } => todo.extend([*right, *left]),
            _ => terms.push(id),
        }
    }
    terms
}

/// The column of an expression that is only a column.
fn bare(tree: &Tree<'_>, id: Id) -> Option<usize> {
    match tree.get(id) {
        Expr::Start(Start::Column { index, .. }) => Some(*index),
        _ => None,
    }
}

/// True for an expression of numbers and NULL only, with `+`, `-` and arithmetic: SQLite
/// computes it one time and reads an index with it. Each other expression is not measured.
fn constant(tree: &Tree<'_>, id: Id) -> bool {
    nodes(tree, id).into_iter().all(|id| match tree.get(id) {
        Expr::Start(start) => literal(start),
        Expr::After { rest, .. } => matches!(rest, After::Arithmetic(..)),
    })
}

/// A number, NULL, or a `+` or `-` in front of an operand.
fn literal(start: &Start<'_>) -> bool {
    use Start::{Integer, Minus, Null, Plus, Real};
    matches!(start, Integer(_) | Real(_) | Null | Plus(_) | Minus(_))
}

/// True when the expression names the key or the column of the index, also in a subquery.
fn names(tree: &Tree<'_>, id: Id, key: usize, column: usize) -> bool {
    let named = |index: &usize| *index == key || *index == column;
    nodes(tree, id).into_iter().any(|id| match tree.get(id) {
        Expr::Start(Start::Column { index, .. }) => named(index),
        Expr::Start(Start::Subquery { outer, .. }) => outer.iter().any(named),
        Expr::After {
            rest: After::InSelect { .. },
            ..
        } => true,
        _ => false,
    })
}

/// A column of the index or the key with `+` in front, or with arithmetic of a constant after
/// it: SQLite reads no index with it.
fn wrapped(tree: &Tree<'_>, id: Id, key: usize, column: usize) -> bool {
    let named = |id: Id| bare(tree, id).is_some_and(|index| index == key || index == column);
    match tree.get(id) {
        Expr::Start(Start::Plus(operand)) => named(*operand),
        Expr::After {
            left,
            rest: After::Arithmetic(_, right),
        } => named(*left) && constant(tree, *right),
        _ => false,
    }
}

/// The bound of `<column> <op> <constant>`. `<>` reads no index.
fn compared(op: Token<'_>, mirrored: bool) -> Option<Bound> {
    let (lower, upper) = if mirrored {
        (Bound::Upper, Bound::Lower)
    } else {
        (Bound::Lower, Bound::Upper)
    };
    match op {
        Token::Equal => Some(Bound::Equal),
        Token::Greater | Token::GreaterEqual => Some(lower),
        Token::Less | Token::LessEqual => Some(upper),
        _ => None,
    }
}

/// What one term of the `AND`s is: `Term`.
fn term_of(tree: &Tree<'_>, id: Id, key: usize, column: usize) -> Term {
    if !names(tree, id, key, column) {
        return Term::Other;
    }
    let ours = |id: Id| bare(tree, id).filter(|index| *index == key || *index == column);
    let usable = |index: usize, bound: Bound| Term::Usable {
        on_key: index == key,
        bound,
    };
    let Expr::After { left, rest } = tree.get(id) else {
        return Term::Unknown;
    };
    match rest {
        After::Comparison(op, right) => {
            let sides = [(*left, *right, false), (*right, *left, true)];
            for (side, other, mirrored) in sides {
                if let Some(index) = ours(side)
                    && constant(tree, other)
                {
                    return match compared(*op, mirrored) {
                        Some(bound) => usable(index, bound),
                        None if *op == Token::NotEqual => Term::Filter,
                        None => Term::Unknown,
                    };
                }
                if wrapped(tree, side, key, column) && constant(tree, other) {
                    return Term::Filter;
                }
            }
            Term::Unknown
        }
        After::Between { low, high } => match ours(*left) {
            Some(index) if constant(tree, *low) && constant(tree, *high) => {
                usable(index, Bound::Both)
            }
            _ => Term::Unknown,
        },
        After::In { list } => match ours(*left) {
            Some(index) if list.iter().all(|item| constant(tree, *item)) => {
                usable(index, Bound::List)
            }
            _ => Term::Unknown,
        },
        After::IsNull { not } => match ours(*left) {
            Some(index) if index == column && *not => usable(index, Bound::NotNull),
            Some(index) if index == column => usable(index, Bound::Equal),
            _ => Term::Unknown,
        },
        // `NOT BETWEEN` and `NOT IN` with constants read no index.
        After::Not if negated(tree, *left, key, column) => Term::Filter,
        _ => Term::Unknown,
    }
}

/// True for the `BETWEEN` or the `IN` of a `NOT BETWEEN` or a `NOT IN` on the key or the column
/// of the index, with constants.
fn negated(tree: &Tree<'_>, id: Id, key: usize, column: usize) -> bool {
    let Expr::After { left, rest } = tree.get(id) else {
        return false;
    };
    let named = bare(tree, *left).is_some_and(|index| index == key || index == column);
    let constants = match rest {
        After::Between { low, high } => constant(tree, *low) && constant(tree, *high),
        After::In { list } => list.iter().all(|item| constant(tree, *item)),
        _ => false,
    };
    named && constants
}

/// The places of the rows of `table` in the order of its index on `column`: the values, NULL
/// first, or with `descending` the other way with NULL last, and two equal values in the order
/// of the `INTEGER PRIMARY KEY`. The values compare as in an `ORDER BY`: `compare_keys`.
/// Measurements: `docs/sqlite-measurements.md`, section `mod scan`.
pub(super) fn index_order(
    table: &Table,
    column: usize,
    descending: bool,
) -> Result<Vec<usize>, Error> {
    let Some(key) = table.primary_key else {
        return Err(Error("an index order with no primary key".to_string()));
    };
    let mut entries = Vec::with_capacity(table.rows.len());
    for (place, row) in table.rows.iter().enumerate() {
        let (Some(Cell::Int(number)), Some(value)) = (row.get(key), row.get(column)) else {
            return Err(Error("a primary key that is no integer".to_string()));
        };
        if matches!(value, Cell::Text(_)) {
            let error = "a text value in an index is not supported";
            return Err(Error(error.to_string()));
        }
        entries.push((value, *number, place));
    }
    let direction = [descending];
    entries.sort_by(|left, right| {
        let values = (std::slice::from_ref(left.0), std::slice::from_ref(right.0));
        match compare_keys(values.0, values.1, &direction) {
            Ordering::Equal => left.1.cmp(&right.1),
            order => order,
        }
    });
    Ok(entries.into_iter().map(|(_, _, place)| place).collect())
}

#[cfg(test)]
mod tests;
