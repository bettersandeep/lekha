//! The table of an `UPDATE` or a `DELETE`, and the rows that the statement changes.
//!
//! The syntax is from https://www.sqlite.org/lang_update.html and
//! https://www.sqlite.org/lang_delete.html: `<table> [AS <alias>]`, and at the end of the
//! statement `[WHERE <expr>] [ORDER BY <terms>] [LIMIT <limit>]`. SQLite has the `ORDER BY`
//! and the `LIMIT` with the option `SQLITE_ENABLE_UPDATE_DELETE_LIMIT`. With them it picks the
//! rows as `SELECT rowid FROM <table> WHERE ... ORDER BY ... LIMIT ...` does, and then changes
//! them in the order of their rowids. An `ORDER BY` with no `LIMIT` is the error of SQLite.
//! Measurements: `docs/sqlite-measurements.md`, section `mod target`.

use std::collections::HashSet;

use super::compute::{reads_no_row, where_terms};
use super::limit::{Cut, Limit};
use super::order::{self, Order};
use super::tables::{Source, Table, key_order, no_index};
use super::tree::{Id, Tree};
use super::value::Cell;
use super::work::units;
use super::{Compute, Parser};
use crate::Error;

/// The table of the statement and its place in the list of tables.
pub(super) struct Target<'a> {
    pub(super) at: usize,
    pub(super) table: &'a Table,
}

/// The `WHERE`, the `ORDER BY` and the `LIMIT` of an `UPDATE` or a `DELETE`.
pub(super) struct Choice {
    pub(super) filter: Option<Id>,
    order: Order,
    limit: Option<Limit>,
}

impl<'a> Parser<'a> {
    /// `<table> [AS <alias>]`. The table is the first source of the statement, with its alias
    /// as its only name when it has one, as in a `FROM`. A table that does not exist is the
    /// error of SQLite.
    pub(super) fn target(&mut self, tables: &'a [Table]) -> Result<Target<'a>, Error> {
        let name = self.name()?;
        let found = tables
            .iter()
            .position(|table| table.name.eq_ignore_ascii_case(name));
        let Some(at) = found else {
            return Err(Error(format!("no such table: {name}")));
        };
        let table = &tables[at];
        let alias = if self.keyword("AS") {
            Some(self.name()?)
        } else {
            None
        };
        self.sources.push(Source::named(table, alias));
        Ok(Target { at, table })
    }

    /// `[WHERE <expr>] [ORDER BY <terms>] [LIMIT <limit>]` to the end of the statement, which
    /// is `statement`: `UPDATE` or `DELETE`. A name in the `WHERE` and in a term is a column of
    /// the sources. A term that is a number is an error: SQLite reads `1` as the rowid.
    /// An aggregate function is the error of SQLite.
    pub(super) fn choice(&mut self, statement: &str) -> Result<Choice, Error> {
        let filter = if self.keyword("WHERE") {
            Some(self.checked(true)?)
        } else {
            None
        };
        let written = self.order_by(&[])?;
        let limit = self.limit()?;
        if self.pos < self.tokens.len() {
            return Err(self.unexpected());
        }
        if !written.is_empty() && limit.is_none() {
            return Err(Error(format!("ORDER BY without LIMIT on {statement}")));
        }
        let order = order::terms(&self.tree, &written, &[], false)?;
        order::no_aggregates(&self.tree, &order.hidden)?;
        Ok(Choice {
            filter,
            order,
            limit,
        })
    }
}

/// The places of the rows of `table` in the order of their rowids: the order of the
/// `INTEGER PRIMARY KEY`, or of the inserts. SQLite reads a table with no index in it.
/// The order of the key is a sort: one unit of the work limit for each row, charged first.
pub(super) fn rowid_order(compute: &Compute<'_, '_>, table: &Table) -> Result<Vec<usize>, Error> {
    if table.primary_key.is_some() {
        compute.charge(units(table.rows.len()))?;
    }
    Ok(match key_order(table)? {
        Some(order) => order,
        None => (0..table.rows.len()).collect(),
    })
}

/// For each row of `order`, whether the `WHERE` `filter` keeps it, or its error for that row.
/// It follows the `WHERE` of a `SELECT` on the one table: on a table with no index the terms
/// with no column are computed one time before the rows, also for a table with no row, and
/// their error is the error of the statement (`compute::where_terms`).
/// Each row that the `WHERE` reads is one unit of the work limit, and a row after the limit is
/// its error. With no `WHERE`, or terms that keep no row, it reads no row.
/// Measurements: `docs/sqlite-measurements.md`, sections `kept` and `where_terms`.
pub(super) fn decisions(
    compute: &mut Compute<'_, '_>,
    tree: &Tree<'_>,
    table: &Table,
    filter: Option<Id>,
    order: &[usize],
) -> Result<Vec<Result<bool, Error>>, Error> {
    let Some(filter) = filter else {
        return Ok(order.iter().map(|_| Ok(true)).collect());
    };
    // An `UPDATE` and a `DELETE` put no constant in place of a column.
    let ordered = no_index(table)
        .then(|| where_terms(tree, filter, false))
        .flatten();
    let mut each = ordered.as_ref().map(|(terms, _, _)| &terms[..]);
    if let Some((terms, first, _)) = &ordered {
        match compute.before_rows(&terms[..*first])? {
            Some(false) => return Ok(order.iter().map(|_| Ok(false)).collect()),
            Some(true) => each = Some(&terms[*first..]),
            None => {}
        }
    } else if !order.is_empty() && reads_no_row(tree, filter) {
        // On a table with an index, a `WHERE` that reads nothing of a row has the same
        // decision for each row, so one computation is the decision of each one. Only a false
        // one with no error is taken here, so the decisions and the errors stay the ones of the
        // computation for each row. Then the statement reads no row and charges none.
        compute.row.clear();
        compute.row.extend_from_slice(&table.rows[order[0]]);
        if let Ok(false) = compute.holds(filter) {
            return Ok(order.iter().map(|_| Ok(false)).collect());
        }
    }
    let mut decisions = Vec::with_capacity(order.len());
    for place in order {
        compute.charge(1)?;
        compute.row.clear();
        compute.row.extend_from_slice(&table.rows[*place]);
        decisions.push(match each {
            Some(terms) => compute.keeps(terms),
            None => compute.holds(filter),
        });
    }
    Ok(decisions)
}

impl Choice {
    /// True with an `ORDER BY` or a `LIMIT`.
    pub(super) fn limited(&self) -> bool {
        self.limit.is_some()
    }

    /// The places of the rows that the statement changes, in the order of their rowids. The
    /// first error of the `WHERE` is the error of the statement. With `keyed` false and no
    /// `LIMIT` the rows are in the order of the inserts. A `LIMIT` is computed first, and the
    /// cut follows the module `limit`: with an index it is an error between two rows with no
    /// sure order. Measurements: `docs/sqlite-measurements.md`, section `mod target`.
    pub(super) fn chosen(
        &self,
        compute: &mut Compute<'_, '_>,
        tree: &Tree<'_>,
        table: &Table,
        keyed: bool,
    ) -> Result<Vec<usize>, Error> {
        let cut = match &self.limit {
            Some(limit) => Some(limit.cut(compute)?),
            None => None,
        };
        if cut.is_some_and(Cut::no_row) {
            return Ok(Vec::new());
        }
        let order = if keyed || cut.is_some() {
            rowid_order(compute, table)?
        } else {
            (0..table.rows.len()).collect()
        };
        let mut kept = Vec::new();
        let decided = decisions(compute, tree, table, self.filter, &order)?;
        for (place, decision) in order.iter().zip(decided) {
            if decision? {
                kept.push(*place);
            }
        }
        let Some(cut) = cut else {
            return Ok(kept);
        };
        // A row of the sort: the value of each term, the values of the row and its place. Two
        // rows that are equal in the terms and in each value are the same row for the cut.
        // One unit of the work limit for each row of the sort, charged before its terms are
        // computed, so the first row after the limit stops the statement.
        let width = self.order.hidden.len() + table.columns.len();
        let mut rows = Vec::with_capacity(kept.len());
        for (rank, place) in kept.iter().enumerate() {
            compute.charge(1)?;
            compute.row.clear();
            compute.row.extend_from_slice(&table.rows[*place]);
            let mut row = Vec::with_capacity(width + 1);
            for slot in &self.order.hidden {
                row.push(slot.cell(compute)?);
            }
            row.extend_from_slice(&table.rows[*place]);
            let rank = i64::try_from(rank).map_err(|_| Error("too many rows".to_string()))?;
            row.push(Cell::Int(rank));
            rows.push(row);
        }
        order::sort(&mut rows, &self.order.terms)?;
        let ordered = table.indexes.is_empty();
        cut.apply(&mut rows, &self.order.terms, ordered, width, false)?;
        let picked: HashSet<i64> = rows
            .iter()
            .filter_map(|row| match row.last() {
                Some(Cell::Int(rank)) => Some(*rank),
                _ => None,
            })
            .collect();
        let mut chosen = Vec::with_capacity(picked.len());
        for (rank, place) in kept.into_iter().enumerate() {
            if i64::try_from(rank).is_ok_and(|rank| picked.contains(&rank)) {
                chosen.push(place);
            }
        }
        Ok(chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::check;

    /// A table `t(a, b)` with no index, with the rows (3, 1), (1, 2), (2, 3), (1, 4).
    const SETUP: [(&str, &str); 2] = [
        ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
        ("INSERT INTO t VALUES (3, 1), (1, 2), (2, 3), (1, 4)", ""),
    ];

    fn on_t(cases: &[(&str, &str)]) {
        let all: Vec<(&str, &str)> = SETUP.iter().chain(cases).copied().collect();
        check(&all);
    }

    // The answers of SQLite 3.46.1: `docs/sqlite-measurements.md`, section `mod target`.
    #[test]
    fn delete_with_an_alias_an_order_by_and_a_limit() {
        on_t(&[
            ("DELETE FROM t AS x WHERE x.a = 3", ""),
            ("SELECT * FROM t", "1,2 | 2,3 | 1,4"),
            (
                "DELETE FROM t AS x WHERE t.a = 3",
                "error: no such column: t.a",
            ),
            ("DELETE FROM t ORDER BY a DESC LIMIT 1", ""),
            ("SELECT * FROM t", "1,2 | 1,4"),
            ("DELETE FROM t LIMIT 1 OFFSET 1", ""),
            ("SELECT * FROM t", "1,2"),
            ("DELETE FROM t LIMIT 0", ""),
            ("SELECT * FROM t", "1,2"),
        ]);
    }

    #[test]
    fn rows_with_equal_terms_keep_the_order_of_the_rowids() {
        on_t(&[
            ("DELETE FROM t ORDER BY a LIMIT 1", ""),
            ("SELECT * FROM t", "3,1 | 2,3 | 1,4"),
            ("UPDATE t SET b = b + 10 ORDER BY a DESC LIMIT 2", ""),
            ("SELECT * FROM t", "3,11 | 2,13 | 1,4"),
            ("UPDATE t SET b = 0 WHERE b < 12 LIMIT 5", ""),
            ("SELECT * FROM t", "3,0 | 2,13 | 1,0"),
        ]);
    }

    #[test]
    fn errors_of_sqlite_and_forms_that_are_not_built() {
        on_t(&[
            (
                "DELETE FROM t ORDER BY a",
                "error: ORDER BY without LIMIT on DELETE",
            ),
            (
                "UPDATE t SET a = 1 ORDER BY a",
                "error: ORDER BY without LIMIT on UPDATE",
            ),
            (
                "UPDATE t SET a = 1 LIMIT 1 ORDER BY a",
                "error: unsupported syntax at Word(\"ORDER\")",
            ),
            (
                "DELETE FROM t ORDER BY max(a) LIMIT 1",
                "error: misuse of aggregate: max()",
            ),
            (
                "DELETE FROM t LIMIT 'a'",
                "error: text in an expression is not supported",
            ),
            (
                "DELETE FROM t LIMIT a",
                "error: unsupported syntax at Word(\"a\")",
            ),
            // SQLite reads the number 1 as the rowid. Each other number is its error.
            (
                "DELETE FROM t ORDER BY 1 LIMIT 1",
                "error: ORDER BY term 1 out of range - should be between 1 and 0",
            ),
            ("DELETE FROM nosuch", "error: no such table: nosuch"),
            (
                "DELETE FROM t x",
                "error: unsupported syntax at Word(\"x\")",
            ),
            (
                "DELETE FROM t RETURNING a",
                "error: unsupported syntax at Word(\"RETURNING\")",
            ),
            ("SELECT count(*) FROM t", "4"),
        ]);
    }

    #[test]
    fn cut_between_two_rows_of_a_table_with_an_index_is_an_error() {
        on_t(&[
            ("CREATE INDEX ta ON t(a)", ""),
            // SQLite can read the rows in the order of the index.
            (
                "DELETE FROM t LIMIT 1",
                "error: a LIMIT or an OFFSET between two rows with no sure order is not supported",
            ),
            (
                "DELETE FROM t ORDER BY a LIMIT 1",
                "error: a LIMIT or an OFFSET between two rows with no sure order is not supported",
            ),
            // A cut between two rows that differ in a term is sure, and so is a cut after the
            // last row.
            ("DELETE FROM t ORDER BY a DESC LIMIT 1", ""),
            ("DELETE FROM t ORDER BY b LIMIT 1 OFFSET 2", ""),
            ("SELECT * FROM t", "1,2 | 2,3"),
            ("DELETE FROM t LIMIT 5", ""),
            ("SELECT * FROM t", ""),
        ]);
    }
}
