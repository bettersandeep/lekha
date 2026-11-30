use super::super::testing::check;

/// The statements that make the tables of the measurements of the section `mod order`.
const TABLES: [(&str, &str); 5] = [
    ("CREATE TABLE o(a INTEGER, b INTEGER)", ""),
    (
        "INSERT INTO o VALUES(2, 1),(NULL, 2),(1.5, 3),(1, 4),(3, 5),(NULL, 6),(2, 7)",
        "",
    ),
    ("CREATE TABLE emp(a INTEGER)", ""),
    ("CREATE TABLE ot(s TEXT, a INTEGER)", ""),
    ("INSERT INTO ot VALUES('b', 1),('a', 2)", ""),
];

/// Checks each statement against its result, on the tables of `TABLES`.
fn on_tables(cases: &[(&str, &str)]) {
    let mut all = TABLES.to_vec();
    all.extend_from_slice(cases);
    check(&all);
}

// The expected rows of this module follow the measurements of SQLite 3.46.1 in the sections
// `mod order`, `terms` and `sort` of `docs/sqlite-measurements.md`, in the order of SQLite,
// except where a comment says that SQLite gives a result.
#[test]
fn order_by_sorts_the_rows_by_its_terms() {
    let ascending = "NULL,2 | NULL,6 | 1,4 | 1.5,3 | 2,1 | 2,7 | 3,5";
    on_tables(&[
        ("SELECT a, b FROM o ORDER BY 1", ascending),
        ("SELECT a, b FROM o ORDER BY 1 ASC", ascending),
        ("select a, b from o order by 1 asc", ascending),
        (
            "SELECT a, b FROM o ORDER BY 1 DESC",
            "3,5 | 2,1 | 2,7 | 1.5,3 | 1,4 | NULL,2 | NULL,6",
        ),
        (
            "SELECT a, b FROM o ORDER BY 1, 2 DESC",
            "NULL,6 | NULL,2 | 1,4 | 1.5,3 | 2,7 | 2,1 | 3,5",
        ),
        (
            "SELECT a, b FROM o ORDER BY 1 DESC, 2 DESC",
            "3,5 | 2,7 | 2,1 | 1.5,3 | 1,4 | NULL,6 | NULL,2",
        ),
        (
            "SELECT b, a FROM o ORDER BY 2, 1",
            "2,NULL | 6,NULL | 4,1 | 3,1.5 | 1,2 | 7,2 | 5,3",
        ),
        // A term two times: the first one decides.
        ("SELECT a, b FROM o ORDER BY 1, 1 DESC", ascending),
        (
            "SELECT a FROM o WHERE a > 1 ORDER BY 1 DESC",
            "3 | 2 | 2 | 1.5",
        ),
        ("SELECT b FROM o WHERE 0 ORDER BY 1", ""),
        ("SELECT a FROM emp ORDER BY 1", ""),
        // A text value in a column that is no term.
        ("SELECT s, a FROM ot ORDER BY 2 DESC", "'a',2 | 'b',1"),
    ]);
}

#[test]
fn integer_and_real_number_compare_by_their_exact_numbers() {
    check(&[
        ("CREATE TABLE ob(a INTEGER, b INTEGER)", ""),
        (
            "INSERT INTO ob VALUES(9007199254740993, 1),(9007199254740992, 2),\
             (9007199254740992, 3)",
            "",
        ),
        // The row 3 has the real number 9007199254740992.0, which is equal to the integer of
        // the row 2 and below the integer of the row 1. Two equal rows keep their order.
        (
            "SELECT CASE WHEN b = 3 THEN CAST(a AS REAL) + 1 ELSE a END, b FROM ob ORDER BY 1",
            "9007199254740992,2 | 9007199254740992.0,3 | 9007199254740993,1",
        ),
        (
            "SELECT CASE WHEN b = 3 THEN CAST(a AS REAL) + 1 ELSE a END, b FROM ob \
             ORDER BY 1 DESC",
            "9007199254740993,1 | 9007199254740992,2 | 9007199254740992.0,3",
        ),
    ]);
}

#[test]
fn sort_is_after_distinct_group_by_and_having() {
    on_tables(&[
        (
            "SELECT DISTINCT a FROM o ORDER BY 1 DESC",
            "3 | 2 | 1.5 | 1 | NULL",
        ),
        (
            "SELECT a FROM o GROUP BY a ORDER BY 1 DESC",
            "3 | 2 | 1.5 | 1 | NULL",
        ),
        (
            "SELECT a FROM o GROUP BY a HAVING a > 1 ORDER BY 1",
            "1.5 | 2 | 3",
        ),
        ("SELECT COUNT(*), MAX(a) FROM o ORDER BY 1", "7,3"),
    ]);
}

#[test]
fn select_without_from_has_an_order_by() {
    let out_of_range = "error: ORDER BY term 1 out of range - should be between 1 and 1";
    check(&[
        ("SELECT 1 ORDER BY 1", "1"),
        ("SELECT 3, 2 ORDER BY 2 DESC, 1", "3,2"),
        ("SELECT 1 AS x ORDER BY 1 ASC", "1"),
        ("SELECT COUNT(*) ORDER BY 1", "1"),
        ("SELECT 1 ORDER BY 2", out_of_range),
        ("SELECT 1 ORDER BY 0", out_of_range),
        (
            "SELECT 1 ORDER BY 1 LIMIT 1",
            "error: unsupported syntax at Word(\"LIMIT\")",
        ),
        // The error of an item comes first.
        (
            "SELECT 1 + ORDER BY 1",
            "error: unsupported syntax at Word(\"ORDER\")",
        ),
    ]);
}

// SQLite 3.46.1 gives "1st ORDER BY term out of range - should be between 1 and 1", and
// "2nd" for the second term. The text here has the number of the term.
#[test]
fn number_that_is_no_result_column_is_an_error() {
    let first = "error: ORDER BY term 1 out of range - should be between 1 and 1";
    on_tables(&[
        ("SELECT a FROM o ORDER BY 0", first),
        ("SELECT a FROM o ORDER BY 2", first),
        (
            "SELECT a, b FROM o ORDER BY 1, 3",
            "error: ORDER BY term 2 out of range - should be between 1 and 2",
        ),
        ("SELECT a FROM emp ORDER BY 2", first),
        ("SELECT a FROM emp ORDER BY 0", first),
        ("SELECT a FROM o WHERE 0 ORDER BY 2", first),
        ("SELECT COUNT(*) FROM o ORDER BY 2", first),
        ("SELECT a FROM o GROUP BY a ORDER BY 2", first),
        // A `*` counts each of its columns.
        (
            "SELECT * FROM o ORDER BY 3",
            "error: ORDER BY term 1 out of range - should be between 1 and 2",
        ),
    ]);
}

#[test]
fn forms_that_sqlite_runs_are_errors() {
    let term = "error: an ORDER BY term that is not the number of a result column is not \
                supported";
    on_tables(&[
        // SQLite sorts the rows for each one up to `LIMIT`.
        ("SELECT a FROM o ORDER BY a", term),
        ("SELECT a AS z FROM o ORDER BY z", term),
        ("SELECT a, b FROM o ORDER BY (1)", term),
        ("SELECT a, b FROM o ORDER BY +1", term),
        (
            "SELECT a, b FROM o ORDER BY 1 + 1",
            "error: unsupported syntax at Plus",
        ),
        (
            "SELECT a FROM o ORDER BY 1 COLLATE BINARY",
            "error: unsupported syntax at Word(\"COLLATE\")",
        ),
        (
            "SELECT a FROM o ORDER BY 1 NULLS LAST",
            "error: unsupported syntax at Word(\"NULLS\")",
        ),
        (
            "SELECT a FROM o ORDER BY 1 DESC NULLS FIRST",
            "error: unsupported syntax at Word(\"NULLS\")",
        ),
        (
            "SELECT a FROM o ORDER BY 1 LIMIT 1",
            "error: unsupported syntax at Word(\"LIMIT\")",
        ),
        // A text value in the column of a term. SQLite gives `a` before `b`.
        (
            "SELECT s, a FROM ot ORDER BY 1",
            "error: ORDER BY on a column with a text value is not supported",
        ),
        (
            "SELECT s, a FROM ot ORDER BY 2, 1",
            "error: ORDER BY on a column with a text value is not supported",
        ),
        // SQLite gives an error for the rest.
        ("SELECT a FROM o ORDER BY -1", term),
        (
            "SELECT a FROM o ORDER BY",
            "error: unexpected end of the statement",
        ),
        (
            "SELECT a FROM o ORDER 1",
            "error: unsupported syntax at Integer(1)",
        ),
        (
            "SELECT a FROM o ORDER BY 1,",
            "error: unexpected end of the statement",
        ),
        (
            "SELECT a FROM o ORDER BY 1 ASC DESC",
            "error: unsupported syntax at Word(\"DESC\")",
        ),
        (
            "SELECT a FROM o ORDER BY 1 WHERE a > 1",
            "error: unsupported syntax at Word(\"WHERE\")",
        ),
        (
            "SELECT a FROM o ORDER BY 1 GROUP BY a",
            "error: unsupported syntax at Word(\"GROUP\")",
        ),
        (
            "SELECT 1 FROM o ORDER BY 1 OFFSET 1",
            "error: unsupported syntax at Word(\"OFFSET\")",
        ),
    ]);
}

#[test]
fn result_row_limit_holds_with_an_order_by() {
    let mut tables = check(&TABLES);
    let mut limits = super::super::Limits {
        result_row_limit: Some(6),
        ..Default::default()
    };
    let error = super::super::execute_one(&mut tables, &mut limits, "SELECT a FROM o ORDER BY 1");
    assert_eq!(
        error.unwrap_err().to_string(),
        "the result has more than 6 rows"
    );
    let sql = "SELECT a FROM o WHERE a IS NOT NULL ORDER BY 1";
    let rows = super::super::execute_one(&mut tables, &mut limits, sql).unwrap();
    assert_eq!(rows.len(), 5);
}

#[test]
fn insert_takes_the_rows_of_a_select_with_order_by() {
    on_tables(&[
        ("CREATE TABLE c(a INTEGER)", ""),
        (
            "INSERT INTO c SELECT b FROM o WHERE a = 2 ORDER BY 1 DESC",
            "",
        ),
        ("SELECT a FROM c", "7 | 1"),
    ]);
}
