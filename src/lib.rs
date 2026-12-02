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

    /// Sets the highest number of work units that the statements of this database do together.
    /// A new database has no limit. A unit is a row that a statement reads, writes or sorts, an
    /// operator that it computes, a key that it looks up, writes or removes, or an entry of the
    /// undo log of a transaction. The count adds up over each call, and a statement that is an
    /// error and a `ROLLBACK` give back nothing. A statement that passes the limit is an error
    /// that names it, and it changes nothing. A `ROLLBACK` never fails on the limit. A limit of
    /// this engine for the SQL of a stranger: `README.md`, section "The limits", has each rule.
    pub fn set_work_limit(&mut self, limit: u64) {
        self.limits.work.set_limit(Some(limit));
    }

    /// Sets the three limits of `limits`: `None` is no limit.
    pub fn set_limits(&mut self, limits: Limits) {
        self.limits.combination_limit = limits.row_combinations;
        self.limits.result_row_limit = limits.result_rows;
        self.limits.work.set_limit(limits.work);
    }

    /// The three limits of this database: `None` is no limit.
    pub fn limits(&self) -> Limits {
        Limits {
            row_combinations: self.limits.combination_limit,
            result_rows: self.limits.result_row_limit,
            work: self.limits.work.limit(),
        }
    }
}

/// The three limits of a database for the SQL of a stranger: the row combinations of its
/// `SELECT`s (`Database::set_row_combination_limit`), the rows of the result of one `SELECT`
/// (`Database::set_result_row_limit`) and the work of its statements
/// (`Database::set_work_limit`). `None` is no limit. They are limits of this engine, not of
/// SQLite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    /// The row combinations that all `SELECT`s of the database read together.
    pub row_combinations: Option<u64>,
    /// The rows of the result of one `SELECT`.
    pub result_rows: Option<usize>,
    /// The work units of all statements of the database together.
    pub work: Option<u64>,
}

/// The longest SQL text, in bytes, that the public server and the page run. They refuse a
/// longer text before a database is made.
pub const PUBLIC_SQL_BYTES: usize = 2000;

/// The limits of the database of each request of the public server and of each run of the
/// page. Both take their limits from here, so they give the same answer to the same script.
/// The work limit ends with its error each script of ticket #218 that took more than 100 ms
/// with no work limit, and each example of the two pages runs under it. A `SELECT` of 100,000
/// row combinations with a few operators for each, such as a `GROUP BY`, also runs under it.
pub const PUBLIC_LIMITS: Limits = Limits {
    row_combinations: Some(100_000),
    result_rows: Some(1000),
    work: Some(1_000_000),
};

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

    // Tests of ticket #218: one work limit for each request of the server and the page.

    /// The work units of the database so far.
    fn used(db: &Database) -> u64 {
        db.limits.work.used()
    }

    /// The units of `sql`, a script, on a new database after the script `setup`, with no limit.
    fn units_of(setup: &str, sql: &str) -> u64 {
        let mut db = Database::new();
        db.execute_script(setup).unwrap();
        let before = used(&db);
        if let Err(error) = db.execute_script(sql) {
            panic!("{sql}: {error}");
        }
        used(&db) - before
    }

    /// The error text of the work limit `limit`.
    fn too_much_work(limit: u64) -> String {
        format!(
            "too much work: the statements of this database need more than the work limit of \
             {limit} units"
        )
    }

    const TEN: &str = "CREATE TABLE d(a INTEGER); \
                       INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)";

    const KEYED: &str = "CREATE TABLE k(a INTEGER PRIMARY KEY, b INTEGER); \
                         CREATE UNIQUE INDEX kb ON k(b); INSERT INTO k VALUES(1, 1), (2, 2), (3, 3)";

    #[test]
    fn work_limit_counts_rows_operators_keys_and_undo_entries() {
        for (setup, sql, units) in [
            // No row and no operator.
            (TEN, "SELECT 1", 0),
            // Two operators.
            (TEN, "SELECT 1 + 2 * 3", 2),
            // 10 row combinations.
            (TEN, "SELECT a FROM d", 10),
            // And one comparison for each.
            (TEN, "SELECT a FROM d WHERE a > 4", 20),
            // And one row of the sort, of the `DISTINCT` or of the groups for each. Each group
            // computes `count(*)`, one function call.
            (TEN, "SELECT a FROM d ORDER BY a", 20),
            (TEN, "SELECT DISTINCT a FROM d", 20),
            (TEN, "SELECT a, count(*) FROM d GROUP BY a", 30),
            // The `IN` and each of the three elements of its list.
            (TEN, "SELECT a FROM d WHERE a IN (1, 2, 3)", 50),
            // A `WHERE` that keeps no row before the rows reads no row.
            (TEN, "DELETE FROM d WHERE 0", 0),
            // 10 rows read and compared, the removed row, and the move of the 9 that stay.
            (TEN, "DELETE FROM d WHERE a = 9", 30),
            // No row is read: 10 rows go.
            (TEN, "DELETE FROM d", 10),
            // 10 rows read and compared, and for each of the 3 rows that change its read, its
            // new value in the draft, its operator and its write.
            (TEN, "UPDATE d SET a = a + 1 WHERE a < 3", 32),
            // One operator and two rows written.
            (TEN, "INSERT INTO d VALUES(1 + 1), (2)", 3),
            // 10 row combinations and 10 rows written.
            (TEN, "INSERT INTO d SELECT a FROM d", 20),
            // The row, and its undo entry: its write, its apply and the row that it removes.
            (TEN, "BEGIN; INSERT INTO d VALUES(20); ROLLBACK", 4),
            // The `DELETE` of 30 units, and its undo entry: its write and its apply, the row
            // that comes back, the 9 rows that move and the 10 rows whose places are made again.
            (TEN, "BEGIN; DELETE FROM d WHERE a = 9; ROLLBACK", 52),
            // The row, the lookups of its primary key value and of its key in the unique index,
            // and its 3 keys: `Table::keys`, `Table::places` and the index.
            (KEYED, "INSERT INTO k VALUES(4, 4)", 6),
            // 3 rows read and compared, the removed row, and the 2 rows that stay with their keys.
            (KEYED, "DELETE FROM k WHERE a = 3", 15),
            // 3 rows read and 3 keys, and the 3 rows whose primary key value and places in the
            // two unique indexes are made again.
            (KEYED, "CREATE UNIQUE INDEX kb2 ON k(b)", 18),
            // The 3 keys of the index, and the 3 rows whose primary key value is made again.
            (KEYED, "DROP INDEX kb", 9),
            // The order of the key of 3 rows, 3 rows read and compared, the row of the `WHERE`
            // computed for the check of the order, its read with its draft, its operator again,
            // and its write with 3 keys out and 3 in.
            (KEYED, "UPDATE k SET b = b + 10 WHERE a = 1", 23),
        ] {
            assert_eq!(units_of(setup, sql), units, "{sql}");
        }
    }

    #[test]
    fn statement_that_passes_the_work_limit_changes_nothing() {
        for sql in [
            "INSERT INTO d SELECT a FROM d",
            "INSERT INTO d VALUES(1), (2), (3), (4), (5), (6), (7), (8), (9), (10), (11), \
             (12), (13), (14), (15), (16)",
            "INSERT OR IGNORE INTO d VALUES(1), (2), (3), (4), (5), (6), (7), (8), (9), (10), \
             (11), (12), (13), (14), (15), (16)",
            "DELETE FROM d WHERE a > 0",
            "DELETE FROM d",
            "UPDATE d SET a = a + 1",
            "UPDATE OR FAIL d SET a = a + 1",
            "CREATE UNIQUE INDEX u ON d(a)",
        ] {
            let mut db = ten_rows();
            // Each statement needs 10 units or more.
            let limit = used(&db) + 9;
            db.set_work_limit(limit);
            assert_eq!(
                db.execute(sql).unwrap_err().to_string(),
                too_much_work(limit),
                "{sql}"
            );
            // With a larger limit, the table is the one of before.
            db.set_work_limit(u64::MAX);
            assert_eq!(
                script(&mut db, "SELECT count(*), sum(a) FROM d"),
                "[[Integer(10), Integer(45)]]",
                "{sql}"
            );
            assert_eq!(
                script(&mut db, "DROP INDEX u"),
                "error: no such index: u",
                "{sql}"
            );
        }
    }

    #[test]
    fn work_of_a_statement_that_is_an_error_stays_counted() {
        let mut db = ten_rows();
        let before = used(&db);
        // 10 row combinations, and an integer overflow at the row 8.
        let sql = "SELECT 9223372036854775799 + a FROM d";
        assert_eq!(db.execute(sql).unwrap_err().to_string(), "integer overflow");
        let each = used(&db) - before;
        assert!(each >= 10, "{each}");
        // So the same statement cannot run again and again for free: the third one passes
        // the limit.
        let limit = used(&db) + 2 * each + each / 2;
        db.set_work_limit(limit);
        for _ in 0..2 {
            assert_eq!(db.execute(sql).unwrap_err().to_string(), "integer overflow");
        }
        assert_eq!(
            db.execute(sql).unwrap_err().to_string(),
            too_much_work(limit)
        );
        // The limit stays used up for each statement with work. One with no work still runs.
        assert_eq!(
            db.execute("SELECT a FROM d").unwrap_err().to_string(),
            too_much_work(limit)
        );
        assert_eq!(db.execute("SELECT 7").unwrap(), [[Value::Integer(7)]]);
        // The work adds up over the statements of a script too, and the error names the
        // statement.
        let mut db = ten_rows();
        db.set_work_limit(used(&db) + 25);
        assert_eq!(
            script(&mut db, "SELECT a FROM d; SELECT a FROM d; SELECT a FROM d"),
            format!("error: statement 3: {}", too_much_work(used(&db) - 5))
        );
    }

    #[test]
    fn rollback_never_fails_on_the_work_limit() {
        let mut db = ten_rows();
        for sql in [
            "BEGIN",
            "INSERT INTO d SELECT a + 10 FROM d",
            "UPDATE d SET a = a + 100",
            "DELETE FROM d WHERE a > 105",
            "CREATE UNIQUE INDEX u ON d(a)",
        ] {
            assert_eq!(script(&mut db, sql), "[]", "{sql}");
        }
        let limit = used(&db) + 5;
        db.set_work_limit(limit);
        // The statement passes the limit inside the transaction: it is an error, it changes
        // nothing, and the transaction stays open.
        assert_eq!(
            script(&mut db, "UPDATE d SET a = a - 100"),
            format!("error: {}", too_much_work(limit))
        );
        assert!(db.in_transaction());
        let after = used(&db);
        // The undo of the 5 entries was charged when they were written.
        assert_eq!(script(&mut db, "ROLLBACK"), "[]");
        assert!(!db.in_transaction());
        assert_eq!(used(&db), after);
        db.set_work_limit(u64::MAX);
        assert_eq!(
            script(&mut db, "SELECT count(*), sum(a) FROM d"),
            "[[Integer(10), Integer(45)]]"
        );
        assert_eq!(script(&mut db, "DROP INDEX u"), "error: no such index: u");
    }

    #[test]
    fn rollback_of_an_or_rollback_conflict_never_fails_on_the_work_limit() {
        let mut db = Database::new();
        db.execute_script(KEYED).unwrap();
        db.execute_script("BEGIN; INSERT INTO k SELECT a + 10, b + 10 FROM k; DELETE FROM k")
            .unwrap();
        // The two rows of the statement fit the limit, and the undo of the log does not.
        let limit = used(&db) + 20;
        db.set_work_limit(limit);
        assert_eq!(
            script(
                &mut db,
                "INSERT OR ROLLBACK INTO k VALUES(100, 100), (100, 101)"
            ),
            "error: UNIQUE constraint failed: k.a"
        );
        assert!(!db.in_transaction());
        assert!(used(&db) <= limit);
        assert_eq!(
            script(&mut db, "SELECT a, b FROM k"),
            "[[Integer(1), Integer(1)], [Integer(2), Integer(2)], [Integer(3), Integer(3)]]"
        );
    }

    /// The first statements of the scripts of ticket #218: a table `d` of the numbers 0 to 9,
    /// and a table `c` of the numbers 0 to 999.
    const NUMBERS: &str = "CREATE TABLE d(a INTEGER);\
                           INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9);\
                           CREATE TABLE c(a INTEGER);\
                           INSERT INTO c SELECT x.a+10*y.a+100*z.a FROM d x,d y,d z;";

    /// `start`, then `repeat` with `{}` replaced by 1, 2, 3 and so on, as often as the script
    /// stays within the SQL limit of the server and the page.
    fn filled(start: &str, repeat: &str) -> String {
        let mut sql = start.to_string();
        for number in 1.. {
            let next = repeat.replace("{}", &number.to_string());
            if sql.len() + next.len() > PUBLIC_SQL_BYTES {
                break;
            }
            sql.push_str(&next);
        }
        sql
    }

    /// The table `t(a, b)` of 12,000 rows of the scripts of the owner, built with `INSERT ...
    /// SELECT` of 1,000 rows at a time: `a` from 0 to 11,999, and `b` its last digit.
    fn twelve_thousand() -> String {
        let mut sql = format!("{NUMBERS}CREATE TABLE t(a INTEGER,b INTEGER);");
        for thousand in 0..12 {
            sql.push_str(&format!(
                "INSERT INTO t SELECT a+{thousand}000,a%10 FROM c;"
            ));
        }
        sql
    }

    /// The scripts of ticket #218: the three of the run of 1 Dec that took more than 100 ms
    /// with no work limit, and the scripts of the owner of 2 Dec on a table of 12,000 rows.
    fn ticket_scripts() -> Vec<(&'static str, String)> {
        // A `WHERE` of 2,000 bytes on 100,000 row combinations.
        let start = "CREATE TABLE d(a INTEGER);\
                     INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9);\
                     SELECT count(*) FROM d,d e,d f,d g,d h WHERE d.a";
        let long_where = format!(
            "{start}{}>0",
            "+d.a".repeat((PUBLIC_SQL_BYTES - start.len() - 2) / 4)
        );
        // 20 unique indexes on a table of 16,000 rows, then the `DELETE` of one row.
        let mut indexed = format!("{NUMBERS}CREATE TABLE t(a INTEGER);");
        for thousand in 0..16 {
            indexed.push_str(&format!("INSERT INTO t SELECT a+{thousand}000 FROM c;"));
        }
        for index in 1..=20 {
            indexed.push_str(&format!("CREATE UNIQUE INDEX i{index} ON t(a);"));
        }
        let indexed = filled(&indexed, "DELETE FROM t WHERE a={};");
        // 30 unique indexes on an empty table, then `INSERT ... SELECT` of 1,000 rows.
        let mut empty = format!("{NUMBERS}CREATE TABLE t(a INTEGER);");
        for index in 1..=30 {
            empty.push_str(&format!("CREATE UNIQUE INDEX i{index} ON t(a);"));
        }
        let mut inserts = empty;
        for thousand in 0..22 {
            inserts.push_str(&format!("INSERT INTO t SELECT a+{thousand}000 FROM c;"));
        }
        let table = twelve_thousand();
        vec![
            ("long WHERE", long_where),
            ("20 indexes and DELETE", indexed),
            ("30 indexes and INSERT", inserts),
            (
                "UPDATE and ROLLBACK",
                filled(&table, "BEGIN;UPDATE t SET b=b+1;ROLLBACK;"),
            ),
            (
                "DELETE and ROLLBACK",
                filled(&table, "BEGIN;DELETE FROM t WHERE b=3;ROLLBACK;"),
            ),
            (
                "DELETE of no row",
                filled(&table, "DELETE FROM t WHERE b=99;"),
            ),
            (
                "CREATE and DROP INDEX",
                filled(&table, "CREATE UNIQUE INDEX i ON t(b,a);DROP INDEX i;"),
            ),
        ]
    }

    #[test]
    fn scripts_of_the_ticket_end_with_the_error_of_the_work_limit() {
        let limit = PUBLIC_LIMITS.work.unwrap_or_default();
        for (name, sql) in ticket_scripts() {
            assert!(sql.len() <= PUBLIC_SQL_BYTES, "{name}: {}", sql.len());
            let mut db = Database::new();
            db.set_limits(PUBLIC_LIMITS);
            let error = db.execute_script(&sql).unwrap_err().to_string();
            assert!(
                error.starts_with("statement ") && error.ends_with(&too_much_work(limit)),
                "{name}: {error}"
            );
            // Each later statement with work is an error, and the database stays usable.
            assert_eq!(db.execute("SELECT 1").unwrap(), [[Value::Integer(1)]]);
        }
        // The table of 12,000 rows of the scripts of the owner is built within the limits.
        let mut db = Database::new();
        db.set_limits(PUBLIC_LIMITS);
        let table = twelve_thousand();
        assert!(table.len() <= PUBLIC_SQL_BYTES);
        db.execute_script(&format!("{table}SELECT count(*), max(a) FROM t"))
            .unwrap();
        assert_eq!(
            db.execute("SELECT count(*), max(a), sum(b) FROM t")
                .unwrap(),
            [[
                Value::Integer(12_000),
                Value::Integer(11_999),
                Value::Integer(54_000)
            ]]
        );
        assert!(used(&db) < limit / 2, "{}", used(&db));
    }

    #[test]
    fn selects_of_100000_row_combinations_run_under_the_public_limits() {
        let five = "FROM d,d e,d f,d g,d h";
        for sql in [
            format!("SELECT max(d.a) {five} GROUP BY d.a+e.a+f.a+g.a+h.a"),
            format!("SELECT DISTINCT d.a+e.a+f.a+g.a+h.a {five}"),
            format!("SELECT d.a {five} ORDER BY d.a+e.a+f.a LIMIT 1"),
            format!(
                "SELECT DISTINCT max(d.a+e.a) {five} GROUP BY d.a,e.a,f.a,g.a,h.a ORDER BY 1 LIMIT 1"
            ),
        ] {
            let mut db = ten_rows();
            db.set_limits(PUBLIC_LIMITS);
            assert!(db.execute(&sql).is_ok(), "{sql}");
        }
    }

    #[test]
    fn set_limits_sets_each_limit_and_limits_gives_them() {
        let mut db = Database::new();
        assert_eq!(db.limits(), Limits::default());
        db.set_limits(PUBLIC_LIMITS);
        assert_eq!(db.limits(), PUBLIC_LIMITS);
        db.set_work_limit(7);
        db.set_row_combination_limit(8);
        db.set_result_row_limit(9);
        assert_eq!(
            db.limits(),
            Limits {
                row_combinations: Some(8),
                result_rows: Some(9),
                work: Some(7)
            }
        );
        db.set_limits(Limits::default());
        assert_eq!(db.limits(), Limits::default());
    }

    #[test]
    fn unique_index_with_a_duplicate_costs_the_rows_up_to_it() {
        let mut db = Database::new();
        db.execute_script(
            "CREATE TABLE e(a INTEGER); \
             INSERT INTO e VALUES(1),(1),(2),(3),(4),(5),(6),(7),(8),(9)",
        )
        .unwrap();
        // The scan reads the first two rows and their keys, and stops at the second one. The
        // 10 rows and their keys would pass the limit.
        let before = used(&db);
        db.set_work_limit(before + 5);
        assert_eq!(
            db.execute("CREATE UNIQUE INDEX u ON e(a)")
                .unwrap_err()
                .to_string(),
            "UNIQUE constraint failed: e.a"
        );
        assert_eq!(used(&db), before + 4);
    }

    #[test]
    fn default_expression_of_create_table_costs_its_operators() {
        let mut db = Database::new();
        let before = used(&db);
        db.execute("CREATE TABLE t(a INTEGER DEFAULT (1 + 2 * 3), b INTEGER)")
            .unwrap();
        assert_eq!(used(&db) - before, 2);
        // With a limit that the two operators pass, the table is not made.
        let limit = used(&db) + 1;
        db.set_work_limit(limit);
        assert_eq!(
            db.execute("CREATE TABLE u(a INTEGER DEFAULT (1 + 2 * 3))")
                .unwrap_err()
                .to_string(),
            too_much_work(limit)
        );
        db.set_work_limit(u64::MAX);
        assert_eq!(
            script(&mut db, "SELECT * FROM u"),
            "error: no such table: u"
        );
    }

    #[test]
    fn subquery_costs_one_unit_for_each_run() {
        for (sql, units) in [
            // 10 row combinations, and one run: the later rows have its value.
            ("SELECT (SELECT 5) FROM d", 11),
            ("SELECT EXISTS (SELECT 5) FROM d", 11),
            // A subquery that names a column of the outer query runs for each row.
            ("SELECT (SELECT d.a) FROM d", 20),
        ] {
            assert_eq!(units_of(TEN, sql), units, "{sql}");
        }
    }

    // Finding 1 of the review of ticket #218: the sort of a `DELETE` or an `UPDATE` with an
    // `ORDER BY` charges each row before it computes the terms of that row.
    #[test]
    fn sort_of_a_delete_or_an_update_stops_at_the_first_row_after_the_work_limit() {
        for sql in [
            "DELETE FROM d ORDER BY a+a+a+a+a LIMIT 1",
            "UPDATE d SET a = 0 ORDER BY a+a+a+a+a LIMIT 1",
        ] {
            let mut db = ten_rows();
            let before = used(&db);
            let limit = before + 5;
            db.set_work_limit(limit);
            assert_eq!(
                db.execute(sql).unwrap_err().to_string(),
                too_much_work(limit),
                "{sql}"
            );
            // The first row of the sort and the 4 operators of its term fit. The second row
            // passes the limit, and no term of a later row is computed.
            assert_eq!(used(&db), before + 6, "{sql}");
            db.set_work_limit(u64::MAX);
            assert_eq!(
                script(&mut db, "SELECT count(*), sum(a) FROM d"),
                "[[Integer(10), Integer(45)]]",
                "{sql}"
            );
        }
    }

    // Finding 3 of the review of ticket #218: a `WHERE` that reads nothing of a row reads no
    // row on a table with an index either, when it is false.
    #[test]
    fn false_where_with_no_column_reads_no_row_on_a_table_with_an_index() {
        let setup = format!("{TEN}; CREATE INDEX da ON d(a)");
        for (sql, units) in [
            ("DELETE FROM d WHERE 0", 0),
            ("UPDATE d SET a = 1 WHERE 0", 0),
            // One comparison, computed one time.
            ("DELETE FROM d WHERE 1 > 2", 1),
            ("UPDATE d SET a = 1 WHERE 1 > 2", 1),
        ] {
            assert_eq!(units_of(&setup, sql), units, "{sql}");
        }
        // A `WHERE` with no column that is true still reads and changes each row.
        let mut db = Database::new();
        db.execute_script(&setup).unwrap();
        assert_eq!(
            script(
                &mut db,
                "DELETE FROM d WHERE 0; UPDATE d SET a = a + 1 WHERE 2 > 1; SELECT count(*), sum(a) FROM d"
            ),
            "[[Integer(10), Integer(55)]]"
        );
        assert_eq!(
            script(&mut db, "DELETE FROM d WHERE 1; SELECT count(*) FROM d"),
            "[[Integer(0)]]"
        );
    }

    // Ticket #251, and a finding of the review of its first run (PR #256): a term of a `WHERE`
    // with no column is computed one time before the rows, on two tables, in an `UPDATE` with
    // `FROM`, and in an `UPDATE` and a `DELETE` on a table with an index. When it is false the
    // statement reads no row. A `SELECT` and an `UPDATE` with `FROM` count their row
    // combinations before it, as the work limit counts them. Each row that is read is one unit.
    #[test]
    fn constant_where_term_is_computed_one_time_on_each_plan() {
        let with_index = format!("{TEN}; CREATE INDEX da ON d(a)");
        let indexed = with_index.as_str();
        for (setup, sql, units) in [
            // 100 row combinations, and one comparison.
            (TEN, "SELECT 1 FROM d, d AS e WHERE 1 > 2", 101),
            (
                TEN,
                "SELECT 1 FROM d, d AS e WHERE 1 > 2 AND d.a = e.a",
                101,
            ),
            (TEN, "UPDATE d SET a = 1 FROM d AS e WHERE 1 > 2", 101),
            (TEN, "UPDATE d SET a = 1 FROM d AS e WHERE 0", 100),
            // One comparison, and no row read.
            (indexed, "UPDATE d SET a = 1 WHERE 1 > 2 AND a = 5", 1),
            (indexed, "DELETE FROM d WHERE 1 > 2 AND a = 5", 1),
            // A term that is true is computed one time: then each row is read and computes
            // the other comparison.
            (indexed, "DELETE FROM d WHERE 2 > 1 AND a > 100", 1 + 10 * 2),
            (
                indexed,
                "UPDATE d SET a = 1 WHERE 2 > 1 AND a > 100",
                1 + 10 * 2,
            ),
            (
                TEN,
                "SELECT 1 FROM d, d AS e WHERE 2 > 1 AND d.a > 100",
                100 + 1 + 100,
            ),
            (
                TEN,
                "UPDATE d SET a = 1 FROM d AS e WHERE 2 > 1 AND e.a > 100",
                100 + 1 + 100,
            ),
        ] {
            assert_eq!(units_of(setup, sql), units, "{sql}");
        }
        // The error of such a term is the error of the statement, and no row changes.
        let mut db = Database::new();
        db.execute_script(indexed).unwrap();
        for sql in [
            "SELECT 1 FROM d, d AS e WHERE abs(-9223372036854775807 - 1)",
            "UPDATE d SET a = 1 WHERE abs(-9223372036854775807 - 1)",
            "UPDATE d SET a = 1 FROM d AS e WHERE abs(-9223372036854775807 - 1)",
            "DELETE FROM d WHERE abs(-9223372036854775807 - 1)",
        ] {
            assert_eq!(script(&mut db, sql), "error: integer overflow", "{sql}");
        }
        assert_eq!(
            script(&mut db, "SELECT count(*), sum(a) FROM d"),
            "[[Integer(10), Integer(45)]]"
        );
    }

    // Finding 4 of the review of ticket #218: a `BETWEEN` that the first comparison decides
    // costs that one comparison.
    #[test]
    fn between_in_a_where_costs_the_comparisons_that_it_computes() {
        // 10 rows read. The rows 0 to 4 stop at the first comparison, and the rows 5 to 9
        // compute both.
        assert_eq!(units_of(TEN, "SELECT a FROM d WHERE a BETWEEN 5 AND 7"), 25);
        // So a limit of those units is enough.
        let mut db = ten_rows();
        db.set_work_limit(used(&db) + 25);
        assert_eq!(
            script(&mut db, "SELECT a FROM d WHERE a BETWEEN 5 AND 7"),
            "[[Integer(5)], [Integer(6)], [Integer(7)]]"
        );
    }

    /// A table `r(a, b, c)` with a unique index on each column and the rows (1, 10, 100),
    /// (2, 20, 200) and (3, 30, 300).
    const THREE_UNIQUE: &str = "CREATE TABLE r(a INTEGER, b INTEGER, c INTEGER); \
                                CREATE UNIQUE INDEX ra ON r(a); CREATE UNIQUE INDEX rb ON r(b); \
                                CREATE UNIQUE INDEX rc ON r(c); \
                                INSERT INTO r VALUES(1, 10, 100), (2, 20, 200), (3, 30, 300)";

    // Finding 5 of the review of ticket #218: each row that `REPLACE` removes costs the
    // lookups of its keys in the draft, one for each unique constraint.
    #[test]
    fn replace_costs_the_lookups_of_each_row_that_it_removes() {
        let sql = "INSERT OR REPLACE INTO r VALUES(1, 20, 300)";
        // The row in the draft: 1, and 3 for each of the 3 constraints. The 3 rows that it
        // clashes with go, with 3 lookups each. At the end: the new row and the 3 rows that
        // move, 1 and two times their 6 keys each, and the 3 removed rows, 1 and their 6
        // keys each.
        assert_eq!(units_of(THREE_UNIQUE, sql), 10 + 9 + 4 * 13 + 3 * 7);
        // A row that clashes with one row through each constraint removes it one time.
        assert_eq!(
            units_of(THREE_UNIQUE, "INSERT OR REPLACE INTO r VALUES(1, 10, 100)"),
            10 + 3 + 4 * 13 + 7
        );
        // With a limit without the lookups of the removed rows, the statement is the error of
        // the limit and changes nothing.
        let mut db = Database::new();
        db.execute_script(THREE_UNIQUE).unwrap();
        let limit = used(&db) + 10 + 4 * 13 + 3 * 7;
        db.set_work_limit(limit);
        assert_eq!(
            script(&mut db, sql),
            format!("error: {}", too_much_work(limit))
        );
        db.set_work_limit(u64::MAX);
        assert_eq!(
            script(&mut db, "SELECT a, b, c FROM r ORDER BY a"),
            "[[Integer(1), Integer(10), Integer(100)], [Integer(2), Integer(20), Integer(200)], \
             [Integer(3), Integer(30), Integer(300)]]"
        );
    }
}
