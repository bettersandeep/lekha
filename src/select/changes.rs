//! `changes()`: the number of rows that the last `INSERT`, `UPDATE` or `DELETE` changed.
//!
//! https://www.sqlite.org/lang_corefunc.html#changes: the function gives "the number of
//! database rows that were changed or inserted or deleted by the most recently completed
//! INSERT, DELETE, or UPDATE statement". A row that `REPLACE` removes does not count, and a
//! new database gives 0. The value is the one of before the statement that reads it.
//! A write statement that is an error sets the count that SQLite sets when the engine knows
//! it, and if not, `changes()` is an error until the next write statement.
//! Measurements: `docs/sqlite-measurements.md`, section `mod changes`.

use crate::Error;

/// The value of `changes()` of a database.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Changes {
    /// The count of the last write statement, or 0 on a new database.
    Known(i64),
    /// After a write statement that is an error whose count of SQLite the engine does not know,
    /// and in a place that has no count.
    Unknown,
}

impl Default for Changes {
    fn default() -> Self {
        Changes::Known(0)
    }
}

impl Changes {
    /// The count for `count` rows of a statement that is done.
    pub(super) fn of(count: usize) -> Changes {
        Changes::Known(i64::try_from(count).unwrap_or(i64::MAX))
    }

    /// The value of `changes()`. With no known count it is an error: SQLite gives a value.
    pub(super) fn value(self) -> Result<i64, Error> {
        match self {
            Changes::Known(count) => Ok(count),
            Changes::Unknown => Err(Error(
                "changes() after a write statement that is an error is not supported".to_string(),
            )),
        }
    }
}

/// A write statement that is an error, with the count of `changes()` after it.
pub(super) struct Failed {
    pub(super) error: Error,
    pub(super) changes: Changes,
    /// True for a constraint error of `OR ROLLBACK`: the open transaction ends with a
    /// rollback, as https://www.sqlite.org/lang_conflict.html says.
    pub(super) rollback: bool,
}

impl Failed {
    /// A constraint error of the rule `rule` after `count` rows that stay: `FAIL` keeps the
    /// rows before the row that failed, and each other rule keeps none.
    pub(super) fn constraint(error: Error, count: usize, rollback: bool) -> Failed {
        Failed {
            error,
            changes: Changes::of(count),
            rollback,
        }
    }
}

impl From<Error> for Failed {
    /// Each other error: the engine does not know whether SQLite runs the statement, so it
    /// does not know the count.
    fn from(error: Error) -> Failed {
        Failed {
            error,
            changes: Changes::Unknown,
            rollback: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::check_database;
    use crate::Database;

    /// Runs each statement on one new database, which keeps its count of `changes()`.
    fn on_one_database(cases: &[(&str, &str)]) {
        check_database(&mut Database::new(), cases);
    }

    // Each answer is the answer of SQLite 3.46.1: `docs/sqlite-measurements.md`, section
    // `mod changes`.
    #[test]
    fn changes_counts_the_rows_of_the_last_write_statement() {
        on_one_database(&[
            ("SELECT changes()", "0"),
            ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
            ("INSERT INTO t VALUES (1, 1), (2, 2), (3, 3)", ""),
            ("SELECT changes()", "3"),
            // `CREATE`, `DROP`, `BEGIN`, `COMMIT` and a `SELECT` that is an error keep it.
            ("CREATE TABLE z(a INTEGER)", ""),
            ("DROP TABLE z", ""),
            ("BEGIN", ""),
            ("SELECT changes()", "3"),
            ("INSERT INTO t VALUES (4, 4)", ""),
            ("COMMIT", ""),
            ("SELECT changes()", "1"),
            ("SELECT 1 FROM nosuch", "error: no such table: nosuch"),
            ("SELECT changes()", "1"),
            ("DELETE FROM t WHERE a > 100", ""),
            ("SELECT changes()", "0"),
            ("DELETE FROM t", ""),
            ("SELECT changes()", "4"),
            // A statement reads the count of before it.
            ("INSERT INTO t VALUES (changes() + 10, changes())", ""),
            ("SELECT a, b FROM t", "14,4"),
            ("UPDATE t SET b = changes() + 1", ""),
            ("SELECT b, changes() FROM t", "2,1"),
            (
                "SELECT changes(1)",
                "error: wrong number of arguments to function changes",
            ),
        ]);
    }

    #[test]
    fn write_statement_that_is_an_error_sets_the_count_of_sqlite_or_none() {
        on_one_database(&[
            ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
            ("INSERT INTO t VALUES (1, 1)", ""),
            // `OR FAIL` keeps the row before the row that failed, and counts it.
            (
                "INSERT OR FAIL INTO t VALUES (2, 2), (1, 1), (3, 3)",
                "error: UNIQUE constraint failed: t.a",
            ),
            ("SELECT changes()", "1"),
            // `OR ABORT` and `OR ROLLBACK` keep no row.
            (
                "INSERT OR ABORT INTO t VALUES (5, 5), (1, 1)",
                "error: UNIQUE constraint failed: t.a",
            ),
            ("SELECT changes()", "0"),
            ("INSERT INTO t VALUES (6, 6)", ""),
            (
                "INSERT OR ROLLBACK INTO t VALUES (7, 7), (1, 1)",
                "error: UNIQUE constraint failed: t.a",
            ),
            ("SELECT changes()", "0"),
            // An error whose count of SQLite the engine does not know: the count is an error
            // until the next write statement.
            (
                "INSERT INTO t VALUES ('x', 1)",
                "error: text in a column of the type INTEGER or FLOAT is not supported",
            ),
            (
                "SELECT changes()",
                "error: changes() after a write statement that is an error is not supported",
            ),
            // A part that is not computed needs no count.
            ("SELECT 1 IN (1, changes())", "1"),
            (
                "SELECT changes() IN (1, 2)",
                "error: changes() after a write statement that is an error is not supported",
            ),
            ("DELETE FROM t WHERE a = 6", ""),
            ("SELECT changes()", "1"),
        ]);
    }

    #[test]
    fn changes_is_a_function_with_no_argument() {
        on_one_database(&[
            ("SELECT changes() + 1", "1"),
            ("SELECT CHANGES()", "0"),
            ("SELECT changes(", "error: unexpected end of the statement"),
        ]);
    }
}
