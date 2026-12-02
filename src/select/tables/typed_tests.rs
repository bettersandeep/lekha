//! Tests of ticket #114, part "Typed tables": real and string literals, column types, the
//! primary key and text values. The expected results are the answers of SQLite 3.46.1 for
//! the same statements, except where a comment says that SQLite gives a value and this
//! engine an error. `docs/sqlite-measurements.md` has the measurements.

use super::super::execute;
use super::super::testing::{check, run};

const TEXT: &str = "error: text in an expression is not supported";
const TEXT_IN_NUMBER: &str =
    "error: text in a column of the type INTEGER or FLOAT is not supported";
const NUMBER_IN_TEXT: &str =
    "error: a number in a column of the type TEXT or VARCHAR is not supported";
const PK: &str = "error: UNIQUE constraint failed: p.pk";

/// The table `s` of the measurements, with one column of each type.
const S: [(&str, &str); 5] = [
    (
        "CREATE TABLE s(i INTEGER, f FLOAT, t TEXT, v VARCHAR(3))",
        "",
    ),
    ("INSERT INTO s VALUES(1, 1, 'a', 'b')", ""),
    ("INSERT INTO s VALUES(2.0, 2.0, 'abc', 'abcdef')", ""),
    ("INSERT INTO s VALUES(2.5, 2.5, '', 'it''s')", ""),
    ("INSERT INTO s VALUES(NULL, NULL, NULL, NULL)", ""),
];

#[test]
fn real_literal_is_a_real_value_in_an_expression() {
    check(&[
        ("SELECT 1.5 + 2", "3.5"),
        ("SELECT 1.0, 0.5, 00.50, 007.250", "1.0,0.5,0.5,7.25"),
        (
            "SELECT - 1.5, 2 * 1.5, 7 / 2.0, 1.5 = 1.5",
            "-1.5,3.0,3.5,1",
        ),
        ("SELECT CAST(2.9 AS INTEGER), AVG(1.5)", "2,1.5"),
        ("SELECT 1.5 IN (1.5), 2.5 BETWEEN 2 AND 3", "1,1"),
        ("SELECT 9223372036854775807 + 1.0", "9.223372036854776e18"),
        // SQLite gives a real value for each one.
        ("SELECT 1.", "error: unsupported character at byte 8"),
        ("SELECT .5", "error: unsupported character at byte 7"),
        ("SELECT 1e5", "error: unsupported number: 1e5"),
        ("SELECT 1.5e3", "error: unsupported number: 1.5e3"),
        (
            "SELECT 9007199254740993.0",
            "error: a real literal with more than 15 digits is not supported: \
             9007199254740993.0",
        ),
        // SQLite gives an error too.
        ("SELECT 1.5.2", "error: unsupported number: 1.5.2"),
        ("SELECT 1.5x", "error: unsupported number: 1.5x"),
    ]);
}

#[test]
fn string_literal_is_an_error_in_an_expression() {
    // SQLite gives a value for each one.
    let mut tables = check(&[("CREATE TABLE x(t TEXT)", "")]);
    for sql in [
        "SELECT 'a'",
        "SELECT 'a' AS z",
        "SELECT 1 + 'a'",
        "SELECT COALESCE(NULL, 'a')",
        "SELECT CASE WHEN 1 THEN 'a' END",
        "SELECT 'a' = 'a'",
        "SELECT 'a' IS NULL",
        "SELECT 1 IN ('a')",
        "SELECT t FROM x WHERE t = 'a'",
        "SELECT 'a' FROM x",
        "INSERT INTO x VALUES('a' + 1)",
        "INSERT INTO x VALUES(('a'))",
        "INSERT INTO x VALUES(+ 'a')",
        "INSERT INTO x VALUES('a'), (COALESCE('b', 'c'))",
    ] {
        assert_eq!(run(&mut tables, sql), TEXT, "{sql}");
    }
    assert_eq!(run(&mut tables, "SELECT t FROM x"), "");
    // A string with no end, and a name in double quotes. SQLite gives a value for the name.
    assert_eq!(
        run(&mut tables, "SELECT 'abc"),
        "error: the string literal at byte 7 has no end"
    );
    assert_eq!(
        run(&mut tables, "SELECT \"name\""),
        "error: unsupported character at byte 7"
    );
}

#[test]
fn create_table_takes_four_types_and_one_primary_key() {
    check(&[
        (
            "CREATE TABLE tab0(pk INTEGER PRIMARY KEY, col0 INTEGER, col1 FLOAT, col2 TEXT, \
             col3 INTEGER, col4 FLOAT, col5 TEXT)",
            "",
        ),
        (
            "INSERT INTO tab0 VALUES(0,4776,562.42,'cbwys',431,1087.50,'riyme')",
            "",
        ),
        (
            "SELECT * FROM tab0",
            "0,4776,562.42,'cbwys',431,1087.5,'riyme'",
        ),
        (
            "create table c6(a varchar(10), b VARCHAR ( 3 ), c float, d text)",
            "",
        ),
        ("CREATE TABLE c11(a INTEGER primary key, b TEXT)", ""),
        ("CREATE TABLE c12(b TEXT, a INTEGER PRIMARY KEY)", ""),
        ("CREATE TABLE c14(a VARCHAR(0))", ""),
        // The type names are no keywords, so they are names too.
        (
            "CREATE TABLE VARCHAR(FLOAT INTEGER, TEXT TEXT, INTEGER FLOAT)",
            "",
        ),
        ("INSERT INTO VARCHAR VALUES(1, 'a', 2)", ""),
        ("SELECT FLOAT, TEXT, INTEGER FROM VARCHAR", "1,'a',2.0"),
        (
            "CREATE TABLE c1(a INTEGER PRIMARY KEY, b INTEGER PRIMARY KEY)",
            "error: table \"c1\" has more than one primary key",
        ),
        (
            "CREATE TABLE c15(a VARCHAR(x))",
            "error: unsupported syntax at Word(\"x\")",
        ),
        (
            "CREATE TABLE c16(a VARCHAR())",
            "error: unsupported syntax at RightParen",
        ),
    ]);
}

#[test]
fn other_column_definitions_are_errors() {
    let mut tables = Vec::new();
    for sql in [
        // SQLite makes a table for each one up to `PRIMARY KEY NOT NULL`.
        "CREATE TABLE c(a)",
        "CREATE TABLE c(a INT)",
        "CREATE TABLE c(a REAL)",
        "CREATE TABLE c(a BLOB)",
        "CREATE TABLE c(a DOUBLE)",
        "CREATE TABLE c(a VARCHAR)",
        "CREATE TABLE c(a VARCHAR(10,2))",
        "CREATE TABLE c(a VARCHAR(-1))",
        "CREATE TABLE c(a CHAR(3))",
        "CREATE TABLE c(a INTEGER UNIQUE)",
        "CREATE TABLE c(a TEXT UNIQUE)",
        "CREATE TABLE c(a INTEGER NOT NULL)",
        "CREATE TABLE c(a INTEGER DEFAULT TRUE)",
        "CREATE TABLE c(a INTEGER CHECK (a > 0))",
        "CREATE TABLE c(a TEXT PRIMARY KEY)",
        "CREATE TABLE c(a FLOAT PRIMARY KEY)",
        "CREATE TABLE c(a INTEGER, PRIMARY KEY(a))",
        "CREATE TABLE c(a INTEGER, b INTEGER, PRIMARY KEY(a, b))",
        "CREATE TABLE c(a INTEGER PRIMARY KEY AUTOINCREMENT)",
        "CREATE TABLE c(a INTEGER PRIMARY KEY DESC)",
        "CREATE TABLE c(a INTEGER KEY)",
        "CREATE TABLE c(a PRIMARY KEY)",
        "CREATE TABLE c(a INTEGER PRIMARY KEY NOT NULL)",
        // SQLite gives an error for the rest.
        "CREATE TABLE c(a INTEGER PRIMARY)",
        "CREATE TABLE c(a VARCHAR(3) PRIMARY KEY, b INTEGER, PRIMARY KEY(a, b))",
        "CREATE TABLE c(a VARCHAR(x))",
    ] {
        assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
        assert_eq!(
            run(&mut tables, "SELECT * FROM c"),
            "error: no such table: c"
        );
    }
    assert_eq!(
        run(&mut tables, "CREATE TABLE c(a TEXT PRIMARY KEY)"),
        "error: PRIMARY KEY on a column that is not INTEGER is not supported"
    );
}

#[test]
fn insert_stores_what_sqlite_stores_for_a_value_and_a_column_type() {
    let mut cases = S.to_vec();
    cases.extend([
        (
            "SELECT * FROM s",
            "1,1.0,'a','b' | 2,2.0,'abc','abcdef' | 2.5,2.5,'','it's' | NULL,NULL,NULL,NULL",
        ),
        ("CREATE TABLE b(i INTEGER, f FLOAT)", ""),
        (
            "INSERT INTO b VALUES(CAST(9223372036854775807 AS REAL), 9007199254740993)",
            "",
        ),
        (
            "INSERT INTO b VALUES(CAST(-9223372036854775807 - 1 AS REAL), 9223372036854775807)",
            "",
        ),
        (
            "INSERT INTO b VALUES(CAST(9223372036854774784 AS REAL), -9007199254740993)",
            "",
        ),
        ("INSERT INTO b VALUES(0 * - CAST(1 AS REAL), 0)", ""),
        (
            "INSERT INTO b VALUES(CAST(9007199254740993 AS REAL), 1)",
            "",
        ),
        (
            "INSERT INTO b VALUES(CAST(-9223372036854774784 AS REAL), 3)",
            "",
        ),
        ("INSERT INTO b VALUES(- CAST(7 AS REAL) / 2, 3)", ""),
        (
            "SELECT i FROM b",
            "9.223372036854776e18 | -9.223372036854776e18 | 9223372036854774784 | 0 | \
             9007199254740992 | -9223372036854774784 | -3.5",
        ),
        (
            "SELECT f FROM b",
            "9007199254740992.0 | 9.223372036854776e18 | -9007199254740992.0 | 0.0 | 1.0 | \
             3.0 | 3.0",
        ),
        // The stored number compares by its exact value.
        (
            "SELECT f = 9007199254740992, f = 9007199254740993, f = 9223372036854775807 \
             FROM b WHERE f > 5",
            "1,0,0 | 0,0,0",
        ),
    ]);
    check(&cases);
}

#[test]
fn text_in_a_number_column_and_a_number_in_a_text_column_are_errors() {
    let mut tables = check(&S);
    let rows = run(&mut tables, "SELECT * FROM s");
    // SQLite stores a value for each one of the first five.
    for (sql, want) in [
        ("INSERT INTO s VALUES('x', 1, 'a', 'b')", TEXT_IN_NUMBER),
        ("INSERT INTO s VALUES(1, 'y', 'a', 'b')", TEXT_IN_NUMBER),
        (
            "INSERT INTO s VALUES('12', '1.5', 'a', 'b')",
            TEXT_IN_NUMBER,
        ),
        ("INSERT INTO s VALUES(1, 1, 1, 'b')", NUMBER_IN_TEXT),
        ("INSERT INTO s VALUES(1, 1, 'a', 2.5)", NUMBER_IN_TEXT),
        // One row of the statement is an error, so the statement adds no row.
        (
            "INSERT INTO s VALUES(7, 7, 'a', 'b'), (8, 8, 8, 'b')",
            NUMBER_IN_TEXT,
        ),
        (
            "INSERT INTO s VALUES(7, 7, 'a', 'b'), (8, 8, 'c')",
            "error: table s has 4 columns but 3 values were supplied",
        ),
        (
            "INSERT INTO s VALUES(7, 7, 'a', 'b'), (8, 8, 'c', 'd' + 1)",
            TEXT,
        ),
    ] {
        assert_eq!(run(&mut tables, sql), want, "{sql}");
        assert_eq!(run(&mut tables, "SELECT * FROM s"), rows, "{sql}");
    }
}

#[test]
fn primary_key_value_of_another_row_is_an_error() {
    check(&[
        ("CREATE TABLE p(pk INTEGER PRIMARY KEY, a INTEGER)", ""),
        ("INSERT INTO p VALUES(1, 10)", ""),
        ("INSERT INTO p VALUES(1, 20)", PK),
        // Two such rows in one statement, and one such row after a row that is right.
        ("INSERT INTO p VALUES(2, 20), (2, 30)", PK),
        ("INSERT INTO p VALUES(3, 30), (1, 40)", PK),
        ("SELECT * FROM p", "1,10"),
        // SQLite gives a new number for NULL, stores `5.0` as 5, and gives "datatype
        // mismatch" for the last two.
        (
            "INSERT INTO p VALUES(NULL, 50)",
            "error: NULL in an INTEGER PRIMARY KEY column is not supported",
        ),
        (
            "INSERT INTO p VALUES(5.0, 60)",
            "error: a real number in an INTEGER PRIMARY KEY column is not supported",
        ),
        (
            "INSERT INTO p VALUES(6.5, 70)",
            "error: a real number in an INTEGER PRIMARY KEY column is not supported",
        ),
        ("INSERT INTO p VALUES('x', 80)", TEXT_IN_NUMBER),
        ("INSERT INTO p VALUES(2, NULL), (-3, 30)", ""),
        // Ticket #209: the order of the key, as SQLite 3.46.1 gives these rows.
        ("SELECT * FROM p", "-3,30 | 1,10 | 2,NULL"),
        // The names of the error are the names of the `CREATE TABLE`.
        ("CREATE TABLE P2(Pk INTEGER PRIMARY KEY)", ""),
        (
            "INSERT INTO p2 VALUES(4), (4)",
            "error: UNIQUE constraint failed: P2.Pk",
        ),
        // A column that is not the primary key has no such check.
        ("CREATE TABLE n(a INTEGER)", ""),
        ("INSERT INTO n VALUES(1), (1), (NULL), (NULL)", ""),
    ]);
}

// The check of a primary key value is one lookup in the set of the values of the table.
#[test]
fn primary_key_check_on_a_table_of_10000_rows() {
    let create = "CREATE TABLE big(pk INTEGER PRIMARY KEY, a INTEGER)";
    let mut tables = check(&[(create, "")]);
    for pk in 0..10_000 {
        let sql = format!("INSERT INTO big VALUES({pk}, {})", pk % 7);
        assert_eq!(run(&mut tables, &sql), "", "{sql}");
    }
    assert_eq!(tables[0].rows.len(), 10_000);
    assert_eq!(tables[0].keys.len(), 10_000);
    for pk in [0, 5_000, 9_999] {
        assert_eq!(
            run(&mut tables, &format!("INSERT INTO big VALUES({pk}, 1)")),
            "error: UNIQUE constraint failed: big.pk"
        );
    }
    assert_eq!(run(&mut tables, "INSERT INTO big VALUES(10000, 1)"), "");
    assert_eq!(tables[0].rows.len(), 10_001);
    assert_eq!(run(&mut tables, "SELECT a FROM big WHERE pk = 9999"), "3");
}

#[test]
fn column_with_a_real_value_is_a_real_number_in_an_expression() {
    let mut cases = S.to_vec();
    cases.extend([
        (
            "SELECT f + 1, f / 2, i + f, f * 2 FROM s WHERE i = 1",
            "2.0,0.5,2.0,2.0",
        ),
        ("SELECT i, i * 2, - i FROM s WHERE f = 2.5", "2.5,5.0,-2.5"),
        ("SELECT i FROM s WHERE f > 1.5", "2 | 2.5"),
        ("SELECT i FROM s WHERE f BETWEEN 0.5 AND 2.25", "1 | 2"),
        ("SELECT f FROM s WHERE i IN (2.5, 7)", "2.5"),
        ("SELECT DISTINCT f - i FROM s", "0.0 | NULL"),
        (
            "SELECT CAST(f AS INTEGER), COALESCE(f, 9) FROM s",
            "1,1.0 | 2,2.0 | 2,2.5 | NULL,9",
        ),
    ]);
    check(&cases);
}

#[test]
fn column_with_a_text_value_gives_its_text_only_as_a_whole_item() {
    let mut cases = S.to_vec();
    cases.extend([
        (
            "SELECT t, s.t, v FROM s",
            "'a','a','b' | 'abc','abc','abcdef' | '','','it's' | NULL,NULL,NULL",
        ),
        (
            "SELECT s.*, (t), t AS z FROM s WHERE i = 1",
            "1,1.0,'a','b','a','a'",
        ),
        ("SELECT x.v FROM s AS x WHERE x.f = 2.5", "'it's'"),
        (
            "SELECT a.t, b.t FROM s a, s b WHERE a.i = 2 AND b.i = 1",
            "'abc','a'",
        ),
        // A NULL in a column of the type TEXT is no text value.
        ("SELECT t + 1, t IS NULL FROM s WHERE i IS NULL", "NULL,1"),
        ("SELECT DISTINCT t FROM s WHERE i IS NULL", "NULL"),
        // Ticket #199: as in SQLite, no element after the first equal one is computed.
        ("SELECT i IN (1, t) FROM s WHERE i = 1", "1"),
        (
            "SELECT i IN (1, 9223372036854775807 + 1, t) FROM s WHERE i = 1",
            "1",
        ),
        // SQLite gives a value for each one from here.
        // An element of an `IN` that is equal removes an error of arithmetic, and an empty
        // list removes one of its left operand. They do not remove the error of a text.
        ("SELECT i IN (t, 1) FROM s WHERE i = 1", TEXT),
        ("SELECT t IN () FROM s WHERE i = 1", TEXT),
        ("SELECT t NOT IN () FROM s WHERE i = 1", TEXT),
        ("SELECT i FROM s WHERE i IN (1, t)", TEXT),
        (
            "SELECT i IN (1, 9223372036854775807 + 1), i + 1 IN () FROM s WHERE i = 1",
            "1,0",
        ),
        ("SELECT t + 1 FROM s", TEXT),
        ("SELECT + t FROM s", TEXT),
        ("SELECT - v FROM s", TEXT),
        ("SELECT NOT t FROM s", TEXT),
        ("SELECT t IS NULL FROM s", TEXT),
        ("SELECT t = v FROM s", TEXT),
        ("SELECT t BETWEEN 1 AND 2 FROM s", TEXT),
        ("SELECT 2 IN (1, t) FROM s", TEXT),
        ("SELECT NULL IN (t) FROM s WHERE i = 1", TEXT),
        ("SELECT COALESCE(t, 1) FROM s", TEXT),
        ("SELECT NULLIF(1, v) FROM s", TEXT),
        ("SELECT CAST(t AS INTEGER) FROM s", TEXT),
        ("SELECT CASE WHEN i = 1 THEN t END FROM s", TEXT),
        ("SELECT CASE t WHEN 1 THEN 2 END FROM s", TEXT),
        ("SELECT i FROM s WHERE t", TEXT),
        ("SELECT i FROM s WHERE i = 1 OR v = 1", TEXT),
        ("SELECT DISTINCT t FROM s", TEXT),
        ("SELECT DISTINCT i, v FROM s", TEXT),
        ("SELECT DISTINCT * FROM s", TEXT),
        // No row has the text, so no value is an error.
        ("SELECT t + 1 FROM s WHERE 0", ""),
        ("SELECT DISTINCT i FROM s", "1 | 2 | 2.5 | NULL"),
    ]);
    check(&cases);
}
