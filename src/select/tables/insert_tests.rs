//! Tests of ticket #114, part "Indexes and INSERT forms": `INSERT` with a `SELECT` and
//! with a column list. The expected results are the answers of SQLite 3.46.1 for the same
//! statements, except where a comment says that SQLite adds a row and this engine gives
//! an error. `docs/sqlite-measurements.md` has the measurements.

use super::super::testing::{check, check_on, run};
use super::super::{execute, execute_one};
use super::*;

/// The tables `t` and `u` of the measurements.
const TU: [(&str, &str); 4] = [
    ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
    ("CREATE TABLE u(x INTEGER, y INTEGER, z INTEGER)", ""),
    ("INSERT INTO t VALUES(1, 2), (3, 4)", ""),
    ("INSERT INTO u VALUES(7, 8, 9)", ""),
];

const THREE: &str = "error: table t has 2 columns but 3 values were supplied";
const ONE: &str = "error: table t has 2 columns but 1 values were supplied";

#[test]
fn insert_select_adds_one_row_for_each_row_of_the_select() {
    let mut tables = check(&TU);
    check_on(
        &mut tables,
        &[
            ("INSERT INTO t SELECT x, y FROM u", ""),
            // The `SELECT` reads the rows that the table has before the statement.
            ("INSERT INTO t SELECT * FROM t", ""),
            ("SELECT * FROM t", "1,2 | 3,4 | 7,8 | 1,2 | 3,4 | 7,8"),
            ("INSERT INTO t SELECT 5, 6", ""),
            ("INSERT INTO t SELECT a + 100, b FROM t WHERE a = 1", ""),
            ("INSERT INTO t SELECT DISTINCT a, a FROM t", ""),
            (
                "SELECT * FROM t",
                "1,2 | 3,4 | 7,8 | 1,2 | 3,4 | 7,8 | 5,6 | 101,2 | 101,2 | 1,1 | 3,3 | 7,7 | \
                 5,5 | 101,101",
            ),
            ("insert into T select x, 1 junk from U where x > 7", ""),
            ("INSERT INTO u SELECT a, b, a FROM t WHERE b = 6", ""),
            ("SELECT * FROM u", "7,8,9 | 5,6,5"),
        ],
    );
}

#[test]
fn insert_select_with_an_error_adds_no_row() {
    let mut tables = check(&TU);
    for (sql, want) in [
        ("INSERT INTO t SELECT * FROM u", THREE),
        ("INSERT INTO t SELECT x FROM u", ONE),
        ("INSERT INTO t SELECT 1", ONE),
        ("INSERT INTO t SELECT 1, 2, 3", THREE),
        // The number of values is an error for a `SELECT` with no row too.
        ("INSERT INTO t SELECT * FROM u WHERE 0", THREE),
        (
            "INSERT INTO t SELECT * FROM nosuch",
            "error: no such table: nosuch",
        ),
        (
            "INSERT INTO nosuch SELECT * FROM t",
            "error: no such table: nosuch",
        ),
        (
            "INSERT INTO t SELECT x, nosuch FROM u",
            "error: no such column: nosuch",
        ),
        (
            "INSERT INTO t (SELECT 1, 2)",
            "error: unsupported syntax at Word(\"SELECT\")",
        ),
        // SQLite adds a row for each one from here.
        (
            "INSERT INTO t SELECT 1, 9223372036854775807 + 1",
            "error: integer overflow",
        ),
        (
            "INSERT INTO t SELECT x, 9223372036854775807 + y FROM u",
            "error: integer overflow",
        ),
        (
            "INSERT INTO t SELECT 1, 2 RETURNING a",
            "error: unsupported syntax at Word(\"RETURNING\")",
        ),
        (
            "INSERT INTO t SELECT x, SUM(y) FROM u",
            "error: a column outside an aggregate function is not supported in a SELECT with \
             an aggregate function",
        ),
        (
            "INSERT INTO t SELECT x, y FROM u ORDER BY x COLLATE BINARY",
            "error: unsupported syntax at Word(\"COLLATE\")",
        ),
    ] {
        assert_eq!(run(&mut tables, sql), want, "{sql}");
        assert_eq!(run(&mut tables, "SELECT * FROM t"), "1,2 | 3,4", "{sql}");
    }
}

#[test]
fn insert_select_follows_the_types_the_primary_key_and_the_unique_indexes() {
    let pk = "error: UNIQUE constraint failed: p.pk";
    check(&[
        ("CREATE TABLE p(pk INTEGER PRIMARY KEY, a INTEGER)", ""),
        ("INSERT INTO p VALUES(1, 1), (2, 2)", ""),
        ("INSERT INTO p SELECT * FROM p", pk),
        ("INSERT INTO p SELECT pk + 2, a FROM p", ""),
        // One row is an error, so the statement adds no row.
        ("INSERT INTO p SELECT pk + 3, a FROM p", pk),
        ("SELECT * FROM p", "1,1 | 2,2 | 3,1 | 4,2"),
        // An integer in a column of the type FLOAT, and a real number in one of the type
        // INTEGER.
        ("CREATE TABLE q(i INTEGER, f FLOAT, s TEXT)", ""),
        ("INSERT INTO q VALUES(1, 1.5, 'a')", ""),
        ("INSERT INTO q SELECT f, i, s FROM q", ""),
        ("INSERT INTO q SELECT i, f, s FROM q", ""),
        (
            "SELECT * FROM q",
            "1,1.5,'a' | 1.5,1.0,'a' | 1,1.5,'a' | 1.5,1.0,'a'",
        ),
        // SQLite stores a value for the next two.
        (
            "INSERT INTO q SELECT s, f, s FROM q",
            "error: text in a column of the type INTEGER or FLOAT is not supported",
        ),
        (
            "INSERT INTO q(s) SELECT i FROM q",
            "error: a number in a column of the type TEXT or VARCHAR is not supported",
        ),
        ("CREATE TABLE uq(a INTEGER, b INTEGER)", ""),
        ("CREATE UNIQUE INDEX uqi ON uq(a)", ""),
        ("INSERT INTO uq VALUES(1, 1)", ""),
        (
            "INSERT INTO uq SELECT a, b FROM uq",
            "error: UNIQUE constraint failed: uq.a",
        ),
        ("INSERT INTO uq SELECT a + 1, b FROM uq", ""),
        (
            "INSERT INTO uq SELECT a + 1, b FROM uq",
            "error: UNIQUE constraint failed: uq.a",
        ),
        ("SELECT * FROM uq", "1,1 | 2,1"),
    ]);
}

#[test]
fn insert_with_a_column_list_puts_each_value_in_its_column() {
    let no_column = "error: table c has no column named nosuch";
    check(&[
        ("CREATE TABLE c(a INTEGER, b INTEGER)", ""),
        ("CREATE TABLE u(x INTEGER, y INTEGER, z INTEGER)", ""),
        ("INSERT INTO u VALUES(7, 8, 9)", ""),
        ("INSERT INTO c(b, a) VALUES(10, 20)", ""),
        // A column that the list does not name gets NULL.
        ("INSERT INTO c(b) VALUES(30)", ""),
        ("INSERT INTO c(a) VALUES(40), (41)", ""),
        ("INSERT INTO c(nosuch) VALUES(1)", no_column),
        ("INSERT INTO c(a, nosuch) VALUES(1, 2)", no_column),
        ("INSERT INTO c(a, nosuch) VALUES(1)", no_column),
        // A column two times: SQLite takes the first value, and so does the engine.
        ("INSERT INTO c(a, a) VALUES(1, 2)", ""),
        (
            "INSERT INTO c(a, b) VALUES(1)",
            "error: 1 values for 2 columns",
        ),
        (
            "INSERT INTO c(a) VALUES(1, 2)",
            "error: 2 values for 1 columns",
        ),
        (
            "INSERT INTO c(a, b) VALUES(1, 2, 3)",
            "error: 3 values for 2 columns",
        ),
        (
            "INSERT INTO c(a, b) VALUES(1, 2), (3)",
            "error: all VALUES must have the same number of terms",
        ),
        (
            "INSERT INTO c(a) VALUES(1, 2), (3)",
            "error: all VALUES must have the same number of terms",
        ),
        ("INSERT INTO c(b, a) SELECT x, y FROM u", ""),
        (
            "INSERT INTO c(b) SELECT x, y FROM u",
            "error: 2 values for 1 columns",
        ),
        (
            "INSERT INTO c(b, a) SELECT x FROM u",
            "error: 1 values for 2 columns",
        ),
        (
            "INSERT INTO c(a) SELECT x, y FROM u WHERE 0",
            "error: 2 values for 1 columns",
        ),
        ("INSERT INTO c(b) SELECT x FROM u", ""),
        ("insert into C ( A , B ) values ( 50 , 51 )", ""),
        (
            "SELECT * FROM c",
            "20,10 | NULL,30 | 40,NULL | 41,NULL | 1,NULL | 8,7 | NULL,7 | 50,51",
        ),
        // The table of `select2.test`, and its first row.
        (
            "CREATE TABLE t1(a INTEGER, b INTEGER, c INTEGER, d INTEGER, e INTEGER)",
            "",
        ),
        (
            "INSERT INTO t1(e,c,b,d,a) VALUES(NULL,102,NULL,101,104)",
            "",
        ),
        ("SELECT * FROM t1", "104,NULL,102,101,NULL"),
        // A text value, and a column that is in the list two times with another column
        // between.
        ("CREATE TABLE s(i INTEGER, t TEXT)", ""),
        (
            "INSERT INTO s(t, i, t) VALUES('a', 1, 'b'), ('c', 2, 'd')",
            "",
        ),
        ("SELECT * FROM s", "1,'a' | 2,'c'"),
    ]);
}

#[test]
fn column_list_of_a_table_with_a_primary_key() {
    check(&[
        ("CREATE TABLE p(pk INTEGER PRIMARY KEY, a INTEGER)", ""),
        ("INSERT INTO p(a, pk) VALUES(10, 20)", ""),
        ("INSERT INTO p(pk) VALUES(21)", ""),
        (
            "INSERT INTO p(pk, a) VALUES(20, 1)",
            "error: UNIQUE constraint failed: p.pk",
        ),
        // SQLite gives a new number to the primary key of the next two.
        (
            "INSERT INTO p(a) VALUES(9)",
            "error: an INSERT with a column list that does not name the INTEGER PRIMARY KEY \
             column is not supported",
        ),
        (
            "INSERT INTO p(a) SELECT a FROM p",
            "error: an INSERT with a column list that does not name the INTEGER PRIMARY KEY \
             column is not supported",
        ),
        ("SELECT * FROM p", "20,10 | 21,NULL"),
    ]);
}

#[test]
fn other_forms_of_insert_stay_errors() {
    let mut tables = check(&TU);
    for sql in [
        // SQLite adds a row for each one up to `rowid`.
        "INSERT INTO main.t DEFAULT VALUES",
        "INSERT OR REPLACE INTO main.t VALUES(1, 2)",
        "INSERT OR IGNORE INTO main.t SELECT 1, 2",
        "REPLACE INTO t VALUES(1, 2) RETURNING a",
        "REPLACE INTO main.t SELECT 1, 2",
        "INSERT INTO main.t VALUES(1, 2)",
        "INSERT INTO main.t SELECT 1, 2",
        "INSERT INTO main.t(a, b) VALUES(1, 2)",
        "INSERT INTO t VALUES(1, 2) RETURNING a",
        "INSERT INTO t(a, b) VALUES(1, 2) RETURNING a",
        "INSERT INTO t(rowid, a) VALUES(100, 1)",
        // SQLite gives an error for the rest.
        "INSERT INTO t() VALUES()",
        "INSERT INTO t(a,) VALUES(1)",
        "INSERT INTO t(t.a) VALUES(1)",
        "INSERT INTO t(a, b)",
        "INSERT INTO t(a, b) (1, 2)",
        "INSERT INTO t(a",
    ] {
        assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
        assert_eq!(run(&mut tables, "SELECT * FROM t"), "1,2 | 3,4", "{sql}");
    }
}

// A finding of the local review of ticket #114: the `SELECT` ran before the check of the
// number of its columns, so an error of a value or of a limit came first. SQLite 3.46.1
// gives the error of the number of values for each statement of the first list.
#[test]
fn wrong_number_of_columns_is_the_error_before_the_select_reads_a_row() {
    let mut tables = check(&TU);
    check_on(
        &mut tables,
        &[
            ("CREATE TABLE s(i INTEGER, w TEXT)", ""),
            ("INSERT INTO s VALUES(1, 'a')", ""),
        ],
    );
    let over = "9223372036854775807 + 1";
    let two = "error: 2 values for 1 columns";
    let name = "error: no such column: nosuch";
    let value = "error: integer overflow";
    for (sql, want) in [
        (format!("INSERT INTO t SELECT {over} + x FROM u"), ONE),
        (format!("INSERT INTO t SELECT {over}"), ONE),
        (format!("INSERT INTO t SELECT x FROM u WHERE {over}"), ONE),
        (format!("INSERT INTO t SELECT x, y, {over} FROM u"), THREE),
        (format!("INSERT INTO t(a) SELECT {over}, x FROM u"), two),
        // A text value in an expression is an error of a value too.
        ("INSERT INTO t SELECT w + 1 FROM s".to_string(), ONE),
        ("INSERT INTO t SELECT DISTINCT w FROM s".to_string(), ONE),
        // An error of the names is before the number of columns, as in SQLite.
        ("INSERT INTO t SELECT nosuch FROM u".to_string(), name),
        (
            "INSERT INTO t SELECT x FROM u WHERE nosuch".to_string(),
            name,
        ),
        // With the right number of columns, the error of the value is the error.
        (format!("INSERT INTO t SELECT x, {over} FROM u"), value),
    ] {
        assert_eq!(run(&mut tables, &sql), want, "{sql}");
        assert_eq!(run(&mut tables, "SELECT * FROM t"), "1,2 | 3,4", "{sql}");
    }
    // The limits count no `SELECT` with a wrong number of columns: it reads no row.
    let mut limits = Limits {
        combination_limit: Some(0),
        result_row_limit: Some(0),
        ..Limits::default()
    };
    for sql in ["INSERT INTO t SELECT x FROM u", "INSERT INTO t SELECT 1"] {
        let error = execute_one(&mut tables, &mut limits, sql).unwrap_err();
        assert_eq!(format!("error: {error}"), ONE, "{sql}");
    }
}

/// Runs `INSERT INTO d SELECT * FROM d` with the limits. Gives the error text, or no text.
fn insert(tables: &mut Vec<Table>, limits: &mut Limits) -> String {
    match execute_one(tables, limits, "INSERT INTO d SELECT * FROM d") {
        Ok(_) => String::new(),
        Err(error) => error.to_string(),
    }
}

// The `SELECT` of an `INSERT` is a `SELECT` of the database, so the two limits count it.
#[test]
fn limits_count_the_select_of_an_insert() {
    let mut tables = check(&[
        ("CREATE TABLE d(a INTEGER)", ""),
        ("INSERT INTO d VALUES(1), (2), (3)", ""),
    ]);
    let mut limits = Limits {
        combination_limit: Some(5),
        ..Limits::default()
    };
    // The first one reads 3 row combinations. The second one reads 6, and that is too many.
    assert_eq!(insert(&mut tables, &mut limits), "");
    assert_eq!(tables[0].rows.len(), 6);
    assert_eq!(
        insert(&mut tables, &mut limits),
        "too many row combinations: this SELECT reads 6, the statements before it read 3, \
         and the limit is 5"
    );
    assert_eq!(tables[0].rows.len(), 6);
    let mut limits = Limits {
        result_row_limit: Some(5),
        ..Limits::default()
    };
    assert_eq!(
        insert(&mut tables, &mut limits),
        "the result has more than 5 rows"
    );
    assert_eq!(tables[0].rows.len(), 6);
    limits.result_row_limit = Some(6);
    assert_eq!(insert(&mut tables, &mut limits), "");
    assert_eq!(tables[0].rows.len(), 12);
}
