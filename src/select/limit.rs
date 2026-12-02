//! `LIMIT <count> [OFFSET <offset>]` and `LIMIT <offset> , <count>` at the end of a `SELECT`.
//!
//! The section "The LIMIT clause" of https://www.sqlite.org/lang_select.html has the rules of
//! SQLite. The two expressions name no column. A negative count is no limit, and a negative
//! offset is 0.
//! A value that is no integer is the error "datatype mismatch", as in SQLite. A text value
//! is an error here, and SQLite reads a number in it.
//! The cut is after the sort. SQL does not promise each order of the rows: the engine follows
//! SQLite 3.46.1 where `same_order` in the module `tables` or the module `read` gives its order,
//! and if not, a cut between two rows whose order is not sure is an error.
//! Measurements: `docs/sqlite-measurements.md`, sections `mod limit`, `same_order`, `mod read`.

use super::order::{Term, sure};
use super::tree::Id;
use super::value::{Cell, Num};
use super::{Compute, Error, Parser};
use crate::lexer::Token;

/// The `LIMIT` of one `SELECT`, as the parser read it.
pub(super) struct Limit {
    count: Id,
    offset: Option<Id>,
}

/// The values of a `LIMIT` for one run of its `SELECT`.
#[derive(Clone, Copy)]
pub(super) struct Cut {
    /// The number of rows that the result does not have at its start.
    pub(super) offset: usize,
    /// The highest number of rows after them. `None` is no limit.
    pub(super) count: Option<usize>,
}

impl Parser<'_> {
    /// Reads `LIMIT <expr> [(OFFSET | ,) <expr>]`, or nothing when the next token is not
    /// `LIMIT`. With a `,` the first expression is the offset. The expressions are read
    /// with no table, so a name in them is no column, as in SQLite: "no such column" there.
    /// An aggregate function is an error. The parser stops after the last expression.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::limit`.
    pub(super) fn limit(&mut self) -> Result<Option<Limit>, Error> {
        if !self.keyword("LIMIT") {
            return Ok(None);
        }
        let sources = std::mem::take(&mut self.sources);
        let outer = std::mem::take(&mut self.outer);
        let limit = self.limit_exprs();
        self.sources = sources;
        self.outer = outer;
        limit.map(Some)
    }

    /// The expressions of a `LIMIT`. The parser is after `LIMIT`.
    fn limit_exprs(&mut self) -> Result<Limit, Error> {
        let first = self.checked(true)?;
        if self.keyword("OFFSET") {
            let offset = Some(self.checked(true)?);
            Ok(Limit {
                count: first,
                offset,
            })
        } else if self.peek() == Some(Token::Comma) {
            self.pos += 1;
            Ok(Limit {
                count: self.checked(true)?,
                offset: Some(first),
            })
        } else {
            Ok(Limit {
                count: first,
                offset: None,
            })
        }
    }
}

impl Limit {
    /// The values of the two expressions. `Plan::run` computes them before it reads a row,
    /// so a value that is no integer is an error for a table with no row too, as in SQLite.
    /// A real number that is exactly an integer is that integer. The count is first, and
    /// with a count of 0 the offset is not computed, as in SQLite.
    /// Measurements: `docs/sqlite-measurements.md`, section `mod limit`.
    pub(super) fn cut(&self, compute: &mut Compute<'_, '_>) -> Result<Cut, Error> {
        /// 2 to the power 63. SQLite reads a whole real number between its negative and it
        /// as an integer, and neither of the two: `-9223372036854775808.0` is the error.
        const LIMIT: f64 = 9_223_372_036_854_775_808.0;
        let mut integer = |id: Id| match compute.needed(id)? {
            Some(Num::Int(integer)) => Ok(integer),
            Some(Num::Real(real)) if real.fract() == 0.0 && -LIMIT < real && real < LIMIT => {
                Ok(real as i64)
            }
            _ => Err(Error("datatype mismatch".to_string())),
        };
        let count = integer(self.count)?;
        let offset = match self.offset {
            Some(offset) if count != 0 => integer(offset)?,
            _ => 0,
        };
        Ok(Cut {
            // A number that does not fit the type is above each number of rows.
            offset: usize::try_from(offset.max(0)).unwrap_or(usize::MAX),
            count: (count >= 0).then(|| usize::try_from(count).unwrap_or(usize::MAX)),
        })
    }
}

impl Cut {
    /// True for a count of 0. SQLite then reads no row and computes no part of the `SELECT`.
    /// Measurements: `docs/sqlite-measurements.md`, section `mod limit`.
    pub(super) fn no_row(self) -> bool {
        self.count == Some(0)
    }

    /// The number of rows after which no later row is in the result: the offset plus the
    /// count. `None` is no such number.
    pub(super) fn end(self) -> Option<usize> {
        Some(self.offset.saturating_add(self.count?))
    }

    /// Cuts the sorted `rows` to the rows of the `LIMIT`. With `ordered`, the rows came in
    /// the order of SQLite before the sort, and two rows that are equal in each term kept
    /// that order, so each cut is the cut of SQLite. If not, `terms` and `width` are those of
    /// `sure` in the module `order`: a cut at a place that is not sure is an error.
    /// `presence` is for an `EXISTS`: its rows have no value, so each cut is sure.
    /// Measurements: `docs/sqlite-measurements.md`, section `same_order`.
    pub(super) fn apply(
        self,
        rows: &mut Vec<Vec<Cell>>,
        terms: &[Term],
        ordered: bool,
        width: usize,
        presence: bool,
    ) -> Result<(), Error> {
        let start = self.offset.min(rows.len());
        let end = match self.count {
            Some(count) => start.saturating_add(count).min(rows.len()),
            None => rows.len(),
        };
        let sure_at = |at: usize| sure(rows, terms, at, false, width);
        let all_sure = presence || ordered || (sure_at(start) && sure_at(end));
        if !all_sure {
            return Err(Error(
                "a LIMIT or an OFFSET between two rows with no sure order is not supported"
                    .to_string(),
            ));
        }
        rows.truncate(end);
        rows.drain(..start);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
