//! Tests of `LIMIT` and `OFFSET`, ticket #154. Each expected value is the answer of SQLite
//! 3.46.1 for the same statement, except where a comment says that SQLite gives a value and
//! this engine an error.
//! Measurements: `docs/sqlite-measurements.md`, sections `mod limit` and `Parser::limit`.

use super::super::testing::check;
use crate::Database;

/// The statements that make the tables of the measurements of the section `mod limit`.
const TABLES: [(&str, &str); 4] = [
    ("CREATE TABLE o(a INTEGER, b INTEGER)", ""),
    (
        "INSERT INTO o VALUES(2, 1),(NULL, 2),(1.5, 3),(1, 4),(3, 5),(NULL, 6),(2, 7)",
        "",
    ),
    ("CREATE TABLE emp(a INTEGER)", ""),
    ("CREATE TABLE c(a INTEGER)", ""),
];

/// Checks each statement against its result, on the tables of `TABLES`.
fn on_tables(cases: &[(&str, &str)]) {
    let mut all = TABLES.to_vec();
    all.extend_from_slice(cases);
    check(&all);
}

const ALL: &str = "1 | 2 | 3 | 4 | 5 | 6 | 7";
const MISMATCH: &str = "error: datatype mismatch";
const UNSURE: &str =
    "error: a LIMIT or an OFFSET between two rows with no sure order is not supported";

#[test]
fn limit_and_offset_cut_the_rows_with_and_without_order_by() {
    on_tables(&[
        ("SELECT b FROM o LIMIT 2", "1 | 2"),
        ("SELECT b FROM o LIMIT 2 OFFSET 3", "4 | 5"),
        ("SELECT b FROM o LIMIT 3, 2", "4 | 5"),
        ("SELECT b FROM o ORDER BY b DESC LIMIT 2", "7 | 6"),
        ("SELECT b FROM o ORDER BY b DESC LIMIT 2 OFFSET 1", "6 | 5"),
        ("SELECT b FROM o ORDER BY b DESC LIMIT 1, 2", "6 | 5"),
        ("select b from o limit 2 offset 3", "4 | 5"),
        ("SELECT b FROM o LIMIT 100", ALL),
        ("SELECT b FROM o LIMIT 2 OFFSET 100", ""),
        ("SELECT b FROM o LIMIT 2 OFFSET 6", "7"),
        (
            "SELECT a FROM o ORDER BY 1 NULLS LAST LIMIT 2 OFFSET 1",
            "1.5 | 2",
        ),
        (
            "SELECT b FROM o ORDER BY a NULLS LAST, b DESC LIMIT 3",
            "4 | 3 | 7",
        ),
        // Without `FROM`.
        ("SELECT 1 LIMIT 1", "1"),
        ("SELECT 1 LIMIT 0", ""),
        ("SELECT 1 LIMIT 1 OFFSET 1", ""),
        ("SELECT 1 LIMIT 5 OFFSET 0", "1"),
        ("SELECT 1 LIMIT -1", "1"),
        ("SELECT 1 ORDER BY 1 LIMIT 1", "1"),
        ("SELECT COUNT(*) LIMIT 0", ""),
        // With an aggregate function, `GROUP BY` and `DISTINCT`.
        ("SELECT COUNT(*) FROM o LIMIT 0", ""),
        ("SELECT COUNT(*) FROM o LIMIT 1 OFFSET 1", ""),
        ("SELECT COUNT(*) FROM o LIMIT 1", "7"),
        ("SELECT MAX(a) FROM o ORDER BY 1 LIMIT 1", "3"),
        (
            "SELECT a, COUNT(*) FROM o GROUP BY a ORDER BY a LIMIT 2",
            "NULL,2 | 1,1",
        ),
        (
            "SELECT a, COUNT(*) FROM o GROUP BY a ORDER BY a LIMIT 2 OFFSET 3",
            "2,2 | 3,1",
        ),
        (
            "SELECT a, COUNT(*) FROM o GROUP BY a HAVING COUNT(*) > 1 ORDER BY a DESC NULLS \
             FIRST LIMIT 1",
            "NULL,2",
        ),
        (
            "SELECT a, SUM(b) FROM o GROUP BY a HAVING a IS NOT NULL ORDER BY SUM(b) DESC, 1 \
             LIMIT 2 OFFSET 1",
            "3,5 | 1,4",
        ),
        ("SELECT DISTINCT a FROM o LIMIT 3", "2 | NULL | 1.5"),
        (
            "SELECT DISTINCT a FROM o ORDER BY a DESC LIMIT 3 OFFSET 1",
            "2 | 1.5 | 1",
        ),
    ]);
}

#[test]
fn negative_limit_is_no_limit_and_negative_offset_is_zero() {
    on_tables(&[
        ("SELECT b FROM o LIMIT 0", ""),
        ("SELECT b FROM o LIMIT 0 OFFSET 0", ""),
        ("SELECT b FROM o LIMIT -1", ALL),
        ("SELECT b FROM o LIMIT -5", ALL),
        ("SELECT b FROM o LIMIT -1 OFFSET 5", "6 | 7"),
        ("SELECT b FROM o LIMIT 5, -1", "6 | 7"),
        ("SELECT b FROM o LIMIT 2 OFFSET -1", "1 | 2"),
        ("SELECT b FROM o LIMIT 2 OFFSET -100", "1 | 2"),
        ("SELECT b FROM o LIMIT -3, 2", "1 | 2"),
        // The largest numbers.
        ("SELECT b FROM o LIMIT 2147483648", ALL),
        ("SELECT b FROM o LIMIT 9223372036854775807", ALL),
        (
            "SELECT b FROM o LIMIT 9223372036854775807 OFFSET 9223372036854775807",
            "",
        ),
        ("SELECT b FROM o LIMIT 2 OFFSET 9223372036854775807", ""),
        ("SELECT b FROM o LIMIT 9223372036854775807, 2", ""),
    ]);
}

#[test]
fn limit_and_offset_are_expressions_with_an_integer_value() {
    let text = "error: text in an expression is not supported";
    on_tables(&[
        // An expression.
        ("SELECT b FROM o LIMIT 1 + 1", "1 | 2"),
        ("SELECT b FROM o LIMIT 1 + 1 OFFSET 2 * 2", "5 | 6"),
        ("SELECT b FROM o LIMIT (2)", "1 | 2"),
        ("SELECT b FROM o LIMIT - -2", "1 | 2"),
        ("SELECT b FROM o LIMIT NULL IS NULL", "1"),
        ("SELECT b FROM o LIMIT CASE WHEN 1 THEN 2 END", "1 | 2"),
        ("SELECT b FROM o LIMIT (SELECT 2)", "1 | 2"),
        // A real number that is an integer is that integer, and each other one is an error.
        ("SELECT b FROM o LIMIT 2.0", "1 | 2"),
        ("SELECT b FROM o LIMIT 2 OFFSET 1.0", "2 | 3"),
        ("SELECT b FROM o LIMIT CAST(2 AS REAL)", "1 | 2"),
        ("SELECT b FROM o LIMIT 4 / 2.0", "1 | 2"),
        ("SELECT b FROM o LIMIT 1.5", MISMATCH),
        ("SELECT b FROM o LIMIT 2 OFFSET 1.5", MISMATCH),
        // NULL is an error, also when the `SELECT` reads no row.
        ("SELECT b FROM o LIMIT NULL", MISMATCH),
        ("SELECT b FROM o LIMIT 2 OFFSET NULL", MISMATCH),
        ("SELECT b FROM o LIMIT NULL OFFSET 1", MISMATCH),
        ("SELECT a FROM emp LIMIT NULL", MISMATCH),
        ("SELECT b FROM o WHERE 0 LIMIT NULL", MISMATCH),
        ("SELECT 1 LIMIT NULL", MISMATCH),
        ("SELECT b FROM o LIMIT 1 / 0", MISMATCH),
        ("SELECT EXISTS(SELECT 1 FROM emp LIMIT NULL)", MISMATCH),
        ("SELECT (SELECT b FROM o LIMIT NULL)", MISMATCH),
        // SQLite gives "datatype mismatch" for the first one too, and "integer overflow"
        // for the second.
        (
            "SELECT b FROM o LIMIT 9223372036854775807 + 1",
            "error: integer overflow",
        ),
        (
            "SELECT b FROM o LIMIT abs(-9223372036854775807 - 1)",
            "error: integer overflow",
        ),
        // A text value. SQLite gives `1`, `2` for the first two and `2`, `3` for the third,
        // and "datatype mismatch" for the last.
        ("SELECT b FROM o LIMIT '2'", text),
        ("SELECT b FROM o LIMIT '2.0'", text),
        ("SELECT b FROM o LIMIT 2 OFFSET '1'", text),
        ("SELECT b FROM o LIMIT 'x'", text),
    ]);
}

// SQLite gives "no such column" for each name, and "misuse of aggregate function COUNT()".
#[test]
fn name_of_a_column_in_a_limit_is_an_error() {
    on_tables(&[
        (
            "SELECT b FROM o LIMIT a",
            "error: unsupported syntax at Word(\"a\")",
        ),
        (
            "SELECT b FROM o LIMIT 2 OFFSET b",
            "error: unsupported syntax at Word(\"b\")",
        ),
        (
            "SELECT b FROM o LIMIT o.a",
            "error: unsupported syntax at Word(\"o\")",
        ),
        (
            "SELECT b AS x FROM o LIMIT x",
            "error: unsupported syntax at Word(\"x\")",
        ),
        (
            "SELECT b, (SELECT a FROM emp LIMIT o.b) FROM o",
            "error: unsupported syntax at Word(\"o\")",
        ),
        (
            "SELECT b FROM o LIMIT COUNT(*)",
            "error: the aggregate function COUNT is not supported in a statement with a table",
        ),
        // A name after the `LIMIT` is a column again.
        ("SELECT b, (SELECT 5 LIMIT 1) + a FROM o WHERE b = 1", "1,7"),
    ]);
}

#[test]
fn errors_of_the_syntax_are_errors() {
    let end = "error: unexpected end of the statement";
    on_tables(&[
        ("SELECT b FROM o LIMIT", end),
        ("SELECT b FROM o LIMIT 1 OFFSET", end),
        ("SELECT b FROM o LIMIT 1,", end),
        (
            "SELECT b FROM o LIMIT 1, 2 OFFSET 3",
            "error: unsupported syntax at Word(\"OFFSET\")",
        ),
        (
            "SELECT b FROM o LIMIT 1 OFFSET 2, 3",
            "error: unsupported syntax at Comma",
        ),
        (
            "SELECT b FROM o OFFSET 1",
            "error: unsupported syntax at Word(\"OFFSET\")",
        ),
        (
            "SELECT b FROM o LIMIT 1 LIMIT 1",
            "error: unsupported syntax at Word(\"LIMIT\")",
        ),
        (
            "SELECT b FROM o LIMIT 1 ORDER BY 1",
            "error: unsupported syntax at Word(\"ORDER\")",
        ),
        (
            "SELECT b FROM o LIMIT 1 2",
            "error: unsupported syntax at Integer(2)",
        ),
    ]);
}

// A cut between two rows whose order is not sure is an error: the section `mod limit`.
// SQLite gives a value for each error of this test.
#[test]
fn cut_between_two_rows_with_no_sure_order_is_an_error() {
    on_tables(&[
        // Rows that are equal in the terms and have the same values.
        ("SELECT a FROM o ORDER BY a LIMIT 3", "NULL | NULL | 1"),
        ("SELECT a FROM o ORDER BY a LIMIT 1", "NULL"),
        (
            "SELECT a, b FROM o ORDER BY a LIMIT 4",
            "NULL,2 | NULL,6 | 1,4 | 1.5,3",
        ),
        // Rows that are equal in the terms and have other values: SQLite gives `(NULL, 2)`,
        // then `(3, 5)`, `(2, 1)`, then the first five rows of the sort.
        ("SELECT a, b FROM o ORDER BY a LIMIT 1", UNSURE),
        ("SELECT a, b FROM o ORDER BY a DESC LIMIT 2", UNSURE),
        ("SELECT a, b FROM o ORDER BY a LIMIT 5", UNSURE),
        ("SELECT b FROM o ORDER BY a LIMIT 1", UNSURE),
        // The groups of a `GROUP BY` with no `ORDER BY`: SQLite gives `NULL`, `1`. A cut
        // that removes no group is sure, and the groups are in the order of this engine.
        ("SELECT a FROM o GROUP BY a LIMIT 2", UNSURE),
        (
            "SELECT a FROM o GROUP BY a LIMIT 5",
            "2 | NULL | 1.5 | 1 | 3",
        ),
        ("SELECT a FROM o GROUP BY a LIMIT 0", ""),
        // Two tables: SQLite gives `1`. Rows with the same values are sure.
        ("SELECT o.b FROM o, o AS p LIMIT 1", UNSURE),
        ("SELECT 5 FROM o, o AS p LIMIT 3", "5 | 5 | 5"),
    ]);
}

#[test]
fn limit_works_in_an_insert_and_in_a_subquery() {
    on_tables(&[
        (
            "INSERT INTO c SELECT b FROM o ORDER BY b DESC LIMIT 2 OFFSET 1",
            "",
        ),
        ("SELECT a FROM c", "6 | 5"),
        ("INSERT INTO c SELECT b FROM o LIMIT 1", ""),
        ("SELECT a FROM c", "6 | 5 | 1"),
        (
            "SELECT (SELECT b FROM o LIMIT 1 OFFSET 2), (SELECT b FROM o ORDER BY 1 DESC \
             LIMIT 1), (SELECT b FROM o LIMIT 0)",
            "3,7,NULL",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM o LIMIT 0), EXISTS(SELECT 1 FROM o LIMIT 1 OFFSET 7), \
             EXISTS(SELECT 1 FROM o LIMIT 1 OFFSET 6), EXISTS(SELECT 1 LIMIT 0)",
            "0,0,1,0",
        ),
        (
            "SELECT b FROM o WHERE b IN (SELECT b FROM o ORDER BY b LIMIT 2)",
            "1 | 2",
        ),
    ]);
}

// Review of ticket #154. With a count of 0, SQLite computes no part of the `SELECT`.
#[test]
fn count_of_zero_computes_no_part_of_the_select() {
    on_tables(&[
        ("SELECT abs(-9223372036854775807 - 1) LIMIT 0", ""),
        ("SELECT COUNT(abs(-9223372036854775807 - 1)) LIMIT 0", ""),
        (
            "SELECT COUNT(*) HAVING abs(-9223372036854775807 - 1) LIMIT 0",
            "",
        ),
        (
            "SELECT EXISTS(SELECT COUNT(abs(-9223372036854775807 - 1)) LIMIT 0)",
            "0",
        ),
        ("SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 0", ""),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM o ORDER BY b LIMIT 0",
            "",
        ),
        (
            "SELECT b FROM o ORDER BY abs(b - 9223372036854775807 - 2) LIMIT 0",
            "",
        ),
        (
            "SELECT b FROM o WHERE abs(b - 9223372036854775807 - 2) > 0 LIMIT 0",
            "",
        ),
        (
            "SELECT DISTINCT abs(b - 9223372036854775807 - 2) FROM o LIMIT 0",
            "",
        ),
        (
            "SELECT COUNT(abs(b - 9223372036854775807 - 2)) FROM o LIMIT 0",
            "",
        ),
        (
            "SELECT a, COUNT(abs(b - 9223372036854775807 - 2)) FROM o GROUP BY a LIMIT 0",
            "",
        ),
        (
            "SELECT abs(o.b - 9223372036854775807 - 2) FROM o, o AS p LIMIT 0",
            "",
        ),
        (
            "SELECT (SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 0)",
            "NULL",
        ),
        (
            "SELECT EXISTS(SELECT 1 FROM o WHERE abs(b - 9223372036854775807 - 2) LIMIT 0)",
            "0",
        ),
        (
            "INSERT INTO c SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 0",
            "",
        ),
        ("SELECT a FROM c", ""),
        // The offset is not computed, and the count is.
        ("SELECT b FROM o LIMIT 0 OFFSET NULL", ""),
        ("SELECT b FROM o LIMIT 0 OFFSET 1.5", ""),
        ("SELECT b FROM o LIMIT NULL, 0", ""),
        ("SELECT b FROM o LIMIT 1.5, 0", ""),
        ("SELECT b FROM o LIMIT 0.0 OFFSET NULL", ""),
        ("SELECT b FROM o LIMIT 1 - 1 OFFSET NULL", ""),
        ("SELECT 1 LIMIT 0 OFFSET NULL", ""),
        (
            "SELECT b FROM o LIMIT 0 OFFSET abs(-9223372036854775807 - 1)",
            "",
        ),
        ("SELECT b FROM o LIMIT 0, NULL", MISMATCH),
        // A cut with no row is at no place between two rows.
        ("SELECT a, b FROM o ORDER BY a LIMIT 0 OFFSET 1", ""),
        ("SELECT a, b FROM o ORDER BY a LIMIT 0", ""),
        ("SELECT a, b FROM o ORDER BY a LIMIT 1, 0", ""),
    ]);
}

// Review of ticket #154. SQLite does not compute the items of a row that an offset removes,
// with no sort and no `DISTINCT`. The row with `b = 1` is "integer overflow" in the items.
#[test]
fn offset_computes_no_item_of_a_row_that_it_removes() {
    let overflow = "error: integer overflow";
    on_tables(&[
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 1",
            overflow,
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 2 OFFSET 1",
            "9223372036854775807 | 9223372036854775806",
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 1, 2",
            "9223372036854775807 | 9223372036854775806",
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT -1 OFFSET 5",
            "9223372036854775803 | 9223372036854775802",
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 2 OFFSET 7",
            "",
        ),
        (
            "SELECT (SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 1 OFFSET 1)",
            "9223372036854775807",
        ),
        (
            "INSERT INTO c SELECT abs(b - 9223372036854775807 - 2) FROM o LIMIT 1 OFFSET 1",
            "",
        ),
        ("SELECT a FROM c", "9223372036854775807"),
        // These parts are computed for each row.
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM o ORDER BY b LIMIT 2 OFFSET 1",
            overflow,
        ),
        (
            "SELECT DISTINCT abs(b - 9223372036854775807 - 2) FROM o LIMIT 2 OFFSET 1",
            overflow,
        ),
        (
            "SELECT b FROM o WHERE abs(b - 9223372036854775807 - 2) > 0 LIMIT 2 OFFSET 1",
            overflow,
        ),
        (
            "SELECT COUNT(abs(b - 9223372036854775807 - 2)) FROM o LIMIT 1 OFFSET 1",
            overflow,
        ),
        // Without `FROM`: the items are not computed, and the argument of an aggregate
        // function and the `HAVING` are.
        ("SELECT abs(-9223372036854775807 - 1) LIMIT 1 OFFSET 1", ""),
        ("SELECT abs(-9223372036854775807 - 1) LIMIT 1", overflow),
        (
            "SELECT abs(-9223372036854775807 - 1), COUNT(*) LIMIT 1 OFFSET 1",
            "",
        ),
        (
            "SELECT COUNT(abs(-9223372036854775807 - 1)) LIMIT 1 OFFSET 1",
            overflow,
        ),
        (
            "SELECT COUNT(*) HAVING abs(-9223372036854775807 - 1) LIMIT 1 OFFSET 1",
            overflow,
        ),
        (
            "SELECT EXISTS(SELECT abs(-9223372036854775807 - 1) LIMIT 1 OFFSET 1)",
            "0",
        ),
    ]);
}

// Review of ticket #154. A whole real number is an integer between the negative of 2 to the
// power 63 and 2 to the power 63, and neither of the two.
#[test]
fn real_number_at_the_end_of_the_integers_is_a_datatype_mismatch() {
    on_tables(&[
        (
            "SELECT b FROM o LIMIT CAST(-9223372036854775807 - 1 AS REAL)",
            MISMATCH,
        ),
        (
            "SELECT b FROM o LIMIT 1 OFFSET CAST(-9223372036854775807 - 1 AS REAL)",
            MISMATCH,
        ),
        (
            "SELECT b FROM o LIMIT CAST(9223372036854775807 AS REAL)",
            MISMATCH,
        ),
        (
            "SELECT b FROM o LIMIT 1 OFFSET CAST(9223372036854775807 AS REAL)",
            MISMATCH,
        ),
        // The next real numbers to them are integers.
        (
            "SELECT b FROM o LIMIT CAST(-9223372036854774784 AS REAL)",
            ALL,
        ),
        (
            "SELECT b FROM o LIMIT 1 OFFSET CAST(-9223372036854774784 AS REAL)",
            "1",
        ),
        (
            "SELECT b FROM o LIMIT CAST(9223372036854774784 AS REAL)",
            ALL,
        ),
        (
            "SELECT b FROM o LIMIT 1 OFFSET CAST(9223372036854774784 AS REAL)",
            "",
        ),
        ("SELECT b FROM o LIMIT -9223372036854775807 - 1", ALL),
        (
            "SELECT b FROM o LIMIT 1 OFFSET -9223372036854775807 - 1",
            "1",
        ),
    ]);
}

// The limit of result rows of `Database::set_result_row_limit` counts the rows after `LIMIT`
// and `OFFSET`. It is a limit of this engine, and SQLite has none.
#[test]
fn result_row_limit_counts_the_rows_after_limit_and_offset() {
    let mut db = Database::new();
    db.execute("CREATE TABLE o(b INTEGER)").unwrap();
    db.execute("INSERT INTO o VALUES(1),(2),(3),(4),(5),(6),(7)")
        .unwrap();
    db.set_result_row_limit(2);
    for (sql, want) in [
        ("SELECT b FROM o LIMIT 2", 2),
        ("SELECT b FROM o LIMIT 2 OFFSET 3", 2),
        ("SELECT b FROM o LIMIT 5 OFFSET 5", 2),
        ("SELECT b FROM o ORDER BY b DESC LIMIT 2 OFFSET 4", 2),
        ("SELECT DISTINCT b FROM o ORDER BY 1 LIMIT 1", 1),
        ("SELECT b, COUNT(*) FROM o GROUP BY b ORDER BY b LIMIT 2", 2),
        ("SELECT b FROM o LIMIT 0", 0),
        ("SELECT 1 LIMIT 1", 1),
    ] {
        let rows = db.execute(sql).map(|rows| rows.len());
        assert_eq!(rows.map_err(|error| error.to_string()), Ok(want), "{sql}");
    }
    for sql in [
        "SELECT b FROM o LIMIT 3",
        "SELECT b FROM o LIMIT 3 OFFSET 2",
        "SELECT b FROM o ORDER BY b LIMIT 3",
        "SELECT b FROM o LIMIT -1",
        "SELECT b FROM o",
    ] {
        let error = db.execute(sql).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the result has more than 2 rows",
            "{sql}"
        );
    }
}
