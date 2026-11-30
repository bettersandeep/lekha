//! Tests of ticket #210: transactions in memory. The expected results are the answers of
//! SQLite 3.46.1 for the same statements, except where a comment says that SQLite gives
//! no error and this engine gives one. `docs/sqlite-measurements.md`, section
//! `mod transaction`, has the measurements.

use crate::{Database, Value};

/// The result of a statement as text, as `testing::run` gives it, on a `Database`.
fn run(db: &mut Database, sql: &str) -> String {
    match db.execute(sql) {
        Err(error) => format!("error: {error}"),
        Ok(rows) => text(&rows),
    }
}

/// The result of a script as text, as `run` gives it.
fn script(db: &mut Database, sql: &str) -> String {
    match db.execute_script(sql) {
        Err(error) => format!("error: {error}"),
        Ok(rows) => text(&rows),
    }
}

fn text(rows: &[Vec<Value>]) -> String {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|value| match value {
                    Value::Null => "NULL".to_string(),
                    Value::Integer(integer) => integer.to_string(),
                    Value::Real(real) => format!("{real:?}"),
                    Value::Text(text) => format!("'{text}'"),
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Runs each statement on the database and checks its result.
fn check(db: &mut Database, cases: &[(&str, &str)]) {
    for (sql, want) in cases {
        assert_eq!(run(db, sql), *want, "{sql}");
    }
}

const NO_COMMIT: &str = "error: cannot commit - no transaction is active";
const NO_ROLLBACK: &str = "error: cannot rollback - no transaction is active";
const NESTED: &str = "error: cannot start a transaction within a transaction";

#[test]
fn each_form_starts_and_ends_a_transaction() {
    let mut db = Database::new();
    assert!(!db.in_transaction());
    for begin in [
        "BEGIN",
        "BEGIN TRANSACTION",
        "BEGIN DEFERRED",
        "BEGIN DEFERRED TRANSACTION",
        "BEGIN IMMEDIATE",
        "BEGIN IMMEDIATE TRANSACTION",
        "BEGIN EXCLUSIVE",
        "begin exclusive transaction",
    ] {
        for end in [
            "COMMIT",
            "COMMIT TRANSACTION",
            "END",
            "END TRANSACTION",
            "ROLLBACK",
            "rollback transaction",
        ] {
            assert_eq!(run(&mut db, begin), "", "{begin}");
            assert!(db.in_transaction(), "{begin}");
            assert_eq!(run(&mut db, end), "", "{end}");
            assert!(!db.in_transaction(), "{end}");
        }
    }
}

#[test]
fn errors_of_the_state_are_the_texts_of_sqlite() {
    let mut db = Database::new();
    check(
        &mut db,
        &[
            ("COMMIT", NO_COMMIT),
            ("END", NO_COMMIT),
            ("ROLLBACK", NO_ROLLBACK),
            ("COMMIT TRANSACTION", NO_COMMIT),
            ("END TRANSACTION", NO_COMMIT),
            ("ROLLBACK TRANSACTION", NO_ROLLBACK),
            ("BEGIN", ""),
            ("BEGIN", NESTED),
            ("BEGIN IMMEDIATE", NESTED),
            ("BEGIN TRANSACTION", NESTED),
        ],
    );
    // A `BEGIN` that is an error does not end the transaction.
    assert!(db.in_transaction());
    check(&mut db, &[("COMMIT", ""), ("COMMIT", NO_COMMIT)]);
    assert!(!db.in_transaction());
}

#[test]
fn other_forms_are_errors_and_change_no_state() {
    let mut db = Database::new();
    // SQLite gives `near "<word>": syntax error` for each of these.
    for (sql, word) in [
        ("BEGIN DEFERRED DEFERRED", "DEFERRED"),
        ("BEGIN TRANSACTION TRANSACTION", "TRANSACTION"),
        ("BEGIN x", "x"),
        ("COMMIT x", "x"),
        ("END x", "x"),
        ("ROLLBACK x", "x"),
    ] {
        assert_eq!(
            run(&mut db, sql),
            format!("error: unsupported syntax at Word(\"{word}\")"),
            "{sql}"
        );
        assert!(!db.in_transaction(), "{sql}");
    }
    // SQLite starts and ends a transaction with a name after `TRANSACTION`.
    assert_eq!(
        run(&mut db, "BEGIN TRANSACTION x"),
        "error: unsupported syntax at Word(\"x\")"
    );
    assert!(!db.in_transaction());
    check(
        &mut db,
        &[
            ("BEGIN", ""),
            (
                "COMMIT TRANSACTION x",
                "error: unsupported syntax at Word(\"x\")",
            ),
            (
                "ROLLBACK TRANSACTION x",
                "error: unsupported syntax at Word(\"x\")",
            ),
        ],
    );
    assert!(db.in_transaction());
    // Savepoints are ticket #144. SQLite gives "no such savepoint: s" for the first three
    // and runs the other three.
    check(
        &mut db,
        &[
            ("ROLLBACK TO s", "error: unsupported syntax at Word(\"TO\")"),
            (
                "ROLLBACK TRANSACTION TO s",
                "error: unsupported syntax at Word(\"TO\")",
            ),
            (
                "ROLLBACK TO SAVEPOINT s",
                "error: unsupported syntax at Word(\"TO\")",
            ),
            (
                "SAVEPOINT s",
                "error: unsupported syntax at Word(\"SAVEPOINT\")",
            ),
            (
                "RELEASE s",
                "error: unsupported syntax at Word(\"RELEASE\")",
            ),
            (
                "RELEASE SAVEPOINT s",
                "error: unsupported syntax at Word(\"RELEASE\")",
            ),
        ],
    );
    assert!(db.in_transaction());
    check(&mut db, &[("ROLLBACK", "")]);
    for sql in ["SAVEPOINT s", "RELEASE s"] {
        assert!(run(&mut db, sql).starts_with("error: "), "{sql}");
        assert!(!db.in_transaction(), "{sql}");
    }
}

#[test]
fn rollback_undoes_rows_tables_and_indexes_and_commit_keeps_them() {
    let mut db = Database::new();
    check(
        &mut db,
        &[
            ("CREATE TABLE t(a INTEGER)", ""),
            ("INSERT INTO t VALUES(1)", ""),
            ("BEGIN", ""),
            ("INSERT INTO t VALUES(2), (3)", ""),
            ("SELECT count(*) FROM t", "3"),
            ("ROLLBACK", ""),
            ("SELECT count(*) FROM t", "1"),
            ("BEGIN", ""),
            ("INSERT INTO t VALUES(2), (3)", ""),
            ("COMMIT", ""),
            ("SELECT a FROM t", "1 | 2 | 3"),
            // Each kind of change, and then a `ROLLBACK`.
            ("BEGIN", ""),
            ("DELETE FROM t WHERE a > 1", ""),
            ("CREATE TABLE u(b INTEGER)", ""),
            ("INSERT INTO u VALUES(7)", ""),
            ("CREATE UNIQUE INDEX ia ON t(a)", ""),
            ("DROP TABLE t", ""),
            ("SELECT b FROM u", "7"),
            ("ROLLBACK", ""),
            ("SELECT a FROM t", "1 | 2 | 3"),
            ("SELECT b FROM u", "error: no such table: u"),
            // The index `ia` is gone, so its name is free, and `t` has no unique check.
            ("INSERT INTO t VALUES(1)", ""),
            ("DELETE FROM t WHERE a = 1 AND 0", ""),
            ("DROP INDEX ia", "error: no such index: ia"),
            ("DELETE FROM t", ""),
            ("INSERT INTO t VALUES(1), (2), (3)", ""),
            // A `DROP INDEX` that a `ROLLBACK` undoes: the unique check is back.
            ("CREATE UNIQUE INDEX ib ON t(a)", ""),
            ("BEGIN", ""),
            ("DROP INDEX ib", ""),
            ("INSERT INTO t VALUES(1)", ""),
            ("SELECT count(*) FROM t", "4"),
            ("ROLLBACK", ""),
            (
                "INSERT INTO t VALUES(1)",
                "error: UNIQUE constraint failed: t.a",
            ),
            ("SELECT count(*) FROM t", "3"),
            // `END` keeps a table that the transaction made.
            ("BEGIN", ""),
            ("CREATE TABLE v(c INTEGER)", ""),
            ("INSERT INTO v VALUES(1)", ""),
            ("END", ""),
            ("SELECT c FROM v", "1"),
        ],
    );
}

/// The example of the page.
#[test]
fn example_of_the_page() {
    let mut db = Database::new();
    assert_eq!(
        script(
            &mut db,
            "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); BEGIN; \
             INSERT INTO t VALUES(2), (3); ROLLBACK; SELECT count(*) FROM t"
        ),
        "1"
    );
    assert!(!db.in_transaction());
}

#[test]
fn statement_that_is_an_error_undoes_its_own_changes_and_the_transaction_stays_open() {
    let mut db = Database::new();
    check(
        &mut db,
        &[
            ("CREATE TABLE p(pk INTEGER PRIMARY KEY, a INTEGER)", ""),
            ("BEGIN", ""),
            ("INSERT INTO p VALUES(10, 10)", ""),
            // A type error in the third row of five. SQLite gives "datatype mismatch".
            (
                "INSERT INTO p VALUES(1, 1), (2, 2), ('x', 3), (4, 4), (5, 5)",
                "error: text in a column of the type INTEGER or FLOAT is not supported",
            ),
            ("SELECT pk, a FROM p", "10,10"),
            (
                "INSERT INTO p VALUES(1, 1), (2, 2), (10, 3), (4, 4), (5, 5)",
                "error: UNIQUE constraint failed: p.pk",
            ),
            // SQLite gives "no such column: nosuch".
            (
                "INSERT INTO p VALUES(1, 1), (2, 2), (3, nosuch), (4, 4), (5, 5)",
                "error: unsupported syntax at Word(\"nosuch\")",
            ),
            ("DROP TABLE nosuch", "error: no such table: nosuch"),
            ("SELECT pk, a FROM p", "10,10"),
            ("BEGIN", NESTED),
            ("SELECT pk, a FROM p", "10,10"),
            ("ROLLBACK", ""),
            ("SELECT pk, a FROM p", ""),
            ("COMMIT", NO_COMMIT),
            // After the errors, `COMMIT` keeps the rows of before them.
            ("BEGIN", ""),
            ("INSERT INTO p VALUES(20, 20)", ""),
            (
                "INSERT INTO p VALUES(1, 1), (2, 2), ('x', 3), (4, 4), (5, 5)",
                "error: text in a column of the type INTEGER or FLOAT is not supported",
            ),
            ("COMMIT", ""),
            ("SELECT pk, a FROM p", "20,20"),
        ],
    );
}

#[test]
fn error_in_the_third_row_of_insert_select_and_delete_changes_nothing() {
    let mut db = Database::new();
    // `abs` of the smallest integer is "integer overflow", for the row with `a = 3` only.
    let overflow = "abs(-9223372036854775807 - 1)";
    check(
        &mut db,
        &[
            ("CREATE TABLE t(a INTEGER)", ""),
            ("CREATE TABLE u(a INTEGER)", ""),
            ("INSERT INTO u VALUES(1), (2), (3), (4), (5)", ""),
            ("BEGIN", ""),
            (
                &format!("INSERT INTO t SELECT CASE WHEN a = 3 THEN {overflow} ELSE a END FROM u"),
                "error: integer overflow",
            ),
            ("SELECT count(*) FROM t", "0"),
            (
                &format!("DELETE FROM u WHERE CASE WHEN a = 3 THEN {overflow} ELSE 1 END"),
                "error: integer overflow",
            ),
            ("SELECT count(*) FROM u", "5"),
            // A text in an INTEGER column: SQLite adds the five rows, and it is an error here.
            (
                "INSERT INTO t VALUES(1), (2), ('x'), (4), (5)",
                "error: text in a column of the type INTEGER or FLOAT is not supported",
            ),
            ("SELECT count(*) FROM t", "0"),
            ("INSERT INTO t VALUES(9)", ""),
            ("COMMIT", ""),
            ("SELECT a FROM t", "9"),
            ("SELECT count(*) FROM u", "5"),
        ],
    );
}

#[test]
fn transaction_covers_the_statements_of_a_script_and_more_than_one_call() {
    let mut db = Database::new();
    assert_eq!(
        script(
            &mut db,
            "CREATE TABLE t(a INTEGER); BEGIN; INSERT INTO t VALUES(1); \
             INSERT INTO t VALUES(2); SELECT count(*) FROM t"
        ),
        "2"
    );
    assert!(db.in_transaction());
    assert_eq!(run(&mut db, "INSERT INTO t VALUES(3)"), "");
    assert_eq!(script(&mut db, "ROLLBACK; SELECT count(*) FROM t"), "0");
    assert!(!db.in_transaction());
    assert_eq!(
        script(
            &mut db,
            "BEGIN; INSERT INTO t VALUES(1); COMMIT; BEGIN; INSERT INTO t VALUES(2); \
             ROLLBACK; SELECT a FROM t"
        ),
        "1"
    );
    assert!(!db.in_transaction());
}

#[test]
fn script_that_stops_at_an_error_keeps_the_transaction_open() {
    let mut db = Database::new();
    assert_eq!(
        script(
            &mut db,
            "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); BEGIN; \
             INSERT INTO t VALUES(2); SELECT nosuch FROM t; INSERT INTO t VALUES(3)"
        ),
        "error: statement 5: no such column: nosuch"
    );
    // The statements before the error are done, inside the transaction, and the statement
    // after it did not run.
    assert!(db.in_transaction());
    assert_eq!(run(&mut db, "SELECT a FROM t"), "1 | 2");
    assert_eq!(script(&mut db, "COMMIT; SELECT a FROM t"), "1 | 2");
    assert!(!db.in_transaction());
    // A `ROLLBACK` after the error undoes each change since the `BEGIN`.
    assert_eq!(
        script(
            &mut db,
            "BEGIN; INSERT INTO t VALUES(3); SELECT nosuch FROM t; COMMIT"
        ),
        "error: statement 3: no such column: nosuch"
    );
    assert!(db.in_transaction());
    assert_eq!(script(&mut db, "ROLLBACK; SELECT a FROM t"), "1 | 2");
    // An error of a statement of the transaction ends no transaction.
    assert_eq!(
        script(&mut db, "BEGIN; BEGIN; COMMIT"),
        "error: statement 2: cannot start a transaction within a transaction"
    );
    assert!(db.in_transaction());
    assert_eq!(run(&mut db, "COMMIT"), "");
}

#[test]
fn limits_count_inside_a_transaction_and_a_rollback_gives_back_nothing() {
    let mut db = Database::new();
    assert_eq!(
        script(
            &mut db,
            "CREATE TABLE d(a INTEGER); \
             INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)"
        ),
        ""
    );
    db.set_row_combination_limit(250);
    db.set_result_row_limit(50);
    // 100 row combinations inside a transaction, and a `ROLLBACK`: they stay counted.
    assert_eq!(
        script(&mut db, "BEGIN; SELECT 1 FROM d, d WHERE 0; ROLLBACK"),
        ""
    );
    assert_eq!(
        script(
            &mut db,
            "BEGIN; INSERT INTO d SELECT 1 FROM d, d WHERE 0; ROLLBACK"
        ),
        ""
    );
    // 200 so far, so 100 more is above the limit, inside a transaction too.
    assert_eq!(
        script(&mut db, "BEGIN; SELECT 1 FROM d, d"),
        "error: statement 2: too many row combinations: this SELECT reads 100, the statements \
         before it read 200, and the limit is 250"
    );
    assert!(db.in_transaction());
    assert_eq!(run(&mut db, "SELECT count(*) FROM d"), "10");
    assert_eq!(
        run(&mut db, "SELECT 1 FROM d, d"),
        "error: too many row combinations: this SELECT reads 100, the statements before it \
         read 210, and the limit is 250"
    );
    // The result row limit holds inside a transaction.
    db.set_row_combination_limit(10_000);
    assert_eq!(
        run(&mut db, "SELECT 1 FROM d, d"),
        "error: the result has more than 50 rows"
    );
    assert_eq!(run(&mut db, "ROLLBACK"), "");
    assert_eq!(
        run(&mut db, "SELECT 1 FROM d, d"),
        "error: the result has more than 50 rows"
    );
}
