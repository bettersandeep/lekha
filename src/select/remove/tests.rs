//! Tests of ticket #114, part "DROP and DELETE". The expected results are the answers of
//! SQLite 3.46.1 for the same statements, except where a comment says that SQLite gives
//! no error and this engine gives one. `docs/sqlite-measurements.md` has the measurements.

use super::super::execute;
use super::super::testing::{check, check_on, run};

const TEXT: &str = "error: text in an expression is not supported";

/// The table `t` of the measurements, with a primary key, a unique index and a text column.
const T: [(&str, &str); 3] = [
    (
        "CREATE TABLE t(pk INTEGER PRIMARY KEY, a INTEGER, c TEXT)",
        "",
    ),
    ("CREATE UNIQUE INDEX ut ON t(a)", ""),
    (
        "INSERT INTO t VALUES(1, 10, 'x'), (2, 20, 'y'), (3, NULL, 'z'), (4, 0, 'w')",
        "",
    ),
];

const ROWS: &str = "1,10,'x' | 2,20,'y' | 3,NULL,'z' | 4,0,'w'";

#[test]
fn drop_table_removes_the_table_its_rows_and_its_indexes() {
    let mut tables = check(&T);
    check_on(
        &mut tables,
        &[
            ("CREATE INDEX it ON t(c)", ""),
            ("DROP TABLE nosuch", "error: no such table: nosuch"),
            ("DROP TABLE IF EXISTS nosuch", ""),
            // The name of an index is no table.
            ("DROP TABLE it", "error: no such table: it"),
            ("DROP TABLE IF EXISTS it", ""),
            ("SELECT * FROM t", ROWS),
            ("drop table T", ""),
            ("SELECT * FROM t", "error: no such table: t"),
            ("DROP TABLE t", "error: no such table: t"),
            // The indexes of the table are gone, so their names are free.
            ("DROP INDEX ut", "error: no such index: ut"),
            ("DROP INDEX IF EXISTS ut", ""),
            ("CREATE TABLE t(z INTEGER)", ""),
            ("CREATE UNIQUE INDEX ut ON t(z)", ""),
            ("CREATE INDEX it ON t(z)", ""),
            ("INSERT INTO t VALUES(1), (2)", ""),
            ("SELECT * FROM t", "1 | 2"),
            ("DROP TABLE IF EXISTS t", ""),
            ("DROP TABLE IF EXISTS t", ""),
            ("DROP INDEX it", "error: no such index: it"),
        ],
    );
    assert!(tables.is_empty());
}

#[test]
fn drop_index_removes_one_index_and_its_unique_check() {
    let unique = "error: UNIQUE constraint failed: t.a";
    let mut tables = check(&T);
    check_on(
        &mut tables,
        &[
            ("CREATE INDEX it ON t(c)", ""),
            ("DROP INDEX nosuch", "error: no such index: nosuch"),
            ("DROP INDEX IF EXISTS nosuch", ""),
            // The name of a table is no index.
            ("DROP INDEX t", "error: no such index: t"),
            ("DROP INDEX IF EXISTS t", ""),
            ("INSERT INTO t VALUES(5, 10, 'v')", unique),
            ("DROP INDEX ut", ""),
            ("INSERT INTO t VALUES(5, 10, 'v')", ""),
            ("DROP INDEX UT", "error: no such index: UT"),
            ("drop index if exists IT", ""),
            ("DROP INDEX IF EXISTS it", ""),
            // The names are free, and the table has two rows that are equal in `a` now.
            ("CREATE UNIQUE INDEX ut ON t(a)", unique),
            ("CREATE INDEX ut ON t(a)", ""),
            ("CREATE UNIQUE INDEX it ON t(pk)", ""),
            (
                "SELECT * FROM t",
                "1,10,'x' | 2,20,'y' | 3,NULL,'z' | 4,0,'w' | 5,10,'v'",
            ),
        ],
    );
    assert_eq!(tables[0].indexes.len(), 2);
}

#[test]
fn other_forms_of_drop_and_update_are_errors() {
    let mut tables = check(&T);
    for sql in [
        // SQLite removes the table or the index for the first two, and gives no error for
        // the next two.
        "DROP TABLE main.t",
        "DROP INDEX main.ut",
        "DROP VIEW IF EXISTS v",
        "UPDATE t SET a = 1",
        // SQLite gives an error for the rest.
        "DROP VIEW v",
        "DROP TRIGGER g",
        "DROP TABLE",
        "DROP TABLE t junk",
        "DROP TABLE t, t",
        "DROP TABLE t t",
        "DROP TABLE IF EXISTS",
        "DROP TABLE IF EXISTS t junk",
        "DROP TABLE IF NOT EXISTS t",
        "DROP INDEX IF ut",
        "DROP INDEX ut junk",
        "DROP INDEX ut, ut",
        "DROP",
        "DROP t",
    ] {
        assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
        assert_eq!(run(&mut tables, "SELECT * FROM t"), ROWS, "{sql}");
        assert_eq!(tables[0].indexes.len(), 1, "{sql}");
    }
}

#[test]
fn delete_removes_each_row_for_which_the_where_is_true() {
    check(&[
        T[0],
        T[1],
        T[2],
        ("DELETE FROM t WHERE a = 10", ""),
        ("SELECT * FROM t", "2,20,'y' | 3,NULL,'z' | 4,0,'w'"),
        // A new row can have the primary key and the unique index value of the row that
        // is gone.
        ("INSERT INTO t VALUES(1, 10, 'x')", ""),
        (
            "INSERT INTO t VALUES(5, 10, 'x')",
            "error: UNIQUE constraint failed: t.a",
        ),
        (
            "INSERT INTO t VALUES(1, 11, 'x')",
            "error: UNIQUE constraint failed: t.pk",
        ),
        // True is not 0 and not NULL.
        ("DELETE FROM t WHERE a", ""),
        ("SELECT * FROM t", "3,NULL,'z' | 4,0,'w'"),
        ("DELETE FROM t WHERE NOT a", ""),
        ("SELECT * FROM t", "3,NULL,'z'"),
        ("INSERT INTO t VALUES(1, 20, 'q'), (7, 0, 'r')", ""),
        ("DELETE FROM t WHERE t.a IS NULL", ""),
        ("SELECT * FROM t", "1,20,'q' | 7,0,'r'"),
        ("delete from T where PK > 1 and A < 5", ""),
        ("SELECT * FROM t", "1,20,'q'"),
        ("DELETE FROM t WHERE 0", ""),
        ("DELETE FROM t WHERE NULL", ""),
        ("SELECT * FROM t", "1,20,'q'"),
        // The two queries of the test file after a `DELETE`.
        ("INSERT INTO t VALUES(2, 1, 'b'), (3, 2, 'c')", ""),
        ("DELETE FROM t WHERE a > 1.5", ""),
        ("SELECT * FROM t", "2,1,'b'"),
        ("SELECT pk FROM t WHERE a > 1.5", ""),
        ("SELECT pk FROM t WHERE NOT (a > 1.5)", "2"),
        // No `WHERE` removes each row.
        ("DELETE FROM t", ""),
        ("SELECT * FROM t", ""),
        ("DELETE FROM t", ""),
        ("INSERT INTO t VALUES(1, 1, 'a'), (2, NULL, NULL)", ""),
        ("SELECT * FROM t", "1,1,'a' | 2,NULL,NULL"),
        // A row with NULL in the text column has no text value.
        ("DELETE FROM t WHERE pk = 1", ""),
        ("DELETE FROM t WHERE c IS NULL AND a IS NULL", ""),
        ("SELECT * FROM t", ""),
    ]);
}

#[test]
fn delete_with_an_error_removes_no_row() {
    let mut tables = check(&T);
    for (sql, want) in [
        (
            "DELETE FROM t WHERE nosuch = 1",
            "error: no such column: nosuch",
        ),
        ("DELETE FROM nosuch", "error: no such table: nosuch"),
        (
            "DELETE FROM nosuch WHERE a = 1",
            "error: no such table: nosuch",
        ),
        ("DELETE FROM t WHERE x.a = 1", "error: no such column: x.a"),
        (
            "DELETE FROM t WHERE COUNT(*) > 0",
            "error: the aggregate function COUNT is not supported in a statement with a table",
        ),
        // SQLite gives no error for each one from here.
        // A text value in the `WHERE`, also for a row that the rest of the `WHERE` keeps.
        ("DELETE FROM t WHERE c IS NULL AND pk = 9", TEXT),
        ("DELETE FROM t WHERE c AND pk = 9", TEXT),
        ("DELETE FROM t WHERE c = 'zz'", TEXT),
        ("DELETE FROM t WHERE 'a'", TEXT),
        // The first three rows are right, and the last row is an integer overflow.
        (
            "DELETE FROM t WHERE 9223372036854775804 + pk > 0",
            "error: integer overflow",
        ),
        // Ticket #199: no row has `pk = 9`, so the `AND` is 0 for each row and the result does
        // not need the overflow. SQLite gives no error, and the engine too.
        (
            "DELETE FROM t WHERE pk = 9 AND 9223372036854775807 + pk < 0",
            "",
        ),
    ] {
        assert_eq!(run(&mut tables, sql), want, "{sql}");
        assert_eq!(run(&mut tables, "SELECT * FROM t"), ROWS, "{sql}");
    }
    // The keys of the primary key and of the unique index are as before.
    assert_eq!(
        run(&mut tables, "INSERT INTO t VALUES(1, 30, 'x')"),
        "error: UNIQUE constraint failed: t.pk"
    );
    assert_eq!(
        run(&mut tables, "INSERT INTO t VALUES(9, 20, 'x')"),
        "error: UNIQUE constraint failed: t.a"
    );
}

#[test]
fn other_forms_of_delete_are_errors() {
    let mut tables = check(&T);
    for sql in [
        // SQLite gives no error for each one up to `RETURNING`.
        "DELETE FROM t AS x WHERE x.a = 1",
        "DELETE FROM main.t WHERE 0",
        "DELETE FROM t INDEXED BY ut WHERE a = 1",
        "DELETE FROM t NOT INDEXED WHERE a = 1",
        "DELETE FROM t WHERE a = 1 LIMIT 1",
        "DELETE FROM t WHERE a = 1 RETURNING a",
        // SQLite gives an error for the rest.
        "DELETE FROM t x",
        "DELETE FROM t WHERE a = 1 ORDER BY a",
        "DELETE t",
        "DELETE FROM t WHERE",
        "DELETE FROM t, t",
        "DELETE FROM t WHERE 1 junk",
        "DELETE FROM",
        "DELETE",
    ] {
        assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
        assert_eq!(run(&mut tables, "SELECT * FROM t"), ROWS, "{sql}");
    }
}

#[test]
fn drop_and_delete_give_no_rows() {
    let mut tables = check(&T);
    for sql in [
        "DELETE FROM t WHERE a = 10",
        "DELETE FROM t",
        "DROP INDEX ut",
        "DROP TABLE t",
        "DROP TABLE IF EXISTS t",
        "DROP INDEX IF EXISTS ut",
    ] {
        assert!(execute(&mut tables, sql).unwrap().is_empty(), "{sql}");
    }
}

// The file `index/delete/1/slt_good_0.test` makes the same tables and indexes many times.
#[test]
fn same_table_and_index_names_after_a_drop() {
    let mut tables = Vec::new();
    for round in 0..3 {
        check_on(
            &mut tables,
            &[
                (
                    "CREATE TABLE tab1(pk INTEGER PRIMARY KEY, col0 INTEGER)",
                    "",
                ),
                ("CREATE INDEX idx_tab1_0 on tab1 (col0)", ""),
                ("CREATE UNIQUE INDEX idx_tab1_1 ON tab1 (col0 DESC)", ""),
                ("INSERT INTO tab1 VALUES(0, 5), (1, 6)", ""),
                ("DELETE FROM tab1 WHERE col0 > 5", ""),
                ("SELECT pk FROM tab1 WHERE col0 > 5", ""),
                ("SELECT pk FROM tab1 WHERE NOT (col0 > 5)", "0"),
                ("DROP TABLE tab1", ""),
            ],
        );
        assert!(tables.is_empty(), "round {round}");
    }
}
