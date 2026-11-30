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
    let aggregate = "error: an aggregate function in a SELECT with GROUP BY is not supported";
    let term = "error: a GROUP BY term that is not a column is not supported";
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
        // An aggregate function.
        ("SELECT a, COUNT(*) FROM t GROUP BY a", aggregate),
        ("SELECT MAX(b) FROM t GROUP BY a", aggregate),
        ("SELECT a FROM t GROUP BY a HAVING COUNT(*) > 1", aggregate),
        ("SELECT COUNT(*) FROM emp GROUP BY a", aggregate),
        // A term that is a number, an alias or another expression.
        ("SELECT a FROM t GROUP BY 1", term),
        (
            "SELECT a AS z FROM t GROUP BY z",
            "error: no such column: z",
        ),
        ("SELECT a FROM t GROUP BY a + 1", term),
        ("SELECT a FROM t GROUP BY (a)", term),
        ("SELECT a FROM t GROUP BY - a", term),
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
