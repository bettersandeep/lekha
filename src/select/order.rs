//! `ORDER BY <term> {, <term>}` at the end of a `SELECT`.
//!
//! A term is `<n>`, `<n> ASC` or `<n> DESC`, and `<n>` is an integer literal: the number of
//! a result column, from 1. Each other term is an error here: a column name, an alias,
//! another expression, `COLLATE`, `NULLS FIRST` and `NULLS LAST`. So are `LIMIT` and `OFFSET`.
//! SQLite gives a result for them.
//! Section 2.6 of https://www.sqlite.org/lang_select.html has the rules of the sort.
//! Measurements: `docs/sqlite-measurements.md`, section `mod order`.

use std::cmp::Ordering;

use super::value::{Cell, Num, order};
use super::{Error, Parser};
use crate::lexer::Token;

/// One term of an `ORDER BY`: the index of the result column, from 0.
pub(super) struct Term {
    column: usize,
    descending: bool,
}

impl Parser<'_> {
    /// Reads `ORDER BY <n> [ASC | DESC] {, <n> [ASC | DESC]}`, or nothing when the next
    /// token is not `ORDER`. Gives each number as written, and true for `DESC`.
    /// The parser stops after the last term: the caller gives the error for a token there.
    pub(super) fn order_by(&mut self) -> Result<Vec<(i64, bool)>, Error> {
        let mut terms = Vec::new();
        if !self.keyword("ORDER") {
            return Ok(terms);
        }
        if !self.keyword("BY") {
            return Err(self.unexpected());
        }
        loop {
            let Some(Token::Integer(number)) = self.peek() else {
                return Err(match self.peek() {
                    None => self.unexpected(),
                    Some(_) => Error(
                        "an ORDER BY term that is not the number of a result column is not \
                         supported"
                            .to_string(),
                    ),
                });
            };
            self.pos += 1;
            let descending = !self.keyword("ASC") && self.keyword("DESC");
            terms.push((number, descending));
            if self.peek() != Some(Token::Comma) {
                return Ok(terms);
            }
            self.pos += 1;
        }
    }
}

/// The terms for a result of `width` columns. A number that is 0 or above `width` is an
/// error, as in SQLite, also when the result has no row. The parser reads no negative number.
/// Measurements: `docs/sqlite-measurements.md`, section `terms`.
pub(super) fn terms(numbers: &[(i64, bool)], width: usize) -> Result<Vec<Term>, Error> {
    let mut terms = Vec::with_capacity(numbers.len());
    for (at, (number, descending)) in numbers.iter().enumerate() {
        let column = usize::try_from(*number)
            .ok()
            .filter(|number| (1..=width).contains(number));
        let Some(column) = column else {
            return Err(Error(format!(
                "ORDER BY term {} out of range - should be between 1 and {width}",
                at + 1
            )));
        };
        terms.push(Term {
            column: column - 1,
            descending: *descending,
        });
    }
    Ok(terms)
}

/// The order of two values of one result column: NULL is below each number, and two numbers
/// compare by their exact numbers, as `<` does. `sort` gives the error for a text before.
fn compare(left: &Cell, right: &Cell) -> Ordering {
    let number = |cell: &Cell| match cell {
        Cell::Int(integer) => Some(Num::Int(*integer)),
        Cell::Real(real) => Some(Num::Real(*real)),
        Cell::Null | Cell::Text(_) => None,
    };
    match (number(left), number(right)) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(left), Some(right)) => order(left, right),
    }
}

/// Sorts the rows of a result by the terms. The first term decides, and a later term decides
/// for rows that are equal in each term before it. `DESC` turns the order of its term.
/// Two rows that are equal in each term keep the order that they had: SQLite makes no promise
/// about it. A text value in a column of a term is an error here. SQLite sorts it.
/// Measurements: `docs/sqlite-measurements.md`, section `sort`.
pub(super) fn sort(rows: &mut [Vec<Cell>], terms: &[Term]) -> Result<(), Error> {
    if terms.is_empty() {
        return Ok(());
    }
    for row in rows.iter() {
        for term in terms {
            if matches!(row.get(term.column), Some(Cell::Text(_)) | None) {
                return Err(Error(
                    "ORDER BY on a column with a text value is not supported".to_string(),
                ));
            }
        }
    }
    // `sort_by` keeps the order of two rows that are equal.
    rows.sort_by(|left, right| {
        for term in terms {
            let order = compare(&left[term.column], &right[term.column]);
            let order = if term.descending {
                order.reverse()
            } else {
                order
            };
            if order.is_ne() {
                return order;
            }
        }
        Ordering::Equal
    });
    Ok(())
}

#[cfg(test)]
mod tests;
