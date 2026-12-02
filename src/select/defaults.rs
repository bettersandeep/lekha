//! The `DEFAULT` of a column of `CREATE TABLE`, and its value in an `INSERT`.
//!
//! https://www.sqlite.org/lang_createtable.html, section "The DEFAULT clause": the default is
//! a literal, a signed number, an expression in parentheses, or `CURRENT_TIME`,
//! `CURRENT_DATE` or `CURRENT_TIMESTAMP`. An `INSERT` that leaves out a column, and
//! `DEFAULT VALUES`, use it, and the column stores it as each other value (`store`).
//! The three `CURRENT_*` are the UTC time of the clock of the machine, read one time for a
//! statement, as `HH:MM:SS`, `YYYY-MM-DD` and `YYYY-MM-DD HH:MM:SS`.
//! Measurements: `docs/sqlite-measurements.md`, section `mod defaults`.

use std::sync::Arc;

use super::value::Cell;
use super::work::Work;
use super::{Compute, Parser};
use crate::Error;
use crate::lexer::{Token, string_text};

/// The `DEFAULT` of one column. A column with no `DEFAULT` has the value NULL.
#[cfg_attr(test, derive(Clone, PartialEq, Debug))]
pub(super) enum ColumnDefault {
    /// A literal, or the value of an expression in parentheses.
    Value(Cell),
    /// The error of an expression in parentheses. An `INSERT` that needs the value has it.
    Error(String),
    /// `CURRENT_TIME`, `CURRENT_DATE` or `CURRENT_TIMESTAMP`.
    Clock(Clock),
}

/// The three `CURRENT_*` keywords.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Clock {
    Time,
    Date,
    Timestamp,
}

impl Parser<'_> {
    /// The default after `DEFAULT`: `( <expr> )`, a number with or without a sign, a string
    /// literal, `NULL`, `CURRENT_TIME`, `CURRENT_DATE` or `CURRENT_TIMESTAMP`. The expression
    /// names no column, so its value is computed here, and its error waits for an `INSERT`
    /// that needs it. `changes()` has no count here. Each other form is an error here.
    /// `work` counts the operators and the function calls of the expression, as in each other
    /// statement: `create` gives the error of the limit.
    /// Measurements: `docs/sqlite-measurements.md`, section `mod defaults`.
    pub(super) fn column_default(&mut self, work: &Work) -> Result<ColumnDefault, Error> {
        let negative = match self.peek() {
            Some(Token::Plus) => Some(false),
            Some(Token::Minus) => Some(true),
            _ => None,
        };
        if let Some(negative) = negative {
            self.pos += 1;
            let value = match self.peek() {
                Some(Token::Integer(integer)) if negative => Cell::Int(-integer),
                Some(Token::Integer(integer)) => Cell::Int(integer),
                Some(Token::Real(real)) if negative => Cell::Real(-real),
                Some(Token::Real(real)) => Cell::Real(real),
                _ => return Err(self.unexpected()),
            };
            self.pos += 1;
            return Ok(ColumnDefault::Value(value));
        }
        let default = match self.peek() {
            Some(Token::LeftParen) => {
                self.pos += 1;
                let id = self.checked(true)?;
                if self.peek() != Some(Token::RightParen) {
                    return Err(self.unexpected());
                }
                let mut compute = Compute::new(&self.tree);
                compute.work = Some(work);
                match compute.needed(id) {
                    Ok(value) => ColumnDefault::Value(Cell::of(value)),
                    Err(error) => ColumnDefault::Error(error.0),
                }
            }
            Some(Token::Integer(integer)) => ColumnDefault::Value(Cell::Int(integer)),
            Some(Token::Real(real)) => ColumnDefault::Value(Cell::Real(real)),
            Some(Token::Text(raw)) => ColumnDefault::Value(Cell::Text(Arc::from(string_text(raw)))),
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("NULL") => {
                ColumnDefault::Value(Cell::Null)
            }
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("CURRENT_TIME") => {
                ColumnDefault::Clock(Clock::Time)
            }
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("CURRENT_DATE") => {
                ColumnDefault::Clock(Clock::Date)
            }
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("CURRENT_TIMESTAMP") => {
                ColumnDefault::Clock(Clock::Timestamp)
            }
            _ => return Err(self.unexpected()),
        };
        self.pos += 1;
        Ok(default)
    }
}

/// The time of one statement: the clock is read at the first `CURRENT_*` that it needs.
#[derive(Default)]
pub(super) struct Now(Option<i64>);

impl Now {
    /// The seconds since 1970-01-01 00:00:00 UTC.
    fn seconds(&mut self) -> Result<i64, Error> {
        if let Some(seconds) = self.0 {
            return Ok(seconds);
        }
        let seconds = clock()?;
        self.0 = Some(seconds);
        Ok(seconds)
    }
}

impl ColumnDefault {
    /// The value of the default for an `INSERT`, with the time `now` of the statement.
    pub(super) fn cell(&self, now: &mut Now) -> Result<Cell, Error> {
        match self {
            ColumnDefault::Value(cell) => Ok(cell.clone()),
            ColumnDefault::Error(error) => Err(Error(error.clone())),
            ColumnDefault::Clock(clock) => {
                let text = clock_text(now.seconds()?, *clock);
                Ok(Cell::Text(Arc::from(text)))
            }
        }
    }
}

/// The seconds since 1970-01-01 00:00:00 UTC on the clock of the machine.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn clock() -> Result<i64, Error> {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let since = since.map_err(|_| Error("the clock of the machine is before 1970".to_string()))?;
    i64::try_from(since.as_secs()).map_err(|_| Error("the clock is out of range".to_string()))
}

/// The browser build has no clock in the standard library of Rust: there `SystemTime::now`
/// stops the program. So `CURRENT_*` is an error there.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn clock() -> Result<i64, Error> {
    Err(Error(
        "CURRENT_TIME, CURRENT_DATE and CURRENT_TIMESTAMP are not supported in this build"
            .to_string(),
    ))
}

/// The text of `CURRENT_TIME`, `CURRENT_DATE` or `CURRENT_TIMESTAMP` for the UTC time
/// `seconds` since 1970: `HH:MM:SS`, `YYYY-MM-DD` or `YYYY-MM-DD HH:MM:SS`.
/// The date is `civil_from_days` of http://howardhinnant.github.io/date_algorithms.html, for
/// the proleptic Gregorian calendar that SQLite uses.
fn clock_text(seconds: i64, clock: Clock) -> String {
    let days = seconds.div_euclid(86_400);
    let second = seconds.rem_euclid(86_400);
    let time = format!(
        "{:02}:{:02}:{:02}",
        second / 3600,
        second / 60 % 60,
        second % 60
    );
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let date = format!("{year:04}-{month:02}-{day:02}");
    match clock {
        Clock::Time => time,
        Clock::Date => date,
        Clock::Timestamp => format!("{date} {time}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{check, check_database};
    use super::*;
    use crate::Database;

    // The texts of SQLite 3.46.1 for `SELECT datetime(<seconds>, 'unixepoch')`:
    // `docs/sqlite-measurements.md`, section `mod defaults`.
    #[test]
    fn clock_text_is_the_utc_time_in_the_forms_of_sqlite() {
        for (seconds, timestamp) in [
            (0, "1970-01-01 00:00:00"),
            (86_399, "1970-01-01 23:59:59"),
            (951_782_400, "2000-02-29 00:00:00"),
            (951_868_799, "2000-02-29 23:59:59"),
            (1_709_251_199, "2024-02-29 23:59:59"),
            (1_764_547_200, "2025-12-01 00:00:00"),
            (4_102_444_800, "2100-01-01 00:00:00"),
            (253_402_300_799, "9999-12-31 23:59:59"),
        ] {
            assert_eq!(clock_text(seconds, Clock::Timestamp), timestamp);
            assert_eq!(clock_text(seconds, Clock::Date), &timestamp[..10]);
            assert_eq!(clock_text(seconds, Clock::Time), &timestamp[11..]);
        }
    }

    // The answers of SQLite 3.46.1: `docs/sqlite-measurements.md`, section `mod defaults`.
    #[test]
    fn insert_that_leaves_out_a_column_gets_its_default() {
        check(&[
            (
                "CREATE TABLE t(a INTEGER DEFAULT 1, b INTEGER DEFAULT -2, c FLOAT DEFAULT +1.5, \
                 d TEXT DEFAULT 'it''s', e INTEGER DEFAULT NULL, f INTEGER DEFAULT (2 + 3), \
                 g INTEGER)",
                "",
            ),
            ("INSERT INTO t DEFAULT VALUES", ""),
            ("INSERT INTO t(g) VALUES (9)", ""),
            ("INSERT INTO t(g, a) SELECT 10, 11", ""),
            (
                "SELECT * FROM t",
                "1,-2,1.5,'it's',NULL,5,NULL | 1,-2,1.5,'it's',NULL,5,9 | \
                 11,-2,1.5,'it's',NULL,5,10",
            ),
            // The column stores the default as it stores each value: an integer in a FLOAT
            // column is a real number.
            (
                "CREATE TABLE u(a FLOAT DEFAULT 2, b INTEGER DEFAULT (1 + 2), c INTEGER)",
                "",
            ),
            ("INSERT INTO u(c) VALUES (1)", ""),
            ("SELECT a, b FROM u", "2.0,3"),
            // `PRIMARY KEY` and `DEFAULT` in each order, and the last of two `DEFAULT`s.
            (
                "CREATE TABLE v(a INTEGER DEFAULT 1 PRIMARY KEY, b INTEGER DEFAULT 2 DEFAULT 3)",
                "",
            ),
            ("INSERT INTO v(a) VALUES (1)", ""),
            ("SELECT a, b FROM v", "1,3"),
            ("CREATE TABLE w(a INTEGER DEFAULT - 1, b INTEGER)", ""),
            ("INSERT INTO w(b) VALUES (0)", ""),
            ("SELECT a FROM w", "-1"),
        ]);
    }

    #[test]
    fn error_of_a_default_expression_waits_for_an_insert_that_needs_it() {
        check(&[
            (
                "CREATE TABLE t(a INTEGER DEFAULT (abs(-9223372036854775807 - 1)), b INTEGER)",
                "",
            ),
            ("INSERT INTO t(b) VALUES (1)", "error: integer overflow"),
            // The default is computed one time before the rows, also for no row.
            (
                "INSERT INTO t(b) SELECT 1 FROM t",
                "error: integer overflow",
            ),
            ("INSERT INTO t VALUES (1, 1)", ""),
            ("SELECT * FROM t", "1,1"),
        ]);
    }

    // Ticket #239. SQLite finds an error of a name and of the number of values before the
    // statement runs, and then computes the default one time, also for no row. Of two
    // `DEFAULT`s the last one counts, also when the first one is an error. The answers of
    // SQLite 3.46.1: `docs/sqlite-measurements.md`, sections `insert` and `mod defaults`.
    #[test]
    fn error_of_a_name_or_of_a_width_comes_before_the_error_of_a_default() {
        check(&[
            (
                "CREATE TABLE t(a INTEGER DEFAULT (abs(-9223372036854775807 - 1)), b INTEGER, \
                 c INTEGER)",
                "",
            ),
            (
                "INSERT INTO t(b) SELECT nosuch FROM t",
                "error: no such column: nosuch",
            ),
            (
                "INSERT INTO t(b) SELECT 1, 2",
                "error: 2 values for 1 columns",
            ),
            (
                "INSERT INTO t(b) VALUES (1, 2)",
                "error: 2 values for 1 columns",
            ),
            (
                "INSERT INTO t(b, nosuch) VALUES (1, 2)",
                "error: table t has no column named nosuch",
            ),
            (
                "INSERT INTO t(b) SELECT 1 FROM nosuch",
                "error: no such table: nosuch",
            ),
            (
                "INSERT INTO t(b) SELECT 1 FROM t",
                "error: integer overflow",
            ),
            (
                "CREATE TABLE v3(a INTEGER DEFAULT (abs(-9223372036854775807 - 1)) DEFAULT 5, \
                 b INTEGER)",
                "",
            ),
            ("INSERT INTO v3(b) VALUES (1)", ""),
            ("SELECT a FROM v3", "5"),
            (
                "CREATE TABLE v4(a INTEGER DEFAULT 5 DEFAULT (abs(-9223372036854775807 - 1)), \
                 b INTEGER)",
                "",
            ),
            ("INSERT INTO v4(b) VALUES (1)", "error: integer overflow"),
            ("SELECT a FROM v4", ""),
        ]);
    }

    #[test]
    fn current_defaults_are_texts_of_the_clock() {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                (
                    "CREATE TABLE t(a TEXT DEFAULT CURRENT_DATE, b TEXT DEFAULT CURRENT_TIME, \
                     c TEXT DEFAULT CURRENT_TIMESTAMP, d INTEGER)",
                    "",
                ),
                ("INSERT INTO t(d) VALUES (1)", ""),
            ],
        );
        let rows = db.execute("SELECT a, b, c FROM t").unwrap();
        let texts: Vec<String> = rows[0]
            .iter()
            .map(|value| match value {
                crate::Value::Text(text) => text.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        let shape = |text: &str| -> String {
            text.chars()
                .map(|c| if c.is_ascii_digit() { '9' } else { c })
                .collect()
        };
        assert_eq!(shape(&texts[0]), "9999-99-99");
        assert_eq!(shape(&texts[1]), "99:99:99");
        assert_eq!(shape(&texts[2]), "9999-99-99 99:99:99");
        // The three come from one reading of the clock.
        assert!(
            texts[2] == format!("{} {}", texts[0], texts[1]),
            "{texts:?}"
        );
    }

    #[test]
    fn forms_of_a_default_that_sqlite_accepts_are_errors() {
        check(&[
            (
                "CREATE TABLE t(a INTEGER DEFAULT TRUE)",
                "error: unsupported syntax at Word(\"TRUE\")",
            ),
            (
                "CREATE TABLE t(a INTEGER DEFAULT x)",
                "error: unsupported syntax at Word(\"x\")",
            ),
            (
                "CREATE TABLE t(a INTEGER DEFAULT -'a')",
                "error: unsupported syntax at Text(\"a\")",
            ),
            // SQLite gives these errors too.
            (
                "CREATE TABLE t(a INTEGER DEFAULT abs(1))",
                "error: unsupported syntax at Word(\"abs\")",
            ),
            (
                "CREATE TABLE t(a INTEGER DEFAULT - - 1)",
                "error: unsupported syntax at Minus",
            ),
            (
                "CREATE TABLE t(a INTEGER DEFAULT (b), b INTEGER)",
                "error: unsupported syntax at Word(\"b\")",
            ),
            (
                "CREATE TABLE t(a INTEGER DEFAULT ((SELECT 1)))",
                "error: a subquery is not supported in this statement",
            ),
            // `changes()` changes, so its value is no value of the default.
            (
                "CREATE TABLE t(a INTEGER DEFAULT (changes()), b INTEGER)",
                "",
            ),
            (
                "INSERT INTO t(b) VALUES (1)",
                "error: changes() after a write statement that is an error is not supported",
            ),
        ]);
    }

    #[test]
    fn default_values_and_a_column_list_follow_sqlite() {
        check(&[
            (
                "CREATE TABLE p(a INTEGER PRIMARY KEY, b INTEGER DEFAULT 5)",
                "",
            ),
            (
                "INSERT INTO p(a) DEFAULT VALUES",
                "error: 0 values for 1 columns",
            ),
            (
                "INSERT INTO p DEFAULT VALUES",
                "error: DEFAULT VALUES on a table with an INTEGER PRIMARY KEY is not supported",
            ),
            (
                "INSERT INTO p DEFAULT VALUES 1",
                "error: unsupported syntax at Integer(1)",
            ),
            ("INSERT INTO p(a) VALUES (1)", ""),
            ("SELECT * FROM p", "1,5"),
        ]);
    }
}
