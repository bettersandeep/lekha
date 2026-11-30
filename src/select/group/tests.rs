use super::super::testing::check;

/// The statements that make the tables of the measurements of the section `mod group`.
const TABLES: [(&str, &str); 8] = [
    ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
    ("CREATE TABLE f(x FLOAT, y INTEGER)", ""),
    ("CREATE TABLE emp(a INTEGER)", ""),
    ("CREATE TABLE n(a INTEGER)", ""),
    ("INSERT INTO t VALUES(1,2),(3,NULL),(3,4)", ""),
    ("INSERT INTO f VALUES(1.5,1),(2.5,2),(NULL,3)", ""),
    ("INSERT INTO n VALUES(NULL),(NULL)", ""),
    ("CREATE TABLE s(x TEXT)", ""),
];

/// Checks each statement against its result, on the tables of `TABLES`.
fn on_tables(cases: &[(&str, &str)]) {
    let mut all = TABLES.to_vec();
    all.extend_from_slice(cases);
    check(&all);
}

// The expected rows of this module follow the measurements of SQLite 3.46.1 in the sections
// `mod group`, `Parser::group_by` and `Groups` of `docs/sqlite-measurements.md`, except where
// a comment says that SQLite gives a value. The order of the groups is the order of this
// engine: SQLite gives the group of NULL first.
#[test]
fn group_by_gives_one_row_for_each_group() {
    on_tables(&[
        ("SELECT a FROM t GROUP BY a", "1 | 3"),
        ("SELECT a, b FROM t GROUP BY a, b", "1,2 | 3,NULL | 3,4"),
        ("SELECT b FROM t GROUP BY b", "2 | NULL | 4"),
        ("SELECT t.a FROM t GROUP BY t.a", "1 | 3"),
        ("SELECT a FROM t AS z GROUP BY z.a", "1 | 3"),
        ("SELECT a FROM t GROUP BY t.a", "1 | 3"),
        ("select T.A from t group by A", "1 | 3"),
        ("SELECT a FROM t GROUP BY a, a", "1 | 3"),
        ("SELECT a + 1, 5 FROM t GROUP BY a", "2,5 | 4,5"),
        ("SELECT * FROM t GROUP BY a, b", "1,2 | 3,NULL | 3,4"),
        ("SELECT * FROM t GROUP BY b, a", "1,2 | 3,NULL | 3,4"),
        (
            "SELECT t.*, a FROM t GROUP BY a, b",
            "1,2,1 | 3,NULL,3 | 3,4,3",
        ),
        ("SELECT 5 FROM t GROUP BY a", "5 | 5"),
        // NULL is one group, and a real number is a value of a group.
        ("SELECT a FROM n GROUP BY a", "NULL"),
        ("SELECT x FROM f GROUP BY x", "1.5 | 2.5 | NULL"),
        // Two tables.
        ("SELECT t.a FROM t, t AS u GROUP BY t.a", "1 | 3"),
        (
            "SELECT u.b, t.a FROM t, t AS u WHERE u.b IS NOT NULL GROUP BY t.a, u.b",
            "2,1 | 4,1 | 2,3 | 4,3",
        ),
        (
            "SELECT t.a FROM t, f WHERE t.a = f.y AND f.y > 0 GROUP BY t.a",
            "1 | 3",
        ),
    ]);
}

#[test]
fn no_row_after_the_where_gives_no_row() {
    on_tables(&[
        ("SELECT a FROM emp GROUP BY a", ""),
        ("SELECT a FROM t WHERE 0 GROUP BY a", ""),
        ("SELECT 5 FROM emp GROUP BY a", ""),
        ("SELECT t.a FROM t, emp GROUP BY t.a", ""),
        ("SELECT a FROM t WHERE b = 4 GROUP BY a", "3"),
    ]);
}

#[test]
fn having_keeps_the_groups_for_which_it_is_true() {
    on_tables(&[
        ("SELECT a FROM t GROUP BY a HAVING a > 1", "3"),
        ("SELECT a FROM t GROUP BY a HAVING NULL", ""),
        ("SELECT a FROM t GROUP BY a HAVING 0", ""),
        ("SELECT a FROM t GROUP BY a HAVING 7", "1 | 3"),
        ("SELECT a FROM t GROUP BY a HAVING NOT NULL IS NULL", ""),
        ("SELECT 5 FROM t GROUP BY a HAVING t.a = 1", "5"),
        ("SELECT a FROM t GROUP BY a, b HAVING b IS NULL", "3"),
        (
            "SELECT cor0.a FROM t AS cor0 GROUP BY cor0.a HAVING NOT NULL = + cor0.a",
            "",
        ),
        // A HAVING with no GROUP BY stays an error. SQLite gives one too for these.
        (
            "SELECT a FROM t HAVING a > 1",
            "error: unsupported syntax at Word(\"HAVING\")",
        ),
        (
            "SELECT a FROM t HAVING 1 GROUP BY a",
            "error: unsupported syntax at Word(\"HAVING\")",
        ),
    ]);
}

#[test]
fn distinct_removes_equal_rows_after_the_groups() {
    on_tables(&[
        ("SELECT DISTINCT 5 FROM t GROUP BY a", "5"),
        ("SELECT DISTINCT a / 3 FROM t GROUP BY a", "0 | 1"),
        ("SELECT DISTINCT a FROM t GROUP BY a, b", "1 | 3"),
        ("SELECT ALL a FROM t GROUP BY a, b", "1 | 3 | 3"),
    ]);
}

#[test]
fn forms_that_sqlite_runs_are_errors() {
    let column = "error: a column that is not in the GROUP BY is not supported";
    on_tables(&[
        // SQLite gives a value of one row of the group.
        ("SELECT b FROM t GROUP BY a", column),
        ("SELECT * FROM t GROUP BY a", column),
        ("SELECT a + b FROM t GROUP BY a", column),
        (
            "SELECT COALESCE(3, 40 * z.a) FROM t AS z GROUP BY z.b",
            column,
        ),
        ("SELECT a FROM t GROUP BY a HAVING b > 1", column),
        ("SELECT b FROM emp GROUP BY a", "error: no such column: b"),
        ("SELECT t.b FROM t, emp GROUP BY t.a", column),
        // An aggregate function next to a column that is no term.
        ("SELECT b, COUNT(*) FROM t GROUP BY a", column),
        ("SELECT MAX(b), MIN(b), b FROM t GROUP BY a", column),
        ("SELECT a FROM t GROUP BY a HAVING COUNT(*) > b", column),
        ("SELECT COUNT(*), t.b FROM t, emp GROUP BY t.a", column),
        // An alias in a larger term, and a column that is in a term and is not the term.
        (
            "SELECT a AS z FROM t GROUP BY z + 1",
            "error: no such column: z",
        ),
        (
            "SELECT a AS z FROM t GROUP BY z + 0",
            "error: no such column: z",
        ),
        ("SELECT a FROM t GROUP BY a + 1", column),
        ("SELECT b FROM t GROUP BY (a)", column),
        ("SELECT a FROM t GROUP BY - a", column),
        // A text value in a term.
        ("INSERT INTO s VALUES('a'),('b')", ""),
        (
            "SELECT x FROM s GROUP BY x",
            "error: text in an expression is not supported",
        ),
        // No FROM.
        (
            "SELECT 1 GROUP BY 1",
            "error: unsupported syntax at Word(\"GROUP\")",
        ),
    ]);
}

#[test]
fn errors_of_sqlite_are_errors() {
    on_tables(&[
        (
            "SELECT a FROM t GROUP BY nosuch",
            "error: no such column: nosuch",
        ),
        (
            "SELECT a FROM t, t AS u GROUP BY a",
            "error: ambiguous column name: a",
        ),
        (
            "SELECT a FROM t GROUP BY",
            "error: unexpected end of the statement",
        ),
        (
            "SELECT a FROM t GROUP a",
            "error: unsupported syntax at Word(\"a\")",
        ),
        (
            "SELECT a FROM t GROUP BY a,",
            "error: unexpected end of the statement",
        ),
        (
            "SELECT a FROM t GROUP BY a HAVING",
            "error: unexpected end of the statement",
        ),
        (
            "SELECT a FROM t GROUP BY a HAVING 1 2",
            "error: unsupported syntax at Integer(2)",
        ),
        (
            "SELECT a FROM t GROUP BY a HAVING nosuch",
            "error: no such column: nosuch",
        ),
        (
            "SELECT a FROM t GROUP BY a HAVING MAX(COUNT(*))",
            "error: misuse of aggregate function COUNT",
        ),
        (
            "SELECT a FROM t GROUP BY a WHERE a > 1",
            "error: unsupported syntax at Word(\"WHERE\")",
        ),
        // The errors of the items come first, also for a table with no row.
        (
            "SELECT nosuch FROM emp GROUP BY a",
            "error: no such column: nosuch",
        ),
    ]);
}

/// The tables `g`, `m` and `gm` of the measurements of ticket #154, in the sections
/// `mod group`, `Parser::group_by`, `Groups` and `Bare` of `docs/sqlite-measurements.md`.
const TABLES_154: [(&str, &str); 6] = [
    ("CREATE TABLE g(a INTEGER, b INTEGER, c INTEGER)", ""),
    (
        "INSERT INTO g VALUES(1,5,10),(1,5,20),(2,7,30),(2,3,40),(2,3,50),(NULL,1,60),\
         (NULL,NULL,70),(4,NULL,80),(4,NULL,90)",
        "",
    ),
    ("CREATE TABLE m(k INTEGER, v INTEGER, w INTEGER)", ""),
    (
        "INSERT INTO m VALUES(1,5,10),(1,3,20),(1,3,30),(1,5,40),(2,NULL,50),(2,NULL,60),\
         (3,NULL,70),(3,8,80),(3,8,90),(3,1,100),(3,1,110)",
        "",
    ),
    ("CREATE TABLE gm(a INTEGER, b INTEGER)", ""),
    (
        "INSERT INTO gm VALUES(1,1),(1,2),(2,3),(NULL,4),(NULL,5)",
        "",
    ),
];

/// Checks each statement against its result, on the tables of `TABLES` and `TABLES_154`.
fn on_tables_154(cases: &[(&str, &str)]) {
    let mut all = TABLES.to_vec();
    all.extend_from_slice(&TABLES_154);
    all.extend_from_slice(cases);
    check(&all);
}

// Ticket #154. The values are those of SQLite 3.46.1, and the groups are in the order of this
// engine: the order of the first row of each group. SQLite gives the group of NULL first.
#[test]
fn aggregate_function_is_over_the_rows_of_each_group() {
    on_tables_154(&[
        (
            "SELECT a, COUNT(*), COUNT(b), SUM(b), MIN(b), MAX(b), AVG(b) FROM g GROUP BY a",
            "1,2,2,10,5,5,5.0 | 2,3,3,13,3,7,4.333333333333333 | NULL,2,1,1,1,1,1.0 | \
             4,2,0,NULL,NULL,NULL,NULL",
        ),
        (
            "SELECT a, COUNT(DISTINCT b), SUM(DISTINCT b), AVG(DISTINCT b), MIN(DISTINCT b), \
             MAX(DISTINCT b) FROM g GROUP BY a",
            "1,1,5,5.0,5,5 | 2,2,10,5.0,3,7 | NULL,1,1,1.0,1,1 | 4,0,NULL,NULL,NULL,NULL",
        ),
        ("SELECT COUNT(*) FROM g GROUP BY a", "2 | 3 | 2 | 2"),
        (
            "SELECT a + 1, COUNT(*) * 2 + MAX(c) FROM g GROUP BY a",
            "2,24 | 3,56 | NULL,74 | 5,94",
        ),
        // In the `HAVING`.
        ("SELECT a FROM g GROUP BY a HAVING COUNT(*) > 2", "2"),
        (
            "SELECT a, SUM(c) FROM g GROUP BY a HAVING SUM(b) > 9 AND MIN(c) < 20",
            "1,30",
        ),
        (
            "SELECT a, COUNT(*) FROM t GROUP BY a HAVING SUM(b) IS NULL",
            "",
        ),
        // In a term of the `ORDER BY`.
        (
            "SELECT a FROM g GROUP BY a ORDER BY SUM(c) DESC",
            "4 | NULL | 2 | 1",
        ),
        (
            "SELECT a, COUNT(*) FROM g GROUP BY a ORDER BY COUNT(DISTINCT b) DESC, a",
            "2,3 | NULL,2 | 1,2 | 4,2",
        ),
        // No row after the `WHERE` gives no group.
        ("SELECT a, COUNT(*) FROM emp GROUP BY a", ""),
        ("SELECT COUNT(*) FROM g WHERE a > 100 GROUP BY a", ""),
        // Two tables, and a term that is an expression of both.
        (
            "SELECT x.a, COUNT(*) FROM t x, t y GROUP BY x.a ORDER BY 1",
            "1,3 | 3,6",
        ),
        (
            "SELECT x.a + y.a, COUNT(*), SUM(y.b) FROM t x, t y GROUP BY x.a + y.a ORDER BY 1",
            "2,1,2 | 4,4,8 | 6,4,8",
        ),
        // In a subquery.
        (
            "SELECT a, (SELECT COUNT(*) FROM t AS u WHERE u.a = t.a GROUP BY u.a) FROM t",
            "1,1 | 3,2 | 3,2",
        ),
        (
            "SELECT a FROM t WHERE a IN (SELECT a FROM t GROUP BY a HAVING COUNT(*) > 1)",
            "3 | 3",
        ),
        (
            "SELECT EXISTS(SELECT a FROM t GROUP BY a HAVING COUNT(*) > 5), \
             EXISTS(SELECT a FROM t GROUP BY a HAVING COUNT(*) > 1)",
            "0,1",
        ),
    ]);
}

#[test]
fn having_works_with_no_group_by_in_a_select_with_an_aggregate_function() {
    let having = "error: unsupported syntax at Word(\"HAVING\")";
    on_tables(&[
        ("SELECT COUNT(*) FROM t HAVING COUNT(*) > 1", "3"),
        ("SELECT COUNT(*) FROM t HAVING COUNT(*) > 5", ""),
        ("SELECT COUNT(*) FROM emp HAVING COUNT(*) = 0", "0"),
        ("SELECT COUNT(*) FROM emp HAVING 0", ""),
        ("SELECT MAX(a) FROM t HAVING 1", "3"),
        ("SELECT COUNT(*) FROM t HAVING SUM(b) = 6 ORDER BY 1", "3"),
        // With no `FROM`, an aggregate function sees one value.
        ("SELECT COUNT(*) HAVING 1", "1"),
        ("SELECT COUNT(*) HAVING 0", ""),
        ("SELECT MAX(5) HAVING MAX(5) > 4", "5"),
        // An `EXISTS` computes the `HAVING` and no item: the item is an integer overflow.
        (
            "SELECT EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 2) HAVING 0), \
             EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 2) HAVING 1), \
             EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 2) FROM t HAVING 0)",
            "0,1,0",
        ),
        // No aggregate function in an item: SQLite gives "HAVING clause on a non-aggregate
        // query" for each one, also with an aggregate function in the `HAVING`.
        ("SELECT 1 FROM t HAVING COUNT(*) > 1", having),
        ("SELECT 7 FROM t HAVING MAX(a) < 0", having),
        ("SELECT 1 FROM t HAVING 1", having),
        ("SELECT 1 HAVING 1", having),
        ("SELECT 1 HAVING COUNT(*) > 0", having),
    ]);
}

#[test]
fn group_by_term_is_a_number_an_alias_or_an_expression() {
    let first = "error: GROUP BY term 1 out of range - should be between 1 and 1";
    let aggregate = "error: aggregate functions are not allowed in the GROUP BY clause";
    let column = "error: a column that is not in the GROUP BY is not supported";
    on_tables(&[
        // The number of a result column, also with a sign and in parentheses.
        ("SELECT a FROM t GROUP BY 1", "1 | 3"),
        ("SELECT a, b FROM t GROUP BY 2, 1", "1,2 | 3,NULL | 3,4"),
        ("SELECT a FROM t GROUP BY +1", "1 | 3"),
        ("SELECT a FROM t GROUP BY (1)", "1 | 3"),
        ("SELECT a FROM t GROUP BY - -1", "1 | 3"),
        ("SELECT a FROM t GROUP BY 1, 1", "1 | 3"),
        (
            "SELECT *, COUNT(*) FROM t GROUP BY 1, 2",
            "1,2,1 | 3,NULL,1 | 3,4,1",
        ),
        // A number that is out of range is the error of SQLite.
        ("SELECT a FROM t GROUP BY 0", first),
        ("SELECT a FROM t GROUP BY 2", first),
        ("SELECT a FROM t GROUP BY -1", first),
        ("SELECT COUNT(*) FROM t GROUP BY 2147483647", first),
        (
            "SELECT a, b FROM t GROUP BY 1, 3",
            "error: GROUP BY term 2 out of range - should be between 1 and 2",
        ),
        // An alias.
        ("SELECT a AS x FROM t GROUP BY x", "1 | 3"),
        ("SELECT a AS x FROM t GROUP BY (X)", "1 | 3"),
        ("SELECT a + 1 AS x FROM t GROUP BY x", "2 | 4"),
        // Of two result columns with the alias, the first one.
        (
            "SELECT a x, a + 1 x, COUNT(*) FROM t GROUP BY x",
            "1,2,1 | 3,4,2",
        ),
        // A name that is an alias and a column is the column: SQLite gives `(3, 1)`, `(1, 1)`,
        // `(3, 1)` for the first one, and the alias would give two groups here.
        ("SELECT a AS b, COUNT(*) FROM t GROUP BY b", column),
        ("SELECT MAX(b) AS a, a FROM t GROUP BY a", "2,1 | 4,3"),
        // Each other expression.
        ("SELECT a + 1 FROM t GROUP BY a + 1", "2 | 4"),
        ("SELECT (a + 1) * 2 FROM t GROUP BY a + 1", "4 | 8"),
        ("SELECT (A + 1) * 2 FROM t GROUP BY t.a + 1", "4 | 8"),
        ("SELECT a FROM t GROUP BY (a)", "1 | 3"),
        ("SELECT - a FROM t GROUP BY - a", "-1 | -3"),
        // A term that is a constant makes one group, and no group with no row.
        ("SELECT COUNT(*) FROM t GROUP BY 1 + 1", "3"),
        ("SELECT COUNT(*) FROM t GROUP BY 1.0", "3"),
        ("SELECT COUNT(*) FROM t GROUP BY NULL", "3"),
        ("SELECT COUNT(*) FROM t GROUP BY 5 - 4", "3"),
        ("SELECT COUNT(*) FROM t GROUP BY 2147483648", "3"),
        ("SELECT COUNT(*) FROM t GROUP BY 9223372036854775807", "3"),
        ("SELECT COUNT(*) FROM emp GROUP BY 1 + 1", ""),
        // An aggregate function in a term is the error of SQLite, also by a number or an alias.
        ("SELECT a FROM t GROUP BY COUNT(*)", aggregate),
        ("SELECT a FROM t GROUP BY MAX(a)", aggregate),
        ("SELECT a FROM t GROUP BY a + COUNT(*)", aggregate),
        ("SELECT COUNT(*) FROM t GROUP BY 1", aggregate),
        ("SELECT a, COUNT(*) FROM t GROUP BY 2", aggregate),
        ("SELECT COUNT(*) AS c FROM t GROUP BY c", aggregate),
    ]);
}

#[test]
fn bare_column_has_its_value_from_the_row_of_the_one_min_or_max() {
    let outside = "error: a column outside an aggregate function is not supported in a SELECT \
                   with an aggregate function";
    let two = "error: a column outside the MIN or MAX, with two rows that have the minimum or \
               the maximum, is not supported";
    on_tables_154(&[
        ("SELECT MAX(a), b FROM t", "3,NULL"),
        ("SELECT MIN(a), b FROM t", "1,2"),
        // Two rows have the minimum, and two the maximum: the first one in one table.
        ("SELECT MIN(v), w FROM m", "1,100"),
        ("SELECT MAX(v), w FROM m", "8,80"),
        ("SELECT w, MIN(v) FROM m", "100,1"),
        ("SELECT w + 1, MIN(v) + 1 FROM m", "101,2"),
        ("SELECT m.*, MAX(v) FROM m", "3,8,80,8"),
        ("SELECT MIN(DISTINCT a), b FROM t", "1,2"),
        // With `GROUP BY`, in the `HAVING` and in the `ORDER BY`.
        (
            "SELECT k, MIN(v), w FROM m WHERE k <> 2 GROUP BY k",
            "1,3,20 | 3,1,100",
        ),
        (
            "SELECT k, MAX(v), w FROM m WHERE k <> 2 GROUP BY k",
            "1,5,10 | 3,8,80",
        ),
        ("SELECT *, MIN(v) FROM m WHERE k = 1 GROUP BY k", "1,3,20,3"),
        (
            "SELECT k, w FROM m GROUP BY k HAVING MIN(v) > 0",
            "1,20 | 3,100",
        ),
        // An `ORDER BY` term that is the result column with the function is that column.
        (
            "SELECT MIN(v), w FROM m WHERE k = 1 OR k = 3 ORDER BY MIN(v)",
            "1,100",
        ),
        // No row gives NULL, and one row is that row.
        ("SELECT MAX(a), a FROM emp", "NULL,NULL"),
        ("SELECT MIN(v), w FROM m WHERE w = 50", "NULL,50"),
        ("SELECT COALESCE(MAX(v), w) FROM m WHERE w = 50", "50"),
        // Two rows have the minimum and the same value in the column: `t.b` is 2 in each.
        ("SELECT MIN(t.a), t.b FROM t, t AS u", "1,2"),
        // A function with no value: the last row of the group, as in SQLite. Ticket #205.
        ("SELECT MIN(v), w FROM m WHERE k = 2", "NULL,60"),
        (
            "SELECT k, w FROM m GROUP BY k ORDER BY MAX(v)",
            "2,60 | 1,10 | 3,80",
        ),
        // SQLite gives a value for each one from here: 110 and 4 with `DISTINCT`, and 2 for
        // two tables.
        ("SELECT MIN(DISTINCT v), w FROM m", two),
        ("SELECT MAX(DISTINCT a), b FROM t", two),
        ("SELECT MIN(t.a), u.b FROM t, t AS u", two),
        // Another aggregate function: the document does not say which row SQLite takes.
        ("SELECT MAX(v), MIN(v), w FROM m", outside),
        ("SELECT MAX(v), COUNT(*), w FROM m", outside),
        ("SELECT MAX(v), MAX(v), w FROM m", outside),
        ("SELECT MAX(v), w FROM m HAVING MAX(v) > 1", outside),
        ("SELECT MIN(v), w FROM m ORDER BY MIN(v) + 0", outside),
        ("SELECT a, COUNT(*) FROM t", outside),
    ]);
}

// A subquery that names a column of the outer query reads the row of the group: the row of
// the one `MIN` or `MAX`, or a term of the `GROUP BY`. The tables are those of the section
// `mod subquery` of `docs/sqlite-measurements.md`.
#[test]
fn subquery_next_to_an_aggregate_function_reads_the_row_of_the_group() {
    check(&[
        ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
        ("INSERT INTO t VALUES(1, 10),(2, 20),(NULL, 30)", ""),
        ("CREATE TABLE u(a INTEGER, c INTEGER)", ""),
        ("INSERT INTO u VALUES(1, 100),(1, 200),(5, 500)", ""),
        (
            "SELECT (SELECT COUNT(*) FROM u WHERE u.a = t.a), MAX(b) FROM t",
            "0,30",
        ),
        (
            "SELECT (SELECT COUNT(*) FROM u WHERE u.a = t.a), MIN(b) FROM t",
            "2,10",
        ),
        (
            "SELECT MIN(b), (SELECT c FROM u WHERE u.a = t.a ORDER BY 1 DESC LIMIT 1) FROM t",
            "10,200",
        ),
        (
            "SELECT a FROM t GROUP BY a HAVING (SELECT COUNT(*) FROM u WHERE u.a = t.a) > 0",
            "1",
        ),
        // Groups in the subquery.
        (
            "SELECT a, (SELECT COUNT(*) FROM u GROUP BY u.a HAVING COUNT(*) > t.a) FROM t",
            "1,2 | 2,NULL | NULL,NULL",
        ),
        (
            "SELECT a, (SELECT SUM(c) FROM u WHERE u.a = t.a GROUP BY u.a ORDER BY SUM(c) \
             LIMIT 1) FROM t",
            "1,300 | 2,NULL | NULL,NULL",
        ),
        // SQLite computes this `MAX` over the rows of the outer query, and gives 200.
        (
            "SELECT (SELECT MAX(u.c) FROM u GROUP BY u.a HAVING MAX(t.a) > 0) FROM t",
            "error: an aggregate function over a column of the outer query is not supported",
        ),
    ]);
}

// SQLite gives "misuse of aggregate: COUNT()" for the first one, and the error here for the
// two others.
#[test]
fn aggregate_function_in_a_where_or_in_an_aggregate_function_is_an_error() {
    on_tables(&[
        (
            "SELECT a FROM t WHERE COUNT(*) > 0 GROUP BY a",
            "error: the aggregate function COUNT is not supported in a statement with a table",
        ),
        (
            "SELECT SUM(MAX(a)) FROM t GROUP BY a",
            "error: misuse of aggregate function MAX",
        ),
        (
            "SELECT a FROM t GROUP BY a ORDER BY MAX(COUNT(*))",
            "error: misuse of aggregate function COUNT",
        ),
    ]);
}

// An integer and a real number with the same value are one group. The group has the value
// of its first row, as in SQLite, also with two tables and no `WHERE`: ticket #205. With no
// `LIMIT` the groups come in the order of this engine, and SQLite gives `NULL`, `1`, `2.0`.
#[test]
fn group_of_an_integer_and_a_real_number_has_the_value_of_its_first_row() {
    on_tables_154(&[
        (
            "SELECT CASE WHEN b = 1 THEN a ELSE CAST(a AS REAL) END AS z FROM gm GROUP BY z",
            "1 | 2.0 | NULL",
        ),
        (
            "SELECT CASE WHEN b = 2 THEN a ELSE CAST(a AS REAL) END AS z FROM gm GROUP BY z",
            "1.0 | 2.0 | NULL",
        ),
        (
            "SELECT CASE WHEN x.b = 1 THEN x.a ELSE CAST(x.a AS REAL) END AS z FROM gm x, n \
             GROUP BY z",
            "1 | 2.0 | NULL",
        ),
    ]);
}

// Ticket #205. A bare column next to a `MIN` or `MAX` whose values are all NULL has the
// value of the last row of the group, as in SQLite 3.46.1: the section `Bare`. The engine
// follows it for one table with no primary key and no index. For a primary key SQLite
// gives `(NULL, 9)`, the last row in the order of the key, and the error stays here.
#[test]
fn bare_column_next_to_a_min_or_max_of_only_null_has_the_last_row() {
    let no_value = "error: a column outside a MIN or MAX with no value is not supported";
    let two = "error: a column outside the MIN or MAX, with two rows that have the minimum or \
               the maximum, is not supported";
    check(&[
        ("CREATE TABLE n(k INTEGER, v INTEGER, w INTEGER)", ""),
        (
            "INSERT INTO n VALUES (1, NULL, 10), (2, NULL, 30), (1, NULL, 20), (2, 5, 40), \
             (1, NULL, 15), (3, NULL, 7), (2, NULL, 50), (3, NULL, 9), (3, NULL, 8)",
            "",
        ),
        ("CREATE TABLE n2(k INTEGER, v INTEGER, w INTEGER)", ""),
        (
            "INSERT INTO n2 VALUES (1, NULL, 3), (1, NULL, 1), (1, NULL, 2), (2, NULL, 9), \
             (1, NULL, 0), (2, NULL, 4)",
            "",
        ),
        (
            "CREATE TABLE n3(id INTEGER PRIMARY KEY, k INTEGER, v INTEGER)",
            "",
        ),
        (
            "INSERT INTO n3 VALUES (5, 1, NULL), (2, 1, NULL), (9, 2, NULL), (1, 2, NULL), \
             (7, 1, NULL)",
            "",
        ),
        ("SELECT min(v), w FROM n WHERE k = 1", "NULL,15"),
        ("SELECT max(v), w FROM n WHERE k = 1", "NULL,15"),
        ("SELECT min(v), w FROM n WHERE k = 3", "NULL,8"),
        ("SELECT max(v), w, k FROM n WHERE k <> 2", "NULL,8,3"),
        (
            "SELECT k, min(v), w FROM n GROUP BY k",
            "1,NULL,15 | 2,5,40 | 3,NULL,8",
        ),
        (
            "SELECT k, max(v), w FROM n GROUP BY k",
            "1,NULL,15 | 2,5,40 | 3,NULL,8",
        ),
        (
            "SELECT k, min(v), w FROM n WHERE v IS NULL GROUP BY k",
            "1,NULL,15 | 2,NULL,50 | 3,NULL,8",
        ),
        ("SELECT min(v), w FROM n WHERE k = 9", "NULL,NULL"),
        (
            "SELECT k, w FROM n GROUP BY k HAVING max(v) IS NULL",
            "1,15 | 3,8",
        ),
        ("SELECT min(DISTINCT v), w FROM n WHERE k = 1", "NULL,15"),
        ("SELECT max(DISTINCT v), w FROM n WHERE k = 3", "NULL,8"),
        // A NULL before the first value changes nothing: the row of the value.
        ("SELECT min(v), w FROM n WHERE k = 2", "5,40"),
        ("SELECT max(v), w FROM n WHERE k = 2", "5,40"),
        ("SELECT min(v), w FROM n2", "NULL,4"),
        ("SELECT min(v), w FROM n2 WHERE w < 4", "NULL,0"),
        ("SELECT w, max(v) FROM n2 WHERE k = 1", "0,NULL"),
        (
            "SELECT k, min(v), w FROM n2 GROUP BY k LIMIT 1 OFFSET 1",
            "2,NULL,4",
        ),
        ("SELECT min(v), id FROM n3", no_value),
        // With `DISTINCT` and a value, SQLite takes the row of a second NULL after the
        // value: `(1, NULL, 15)`, `(2, 5, 50)`, `(3, NULL, 8)`. That row is not sure here.
        ("SELECT k, min(DISTINCT v), w FROM n GROUP BY k", two),
        // With `DISTINCT`, SQLite does for a value that it saw before what it did for the
        // row before it. It gives `(1, 30)` for the first one, the row of the second 3, and
        // `(3, 10)` for the second one. The engine does not take such a row, so the first is
        // an error, and the second is the error of ticket #154 for two rows with the maximum.
        ("CREATE TABLE d(v INTEGER, w INTEGER)", ""),
        ("INSERT INTO d VALUES (3, 10), (1, 20), (3, 30)", ""),
        ("SELECT min(DISTINCT v), w FROM d", two),
        ("SELECT max(DISTINCT v), w FROM d", two),
        ("SELECT min(v), w FROM d", "1,20"),
        // A NULL after the value that is the first NULL changes nothing, and the second
        // NULL does what the first one did.
        ("CREATE TABLE d4(v INTEGER, w INTEGER)", ""),
        ("INSERT INTO d4 VALUES (4, 1), (NULL, 2), (NULL, 3)", ""),
        ("SELECT min(DISTINCT v), w FROM d4", "4,1"),
        ("SELECT max(DISTINCT v), w FROM d4", "4,1"),
    ]);
}

// Ticket #205. A `GROUP BY` key that is an integer in one row and an equal real number in
// another: the group has the value of the first row that SQLite reads, the section `Groups`.
// With a `LIMIT` the engine reads a primary key in the order of the key, and two tables
// with the first one as the outer loop, so it gives the rows of SQLite.
#[test]
fn group_key_of_an_integer_and_a_real_number_follows_the_order_of_sqlite() {
    check(&[
        ("CREATE TABLE e(k INTEGER, f INTEGER)", ""),
        (
            "INSERT INTO e VALUES (1, 1), (1, 0), (2, 0), (2, 1), (3, 0), (3, 0), (3, 1), \
             (3, 0), (4, 1), (4, 1), (4, 0), (4, 1)",
            "",
        ),
        (
            "CREATE TABLE e2(id INTEGER PRIMARY KEY, k INTEGER, f INTEGER)",
            "",
        ),
        (
            "INSERT INTO e2 VALUES (9, 1, 1), (2, 1, 0), (5, 2, 1), (7, 2, 0), (1, 3, 0), \
             (8, 3, 1)",
            "",
        ),
        ("CREATE TABLE one(x INTEGER)", ""),
        ("INSERT INTO one VALUES (0), (1)", ""),
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z, count(*) FROM e \
             GROUP BY z",
            "1,2 | 2.0,2 | 3.0,4 | 4,4",
        ),
        (
            "SELECT CASE WHEN f = 0 THEN k ELSE CAST(k AS REAL) END AS z, count(*) FROM e \
             GROUP BY z",
            "1.0,2 | 2,2 | 3,4 | 4.0,4",
        ),
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z, count(*) FROM e \
             GROUP BY z LIMIT 2 OFFSET 1",
            "2.0,2 | 3.0,4",
        ),
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z FROM e GROUP BY z \
             ORDER BY count(*) DESC LIMIT 3",
            "4 | 3.0 | 2.0",
        ),
        // Each other aggregate function changes nothing.
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z, sum(f), avg(f), \
             count(f) FROM e GROUP BY z",
            "1,1,0.5,2 | 2.0,1,0.5,2 | 3.0,1,0.25,4 | 4,3,0.75,4",
        ),
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z, count(DISTINCT f) \
             FROM e GROUP BY z",
            "1,2 | 2.0,2 | 3.0,2 | 4,2",
        ),
        // Next to a `MIN` or a `MAX`, SQLite takes the value of the row of the minimum or
        // maximum: `(1, 1)`, `(2, 1)`, `(3, 1)`, `(4, 1)`, then `1.0`, `2.0`, `3.0`, `4.0`
        // with 0. The engine has the first row only, so it is an error.
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z, max(f) FROM e \
             GROUP BY z",
            "error: a group with an integer and a real number of the same value in a GROUP BY \
             term is not supported",
        ),
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z, min(f) FROM e \
             GROUP BY z",
            "error: a group with an integer and a real number of the same value in a GROUP BY \
             term is not supported",
        ),
        // A primary key, with a `LIMIT`: the first row in the order of the key.
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z FROM e2 GROUP BY z \
             LIMIT 2",
            "1.0 | 2",
        ),
        (
            "SELECT CASE WHEN f = 0 THEN k ELSE CAST(k AS REAL) END AS z FROM e2 GROUP BY z \
             LIMIT 3",
            "1 | 2.0 | 3",
        ),
        // With no `LIMIT` the engine reads `e2` in the order of its inserts, so the first
        // row is not sure. SQLite gives `1.0`, `2`, `3.0`.
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z FROM e2 GROUP BY z",
            "error: a group with an integer and a real number of the same value in a GROUP BY \
             term is not supported",
        ),
        // Two tables with no `WHERE`: the first table of the `FROM` is the outer loop.
        (
            "SELECT CASE WHEN e.f = 1 THEN e.k + one.x ELSE CAST(e.k + one.x AS REAL) END AS z \
             FROM e, one GROUP BY z LIMIT 3",
            "1 | 2 | 3.0",
        ),
        (
            "SELECT CASE WHEN e.f = 1 THEN e.k + one.x ELSE CAST(e.k + one.x AS REAL) END AS z \
             FROM one, e GROUP BY z LIMIT 3",
            "1 | 2.0 | 3.0",
        ),
    ]);
}

// Ticket #205, the review of its pull request. A `GROUP BY` key that is an integer in one row
// and an equal real number in another, when no item, `HAVING` or `ORDER BY` term reads the
// key outside an aggregate function: the value of the key is in no result, so the rows of
// SQLite come next to a `MIN` or a `MAX`, and for a table with a primary key with no
// `LIMIT`. Section `Groups`.
#[test]
fn group_key_of_an_integer_and_a_real_number_that_no_expression_reads_gives_rows() {
    let mixed = "error: a group with an integer and a real number of the same value in a GROUP \
                 BY term is not supported";
    check(&[
        ("CREATE TABLE e(k INTEGER, f INTEGER)", ""),
        (
            "INSERT INTO e VALUES (1, 1), (1, 0), (2, 0), (2, 1), (3, 0), (3, 0), (3, 1), \
             (3, 0), (4, 1), (4, 1), (4, 0), (4, 1)",
            "",
        ),
        (
            "CREATE TABLE e2(id INTEGER PRIMARY KEY, k INTEGER, f INTEGER)",
            "",
        ),
        (
            "INSERT INTO e2 VALUES (9, 1, 1), (2, 1, 0), (5, 2, 1), (7, 2, 0), (1, 3, 0), \
             (8, 3, 1)",
            "",
        ),
        (
            "SELECT max(f) FROM e GROUP BY CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END",
            "1 | 1 | 1 | 1",
        ),
        (
            "SELECT count(*), max(f) FROM e GROUP BY CASE WHEN f = 1 THEN k ELSE CAST(k AS \
             REAL) END",
            "2,1 | 2,1 | 4,1 | 4,1",
        ),
        (
            "SELECT min(f), sum(k) FROM e GROUP BY CASE WHEN f = 0 THEN k ELSE CAST(k AS \
             REAL) END",
            "0,2 | 0,4 | 0,12 | 0,16",
        ),
        (
            "SELECT max(f) FROM e GROUP BY CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END \
             HAVING count(*) > 2",
            "1 | 1",
        ),
        (
            "SELECT max(f), count(*) FROM e GROUP BY CASE WHEN f = 1 THEN k ELSE CAST(k AS \
             REAL) END LIMIT 2 OFFSET 1",
            "1,2 | 1,4",
        ),
        (
            "SELECT count(*), sum(f) FROM e2 GROUP BY CASE WHEN f = 1 THEN k ELSE CAST(k AS \
             REAL) END",
            "2,1 | 2,1 | 2,1",
        ),
        (
            "SELECT max(id) FROM e2 GROUP BY CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END",
            "9 | 7 | 8",
        ),
        // An expression that reads the key stays the error. SQLite gives `1`, `2`, `3`, `4`
        // with 1 in `max(f)`, then four times 1, and `1.0`, `2`, `3.0`.
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z, max(f) FROM e \
             GROUP BY z",
            mixed,
        ),
        (
            "SELECT max(f) FROM e GROUP BY CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END \
             ORDER BY CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END",
            mixed,
        ),
        (
            "SELECT CASE WHEN f = 1 THEN k ELSE CAST(k AS REAL) END AS z FROM e2 GROUP BY z",
            mixed,
        ),
    ]);
}

// The engine keeps one entry for each group and no row combination: 100,000 row
// combinations make 10 groups, and a limit of 10 result rows holds.
#[test]
fn groups_are_made_in_one_pass() {
    let mut tables = check(&[
        ("CREATE TABLE d(a INTEGER)", ""),
        (
            "INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)",
            "",
        ),
    ]);
    let mut limits = super::super::Limits {
        result_row_limit: Some(10),
        ..Default::default()
    };
    let sql = "SELECT x.a FROM d x, d, d, d, d GROUP BY x.a";
    let rows = super::super::execute_one(&mut tables, &mut limits, sql).unwrap();
    assert_eq!(rows.len(), 10);
    let sql = "SELECT x.a FROM d x, d y, d, d, d GROUP BY x.a, y.a";
    let error = super::super::execute_one(&mut tables, &mut limits, sql).unwrap_err();
    assert_eq!(error.to_string(), "the result has more than 10 rows");
    let sql = "SELECT x.a FROM d x, d y, d, d, d GROUP BY x.a, y.a HAVING y.a = 0";
    let rows = super::super::execute_one(&mut tables, &mut limits, sql).unwrap();
    assert_eq!(rows.len(), 10);
}
