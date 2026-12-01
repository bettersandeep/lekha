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

// Tests of ticket #215: the undo log in place of a copy at `BEGIN`.

use super::{Transaction, Undo};
use crate::select::{Limits, Table, execute_statement};

/// Runs one statement on the tables, with no limit, and gives its error text.
fn step(tables: &mut Vec<Table>, transaction: &mut Transaction, sql: &str) -> Result<(), String> {
    execute_statement(tables, &mut Limits::default(), transaction, sql)
        .map(drop)
        .map_err(|error| error.to_string())
}

/// The entries of the log as text, in their order. `None` when no transaction is open.
fn entries(transaction: &Transaction) -> Option<Vec<String>> {
    let log = transaction.log.as_ref()?;
    let text = |undo: &Undo| match undo {
        Undo::Insert { table, rows } => format!("insert {table} {rows}"),
        Undo::Delete { table, removed } => {
            let places: Vec<usize> = removed.iter().map(|(at, _)| *at).collect();
            format!("delete {table} {places:?}")
        }
        Undo::Update { table, changed } => {
            let places: Vec<usize> = changed.iter().map(|(at, _)| *at).collect();
            format!("update {table} {places:?}")
        }
        Undo::CreateTable => "create table".to_string(),
        Undo::DropTable { at, table } => format!("drop table {at} {}", table.name),
        Undo::CreateIndex { table } => format!("create index {table}"),
        Undo::DropIndex { table, at, index } => format!("drop index {table} {at} {}", index.name),
    };
    Some(log.iter().map(text).collect())
}

#[test]
fn begin_starts_an_empty_log_and_each_change_adds_one_entry() {
    let mut tables = Vec::new();
    let mut transaction = Transaction::default();
    for sql in [
        "CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)",
        "CREATE UNIQUE INDEX ib ON t(b)",
        "CREATE INDEX ia ON t(a)",
        "INSERT INTO t VALUES(1, 1), (2, 2), (3, 3)",
    ] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    // No transaction, no log.
    assert_eq!(entries(&transaction), None);
    assert_eq!(step(&mut tables, &mut transaction, "BEGIN"), Ok(()));
    assert_eq!(entries(&transaction), Some(Vec::new()));
    let mut want: Vec<String> = Vec::new();
    for (sql, entry) in [
        // The rows of before. Ticket #224: the entry holds no key.
        ("INSERT INTO t VALUES(4, 4), (5, 5)", "insert 0 3"),
        ("DELETE FROM t WHERE a = 2 OR a = 4", "delete 0 [1, 3]"),
        ("CREATE TABLE u(c INTEGER)", "create table"),
        ("INSERT INTO u SELECT a FROM t", "insert 1 0"),
        ("CREATE INDEX ic ON u(c)", "create index 1"),
        ("DROP INDEX ib", "drop index 0 0 ib"),
        ("DROP TABLE u", "drop table 1 u"),
    ] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
        want.push(entry.to_string());
        assert_eq!(entries(&transaction).as_ref(), Some(&want), "{sql}");
    }
    // A statement that is an error, and a statement that changes no row, add no entry.
    for sql in [
        "INSERT INTO t VALUES(6, 6), (1, 7), (8, 8)",
        "DELETE FROM t WHERE CASE WHEN a = 3 THEN abs(-9223372036854775807 - 1) ELSE 0 END",
        "DROP TABLE nosuch",
        "DROP INDEX ib",
        "CREATE TABLE t(x INTEGER)",
        "CREATE INDEX ia ON t(b)",
        "DELETE FROM t WHERE a > 100",
        "INSERT INTO t SELECT a, b FROM t WHERE 0",
        "DROP TABLE IF EXISTS nosuch",
        "SELECT a FROM t",
        "BEGIN",
    ] {
        let _ = step(&mut tables, &mut transaction, sql);
        assert_eq!(entries(&transaction).as_ref(), Some(&want), "{sql}");
    }
    assert_eq!(step(&mut tables, &mut transaction, "COMMIT"), Ok(()));
    assert_eq!(entries(&transaction), None);
    assert_eq!(
        step(&mut tables, &mut transaction, "INSERT INTO t VALUES(2, 4)"),
        Ok(())
    );
    assert_eq!(entries(&transaction), None);
}

/// The order of the rows after a `ROLLBACK` of a `DELETE`. Measured on SQLite 3.46.1 with
/// `SELECT a FROM t NOT INDEXED`: `docs/sqlite-measurements.md`, section `mod transaction`.
#[test]
fn rollback_gives_back_the_rows_in_their_order_and_each_unique_check() {
    let mut db = Database::new();
    check(
        &mut db,
        &[
            ("CREATE TABLE t(a INTEGER)", ""),
            ("INSERT INTO t VALUES(5), (1), (4), (2), (3)", ""),
            ("BEGIN", ""),
            ("DELETE FROM t WHERE a = 1 OR a = 2", ""),
            ("INSERT INTO t VALUES(1)", ""),
            ("SELECT a FROM t", "5 | 4 | 3 | 1"),
            ("ROLLBACK", ""),
            ("SELECT a FROM t", "5 | 1 | 4 | 2 | 3"),
            // The keys of a unique index come back with the rows.
            ("CREATE UNIQUE INDEX ia ON t(a)", ""),
            ("BEGIN", ""),
            ("DELETE FROM t WHERE a = 1 OR a = 2", ""),
            ("INSERT INTO t VALUES(1)", ""),
            ("DROP INDEX ia", ""),
            ("ROLLBACK", ""),
            (
                "INSERT INTO t VALUES(1)",
                "error: UNIQUE constraint failed: t.a",
            ),
            ("INSERT INTO t VALUES(6)", ""),
            ("SELECT count(*) FROM t", "6"),
            // The keys of an `INTEGER PRIMARY KEY`: an undone `INSERT` frees its keys, and an
            // undone `DELETE` takes its keys back.
            ("CREATE TABLE p(k INTEGER PRIMARY KEY, a INTEGER)", ""),
            ("INSERT INTO p VALUES(3, 0), (1, 0), (2, 0)", ""),
            ("BEGIN", ""),
            ("INSERT INTO p VALUES(4, 0)", ""),
            ("DELETE FROM p WHERE k = 1", ""),
            ("INSERT INTO p VALUES(1, 9)", ""),
            ("ROLLBACK", ""),
            (
                "INSERT INTO p VALUES(1, 0)",
                "error: UNIQUE constraint failed: p.k",
            ),
            ("INSERT INTO p VALUES(4, 0)", ""),
            ("SELECT count(*) FROM p", "4"),
        ],
    );
}

/// Ticket #215, review round 1: the undo of a `DELETE` puts the rows back in place. The rows
/// keep their vector, so no new vector is made and the rows before the first place of the
/// `DELETE` do not move, and the rows come back at their places with their keys.
#[test]
fn rollback_of_a_delete_puts_the_rows_back_in_their_vector() {
    let mut tables = Vec::new();
    let mut transaction = Transaction::default();
    for sql in [
        "CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)",
        "CREATE UNIQUE INDEX ib ON t(b)",
        "CREATE INDEX ia ON t(a)",
    ] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    let rows: Vec<String> = (1..=1000).map(|a| format!("({a}, {})", 2000 - a)).collect();
    let sql = format!("INSERT INTO t VALUES{}", rows.join(", "));
    assert_eq!(step(&mut tables, &mut transaction, &sql), Ok(()));
    let before = tables.clone();
    let buffer = tables[0].rows.as_ptr();
    for sql in [
        "BEGIN",
        "DELETE FROM t WHERE a = 900 OR a = 901 OR a > 995 OR a = 950",
        "DELETE FROM t WHERE a = 920",
        "ROLLBACK",
    ] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    assert!(tables == before);
    assert_eq!(tables[0].rows.as_ptr(), buffer);
    // The first and the last row of the table come back too.
    for sql in ["BEGIN", "DELETE FROM t WHERE a = 1 OR a = 1000", "ROLLBACK"] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    assert!(tables == before);
    assert_eq!(tables[0].rows.as_ptr(), buffer);
}

/// Numbers with a fixed seed: the generator of the test
/// `real_text_of_18_digits_is_the_text_of_the_exact_number` in `src/lib.rs`.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }

    fn pick<'a>(&mut self, words: &[&'a str]) -> &'a str {
        words[self.below(words.len() as u64) as usize]
    }
}

/// One row of `VALUES` for a table `(a, b, c)`. A NULL in `a` is an error when `a` is the
/// primary key, and the text `'x'` in `a` is an error in each table.
fn values(numbers: &mut Numbers) -> String {
    let a = match numbers.below(24) {
        0 => "NULL".to_string(),
        1 => "'x'".to_string(),
        _ => numbers.below(12).to_string(),
    };
    let b = match numbers.below(6) {
        0 => "NULL".to_string(),
        _ => numbers.below(20).to_string(),
    };
    let c = match numbers.below(4) {
        0 => "NULL".to_string(),
        c => format!("'c{c}'"),
    };
    format!("({a}, {b}, {c})")
}

/// One statement of a generated script, on the tables `t0` to `t2` and the indexes `i0` to
/// `i2`. Many of them are errors: a table that exists, a key clash, a name that is gone.
fn generated(numbers: &mut Numbers) -> String {
    let table = format!("t{}", numbers.below(3));
    let other = format!("t{}", numbers.below(3));
    let index = format!("i{}", numbers.below(3));
    match numbers.below(30) {
        0 => format!("CREATE TABLE {table}(a INTEGER PRIMARY KEY, b INTEGER, c TEXT)"),
        1 => format!("CREATE TABLE {table}(a INTEGER, b INTEGER, c TEXT)"),
        2 => format!("DROP TABLE {table}"),
        3 => format!("DROP TABLE IF EXISTS {table}"),
        4 | 5 => {
            let columns = numbers.pick(&["b", "c, b", "a"]);
            format!("CREATE INDEX {index} ON {table}({columns})")
        }
        6 | 7 => {
            let columns = numbers.pick(&["b", "b, c", "c"]);
            format!("CREATE UNIQUE INDEX {index} ON {table}({columns})")
        }
        8 | 9 => format!("DROP INDEX {index}"),
        10..=15 => {
            let count = 1 + numbers.below(4);
            let rows: Vec<String> = (0..count).map(|_| values(numbers)).collect();
            format!("INSERT INTO {table} VALUES{}", rows.join(", "))
        }
        // The third row of four has the values of the first: a key clash in a middle row.
        16 => {
            let first = values(numbers);
            let second = values(numbers);
            let fourth = values(numbers);
            format!("INSERT INTO {table} VALUES{first}, {second}, {first}, {fourth}")
        }
        17 | 18 => {
            let add = numbers.below(10);
            let filter = numbers.pick(&["", " WHERE b > 10", " WHERE a < 5"]);
            format!("INSERT INTO {table} SELECT a + {add}, b, c FROM {other}{filter}")
        }
        19..=22 => {
            let filter = numbers.pick(&[
                "",
                " WHERE b > 10",
                " WHERE a < 6",
                " WHERE a = b",
                " WHERE CASE WHEN a = 3 THEN abs(-9223372036854775807 - 1) ELSE a > 4 END",
            ]);
            format!("DELETE FROM {table}{filter}")
        }
        23 => format!("SELECT a, b, c FROM {table}"),
        24..=26 => numbers
            .pick(&[
                "BEGIN",
                "BEGIN TRANSACTION",
                "BEGIN DEFERRED",
                "BEGIN DEFERRED TRANSACTION",
                "BEGIN IMMEDIATE",
                "BEGIN IMMEDIATE TRANSACTION",
                "BEGIN EXCLUSIVE",
                "begin exclusive transaction",
            ])
            .to_string(),
        27 => numbers
            .pick(&["COMMIT", "COMMIT TRANSACTION", "END", "end transaction"])
            .to_string(),
        _ => numbers
            .pick(&["ROLLBACK", "ROLLBACK TRANSACTION", "rollback"])
            .to_string(),
    }
}

/// The kind of each entry of the log, as an index of the seven kinds. The kind 6, an
/// `UPDATE`, comes after the six of ticket #215, so their numbers stay.
fn kinds(transaction: &Transaction) -> Vec<usize> {
    let kind = |undo: &Undo| match undo {
        Undo::Insert { .. } => 0,
        Undo::Delete { .. } => 1,
        Undo::CreateTable => 2,
        Undo::DropTable { .. } => 3,
        Undo::CreateIndex { .. } => 4,
        Undo::DropIndex { .. } => 5,
        Undo::Update { .. } => 6,
    };
    transaction.log.iter().flatten().map(kind).collect()
}

/// The old way of ticket #210 is the oracle: a full copy of the tables at each `BEGIN`.
/// After each `ROLLBACK` the tables are equal to that copy: the rows in their order, the
/// keys, and the indexes in their order with their keys. A statement that is an error
/// changes no table and adds no entry, and `COMMIT` and `END` change no table.
#[test]
fn rollback_gives_back_the_copy_of_the_begin_in_1000_generated_scripts() {
    let mut numbers = Numbers(215);
    // The rollbacks that undid a change, and the entries of each kind that they undid.
    let mut undone = 0;
    let mut undone_kinds = [0usize; 6];
    let mut errors = 0;
    // Each script starts with two tables that have rows, one of them with a primary key.
    let setup = [
        "CREATE TABLE t0(a INTEGER PRIMARY KEY, b INTEGER, c TEXT)",
        "CREATE TABLE t1(a INTEGER, b INTEGER, c TEXT)",
        "INSERT INTO t0 VALUES(1, 1, 'c1'), (2, 12, 'c2'), (3, 3, 'c3'), (4, 14, NULL)",
        "INSERT INTO t1 VALUES(1, 1, 'c1'), (2, 12, 'c2'), (3, 3, 'c3'), (4, NULL, 'c1')",
    ];
    for script in 0..1000 {
        let mut tables: Vec<Table> = Vec::new();
        let mut transaction = Transaction::default();
        let mut copy: Option<Vec<Table>> = None;
        let mut statements: Vec<String> = Vec::new();
        let script_sql = setup
            .iter()
            .map(|sql| sql.to_string())
            .chain(std::iter::repeat_with(|| generated(&mut numbers)))
            .take(setup.len() + 60);
        for sql in script_sql {
            statements.push(sql.clone());
            let at = format!("script {script}: {}", statements.join("; "));
            let before = tables.clone();
            let logged = kinds(&transaction);
            let was_open = transaction.is_open();
            if step(&mut tables, &mut transaction, &sql).is_err() {
                errors += 1;
                assert!(tables == before, "{at}");
                assert_eq!(kinds(&transaction), logged, "{at}");
                assert_eq!(transaction.is_open(), was_open, "{at}");
                continue;
            }
            match (was_open, transaction.is_open()) {
                (false, true) => copy = Some(tables.clone()),
                (true, false) => {
                    let copy = copy.take().expect("a copy for each BEGIN");
                    if sql.to_ascii_uppercase().starts_with("ROLLBACK") {
                        assert!(tables == copy, "{at}");
                        if before != copy {
                            undone += 1;
                        }
                        for kind in logged {
                            undone_kinds[kind] += 1;
                        }
                    } else {
                        assert!(tables == before, "{at}");
                    }
                }
                _ => {}
            }
        }
    }
    // Each kind of entry was undone often enough to matter.
    println!("undo log oracle: undone {undone}, kinds {undone_kinds:?}, errors {errors}");
    assert!(
        undone >= 1000 && undone_kinds.iter().all(|count| *count >= 100),
        "undone {undone}, kinds {undone_kinds:?}, errors {errors}"
    );
}

// Tests of ticket #224: a `ROLLBACK` that cannot fit changes nothing, and the entry of an
// `INSERT` holds no key.

/// A log that does not fit the tables is made here, in test code: no statement makes one.
/// Each bad entry goes into the log of an open transaction, and then `ROLLBACK` is an error
/// that names it. The tables and the log stay as they were, and the transaction stays open.
/// Some of the bad entries fit the tables of now and not the tables just before their undo,
/// so the check follows the order of the undo.
#[test]
fn rollback_of_a_log_that_does_not_fit_changes_nothing_and_keeps_the_transaction_open() {
    let mut tables = Vec::new();
    let mut transaction = Transaction::default();
    for sql in [
        "CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)",
        "CREATE UNIQUE INDEX ib ON t(b)",
        "CREATE TABLE u(c INTEGER)",
        "INSERT INTO t VALUES(1, 1), (2, 2), (3, 3)",
        "BEGIN",
    ] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    let begin = tables.clone();
    for sql in [
        "INSERT INTO t VALUES(4, 4), (5, 5)",
        "DELETE FROM t WHERE a = 2",
        "CREATE TABLE v(d INTEGER)",
        "INSERT INTO v VALUES(1)",
        "CREATE INDEX iu ON u(c)",
    ] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    let logged = entries(&transaction).expect("an open transaction");
    let want = [
        "insert 0 3",
        "delete 0 [1]",
        "create table",
        "insert 2 0",
        "create index 1",
    ];
    assert_eq!(logged, want);
    let before = tables.clone();
    let row = tables[0].rows[0].clone();
    let mut short = row.clone();
    short.pop();
    let ib = tables[0].indexes[0].clone();
    let u = tables[1].clone();
    // The place of the bad entry in the log, the entry, its number in the error, and the
    // entry in words.
    let cases: Vec<(usize, Undo, usize, &str)> = vec![
        (
            0,
            Undo::Insert { table: 9, rows: 0 },
            1,
            "the undo of an INSERT on the table at place 9, back to 0 rows",
        ),
        // `v` is at place 2 now, and gone after the undo of its `CREATE TABLE`.
        (
            0,
            Undo::Insert { table: 2, rows: 0 },
            1,
            "the undo of an INSERT on the table at place 2, back to 0 rows",
        ),
        (
            5,
            Undo::Insert { table: 0, rows: 5 },
            6,
            "the undo of an INSERT on the table at place 0, back to 5 rows",
        ),
        (
            5,
            Undo::Delete {
                table: 0,
                removed: vec![(1, row.clone()), (0, row.clone())],
            },
            6,
            "the undo of a DELETE of 2 rows on the table at place 0",
        ),
        (
            5,
            Undo::Delete {
                table: 0,
                removed: vec![(5, row.clone())],
            },
            6,
            "the undo of a DELETE of 1 row on the table at place 0",
        ),
        (
            5,
            Undo::Delete {
                table: 0,
                removed: vec![(1, short)],
            },
            6,
            "the undo of a DELETE of 1 row on the table at place 0",
        ),
        (
            5,
            Undo::CreateIndex { table: 2 },
            6,
            "the undo of a CREATE INDEX on the table at place 2",
        ),
        // `u` has an index now, and none after the undo of its `CREATE INDEX`.
        (
            0,
            Undo::CreateIndex { table: 1 },
            1,
            "the undo of a CREATE INDEX on the table at place 1",
        ),
        (
            5,
            Undo::DropIndex {
                table: 0,
                at: 2,
                index: ib.clone(),
            },
            6,
            "the undo of a DROP INDEX of ib at place 2 of the table at place 0",
        ),
        // `ib` is on the second column, and `v` has one column.
        (
            5,
            Undo::DropIndex {
                table: 2,
                at: 0,
                index: ib,
            },
            6,
            "the undo of a DROP INDEX of ib at place 0 of the table at place 2",
        ),
        (
            5,
            Undo::DropTable { at: 4, table: u },
            6,
            "the undo of a DROP TABLE of u at place 4",
        ),
    ];
    for (at, undo, number, what) in cases {
        let error = format!("the undo log does not fit the tables at entry {number} of 6: {what}");
        let log = transaction.log.as_mut().expect("an open transaction");
        log.insert(at, undo);
        assert_eq!(
            step(&mut tables, &mut transaction, "ROLLBACK"),
            Err(error.clone())
        );
        assert!(tables == before, "{error}");
        assert!(transaction.is_open(), "{error}");
        let log = transaction.log.as_mut().expect("an open transaction");
        assert_eq!(log.len(), 6, "{error}");
        log.remove(at);
        assert_eq!(entries(&transaction).as_ref(), Some(&logged), "{error}");
    }
    // The log of the statements fits, and the `ROLLBACK` gives back the tables of the `BEGIN`.
    assert_eq!(step(&mut tables, &mut transaction, "ROLLBACK"), Ok(()));
    assert!(tables == begin);
    assert!(!transaction.is_open());

    // The undo of a `CREATE TABLE` with no table.
    let mut tables = Vec::new();
    assert_eq!(step(&mut tables, &mut transaction, "BEGIN"), Ok(()));
    transaction.record(Undo::CreateTable);
    assert_eq!(
        step(&mut tables, &mut transaction, "ROLLBACK"),
        Err(
            "the undo log does not fit the tables at entry 1 of 1: the undo of a CREATE TABLE"
                .to_string()
        )
    );
    assert!(tables.is_empty());
    assert!(transaction.is_open());
}

/// The entry of an `INSERT ... SELECT` of 1000 rows is the place of the table and the number
/// of rows before it, and nothing else: the pattern names each field of `Undo::Insert`, so a
/// field for keys would not compile here. The undo takes the primary key values and the keys
/// of the unique indexes from the rows that it removes, also after a `DELETE` and a
/// `DROP INDEX` that the same `ROLLBACK` undoes first.
#[test]
fn insert_entry_holds_no_key_and_its_undo_takes_the_keys_from_the_rows() {
    let mut tables = Vec::new();
    let mut transaction = Transaction::default();
    let rows: Vec<String> = (1..=1000).map(|a| format!("({a}, 'z')")).collect();
    let values = format!("INSERT INTO s VALUES{}", rows.join(", "));
    for sql in [
        "CREATE TABLE s(a INTEGER, c TEXT)",
        &values,
        "CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER, c TEXT)",
        "CREATE UNIQUE INDEX ib ON t(b)",
        "CREATE INDEX ia ON t(a)",
        "CREATE UNIQUE INDEX icb ON t(c, b)",
        "INSERT INTO t VALUES(1, 1, 'x'), (2, 2, NULL), (3, 3, 'y')",
    ] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    let begin = tables.clone();
    let insert = "INSERT INTO t SELECT a + 10, a + 10, c FROM s";
    for sql in ["BEGIN", insert] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    let log = transaction.log.as_ref().expect("an open transaction");
    let [Undo::Insert { table, rows }] = log.as_slice() else {
        panic!("one entry of an INSERT: {:?}", entries(&transaction));
    };
    assert_eq!((*table, *rows), (1, 3));
    assert_eq!(tables[1].rows.len(), 1003);
    assert_eq!(step(&mut tables, &mut transaction, "ROLLBACK"), Ok(()));
    assert!(tables == begin);
    // The keys are free again: the same rows go in with no error.
    for sql in ["BEGIN", insert] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    for sql in [
        "DELETE FROM t WHERE a > 500 OR a = 2",
        "DROP INDEX ib",
        "INSERT INTO t VALUES(2000, 2000, 'z')",
        "ROLLBACK",
    ] {
        assert_eq!(step(&mut tables, &mut transaction, sql), Ok(()), "{sql}");
    }
    assert!(tables == begin);
}

// Tests of ticket #158: the oracle of ticket #215 with the statements of ticket #158.

/// One statement of a generated script with the statements of ticket #158: each statement
/// of `generated`, an `UPDATE` of a plain column, of the primary key and of a column with a
/// unique index, an `UPDATE` that fails at its third row, each `INSERT OR` form, `REPLACE`,
/// `DEFAULT`, and `DELETE` and `UPDATE` with `ORDER BY` and `LIMIT`.
fn generated_158(numbers: &mut Numbers) -> String {
    let table = format!("t{}", numbers.below(3));
    let rule = numbers.pick(&[
        "",
        "OR ROLLBACK ",
        "OR ABORT ",
        "OR FAIL ",
        "OR IGNORE ",
        "OR REPLACE ",
    ]);
    let filter = numbers.pick(&["", " WHERE b > 10", " WHERE a < 6", " WHERE a = b"]);
    match numbers.below(24) {
        0..=7 => generated(numbers),
        8 => {
            let value = numbers.below(4);
            format!("UPDATE {rule}{table} SET c = 'u{value}'{filter}")
        }
        9 | 10 => {
            let add = numbers.below(4);
            format!("UPDATE {rule}{table} SET a = a + {add}{filter}")
        }
        11 | 12 => {
            let add = numbers.below(3);
            format!("UPDATE {rule}{table} SET b = b + {add}{filter}")
        }
        // The rows of the setup have `a` 1, 2, 3 and 4: in the order of the rowids the third
        // row clashes with the first one, or its value is an error.
        13 => format!("UPDATE {rule}{table} SET b = b + 1, a = CASE WHEN a = 3 THEN 1 ELSE a END"),
        14 => format!(
            "UPDATE {rule}{table} SET b = CASE WHEN a = 3 THEN abs(-9223372036854775807 - 1) \
             ELSE b + 1 END"
        ),
        15 | 16 => {
            let count = 1 + numbers.below(3);
            let rows: Vec<String> = (0..count).map(|_| values(numbers)).collect();
            format!("INSERT {rule}INTO {table} VALUES{}", rows.join(", "))
        }
        17 => format!("REPLACE INTO {table} VALUES{}", values(numbers)),
        18 => format!("CREATE TABLE {table}(a INTEGER, b INTEGER DEFAULT 7, c TEXT DEFAULT 'd')"),
        19 => match numbers.below(2) {
            0 => {
                let a = numbers.below(12);
                format!("INSERT {rule}INTO {table}(a) VALUES ({a})")
            }
            _ => format!("INSERT {rule}INTO {table} DEFAULT VALUES"),
        },
        20 => {
            let count = numbers.below(3);
            format!("DELETE FROM {table}{filter} ORDER BY a DESC LIMIT {count}")
        }
        21 => {
            let sql = format!("UPDATE {rule}{table} SET b = b * 2{filter}");
            sql + " ORDER BY a LIMIT 2"
        }
        22 => "BEGIN".to_string(),
        _ => "ROLLBACK".to_string(),
    }
}

/// The oracle of `rollback_gives_back_the_copy_of_the_begin_in_1000_generated_scripts`, with
/// the statements of `generated_158`. Two errors change the tables, as in SQLite: a constraint
/// error of `OR FAIL` keeps the changes of the rows before the row that failed, with their
/// entries in the log, and a constraint error of `OR ROLLBACK` in a transaction gives back the
/// tables of its `BEGIN` and ends it. Each other error changes no table and adds no entry.
#[test]
fn rollback_gives_back_the_copy_of_the_begin_with_the_statements_of_ticket_158() {
    let mut numbers = Numbers(158);
    let mut undone = 0;
    let mut undone_kinds = [0usize; 7];
    let mut errors = 0;
    let mut kept_by_fail = 0;
    let mut rolled_back = 0;
    let setup = [
        "CREATE TABLE t0(a INTEGER PRIMARY KEY, b INTEGER, c TEXT)",
        "CREATE TABLE t1(a INTEGER, b INTEGER, c TEXT)",
        "CREATE UNIQUE INDEX iu ON t1(b)",
        "INSERT INTO t0 VALUES(1, 1, 'c1'), (2, 12, 'c2'), (3, 3, 'c3'), (4, 14, NULL)",
        "INSERT INTO t1 VALUES(1, 1, 'c1'), (2, 12, 'c2'), (3, 3, 'c3'), (4, NULL, 'c1')",
    ];
    for script in 0..1000 {
        let mut tables: Vec<Table> = Vec::new();
        let mut transaction = Transaction::default();
        let mut copy: Option<Vec<Table>> = None;
        let mut statements: Vec<String> = Vec::new();
        let script_sql = setup
            .iter()
            .map(|sql| sql.to_string())
            .chain(std::iter::repeat_with(|| generated_158(&mut numbers)))
            .take(setup.len() + 60);
        for sql in script_sql {
            statements.push(sql.clone());
            let at = format!("script {script}: {}", statements.join("; "));
            let before = tables.clone();
            let logged = kinds(&transaction);
            let was_open = transaction.is_open();
            let upper = sql.to_ascii_uppercase();
            if let Err(error) = step(&mut tables, &mut transaction, &sql) {
                errors += 1;
                let constraint = error.starts_with("UNIQUE constraint failed");
                if constraint && upper.contains(" OR ROLLBACK ") && was_open {
                    let copy = copy.take().expect("a copy for each BEGIN");
                    assert!(!transaction.is_open(), "{at}");
                    assert!(tables == copy, "{at}");
                    rolled_back += 1;
                    continue;
                }
                assert_eq!(transaction.is_open(), was_open, "{at}");
                if constraint && upper.contains(" OR FAIL ") {
                    // The log has the entries of before and the entries of this statement.
                    assert!(kinds(&transaction).starts_with(&logged), "{at}");
                    kept_by_fail += usize::from(tables != before);
                    continue;
                }
                assert!(tables == before, "{at}");
                assert_eq!(kinds(&transaction), logged, "{at}");
                continue;
            }
            match (was_open, transaction.is_open()) {
                (false, true) => copy = Some(tables.clone()),
                (true, false) => {
                    let copy = copy.take().expect("a copy for each BEGIN");
                    if upper.starts_with("ROLLBACK") {
                        assert!(tables == copy, "{at}");
                        if before != copy {
                            undone += 1;
                        }
                        for kind in logged {
                            undone_kinds[kind] += 1;
                        }
                    } else {
                        assert!(tables == before, "{at}");
                    }
                }
                _ => {}
            }
        }
    }
    println!(
        "undo log oracle of ticket 158: undone {undone}, kinds {undone_kinds:?}, errors \
         {errors}, kept by OR FAIL {kept_by_fail}, OR ROLLBACK {rolled_back}"
    );
    assert!(
        undone >= 1000
            && undone_kinds[0] >= 100
            && undone_kinds[1] >= 100
            && undone_kinds[6] >= 100
            && kept_by_fail >= 10
            && rolled_back >= 10,
        "undone {undone}, kinds {undone_kinds:?}, errors {errors}, kept by OR FAIL \
         {kept_by_fail}, OR ROLLBACK {rolled_back}"
    );
}
