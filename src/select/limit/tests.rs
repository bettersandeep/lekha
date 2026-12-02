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

// Before ticket #205, each cut between two rows whose order SQL does not promise was an
// error. Now each row of this test is the row of SQLite 3.46.1: the section `same_order`.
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
        // Rows that are equal in the terms and have other values: the first one that
        // SQLite reads is first.
        ("SELECT a, b FROM o ORDER BY a LIMIT 1", "NULL,2"),
        ("SELECT a, b FROM o ORDER BY a DESC LIMIT 2", "3,5 | 2,1"),
        (
            "SELECT a, b FROM o ORDER BY a LIMIT 5",
            "NULL,2 | NULL,6 | 1,4 | 1.5,3 | 2,1",
        ),
        ("SELECT b FROM o ORDER BY a LIMIT 1", "2"),
        // The groups of a `GROUP BY` with no `ORDER BY` come in the order of the terms.
        ("SELECT a FROM o GROUP BY a LIMIT 2", "NULL | 1"),
        (
            "SELECT a FROM o GROUP BY a LIMIT 5",
            "NULL | 1 | 1.5 | 2 | 3",
        ),
        ("SELECT a FROM o GROUP BY a LIMIT 0", ""),
        // Two tables with no `WHERE`: the first table of the `FROM` is the outer loop.
        ("SELECT o.b FROM o, o AS p LIMIT 1", "1"),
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

/// The tables of ticket #205: the measurements of the section `same_order`. `q` is not in
/// the order of its key, and `g` has NULL, a real number and equal values in `a` and `b`.
/// Ticket #209: `SELECT id FROM q` with no `LIMIT` gives the order of the key, as SQLite 3.46.1
/// does (section `mod scan`, file `.yt/changed.sql`). It gave the order of the inserts before.
const TABLES_205: [(&str, &str); 14] = [
    ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
    (
        "INSERT INTO t VALUES (1, 10), (1, 20), (2, 5), (3, NULL)",
        "",
    ),
    ("CREATE TABLE p(id INTEGER PRIMARY KEY, v INTEGER)", ""),
    ("INSERT INTO p VALUES (1, 7), (2, 8), (3, 9)", ""),
    ("CREATE TABLE q(id INTEGER PRIMARY KEY, v INTEGER)", ""),
    (
        "INSERT INTO q VALUES (5, 1), (2, 2), (9, 1), (-3, NULL), (7, 2), (0, 3)",
        "",
    ),
    ("CREATE TABLE g(a INTEGER, b INTEGER, c INTEGER)", ""),
    (
        "INSERT INTO g VALUES (2, 1, 5), (NULL, 2, 1), (1, 1, 7), (2, 2, 2), (1.5, 1, 3), \
         (1, 2, 4), (NULL, 1, 6), (3, 1, 8)",
        "",
    ),
    ("CREATE TABLE xx(a INTEGER, b INTEGER)", ""),
    ("CREATE INDEX xxa ON xx(a)", ""),
    ("INSERT INTO xx VALUES (3, 1), (1, 2), (2, 3), (1, 4)", ""),
    ("CREATE TABLE m(id INTEGER PRIMARY KEY, b INTEGER)", ""),
    ("INSERT INTO m VALUES (3, 3), (1, 1), (2, 2)", ""),
    ("SELECT id FROM q", "-3 | 0 | 2 | 5 | 7 | 9"),
];

/// Checks each statement against its result, on the tables of `TABLES_205`.
fn on_tables_205(cases: &[(&str, &str)]) {
    let mut all = TABLES_205.to_vec();
    all.extend_from_slice(cases);
    check(&all);
}

// Ticket #205. One table with an `INTEGER PRIMARY KEY` and no `ORDER BY`: the rows of a
// `LIMIT` come in the order of the key.
#[test]
fn limit_on_a_table_with_a_primary_key_reads_the_rows_in_the_order_of_the_key() {
    on_tables_205(&[
        ("SELECT * FROM p LIMIT 2", "1,7 | 2,8"),
        ("SELECT * FROM q LIMIT 2", "-3,NULL | 0,3"),
        ("SELECT id FROM q LIMIT 3 OFFSET 2", "2 | 5 | 7"),
        ("SELECT v FROM q WHERE v > 1 LIMIT 2", "3 | 2"),
        (
            "SELECT id, v FROM q WHERE id > 0 LIMIT 2 OFFSET 1",
            "5,1 | 7,2",
        ),
        ("SELECT id FROM q WHERE id IN (9, 2, 7) LIMIT 2", "2 | 7"),
        ("SELECT id FROM q LIMIT -1 OFFSET 4", "7 | 9"),
        (
            "SELECT (SELECT id FROM q LIMIT 1), (SELECT v FROM q LIMIT 1 OFFSET 3)",
            "-3,1",
        ),
        (
            "SELECT id FROM q WHERE id = 9 OR id = 2 OR id = 5 LIMIT 2",
            "2 | 5",
        ),
        (
            "SELECT id FROM q WHERE id IN (SELECT id + 0 FROM q WHERE v > 1) LIMIT 2",
            "0 | 2",
        ),
    ]);
}

// Ticket #205. `GROUP BY` with no `ORDER BY`: the groups of a `LIMIT` come in the order of
// the terms, NULL first.
#[test]
fn limit_on_groups_reads_the_groups_in_the_order_of_the_terms() {
    on_tables_205(&[
        ("SELECT a FROM t GROUP BY a LIMIT 1", "1"),
        ("SELECT a FROM g GROUP BY a LIMIT 2", "NULL | 1"),
        (
            "SELECT a, count(*) FROM g GROUP BY a LIMIT 2 OFFSET 2",
            "1.5,1 | 2,2",
        ),
        (
            "SELECT a, b, sum(c) FROM g GROUP BY a, b LIMIT 3 OFFSET 1",
            "NULL,2,1 | 1,1,7 | 1,2,4",
        ),
        (
            "SELECT b, a FROM g GROUP BY b, a LIMIT 4",
            "1,NULL | 1,1 | 1,1.5 | 1,2",
        ),
        (
            "SELECT a + b, count(*) FROM g GROUP BY a + b LIMIT 2",
            "NULL,2 | 2,1",
        ),
        (
            "SELECT a, max(c) FROM g WHERE c > 1 GROUP BY a HAVING count(*) > 1 LIMIT 1",
            "1,7",
        ),
        (
            "SELECT v, count(*) FROM q GROUP BY v LIMIT 2",
            "NULL,1 | 1,2",
        ),
        (
            "SELECT g.b, q.v, count(*) FROM g, q GROUP BY g.b, q.v LIMIT 3",
            "1,NULL,5 | 1,1,10 | 1,2,10",
        ),
        (
            "SELECT DISTINCT count(*) FROM g GROUP BY a LIMIT 2",
            "2 | 1",
        ),
        (
            "SELECT count(*) FROM g GROUP BY a LIMIT 3 OFFSET 1",
            "2 | 1 | 2",
        ),
    ]);
}

// Ticket #205. `ORDER BY` with equal sort keys at the cut: the rows that are equal in each
// term keep the order in which SQLite reads them. The groups of a `GROUP BY` come in the
// order of `Grouping::directions` before the sort.
#[test]
fn limit_between_rows_with_equal_sort_keys_keeps_the_order_of_the_rows() {
    on_tables_205(&[
        ("SELECT a, b FROM t ORDER BY a LIMIT 1", "1,10"),
        ("SELECT a, b FROM g ORDER BY a LIMIT 1", "NULL,2"),
        (
            "SELECT a, c FROM g ORDER BY a DESC LIMIT 2 OFFSET 1",
            "2,5 | 2,2",
        ),
        ("SELECT c FROM g ORDER BY b LIMIT 3", "5 | 7 | 3"),
        (
            "SELECT c FROM g ORDER BY b DESC, a LIMIT 2 OFFSET 1",
            "4 | 2",
        ),
        (
            "SELECT id, v FROM q ORDER BY v LIMIT 2 OFFSET 1",
            "5,1 | 9,1",
        ),
        (
            "SELECT c FROM g WHERE c > 1 ORDER BY a NULLS LAST LIMIT 3",
            "7 | 4 | 3",
        ),
        (
            "SELECT a, b, count(*) FROM g GROUP BY a, b ORDER BY a DESC LIMIT 3",
            "3,1,1 | 2,1,1 | 2,2,1",
        ),
        (
            "SELECT a, count(*) FROM g GROUP BY a ORDER BY count(*) DESC LIMIT 3",
            "2,2 | 1,2 | NULL,2",
        ),
        (
            "SELECT a, count(*) FROM g GROUP BY a ORDER BY 2 LIMIT 2",
            "1.5,1 | 3,1",
        ),
        (
            "SELECT a, b, count(*) FROM g GROUP BY a, b ORDER BY b DESC, count(*) LIMIT 4",
            "2,2,1 | 1,2,1 | NULL,2,1 | 3,1,1",
        ),
        (
            "SELECT DISTINCT a, b FROM g ORDER BY b LIMIT 3",
            "2,1 | 1,1 | 1.5,1",
        ),
        (
            "SELECT g.c, q.id FROM g, q ORDER BY g.b LIMIT 3",
            "5,-3 | 5,0 | 5,2",
        ),
        (
            "SELECT g.c, q.id FROM g, q ORDER BY q.v DESC LIMIT 3 OFFSET 1",
            "1,0 | 7,0 | 2,0",
        ),
        (
            "SELECT a, count(*) FROM g GROUP BY a ORDER BY count(*) DESC NULLS FIRST LIMIT 4",
            "2,2 | 1,2 | NULL,2 | 3,1",
        ),
    ]);
}

// Ticket #205, the review of its pull request. A `GROUP BY` with a term that is an `INTEGER
// PRIMARY KEY`: SQLite reads the table in the order of the key and makes no sort, so the
// groups come in that order, also with a `DESC` in the `ORDER BY`. Section
// `Grouping::directions`.
#[test]
fn limit_on_groups_of_a_primary_key_reads_the_groups_in_the_order_of_the_key() {
    on_tables_205(&[
        (
            "SELECT id, count(*) FROM p GROUP BY id ORDER BY count(*) DESC LIMIT 1",
            "1,1",
        ),
        (
            "SELECT id, count(*) FROM q GROUP BY id ORDER BY count(*) DESC LIMIT 2 OFFSET 1",
            "0,1 | 2,1",
        ),
        (
            "SELECT v, id FROM q GROUP BY v, id LIMIT 3",
            "NULL,-3 | 3,0 | 2,2",
        ),
        (
            "SELECT id, v FROM q GROUP BY id, v ORDER BY count(*) DESC, max(v) DESC LIMIT 3",
            "0,3 | 2,2 | 7,2",
        ),
        (
            "SELECT id FROM q WHERE v > 0 GROUP BY id ORDER BY sum(v) DESC LIMIT 2",
            "0 | 2",
        ),
        (
            "SELECT q.id, count(*) FROM g, q GROUP BY q.id ORDER BY count(*) DESC LIMIT 2",
            "-3,8 | 0,8",
        ),
        (
            "SELECT v, id FROM q GROUP BY v, id ORDER BY count(*), max(v) DESC LIMIT 2",
            "3,0 | 2,2",
        ),
        // An expression of the key is no key: the rule of the `DESC`.
        (
            "SELECT id + 0, count(*) FROM q GROUP BY id + 0 ORDER BY count(*) DESC LIMIT 2",
            "9,1 | 7,1",
        ),
        // A key next to another term of a second table, with a `DESC`: not measured, so a
        // cut that is not sure is the error. SQLite gives `(1, 9, 2)`.
        (
            "SELECT g.a, q.id, count(*) FROM g, q GROUP BY g.a, q.id ORDER BY count(*) DESC, \
             max(g.c) DESC LIMIT 1",
            UNSURE,
        ),
        (
            "SELECT g.a, q.id, count(*) FROM g, q GROUP BY g.a, q.id LIMIT 2",
            "NULL,-3,2 | NULL,0,2",
        ),
    ]);
}

// Ticket #205. Two tables or more with no `ORDER BY` and no `WHERE`: the first table of the
// `FROM` is the outer loop. With a `WHERE`, SQLite picks the order of the loops, so the
// error stays: it gives `(5, 0)`, `(1, 0)`, `(7, 0)`, then `(3, -3)`, `(5, -3)`, `(6, -3)`.
#[test]
fn limit_on_two_tables_with_no_where_reads_the_first_table_as_the_outer_loop() {
    on_tables_205(&[
        ("SELECT t.a FROM t, p LIMIT 1", "1"),
        ("SELECT g.c, q.id FROM g, q LIMIT 3", "5,-3 | 5,0 | 5,2"),
        (
            "SELECT g.c, q.id FROM q, g LIMIT 3 OFFSET 7",
            "8,-3 | 5,0 | 1,0",
        ),
        (
            "SELECT g.c, h.c FROM g, g AS h LIMIT 2 OFFSET 8",
            "1,5 | 1,1",
        ),
        (
            "SELECT q.id, r.id FROM q, q AS r LIMIT 3 OFFSET 5",
            "-3,9 | 0,-3 | 0,0",
        ),
        ("SELECT g.c FROM g CROSS JOIN q LIMIT 2 OFFSET 5", "5 | 1"),
        (
            "SELECT g.c, q.id, h.c FROM g, q, g AS h LIMIT 3 OFFSET 47",
            "5,9,8 | 1,-3,5 | 1,-3,1",
        ),
        ("SELECT g.c FROM g, q LIMIT 1", "5"),
        ("SELECT g.c, q.id FROM g, q WHERE q.v > 1 LIMIT 3", UNSURE),
        ("SELECT g.c, q.id FROM g, q WHERE g.b = 1 LIMIT 3", UNSURE),
    ]);
}

// Ticket #205. `DISTINCT` with no `ORDER BY`: the first one of two equal rows stays, in the
// order in which SQLite reads the rows.
#[test]
fn limit_on_distinct_rows_keeps_the_first_row_of_each_value() {
    on_tables_205(&[
        ("SELECT DISTINCT a FROM g LIMIT 3", "2 | NULL | 1"),
        ("SELECT DISTINCT a, b FROM g LIMIT 2 OFFSET 2", "1,1 | 2,2"),
        ("SELECT DISTINCT b FROM g WHERE c > 1 LIMIT 1 OFFSET 1", "2"),
        ("SELECT DISTINCT v FROM q LIMIT 2", "NULL | 3"),
        ("SELECT DISTINCT a + b FROM g LIMIT 3", "3 | NULL | 2"),
        (
            "SELECT DISTINCT g.b, q.v FROM g, q LIMIT 4",
            "1,NULL | 1,3 | 1,2 | 1,1",
        ),
        ("SELECT DISTINCT id FROM q LIMIT 2", "-3 | 0"),
    ]);
}

// Ticket #205. A table with an index: SQLite reads the index for some statements and the
// table for others, so no one rule gives its order, and the error stays. SQLite gives `1`,
// `1`, then `(3, 1)`, `(1, 2)`, then `2`, then `(1, 2)`.
#[test]
fn limit_on_a_table_with_an_index_and_no_sure_order_is_an_error() {
    on_tables_205(&[
        ("SELECT a FROM xx LIMIT 2", UNSURE),
        ("SELECT a, b FROM xx LIMIT 2", UNSURE),
        ("SELECT b FROM xx ORDER BY a LIMIT 1", UNSURE),
        ("SELECT a, count(*) FROM xx GROUP BY a LIMIT 1", UNSURE),
        // A cut that is sure works as before.
        ("SELECT a, b FROM xx ORDER BY b LIMIT 2", "3,1 | 1,2"),
    ]);
}

// Ticket #205. SQLite does not compute the items of a row that an offset removes, when it
// reads the rows with no sort and no `DISTINCT`: also for a primary key, for two tables and
// for the groups of a `GROUP BY`. The row with `b = 1` is "integer overflow" in the items.
#[test]
fn offset_computes_no_item_of_a_row_that_it_removes_in_each_form() {
    let overflow = "error: integer overflow";
    let two = "9223372036854775807 | 9223372036854775806";
    on_tables_205(&[
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM m LIMIT 1",
            overflow,
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM m LIMIT 2 OFFSET 1",
            two,
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM m WHERE id > 0 LIMIT 2 OFFSET 1",
            two,
        ),
        (
            "SELECT abs(m.b - 9223372036854775807 - 2) FROM m, m AS n LIMIT 2 OFFSET 3",
            "9223372036854775807 | 9223372036854775807",
        ),
        (
            "SELECT abs(m.b - 9223372036854775807 - 2) FROM m, m AS n LIMIT 2 OFFSET 2",
            overflow,
        ),
        (
            "SELECT abs(n.b - 9223372036854775807 - 2) FROM m, m AS n LIMIT 2 OFFSET 1",
            two,
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM m GROUP BY b LIMIT 2 OFFSET 1",
            two,
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2), count(*) FROM m GROUP BY b LIMIT 2 \
             OFFSET 1",
            "9223372036854775807,1 | 9223372036854775806,1",
        ),
        // These parts are computed for each row or group.
        (
            "SELECT b FROM m GROUP BY b HAVING abs(b - 9223372036854775807 - 2) > 0 LIMIT 2 \
             OFFSET 1",
            overflow,
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM m GROUP BY b ORDER BY count(*), b \
             LIMIT 2 OFFSET 1",
            overflow,
        ),
        (
            "SELECT DISTINCT abs(b - 9223372036854775807 - 2) FROM m LIMIT 2 OFFSET 1",
            overflow,
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM m ORDER BY b LIMIT 2 OFFSET 1",
            overflow,
        ),
        // SQLite gives the two rows for these two: it reads the rows in the order of the
        // `ORDER BY` with no sort. The engine sorts, and computes each row before the sort.
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM m GROUP BY b ORDER BY b LIMIT 2 \
             OFFSET 1",
            overflow,
        ),
        (
            "SELECT abs(b - 9223372036854775807 - 2) FROM m ORDER BY id LIMIT 2 OFFSET 1",
            overflow,
        ),
    ]);
}

// Ticket #205. A real number as a limit and as an offset: measured again, and the rule of
// ticket #154 holds. The test `real_number_at_the_end_of_the_integers_is_a_datatype_mismatch`
// has the smallest and the largest integer.
#[test]
fn negative_real_number_that_is_an_integer_is_that_integer() {
    on_tables(&[
        ("SELECT b FROM o LIMIT -1.0", ALL),
        ("SELECT b FROM o LIMIT 2 OFFSET -1.0", "1 | 2"),
        (
            "SELECT b FROM o LIMIT 0 OFFSET CAST(-9223372036854775807 - 1 AS REAL)",
            "",
        ),
    ]);
}

// Ticket #205. With a `LIMIT`, a statement holds no more rows than the limit of result rows
// and the rows of the `LIMIT` and `OFFSET`: the sort keeps the rows of the cut only, and a
// row above the limit is the error at once. The table has 1000 rows and the limit is 5.
#[test]
fn result_row_limit_holds_before_the_cut_of_a_limit() {
    let values: Vec<String> = (0..1000).map(|value| format!("({value})")).collect();
    let mut db = Database::new();
    db.execute("CREATE TABLE big(b INTEGER)").unwrap();
    db.execute(&format!("INSERT INTO big VALUES{}", values.join(",")))
        .unwrap();
    db.set_result_row_limit(5);
    for (sql, want) in [
        ("SELECT b FROM big ORDER BY b DESC LIMIT 1", 1),
        ("SELECT b FROM big ORDER BY b / 100, b DESC LIMIT 5", 5),
        ("SELECT b FROM big ORDER BY b LIMIT 5 OFFSET 990", 5),
        ("SELECT b / 100 FROM big GROUP BY b / 100 LIMIT 5", 5),
        ("SELECT DISTINCT b / 400 FROM big ORDER BY 1 LIMIT 2", 2),
    ] {
        let rows = db.execute(sql).map(|rows| rows.len());
        assert_eq!(rows.map_err(|error| error.to_string()), Ok(want), "{sql}");
    }
    for sql in [
        "SELECT b FROM big ORDER BY b DESC LIMIT 6",
        "SELECT b FROM big ORDER BY b LIMIT -1 OFFSET 990",
        "SELECT b / 100 FROM big GROUP BY b / 100 LIMIT 6",
    ] {
        let error = db.execute(sql).unwrap_err();
        assert_eq!(
            error.to_string(),
            "the result has more than 5 rows",
            "{sql}"
        );
    }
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
