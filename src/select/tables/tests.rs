use super::super::{execute, execute_one};
use super::*;

/// A database with the tables of the measurements: `t`, `u`, `v`, and `emp` with no row.
fn tables() -> Vec<Table> {
    let mut tables = Vec::new();
    for sql in [
        "CREATE TABLE t(a INTEGER, b INTEGER)",
        "CREATE TABLE u(a INTEGER, c INTEGER)",
        "CREATE TABLE v(d INTEGER)",
        "CREATE TABLE emp(a INTEGER)",
        "INSERT INTO t VALUES(1,2),(3,NULL)",
        "INSERT INTO u VALUES(1,10),(5,50)",
        "INSERT INTO v VALUES(8)",
    ] {
        assert_eq!(run(&mut tables, sql), "");
    }
    tables
}

/// The result of a statement as text: the values of a row with `,` between them, the
/// rows with ` | ` between them, and `error: <text>` for an error.
fn run(tables: &mut Vec<Table>, sql: &str) -> String {
    match execute(tables, sql) {
        Err(error) => format!("error: {error}"),
        Ok(rows) => rows
            .iter()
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
            .join(" | "),
    }
}

/// Checks each statement against its result, on the tables of `tables`.
fn check(cases: &[(&str, &str)]) {
    let mut tables = tables();
    for (sql, want) in cases {
        assert_eq!(run(&mut tables, sql), *want, "{sql}");
    }
}

/// Checks that each statement is an error, on the tables of `tables`.
fn errors(cases: &[&str]) {
    let mut tables = tables();
    for sql in cases {
        assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
    }
}

// The expected results of the tests of this module are the answers of SQLite 3.46.1 for
// the same statements on the same tables, except where a comment says that SQLite gives
// a value and this engine an error. Where SQLite gives an error, the engine gives an
// error too, and its text can differ: SQLite has `main.t.a` where the engine has `t.a`.
#[test]
fn create_table_makes_an_empty_table() {
    check(&[
        (
            "CREATE TABLE tab0(col0 INTEGER, col1 INTEGER, col2 INTEGER)",
            "",
        ),
        ("SELECT * FROM tab0", ""),
        ("INSERT INTO tab0 VALUES(97,1,99)", ""),
        ("SELECT * FROM tab0", "97,1,99"),
        ("create table Tab1 ( x integer )", ""),
        ("SELECT * FROM tab1", ""),
        // `sqlitex` and a column `sqlite_a` are not reserved names.
        ("CREATE TABLE sqlitex(sqlite_a INTEGER)", ""),
        ("CREATE TABLE t(a INTEGER)", "error: table t already exists"),
        ("CREATE TABLE T(z INTEGER)", "error: table T already exists"),
        (
            "CREATE TABLE d(a INTEGER, A INTEGER)",
            "error: duplicate column name: A",
        ),
        (
            "CREATE TABLE sqlite_x(a INTEGER)",
            "error: object name reserved for internal use: sqlite_x",
        ),
        (
            "CREATE TABLE SQLITE_y(a INTEGER)",
            "error: object name reserved for internal use: SQLITE_y",
        ),
        // No failed statement made a table.
        ("SELECT * FROM d", "error: no such table: d"),
        ("SELECT * FROM t", "1,2 | 3,NULL"),
    ]);
}

#[test]
fn other_forms_of_create_table_are_errors() {
    errors(&[
        // SQLite makes a table or a view for each one up to `CREATE VIEW`.
        "CREATE TABLE w3(a INTEGER) STRICT",
        "CREATE TABLE w4(a INT)",
        "CREATE TABLE w5(a)",
        "CREATE TABLE w6(a INTEGER PRIMARY KEY AUTOINCREMENT)",
        "CREATE TABLE w7(a INTEGER NOT NULL)",
        "CREATE TABLE IF NOT EXISTS w8(a INTEGER)",
        "CREATE TEMP TABLE w9(a INTEGER)",
        "CREATE TEMPORARY TABLE w9(a INTEGER)",
        "CREATE TABLE main.w10(a INTEGER)",
        "CREATE TABLE w11 AS SELECT 1",
        "CREATE TABLE w12(a INTEGER, b INTEGER, UNIQUE(a))",
        "CREATE TABLE w13(a INTEGER, b REAL)",
        "CREATE TABLE w14(a INTEGER INTEGER)",
        // `key` and `replace` are keywords that SQLite accepts as a name.
        "CREATE TABLE key(a INTEGER)",
        "CREATE TABLE k3(key INTEGER, replace INTEGER)",
        "CREATE VIEW kv AS SELECT 1",
        // SQLite gives an error for the rest.
        "CREATE TABLE w2(a INTEGER) WITHOUT ROWID",
        "CREATE TABLE e()",
        "CREATE TABLE k(a INTEGER,)",
        "CREATE TABLE k(a INTEGER",
        "CREATE TABLE k",
        "CREATE TABLE",
        "CREATE",
        "CREATE TABLE table(a INTEGER)",
        "CREATE TABLE k(select INTEGER)",
        "CREATE TABLE k(a INTEGER) k2(a INTEGER)",
    ]);
    // A name is free after a statement that is an error: the statement made no table.
    let mut tables = tables();
    for name in ["w3", "w4", "w13", "k"] {
        let failed = format!("CREATE TABLE {name}(a INTEGER, b INT)");
        assert!(execute(&mut tables, &failed).is_err(), "{name}");
        let sql = format!("CREATE TABLE {name}(a INTEGER)");
        assert_eq!(run(&mut tables, &sql), "", "{name}");
    }
}

#[test]
fn insert_adds_one_row_for_each_list() {
    check(&[
        ("INSERT INTO t VALUES(1 + 2, - NULL)", ""),
        ("insert into T values ( 7 , 8 ) , ( NULL , 9 )", ""),
        ("SELECT * FROM t", "1,2 | 3,NULL | 3,NULL | 7,8 | NULL,9"),
        (
            "INSERT INTO v VALUES(CASE WHEN 1 THEN 2 END), (COALESCE(NULL, 5)), \
             (CAST(CAST(7 AS REAL) / 2 AS INTEGER))",
            "",
        ),
        ("SELECT * FROM v", "8 | 2 | 5 | 3"),
        (
            "INSERT INTO t VALUES(1)",
            "error: table t has 2 columns but 1 values were supplied",
        ),
        (
            "INSERT INTO t VALUES(1,2,3)",
            "error: table t has 2 columns but 3 values were supplied",
        ),
        (
            "INSERT INTO nosuch VALUES(1)",
            "error: no such table: nosuch",
        ),
    ]);
}

#[test]
fn insert_with_an_error_adds_no_row() {
    let mut tables = tables();
    for sql in [
        "INSERT INTO t VALUES(7,8),(9)",
        "INSERT INTO t VALUES(7,8),(9,nosuch)",
        "INSERT INTO t VALUES(7,8),(9,10,11)",
        "INSERT INTO t VALUES(7,8),",
        "INSERT INTO t VALUES(7,8) (9,10)",
        "INSERT INTO t VALUES(7,8),(9,10",
        "INSERT INTO t VALUES()",
        "INSERT INTO t VALUES",
        "INSERT INTO t",
        "INSERT INTO",
        "INSERT",
        // A column is no value of a new row.
        "INSERT INTO t VALUES(a, 1)",
        "INSERT INTO t VALUES(t.a, 1)",
        "INSERT INTO t VALUES(7,8),(b, 1)",
        // An aggregate function is an error in SQLite too.
        "INSERT INTO t VALUES(COUNT(*), 1)",
        "INSERT INTO t VALUES(MAX(1), 1)",
        "INSERT INTO t VALUES(7,8),(1, SUM(2) + 1)",
        "INSERT INTO t VALUES(7,8),(1, AVG(2))",
        // SQLite adds a row for each one from here.
        // A text value in a column of the type INTEGER, and an integer overflow that is a
        // real number there. SQLite 3.46.1 stores `'a'` as a text in such a column.
        "INSERT INTO t VALUES('a', 2)",
        "INSERT INTO t VALUES(7,8),(1, 'b')",
        "INSERT INTO t VALUES(7,8),(9223372036854775807 + 1, 2)",
        // The other forms of INSERT. SQLite gives an error too for the three with a
        // column that the table does not have, or with a wrong number of values.
        "INSERT INTO t(a, nosuch) VALUES(1, 2)",
        "INSERT INTO main.t DEFAULT VALUES",
        "INSERT INTO t SELECT 1",
        "INSERT INTO t SELECT * FROM v",
        "INSERT OR REPLACE INTO main.t VALUES(1, 2)",
        "INSERT OR IGNORE INTO t VALUES(1, 2) RETURNING a",
        "REPLACE INTO main.t VALUES(1, 2)",
        "INSERT INTO main.t VALUES(1, 2)",
        "INSERT INTO t AS z VALUES(1, 2) ON CONFLICT DO NOTHING",
        "INSERT INTO t VALUES(1, 2) RETURNING a",
        "INSERT INTO t VALUES(1, 2) ON CONFLICT DO NOTHING",
    ] {
        assert!(execute(&mut tables, sql).is_err(), "no error: {sql}");
        assert_eq!(run(&mut tables, "SELECT * FROM t"), "1,2 | 3,NULL", "{sql}");
    }
    assert_eq!(
        run(&mut tables, "INSERT INTO t VALUES(Count(*), 1)"),
        "error: the aggregate function Count is not supported in a statement with a table"
    );
    assert_eq!(
        run(&mut tables, "INSERT INTO t VALUES('a', 2)"),
        "error: text in a column of the type INTEGER or FLOAT is not supported"
    );
}

#[test]
fn select_gives_one_row_for_each_combination() {
    check(&[
        ("SELECT * FROM t", "1,2 | 3,NULL"),
        ("select all * from T", "1,2 | 3,NULL"),
        (
            "SELECT * FROM t, u",
            "1,2,1,10 | 1,2,5,50 | 3,NULL,1,10 | 3,NULL,5,50",
        ),
        (
            "SELECT * FROM u, t",
            "1,10,1,2 | 1,10,3,NULL | 5,50,1,2 | 5,50,3,NULL",
        ),
        (
            "SELECT * FROM t CROSS JOIN u",
            "1,2,1,10 | 1,2,5,50 | 3,NULL,1,10 | 3,NULL,5,50",
        ),
        (
            "SELECT * FROM t cross join u , v",
            "1,2,1,10,8 | 1,2,5,50,8 | 3,NULL,1,10,8 | 3,NULL,5,50,8",
        ),
        ("SELECT b, c FROM t, u", "2,10 | 2,50 | NULL,10 | NULL,50"),
        ("SELECT 1 FROM t, t", "1 | 1 | 1 | 1"),
        ("SELECT 1 FROM t AS x, t AS x", "1 | 1 | 1 | 1"),
        (
            "SELECT x.a, y.a, z.a FROM t x, t AS y CROSS JOIN t z",
            "1,1,1 | 1,1,3 | 1,3,1 | 1,3,3 | 3,1,1 | 3,1,3 | 3,3,1 | 3,3,3",
        ),
        // A table with no row.
        ("SELECT * FROM emp", ""),
        ("SELECT * FROM t, emp", ""),
        ("SELECT * FROM emp, t", ""),
        ("SELECT 9223372036854775807 + 1 FROM emp", ""),
        ("SELECT nosuch FROM emp", "error: no such column: nosuch"),
        (
            "SELECT * FROM emp WHERE nosuch",
            "error: no such column: nosuch",
        ),
        ("SELECT * FROM nosuch", "error: no such table: nosuch"),
        ("SELECT * FROM t, nosuch", "error: no such table: nosuch"),
        // Expressions on the columns.
        (
            "SELECT - a, a + b, COALESCE(b, 0), CASE WHEN b IS NULL THEN 5 ELSE b END, \
             a * 2 AS a FROM t",
            "-1,3,2,2,2 | -3,NULL,0,5,6",
        ),
        ("SELECT a a FROM t", "1 | 3"),
        (
            "SELECT a IN (1, b), a BETWEEN b AND 3, NULLIF(a, 3) FROM t",
            "1,0,1 | NULL,NULL,NULL",
        ),
    ]);
}

#[test]
fn other_forms_of_from_are_errors() {
    errors(&[
        // SQLite gives rows for each one up to the `UNION`.
        "SELECT * FROM t JOIN u",
        "SELECT * FROM t INNER JOIN u",
        "SELECT * FROM t LEFT JOIN u",
        "SELECT * FROM t LEFT OUTER JOIN u",
        "SELECT * FROM t NATURAL JOIN u",
        "SELECT * FROM t CROSS JOIN u ON t.a = u.a",
        "SELECT * FROM t CROSS JOIN u USING (a)",
        "SELECT * FROM t, u ON t.a = u.a",
        "SELECT * FROM main.t",
        "SELECT * FROM (SELECT 1)",
        "SELECT * FROM (t)",
        "SELECT * FROM t ORDER BY a COLLATE BINARY",
        "SELECT * FROM t LIMIT '1'",
        "SELECT a AS x FROM t GROUP BY x + 0",
        "SELECT * FROM t UNION SELECT * FROM t",
        // SQLite gives an error for the rest.
        "SELECT * FROM t,",
        "SELECT * FROM t CROSS u",
        "SELECT * FROM t CROSS JOIN",
        "SELECT * FROM t AS",
        "SELECT * FROM t AS x y",
        "SELECT * FROM t AS select",
        "SELECT * FROM",
        "SELECT * FROM t WHERE",
        "SELECT * FROM t WHERE 1 1",
        "SELECT * FROM t WHERE 1 WHERE 1",
        "SELECT * FROM t FROM u",
        "SELECT FROM t",
        "SELECT DISTINCT FROM t",
        "SELECT a, FROM t",
        "SELECT * x FROM t",
        "SELECT t.* AS x FROM t",
        "SELECT (*) FROM t",
        "SELECT * 2 FROM t",
        "SELECT t. FROM t",
        "SELECT t.select FROM t",
        "SELECT .a FROM t",
        "INSERT INTO t VALUES(1, 2) FROM t",
    ]);
}

#[test]
fn column_names_follow_sqlite() {
    check(&[
        // A table that has an alias and is named by its table name.
        ("SELECT t.a FROM t AS x", "error: no such column: t.a"),
        ("SELECT t.a FROM t x", "error: no such column: t.a"),
        ("SELECT x.a FROM t AS x", "1 | 3"),
        ("SELECT a FROM t AS x", "1 | 3"),
        ("SELECT t.a FROM t t", "1 | 3"),
        ("SELECT t . a FROM t", "1 | 3"),
        // Table names, aliases and column names are case-insensitive.
        (
            "SELECT T.A, X.B FROM T, t AS X",
            "1,2 | 1,NULL | 3,2 | 3,NULL",
        ),
        ("SELECT t.a FROM t AS T", "1 | 3"),
        ("SELECT A, t.B FROM t", "1,2 | 3,NULL"),
        // A name that matches a column of two tables.
        ("SELECT a FROM t, u", "error: ambiguous column name: a"),
        ("SELECT t.a, u.a FROM t, u", "1,1 | 1,5 | 3,1 | 3,5"),
        // The same table two times with no alias.
        ("SELECT a FROM t, t", "error: ambiguous column name: a"),
        ("SELECT t.a FROM t, t", "error: ambiguous column name: t.a"),
        // The same alias two times.
        (
            "SELECT x.a FROM t AS x, t AS x",
            "error: ambiguous column name: x.a",
        ),
        (
            "SELECT x.b FROM t AS x, t AS x",
            "error: ambiguous column name: x.b",
        ),
        ("SELECT x.b FROM t AS x, u AS x", "2 | 2 | NULL | NULL"),
        ("SELECT x.c FROM t AS x, u AS x", "10 | 50 | 10 | 50"),
        ("SELECT c FROM t AS x, u AS x", "10 | 50 | 10 | 50"),
        (
            "SELECT x.a FROM t AS x, u AS x",
            "error: ambiguous column name: x.a",
        ),
        ("SELECT x.d, x.a FROM t AS x, v AS x", "8,1 | 8,3"),
        // An alias that is the name of another table of the FROM.
        (
            "SELECT u.a FROM t AS u, u",
            "error: ambiguous column name: u.a",
        ),
        ("SELECT u.b FROM t AS u, u", "2 | 2 | NULL | NULL"),
        ("SELECT u.c FROM t AS u, u", "10 | 50 | 10 | 50"),
        ("SELECT t.a FROM t AS u, u", "error: no such column: t.a"),
        ("SELECT t.a FROM t AS x, t", "1 | 3 | 1 | 3"),
        ("SELECT a FROM t AS x, t", "error: ambiguous column name: a"),
        // A name that matches no column.
        ("SELECT nosuch FROM t", "error: no such column: nosuch"),
        ("SELECT t.nosuch FROM t", "error: no such column: t.nosuch"),
        ("SELECT x.a FROM t", "error: no such column: x.a"),
        ("SELECT c FROM t", "error: no such column: c"),
        ("SELECT 1 + nosuch FROM t", "error: no such column: nosuch"),
        // SQLite gives a value for the next two: `1 | 2` and `1 | 1`.
        ("SELECT rowid FROM t", "error: no such column: rowid"),
        ("SELECT true FROM t", "error: no such column: true"),
        // Since ticket #219 the value of SQLite: its parser drops the operands of the `AND`.
        ("SELECT nosuch AND 0 FROM t", "0 | 0"),
    ]);
    // SQLite gives the rows 1 and 3.
    errors(&["SELECT main.t.a FROM t"]);
}

#[test]
fn star_gives_the_columns_in_the_order_of_the_from() {
    check(&[
        (
            "SELECT *, t.*, u.c, 7 FROM t, u",
            "1,2,1,10,1,2,10,7 | 1,2,5,50,1,2,50,7 | 3,NULL,1,10,3,NULL,10,7 | \
             3,NULL,5,50,3,NULL,50,7",
        ),
        ("SELECT 1, * FROM t", "1,1,2 | 1,3,NULL"),
        ("SELECT t.*, * FROM t", "1,2,1,2 | 3,NULL,3,NULL"),
        ("SELECT *, * FROM v", "8,8"),
        ("SELECT v.*, x.* FROM v, v AS x", "8,8"),
        (
            "SELECT u.*, T.* FROM t, u",
            "1,10,1,2 | 5,50,1,2 | 1,10,3,NULL | 5,50,3,NULL",
        ),
        ("SELECT x . * FROM t AS x", "1,2 | 3,NULL"),
        ("SELECT * FROM t AS x, v AS x", "1,2,8 | 3,NULL,8"),
        ("SELECT x.* FROM t AS x, v AS x", "1,2,8 | 3,NULL,8"),
        ("SELECT t.* FROM t AS x, t", "1,2 | 3,NULL | 1,2 | 3,NULL"),
        ("SELECT nosuch.* FROM t", "error: no such table: nosuch"),
        ("SELECT t.* FROM t AS x", "error: no such table: t"),
    ]);
    let mut tables = tables();
    for (sql, name) in [
        ("SELECT * FROM t, t", "t.a"),
        ("SELECT t.* FROM t, t", "t.a"),
        ("SELECT * FROM t AS x, t AS x", "x.a"),
        ("SELECT x.* FROM t AS x, t AS x", "x.a"),
        ("SELECT * FROM t AS x, u AS x", "x.a"),
        ("SELECT x.* FROM t AS x, u AS x", "x.a"),
        ("SELECT u.* FROM t AS u, u", "u.a"),
        ("SELECT DISTINCT * FROM t, t", "t.a"),
    ] {
        assert_eq!(
            run(&mut tables, sql),
            format!("error: ambiguous column name: {name}"),
            "{sql}"
        );
    }
}

#[test]
fn where_keeps_the_rows_that_are_true() {
    check(&[
        ("SELECT * FROM t WHERE b", "1,2"),
        ("SELECT * FROM t WHERE NOT b", ""),
        ("SELECT * FROM t WHERE b IS NULL", "3,NULL"),
        ("SELECT * FROM t WHERE 0", ""),
        ("SELECT * FROM t WHERE NULL", ""),
        ("SELECT * FROM t WHERE - 3", "1,2 | 3,NULL"),
        ("SELECT a FROM t WHERE CAST(a AS REAL) / 4", "1 | 3"),
        ("SELECT a FROM t WHERE CAST(a AS REAL) * 0", ""),
        ("SELECT a FROM t WHERE a IN (1, b)", "1"),
        ("SELECT a FROM t WHERE a BETWEEN 2 AND 5", "3"),
        ("SELECT a FROM t WHERE a = 1 OR a = 3", "1 | 3"),
        ("SELECT a FROM t WHERE t.a = 3 AND b IS NULL", "3"),
        ("SELECT a FROM t t2 WHERE t2.b = 2", "1"),
        ("SELECT t.a, c FROM t, u WHERE t.a = u.a", "1,10"),
        (
            "SELECT a AS z FROM t WHERE nosuch = 1",
            "error: no such column: nosuch",
        ),
        // SQLite gives the row 1: it takes the alias of a result column in a WHERE.
        (
            "SELECT a AS z FROM t WHERE z = 1",
            "error: no such column: z",
        ),
        // The items of a row that the WHERE removes are not computed.
        ("SELECT 9223372036854775807 + a FROM t WHERE 0", ""),
        (
            "SELECT 9223372036854775806 + a FROM t WHERE a = 1",
            "9223372036854775807",
        ),
        // SQLite gives two rows for the next two. The overflow is a real number there.
        (
            "SELECT 9223372036854775806 + a FROM t",
            "error: integer overflow",
        ),
        (
            "SELECT a FROM t WHERE 9223372036854775806 + a > 0",
            "error: integer overflow",
        ),
    ]);
}

#[test]
fn distinct_removes_a_row_that_an_earlier_row_equals() {
    let mut tables = tables();
    for (sql, want) in [
        ("CREATE TABLE n(a INTEGER, b INTEGER)", ""),
        (
            "INSERT INTO n VALUES(NULL,1),(NULL,2),(1,3),(1,4),(2,5)",
            "",
        ),
        ("SELECT DISTINCT a FROM n", "NULL | 1 | 2"),
        ("SELECT ALL a FROM n", "NULL | NULL | 1 | 1 | 2"),
        ("SELECT a FROM n", "NULL | NULL | 1 | 1 | 2"),
        (
            "SELECT DISTINCT a, NULL FROM n",
            "NULL,NULL | 1,NULL | 2,NULL",
        ),
        ("SELECT DISTINCT a, a FROM n", "NULL,NULL | 1,1 | 2,2"),
        (
            "SELECT DISTINCT a, b FROM n",
            "NULL,1 | NULL,2 | 1,3 | 1,4 | 2,5",
        ),
        ("SELECT DISTINCT 5 FROM n", "5"),
        ("SELECT DISTINCT a FROM n WHERE a IS NOT NULL", "1 | 2"),
        ("SELECT distinct n.a FROM n, t", "NULL | 1 | 2"),
        // An integer and a real number with the same value: the first row stays.
        (
            "SELECT DISTINCT CASE WHEN b = 3 THEN a ELSE CAST(a AS REAL) END FROM n",
            "NULL | 1 | 2.0",
        ),
        (
            "SELECT DISTINCT CASE WHEN b = 4 THEN a ELSE CAST(a AS REAL) END FROM n",
            "NULL | 1.0 | 2.0",
        ),
        // The negative zero is the value 0.
        (
            "SELECT DISTINCT CASE WHEN b = 3 THEN 0 ELSE 0 * - CAST(1 AS REAL) END FROM n",
            "-0.0",
        ),
        (
            "SELECT DISTINCT CASE WHEN b = 1 THEN 0 ELSE 0 * - CAST(1 AS REAL) END FROM n",
            "0",
        ),
        (
            "SELECT DISTINCT CAST(a AS REAL) / 2 FROM n",
            "NULL | 0.5 | 1.0",
        ),
        // The values compare by their exact numbers.
        ("CREATE TABLE g(a INTEGER, b INTEGER)", ""),
        (
            "INSERT INTO g VALUES(9007199254740993,1),(9007199254740993,2),\
             (9007199254740992,3)",
            "",
        ),
        (
            "SELECT DISTINCT CASE WHEN b = 1 THEN a ELSE CAST(a AS REAL) END FROM g",
            "9007199254740993 | 9007199254740992.0",
        ),
        (
            "SELECT DISTINCT CASE WHEN b = 3 THEN a ELSE CAST(a AS REAL) END FROM g",
            "9007199254740992.0",
        ),
    ] {
        assert_eq!(run(&mut tables, sql), want, "{sql}");
    }
}

#[test]
fn aggregate_function_with_from_is_an_error() {
    // Since ticket #108 an aggregate function in the items works: the tests of the module
    // `aggregate` have it. SQLite gives one row for the first one here, and an error for
    // the WHERE lines.
    errors(&[
        "SELECT a, COALESCE(SUM(b), 0) FROM t",
        "SELECT a FROM t WHERE COUNT(*) > 0",
        "SELECT a FROM t WHERE MAX(a) > 0",
        "SELECT a FROM t WHERE a IN (SUM(1))",
    ]);
    let mut tables = tables();
    assert_eq!(
        run(&mut tables, "SELECT a FROM t WHERE Max(a) > 0"),
        "error: the aggregate function Max is not supported in a statement with a table"
    );
    // A SELECT without FROM works as before, also after a table exists.
    // SQLite gives the row 1 for `SELECT 1 WHERE 1`.
    assert_eq!(
        run(&mut tables, "SELECT COUNT(*), MAX(3), AVG(1)"),
        "1,3,1.0"
    );
    assert_eq!(
        run(&mut tables, "SELECT a"),
        "error: unsupported syntax at Word(\"a\")"
    );
    assert_eq!(
        run(&mut tables, "SELECT 1 WHERE 1"),
        "error: unsupported syntax at Word(\"WHERE\")"
    );
    assert_eq!(
        run(&mut tables, "SELECT *"),
        "error: unsupported syntax at Star"
    );
}

// The comments of `Parser::column` and `Parser::in_list` have the answers of SQLite
// 3.46.1. There the deep operand is a chain of `~`. Here it is a sum, with the same height.
#[test]
fn height_of_a_column() {
    let mut tables = tables();
    let too_high = "error: Expression tree is too large (maximum depth 1000)";
    // A sum of `terms` terms with `first` as the first one. Its height is `terms` when
    // `first` has height 1, and `terms + 1` when it has height 2.
    let sum = |terms: usize, first: &str| format!("{first}{}", " + 0".repeat(terms - 1));
    for (sql, works) in [
        (format!("SELECT {} FROM v", sum(1000, "d")), true),
        (format!("SELECT {} FROM v", sum(1001, "d")), false),
        (format!("SELECT {} FROM v", sum(999, "v.d")), true),
        (format!("SELECT {} FROM v", sum(1000, "v.d")), false),
        (format!("SELECT 5 FROM v WHERE {}", sum(1000, "d")), true),
        (format!("SELECT 5 FROM v WHERE {}", sum(1001, "d")), false),
        (format!("SELECT 5 FROM v WHERE {}", sum(999, "v.d")), true),
        (format!("SELECT 5 FROM v WHERE {}", sum(1000, "v.d")), false),
        // One element with a column in it is not constant, and has no level more.
        (format!("SELECT 1 IN ({}) FROM v", sum(999, "d")), true),
        (format!("SELECT 1 IN ({}) FROM v", sum(1000, "d")), false),
        (format!("SELECT 1 IN ({}) FROM v", sum(998, "v.d")), true),
        (format!("SELECT 1 IN ({}) FROM v", sum(999, "v.d")), false),
        (format!("SELECT 1 NOT IN ({}) FROM v", sum(998, "d")), true),
        (format!("SELECT 1 NOT IN ({}) FROM v", sum(999, "d")), false),
        // A constant element has one level more, also with a column on the left.
        (format!("SELECT d IN ({}) FROM v", sum(998, "1")), true),
        (format!("SELECT d IN ({}) FROM v", sum(999, "1")), false),
        (format!("SELECT d IN ({}, 2) FROM v", sum(999, "1")), true),
        (format!("SELECT d IN ({}, 2) FROM v", sum(1000, "1")), false),
    ] {
        let got = run(&mut tables, &sql);
        if works {
            assert!(!got.starts_with("error"), "{got}: {sql}");
        } else {
            assert_eq!(got, too_high, "{sql}");
        }
    }
}

#[test]
fn result_column_limit_counts_the_columns_of_a_star() {
    let mut tables = tables();
    // `v` has one column.
    let stars = |count: usize| format!("SELECT {} FROM v", vec!["*"; count].join(", "));
    assert_eq!(
        run(&mut tables, &stars(MAX_COLUMNS)),
        vec!["8"; MAX_COLUMNS].join(",")
    );
    assert_eq!(
        run(&mut tables, &stars(MAX_COLUMNS + 1)),
        "error: too many columns in result set"
    );
    // `t` has two columns.
    let pairs = vec!["t.*"; MAX_COLUMNS / 2].join(", ");
    assert!(execute(&mut tables, &format!("SELECT {pairs} FROM t")).is_ok());
    assert_eq!(
        run(&mut tables, &format!("SELECT {pairs}, a FROM t")),
        "error: too many columns in result set"
    );
}

#[test]
fn from_in_a_database_with_no_table_is_no_such_table() {
    // Measured on SQLite 3.46.1: `SELECT 1 FROM t` in a new database gives
    // "no such table: t". The special text of ticket #74 for this case is gone.
    let mut none = Vec::new();
    for sql in [
        "SELECT 1 FROM t",
        "SELECT * from t WHERE a = 1",
        "SELECT t.a FROM t, u",
    ] {
        assert_eq!(run(&mut none, sql), "error: no such table: t", "{sql}");
    }
    assert_eq!(run(&mut none, "CREATE TABLE u(a INTEGER)"), "");
    assert_eq!(run(&mut none, "SELECT 1 FROM t"), "error: no such table: t");
}

/// A database with a table `d` of 10 rows and a table `s` of 6 rows.
fn ten_and_six() -> Vec<Table> {
    let mut tables = Vec::new();
    for sql in [
        "CREATE TABLE d(a INTEGER)",
        "CREATE TABLE s(b INTEGER)",
        "INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)",
        "INSERT INTO s VALUES(0),(1),(2),(3),(4),(5)",
    ] {
        assert_eq!(run(&mut tables, sql), "", "{sql}");
    }
    tables
}

/// The number of rows of a statement, or its error text.
fn count(tables: &mut Vec<Table>, limits: &mut Limits, sql: &str) -> Result<usize, String> {
    match execute_one(tables, limits, sql) {
        Ok(rows) => Ok(rows.len()),
        Err(error) => Err(error.to_string()),
    }
}

#[test]
fn row_combinations_are_the_product_of_the_row_counts() {
    let mut tables = ten_and_six();
    let mut limits = Limits {
        combination_limit: Some(1000),
        ..Limits::default()
    };
    // Each statement that works adds its product to the count: 10, 60, 600 and 100.
    for (sql, rows) in [
        ("SELECT a FROM d", 10),
        ("SELECT a, b FROM d, s", 60),
        // A WHERE keeps few rows, and the SELECT still reads each combination.
        ("SELECT 1 FROM d, d AS e, s WHERE 0", 0),
        ("SELECT 1 FROM d x CROSS JOIN d y WHERE x.a = y.a", 10),
        // No table, no INSERT and no CREATE TABLE adds to the count.
        ("SELECT 1, 2", 1),
        ("INSERT INTO s VALUES(6)", 0),
        ("CREATE TABLE emp(z INTEGER)", 0),
        // A table with no row makes the product 0.
        ("SELECT 1 FROM d, d, d, d, d, d, emp", 0),
    ] {
        assert_eq!(count(&mut tables, &mut limits, sql), Ok(rows), "{sql}");
    }
    // The count is 770. `s` has 7 rows now: 70 more is 840, and 10 * 7 * 7 is too many.
    assert_eq!(
        count(&mut tables, &mut limits, "SELECT 1 FROM d, s, s"),
        Err(
            "too many row combinations: this SELECT reads 490, the statements before it \
             read 770, and the limit is 1000"
                .to_string()
        )
    );
    // The SELECT that is an error adds nothing, so a smaller one still works. The count
    // is then 840, and 16 times 10 more make it 1000.
    assert_eq!(
        count(&mut tables, &mut limits, "SELECT 1 FROM d, s"),
        Ok(70)
    );
    for _ in 0..16 {
        assert_eq!(count(&mut tables, &mut limits, "SELECT 1 FROM d"), Ok(10));
    }
    // The count is exactly the limit. One row more is above it.
    assert_eq!(count(&mut tables, &mut limits, "SELECT 1 FROM emp"), Ok(0));
    assert_eq!(
        count(&mut tables, &mut limits, "INSERT INTO emp VALUES(1)"),
        Ok(0)
    );
    assert_eq!(
        count(&mut tables, &mut limits, "SELECT 1 FROM emp"),
        Err(
            "too many row combinations: this SELECT reads 1, the statements before it \
             read 1000, and the limit is 1000"
                .to_string()
        )
    );
}

#[test]
fn select_above_the_combination_limit_reads_no_row() {
    let mut tables = ten_and_six();
    // 10 to the power 24 does not fit 64 bits. The SELECT ends at once with an error:
    // a SELECT that reads its rows first does not end.
    let from = vec!["d"; 24].join(", ");
    let mut limits = Limits {
        combination_limit: Some(u64::MAX - 1),
        ..Limits::default()
    };
    let error = count(&mut tables, &mut limits, &format!("SELECT 1 FROM {from}"));
    assert!(
        error
            .as_ref()
            .is_err_and(|text| text.starts_with("too many row combinations: ")),
        "{error:?}"
    );
    // The first combination has an integer overflow. The limit is the error, so the
    // SELECT did not compute that row.
    let mut limits = Limits {
        combination_limit: Some(59),
        ..Limits::default()
    };
    let sql = "SELECT 9223372036854775807 + 1 FROM d, s";
    assert_eq!(
        count(&mut tables, &mut limits, sql),
        Err(
            "too many row combinations: this SELECT reads 60, the statements before it \
             read 0, and the limit is 59"
                .to_string()
        )
    );
    // An error of the names comes before the limit, and with no limit the SELECT runs.
    assert_eq!(
        count(&mut tables, &mut limits, "SELECT nosuch FROM d, s"),
        Err("no such column: nosuch".to_string())
    );
    assert_eq!(
        count(&mut tables, &mut Limits::default(), sql),
        Err("integer overflow".to_string())
    );
}

// A finding of the review of ticket #79: the product of the tables before an empty
// table did not fit 64 bits, and the SELECT was an error of the limit. It reads no row.
#[test]
fn empty_table_reads_no_row_combination_when_the_other_tables_do_not_fit() {
    let mut tables = ten_and_six();
    assert_eq!(run(&mut tables, "CREATE TABLE emp(z INTEGER)"), "");
    // 10 to the power 20 does not fit 64 bits.
    let twenty = vec!["d"; 20].join(", ");
    for limit in [0, 1000, u64::MAX] {
        let mut limits = Limits {
            combination_limit: Some(limit),
            ..Limits::default()
        };
        for sql in [
            format!("SELECT 1 FROM {twenty}, emp"),
            format!("SELECT 1 FROM emp, {twenty}"),
            format!("SELECT z FROM {twenty}, emp, {twenty} WHERE 1"),
        ] {
            assert_eq!(count(&mut tables, &mut limits, &sql), Ok(0), "{limit}");
        }
        // The SELECTs added nothing to the count: one that reads the whole limit works.
        if limit == 1000 {
            assert_eq!(
                count(&mut tables, &mut limits, "SELECT 1 FROM d, d, d"),
                Ok(1000)
            );
        }
    }
    // With no limit too.
    let sql = format!("SELECT 1 FROM {twenty}, emp");
    assert_eq!(count(&mut tables, &mut Limits::default(), &sql), Ok(0));
}

// A finding of the review of ticket #79: with the largest limit, a product that does not
// fit 64 bits was not above the limit, and the SELECT started to read. Before the fix,
// the first SELECT of this test does not end.
#[test]
fn product_that_does_not_fit_is_above_the_largest_limit() {
    let mut tables = ten_and_six();
    let mut limits = Limits {
        combination_limit: Some(u64::MAX),
        ..Limits::default()
    };
    let from = vec!["d"; 24].join(", ");
    assert_eq!(
        count(&mut tables, &mut limits, &format!("SELECT 1 FROM {from}")),
        Err("too many row combinations: this SELECT reads more than \
             18446744073709551615, the statements before it read 0, and the limit is \
             18446744073709551615"
            .to_string())
    );
    // It added nothing to the count, so a SELECT that fits still works.
    assert_eq!(count(&mut tables, &mut limits, "SELECT 1 FROM d"), Ok(10));
}

#[test]
fn result_row_limit_stops_a_select_at_the_first_row_above_it() {
    let mut tables = ten_and_six();
    let mut limits = Limits {
        result_row_limit: Some(10),
        ..Limits::default()
    };
    let too_many = Err("the result has more than 10 rows".to_string());
    for (sql, want) in [
        ("SELECT a FROM d", Ok(10)),
        ("SELECT a, b FROM d, s", too_many.clone()),
        ("SELECT a, b FROM d, s WHERE a = b", Ok(6)),
        ("SELECT a, b FROM d, s WHERE b < 2", too_many.clone()),
        // DISTINCT counts the rows of the result, not the rows that it reads.
        ("SELECT DISTINCT a FROM d, s", Ok(10)),
        ("SELECT DISTINCT a + b FROM d, s", too_many.clone()),
        ("SELECT 1", Ok(1)),
    ] {
        assert_eq!(count(&mut tables, &mut limits, sql), want, "{sql}");
    }
    // The row 11 is the error, so the SELECT did not compute the rows after it: the
    // row 12 has `a = 1` and `b = 5`, and its sum is an integer overflow.
    let sql = "SELECT 9223372036854775797 + (a * 6 + b) FROM d, s";
    assert_eq!(count(&mut tables, &mut limits, sql), too_many);
    assert_eq!(
        count(&mut tables, &mut Limits::default(), sql),
        Err("integer overflow".to_string())
    );
    let mut none = Limits {
        result_row_limit: Some(0),
        ..Limits::default()
    };
    let no_rows = Err("the result has more than 0 rows".to_string());
    assert_eq!(count(&mut tables, &mut none, "SELECT 1"), no_rows);
    assert_eq!(count(&mut tables, &mut none, "SELECT a FROM d"), no_rows);
    assert_eq!(
        count(&mut tables, &mut none, "SELECT a FROM d WHERE 0"),
        Ok(0)
    );
}

// Ticket #205, the review of its pull request. A correlated subquery with a `LIMIT` on a table
// with an `INTEGER PRIMARY KEY` runs its plan once for each row of the query around it. The
// plan makes the order of the key in its first run, and each other run reads it: the two
// calls of `Plan::key_orders` give the same list. The rows are those of SQLite 3.46.1, file
// `.yt/cs2.sql` of the section `same_order` of `docs/sqlite-measurements.md`. The outer
// query has no `LIMIT`, so its `ORDER BY o.id` gives the order of SQLite to its rows.
#[test]
fn plan_makes_the_order_of_the_key_one_time_for_each_run_of_a_subquery() {
    let mut tables = Vec::new();
    for sql in [
        "CREATE TABLE p(id INTEGER PRIMARY KEY, v INTEGER)",
        "INSERT INTO p VALUES (3, 9), (1, 7), (2, 8), (-4, 5)",
    ] {
        assert_eq!(run(&mut tables, sql), "");
    }
    for (sql, want) in [
        (
            "SELECT (SELECT i.v + o.v FROM p AS i LIMIT 1) FROM p AS o ORDER BY o.id",
            "10 | 12 | 13 | 14",
        ),
        (
            "SELECT (SELECT i.id FROM p AS i WHERE i.id > o.id LIMIT 1 OFFSET 1) FROM p AS o \
             ORDER BY o.id",
            "2 | 3 | NULL | NULL",
        ),
        (
            "SELECT o.id, (SELECT i.v * 10 + o.v FROM p AS i LIMIT 1 OFFSET 2) FROM p AS o \
             ORDER BY o.id",
            "-4,85 | 1,87 | 2,88 | 3,89",
        ),
        (
            "SELECT o.id FROM p AS o WHERE EXISTS (SELECT 1 FROM p AS i WHERE i.id < o.id \
             LIMIT 1 OFFSET 1) ORDER BY o.id",
            "2 | 3",
        ),
    ] {
        assert_eq!(run(&mut tables, sql), want, "{sql}");
    }
    let tokens = crate::lexer::lex("SELECT v FROM p LIMIT 1").map_err(|error| error.to_string());
    let mut parser = Parser::new(tokens.expect("the statement is read"));
    parser.database = Some(&tables);
    let plan = Plan::prepare(parser, &tables, &|_| Ok(())).map_err(|error| error.to_string());
    let plan = plan.expect("the statement is prepared");
    let picked = plan.picked.as_deref().unwrap_or_default();
    let first = plan.key_orders(picked).map_err(|error| error.to_string());
    let first = first.expect("the key is an integer");
    assert_eq!(first, [Some(vec![3, 1, 2, 0])]);
    let mut limits = Limits::default();
    for _ in 0..2 {
        assert!(plan.run(&mut limits, &[], Need::Each).is_ok());
    }
    let second = plan.key_orders(picked).map_err(|error| error.to_string());
    assert!(std::ptr::eq(first, second.expect("the key is an integer")));
}

// Ticket #103. A statement with two errors gives the one that the engine of before the
// expression tree gave. A name that is no column is an error before an error of arithmetic,
// also when the name is after it, and so is an error of the syntax.
#[test]
fn statement_with_two_errors_gives_the_same_one() {
    let overflow = "9223372036854775807 + 1";
    let aggregate =
        "error: the aggregate function MAX is not supported in a statement with a table";
    let no_column = "error: no such column: nosuch";
    let text = "error: text in a column of the type INTEGER or FLOAT is not supported";
    let mut tables = tables();
    for (sql, want) in [
        (
            format!("SELECT {overflow} FROM t"),
            "error: integer overflow",
        ),
        (format!("SELECT {overflow} FROM emp"), ""),
        (format!("SELECT nosuch, {overflow} FROM t"), no_column),
        (format!("SELECT {overflow}, nosuch FROM t"), no_column),
        (format!("SELECT {overflow} + nosuch FROM t"), no_column),
        (format!("SELECT {overflow} FROM t WHERE nosuch"), no_column),
        (
            format!("SELECT {overflow} FROM emp WHERE nosuch"),
            no_column,
        ),
        (
            format!("SELECT a FROM t WHERE {overflow} = nosuch"),
            no_column,
        ),
        (
            format!("SELECT {overflow} + FROM t"),
            "error: unsupported syntax at Word(\"FROM\")",
        ),
        (
            format!("SELECT {overflow} FROM t junk junk"),
            "error: unsupported syntax at Word(\"junk\")",
        ),
        (
            format!("SELECT {overflow} FROM t WHERE 1 2"),
            "error: unsupported syntax at Integer(2)",
        ),
        (
            format!("SELECT a FROM t WHERE {overflow} +"),
            "error: unexpected end of the statement",
        ),
        (
            format!("SELECT {overflow}, MAX(a) FROM t"),
            "error: integer overflow",
        ),
        // The tables of the `FROM` are read before the items, and the items before the `WHERE`.
        (
            "SELECT + FROM nosuch".to_string(),
            "error: no such table: nosuch",
        ),
        ("SELECT nosuch FROM t WHERE MAX(a)".to_string(), no_column),
        ("SELECT MAX(a) FROM t WHERE nosuch".to_string(), no_column),
        // Since ticket #108 an aggregate function in an item is no error, so the error is
        // the one of its argument.
        (
            "SELECT MAX(+) FROM t".to_string(),
            "error: unsupported syntax at RightParen",
        ),
        ("SELECT MAX(nosuch) FROM t".to_string(), no_column),
        ("SELECT nosuch + MAX(a) FROM t".to_string(), no_column),
        // In an INSERT, an error of the syntax or of the names is before an error of
        // arithmetic, and that is before a text value in a column of the type INTEGER.
        (
            format!("INSERT INTO t VALUES({overflow}, 1 2)"),
            "error: unsupported syntax at Integer(2)",
        ),
        (
            format!("INSERT INTO t VALUES({overflow}, a)"),
            "error: unsupported syntax at Word(\"a\")",
        ),
        (
            format!("INSERT INTO t VALUES({overflow}, 2), (1)"),
            "error: table t has 2 columns but 1 values were supplied",
        ),
        (
            format!("INSERT INTO t VALUES({overflow}, 'a')"),
            "error: integer overflow",
        ),
        (
            format!("INSERT INTO t VALUES({overflow}, 2)"),
            "error: integer overflow",
        ),
        ("INSERT INTO t VALUES('a', 1)".to_string(), text),
        (
            "INSERT INTO t VALUES('a', +)".to_string(),
            "error: unsupported syntax at RightParen",
        ),
        ("INSERT INTO t VALUES('a', MAX(1))".to_string(), aggregate),
        ("INSERT INTO t VALUES(MAX(1), 'a')".to_string(), aggregate),
        (
            "INSERT INTO t VALUES(1, 2, 3), (+)".to_string(),
            "error: table t has 2 columns but 3 values were supplied",
        ),
        (
            "INSERT INTO nosuch VALUES(+)".to_string(),
            "error: no such table: nosuch",
        ),
    ] {
        assert_eq!(run(&mut tables, &sql), want, "{sql}");
    }
    // No statement of the list added a row.
    assert_eq!(run(&mut tables, "SELECT * FROM t"), "1,2 | 3,NULL");
}

// Ticket #103, review finding 1. The parser reads the values of an INSERT to the end of the
// statement, or to its first error, and computes no value: it gives the trees.
// `value_lists` gives the number of trees that it read in each list, and its error.
#[test]
fn parser_reads_the_values_of_an_insert_and_computes_none() {
    fn parsed(values: &str) -> (Vec<usize>, String) {
        let mut parser = Parser::new(crate::lexer::lex(values).unwrap());
        let mut lists = Vec::new();
        let error = match parser.value_lists("t", 2, &mut lists) {
            Ok(()) => String::new(),
            Err(error) => error.to_string(),
        };
        (lists.iter().map(Vec::len).collect(), error)
    }
    // A real value and an overflow are no errors of the parser.
    assert_eq!(
        parsed("(CAST(1 AS REAL), 2), (9223372036854775807 + 1, NULL)"),
        (vec![2, 2], String::new())
    );
    // The parser reads past a real value to the error of the syntax, and it gives that
    // error. `insert` gives it too: a real value is no error since ticket #114.
    assert_eq!(
        parsed("(CAST(1 AS REAL), 1 2)"),
        (vec![2], "unsupported syntax at Integer(2)".to_string())
    );
    assert_eq!(
        parsed("(1, 2), (CAST(1 AS REAL)), (3, 4)"),
        (
            vec![2, 1],
            "table t has 2 columns but 1 values were supplied".to_string()
        )
    );
    // The value with the error is in no list.
    assert_eq!(
        parsed("(1, MAX(1))").0,
        vec![1],
        "an aggregate function in a value"
    );
    assert_eq!(parsed("(1, 2) junk").0, vec![2]);
    let mut tables = tables();
    for (sql, want) in [
        (
            "INSERT INTO t VALUES(CAST(1 AS REAL), 1 2)",
            "error: unsupported syntax at Integer(2)",
        ),
        (
            "INSERT INTO t VALUES(1, 2), (CAST(1 AS REAL)), (3, 4)",
            "error: table t has 2 columns but 1 values were supplied",
        ),
        (
            "INSERT INTO t VALUES(1, 2), (CAST(1 AS REAL), 3) junk",
            "error: unsupported syntax at Word(\"junk\")",
        ),
    ] {
        assert_eq!(run(&mut tables, sql), want, "{sql}");
    }
    // A real value after the error of the parser is not computed.
    assert_eq!(
        run(&mut tables, "INSERT INTO t VALUES(1), (CAST(1 AS REAL), 2)"),
        "error: table t has 2 columns but 1 values were supplied"
    );
    assert_eq!(run(&mut tables, "SELECT * FROM t"), "1,2 | 3,NULL");
}

#[test]
fn records_of_the_select_test_file() {
    // The tables of `tests/slt/random/select/slt_good_0.test` and its records at the
    // lines 84, 2138, 2701, 4626, 7647, 8299 and 14110. The values are those of the
    // file. The file sorts them, and here they are in the order of the rows.
    let mut tables = Vec::new();
    for sql in [
        "CREATE TABLE tab0(col0 INTEGER, col1 INTEGER, col2 INTEGER)",
        "CREATE TABLE tab1(col0 INTEGER, col1 INTEGER, col2 INTEGER)",
        "CREATE TABLE tab2(col0 INTEGER, col1 INTEGER, col2 INTEGER)",
        "INSERT INTO tab0 VALUES(89,91,82)",
        "INSERT INTO tab0 VALUES(35,97,1)",
        "INSERT INTO tab0 VALUES(24,86,33)",
        "INSERT INTO tab1 VALUES(64,10,57)",
        "INSERT INTO tab1 VALUES(3,26,54)",
        "INSERT INTO tab1 VALUES(80,13,96)",
        "INSERT INTO tab2 VALUES(7,31,27)",
        "INSERT INTO tab2 VALUES(79,17,38)",
        "INSERT INTO tab2 VALUES(78,59,26)",
    ] {
        assert_eq!(run(&mut tables, sql), "", "{sql}");
    }
    for (sql, want) in [
        (
            "SELECT - col2 / - col0 - + 69 AS col0 FROM tab1 AS cor0",
            "-69 | -51 | -68",
        ),
        ("SELECT 21 * col0 + 85 FROM tab1", "1429 | 148 | 1765"),
        (
            "SELECT DISTINCT col0 * tab1.col0 FROM tab1",
            "4096 | 9 | 6400",
        ),
        (
            "SELECT DISTINCT ( + 52 ) * + cor0.col0 AS col2 FROM tab0, tab1 AS cor0",
            "3328 | 156 | 4160",
        ),
        ("SELECT * FROM tab1 WHERE NULL NOT IN ( col0 * col0 )", ""),
        (
            "SELECT - col0 FROM tab0 WHERE - col2 < col2 / col0",
            "-89 | -35 | -24",
        ),
        (
            "SELECT ALL col0 * - col1 + + col2 - + col1 * + col1 FROM tab0 WHERE - col0 <> \
             col0 + + col2",
            "-16298 | -12803 | -9427",
        ),
    ] {
        assert_eq!(run(&mut tables, sql), want, "{sql}");
    }
}
