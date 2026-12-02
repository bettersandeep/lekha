//! The order in which SQLite 3.46.1 reads the rows of one table with an `INTEGER PRIMARY KEY`
//! and one index, for a `SELECT` with no `ORDER BY`, `GROUP BY`, aggregate function and
//! `DISTINCT`. SQL does not promise an order there. SQLite's planner reads the table in the
//! order of the key or the index in its own order, by its costs. This module follows only
//! the forms where each measurement gave one order, and gives `None` for each other form.
//! Which terms of a `WHERE` can use an index is from section 2 of
//! https://www.sqlite.org/optoverview.html. Measurements: `docs/sqlite-measurements.md`,
//! section `mod scan`.

use super::tables::{Item, Table, Type};
use super::tree::{After, Expr, Id, Start, Tree};
use crate::lexer::Token;

/// The order of the rows of one table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Read {
    /// The order of the `INTEGER PRIMARY KEY`.
    Key,
    /// The order of the index on this column: its value with NULL first, and then the key.
    Index(usize),
}

/// What one term of the `WHERE` gives the planner of SQLite.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    /// A term that no index and no key can use.
    Nothing,
    /// The key with a constant: `=`, `<`, `<=`, `>`, `>=`, `BETWEEN` or `IN`.
    Key,
    /// The column of the index with one value: `=`, `IS NULL`, or `IN` with one element.
    Equal,
    /// The column of the index with a range of values: `<`, `<=`, `>`, `>=`, `BETWEEN`, or
    /// `IN` with more than one element.
    Range,
    /// `IS NOT NULL` on the column of the index.
    NotNull,
}

/// The order in which SQLite 3.46.1 reads `table` for a `SELECT` with the `WHERE` `filter`
/// and the result columns `items`, and `None` when the measurements give no one order. The
/// caller checks that the `SELECT` has no `ORDER BY`, `GROUP BY`, aggregate function and
/// `DISTINCT`. The index must be ascending, not unique, and on one column of the type
/// `INTEGER` or `REAL` that is not the key. Measurements: `docs/sqlite-measurements.md`,
/// section `mod scan`.
pub(super) fn read(
    tree: &Tree<'_>,
    table: &Table,
    filter: Option<Id>,
    items: &[Item],
) -> Option<Read> {
    let key = table.primary_key?;
    let [index] = &table.indexes[..] else {
        return None;
    };
    let &[column] = index.columns() else {
        return None;
    };
    let typed = matches!(table.types.get(column), Some(Type::Integer | Type::Float));
    if column == key || index.is_unique() || !table.is_ascending(0) || !typed {
        return None;
    }
    let mut uses = Vec::new();
    if let Some(filter) = filter {
        for term in terms(tree, filter) {
            uses.push(term_use(tree, term, key, column)?);
        }
    }
    let has = |one: Use| uses.contains(&one);
    let index_terms = has(Use::Equal) || has(Use::Range) || has(Use::NotNull);
    if has(Use::Key) {
        // With one value of the column, the order of the index is the order of the key.
        return (!has(Use::Range) && !has(Use::NotNull)).then_some(Read::Key);
    }
    if has(Use::Equal) || has(Use::Range) {
        return Some(Read::Index(column));
    }
    // Here SQLite reads each row: in the table, or in the index when the index has each
    // column that the statement reads and has fewer columns than the table.
    if table.columns.len() == 2 && index_terms {
        return Some(Read::Index(column));
    }
    if table.columns.len() == 2 {
        return Some(Read::Key);
    }
    match covered(tree, filter, items, key, column) {
        Some(false) => Some(Read::Key),
        Some(true) if !index_terms => Some(Read::Index(column)),
        _ => None,
    }
}

/// The terms of a `WHERE`: the operands of its `AND`s, also of an `AND` in parentheses.
fn terms(tree: &Tree<'_>, filter: Id) -> Vec<Id> {
    let mut terms = Vec::new();
    let mut todo = vec![filter];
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

/// What the term `term` gives the planner, with `key` the column of the key and `column` the
/// column of the index. `None` is a term whose use the measurements do not show: an `OR`, a
/// `NOT`, a subquery, or a column of the two next to a value that is not constant.
fn term_use(tree: &Tree<'_>, term: Id, key: usize, column: usize) -> Option<Use> {
    let bare = |id: Id| match tree.get(id) {
        Expr::Start(Start::Column { index, .. }) => Some(*index),
        _ => None,
    };
    // The use of a comparison of the column `of` with a constant.
    let with = |of: usize, op: Token<'_>| match op {
        Token::NotEqual => Use::Nothing,
        _ if of == key => Use::Key,
        _ if of != column => Use::Nothing,
        Token::Equal => Use::Equal,
        _ => Use::Range,
    };
    let Expr::After { left, rest } = tree.get(term) else {
        return untouched(tree, term, key, column);
    };
    match rest {
        After::Comparison(op, right) => match (bare(*left), bare(*right)) {
            (Some(of), None) if constant(tree, *right) => Some(with(of, *op)),
            (None, Some(of)) if constant(tree, *left) => Some(with(of, *op)),
            // `v + 0 > 3`, `abs(v) > 3` and `+v > 3` use no index.
            (None, None) if no_subquery(tree, term) => Some(Use::Nothing),
            _ => None,
        },
        After::Between { low, high } => match bare(*left) {
            Some(of) if constant(tree, *low) && constant(tree, *high) => {
                Some(with(of, Token::Less))
            }
            _ => untouched(tree, term, key, column),
        },
        After::In { list } => {
            let op = if list.len() == 1 {
                Token::Equal
            } else {
                Token::Less
            };
            match bare(*left) {
                Some(of) if list.iter().all(|id| constant(tree, *id)) => Some(with(of, op)),
                _ => untouched(tree, term, key, column),
            }
        }
        After::IsNull { not } => match bare(*left) {
            Some(of) if of == column && *not => Some(Use::NotNull),
            Some(of) if of == column => Some(Use::Equal),
            Some(of) if of != key => Some(Use::Nothing),
            _ => untouched(tree, term, key, column),
        },
        _ => untouched(tree, term, key, column),
    }
}

/// `Use::Nothing` for a term that has no subquery and neither the key nor the column of the
/// index, and `None` for each other term.
fn untouched(tree: &Tree<'_>, term: Id, key: usize, column: usize) -> Option<Use> {
    let mut todo = vec![term];
    while let Some(id) = todo.pop() {
        match tree.get(id) {
            Expr::Start(Start::Column { index, .. }) if *index == key || *index == column => {
                return None;
            }
            Expr::Start(Start::Subquery { .. })
            | Expr::After {
                rest: After::InSelect { .. },
                ..
            } => return None,
            _ => tree.parts(id, &mut todo),
        }
    }
    Some(Use::Nothing)
}

/// True for an expression with no subquery.
fn no_subquery(tree: &Tree<'_>, id: Id) -> bool {
    let mut todo = vec![id];
    while let Some(at) = todo.pop() {
        match tree.get(at) {
            Expr::Start(Start::Subquery { .. })
            | Expr::After {
                rest: After::InSelect { .. },
                ..
            } => return false,
            _ => tree.parts(at, &mut todo),
        }
    }
    true
}

/// True for a constant that the planner can compare with an index: literal numbers and NULL
/// with unary `+` and `-`, arithmetic and `CAST`. Each other expression is false here, also
/// a column of the query around a subquery and a function call.
fn constant(tree: &Tree<'_>, id: Id) -> bool {
    let mut todo = vec![id];
    while let Some(at) = todo.pop() {
        match tree.get(at) {
            Expr::Start(Start::Integer(_) | Start::Real(_) | Start::Null) => {}
            Expr::Start(Start::Plus(_) | Start::Minus(_) | Start::Cast { .. })
            | Expr::After {
                rest: After::Arithmetic(..),
                ..
            } => tree.parts(at, &mut todo),
            _ => return false,
        }
    }
    true
}

/// Whether the index has each column that the result columns and the `WHERE` read: true when
/// they read only the key and `column`, false when they read another column, and `None` with
/// a subquery, which can read a column of this table too.
fn covered(
    tree: &Tree<'_>,
    filter: Option<Id>,
    items: &[Item],
    key: usize,
    column: usize,
) -> Option<bool> {
    let inside = |at: usize| at == key || at == column;
    let mut todo: Vec<Id> = filter.into_iter().collect();
    for item in items {
        match item {
            Item::Columns(columns) if !columns.iter().all(|at| inside(*at)) => {
                return Some(false);
            }
            Item::Columns(_) => {}
            Item::Expr(id) => todo.push(*id),
        }
    }
    let mut subquery = false;
    while let Some(at) = todo.pop() {
        match tree.get(at) {
            Expr::Start(Start::Column { index, .. }) if !inside(*index) => return Some(false),
            Expr::Start(Start::Subquery { .. })
            | Expr::After {
                rest: After::InSelect { .. },
                ..
            } => {
                subquery = true;
                tree.parts(at, &mut todo);
            }
            _ => tree.parts(at, &mut todo),
        }
    }
    (!subquery).then_some(true)
}

#[cfg(test)]
mod tests;
