//! `changes()`: the number of rows that the last `INSERT`, `UPDATE` or `DELETE` changed.
//!
//! https://www.sqlite.org/lang_corefunc.html#changes: the function gives "the number of
//! database rows that were changed or inserted or deleted by the most recently completed
//! INSERT, DELETE, or UPDATE statement". A row that `REPLACE` removes does not count, and a
//! new database gives 0. The value is the one of before the statement that reads it.
//! A write statement that is an error sets the count that SQLite sets when the engine knows
//! it, and if not, `changes()` is an error until the next write statement: an error that
//! SQLite finds before the statement runs keeps the count, and a constraint error sets the
//! rows that stay. After an error of a value the count is not known here.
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
    /// The count after the statement, or `None` when the count of before stays.
    pub(super) changes: Option<Changes>,
    /// True for a constraint error of `OR ROLLBACK`: the open transaction ends with a
    /// rollback, as https://www.sqlite.org/lang_conflict.html says.
    pub(super) rollback: bool,
}

/// The error text of a statement that ends before its last token. SQLite does not run it.
const END_OF_STATEMENT: &str = "unexpected end of the statement";

impl Failed {
    /// A constraint error of the rule `rule` after `count` rows that stay: `FAIL` keeps the
    /// rows before the row that failed, and each other rule keeps none.
    pub(super) fn constraint(error: Error, count: usize, rollback: bool) -> Failed {
        Failed {
            error,
            changes: Some(Changes::of(count)),
            rollback,
        }
    }

    /// An error of SQLite that it finds before the statement runs: a name of a table or of a
    /// column that is not there, or a wrong number of values. The count stays.
    pub(super) fn before_run(error: Error) -> Failed {
        Failed {
            error,
            changes: None,
            rollback: false,
        }
    }

    /// An error of the names of a write statement. A table or a column that is not there is
    /// the error of SQLite before the statement runs, and the count stays. Each other error
    /// is `From<Error>`. A name that SQLite knows and the engine does not is not such an
    /// error: the hidden column `rowid`, `true`, a schema name, a table `sqlite_*` and a
    /// table-valued function.
    pub(super) fn of_name(error: Error) -> Failed {
        if missing_name(&error.0) {
            Failed::before_run(error)
        } else {
            Failed::from(error)
        }
    }
}

/// True for the error text of a table or a column that is not there, whose name SQLite does
/// not know either. Measurements: `docs/sqlite-measurements.md`, section `mod changes`.
fn missing_name(text: &str) -> bool {
    let known = |name: &str| {
        let name = name.to_ascii_lowercase();
        let parts: Vec<&str> = name.split('.').collect();
        let hidden = ["rowid", "oid", "_rowid_", "true", "false"];
        let schema = ["main", "temp"];
        let functions = ["json_each", "json_tree", "generate_series"];
        parts
            .iter()
            .any(|part| hidden.contains(part) || schema.contains(part))
            || name.starts_with("sqlite_")
            || name.starts_with("pragma_")
            || functions.contains(&name.as_str())
    };
    if let Some(name) = text.strip_prefix("no such table: ") {
        return !known(name);
    }
    if let Some(name) = text.strip_prefix("no such column: ") {
        return !known(name);
    }
    if let Some(rest) = text.strip_prefix("table ")
        && let Some((_, name)) = rest.split_once(" has no column named ")
    {
        return !known(name);
    }
    false
}

impl From<Error> for Failed {
    /// Each other error. A statement that ends too early keeps the count, as in SQLite. For
    /// each other error the engine does not know whether SQLite runs the statement, so it does
    /// not know the count. That is so for "integer overflow" too: SQLite gives it for
    /// `abs(-9223372036854775807 - 1)` and sets 0, and the engine gives the same text for
    /// `9223372036854775807 + 1`, where SQLite computes a real number and the statement runs.
    /// Measurements: `docs/sqlite-measurements.md`, section `mod changes`.
    fn from(error: Error) -> Failed {
        let changes = if error.0 == END_OF_STATEMENT {
            None
        } else {
            Some(Changes::Unknown)
        };
        Failed {
            error,
            changes,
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

    // Ticket #239. The answers of SQLite 3.46.1: `docs/sqlite-measurements.md`, section
    // `mod changes`.
    #[test]
    fn error_before_the_statement_runs_keeps_the_count_and_an_error_of_a_value_has_none() {
        const UNKNOWN: &str =
            "error: changes() after a write statement that is an error is not supported";
        const OVERFLOW: &str = "abs(-9223372036854775807 - 1)";
        let update = ("UPDATE t SET b = 6 WHERE a = 1", "");
        let one = ("SELECT changes()", "1");
        let zero = ("SELECT changes()", "0");
        on_one_database(&[
            ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
            ("INSERT INTO t VALUES (1, 1), (2, 2)", ""),
            update,
            // An error of the syntax, of a name or of the number of values: SQLite does not
            // run the statement, and the count of the `UPDATE` stays.
            (
                "INSERT INTO t VALUES(",
                "error: unexpected end of the statement",
            ),
            one,
            (
                "INSERT INTO nosuch VALUES(1)",
                "error: no such table: nosuch",
            ),
            one,
            (
                "INSERT INTO t(nosuch) VALUES (1)",
                "error: table t has no column named nosuch",
            ),
            one,
            (
                "INSERT INTO t VALUES (1, 2, 3)",
                "error: table t has 2 columns but 3 values were supplied",
            ),
            one,
            (
                "INSERT INTO t(a) VALUES (1, 2)",
                "error: 2 values for 1 columns",
            ),
            one,
            ("UPDATE nosuch SET b = 1", "error: no such table: nosuch"),
            ("UPDATE t SET nosuch = 1", "error: no such column: nosuch"),
            (
                "UPDATE t SET b = 1 WHERE nosuch = 1",
                "error: no such column: nosuch",
            ),
            ("DELETE FROM nosuch", "error: no such table: nosuch"),
            (
                "DELETE FROM t WHERE nosuch = 1",
                "error: no such column: nosuch",
            ),
            one,
            // A constraint error sets 0. An error of a value while the statement runs sets 0
            // in SQLite, also with `OR FAIL` after a row that went in, and the engine does not
            // know the count: `From<Error> for Failed`.
            (
                "INSERT INTO t VALUES (3, 3), (1, 1)",
                "error: UNIQUE constraint failed: t.a",
            ),
            zero,
            update,
            (
                &format!("INSERT OR FAIL INTO t VALUES (3, 3), (4, {OVERFLOW})"),
                "error: integer overflow",
            ),
            ("SELECT changes()", UNKNOWN),
            update,
            (
                &format!("UPDATE t SET b = {OVERFLOW}"),
                "error: integer overflow",
            ),
            ("SELECT changes()", UNKNOWN),
            update,
            (
                &format!("DELETE FROM t WHERE {OVERFLOW}"),
                "error: integer overflow",
            ),
            ("SELECT changes()", UNKNOWN),
            ("SELECT * FROM t", "1,6 | 2,2"),
            // A syntax and a name that the engine does not read and SQLite can run: no count.
            update,
            (
                "INSERT INTO t VALUES (1, 2) garbage",
                "error: unsupported syntax at Word(\"garbage\")",
            ),
            ("SELECT changes()", UNKNOWN),
            update,
            ("UPDATE t SET rowid = 5", "error: no such column: rowid"),
            ("SELECT changes()", UNKNOWN),
            update,
            (
                "INSERT INTO t SELECT nosuch FROM t",
                "error: no such column: nosuch",
            ),
            ("SELECT changes()", UNKNOWN),
        ]);
    }

    // Review of ticket #239. SQLite 3.46.1 computes `9223372036854775807 + 1` as a real number,
    // so the write statement runs and sets its count, and the engine gives "integer overflow".
    // The count is then not known here, and never 0. `docs/sqlite-measurements.md`, section
    // `mod changes`.
    #[test]
    fn overflow_that_sqlite_computes_as_a_real_leaves_no_count() {
        const UNKNOWN: &str =
            "error: changes() after a write statement that is an error is not supported";
        const BIG: &str = "9223372036854775807 + 1";
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("INSERT INTO t VALUES (1, 1), (2, 2)", ""),
            ],
        );
        for sql in [
            format!("UPDATE t SET b = {BIG}"),
            format!("INSERT INTO t VALUES (3, {BIG})"),
            format!("INSERT OR IGNORE INTO t VALUES (3, {BIG})"),
            format!("DELETE FROM t WHERE a = {BIG}"),
        ] {
            check_database(
                &mut db,
                &[
                    ("UPDATE t SET b = 6 WHERE a = 1", ""),
                    (&sql, "error: integer overflow"),
                    ("SELECT changes()", UNKNOWN),
                ],
            );
        }
        check_database(&mut db, &[("SELECT a, b FROM t", "1,6 | 2,2")]);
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
