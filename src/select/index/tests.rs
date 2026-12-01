//! Tests of ticket #114, part "Indexes and INSERT forms": `CREATE INDEX` and the check of
//! a unique index. The expected results are the answers of SQLite 3.46.1 for the same
//! statements, except where a comment says that SQLite makes an index and this engine
//! gives an error. `docs/sqlite-measurements.md` has the measurements.

use super::super::execute;
use super::super::testing::{check, check_on, run};
use super::*;

/// The table `t` of the measurements, with two rows that are equal in `a`, two in `b` and
/// two in `c`.
const T: [(&str, &str); 2] = [
    ("CREATE TABLE t(a INTEGER, b INTEGER, c TEXT)", ""),
    (
        "INSERT INTO t VALUES(1, 2, 'x'), (1, 3, 'y'), (NULL, 4, 'x'), (NULL, 4, 'X')",
        "",
    ),
];

const ROWS: &str = "1,2,'x' | 1,3,'y' | NULL,4,'x' | NULL,4,'X'";

#[test]
fn create_index_keeps_the_index_and_changes_no_result() {
    let mut tables = check(&T);
    check_on(
        &mut tables,
        &[
            ("CREATE INDEX i1 ON t(a)", ""),
            ("CREATE INDEX i3 on t (a ASC, b DESC)", ""),
            ("create index i4 on T ( B desc , A )", ""),
            ("CREATE INDEX i5 ON t(a, a)", ""),
            ("CREATE UNIQUE INDEX u1 ON t(a, b)", ""),
            ("SELECT * FROM t", ROWS),
            ("SELECT b FROM t WHERE a = 1", "2 | 3"),
            ("SELECT c FROM t WHERE b > 3", "'x' | 'X'"),
        ],
    );
    let kept: Vec<(&str, &[usize], bool)> = tables[0]
        .indexes
        .iter()
        .map(|index| (&index.name[..], &index.columns[..], index.unique.is_some()))
        .collect();
    assert_eq!(
        kept,
        [
            ("i1", &[0][..], false),
            ("i3", &[0, 1][..], false),
            ("i4", &[1, 0][..], false),
            ("i5", &[0, 0][..], false),
            ("u1", &[0, 1][..], true),
        ]
    );
}

#[test]
fn create_index_gives_the_errors_of_sqlite() {
    let mut tables = check(&T);
    check_on(
        &mut tables,
        &[
            ("CREATE INDEX i1 ON t(a)", ""),
            ("CREATE INDEX i3 ON t(a, b)", ""),
            ("CREATE INDEX i1 ON t(b)", "error: index i1 already exists"),
            ("CREATE INDEX I1 ON t(b)", "error: index I1 already exists"),
            (
                "CREATE UNIQUE INDEX i1 ON t(a, b)",
                "error: index i1 already exists",
            ),
            (
                "CREATE INDEX t ON t(b)",
                "error: there is already a table named t",
            ),
            (
                "CREATE INDEX i2 ON nosuch(a)",
                "error: no such table: main.nosuch",
            ),
            (
                "CREATE UNIQUE INDEX u9 ON nosuch(a)",
                "error: no such table: main.nosuch",
            ),
            (
                "CREATE INDEX i2 ON t(nosuch)",
                "error: no such column: nosuch",
            ),
            (
                "CREATE INDEX i2 ON t(a, nosuch)",
                "error: no such column: nosuch",
            ),
            // A statement with two errors: the table, then the name, then the columns.
            (
                "CREATE INDEX i1 ON nosuch(a)",
                "error: no such table: main.nosuch",
            ),
            (
                "CREATE INDEX i1 ON t(nosuch)",
                "error: index i1 already exists",
            ),
            (
                "CREATE INDEX sqlite_i ON t(a)",
                "error: object name reserved for internal use: sqlite_i",
            ),
            // A table cannot have the name of an index.
            (
                "CREATE TABLE i3(z INTEGER)",
                "error: there is already an index named i3",
            ),
            // No statement that is an error made an index, so its name is free.
            ("CREATE INDEX i2 ON t(b)", ""),
            ("CREATE INDEX u9 ON t(b)", ""),
            ("SELECT * FROM t", ROWS),
        ],
    );
    assert_eq!(tables[0].indexes.len(), 4);
}

#[test]
fn other_forms_of_create_index_are_errors() {
    let mut tables = check(&T);
    for sql in [
        // SQLite makes an index for each one up to the string literal and the number.
        "CREATE INDEX IF NOT EXISTS i6 ON t(a)",
        "CREATE INDEX i7 ON t(a + 1)",
        "CREATE INDEX i8 ON t(a COLLATE NOCASE)",
        "CREATE INDEX i9 ON t(a) WHERE a > 0",
        "CREATE INDEX main.i10 ON t(a)",
        "CREATE INDEX i21 ON t('a')",
        "CREATE INDEX i22 ON t(1)",
        // SQLite gives an error for the rest.
        "CREATE INDEX i11 ON main.t(a)",
        "CREATE INDEX i12 ON t()",
        "CREATE INDEX i13 ON t",
        "CREATE INDEX i14 ON t(a) junk",
        "CREATE INDEX i15 ON t(t.a)",
        "CREATE INDEX ON t(a)",
        "CREATE UNIQUE i16 ON t(a)",
        "CREATE INDEX i16 ON t(a,)",
        "CREATE UNIQUE INDEX i17 ON t(a) junk",
        "CREATE UNIQUE UNIQUE INDEX i18 ON t(a)",
        "CREATE INDEX i19 ON t(a ASC DESC)",
        "CREATE INDEX i20 ON t(a DESC ASC)",
    ] {
        assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
        assert!(tables[0].indexes.is_empty(), "{sql}");
    }
}

#[test]
fn unique_index_is_an_error_for_two_rows_that_are_equal_in_its_columns() {
    let ab = "error: UNIQUE constraint failed: t.a, t.b";
    let mut tables = check(&T);
    check_on(
        &mut tables,
        &[
            // The table has two such rows.
            (
                "CREATE UNIQUE INDEX u1 ON t(a)",
                "error: UNIQUE constraint failed: t.a",
            ),
            ("CREATE UNIQUE INDEX u1 ON t(a, b)", ""),
            (
                "CREATE UNIQUE INDEX u2 ON t(b)",
                "error: UNIQUE constraint failed: t.b",
            ),
            (
                "CREATE UNIQUE INDEX u3 ON t(c)",
                "error: UNIQUE constraint failed: t.c",
            ),
            ("CREATE UNIQUE INDEX u4 ON t(b, c)", ""),
            // A new row. When one row is an error, the statement adds no row.
            ("INSERT INTO t VALUES(1, 2, 'z')", ab),
            ("INSERT INTO t VALUES(NULL, 2, 'z')", ""),
            ("INSERT INTO t VALUES(5, 5, 'x')", ""),
            ("INSERT INTO t VALUES(5, 5, 'w'), (5, 5, 'v')", ab),
            ("INSERT INTO t VALUES(6, 6, 'w'), (1, 2, 'v')", ab),
            (
                "SELECT * FROM t",
                "1,2,'x' | 1,3,'y' | NULL,4,'x' | NULL,4,'X' | NULL,2,'z' | 5,5,'x'",
            ),
        ],
    );
    assert_eq!(tables[0].indexes.len(), 2);
    // The same on a table with rows that are equal in two columns.
    check(&[
        ("CREATE TABLE d(a INTEGER, b INTEGER)", ""),
        (
            "INSERT INTO d VALUES(1, 2), (1, 2), (NULL, 3), (NULL, 3)",
            "",
        ),
        (
            "CREATE UNIQUE INDEX ud ON d(a, b)",
            "error: UNIQUE constraint failed: d.a, d.b",
        ),
        (
            "CREATE UNIQUE INDEX ud ON d(b)",
            "error: UNIQUE constraint failed: d.b",
        ),
        (
            "CREATE UNIQUE INDEX ud ON d(b, a)",
            "error: UNIQUE constraint failed: d.b, d.a",
        ),
        ("CREATE INDEX nd ON d(a)", ""),
    ]);
}

#[test]
fn unique_index_with_null_integer_and_real_values() {
    let a = "error: UNIQUE constraint failed: r.a";
    let f = "error: UNIQUE constraint failed: r.f";
    check(&[
        ("CREATE TABLE r(a INTEGER, f FLOAT)", ""),
        ("CREATE UNIQUE INDEX ur ON r(a)", ""),
        // The integer 1 and the real number 1.0 are one value.
        ("INSERT INTO r VALUES(1, 1)", ""),
        ("INSERT INTO r VALUES(1.0, 2)", a),
        ("INSERT INTO r VALUES(1.5, 3)", ""),
        ("INSERT INTO r VALUES(1.5, 4)", a),
        // A NULL is equal to no value.
        ("INSERT INTO r VALUES(NULL, 5)", ""),
        ("INSERT INTO r VALUES(NULL, 6)", ""),
        ("CREATE UNIQUE INDEX uf ON r(f)", ""),
        ("INSERT INTO r VALUES(7, 5)", f),
        ("INSERT INTO r VALUES(8, 5.0)", f),
        // The column of the type FLOAT stores the nearest real number.
        ("INSERT INTO r VALUES(9, 9007199254740993)", ""),
        ("INSERT INTO r VALUES(10, 9007199254740992)", f),
        ("CREATE UNIQUE INDEX u2c ON r(a, f)", ""),
        (
            "SELECT * FROM r",
            "1,1.0 | 1.5,3.0 | NULL,5.0 | NULL,6.0 | 9,9007199254740992.0",
        ),
        // A NULL in one column of an index of two columns.
        ("CREATE TABLE m(a INTEGER, b INTEGER)", ""),
        ("CREATE UNIQUE INDEX um ON m(a, b)", ""),
        ("INSERT INTO m VALUES(1, NULL), (1, NULL), (1, 2)", ""),
        (
            "INSERT INTO m VALUES(1, 2)",
            "error: UNIQUE constraint failed: m.a, m.b",
        ),
        ("INSERT INTO m VALUES(2, 1)", ""),
        ("SELECT * FROM m", "1,NULL | 1,NULL | 1,2 | 2,1"),
    ]);
}

// Finding 5 of the local review of ticket #114 said that the lowest integer has two keys.
// A column of the type INTEGER stores the real number -2 to the power 63 as a real number
// (section `store`), and it is one value with the integer. SQLite 3.46.1 gives the same
// error for each statement that is an error here.
#[test]
fn unique_index_with_the_lowest_integer_as_a_real_number_and_as_an_integer() {
    let a = "error: UNIQUE constraint failed: w.a";
    let low = "-9223372036854775807 - 1";
    let mut tables = check(&[
        ("CREATE TABLE w(a INTEGER)", ""),
        ("CREATE UNIQUE INDEX uw ON w(a)", ""),
        ("CREATE TABLE z(a INTEGER)", ""),
        ("CREATE UNIQUE INDEX uz ON z(a)", ""),
    ]);
    let z = "error: UNIQUE constraint failed: z.a";
    for (sql, want) in [
        (format!("INSERT INTO w VALUES(CAST({low} AS REAL))"), ""),
        (format!("INSERT INTO w VALUES({low})"), a),
        (format!("INSERT INTO w VALUES(CAST({low} AS REAL))"), a),
        ("SELECT * FROM w".to_string(), "-9.223372036854776e18"),
        // The integer first, and then the real number.
        (format!("INSERT INTO z VALUES({low})"), ""),
        (format!("INSERT INTO z VALUES(CAST({low} AS REAL))"), z),
        (format!("INSERT INTO z VALUES({low} + 1)"), ""),
    ] {
        assert_eq!(run(&mut tables, &sql), want, "{sql}");
    }
}

#[test]
fn unique_index_on_a_column_with_text_values() {
    let c = "error: UNIQUE constraint failed: x.c";
    check(&[
        ("CREATE TABLE x(c TEXT)", ""),
        ("CREATE UNIQUE INDEX ux ON x(c)", ""),
        // A text is equal to a text with the same bytes only.
        ("INSERT INTO x VALUES('a'), ('A'), ('a '), ('')", ""),
        ("INSERT INTO x VALUES('a')", c),
        ("INSERT INTO x VALUES('')", c),
        ("INSERT INTO x VALUES('b'), ('b')", c),
        ("INSERT INTO x VALUES(NULL), (NULL)", ""),
        ("SELECT * FROM x", "'a' | 'A' | 'a ' | '' | NULL | NULL"),
    ]);
}

#[test]
fn primary_key_is_checked_first_and_then_the_newest_index() {
    let c = "error: UNIQUE constraint failed: q.c";
    check(&[
        (
            "CREATE TABLE k(pk INTEGER PRIMARY KEY, a INTEGER, b INTEGER)",
            "",
        ),
        ("CREATE UNIQUE INDEX uk1 ON k(a)", ""),
        ("CREATE UNIQUE INDEX uk2 ON k(b)", ""),
        ("INSERT INTO k VALUES(1, 1, 1)", ""),
        (
            "INSERT INTO k VALUES(1, 1, 1)",
            "error: UNIQUE constraint failed: k.pk",
        ),
        (
            "INSERT INTO k VALUES(2, 1, 1)",
            "error: UNIQUE constraint failed: k.b",
        ),
        (
            "INSERT INTO k VALUES(2, 3, 1)",
            "error: UNIQUE constraint failed: k.b",
        ),
        (
            "INSERT INTO k VALUES(5, 5, 5), (6, 5, 6)",
            "error: UNIQUE constraint failed: k.a",
        ),
        ("CREATE UNIQUE INDEX uk3 ON k(pk)", ""),
        ("CREATE INDEX nk ON k(pk, a)", ""),
        ("SELECT * FROM k", "1,1,1"),
        // Three unique indexes, and one that is not unique between them.
        ("CREATE TABLE q(a INTEGER, b INTEGER, c INTEGER)", ""),
        ("CREATE UNIQUE INDEX k1 ON q(a)", ""),
        ("CREATE INDEX n1 ON q(b)", ""),
        ("CREATE UNIQUE INDEX k2 ON q(b)", ""),
        ("CREATE UNIQUE INDEX k3 ON q(c)", ""),
        ("INSERT INTO q VALUES(1, 1, 1)", ""),
        ("INSERT INTO q VALUES(1, 1, 1)", c),
        (
            "INSERT INTO q VALUES(1, 1, 2)",
            "error: UNIQUE constraint failed: q.b",
        ),
        (
            "INSERT INTO q VALUES(1, 2, 2)",
            "error: UNIQUE constraint failed: q.a",
        ),
        // The second row is equal to the first row of its statement, or to a row of the table.
        ("INSERT INTO q VALUES(2, 2, 2), (2, 1, 1)", c),
        ("INSERT INTO q VALUES(2, 2, 2), (2, 2, 1)", c),
        ("INSERT INTO q VALUES(2, 2, 2), (3, 2, 2)", c),
        (
            "INSERT INTO q VALUES(2, 2, 2), (2, 3, 3)",
            "error: UNIQUE constraint failed: q.a",
        ),
        ("SELECT * FROM q", "1,1,1"),
    ]);
}

/// The number of keys of the unique index `index` of the first table.
fn keys(tables: &[Table], index: usize) -> Option<usize> {
    let unique = tables[0].indexes[index].unique.as_ref();
    unique.map(HashSet::len)
}

// The check of a unique index is one lookup in the set of the keys of the index.
#[test]
fn unique_index_check_on_a_table_of_10000_rows() {
    let mut tables = check(&[
        ("CREATE TABLE big(a INTEGER, b INTEGER, c TEXT)", ""),
        ("CREATE UNIQUE INDEX ub ON big(a, b)", ""),
        ("CREATE UNIQUE INDEX uc ON big(c)", ""),
    ]);
    for row in 0..10_000 {
        let (a, b) = (row / 100, row % 100);
        let sql = format!("INSERT INTO big VALUES({a}, {b}, 'r{row}')");
        assert_eq!(run(&mut tables, &sql), "", "{sql}");
    }
    assert_eq!(tables[0].rows.len(), 10_000);
    assert_eq!(keys(&tables, 0), Some(10_000));
    assert_eq!(keys(&tables, 1), Some(10_000));
    assert_eq!(
        run(&mut tables, "INSERT INTO big VALUES(0, 0, 'new')"),
        "error: UNIQUE constraint failed: big.a, big.b"
    );
    assert_eq!(
        run(&mut tables, "INSERT INTO big VALUES(99, 99, 'new')"),
        "error: UNIQUE constraint failed: big.a, big.b"
    );
    assert_eq!(
        run(&mut tables, "INSERT INTO big VALUES(100, 0, 'r5000')"),
        "error: UNIQUE constraint failed: big.c"
    );
    assert_eq!(
        run(&mut tables, "INSERT INTO big VALUES(100, 0, 'new')"),
        ""
    );
    assert_eq!(tables[0].rows.len(), 10_001);
    assert_eq!(keys(&tables, 0), Some(10_001));
}

// Ticket #215, review round 1: the undo of a `DELETE` adds each row back to each index of
// its table. An index that is not unique keeps no key, so it builds none and reads no value
// of the row. The row here has no column 3: a key built from it would panic.
#[test]
fn add_row_on_an_index_that_is_not_unique_reads_no_value_of_the_row() {
    let mut index = Index {
        name: "i".to_string(),
        columns: vec![3],
        unique: None,
    };
    index.add_row(&[Cell::Int(1)]);
    assert!(index.unique.is_none());
    // A unique index builds the key and keeps it.
    let mut unique = Index {
        name: "u".to_string(),
        columns: vec![0],
        unique: Some(HashSet::new()),
    };
    unique.add_row(&[Cell::Int(1)]);
    assert_eq!(unique.unique.as_ref().map(HashSet::len), Some(1));
}
