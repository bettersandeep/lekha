//! Tests of the work limit of ticket #218: `Database::set_work_limit`.

use crate::{Database, Value};

/// The rows of a script as text, or `error: <text>`.
fn script(db: &mut Database, sql: &str) -> String {
    match db.execute_script(sql) {
        Ok(rows) => format!("{rows:?}"),
        Err(error) => format!("error: {error}"),
    }
}

/// A new database with this work limit and no other limit.
fn limited(limit: u64) -> Database {
    let mut db = Database::new();
    db.set_work_limit(limit);
    db
}

/// The units of work of a script on a new database: the lowest work limit with which it runs
/// with no error. A script that is an error with each limit is a failed test.
fn work(sql: &str) -> u64 {
    let works = |limit: u64| limited(limit).execute_script(sql).is_ok();
    let mut high = 1_000_000;
    assert!(works(high), "{sql}: {}", script(&mut limited(high), sql));
    let mut low = 0;
    if works(low) {
        return 0;
    }
    // `works(low)` is false and `works(high)` is true.
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if works(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

/// The units of work of the statements of `sql` after the statements of `setup`.
fn units(setup: &str, sql: &str) -> u64 {
    work(&format!("{setup}; {sql}")) - work(setup)
}

/// The error text of the work limit.
fn too_much(needs: u64, before: u64, limit: u64) -> String {
    format!(
        "too much work: this statement needs {needs} units of work or more, the statements \
         before it did {before}, and the work limit is {limit}"
    )
}

/// The table `d` with the 10 rows 0 to 9: 10 units, one for each row of the `INSERT`.
const TEN: &str = "CREATE TABLE d(a INTEGER); \
                   INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)";

#[test]
fn new_database_has_no_work_limit() {
    let mut db = Database::new();
    assert_eq!(db.limits().work, None);
    let sql = format!("{TEN}; {}", "DELETE FROM d WHERE a < 0; ".repeat(1000));
    assert_eq!(script(&mut db, &sql), "[]");
    db.set_work_limit(7);
    assert_eq!(db.limits().work, Some(7));
}

#[test]
fn each_row_that_a_select_reads_sorts_or_groups_is_one_unit() {
    assert_eq!(work(TEN), 10);
    for (sql, want) in [
        // The row combinations, as the limit of row combinations counts them.
        ("SELECT 1 FROM d x, d y", 100),
        ("SELECT COUNT(*) FROM d x, d y", 100),
        ("SELECT 1", 0),
        ("SELECT 1 FROM d WHERE 0", 10),
        // A sort, a group and a `DISTINCT` take each row that the `WHERE` keeps.
        ("SELECT x.a FROM d x, d y ORDER BY x.a", 200),
        ("SELECT x.a FROM d x, d y WHERE y.a < 5 ORDER BY x.a", 150),
        ("SELECT x.a FROM d x, d y ORDER BY x.a LIMIT 1", 200),
        ("SELECT x.a FROM d x, d y GROUP BY x.a", 200),
        ("SELECT DISTINCT x.a FROM d x, d y", 200),
        // The 10 groups are 10 rows of the `DISTINCT` and 10 rows of the sort.
        (
            "SELECT DISTINCT x.a FROM d x, d y GROUP BY x.a ORDER BY 1 DESC",
            220,
        ),
        // Each run of a subquery reads its table: 10 rows, and 10 runs of 10.
        (
            "SELECT (SELECT COUNT(*) FROM d y WHERE y.a < x.a) FROM d x",
            110,
        ),
        ("SELECT (SELECT COUNT(*) FROM d)", 10),
    ] {
        assert_eq!(units(TEN, sql), want, "{sql}");
    }
}

#[test]
fn each_row_that_a_change_reads_or_writes_is_one_unit() {
    let keyed = "CREATE TABLE k(p INTEGER PRIMARY KEY, b INTEGER); \
                 CREATE UNIQUE INDEX kb ON k(b); CREATE INDEX kp ON k(p); \
                 INSERT INTO k SELECT a, a FROM d";
    // 10 rows read and 10 written, each with a key of one unique index.
    assert_eq!(units(TEN, keyed), 30);
    let setup = format!("{TEN}; {keyed}");
    for (sql, want) in [
        // An `INSERT` writes each row, and each key of a unique index.
        ("INSERT INTO d VALUES(10), (11)", 2),
        ("INSERT INTO d SELECT a FROM d", 20),
        ("INSERT INTO k VALUES(10, 10), (11, 11)", 4),
        // A `DELETE` reads each row. When it removes a row, it reads each row again, and
        // each row that stays one more time for the primary key and for each unique index.
        ("DELETE FROM d WHERE a < 0", 10),
        ("DELETE FROM d WHERE a = 3", 20),
        ("DELETE FROM d", 20),
        ("DELETE FROM k WHERE p = 3", 10 + 10 + 9 * 2),
        // A `WHERE` that is false before the rows still gives an answer for each row.
        ("DELETE FROM d WHERE 0", 10),
        // A unique index reads each row, and an index that is not unique reads none.
        ("CREATE UNIQUE INDEX da ON d(a)", 10),
        ("CREATE INDEX da ON d(a)", 0),
        ("CREATE TABLE e(a INTEGER)", 0),
        ("DROP TABLE d", 0),
        ("DROP INDEX kb", 0),
        ("BEGIN; COMMIT", 0),
        ("BEGIN; END", 0),
    ] {
        assert_eq!(units(&setup, sql), want, "{sql}");
    }
}

/// In a transaction each entry of the undo log is one unit more, one for each row of an
/// `INSERT` and of a `DELETE`, and the `ROLLBACK` that applies the log counts the same units.
#[test]
fn undo_log_and_rollback_count_each_entry() {
    for (sql, want) in [
        ("BEGIN; INSERT INTO d VALUES(10), (11)", 2 + 2),
        ("BEGIN; INSERT INTO d VALUES(10), (11); ROLLBACK", 2 + 2 + 2),
        ("BEGIN; INSERT INTO d VALUES(10), (11); COMMIT", 2 + 2),
        ("BEGIN; DELETE FROM d WHERE a = 3", 20 + 1),
        ("BEGIN; DELETE FROM d WHERE a = 3; ROLLBACK", 20 + 1 + 1),
        ("BEGIN; DELETE FROM d WHERE a < 3; ROLLBACK", 20 + 3 + 3),
        ("BEGIN; DELETE FROM d WHERE a < 0; ROLLBACK", 10),
        (
            "BEGIN; CREATE TABLE e(a INTEGER); DROP TABLE e; ROLLBACK",
            1 + 1 + 2,
        ),
        (
            "BEGIN; CREATE UNIQUE INDEX da ON d(a); ROLLBACK",
            10 + 1 + 1,
        ),
        (
            "BEGIN; CREATE INDEX da ON d(a); DROP INDEX da; ROLLBACK",
            1 + 1 + 2,
        ),
        // The undo of the `DELETE` puts 11 rows back, and the undo of the `INSERT` removes
        // the 1 row that it added.
        (
            "BEGIN; INSERT INTO d VALUES(10); DELETE FROM d; ROLLBACK",
            (1 + 1) + (11 + 11 + 11) + (11 + 1),
        ),
        ("BEGIN; ROLLBACK", 0),
    ] {
        assert_eq!(units(TEN, sql), want, "{sql}");
    }
    // The entry of a `DELETE` on a table with a primary key and a unique index: each removed
    // row is 1 unit for the row and 2 for the keys that the undo puts back. The `ROLLBACK`
    // counts the rows.
    let keyed = format!(
        "{TEN}; CREATE TABLE k(p INTEGER PRIMARY KEY, b INTEGER); \
         CREATE UNIQUE INDEX kb ON k(b); INSERT INTO k SELECT a, a FROM d"
    );
    assert_eq!(
        units(&keyed, "BEGIN; DELETE FROM k WHERE p < 3"),
        10 + 10 + 7 * 2 + 3 * 3
    );
    assert_eq!(
        units(&keyed, "BEGIN; DELETE FROM k WHERE p < 3; ROLLBACK"),
        10 + 10 + 7 * 2 + 3 * 3 + 3
    );
}

#[test]
fn work_adds_up_over_the_statements_and_the_calls() {
    let mut db = limited(50);
    // 10 units for the table, and 10 for each `DELETE` that removes no row.
    let deletes = "DELETE FROM d WHERE a < 0; ".repeat(4);
    assert_eq!(
        script(&mut db, &format!("{TEN}; {deletes}SELECT 5")),
        "[[Integer(5)]]"
    );
    assert_eq!(
        script(&mut db, "SELECT 6; DELETE FROM d WHERE a < 0"),
        format!("error: statement 2: {}", too_much(10, 50, 50))
    );
    // Over the calls of `execute` too.
    let mut db = limited(30);
    assert_eq!(script(&mut db, TEN), "[]");
    for _ in 0..2 {
        assert!(db.execute("SELECT a FROM d").is_ok());
    }
    assert_eq!(
        db.execute("SELECT a FROM d").unwrap_err().to_string(),
        too_much(10, 30, 30)
    );
    // A statement that needs no work still runs.
    assert_eq!(db.execute("SELECT 1").unwrap(), [[Value::Integer(1)]]);
    // The error of a sort names the units of the statement so far: its row combinations
    // and the rows of the sort.
    let mut db = limited(130);
    assert_eq!(script(&mut db, TEN), "[]");
    assert_eq!(
        db.execute("SELECT x.a FROM d x, d y ORDER BY x.a")
            .unwrap_err()
            .to_string(),
        too_much(200, 10, 130)
    );
}

/// A statement above the limit changes nothing and adds nothing: the same statement then
/// gives the same error, with the same work before it.
#[test]
fn statement_above_the_work_limit_changes_nothing() {
    let setup = format!("{TEN}; CREATE TABLE e(a INTEGER)");
    for (sql, units, check, want) in [
        (
            "INSERT INTO e SELECT a FROM d",
            20,
            "SELECT COUNT(*) FROM e",
            0,
        ),
        (
            "INSERT INTO e VALUES(1), (2), (3)",
            3,
            "SELECT COUNT(*) FROM e",
            0,
        ),
        (
            "DELETE FROM d WHERE a > 2",
            20,
            "SELECT COUNT(*) FROM d",
            10,
        ),
        ("DELETE FROM d", 20, "SELECT COUNT(*) FROM d", 10),
        ("SELECT DISTINCT a FROM d", 20, "SELECT COUNT(*) FROM d", 10),
        // No unique index was made, so a row with a value of another row goes in.
        (
            "CREATE UNIQUE INDEX da ON d(a)",
            10,
            "INSERT INTO d VALUES(0); SELECT COUNT(*) FROM d",
            11,
        ),
    ] {
        let mut db = Database::new();
        assert_eq!(script(&mut db, &setup), "[]", "{sql}");
        let limit = 10 + units - 1;
        db.set_work_limit(limit);
        let error = script(&mut db, sql);
        assert!(
            error.starts_with("error: too much work: "),
            "{sql}: {error}"
        );
        assert!(
            error.ends_with(&format!(
                "the statements before it did 10, and the work limit is {limit}"
            )),
            "{sql}: {error}"
        );
        assert_eq!(script(&mut db, sql), error, "{sql}");
        db.set_work_limit(u64::MAX);
        assert_eq!(
            script(&mut db, check),
            format!("[[Integer({want})]]"),
            "{sql}"
        );
    }
}

/// The rules of ticket #210 for a statement that is an error hold for this error too: the
/// transaction stays open with its changes, also after a `ROLLBACK` above the limit, and a
/// `ROLLBACK` gives back no work.
#[test]
fn work_limit_inside_a_transaction() {
    let mut db = Database::new();
    assert_eq!(script(&mut db, TEN), "[]");
    // 10 so far. The `INSERT` is 2 rows and 2 entries, and the `DELETE` needs 11.
    db.set_work_limit(15);
    assert_eq!(
        script(
            &mut db,
            "BEGIN; INSERT INTO d VALUES(10), (11); DELETE FROM d WHERE a > 5"
        ),
        format!("error: statement 3: {}", too_much(12, 14, 15))
    );
    assert!(db.in_transaction());
    // The undo of the `INSERT` is 2 units, and 1 is left.
    assert_eq!(
        script(&mut db, "ROLLBACK"),
        format!("error: {}", too_much(2, 14, 15))
    );
    assert!(db.in_transaction());
    db.set_work_limit(u64::MAX);
    assert_eq!(script(&mut db, "SELECT COUNT(*) FROM d"), "[[Integer(12)]]");
    assert_eq!(script(&mut db, "ROLLBACK"), "[]");
    assert!(!db.in_transaction());
    // 14, 12 for the count, 2 for the `ROLLBACK`, 10 for this count: 38.
    assert_eq!(script(&mut db, "SELECT COUNT(*) FROM d"), "[[Integer(10)]]");
    db.set_work_limit(38);
    assert_eq!(
        script(&mut db, "SELECT a FROM d"),
        format!("error: {}", too_much(10, 38, 38))
    );
}

#[test]
fn row_combination_limit_comes_before_the_work_limit() {
    let mut db = Database::new();
    assert_eq!(script(&mut db, TEN), "[]");
    db.set_row_combination_limit(50);
    db.set_work_limit(50);
    assert_eq!(
        script(&mut db, "SELECT 1 FROM d x, d y"),
        "error: too many row combinations: this SELECT reads 100, the statements before it \
         read 0, and the limit is 50"
    );
    // With no limit of row combinations, the same SELECT is above the work limit.
    let mut db = limited(50);
    assert_eq!(script(&mut db, TEN), "[]");
    assert_eq!(
        script(&mut db, "SELECT 1 FROM d x, d y"),
        format!("error: {}", too_much(100, 10, 50))
    );
    // A number of units that does not fit 64 bits: 10 to the power 30 row combinations.
    let from = vec!["d"; 30].join(", ");
    assert_eq!(
        script(&mut db, &format!("SELECT 1 FROM {from}")),
        "error: too much work: this statement needs more than 18446744073709551615 units of \
         work, the statements before it did 10, and the work limit is 50"
    );
}
