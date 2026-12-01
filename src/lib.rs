//! lekha: a SQL database that gives the same answers as SQLite.

#![forbid(unsafe_code)]

use std::fmt;

mod lexer;
mod select;

/// The version of this build.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// One SQL value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
}

/// The text of a real value, as `CAST ( <real> AS TEXT )` of SQLite gives it.
/// Returns `None` for a value that is not a finite number. The engine returns no such value.
/// The server and the page print a real value with this function.
/// The text has the first 15 digits of the number, rounded, with one digit or more after
/// the point, and an exponent when the power of ten of the first digit is below -4 or above 14.
/// Measurements: `docs/sqlite-measurements.md`, section `real_text`.
pub fn real_text(real: f64) -> Option<String> {
    if !real.is_finite() {
        return None;
    }
    if real == 0.0 {
        return Some("0.0".to_string());
    }
    let (digits, exponent) = text_digits(real.abs())?;
    Some(rounded_text(real < 0.0, digits, exponent))
}

/// The digits of a positive finite number that `real_text` rounds to 15 digits, and the power
/// of ten of the first digit. It gives 18 digits, or all 767 digits in the one case below.
/// The 18 digits of Rust are the exact number, rounded to the nearest 18 digits. The
/// rounding to 15 digits gives the same text for them as for the exact number, with one
/// exception: the 18 digits are a half of the 15th digit (`500` at the end) and the exact
/// number is below them. Only then the exact digits are needed.
fn text_digits(real: f64) -> Option<(Vec<u8>, i32)> {
    let (digits, exponent) = decimal_digits(real, SHORT_PRECISION)?;
    if digits.get(DIGITS..) == Some(&[5, 0, 0][..]) {
        return decimal_digits(real, EXACT_PRECISION);
    }
    Some((digits, exponent))
}

/// The number of digits that SQLite prints for a real number.
const DIGITS: usize = 15;

/// The digits after the point that `real_text` asks for first: 18 digits in all.
const SHORT_PRECISION: usize = DIGITS + 2;

/// A real number has 767 digits at most, so a text with this many digits after the point is
/// the exact number, not rounded.
const EXACT_PRECISION: usize = 766;

/// The digits of a positive finite number and the power of ten of the first digit.
/// The number is rounded to `precision` digits after the first one.
fn decimal_digits(real: f64, precision: usize) -> Option<(Vec<u8>, i32)> {
    let text = format!("{real:.precision$e}");
    let (mantissa, exponent) = text.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let digits: Vec<u8> = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect();
    Some((digits, exponent))
}

/// The text of the number with these digits, rounded to 15 digits as `real_text` says.
fn rounded_text(negative: bool, mut digits: Vec<u8>, mut exponent: i32) -> String {
    let round_up = digits.get(DIGITS).is_some_and(|digit| *digit >= 5);
    digits.truncate(DIGITS);
    if round_up {
        // Add 1 at the last digit. A carry out of the first digit makes the number `1` with
        // the next exponent.
        match digits.iter().rposition(|digit| *digit != 9) {
            Some(at) => {
                digits[at] += 1;
                digits.truncate(at + 1);
            }
            None => {
                digits = vec![1];
                exponent += 1;
            }
        }
    }
    while digits.len() > 1 && digits.last() == Some(&0) {
        digits.pop();
    }
    let digits: String = digits
        .iter()
        .map(|digit| char::from(b'0' + digit))
        .collect();
    let sign = if negative { "-" } else { "" };
    if !(-4..DIGITS as i32).contains(&exponent) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let exponent_sign = if exponent < 0 { '-' } else { '+' };
        format!(
            "{sign}{first}.{rest}e{exponent_sign}{:02}",
            exponent.unsigned_abs()
        )
    } else if exponent < 0 {
        let zeros = "0".repeat(exponent.unsigned_abs() as usize - 1);
        format!("{sign}0.{zeros}{digits}")
    } else {
        // The number of digits before the point.
        let whole = exponent.unsigned_abs() as usize + 1;
        if digits.len() <= whole {
            format!("{sign}{digits:0<whole$}.0")
        } else {
            let (before, after) = digits.split_at(whole);
            format!("{sign}{before}.{after}")
        }
    }
}

/// The reason why the database did not run a statement.
#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// The limits of a database, as `Database::limits` gives them and `Database::with_limits`
/// sets them. `None` is no limit. They are limits of this engine for the SQL of a stranger, not
/// limits of SQLite: `README.md`, section "The limits", has the rule of each one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// `Database::set_row_combination_limit`.
    pub row_combinations: Option<u64>,
    /// `Database::set_result_row_limit`.
    pub result_rows: Option<usize>,
    /// `Database::set_work_limit`.
    pub work: Option<u64>,
}

/// The limits of the public server (`server/`) and of the page (`site/wasm/`). Both take each
/// of their limits from here, so they cannot differ, and a script gives the same answer on both.
pub mod public {
    use crate::Limits;

    /// The longest SQL text of one request or one run, in bytes.
    pub const MAX_SQL_BYTES: usize = 2000;

    /// The limits of the new database of each request or run. The work limit stops each script
    /// of `MAX_SQL_BYTES` bytes that took more than 100 ms with no work limit in the
    /// measurements of ticket #218, and each example of the two pages runs under it.
    pub const LIMITS: Limits = Limits {
        row_combinations: Some(100_000),
        result_rows: Some(1000),
        work: Some(500_000),
    };
}

/// One database in memory. Its tables live in this value, and nothing is written to a file.
#[derive(Default)]
pub struct Database {
    tables: Vec<select::Table>,
    limits: select::Limits,
    transaction: select::Transaction,
}

impl Database {
    /// A database with no tables and no limit.
    pub fn new() -> Self {
        Self::default()
    }

    /// A database with no tables and the limits `limits`: each limit that is `Some` is set as
    /// its `set_` function sets it.
    pub fn with_limits(limits: Limits) -> Self {
        let mut database = Self::new();
        if let Some(limit) = limits.row_combinations {
            database.set_row_combination_limit(limit);
        }
        if let Some(limit) = limits.result_rows {
            database.set_result_row_limit(limit);
        }
        if let Some(limit) = limits.work {
            database.set_work_limit(limit);
        }
        database
    }

    /// The limits of this database.
    pub fn limits(&self) -> Limits {
        Limits {
            row_combinations: self.limits.combination_limit,
            result_rows: self.limits.result_row_limit,
            work: self.limits.work.limit,
        }
    }

    /// Runs one SQL statement and returns its result rows. A `SELECT` gives rows, and each
    /// other statement gives an empty list. The supported statements are `CREATE TABLE`,
    /// `CREATE INDEX`, `CREATE UNIQUE INDEX`, `INSERT`, `REPLACE`, `UPDATE`, `DELETE`,
    /// `DROP TABLE`, `DROP INDEX`, `SELECT`, `BEGIN`, `COMMIT`, `END` and `ROLLBACK`. Each
    /// other statement is an error.
    /// A `;` outside a string literal is an error. `execute_script` runs more than one
    /// statement. `README.md` lists the supported forms, expressions and transaction rules.
    pub fn execute(&mut self, sql: &str) -> Result<Vec<Vec<Value>>, Error> {
        select::execute_statement(
            &mut self.tables,
            &mut self.limits,
            &mut self.transaction,
            sql,
        )
    }

    /// Runs the statements of a script in order, with `;` between them, and returns the
    /// result rows of the last statement. One `;` after the last statement is allowed, and a
    /// text with no statement or an empty statement between two `;` is an error. The script
    /// stops at the first statement that is an error: the statements before it are done, and
    /// an open transaction stays open, as in SQLite. The error text then starts with
    /// `statement <n>: `, with `<n>` from 1, but not for a script of one statement.
    pub fn execute_script(&mut self, sql: &str) -> Result<Vec<Vec<Value>>, Error> {
        select::execute_script(
            &mut self.tables,
            &mut self.limits,
            &mut self.transaction,
            sql,
        )
    }

    /// True when a transaction is open: after a `BEGIN`, and before its `COMMIT`, `END` or
    /// `ROLLBACK`. A transaction can cover more than one call of `execute` and
    /// `execute_script`. `README.md`, section "Transactions", has the rules.
    pub fn in_transaction(&self) -> bool {
        self.transaction.is_open()
    }

    /// Sets the highest number of row combinations that the `SELECT`s of this database read.
    /// A new database has no limit. A `SELECT` reads one for each combination of one row of each
    /// table of its `FROM`, and so does each run of a subquery. The count adds up over each call.
    /// A run above the limit is an error before it reads a row. A statement that is an error
    /// adds nothing, and a `ROLLBACK` gives back nothing. A limit of this engine for the SQL of
    /// a stranger, not of SQLite: `README.md`, section "The limits", has each rule.
    pub fn set_row_combination_limit(&mut self, limit: u64) {
        self.limits.combination_limit = Some(limit);
    }

    /// Sets the highest number of units of work of all statements of this database.
    /// A new database has no limit. A unit is one row that a statement reads or writes, one
    /// operator, comparison, function call or element of a list that the engine computes, one
    /// entry of the undo log of a transaction, or one key of a primary key or a unique index.
    /// The units add up over the statements of a script and over each call, also the units of
    /// a statement that is an error, and a `ROLLBACK` gives back none. A statement that passes
    /// the limit is an error that names the limit, and it changes nothing. A limit of this
    /// engine for the SQL of a stranger, not of SQLite: `README.md`, section "The limits".
    pub fn set_work_limit(&mut self, limit: u64) {
        self.limits.work.limit = Some(limit);
    }

    /// Sets the highest number of rows in the result of one `SELECT` of this database.
    /// A new database has no limit.
    /// A `SELECT` whose result has more rows is an error that names the limit. With no
    /// `LIMIT` it stops at the first row above the limit. The limit holds for each `SELECT`
    /// of a script. It counts the rows of the result of a statement after its `LIMIT` and
    /// `OFFSET`, and not the rows of a subquery.
    /// This is a limit of the engine for a caller that runs the SQL of a stranger. SQLite has
    /// no such limit.
    pub fn set_result_row_limit(&mut self, limit: usize) {
        self.limits.result_row_limit = Some(limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }

    #[test]
    fn execute_returns_one_row() {
        let mut db = Database::new();
        let rows = db.execute("SELECT 1 + 2 AS a, 4 / 0").unwrap();
        assert_eq!(rows, [[Value::Integer(3), Value::Null]]);
        // Measured on SQLite 3.46.1: a new database gives "no such table: t".
        let error = db.execute("SELECT 1 FROM t").unwrap_err();
        assert_eq!(error.to_string(), "no such table: t");
        let rows = db.execute("SELECT CAST(7 AS REAL) / 2, AVG(1)").unwrap();
        assert_eq!(rows, [[Value::Real(3.5), Value::Real(1.0)]]);
    }

    /// The rows of a script as text, or `error: <text>`.
    fn script(db: &mut Database, sql: &str) -> String {
        match db.execute_script(sql) {
            Ok(rows) => format!("{rows:?}"),
            Err(error) => format!("error: {error}"),
        }
    }

    #[test]
    fn script_runs_its_statements_in_order_and_gives_the_rows_of_the_last() {
        let mut db = Database::new();
        let rows = db
            .execute_script(
                "CREATE TABLE t(a INTEGER, b INTEGER);\n\
                 INSERT INTO t VALUES(1, 10), (2, 20);\n\
                 INSERT INTO t VALUES(3, 30);\n\
                 SELECT a, b FROM t WHERE b > 10",
            )
            .unwrap();
        assert_eq!(
            rows,
            [
                [Value::Integer(2), Value::Integer(20)],
                [Value::Integer(3), Value::Integer(30)]
            ]
        );
        // The rows of a statement that is not the last one are not in the answer.
        assert_eq!(
            script(&mut db, "SELECT a FROM t; SELECT 7"),
            "[[Integer(7)]]"
        );
        // The last statement gives no rows.
        assert_eq!(
            script(&mut db, "SELECT 7; INSERT INTO t VALUES(4, 40)"),
            "[]"
        );
        // One statement is a script too, and the tables stay in the database after a script.
        assert_eq!(
            script(&mut db, "SELECT b FROM t WHERE a = 4"),
            "[[Integer(40)]]"
        );
    }

    #[test]
    fn script_allows_one_semicolon_after_the_last_statement() {
        let mut db = Database::new();
        for sql in [
            "SELECT 1;",
            "SELECT 1 ;\n",
            " SELECT 2;SELECT 1; \t\r\n",
            "SELECT 2\n;\nSELECT 1\n;",
        ] {
            assert_eq!(script(&mut db, sql), "[[Integer(1)]]", "{sql:?}");
        }
        // Two are an empty statement between two `;`.
        assert_eq!(
            script(&mut db, "SELECT 1;;"),
            "error: statement 2: the statement is empty"
        );
    }

    #[test]
    fn script_with_no_statement_is_an_error() {
        let mut db = Database::new();
        for sql in ["", " ", "\n\t", ";", " ; ", ";;", " ;\n; "] {
            assert_eq!(
                script(&mut db, sql),
                "error: the script has no statement",
                "{sql:?}"
            );
        }
    }

    #[test]
    fn empty_statement_between_two_semicolons_is_an_error() {
        let mut db = Database::new();
        for (sql, number) in [
            ("SELECT 1;; SELECT 2", 2),
            ("SELECT 1; ; SELECT 2;", 2),
            ("SELECT 1;\n\n;SELECT 2", 2),
            ("SELECT 1; SELECT 2;;", 3),
            ("; SELECT 1", 1),
            (";; SELECT 1", 1),
        ] {
            assert_eq!(
                script(&mut db, sql),
                format!("error: statement {number}: the statement is empty"),
                "{sql:?}"
            );
        }
        // The statements before the empty one ran.
        assert_eq!(
            script(&mut db, "CREATE TABLE e(a INTEGER);; SELECT 1"),
            "error: statement 2: the statement is empty"
        );
        assert_eq!(script(&mut db, "SELECT a FROM e"), "[]");
    }

    #[test]
    fn script_stops_at_the_first_error_and_names_the_statement() {
        let mut db = Database::new();
        assert_eq!(
            script(
                &mut db,
                "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); SELECT b FROM t; \
                 INSERT INTO t VALUES(2); SELECT nosuch FROM t"
            ),
            "error: statement 3: no such column: b"
        );
        // The statements 1 and 2 ran, and the statement 4 did not.
        assert_eq!(script(&mut db, "SELECT a FROM t"), "[[Integer(1)]]");
        assert_eq!(
            script(&mut db, "SELECT 1 FROM u; SELECT 2"),
            "error: statement 1: no such table: u"
        );
        assert_eq!(
            script(&mut db, "SELECT 1; SELECT 2 FROM u;"),
            "error: statement 2: no such table: u"
        );
        // A byte number is the place in the whole script: the `?` is byte 12.
        assert_eq!(
            script(&mut db, "SELECT 1; S ?; SELECT 2"),
            "error: statement 2: unsupported character at byte 12"
        );
        // An error of a later statement does not come before its turn.
        assert_eq!(
            script(&mut db, "SELECT x; SELECT 'a'; ;"),
            "error: statement 1: unsupported syntax at Word(\"x\")"
        );
        // A script with one statement has the error of `execute`.
        for sql in ["SELECT 1 FROM u", "SELECT 1 FROM u;", "SELECT 1 +", "1"] {
            let one = sql.trim_end_matches(';');
            assert_eq!(
                script(&mut db, sql),
                format!("error: {}", db.execute(one).unwrap_err()),
                "{sql}"
            );
        }
        assert_eq!(
            script(&mut db, "SELECT 1 FROM u;"),
            "error: no such table: u"
        );
    }

    // A `;` inside a string literal ends a statement too, so the statement before it ends
    // inside the literal. SQLite 3.46.1 stores the text `a;b` for the first statement.
    #[test]
    fn semicolon_inside_a_string_literal_ends_a_statement() {
        let mut db = Database::new();
        assert_eq!(script(&mut db, "CREATE TABLE q(a TEXT)"), "[]");
        assert_eq!(
            script(&mut db, "INSERT INTO q VALUES('a;b'); SELECT a FROM q"),
            "error: statement 1: the string literal at byte 21 has no end"
        );
        assert_eq!(
            script(&mut db, "INSERT INTO q VALUES('a;b')"),
            "error: statement 1: the string literal at byte 21 has no end"
        );
        assert_eq!(script(&mut db, "SELECT a FROM q"), "[]");
        // `execute` takes the same text as one statement, and a text with no `;` works
        // in a script.
        assert!(db.execute("INSERT INTO q VALUES('a;b')").is_ok());
        assert_eq!(
            script(&mut db, "INSERT INTO q VALUES('it''s'); SELECT a FROM q"),
            "[[Text(\"a;b\")], [Text(\"it's\")]]"
        );
    }

    #[test]
    fn execute_runs_one_statement_and_a_semicolon_is_an_error() {
        let mut db = Database::new();
        // The texts of before `execute_script`: `execute` does not change.
        for sql in ["SELECT 1;", "SELECT 1; SELECT 2", ";"] {
            let at = sql.find(';').unwrap();
            assert_eq!(
                db.execute(sql).unwrap_err().to_string(),
                format!("unsupported character at byte {at}"),
                "{sql}"
            );
        }
        assert_eq!(
            db.execute("").unwrap_err().to_string(),
            db.execute(" ").unwrap_err().to_string()
        );
        assert_eq!(db.execute("SELECT 1").unwrap(), [[Value::Integer(1)]]);
    }

    /// A database with a table `d` of 10 rows.
    fn ten_rows() -> Database {
        let mut db = Database::new();
        db.execute_script(
            "CREATE TABLE d(a INTEGER); \
             INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)",
        )
        .unwrap();
        db
    }

    #[test]
    fn new_database_has_no_limit() {
        // 100,000 row combinations, and a result of 10,000 rows.
        let mut db = ten_rows();
        let rows = db.execute("SELECT 1 FROM d, d, d, d, d WHERE 0").unwrap();
        assert!(rows.is_empty());
        assert_eq!(
            db.execute("SELECT 1 FROM d, d, d, d").unwrap().len(),
            10_000
        );
    }

    #[test]
    fn row_combination_limit_adds_up_over_the_statements_of_a_script() {
        let too_many = |reads: u32, before: u32| {
            format!(
                "too many row combinations: this SELECT reads {reads}, the statements before \
                 it read {before}, and the limit is 1500"
            )
        };
        let mut db = ten_rows();
        db.set_row_combination_limit(1500);
        // Each SELECT reads 1,000 row combinations. One is below the limit, and two in one
        // script are above it.
        let select = "SELECT 1 FROM d, d, d WHERE 0";
        assert_eq!(
            script(&mut db, &format!("{select}; SELECT 5")),
            "[[Integer(5)]]"
        );
        let mut db = ten_rows();
        db.set_row_combination_limit(1500);
        assert_eq!(
            script(&mut db, &format!("{select}; {select}; SELECT 5")),
            format!("error: statement 2: {}", too_many(1000, 1000))
        );
        // The count adds up over the calls of `execute_script` too: nothing sets it back.
        assert_eq!(
            script(&mut db, "SELECT 1 FROM d, d; SELECT 1 FROM d, d, d"),
            format!("error: statement 2: {}", too_many(1000, 1100))
        );
        // A SELECT that fits the rest still runs: 1,100 and 4 times 100 are exactly the limit.
        let hundred = "SELECT 1 FROM d, d WHERE 0";
        assert_eq!(
            script(
                &mut db,
                &format!("{hundred}; {hundred}; {hundred}; {hundred}; SELECT 9")
            ),
            "[[Integer(9)]]"
        );
        assert_eq!(
            script(&mut db, "SELECT a FROM d"),
            format!("error: {}", too_many(10, 1500))
        );
    }

    #[test]
    fn row_combination_limit_adds_up_over_the_calls_of_execute() {
        let mut db = ten_rows();
        db.set_row_combination_limit(250);
        // 100 and 100, and the third 100 is above 250.
        for _ in 0..2 {
            assert_eq!(db.execute("SELECT 1 FROM d, d").unwrap().len(), 100);
        }
        assert_eq!(
            db.execute("SELECT 1 FROM d, d").unwrap_err().to_string(),
            "too many row combinations: this SELECT reads 100, the statements before it read \
             200, and the limit is 250"
        );
        // The SELECT that is an error read nothing, so 50 more still fit.
        for _ in 0..5 {
            assert_eq!(db.execute("SELECT a FROM d").unwrap().len(), 10);
        }
        assert_eq!(
            db.execute("SELECT a FROM d").unwrap_err().to_string(),
            "too many row combinations: this SELECT reads 10, the statements before it read \
             250, and the limit is 250"
        );
        // A statement that reads no table still works, and so does a new database.
        assert_eq!(db.execute("SELECT 1").unwrap(), [[Value::Integer(1)]]);
        assert_eq!(db.execute("INSERT INTO d VALUES(10)").unwrap().len(), 0);
        assert_eq!(ten_rows().execute("SELECT a FROM d").unwrap().len(), 10);
    }

    #[test]
    fn select_above_the_row_combination_limit_stops_before_it_reads() {
        let mut db = ten_rows();
        db.set_row_combination_limit(100_000);
        // 10 to the power 30 row combinations. A SELECT that reads them does not end.
        let from = vec!["d"; 30].join(", ");
        let error = db.execute(&format!("SELECT 1 FROM {from}")).unwrap_err();
        assert!(
            error.to_string().starts_with("too many row combinations: "),
            "{error}"
        );
        assert!(
            error.to_string().ends_with("the limit is 100000"),
            "{error}"
        );
    }

    #[test]
    fn result_row_limit_is_an_error_that_names_the_limit() {
        let mut db = ten_rows();
        db.set_result_row_limit(10);
        assert_eq!(db.execute("SELECT a FROM d").unwrap().len(), 10);
        assert_eq!(
            db.execute("SELECT 1 FROM d, d").unwrap_err().to_string(),
            "the result has more than 10 rows"
        );
        // The limit holds for each SELECT of a script.
        assert_eq!(
            script(&mut db, "SELECT 1 FROM d, d; SELECT 1"),
            "error: statement 1: the result has more than 10 rows"
        );
    }

    #[test]
    fn tables_live_in_the_database_value() {
        let mut db = Database::new();
        let none: [[Value; 0]; 0] = [];
        assert_eq!(
            db.execute("CREATE TABLE t(a INTEGER, b INTEGER)").unwrap(),
            none
        );
        assert_eq!(db.execute("SELECT * FROM t").unwrap(), none);
        assert_eq!(
            db.execute("INSERT INTO t VALUES(1, NULL), (2, 3)").unwrap(),
            none
        );
        assert_eq!(
            db.execute("SELECT b, a FROM t WHERE a > 0").unwrap(),
            [
                [Value::Null, Value::Integer(1)],
                [Value::Integer(3), Value::Integer(2)]
            ]
        );
        assert_eq!(
            db.execute("SELECT * FROM u").unwrap_err().to_string(),
            "no such table: u"
        );
        // A new database has no tables.
        assert!(Database::new().execute("SELECT * FROM t").is_err());
        let error = Database::default()
            .execute("INSERT INTO t VALUES(1, 2)")
            .unwrap_err();
        assert_eq!(error.to_string(), "no such table: t");
    }

    /// The one value of `SELECT <expr>`, as a real number.
    fn real(expr: &str) -> f64 {
        let sql = format!("SELECT {expr}");
        match Database::new().execute(&sql).as_deref() {
            Ok([row]) => match row[..] {
                [Value::Real(real)] => real,
                _ => panic!("{sql}: {row:?}"),
            },
            other => panic!("{sql}: {other:?}"),
        }
    }

    // Each text is the answer of SQLite 3.46.1 for `SELECT CAST(<expr> AS TEXT)`.
    #[test]
    fn real_text_is_the_text_of_sqlite() {
        let big = "CAST(9223372036854775807 AS REAL)";
        let big6 = [big; 6].join(" * ");
        let big16 = [big; 16].join(" * ");
        let e9 = "CAST(1000000000 AS REAL)";
        for (expr, want) in [
            ("CAST(1 AS REAL)", "1.0"),
            ("CAST(0 AS REAL)", "0.0"),
            ("0 * - CAST(1 AS REAL)", "0.0"),
            ("- CAST(0 AS REAL)", "0.0"),
            ("CAST(12 AS REAL)", "12.0"),
            ("CAST(1200 AS REAL)", "1200.0"),
            ("CAST(7 AS REAL) / 2", "3.5"),
            ("- CAST(7 AS REAL) / 2", "-3.5"),
            ("CAST(5 AS REAL) / 4", "1.25"),
            ("CAST(1 AS REAL) / 2", "0.5"),
            ("CAST(1 AS REAL) / 10", "0.1"),
            ("CAST(1 AS REAL) / 3", "0.333333333333333"),
            ("CAST(2 AS REAL) / 3", "0.666666666666667"),
            ("- CAST(1 AS REAL) / 3", "-0.333333333333333"),
            ("CAST(1 AS REAL) / 7", "0.142857142857143"),
            ("CAST(100 AS REAL) / 3", "33.3333333333333"),
            ("CAST(1 AS REAL) / 10 + CAST(2 AS REAL) / 10", "0.3"),
            ("CAST(123456789 AS REAL) / 1000", "123456.789"),
            (
                "CAST(314159265358979 AS REAL) / 100000000000000",
                "3.14159265358979",
            ),
            (
                "CAST(271828182845904523 AS REAL) / 100000000000000000",
                "2.71828182845905",
            ),
            ("CAST(4503599627370497 AS REAL) / 4503599627370496", "1.0"),
            // The last number without an exponent, and the first one with it.
            ("CAST(100000000000000 AS REAL)", "100000000000000.0"),
            ("CAST(123456789012345 AS REAL)", "123456789012345.0"),
            ("CAST(999999999999999 AS REAL)", "999999999999999.0"),
            ("CAST(999999999999999 AS REAL) / 10", "99999999999999.9"),
            ("CAST(9007199254740991 AS REAL) / 1000", "9007199254740.99"),
            ("CAST(1000000000000000 AS REAL)", "1.0e+15"),
            ("CAST(1999999999999999 AS REAL) / 2", "1.0e+15"),
            ("CAST(1234567890123456 AS REAL)", "1.23456789012346e+15"),
            ("CAST(9007199254740991 AS REAL)", "9.00719925474099e+15"),
            ("CAST(9999999999999999 AS REAL)", "1.0e+16"),
            ("CAST(10000000000000000 AS REAL)", "1.0e+16"),
            ("CAST(123456789012345678 AS REAL)", "1.23456789012346e+17"),
            ("CAST(9223372036854775807 AS REAL)", "9.22337203685478e+18"),
            (
                "CAST(-9223372036854775807 - 1 AS REAL)",
                "-9.22337203685478e+18",
            ),
            // A 16th digit that is exactly a half rounds up.
            ("CAST(1000000000000005 AS REAL)", "1.00000000000001e+15"),
            ("CAST(1000000000000015 AS REAL)", "1.00000000000002e+15"),
            ("CAST(1000000000000025 AS REAL)", "1.00000000000003e+15"),
            ("CAST(1000000000000035 AS REAL)", "1.00000000000004e+15"),
            ("CAST(1000000000000045 AS REAL)", "1.00000000000005e+15"),
            ("- CAST(1000000000000025 AS REAL)", "-1.00000000000003e+15"),
            ("CAST(8000000000000065 AS REAL)", "8.00000000000007e+15"),
            ("CAST(8000000000000075 AS REAL)", "8.00000000000008e+15"),
            ("CAST(1000000000000024 AS REAL)", "1.00000000000002e+15"),
            ("CAST(1000000000000026 AS REAL)", "1.00000000000003e+15"),
            ("CAST(1000000000000025 AS REAL) / 10", "100000000000003.0"),
            ("CAST(1000000000000035 AS REAL) / 10", "100000000000004.0"),
            // Small numbers.
            ("CAST(1 AS REAL) / 1000", "0.001"),
            ("CAST(1 AS REAL) / 10000", "0.0001"),
            ("CAST(1 AS REAL) / 100000", "1.0e-05"),
            ("CAST(15 AS REAL) / 1000000", "1.5e-05"),
            ("CAST(1 AS REAL) / 3 / 10000", "3.33333333333333e-05"),
            ("CAST(1 AS REAL) / 3 / 100000", "3.33333333333333e-06"),
            ("- CAST(1 AS REAL) / 8 / 1000000", "-1.25e-07"),
            (
                "CAST(1 AS REAL) / 9223372036854775807",
                "1.0842021724855e-19",
            ),
            // An exponent of three digits, and the smallest numbers.
            (big6.as_str(), "6.15656346818664e+113"),
            (&format!("1 / ({big6})"), "1.62428277588202e-114"),
            (&[e9; 11].join(" * "), "1.0e+99"),
            (&format!("{} * 10", [e9; 11].join(" * ")), "1.0e+100"),
            (&[e9; 12].join(" * "), "1.0e+108"),
            (big16.as_str(), "2.74306203439684e+303"),
            (&format!("1 / ({big16})"), "3.6455610097782e-304"),
            (
                &format!("1 / ({big16}) / 9223372036854775807"),
                "3.95252516672997e-323",
            ),
            (
                &format!("1 / ({big16}) / 9223372036854775807 / 9223372036854775807"),
                "0.0",
            ),
        ] {
            assert_eq!(real_text(real(expr)).as_deref(), Some(want), "{expr}");
        }
        // SQLite has `Inf` for an infinity. The engine returns no such value.
        for real in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(real_text(real), None);
        }
    }

    /// The text of a positive finite number from its exact digits. It never uses the 18 digits.
    fn exact_text(real: f64) -> String {
        let (digits, exponent) = decimal_digits(real, EXACT_PRECISION).unwrap();
        rounded_text(false, digits, exponent)
    }

    // `real_text` formats 18 digits, and all 767 digits only for 18 digits with `500` at the
    // end. This test fails when each number gets the 767 digits again, which is the slow path
    // that a review finding of ticket #45 removed.
    #[test]
    fn real_text_formats_18_digits_when_they_are_enough() {
        let short = SHORT_PRECISION + 1;
        let exact = EXACT_PRECISION + 1;
        assert_eq!((short, exact), (18, 767));
        for (real, want) in [
            (1.0, short),
            (3.5, short),
            (1.0 / 3.0, short),
            (2.0 / 3.0, short),
            (1.0e100, short),
            (9223372036854775807.0, short),
            (f64::MAX, short),
            (f64::MIN_POSITIVE, short),
            (f64::from_bits(1), short),
            // The 16th digit is next to a half, and the 18 digits show that.
            (1000000000000024.0, short),
            (1000000000000026.0, short),
            // The 18 digits are a half of the 15th digit.
            (1000000000000005.0, exact),
            (1000000000000025.0, exact),
            (8000000000000075.0, exact),
        ] {
            let (digits, _) = text_digits(real).unwrap();
            assert_eq!(digits.len(), want, "{real:e}");
        }
    }

    // `real_text` reads 18 digits and not the exact number. Its text is the same.
    #[test]
    fn real_text_of_18_digits_is_the_text_of_the_exact_number() {
        let check = |real: f64| {
            if real.is_finite() && real > 0.0 {
                assert_eq!(real_text(real), Some(exact_text(real)), "{real:e}");
                assert_eq!(
                    real_text(-real),
                    Some(format!("-{}", exact_text(real))),
                    "{real:e}"
                );
            }
        };
        // Numbers at a half of the 15th digit, and the numbers next to them.
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            state >> 11
        };
        for _ in 0..200 {
            let half = (next() % 900_000_000_000_000 + 100_000_000_000_000) * 10 + 5;
            let mut scale = 1.0;
            for _ in 0..24 {
                for real in [half as f64 / scale, half as f64 * scale] {
                    check(real);
                    check(f64::from_bits(real.to_bits() + 1));
                    check(f64::from_bits(real.to_bits() - 1));
                }
                scale *= 10.0;
            }
        }
        // Numbers of each size: each bit pattern is a number, also the smallest ones.
        for _ in 0..5000 {
            check(f64::from_bits(next() << 11 >> 1));
        }
        check(f64::MIN_POSITIVE);
        check(f64::from_bits(1));
        check(f64::MAX);
    }

    // Ticket #218: the work limit, one budget of units of work for all statements.

    /// The units of work of the statements of `sql` on `db`, which must all work.
    fn units_ok(db: &mut Database, sql: &str) -> u64 {
        let before = db.limits.work.done();
        if let Err(error) = db.execute_script(sql) {
            panic!("{sql}: {error}");
        }
        db.limits.work.done() - before
    }

    /// The text of the error of the work limit with these numbers.
    fn too_much(before: u64, limit: u64) -> String {
        format!(
            "too much work: the statements before this one did {before} units of work, and this \
             one passes the work limit of {limit} units"
        )
    }

    // Each count follows a rule of `README.md`, section "The limits".
    #[test]
    fn work_counts_one_unit_for_each_row_operator_entry_and_key() {
        let mut db = ten_rows();
        // A row combination that a SELECT reads, and one unit for each operator of each row.
        for (sql, units) in [
            ("SELECT a FROM d", 10),
            ("SELECT a + 1 FROM d", 20),
            ("SELECT a FROM d WHERE a + 1 > 5", 30),
            // The IN, and each element that it computes: 3 for each row, as no row is 1, 2
            // or 3 in a constant list of 3 elements, of which SQLite computes each one.
            ("SELECT a FROM d WHERE a IN (21, 22, 23)", 50),
            // The aggregate function, one time for each row.
            ("SELECT count(*) FROM d", 20),
            // Each row that a GROUP BY, a DISTINCT or a sort takes.
            ("SELECT a FROM d GROUP BY a", 20),
            ("SELECT DISTINCT a FROM d", 20),
            ("SELECT a FROM d ORDER BY a", 20),
            ("SELECT a FROM d ORDER BY a LIMIT 3", 20),
            // A CASE, and each WHEN that it tests: the CASE stops at the first WHEN.
            ("SELECT CASE WHEN 1 THEN 2 WHEN 3 THEN 4 END", 2),
            // A literal, a column and a statement with no row are no work.
            ("SELECT 1", 0),
        ] {
            assert_eq!(units_ok(&mut db, sql), units, "{sql}");
        }
        // The rows that INSERT writes, and the row combinations of its SELECT.
        units_ok(&mut db, "CREATE TABLE e(a INTEGER)");
        assert_eq!(units_ok(&mut db, "INSERT INTO e VALUES (1), (2)"), 2);
        assert_eq!(units_ok(&mut db, "INSERT INTO e SELECT a FROM d"), 20);
        // DELETE reads no row when its WHERE keeps none before the rows, each row of the
        // table with a WHERE that it computes for each row, and each row it removes with none.
        assert_eq!(units_ok(&mut db, "DELETE FROM e WHERE 0"), 0);
        assert_eq!(units_ok(&mut db, "DELETE FROM e WHERE a = 1"), 24);
        assert_eq!(units_ok(&mut db, "DELETE FROM e"), 10);
        // UPDATE reads each row, computes each value and writes each row.
        units_ok(&mut db, "INSERT INTO e SELECT a FROM d");
        assert_eq!(units_ok(&mut db, "UPDATE e SET a = a + 1"), 30);
        // A unique index: CREATE UNIQUE INDEX reads each row, and an index that is not unique
        // reads none. Each statement that changes rows counts the keys of the index.
        assert_eq!(units_ok(&mut db, "CREATE UNIQUE INDEX ea ON e(a)"), 10);
        assert_eq!(units_ok(&mut db, "CREATE INDEX eb ON e(a)"), 0);
        // 10 rows read, 10 comparisons, and the key of each of the 9 rows that stay.
        assert_eq!(units_ok(&mut db, "DELETE FROM e WHERE a = 1"), 29);
        // 9 rows read, the 9 keys of the draft, 9 values and 9 checks, and the 9 rows that it
        // writes with the key that each one removes and adds.
        assert_eq!(units_ok(&mut db, "UPDATE e SET a = a + 100"), 63);
        // 2 rows, their 2 keys, and the entry of the undo log of the open transaction.
        assert_eq!(units_ok(&mut db, "BEGIN"), 0);
        assert_eq!(units_ok(&mut db, "INSERT INTO e VALUES (500), (501)"), 5);
        // 11 rows read, 11 comparisons, the 10 keys that stay, and 1 row into the undo log.
        assert_eq!(units_ok(&mut db, "DELETE FROM e WHERE a = 500"), 33);
        // The undo of the DELETE puts back 1 row and its key, and the undo of the INSERT
        // removes 2 rows and their keys.
        assert_eq!(units_ok(&mut db, "ROLLBACK"), 6);
        assert_eq!(units_ok(&mut db, "BEGIN; COMMIT"), 0);
    }

    #[test]
    fn statement_above_the_work_limit_is_an_error_that_changes_nothing() {
        // The 10 rows of `ten_rows` are 10 units before the limit is set.
        let mut db = ten_rows();
        db.set_work_limit(45);
        assert_eq!(
            script(&mut db, "SELECT a FROM d WHERE a < 1"),
            "[[Integer(0)]]"
        );
        // 10 row combinations fit, and the 10 rows that the INSERT writes do not.
        assert_eq!(
            script(&mut db, "INSERT INTO d SELECT a FROM d"),
            format!("error: {}", too_much(30, 45))
        );
        // The work of a statement that is an error stays, so the next one is an error too, also
        // in a later call: the statements before it did 50 units.
        assert_eq!(
            script(&mut db, "SELECT a FROM d"),
            format!("error: {}", too_much(50, 45))
        );
        // The INSERT added no row.
        db.set_work_limit(u64::MAX);
        assert_eq!(script(&mut db, "SELECT count(*) FROM d"), "[[Integer(10)]]");
    }

    #[test]
    fn work_limit_stops_a_where_inside_its_rows() {
        // 10,000 row combinations and a WHERE of 200 operators: 2,010,000 units with no limit.
        let mut db = ten_rows();
        let filter = vec!["a.a"; 201].join(" + ");
        let sql = format!("SELECT count(*) FROM d AS a, d AS b, d AS c, d AS e WHERE {filter} > 0");
        db.set_work_limit(100_000);
        let error = db.execute(&sql).unwrap_err().to_string();
        assert_eq!(error, too_much(10, 100_000));
        // It stopped at the first row combination above the limit: one WHERE more at most.
        let done = db.limits.work.done();
        assert!(done > 100_000 && done <= 100_000 + 201, "{done}");
    }

    #[test]
    fn work_adds_up_over_a_script_and_a_rollback_gives_none_back() {
        let mut db = ten_rows();
        db.set_work_limit(100);
        // The INSERT reads 10 row combinations and writes 10 rows and 1 entry of the undo log,
        // the ROLLBACK removes the 10 rows, and the SELECT reads 10 with 10 calls of count.
        assert_eq!(
            script(
                &mut db,
                "BEGIN; INSERT INTO d SELECT a FROM d; ROLLBACK; SELECT count(*) FROM d"
            ),
            "[[Integer(10)]]"
        );
        assert_eq!(db.limits.work.done(), 10 + 21 + 10 + 20);
        // The ROLLBACK gave back no unit: 39 are left, and 100 row combinations are an error.
        assert_eq!(
            script(&mut db, "SELECT 1 FROM d, d AS e"),
            format!("error: {}", too_much(61, 100))
        );
    }

    // Ticket #210: inside a transaction, a statement that is an error changes nothing and the
    // transaction stays open. That holds for the error of the work limit too.
    #[test]
    fn work_limit_inside_a_transaction_keeps_the_transaction_open() {
        // The INSERT is 2 units: 1 row and 1 entry of the undo log. The DELETE reads 11 rows,
        // and its WHERE passes the limit.
        let mut db = ten_rows();
        db.set_work_limit(30);
        assert_eq!(
            script(
                &mut db,
                "BEGIN; INSERT INTO d VALUES (10); DELETE FROM d WHERE a > 5"
            ),
            format!("error: statement 3: {}", too_much(12, 30))
        );
        assert!(db.in_transaction());
        db.set_work_limit(u64::MAX);
        assert_eq!(script(&mut db, "SELECT count(*) FROM d"), "[[Integer(11)]]");
        // A ROLLBACK above the limit is an error before it changes a table, as a log that
        // does not fit is: the transaction stays open, and the row is still there.
        let done = db.limits.work.done();
        db.set_work_limit(done);
        assert_eq!(
            script(&mut db, "ROLLBACK"),
            format!("error: {}", too_much(done, done))
        );
        assert!(db.in_transaction());
        db.set_work_limit(u64::MAX);
        assert_eq!(
            script(&mut db, "ROLLBACK; SELECT count(*) FROM d"),
            "[[Integer(10)]]"
        );
    }

    #[test]
    fn database_gives_its_limits_and_takes_them_in_one_call() {
        assert_eq!(Database::new().limits(), Limits::default());
        let db = Database::with_limits(public::LIMITS);
        assert_eq!(db.limits(), public::LIMITS);
        assert_eq!(
            public::LIMITS,
            Limits {
                row_combinations: Some(100_000),
                result_rows: Some(1000),
                work: Some(500_000),
            }
        );
        assert_eq!(public::MAX_SQL_BYTES, 2000);
    }

    /// The digits 0 to 9 in the table `d`.
    const DIGITS: &str =
        "CREATE TABLE d(a INTEGER);INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9);";

    /// Five times the table `d` in a `FROM`: 100,000 row combinations.
    const FIVE: &str = "d AS x,d AS y,d AS z,d AS v,d AS w";

    /// `DIGITS`, the table `s(a INTEGER)` with the values 0 to 999, and the table `t(a INTEGER)`
    /// with the values 0 to `rows - 1`, for `rows` a multiple of 1,000. The rows of `t` come
    /// 1,000 at a time: the `SELECT` of an `INSERT` has the limit of 1,000 result rows.
    fn table_t(rows: usize) -> String {
        let mut sql = format!(
            "{DIGITS}CREATE TABLE s(a INTEGER);INSERT INTO s SELECT x.a*100+y.a*10+z.a \
             FROM d AS x,d AS y,d AS z;CREATE TABLE t(a INTEGER);"
        );
        for k in 0..rows / 1000 {
            sql.push_str(&format!("INSERT INTO t SELECT a+{} FROM s;", k * 1000));
        }
        sql
    }

    /// `head`, then the statements of `more` in order up to the last one that fits 2,000 bytes.
    fn fill(head: String, more: impl Iterator<Item = String>) -> String {
        let mut sql = head;
        for statement in more {
            if sql.len() + statement.len() > public::MAX_SQL_BYTES {
                break;
            }
            sql.push_str(&statement);
        }
        sql
    }

    /// The same statement as often as it fits.
    fn again(head: String, statement: &str) -> String {
        fill(head, std::iter::repeat(statement.to_string()))
    }

    /// The scripts of the table of ticket #218, made again from their descriptions, each with
    /// its name. The first three took more than 100 ms with no work limit on the runner's Mac.
    fn scripts_of_ticket_218() -> Vec<(&'static str, String)> {
        let indexes = |count: usize, name: &str| -> String {
            (1..=count)
                .map(|i| format!("CREATE UNIQUE INDEX {name}{i} ON t(a);"))
                .collect()
        };
        let thousand = table_t(0);
        let nested = (2..=9).rev().fold(String::new(), |inner, level| {
            let more = if inner.is_empty() {
                String::new()
            } else {
                format!(" AND {inner}>=0")
            };
            format!(
                "(SELECT count(*) FROM e AS l{level} WHERE l{level}.a+l{}.a>=0{more})",
                level - 1
            )
        });
        vec![
            (
                "20 unique indexes on 16,000 rows, then DELETE of one row as often as fits",
                fill(
                    format!("{}{}", table_t(16_000), indexes(20, "i")),
                    (1..).map(|n| format!("DELETE FROM t WHERE a={n};")),
                ),
            ),
            (
                "30 unique indexes on an empty table, then 22 INSERT ... SELECT of 1,000 rows",
                format!(
                    "{thousand}{}{}",
                    indexes(30, "u"),
                    (1..=22)
                        .map(|k| format!("INSERT INTO t SELECT a+{} FROM s;", k * 1000))
                        .collect::<String>()
                ),
            ),
            (
                "SELECT count(*) with a WHERE of 2,000 bytes, 100,000 row combinations",
                {
                    let start = format!("{DIGITS}SELECT count(*) FROM {FIVE} WHERE x.a");
                    let terms = (public::MAX_SQL_BYTES - start.len() - 3) / 4;
                    format!("{start}{}>=0", "+y.a".repeat(terms))
                },
            ),
            (
                "SELECT DISTINCT MAX(...) ... GROUP BY ... ORDER BY ... LIMIT 1, 100,000 rows",
                format!(
                    "{DIGITS}SELECT DISTINCT MAX(x.a) FROM {FIVE} GROUP BY w.a ORDER BY 1 LIMIT 1"
                ),
            ),
            (
                "DELETE with a WHERE of a+a+... up to 2,000 bytes, on 22,000 rows",
                {
                    let start = format!("{}DELETE FROM t WHERE a", table_t(22_000));
                    let terms = (public::MAX_SQL_BYTES - start.len() - 3) / 2;
                    format!("{start}{}<0", "+a".repeat(terms))
                },
            ),
            (
                "GROUP BY of 100,000 rows",
                format!("{DIGITS}SELECT w.a, count(*) FROM {FIVE} GROUP BY w.a"),
            ),
            (
                "CREATE UNIQUE INDEX and DROP INDEX as often as fits, on 22,000 rows",
                again(
                    table_t(22_000),
                    "CREATE UNIQUE INDEX u ON t(a);DROP INDEX u;",
                ),
            ),
            (
                "DISTINCT of 100,000 rows",
                format!("{DIGITS}SELECT DISTINCT w.a FROM {FIVE}"),
            ),
            (
                "DELETE that removes no row, as often as fits, on 28,000 rows",
                again(table_t(28_000), "DELETE FROM t WHERE a<0;"),
            ),
            (
                "DELETE of one row as often as fits, on 25,000 rows",
                fill(
                    table_t(25_000),
                    (1..).map(|n| format!("DELETE FROM t WHERE a={n};")),
                ),
            ),
            (
                "ORDER BY of 100,000 rows",
                format!("{DIGITS}SELECT x.a FROM {FIVE} ORDER BY w.a DESC, x.a LIMIT 1"),
            ),
            (
                "BEGIN, DELETE of one row and ROLLBACK as often as fits, on 25,000 rows",
                fill(
                    table_t(25_000),
                    (1..).map(|n| format!("BEGIN;DELETE FROM t WHERE a={n};ROLLBACK;")),
                ),
            ),
            (
                "nested subqueries: 9 levels, each one run for each row around it",
                format!(
                    "{DIGITS}CREATE TABLE e(a INTEGER);INSERT INTO e VALUES(0),(1),(2);\
                     SELECT count(*) FROM d AS l1 WHERE {nested}>=0"
                ),
            ),
            (
                "BEGIN, DELETE FROM t and ROLLBACK as often as fits, on 25,000 rows",
                again(table_t(25_000), "BEGIN;DELETE FROM t;ROLLBACK;"),
            ),
            (
                "INSERT ... SELECT of 1,000 rows as often as fits: the largest table",
                fill(
                    thousand.clone(),
                    (1..).map(|k| format!("INSERT INTO t SELECT a+{} FROM s;", k * 1000)),
                ),
            ),
            (
                "CREATE INDEX and DROP INDEX as often as fits, on 46,000 rows",
                again(table_t(46_000), "CREATE INDEX i ON t(a);DROP INDEX i;"),
            ),
            (
                "BEGIN and COMMIT as often as fits, on 46,000 rows",
                again(table_t(46_000), "BEGIN;COMMIT;"),
            ),
        ]
    }

    // The scripts of ticket #218 with the limits of the server and the page: the three that
    // took more than 100 ms with no work limit end with the error of the work limit, and each
    // other one has its answer or the error of another limit. Each script has its units of work
    // with no limit, for the report of the ticket: the test prints them.
    #[test]
    fn scripts_of_ticket_218_with_the_limits_of_the_server_and_the_page() {
        for (number, (name, sql)) in scripts_of_ticket_218().into_iter().enumerate() {
            assert!(
                sql.len() <= public::MAX_SQL_BYTES,
                "{name}: {} bytes",
                sql.len()
            );
            let mut free = Database::new();
            let answer = free.execute_script(&sql).map(|rows| rows.len());
            assert!(answer.is_ok(), "{name}: {answer:?}");
            let units = free.limits.work.done();
            let mut public = Database::with_limits(public::LIMITS);
            let limited = match public.execute_script(&sql) {
                Ok(rows) => format!("{} rows", rows.len()),
                Err(error) => error.to_string(),
            };
            println!(
                "work units of script {}: {name}: {} bytes, {units} units with no limit; \
                 with the public limits: {limited}",
                number + 1,
                sql.len()
            );
            if number < 3 {
                assert!(
                    limited.contains("too much work: ")
                        && limited.ends_with("the work limit of 500000 units"),
                    "{name}: {limited}"
                );
            }
        }
    }
}
