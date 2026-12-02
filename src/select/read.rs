//! The order in which SQLite 3.46.1 reads the rows of a table with an index, in a `SELECT`
//! with no `ORDER BY`. SQL does not promise an order there. The engine reads the rows in the
//! order of SQLite in the forms where the measurements give one rule, also with no `LIMIT`, so
//! a `LIMIT` cuts the rows of SQLite. In each other form a table with an index is read in the
//! order of its inserts, and a cut between two rows is the error of the module `limit`.
//! `EXPLAIN QUERY PLAN` of SQLite names the index of each form.
//! Measurements: `docs/sqlite-measurements.md`, section `mod read`.

use super::tables::{Table, Type};
use super::tree::{After, Expr, Id, Start, Tree};
use super::value::{Cell, Num, order};
use crate::Error;
use crate::lexer::Token;

/// The most elements of an `IN` list in a rule here: the longest list of the row measurements
/// of a rule, file `.yt/m3.sql`. SQLite picks another index for a longer one in some forms.
const MAX_LIST: usize = 8;

/// How the engine reads the rows of the tables of a `SELECT`, when that is the order of SQLite.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Reads {
    /// Each table in its own order: the order of its `INTEGER PRIMARY KEY`, or of its inserts.
    /// The first table of the `FROM` is the outer loop. Section `same_order`.
    Own,
    /// The one table in the order of its index on this column: NULL first, then the numbers,
    /// and two rows with equal values in the order of the key.
    Index(usize),
}

/// One term of a `WHERE` on one column, as SQLite's planner can use it.
#[derive(Clone, Copy)]
enum Kind {
    /// `column = literal`.
    Equal,
    /// `column IN (literal, ...)`, with the number of elements of the list.
    In(usize),
    /// `column > literal` or `column >= literal`.
    Lower,
    /// `column < literal` or `column <= literal`.
    Upper,
    /// `column BETWEEN literal AND literal`.
    Between,
    /// `column IS NULL`.
    Null,
    /// `column IS NOT NULL`.
    NotNull,
}

/// The terms of a `WHERE` on one column.
#[derive(Default)]
struct Terms {
    equal: usize,
    lists: Vec<usize>,
    lower: usize,
    upper: usize,
}

/// What the terms of one column give SQLite: no term, one `=`, one `IN` list with its number
/// of elements, or a range with one or two ends.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Nothing,
    Equal,
    In(usize),
    Range(usize),
}

impl Terms {
    /// Adds a term. `IS NULL` is an `=` for SQLite, and `IS NOT NULL` the lower end `> NULL`.
    fn add(&mut self, kind: Kind) {
        match kind {
            Kind::Equal | Kind::Null => self.equal += 1,
            Kind::In(elements) => self.lists.push(elements),
            Kind::Lower | Kind::NotNull => self.lower += 1,
            Kind::Upper => self.upper += 1,
            Kind::Between => {
                self.lower += 1;
                self.upper += 1;
            }
        }
    }

    /// The use of the terms, or `None` for a mix that no measurement has, such as two lower
    /// ends, or an `=` next to a range.
    fn usage(&self) -> Option<Use> {
        match (self.equal, self.lists.as_slice(), self.lower, self.upper) {
            (0, [], 0, 0) => Some(Use::Nothing),
            (1, [], 0, 0) => Some(Use::Equal),
            (0, [elements], 0, 0) => Some(Use::In(*elements)),
            (0, [], lower, upper) if lower <= 1 && upper <= 1 => Some(Use::Range(lower + upper)),
            _ => None,
        }
    }
}

/// How SQLite 3.46.1 reads the one table of a `SELECT` with no `GROUP BY`, no aggregate
/// function, no `DISTINCT` and no `ORDER BY`, when the table has an index. `None` for each
/// form that the measurements do not have: the table has two columns, `INTEGER PRIMARY KEY`
/// and an `INTEGER` column with one index that is not `UNIQUE` and has no `DESC`, and the
/// `WHERE` is the `AND` of terms of `term` with a number literal. The rule is `rule`.
/// Measurements: `docs/sqlite-measurements.md`, section `mod read`.
pub(super) fn index_read(table: &Table, tree: &Tree<'_>, filter: Option<Id>) -> Option<Reads> {
    let key = table.primary_key?;
    let [index] = table.indexes.as_slice() else {
        return None;
    };
    let &[column] = index.columns() else {
        return None;
    };
    let measured = table.columns.len() == 2
        && column != key
        && !index.is_unique()
        && !table.descending
        && table.types.get(column) == Some(&Type::Integer);
    if !measured {
        return None;
    }
    let (mut on_key, mut on_index) = (Terms::default(), Terms::default());
    let mut todo: Vec<Id> = filter.into_iter().collect();
    while let Some(id) = todo.pop() {
        if let Expr::After {
            left,
            rest: After::And(right),
        } = tree.get(id)
        {
            todo.extend([*right, *left]);
            continue;
        }
        match term(tree, id)? {
            (at, Kind::Null | Kind::NotNull) if at == key => return None,
            (at, kind) if at == key => on_key.add(kind),
            (at, kind) if at == column => on_index.add(kind),
            _ => return None,
        }
    }
    match rule(on_key.usage()?, on_index.usage()?)? {
        Side::Key => Some(Reads::Own),
        Side::Index => Some(Reads::Index(column)),
    }
}

/// The two orders in which SQLite reads such a table.
enum Side {
    /// The order of the key: a scan of the table, a search on the key, or a search on the
    /// index that gives one value of the column.
    Key,
    /// The order of the index.
    Index,
}

/// The order of SQLite 3.46.1 for the terms on the key and on the column of the index. An `=`
/// on one of the two gives the order of the key. A range of the key wins over one of the index
/// with as many ends or fewer, and an `IN` list wins over a range. Of two `IN` lists the key
/// wins when its list is not longer. `None`: a list above `MAX_LIST`, or a longer list on the
/// key. Measurements: `docs/sqlite-measurements.md`, section `mod read`.
fn rule(key: Use, index: Use) -> Option<Side> {
    let short = |elements: usize| elements <= MAX_LIST;
    match (key, index) {
        (_, Use::Nothing | Use::Equal) | (Use::Equal, _) => Some(Side::Key),
        (Use::In(on_key), Use::In(on_index)) if on_key <= on_index && short(on_index) => {
            Some(Side::Key)
        }
        (Use::In(on_key), Use::Range(_)) if short(on_key) => Some(Side::Key),
        (Use::Range(1), Use::Range(1)) | (Use::Range(2), Use::Range(_)) => Some(Side::Key),
        (Use::Nothing, Use::Range(_)) | (Use::Range(1), Use::Range(2)) => Some(Side::Index),
        (Use::Nothing | Use::Range(_), Use::In(on_index)) if short(on_index) => Some(Side::Index),
        _ => None,
    }
}

/// The column and the kind of a term of a `WHERE` that SQLite can use with an index: a
/// comparison of a column and a number literal, in each order, `BETWEEN` and `IN` with number
/// literals, and `IS NULL` and `IS NOT NULL`. `None` for each other term.
fn term(tree: &Tree<'_>, id: Id) -> Option<(usize, Kind)> {
    let Expr::After { left, rest } = tree.get(id) else {
        return None;
    };
    match rest {
        After::Comparison(op, right) => {
            if let Some(column) = column(tree, *left)
                && literal(tree, *right)
            {
                Some((column, compared(*op, false)?))
            } else if let Some(column) = column(tree, *right)
                && literal(tree, *left)
            {
                Some((column, compared(*op, true)?))
            } else {
                None
            }
        }
        After::Between { low, high } if literal(tree, *low) && literal(tree, *high) => {
            Some((column(tree, *left)?, Kind::Between))
        }
        After::In { list } if list.iter().all(|element| literal(tree, *element)) => {
            Some((column(tree, *left)?, Kind::In(list.len())))
        }
        After::IsNull { not } => {
            let kind = if *not { Kind::NotNull } else { Kind::Null };
            Some((column(tree, *left)?, kind))
        }
        _ => None,
    }
}

/// The kind of `column <op> literal`, or of `literal <op> column` with `flipped`.
fn compared(op: Token<'_>, flipped: bool) -> Option<Kind> {
    let (lower, upper) = if flipped {
        (Kind::Upper, Kind::Lower)
    } else {
        (Kind::Lower, Kind::Upper)
    };
    match op {
        Token::Equal => Some(Kind::Equal),
        Token::Greater | Token::GreaterEqual => Some(lower),
        Token::Less | Token::LessEqual => Some(upper),
        _ => None,
    }
}

/// The column of the expression `id` when it is one column of the `FROM`.
fn column(tree: &Tree<'_>, id: Id) -> Option<usize> {
    match tree.get(id) {
        Expr::Start(Start::Column { index, .. }) => Some(*index),
        _ => None,
    }
}

/// True for an integer or a real literal, also with a `-` in front.
fn literal(tree: &Tree<'_>, id: Id) -> bool {
    let number = |id: Id| {
        matches!(
            tree.get(id),
            Expr::Start(Start::Integer(_) | Start::Real(_))
        )
    };
    match tree.get(id) {
        Expr::Start(Start::Minus(operand)) => number(*operand),
        _ => number(id),
    }
}

/// The places of the rows of `table` in the order of its index on `column`: NULL first, then
/// the numbers in their order, and two equal values in the order of the `INTEGER PRIMARY KEY`.
/// `None` when a value of the column is a text: SQLite puts a text after each number, and the
/// engine does not compare two texts. `Plan::index_order` calls it one time for a plan.
/// Measurements: `docs/sqlite-measurements.md`, section `mod read`.
pub(super) fn index_order(table: &Table, column: usize) -> Result<Option<Vec<usize>>, Error> {
    let Some(key) = table.primary_key else {
        return Ok(None);
    };
    let mut entries = Vec::with_capacity(table.rows.len());
    for (place, row) in table.rows.iter().enumerate() {
        let value = match row.get(column) {
            Some(Cell::Null) => None,
            Some(Cell::Int(integer)) => Some(Num::Int(*integer)),
            Some(Cell::Real(real)) => Some(Num::Real(*real)),
            _ => return Ok(None),
        };
        let Some(Cell::Int(id)) = row.get(key) else {
            return Err(Error("a primary key that is no integer".to_string()));
        };
        entries.push((value, *id, place));
    }
    entries.sort_unstable_by(|left, right| {
        let values = match (left.0, right.0) {
            (Some(a), Some(b)) => order(a, b),
            (a, b) => a.is_some().cmp(&b.is_some()),
        };
        values.then(left.1.cmp(&right.1))
    });
    Ok(Some(
        entries.into_iter().map(|(_, _, place)| place).collect(),
    ))
}

#[cfg(test)]
mod tests;
