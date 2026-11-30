use super::super::testing::check;

/// The statements that make the tables of the measurements of the section `mod aggregate`.
const TABLES: [(&str, &str); 7] = [
    ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
    ("CREATE TABLE f(x FLOAT, y INTEGER)", ""),
    ("CREATE TABLE emp(a INTEGER)", ""),
    ("CREATE TABLE n(a INTEGER)", ""),
    ("INSERT INTO t VALUES(1,2),(3,NULL),(3,4)", ""),
    ("INSERT INTO f VALUES(1.5,1),(2.5,2),(NULL,3)", ""),
    ("INSERT INTO n VALUES(NULL),(NULL)", ""),
];

/// Checks each statement against its result, on the tables of `TABLES`.
fn on_tables(cases: &[(&str, &str)]) {
    let mut all = TABLES.to_vec();
    all.extend_from_slice(cases);
    check(&all);
}

// The expected results of this module follow the measurements of SQLite 3.46.1 in the
// sections `mod aggregate` and `Sum` of `docs/sqlite-measurements.md`, except where a
// comment says that SQLite gives a value.
#[test]
fn aggregate_functions_give_one_row_over_the_rows_that_the_where_keeps() {
    on_tables(&[
        (
            "SELECT COUNT(*), COUNT(a), COUNT(b), SUM(a), MIN(a), MAX(a), AVG(a) FROM t",
            "3,3,2,7,1,3,2.3333333333333335",
        ),
        (
            "SELECT SUM(x), AVG(x), MIN(x), MAX(x) FROM f",
            "4.0,2.0,1.5,2.5",
        ),
        ("SELECT count(*) FROM t, t AS u", "9"),
        ("SELECT SUM(t.a + u.a) FROM t, t AS u WHERE t.a < u.a", "8"),
        ("SELECT COUNT(*) FROM t WHERE a = 100", "0"),
        ("SELECT MAX(b), MIN(b) FROM t WHERE a = 3", "4,4"),
        ("SELECT ALL SUM(a) FROM t", "7"),
        ("SELECT DISTINCT SUM(a), SUM(a) FROM t", "7,7"),
        ("SELECT SUM(a) AS s, MAX(a) m FROM t", "7,3"),
    ]);
}

#[test]
fn no_row_gives_one_row_with_zero_for_count_and_null_for_the_others() {
    let none = "0,0,NULL,NULL,NULL,NULL";
    on_tables(&[
        (
            "SELECT COUNT(*), COUNT(a), SUM(a), MIN(a), MAX(a), AVG(a) FROM emp",
            none,
        ),
        (
            "SELECT COUNT(*), COUNT(a), SUM(a), MIN(a), MAX(a), AVG(a) FROM t WHERE 0",
            none,
        ),
        (
            "SELECT COUNT(*), COUNT(t.a), SUM(t.a), MIN(t.a), MAX(t.a), AVG(t.a) FROM t, emp",
            none,
        ),
        // Only NULL values.
        (
            "SELECT COUNT(*), COUNT(a), SUM(a), MIN(a), MAX(a), AVG(a) FROM n",
            "2,0,NULL,NULL,NULL,NULL",
        ),
        (
            "SELECT SUM(CAST(a AS REAL)), AVG(CAST(a AS REAL)) FROM emp",
            "NULL,NULL",
        ),
        // An item with no aggregate function and no column is computed one time.
        ("SELECT 5, COUNT(*) FROM emp", "5,0"),
        ("SELECT 5 + COUNT(*) FROM emp", "5"),
        // With no aggregate function, a table with no row gives no row.
        ("SELECT 5 FROM emp", ""),
    ]);
}

#[test]
fn distinct_counts_each_value_one_time_and_no_null() {
    on_tables(&[
        (
            "SELECT COUNT(DISTINCT a), SUM(DISTINCT a), AVG(DISTINCT a), MIN(DISTINCT a), \
             MAX(DISTINCT a), COUNT(ALL a), SUM(ALL a) FROM t",
            "2,4,2.0,1,3,3,7",
        ),
        (
            "SELECT COUNT(DISTINCT b), SUM(DISTINCT b), COUNT(DISTINCT a) FROM t",
            "2,6,2",
        ),
        (
            "SELECT COUNT(DISTINCT a), SUM(DISTINCT a), AVG(DISTINCT a) FROM n",
            "0,NULL,NULL",
        ),
        ("SELECT COUNT(DISTINCT t.a) FROM t, t AS u", "2"),
    ]);
}

#[test]
fn item_is_an_expression_around_aggregate_functions() {
    on_tables(&[
        ("SELECT - COUNT(*) * 2 + MAX(a) FROM t", "-3"),
        (
            "SELECT COALESCE(SUM(a), 0), COALESCE(MAX(a), 0) FROM emp",
            "0,0",
        ),
        (
            "SELECT CASE WHEN COUNT(*) > 2 THEN MIN(a) ELSE MAX(a) END FROM t",
            "1",
        ),
        (
            "SELECT CAST(AVG(a) AS INTEGER), SUM(a) IN (7, 8) FROM t",
            "2,1",
        ),
        ("SELECT MAX(a) BETWEEN MIN(a) AND COUNT(*) FROM t", "1"),
        ("SELECT COUNT(*) + COUNT(*), NOT COUNT(*) FROM t", "6,0"),
    ]);
}

#[test]
fn sum_and_avg_follow_the_types_of_sqlite() {
    check(&[
        ("CREATE TABLE big(a INTEGER)", ""),
        ("INSERT INTO big VALUES(9223372036854775807),(1)", ""),
        ("SELECT SUM(a) FROM big", "error: integer overflow"),
        ("SELECT SUM(DISTINCT a) FROM big", "error: integer overflow"),
        ("SELECT AVG(a) FROM big", "4.611686018427388e18"),
        ("SELECT SUM(a) FROM big WHERE a > 1", "9223372036854775807"),
        (
            "SELECT SUM(a - 9223372036854775806) FROM big",
            "-9223372036854775804",
        ),
        // The real sum has a correction term: a plain sum gives 0.0 here.
        ("CREATE TABLE m(a FLOAT, k INTEGER)", ""),
        (
            "INSERT INTO m VALUES(1.0, 1),(9223372036854775807, 2),(-9223372036854775807, 3)",
            "",
        ),
        ("SELECT SUM(a), SUM(a) = 1.0 FROM m", "1.0,1"),
        (
            "SELECT AVG(a) * 3 = 1.0, AVG(a) FROM m",
            "1,0.3333333333333333",
        ),
        // An integer and a real number: the sum is real, and a large integer is cut in two.
        ("CREATE TABLE mix(a INTEGER)", ""),
        ("INSERT INTO mix VALUES(9007199254740993),(0.5)", ""),
        (
            "SELECT CAST(SUM(a) AS INTEGER), CAST(AVG(a) * 2 AS INTEGER) FROM mix",
            "9007199254740994,9007199254740994",
        ),
        ("CREATE TABLE mix2(a INTEGER)", ""),
        ("INSERT INTO mix2 VALUES(0.5),(9007199254740993)", ""),
        (
            "SELECT CAST(SUM(a) AS INTEGER) FROM mix2",
            "9007199254740994",
        ),
        // A real value after an integer overflow: the sum is a real number and no error.
        ("CREATE TABLE mix3(a INTEGER)", ""),
        (
            "INSERT INTO mix3 VALUES(9223372036854775807),(9223372036854775807),(0.5)",
            "",
        ),
        ("SELECT SUM(a) FROM mix3", "1.8446744073709552e19"),
        ("SELECT AVG(a) FROM mix3", "6.148914691236517e18"),
        ("CREATE TABLE mix4(a INTEGER)", ""),
        ("INSERT INTO mix4 VALUES(1),(1.5),(2)", ""),
        ("SELECT SUM(a), MIN(a), MAX(a) FROM mix4", "4.5,1,2"),
        // The first one of two equal values stays: an integer or a real number.
        (
            "SELECT MIN(CASE WHEN k = 1 THEN 1 ELSE CAST(1 AS REAL) END), \
             MIN(CASE WHEN k = 3 THEN 1 ELSE CAST(1 AS REAL) END), \
             MAX(CASE WHEN k = 1 THEN 1 ELSE CAST(1 AS REAL) END), \
             MAX(CASE WHEN k = 3 THEN 1 ELSE CAST(1 AS REAL) END) FROM m",
            "1,1.0,1,1.0",
        ),
        (
            "SELECT SUM(DISTINCT CASE WHEN k = 1 THEN 1 ELSE CAST(1 AS REAL) END), \
             SUM(DISTINCT CASE WHEN k = 3 THEN 1 ELSE CAST(1 AS REAL) END), \
             COUNT(DISTINCT CASE WHEN k = 1 THEN 1 ELSE CAST(1 AS REAL) END) FROM m",
            "1,1.0,1",
        ),
    ]);
}

#[test]
fn aggregate_function_in_another_place_is_an_error() {
    let column = "error: a column outside an aggregate function is not supported in a SELECT \
                  with an aggregate function";
    let in_where = "error: the aggregate function MAX is not supported in a statement with a table";
    on_tables(&[
        // SQLite gives a value of one row for the next five.
        ("SELECT a, COUNT(*) FROM t", column),
        ("SELECT a + COUNT(*) FROM t", column),
        ("SELECT MAX(a), b FROM t", column),
        ("SELECT *, COUNT(*) FROM t", column),
        ("SELECT a, COUNT(*) FROM emp", column),
        // SQLite gives "misuse of aggregate function MAX()" and "misuse of aggregate: COUNT()".
        ("SELECT a FROM t WHERE MAX(a) > 0", in_where),
        (
            "SELECT COUNT(*) FROM t WHERE COUNT(*) > 0",
            "error: the aggregate function COUNT is not supported in a statement with a table",
        ),
        (
            "SELECT MAX(COUNT(*)) FROM t",
            "error: misuse of aggregate function COUNT",
        ),
        (
            "SELECT SUM(MAX(a)) FROM t",
            "error: misuse of aggregate function MAX",
        ),
        (
            "SELECT SUM() FROM t",
            "error: unsupported syntax at RightParen",
        ),
        (
            "SELECT SUM(a, b) FROM t",
            "error: wrong number of arguments to function SUM",
        ),
        (
            "SELECT SUM(a) FROM t WHERE nosuch",
            "error: no such column: nosuch",
        ),
        (
            "SELECT SUM(nosuch) FROM emp",
            "error: no such column: nosuch",
        ),
        // SQLite gives a value for the rest: a real number after an integer overflow, the
        // rows of the scalar `MAX`, 3 for `COUNT()`, and one row with `HAVING`.
        (
            "SELECT 9223372036854775807 + 1, MAX(a) FROM t",
            "error: integer overflow",
        ),
        (
            "SELECT MAX(a) + 9223372036854775807 FROM t",
            "error: integer overflow",
        ),
        (
            "SELECT MAX(a, b) FROM t",
            "error: the function MAX with more than one argument is not supported",
        ),
        (
            "SELECT COUNT() FROM t",
            "error: unsupported syntax at RightParen",
        ),
        (
            "SELECT COUNT(*) FROM t HAVING COUNT(*) > 1",
            "error: unsupported syntax at Word(\"HAVING\")",
        ),
    ]);
    // A text value in the argument. SQLite gives 2 and `b`.
    check(&[
        ("CREATE TABLE s(x TEXT)", ""),
        ("INSERT INTO s VALUES('a'),('b')", ""),
        ("SELECT COUNT(*) FROM s", "2"),
        (
            "SELECT COUNT(x) FROM s",
            "error: text in an expression is not supported",
        ),
        (
            "SELECT MAX(x) FROM s",
            "error: text in an expression is not supported",
        ),
    ]);
}

// The arguments of the aggregate functions of one item are computed from the left, so a
// statement with two errors gives the one of the left argument. SQLite gives a value for
// each of these: a text in `SUM` counts as 0.0, and the integer overflow gives a real number.
#[test]
fn error_of_the_left_aggregate_function_comes_first() {
    let text = "error: text in an expression is not supported";
    let overflow = "error: integer overflow";
    check(&[
        ("CREATE TABLE s(x TEXT, n INTEGER)", ""),
        ("INSERT INTO s VALUES('a', 9223372036854775807)", ""),
        ("SELECT SUM(x) + SUM(n + 1) FROM s", text),
        ("SELECT SUM(n + 1) + SUM(x) FROM s", overflow),
        ("SELECT COALESCE(MAX(x), MIN(n + 1), 0) FROM s", text),
        ("SELECT COALESCE(MAX(n + 1), MIN(x), 0) FROM s", overflow),
        (
            "SELECT CASE WHEN COUNT(x) THEN 1 ELSE COUNT(n + 1) END FROM s",
            text,
        ),
        ("SELECT SUM(x), SUM(n + 1) FROM s", text),
        ("SELECT SUM(n + 1), SUM(x) FROM s", overflow),
    ]);
}

#[test]
fn select_without_from_sees_one_value_as_before() {
    check(&[
        ("CREATE TABLE t(a INTEGER)", ""),
        ("INSERT INTO t VALUES(1),(2)", ""),
        (
            "SELECT COUNT(*), COUNT(NULL), MAX(3), SUM(DISTINCT 4), AVG(1)",
            "1,0,3,4,1.0",
        ),
        ("SELECT COUNT(*) FROM t", "2"),
    ]);
}

// The engine keeps no row combination: 100,000 of them with a limit of 1 result row.
#[test]
fn aggregate_runs_in_one_pass() {
    let mut tables = check(&[
        ("CREATE TABLE d(a INTEGER)", ""),
        (
            "INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)",
            "",
        ),
    ]);
    let mut limits = super::super::Limits {
        result_row_limit: Some(1),
        ..Default::default()
    };
    let sql = "SELECT COUNT(*), SUM(x.a), COUNT(DISTINCT x.a + y.a) FROM d x, d y, d, d, d";
    let rows = super::super::execute_one(&mut tables, &mut limits, sql).unwrap();
    assert_eq!(
        format!("{rows:?}"),
        "[[Integer(100000), Integer(450000), Integer(19)]]"
    );
    limits.result_row_limit = Some(0);
    let error = super::super::execute_one(&mut tables, &mut limits, "SELECT COUNT(*) FROM d");
    assert_eq!(
        error.unwrap_err().to_string(),
        "the result has more than 0 rows"
    );
}
