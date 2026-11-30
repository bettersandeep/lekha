//! Tests of the subqueries. Each expected value is the answer of SQLite 3.46.1 for the same
//! statement, except where a comment says that SQLite gives a value and this engine an error.
//! Measurements: `docs/sqlite-measurements.md`, sections `mod subquery`, `Parser::subselect`
//! and `Rows`.

use super::super::Table;
use super::super::testing::{check, check_on, run};
use crate::Database;

/// The tables of the measurements: `t` and `u` have rows, `e` has none, `r` has real
/// numbers and `tx` has a text.
fn tables() -> Vec<Table> {
    check(&[
        ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
        ("INSERT INTO t VALUES(1, 10),(2, 20),(NULL, 30)", ""),
        ("CREATE TABLE u(a INTEGER, c INTEGER)", ""),
        ("INSERT INTO u VALUES(1, 100),(1, 200),(5, 500)", ""),
        ("CREATE TABLE e(a INTEGER)", ""),
        ("CREATE TABLE r(x FLOAT)", ""),
        ("INSERT INTO r VALUES(1.0),(2.5)", ""),
        ("CREATE TABLE tx(s TEXT)", ""),
        ("INSERT INTO tx VALUES('a')", ""),
    ])
}

/// A sum of `terms` times the literal 1: an expression of the height `terms`.
fn sum_of(terms: usize) -> String {
    vec!["1"; terms].join(" + ")
}

const TOO_HIGH: &str = "error: Expression tree is too large (maximum depth 1000)";

#[test]
fn in_with_a_subquery_follows_the_matrix() {
    check_on(
        &mut tables(),
        &[
            (
                "SELECT 1 IN (SELECT 1), 2 IN (SELECT 1), 1 NOT IN (SELECT 1), \
                 2 NOT IN (SELECT 1)",
                "1,0,0,1",
            ),
            // A subquery with no row, also with NULL on the left.
            (
                "SELECT 1 IN (SELECT a FROM e), NULL IN (SELECT a FROM e), \
                 1 NOT IN (SELECT a FROM e), NULL NOT IN (SELECT a FROM e)",
                "0,0,1,1",
            ),
            (
                "SELECT 1 IN (SELECT 1 FROM t WHERE a = 5), \
                 NULL IN (SELECT 1 FROM t WHERE a = 5)",
                "0,0",
            ),
            // A row that is NULL.
            (
                "SELECT 1 IN (SELECT a FROM t), 3 IN (SELECT a FROM t), \
                 NULL IN (SELECT a FROM t), 3 NOT IN (SELECT a FROM t), \
                 1 NOT IN (SELECT a FROM t), NULL NOT IN (SELECT a FROM t)",
                "1,NULL,NULL,NULL,0,NULL",
            ),
            (
                "SELECT 3 IN (SELECT NULL), NULL IN (SELECT 1), NULL IN (SELECT NULL), \
                 3 NOT IN (SELECT NULL), 5 IN (SELECT a FROM u), 2 IN (SELECT a FROM u), \
                 2 NOT IN (SELECT a FROM u), NULL IN (SELECT a FROM u)",
                "NULL,NULL,NULL,NULL,1,0,1,NULL",
            ),
        ],
    );
}

#[test]
fn in_with_a_subquery_compares_an_integer_and_a_real_number() {
    let mut tables = tables();
    check_on(
        &mut tables,
        &[
            (
                "SELECT 1 IN (SELECT x FROM r), 1.0 IN (SELECT 1), \
                 CAST(1 AS REAL) IN (SELECT a FROM t), 2.5 IN (SELECT x FROM r), \
                 2 IN (SELECT x FROM r), 1 NOT IN (SELECT x FROM r)",
                "1,1,1,1,0,0",
            ),
            // The column of the type FLOAT stores the integer as a real number.
            ("INSERT INTO r VALUES(9007199254740992)", ""),
            ("SELECT 9007199254740992 IN (SELECT x + 0 FROM r)", "1"),
        ],
    );
    // No real number is equal to the integer 9007199254740993. SQLite gives 1 for the first
    // and the third one, where a side is a real column or a cast to REAL, and 0 for the
    // second one. The engine does not have these types of SQLite, so each one is an error.
    for sql in [
        "SELECT 9007199254740993 IN (SELECT x FROM r)",
        "SELECT 9007199254740993 IN (SELECT x + 0 FROM r)",
        "SELECT CAST(9007199254740993 AS REAL) IN (SELECT 9007199254740993)",
    ] {
        assert_eq!(
            run(&mut tables, sql),
            "error: IN with a subquery that compares a real number and an integer that no \
             real number is equal to is not supported",
            "{sql}"
        );
    }
}

#[test]
fn subquery_with_two_result_columns_is_the_error_of_sqlite() {
    let two = "error: sub-select returns 2 columns - expected 1";
    check_on(
        &mut tables(),
        &[
            ("SELECT 1 IN (SELECT 1, 2)", two),
            ("SELECT 1 IN (SELECT * FROM t)", two),
            // The number of columns is an error before a row is read.
            ("SELECT 1 IN (SELECT a, a FROM e)", two),
            ("SELECT 1 NOT IN (SELECT 1, 2)", two),
            ("SELECT 1 IN (SELECT 1, 2 FROM e)", two),
            ("SELECT 1 IN (SELECT * FROM e)", "0"),
        ],
    );
}

#[test]
fn in_with_a_subquery_in_a_select_with_from() {
    check_on(
        &mut tables(),
        &[
            ("SELECT a FROM t WHERE a IN (SELECT a FROM t)", "1 | 2"),
            ("SELECT a FROM t WHERE a IN (SELECT a FROM u)", "1"),
            (
                "SELECT a, a IN (SELECT a FROM u), a NOT IN (SELECT a FROM u), \
                 a IN (SELECT a FROM e) FROM t",
                "1,1,0,0 | 2,0,1,0 | NULL,NULL,NULL,0",
            ),
            // More than one subquery in one expression, and an alias in the subquery.
            (
                "SELECT a FROM t WHERE a IN (SELECT a FROM u) \
                 AND b IN (SELECT b FROM t WHERE b > 10) OR a IN (SELECT a FROM e)",
                "",
            ),
            (
                "SELECT a FROM t WHERE a IN (SELECT a FROM t AS x WHERE x.b >= 20)",
                "2",
            ),
            ("SELECT a FROM t WHERE a IN (SELECT t.a FROM t)", "1 | 2"),
            // A subquery in a subquery.
            (
                "SELECT a FROM t WHERE a IN \
                 (SELECT a FROM u WHERE c IN (SELECT c FROM u WHERE c > 100))",
                "1",
            ),
            // With an aggregate function, with `GROUP BY` and in an `INSERT ... SELECT`.
            ("SELECT COUNT(*) FROM t WHERE a IN (SELECT a FROM u)", "1"),
            (
                "SELECT SUM(a IN (SELECT a FROM u)), MAX(a) IN (SELECT a FROM t) FROM t",
                "1,1",
            ),
            (
                "SELECT a FROM t GROUP BY a HAVING a IN (SELECT a FROM u)",
                "1",
            ),
            (
                "INSERT INTO e SELECT a FROM t WHERE a IN (SELECT a FROM u)",
                "",
            ),
            ("SELECT a FROM e", "1"),
        ],
    );
}

#[test]
fn subquery_of_an_in_is_each_select_that_the_engine_runs() {
    check_on(
        &mut tables(),
        &[
            (
                "SELECT 1 IN (SELECT COUNT(*) FROM u), 3 IN (SELECT COUNT(*) FROM u), \
                 0 IN (SELECT COUNT(*) FROM e), 1 IN (SELECT DISTINCT a FROM u ORDER BY 1), \
                 5 IN (SELECT a FROM u GROUP BY a), NULL IN (SELECT MAX(a) FROM e), \
                 1 IN (SELECT MAX(a) FROM e)",
                "0,1,1,1,1,NULL,NULL",
            ),
            (
                "SELECT 1 IN (SELECT ALL 1), 1 IN (SELECT DISTINCT 1), 1 IN (SELECT 1 AS x), \
                 1 IN (SELECT 1 ORDER BY 1), 1 IN (SELECT 1 FROM t)",
                "1,1,1,1,1",
            ),
            // The `IN` with all on its left is the left operand of an operator after it.
            (
                "SELECT 1 IN (SELECT 1) + 1, NOT 1 IN (SELECT 1), 1 IN (SELECT 1) = 1, \
                 2 * 1 IN (SELECT 2), 1 IN (SELECT 1) IN (SELECT 1), 1 + 1 IN (SELECT 2) * 2",
                "2,0,1,1,1,2",
            ),
        ],
    );
}

#[test]
fn name_in_the_subquery_of_an_in_is_a_column_of_its_own_from() {
    check_on(
        &mut tables(),
        &[
            // SQLite gives the row 1 for the first one, three rows for the second one and
            // no row for the third one: `t.a` and `b` are columns of the outer query there.
            (
                "SELECT a FROM t WHERE 100 IN (SELECT c FROM u WHERE u.a = t.a)",
                "error: no such column: t.a",
            ),
            (
                "SELECT a FROM t WHERE b IN (SELECT b FROM u)",
                "error: no such column: b",
            ),
            (
                "SELECT a FROM t WHERE a IN (SELECT c / b FROM u)",
                "error: no such column: b",
            ),
            // SQLite gives an error for the rest.
            (
                "SELECT a FROM t WHERE c IN (SELECT a FROM u)",
                "error: no such column: c",
            ),
            (
                "SELECT 1 IN (SELECT nosuch FROM t)",
                "error: no such column: nosuch",
            ),
            (
                "SELECT 1 IN (SELECT a FROM nosuch)",
                "error: no such table: nosuch",
            ),
        ],
    );
}

#[test]
fn text_value_in_a_row_of_the_subquery_is_an_error() {
    let text = "error: text in an expression is not supported";
    check_on(
        &mut tables(),
        &[
            // SQLite gives 0 and NULL.
            ("SELECT 1 IN (SELECT s FROM tx)", text),
            ("SELECT NULL IN (SELECT s FROM tx)", text),
            ("SELECT a FROM t WHERE a IN (SELECT s FROM tx)", text),
        ],
    );
}

#[test]
fn error_of_arithmetic_with_an_in_and_a_subquery() {
    check_on(
        &mut tables(),
        &[
            // A subquery with no row does not need its left operand.
            ("SELECT 9223372036854775807 + 1 IN (SELECT a FROM e)", "0"),
            // SQLite gives 0 for the next two: the overflow is a real number there.
            (
                "SELECT 1 IN (SELECT 9223372036854775807 + 1)",
                "error: integer overflow",
            ),
            (
                "SELECT 9223372036854775807 + 1 IN (SELECT a FROM t)",
                "error: integer overflow",
            ),
        ],
    );
}

#[test]
fn other_forms_stay_errors() {
    let mut tables = tables();
    for sql in [
        // SQLite gives a value for each one up to the `DELETE`.
        "SELECT 1 IN e",
        "SELECT (1, 2) IN (SELECT 1, 2)",
        "SELECT * FROM (SELECT 1)",
        "INSERT INTO e VALUES(1 IN (SELECT 1))",
        "INSERT INTO e VALUES((SELECT 7))",
        "DELETE FROM e WHERE a IN (SELECT 1)",
        // SQLite gives an error for the rest.
        "SELECT 1 IN t",
        "SELECT 1 IN nosuch",
        "SELECT 1 IN (SELECT 1,)",
        "SELECT 1 IN (SELECT 1) (2)",
        "SELECT 1 IN (SELECT)",
        "SELECT 1 IN (SELECT 1",
        "SELECT 1 IN SELECT 1",
    ] {
        let result = run(&mut tables, sql);
        assert!(result.starts_with("error: "), "{sql}: {result}");
    }
    check_on(
        &mut tables,
        &[
            (
                "INSERT INTO e VALUES(1 IN (SELECT 1))",
                "error: a subquery is not supported in this statement",
            ),
            (
                "DELETE FROM e WHERE a IN (SELECT 1)",
                "error: a subquery is not supported in this statement",
            ),
            (
                "SELECT 1 IN e",
                "error: IN with a right side that is not a list in parentheses is not supported",
            ),
            ("SELECT a FROM e", ""),
        ],
    );
}

#[test]
fn list_of_one_subquery_is_that_subquery() {
    check_on(
        &mut tables(),
        &[
            // The rows of the subquery are the list, so no row gives 0 and not NULL.
            (
                "SELECT 1 IN ((SELECT a FROM e)), 1 IN (((SELECT a FROM e))), \
                 NULL IN ((SELECT a FROM e)), 1 NOT IN ((SELECT a FROM e)), \
                 NULL NOT IN ((SELECT a FROM e))",
                "0,0,0,1,1",
            ),
            (
                "SELECT 1 IN ((SELECT a FROM u)), 5 IN ((SELECT a FROM u)), \
                 2 IN ((SELECT a FROM u)), 5 NOT IN ((SELECT a FROM u)), \
                 3 IN ((SELECT a FROM t))",
                "1,1,0,0,NULL",
            ),
            // Each other list has the value of the subquery as an element.
            (
                "SELECT 1 IN ((SELECT a FROM e) + 0), 1 IN (+(SELECT a FROM e)), \
                 1 IN ((SELECT a FROM e), 2), 1 IN ((SELECT 1)), 1 IN ((SELECT 2), 1), \
                 1 IN ((SELECT 2), (SELECT NULL))",
                "NULL,NULL,NULL,1,1,NULL",
            ),
            (
                "SELECT 1 IN ((SELECT 1, 2))",
                "error: sub-select returns 2 columns - expected 1",
            ),
            // SQLite gives the row 1: `t.a` is a column of the outer query there.
            (
                "SELECT a FROM t WHERE 100 IN ((SELECT c FROM u WHERE u.a = t.a))",
                "error: IN with a subquery that names a column of the outer query is not \
                 supported",
            ),
        ],
    );
}

#[test]
fn subquery_as_an_operand_gives_the_first_column_of_its_row() {
    check_on(
        &mut tables(),
        &[
            (
                "SELECT (SELECT 1), (SELECT NULL), (SELECT a FROM e), (SELECT 1) + 1, \
                 (SELECT 1.5), - (SELECT 2), (SELECT 2) * (SELECT 3), ((SELECT 4))",
                "1,NULL,NULL,2,1.5,-2,6,4",
            ),
            (
                "SELECT (SELECT b FROM t WHERE a = 2), (SELECT c FROM u WHERE a = 9), \
                 (SELECT a FROM t WHERE a > 5), (SELECT x FROM r WHERE x > 2)",
                "20,NULL,NULL,2.5",
            ),
            ("SELECT (SELECT 1) AS x, EXISTS(SELECT 1) y", "1,1"),
            ("SELECT (SELECT (SELECT (SELECT (SELECT 7))))", "7"),
            (
                "SELECT (SELECT 1) IN (SELECT 1), 1 IN (SELECT (SELECT 1)), \
                 (SELECT 2) IN (1, (SELECT 2)), (SELECT 1) BETWEEN (SELECT 0) AND (SELECT 2)",
                "1,1,1,1",
            ),
            (
                "SELECT (SELECT a FROM u WHERE c = 500) = 5, \
                 (SELECT a FROM u WHERE c = 500) IS NULL, (SELECT a FROM e) IS NULL, \
                 COALESCE((SELECT a FROM e), 9), abs((SELECT - 3))",
                "1,0,1,9,3",
            ),
            (
                "SELECT CASE WHEN EXISTS(SELECT 1 FROM e) THEN 1 ELSE 2 END, \
                 CASE (SELECT 1) WHEN 1 THEN 5 END, CAST((SELECT 7) AS REAL)",
                "2,5,7.0",
            ),
            // The subquery can have an aggregate function.
            (
                "SELECT (SELECT COUNT(*) FROM t) - (SELECT COUNT(*) FROM u), \
                 (SELECT MAX(c) FROM u), (SELECT AVG(b) FROM t), (SELECT SUM(a) FROM e), \
                 (SELECT COUNT(*) FROM e)",
                "0,500,20.0,NULL,0",
            ),
            // In a `SELECT` with `FROM`: in an item, in a `CASE` and in the `WHERE`.
            (
                "SELECT a, (SELECT a FROM u WHERE c = 500) FROM t WHERE a = 1",
                "1,5",
            ),
            ("SELECT a FROM t WHERE b > (SELECT AVG(b) FROM t)", "NULL"),
            (
                "SELECT a, CASE WHEN b > (SELECT AVG(b) FROM t) THEN a * 2 ELSE b * 10 END \
                 FROM t",
                "1,100 | 2,200 | NULL,NULL",
            ),
            ("SELECT a FROM t WHERE a = (SELECT MAX(a) FROM t)", "2"),
            ("SELECT a FROM t WHERE (SELECT 1)", "1 | 2 | NULL"),
            ("SELECT a FROM t WHERE (SELECT 0)", ""),
            (
                "SELECT a FROM t WHERE (SELECT a FROM e) IS NULL AND EXISTS(SELECT 1 FROM u)",
                "1 | 2 | NULL",
            ),
            ("SELECT (SELECT 1) FROM e", ""),
            // Next to an aggregate function, with `GROUP BY` and in an `INSERT ... SELECT`.
            ("SELECT COUNT(*), (SELECT COUNT(*) FROM u) FROM t", "3,3"),
            (
                "SELECT SUM((SELECT 1)), COUNT(*) + (SELECT 1), \
                 MAX((SELECT COUNT(*) FROM u WHERE u.a = t.a)) FROM t",
                "3,4,2",
            ),
            (
                "INSERT INTO e SELECT (SELECT MAX(c) FROM u) FROM t \
                 WHERE EXISTS(SELECT 1 FROM u WHERE u.a = t.a)",
                "",
            ),
            ("SELECT a FROM e", "500"),
        ],
    );
}

#[test]
fn subquery_with_two_result_columns_as_an_operand_is_the_error_of_sqlite() {
    let two = "error: sub-select returns 2 columns - expected 1";
    check_on(
        &mut tables(),
        &[
            ("SELECT (SELECT 1, 2)", two),
            ("SELECT (SELECT * FROM t)", two),
            ("SELECT (SELECT 1, 2) + 1", two),
            ("SELECT (SELECT a, a FROM e)", two),
            // An `EXISTS` takes each number of result columns.
            (
                "SELECT EXISTS (SELECT 1, 2), EXISTS(SELECT * FROM t)",
                "1,1",
            ),
        ],
    );
}

#[test]
fn subquery_as_an_operand_with_two_rows_or_a_text_is_an_error() {
    let rows = "error: a subquery with more than one row is not supported";
    let text = "error: text in an expression is not supported";
    check_on(
        &mut tables(),
        &[
            // The value of the first row, as in SQLite: ticket #201, the section `first`.
            ("SELECT (SELECT a FROM u)", "1"),
            ("SELECT (SELECT c FROM u)", "100"),
            ("SELECT a, (SELECT a FROM u) FROM t", "1,1 | 2,1 | NULL,1"),
            ("SELECT (SELECT a FROM t ORDER BY 1)", "NULL"),
            ("SELECT (SELECT DISTINCT a FROM u)", "1"),
            // SQLite gives 1. The order of the groups is not sure here.
            ("SELECT (SELECT a FROM u GROUP BY a)", rows),
            (
                "SELECT a, (SELECT c FROM u WHERE u.a = t.a) FROM t",
                "1,100 | 2,NULL | NULL,NULL",
            ),
            (
                "SELECT a, (SELECT c FROM u WHERE u.a = t.a) FROM t WHERE a = 2",
                "2,NULL",
            ),
            ("SELECT (SELECT DISTINCT a FROM u WHERE a = 1)", "1"),
            // SQLite gives the text `a`.
            ("SELECT (SELECT s FROM tx)", text),
            ("SELECT 1 = (SELECT s FROM tx)", text),
            // SQLite gives a real number for the overflow.
            (
                "SELECT (SELECT 9223372036854775807 + 1)",
                "error: integer overflow",
            ),
            // The first row of the subquery, as in SQLite.
            ("SELECT 1 IN (1, (SELECT a FROM u))", "1"),
        ],
    );
}

#[test]
fn exists_gives_1_for_one_row_or_more_and_0_for_none() {
    check_on(
        &mut tables(),
        &[
            (
                "SELECT EXISTS(SELECT 1), EXISTS(SELECT a FROM e), NOT EXISTS(SELECT a FROM e), \
                 EXISTS(SELECT NULL), EXISTS(SELECT a FROM t), NOT EXISTS(SELECT 1), \
                 EXISTS(SELECT 0)",
                "1,0,1,1,1,0,1",
            ),
            (
                "SELECT EXISTS(SELECT COUNT(*) FROM e), EXISTS(SELECT MAX(a) FROM e), \
                 EXISTS(SELECT a FROM u WHERE a > 5), EXISTS(SELECT 1) + 1, \
                 - EXISTS(SELECT 1), exists(select 1)",
                "1,1,0,2,-1,1",
            ),
            (
                "SELECT EXISTS(SELECT 1) = 1, NOT EXISTS(SELECT 1) = 1, \
                 NOT EXISTS(SELECT 1) + 5, 1 = EXISTS(SELECT 1), EXISTS(SELECT 1) IN (1), \
                 EXISTS(SELECT 1) IS NULL",
                "1,0,0,1,1,0",
            ),
            (
                "SELECT EXISTS(SELECT 1 FROM e), (SELECT 1 FROM e), \
                 EXISTS(SELECT a FROM t GROUP BY a), \
                 EXISTS(SELECT a FROM t GROUP BY a HAVING a > 5), \
                 EXISTS(SELECT 1 FROM t WHERE a > 5)",
                "0,NULL,1,0,0",
            ),
            // A row with a text is a row.
            (
                "SELECT EXISTS(SELECT s FROM tx), EXISTS(SELECT * FROM tx), \
                 EXISTS(SELECT s FROM tx WHERE 0)",
                "1,1,0",
            ),
            (
                "SELECT a FROM t WHERE EXISTS(SELECT 1 FROM u WHERE u.a = t.a)",
                "1",
            ),
            (
                "SELECT a FROM t WHERE NOT EXISTS(SELECT 1 FROM u WHERE u.a = t.a)",
                "2 | NULL",
            ),
            (
                "SELECT a FROM t GROUP BY a HAVING EXISTS(SELECT 1 FROM u WHERE u.a = t.a)",
                "1",
            ),
        ],
    );
    let mut tables = tables();
    for sql in [
        // SQLite gives an error for each one.
        "SELECT EXISTS (1)",
        "SELECT EXISTS 1",
        "SELECT EXISTS",
        "SELECT EXISTS(SELECT nosuch FROM t)",
        "SELECT EXISTS(SELECT 1",
        "SELECT EXISTS()",
    ] {
        let result = run(&mut tables, sql);
        assert!(result.starts_with("error: "), "{sql}: {result}");
    }
}

// The section `Plan::run` of `docs/sqlite-measurements.md`. `abs(-9223372036854775807 - 1)`
// is the error "integer overflow" where SQLite and the engine compute it.
#[test]
fn exists_does_not_compute_the_items_of_its_subquery() {
    let lowest = "abs(-9223372036854775807 - 1)";
    let mut tables = tables();
    check_on(
        &mut tables,
        &[
            (
                &format!(
                    "SELECT EXISTS(SELECT 9223372036854775807 + 1), EXISTS(SELECT {lowest}), \
                     EXISTS(SELECT {lowest} FROM t), EXISTS(SELECT {lowest} FROM e), \
                     EXISTS(SELECT {lowest} FROM t WHERE a > 5), \
                     NOT EXISTS(SELECT {lowest} FROM t)"
                ),
                "1,1,1,0,0,0",
            ),
            // `DISTINCT` and `ORDER BY` do not compute them, and a subquery in an item with
            // two rows and a text in an expression are no error.
            (
                &format!(
                    "SELECT EXISTS(SELECT DISTINCT {lowest} FROM t), \
                     EXISTS(SELECT {lowest} FROM t ORDER BY 1), \
                     EXISTS(SELECT {lowest}, a FROM t ORDER BY 2), \
                     EXISTS(SELECT (SELECT a FROM u) FROM t), EXISTS(SELECT s + 1 FROM tx), \
                     EXISTS(SELECT 1, {lowest})"
                ),
                "1,1,1,1,1,1",
            ),
            // An aggregate function with no `GROUP BY`: the row is there, and the expression
            // around the function is not computed.
            (
                &format!(
                    "SELECT EXISTS(SELECT abs(MIN(a) - 9223372036854775807 - 2) FROM t), \
                     EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 4) FROM t), \
                     EXISTS(SELECT SUM({lowest}) FROM e), \
                     EXISTS(SELECT SUM({lowest}) FROM t WHERE a > 5)"
                ),
                "1,1,1,1",
            ),
            // For each row of the outer query.
            (
                &format!(
                    "SELECT a, EXISTS(SELECT {lowest} FROM u WHERE u.a = t.a), \
                     EXISTS(SELECT abs(t.a - 9223372036854775807 - 2)) FROM t"
                ),
                "1,1,1 | 2,0,1 | NULL,0,1",
            ),
            (
                "SELECT a FROM t WHERE EXISTS(SELECT abs(x.a - 9223372036854775807 - 2) \
                 FROM t AS x WHERE x.b < t.b)",
                "2 | NULL",
            ),
            ("CREATE TABLE w(a INTEGER)", ""),
            ("INSERT INTO w VALUES(9223372036854775807),(1)", ""),
        ],
    );
    let overflow = "error: integer overflow";
    // SQLite gives "integer overflow" for each one: the `WHERE`, the argument of an aggregate
    // function and the sum are computed. An operand and an `IN` compute their item.
    for sql in [
        format!("SELECT EXISTS(SELECT 1 FROM t WHERE {lowest} > 0)"),
        format!("SELECT EXISTS(SELECT SUM({lowest}) FROM t)"),
        format!("SELECT EXISTS(SELECT SUM({lowest}))"),
        "SELECT EXISTS(SELECT SUM(a) FROM w)".to_string(),
        format!("SELECT (SELECT {lowest})"),
        format!("SELECT 1 IN (SELECT {lowest})"),
        format!("SELECT (SELECT {lowest} FROM t WHERE a = 1)"),
    ] {
        assert_eq!(run(&mut tables, &sql), overflow, "{sql}");
    }
    // SQLite gives 1 for each one, and so does the engine since ticket #201: the items of a
    // subquery with `GROUP BY`, and of one with an aggregate function and no `FROM`, are
    // not computed.
    for sql in [
        format!("SELECT EXISTS(SELECT {lowest} FROM t GROUP BY a)"),
        "SELECT EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 2))".to_string(),
    ] {
        assert_eq!(run(&mut tables, &sql), "1", "{sql}");
    }
}

// Ticket #201, the section `Plan::run` of `docs/sqlite-measurements.md`: an `EXISTS` computes
// no item of a subquery with `GROUP BY`, `HAVING` or an aggregate function. It computes the
// `WHERE`, the arguments of the aggregate functions and the `HAVING`.
#[test]
fn exists_computes_no_item_of_a_subquery_with_groups_or_an_aggregate_function() {
    let lowest = "abs(-9223372036854775807 - 1)";
    let mut tables = tables();
    check_on(
        &mut tables,
        &[
            (
                &format!(
                    "SELECT EXISTS(SELECT {lowest} FROM t GROUP BY a), \
                     EXISTS(SELECT {lowest} FROM t GROUP BY a HAVING a > 5), \
                     EXISTS(SELECT {lowest} FROM t GROUP BY a HAVING 0), \
                     EXISTS(SELECT {lowest} FROM e GROUP BY a), \
                     EXISTS(SELECT {lowest} FROM t WHERE a > 5 GROUP BY a)"
                ),
                "1,0,0,0,0",
            ),
            (
                "SELECT EXISTS(SELECT abs(a - 9223372036854775807 - 2) FROM t GROUP BY a), \
                 EXISTS(SELECT DISTINCT abs(a - 9223372036854775807 - 2) FROM t GROUP BY a \
                 ORDER BY 1)",
                "1,1",
            ),
            (
                &format!(
                    "SELECT EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 2)), \
                     EXISTS(SELECT 1, abs(MAX(1) - 9223372036854775807 - 2)), \
                     EXISTS(SELECT (SELECT {lowest}) FROM t GROUP BY a)"
                ),
                "1,1,1",
            ),
            // For each row of the outer query.
            (
                &format!(
                    "SELECT a, EXISTS(SELECT {lowest} FROM u WHERE u.a = t.a GROUP BY c) FROM t"
                ),
                "1,1 | 2,0 | NULL,0",
            ),
            (
                "SELECT a, EXISTS(SELECT abs(COUNT(*) + t.a - 9223372036854775807 - 3)) FROM t",
                "1,1 | 2,1 | NULL,1",
            ),
        ],
    );
    // SQLite gives "integer overflow" for each one: the argument of an aggregate function,
    // the `HAVING` and the `WHERE` are computed.
    for sql in [
        format!("SELECT EXISTS(SELECT SUM({lowest}))"),
        format!("SELECT EXISTS(SELECT abs(SUM({lowest})))"),
        format!("SELECT EXISTS(SELECT COUNT({lowest}))"),
        format!("SELECT EXISTS(SELECT MIN({lowest}), 1)"),
        format!("SELECT EXISTS(SELECT MAX((SELECT {lowest})))"),
        format!("SELECT EXISTS(SELECT a FROM t GROUP BY a HAVING {lowest} > 0)"),
        "SELECT EXISTS(SELECT a FROM t GROUP BY a HAVING abs(a - 9223372036854775807 - 2) > 0)"
            .to_string(),
        "SELECT EXISTS(SELECT a FROM t GROUP BY a HAVING a IS NULL OR \
         abs(a - 9223372036854775807 - 2) > 0)"
            .to_string(),
        format!("SELECT EXISTS(SELECT a FROM t WHERE {lowest} > 0 GROUP BY a)"),
    ] {
        assert_eq!(run(&mut tables, &sql), "error: integer overflow", "{sql}");
    }
    // A `HAVING` with no `GROUP BY` and no aggregate function in an item. SQLite gives
    // "HAVING clause on a non-aggregate query" for each one.
    for sql in [
        "SELECT EXISTS(SELECT 1 HAVING 0)",
        "SELECT EXISTS(SELECT 1 HAVING COUNT(*) > 0)",
        "SELECT EXISTS(SELECT a FROM t HAVING 0)",
    ] {
        assert_eq!(
            run(&mut tables, sql),
            "error: unsupported syntax at Word(\"HAVING\")",
            "{sql}"
        );
    }
}

// Ticket #201, the section `first` of `docs/sqlite-measurements.md`: a subquery as an operand
// with two rows or more gives the value of its first row, when the first row is sure.
#[test]
fn subquery_as_an_operand_gives_the_value_of_its_first_row() {
    let mut tables = tables();
    check_on(
        &mut tables,
        &[
            ("CREATE TABLE v(a INTEGER, b INTEGER)", ""),
            (
                "INSERT INTO v VALUES(7, 1),(3, 2),(9, 3),(3, 4),(NULL, 5),(1, 6)",
                "",
            ),
            // One table with no primary key and no index: the order of the inserts.
            (
                "SELECT (SELECT a FROM v), (SELECT b FROM v), (SELECT a + b FROM v), \
                 (SELECT a FROM u), (SELECT c FROM u)",
                "7,1,8,1,100",
            ),
            (
                "SELECT (SELECT a FROM v WHERE b > 1), (SELECT a FROM v WHERE a < 5), \
                 (SELECT b FROM v WHERE a = 3), (SELECT b FROM v WHERE a IS NULL OR a = 1), \
                 (SELECT a FROM v WHERE b IN (6, 3))",
                "3,3,2,5,9",
            ),
            (
                "SELECT (SELECT DISTINCT a FROM v), (SELECT DISTINCT a FROM v WHERE b > 1), \
                 (SELECT ALL a FROM v WHERE b > 2), (SELECT DISTINCT a FROM u)",
                "7,3,9,1",
            ),
            (
                "SELECT (SELECT 1 FROM v), (SELECT NULL FROM v), (SELECT 1.5 FROM v), \
                 (SELECT a FROM u WHERE a = 1)",
                "1,NULL,1.5,1",
            ),
            // With `ORDER BY`: the first row of the sort.
            (
                "SELECT (SELECT a FROM v ORDER BY 1), (SELECT a FROM v ORDER BY 1 ASC), \
                 (SELECT a FROM v ORDER BY 1 DESC), (SELECT b FROM v ORDER BY 1 DESC), \
                 (SELECT a FROM v WHERE a > 1 ORDER BY 1), (SELECT a FROM t ORDER BY 1), \
                 (SELECT a FROM t ORDER BY 1 DESC)",
                "NULL,NULL,9,6,3,NULL,2",
            ),
            (
                "SELECT (SELECT DISTINCT a FROM v ORDER BY 1), \
                 (SELECT DISTINCT a FROM v ORDER BY 1 DESC), \
                 (SELECT a FROM v GROUP BY a ORDER BY 1), \
                 (SELECT a FROM v GROUP BY a ORDER BY 1 DESC), \
                 (SELECT a FROM u GROUP BY a ORDER BY 1 DESC)",
                "NULL,9,NULL,9,5",
            ),
            // Two tables with `ORDER BY`, and rows that are equal in the order.
            (
                "SELECT (SELECT t.a FROM t, u ORDER BY 1 DESC), \
                 (SELECT t.a + u.a FROM t, u WHERE t.a = 2 ORDER BY 1), \
                 (SELECT a FROM v WHERE a = 3 ORDER BY 1)",
                "2,3,3",
            ),
            // For each row of the outer query, and in each place of an expression.
            (
                "SELECT a, (SELECT c FROM u WHERE u.a = t.a), (SELECT b FROM v WHERE v.a > t.a), \
                 (SELECT b FROM v WHERE v.a > t.a ORDER BY 1 DESC), \
                 (SELECT v.a + t.a FROM v WHERE v.b > 1) FROM t",
                "1,100,1,4,4 | 2,NULL,1,4,5 | NULL,NULL,NULL,NULL,NULL",
            ),
            (
                "SELECT 7 IN ((SELECT a FROM v), 2), \
                 (SELECT a FROM v) + (SELECT b FROM v ORDER BY 1 DESC)",
                "1,13",
            ),
            // The item of the first row only, and each item with `ORDER BY`, as in SQLite:
            // the item of the second row, with `a = 3`, is an integer overflow.
            (
                "SELECT (SELECT abs(a - 9223372036854775807 - 4) FROM v)",
                "9223372036854775804",
            ),
            (
                "SELECT (SELECT abs(a - 9223372036854775807 - 4) FROM v ORDER BY 1)",
                "error: integer overflow",
            ),
            // The rows are in the order of the inserts after a `DELETE` too.
            ("DELETE FROM v WHERE b = 1 OR b = 6", ""),
            ("INSERT INTO v VALUES(4, 7)", ""),
            (
                "SELECT (SELECT a FROM v), (SELECT b FROM v), (SELECT a FROM v WHERE a > 3)",
                "3,2,9",
            ),
        ],
    );
}

// The forms where the first row is not sure stay the error of ticket #119. SQLite gives a
// value for each one: the section `first` of `docs/sqlite-measurements.md` has them.
#[test]
fn subquery_as_an_operand_with_a_first_row_that_is_not_sure_is_an_error() {
    let rows = "error: a subquery with more than one row is not supported";
    let mut tables = tables();
    check_on(
        &mut tables,
        &[
            ("CREATE TABLE p(k INTEGER PRIMARY KEY, v INTEGER)", ""),
            ("INSERT INTO p VALUES(5, 50),(2, 20),(9, 90),(1, 10)", ""),
            ("CREATE TABLE x(a INTEGER, b INTEGER)", ""),
            (
                "INSERT INTO x VALUES(7, 1),(3, 2),(9, 3),(3, 4),(NULL, 5),(1, 6)",
                "",
            ),
            ("SELECT (SELECT a FROM x), (SELECT b FROM x)", "7,1"),
            ("CREATE INDEX xa ON x(a)", ""),
            ("CREATE TABLE mix(a INTEGER, x FLOAT)", ""),
            ("INSERT INTO mix VALUES(1, 1.0),(1, 2.0),(2, 1.0)", ""),
            // A table with a primary key: SQLite gives 10, 1 and 20, in the order of the key.
            ("SELECT (SELECT v FROM p)", rows),
            ("SELECT (SELECT k FROM p)", rows),
            ("SELECT (SELECT v FROM p WHERE k > 1)", rows),
            // A table with an index: SQLite gives NULL, 1, 3 and NULL, and it reads the index
            // for some of them.
            ("SELECT (SELECT a FROM x)", rows),
            ("SELECT (SELECT b FROM x)", rows),
            ("SELECT (SELECT a FROM x WHERE a > 1)", rows),
            ("SELECT (SELECT DISTINCT a FROM x)", rows),
            // Two tables: SQLite gives 100 for both.
            ("SELECT (SELECT u.c FROM u, t)", rows),
            ("SELECT (SELECT u.c FROM u, t WHERE u.a = t.a)", rows),
            // `GROUP BY` with no `ORDER BY`: SQLite gives 1 and NULL.
            ("SELECT (SELECT a FROM u GROUP BY a)", rows),
            ("SELECT (SELECT a FROM t GROUP BY a)", rows),
            // The integer 1 and the real number 1.0 are equal in the order: SQLite gives
            // the integer 1.
            (
                "SELECT (SELECT CASE WHEN x = 1.0 AND a = 1 THEN a ELSE x END FROM mix \
                 ORDER BY 1)",
                rows,
            ),
            // One row, and `ORDER BY`, give a value for each of these tables.
            (
                "SELECT (SELECT v FROM p WHERE k = 9), (SELECT v FROM p ORDER BY 1 DESC), \
                 (SELECT a FROM x ORDER BY 1), (SELECT a FROM x ORDER BY 1 DESC), \
                 (SELECT x FROM mix ORDER BY 1), (SELECT x FROM mix ORDER BY 1 DESC), \
                 (SELECT a FROM mix ORDER BY 1 DESC)",
                "90,90,NULL,9,1.0,2.0,2",
            ),
            // A `LIMIT` on the rows of a table with an index. SQLite gives NULL.
            (
                "SELECT (SELECT a FROM x LIMIT 1)",
                "error: a LIMIT or an OFFSET between two rows with no sure order is not \
                 supported",
            ),
            // With no index, the table is in the order of its inserts again.
            ("DROP INDEX xa", ""),
            (
                "SELECT (SELECT a FROM x), (SELECT b FROM x), (SELECT a FROM x WHERE a > 1)",
                "7,1,7",
            ),
        ],
    );
}

/// A database with a table `t` of 100 rows, with the values 0 to 99 in the column `a`.
fn hundred_rows() -> Database {
    let values: Vec<String> = (0..100).map(|value| format!("({value})")).collect();
    let mut db = Database::new();
    db.execute("CREATE TABLE t(a INTEGER)").unwrap();
    db.execute(&format!("INSERT INTO t VALUES{}", values.join(",")))
        .unwrap();
    db
}

// Ticket #201: the limit of result rows counts the rows of the result of the statement, and
// not the rows of a subquery.
#[test]
fn result_row_limit_does_not_count_the_rows_of_a_subquery() {
    let mut db = hundred_rows();
    db.set_result_row_limit(10);
    for sql in [
        "SELECT 1 IN (SELECT a FROM t)",
        "SELECT 1 NOT IN (SELECT a FROM t)",
        "SELECT 1 IN ((SELECT a FROM t))",
        "SELECT (SELECT a FROM t ORDER BY 1 DESC)",
        "SELECT 5 IN (SELECT a FROM t GROUP BY a)",
        "SELECT (SELECT a FROM t GROUP BY a ORDER BY 1)",
        "SELECT EXISTS(SELECT a FROM t GROUP BY a)",
        "SELECT a FROM t WHERE a IN (SELECT a FROM t) AND a < 10",
    ] {
        let rows = db.execute(sql).map(|rows| rows.len());
        let want = if sql.ends_with("a < 10") { 10 } else { 1 };
        assert_eq!(rows.map_err(|error| error.to_string()), Ok(want), "{sql}");
    }
    assert_eq!(
        db.execute("SELECT 1 IN (SELECT a FROM t)").unwrap(),
        [[crate::Value::Integer(1)]]
    );
    // The rows of the result of the statement still count.
    for sql in [
        "SELECT a FROM t WHERE a IN (SELECT a FROM t)",
        "SELECT a FROM t WHERE EXISTS(SELECT a FROM t)",
        "SELECT a FROM t",
    ] {
        assert_eq!(
            db.execute(sql).unwrap_err().to_string(),
            "the result has more than 10 rows",
            "{sql}"
        );
    }
}

/// The error of the limit of row combinations for a run that reads 10.
fn too_many(before: u64, limit: u64) -> String {
    format!(
        "too many row combinations: this SELECT reads 10, the statements before it read \
         {before}, and the limit is {limit}"
    )
}

// Ticket #201: a statement that is an error adds nothing to the count of row combinations,
// also when its subquery counted before the error.
#[test]
fn statement_that_fails_adds_nothing_to_the_count_of_row_combinations() {
    let fits = "SELECT a FROM d";
    for (fails, error) in [
        // The outer query and one run of the subquery fit, and the second run does not.
        (
            "SELECT (SELECT COUNT(*) FROM d AS x WHERE x.a < d.a) FROM d",
            too_many(20, 25),
        ),
        // Two subqueries of a `SELECT` without `FROM` fit, and the third one does not.
        (
            "SELECT (SELECT COUNT(*) FROM d), (SELECT MAX(a) FROM d), (SELECT MIN(a) FROM d)",
            too_many(20, 25),
        ),
        // An error that is not the limit, after the subquery and the outer query counted.
        (
            "SELECT a + (SELECT MAX(a) FROM d) + 9223372036854775790 FROM d",
            "integer overflow".to_string(),
        ),
        (
            "INSERT INTO d SELECT a + (SELECT 9223372036854775807 FROM d WHERE a = 9) FROM d",
            "integer overflow".to_string(),
        ),
    ] {
        let mut db = ten_rows();
        db.set_row_combination_limit(25);
        assert_eq!(db.execute(fails).unwrap_err().to_string(), error, "{fails}");
        // The count is 0: two statements of 10 fit, and the third one does not.
        assert_eq!(db.execute(fits).unwrap().len(), 10, "{fails}");
        assert_eq!(db.execute(fits).unwrap().len(), 10, "{fails}");
        assert_eq!(
            db.execute(fits).unwrap_err().to_string(),
            too_many(20, 25),
            "{fails}"
        );
    }
    // In a script, the statements before the error keep their count.
    let mut db = ten_rows();
    db.set_row_combination_limit(25);
    assert_eq!(
        db.execute_script(&format!(
            "{fits}; SELECT (SELECT MAX(a) FROM d) FROM d; {fits}"
        ))
        .unwrap_err()
        .to_string(),
        format!("statement 2: {}", too_many(20, 25))
    );
    assert_eq!(db.execute(fits).unwrap().len(), 10);
    assert_eq!(db.execute(fits).unwrap_err().to_string(), too_many(20, 25));
}

// Ticket #201: a `SELECT` without `FROM` reads no row combination of its own, and it adds
// the row combinations of each run of its subqueries.
#[test]
fn select_without_from_adds_the_row_combinations_of_its_subqueries() {
    let mut db = ten_rows();
    db.set_row_combination_limit(35);
    assert_eq!(db.execute("SELECT 1, 2").unwrap().len(), 1);
    assert_eq!(
        db.execute("SELECT (SELECT COUNT(*) FROM d)").unwrap().len(),
        1
    );
    assert_eq!(
        db.execute("SELECT 1 IN (SELECT a FROM d), EXISTS(SELECT a FROM d)")
            .unwrap()
            .len(),
        1
    );
    // The count is 30: one run of each of the three subqueries.
    assert_eq!(
        db.execute("SELECT (SELECT MAX(a) FROM d)")
            .unwrap_err()
            .to_string(),
        too_many(30, 35)
    );
    assert_eq!(
        db.execute("SELECT a FROM d").unwrap_err().to_string(),
        too_many(30, 35)
    );
    assert_eq!(db.execute("SELECT 1, 2").unwrap().len(), 1);
}

#[test]
fn name_in_a_subquery_is_a_column_of_its_from_and_then_of_the_outer_query() {
    check_on(
        &mut tables(),
        &[
            // A name that both have is the column of the subquery: `u.a` is 5 in its one row.
            (
                "SELECT a, (SELECT a FROM u WHERE c = 500) FROM t",
                "1,5 | 2,5 | NULL,5",
            ),
            (
                "SELECT a FROM t WHERE EXISTS(SELECT 1 FROM u WHERE u.a = a)",
                "1 | 2 | NULL",
            ),
            // `<table>.<column>` with the outer table, and a name that only the outer has.
            (
                "SELECT a, (SELECT t.a FROM u WHERE c = 500) FROM t",
                "1,1 | 2,2 | NULL,NULL",
            ),
            (
                "SELECT a, (SELECT b FROM u WHERE c = 500) FROM t",
                "1,10 | 2,20 | NULL,30",
            ),
            (
                "SELECT a FROM t WHERE EXISTS(SELECT 1 FROM u WHERE u.c = b * 10)",
                "1 | 2",
            ),
            // An alias of the subquery hides the outer table: `t.c` and `t.a` are columns
            // of `u`. A column that the hidden table does not have is the outer column.
            (
                "SELECT a, (SELECT t.c FROM u AS t WHERE t.c > 200) FROM t",
                "1,500 | 2,500 | NULL,500",
            ),
            (
                "SELECT a, (SELECT t.a FROM u AS t WHERE t.c = 500) FROM t",
                "1,5 | 2,5 | NULL,5",
            ),
            (
                "SELECT a, (SELECT t.b FROM u AS t WHERE t.c = 500) FROM t",
                "1,10 | 2,20 | NULL,30",
            ),
            (
                "SELECT a, (SELECT x.b FROM u AS t WHERE t.c = 500) FROM t AS x",
                "1,10 | 2,20 | NULL,30",
            ),
            // A subquery without `FROM` names the columns of the outer query.
            (
                "SELECT (SELECT t.a), (SELECT b), (SELECT a + b) FROM t",
                "1,10,11 | 2,20,22 | NULL,30,NULL",
            ),
            // SQLite gives an error for the rest.
            (
                "SELECT a, (SELECT t.b FROM u) FROM t AS x",
                "error: no such column: t.b",
            ),
            (
                "SELECT (SELECT a FROM u, u AS u2) FROM t",
                "error: ambiguous column name: a",
            ),
            (
                "SELECT (SELECT b FROM e) FROM t, t AS t2",
                "error: ambiguous column name: b",
            ),
            (
                "SELECT (SELECT x), (SELECT 1 AS x)",
                "error: unsupported syntax at Word(\"x\")",
            ),
            (
                "SELECT a AS z, (SELECT z) FROM t",
                "error: no such column: z",
            ),
            (
                "SELECT (SELECT 1 FROM t WHERE COUNT(*) > 0)",
                "error: the aggregate function COUNT is not supported in a statement with a \
                 table",
            ),
        ],
    );
}

#[test]
fn subquery_that_names_an_outer_column_gives_its_value_for_each_row() {
    check_on(
        &mut tables(),
        &[
            (
                "SELECT a, (SELECT COUNT(*) FROM t AS x WHERE x.a < t.a), \
                 (SELECT COUNT(*) FROM u WHERE u.a = t.a), \
                 EXISTS(SELECT 1 FROM u WHERE u.a = t.a), \
                 (SELECT MAX(c) FROM u WHERE u.a = t.a) FROM t",
                "1,0,2,1,200 | 2,1,0,0,NULL | NULL,0,0,0,NULL",
            ),
            // The four forms of `select2.test`.
            (
                "SELECT a, b, (SELECT COUNT(*) FROM t AS x WHERE x.b < t.b), \
                 (SELECT COUNT(*) FROM t AS x WHERE x.a > t.a AND x.b < t.b) FROM t",
                "1,10,0,0 | 2,20,1,0 | NULL,30,2,0",
            ),
            (
                "SELECT a FROM t WHERE EXISTS(SELECT 1 FROM t AS x WHERE x.b < t.b)",
                "2 | NULL",
            ),
            (
                "SELECT x.a, (SELECT COUNT(*) FROM t AS y WHERE y.b > x.b) FROM t AS x",
                "1,2 | 2,1 | NULL,0",
            ),
            (
                "SELECT a, (SELECT t.a + u.c FROM u WHERE u.a = 5), \
                 (SELECT a FROM e WHERE e.a = t.a) FROM t",
                "1,501,NULL | 2,502,NULL | NULL,NULL,NULL",
            ),
            (
                "SELECT a, (SELECT b FROM t AS y WHERE y.a = t.a) FROM t",
                "1,10 | 2,20 | NULL,NULL",
            ),
            (
                "SELECT a, EXISTS(SELECT 1 FROM u WHERE u.c > t.b * 10) FROM t",
                "1,1 | 2,1 | NULL,1",
            ),
            // Two tables in the outer `FROM`.
            (
                "SELECT t.a, u.a, (SELECT COUNT(*) FROM e WHERE e.a = t.a + u.a), \
                 EXISTS(SELECT 1 FROM t AS z WHERE z.a = u.a) FROM t, u WHERE t.a = 1",
                "1,1,0,1 | 1,1,0,1 | 1,5,0,0",
            ),
            // An aggregate function of the subquery with an outer column next to it, and
            // with a column of each of the two queries in its argument.
            (
                "SELECT a, (SELECT MAX(u.a) + t.a FROM u) FROM t",
                "1,6 | 2,7 | NULL,NULL",
            ),
            (
                "SELECT (SELECT MAX(t.a + u.a) FROM u) FROM t",
                "6 | 7 | NULL",
            ),
            // With `GROUP BY` and with `DISTINCT` in the outer query. SQLite gives the
            // groups in another order, and makes no promise about it.
            (
                "SELECT a, (SELECT COUNT(*) FROM u WHERE u.a = t.a) FROM t GROUP BY a",
                "1,2 | 2,0 | NULL,0",
            ),
            (
                "SELECT a, (SELECT COUNT(*) FROM u) FROM t GROUP BY a",
                "1,3 | 2,3 | NULL,3",
            ),
            (
                "SELECT DISTINCT (SELECT COUNT(*) FROM u WHERE u.a = t.a) FROM t",
                "2 | 0",
            ),
            // An aggregate function of a subquery without `FROM` sees one value.
            (
                "SELECT (SELECT COUNT(*)), (SELECT MAX(5)) FROM t",
                "1,5 | 1,5 | 1,5",
            ),
        ],
    );
}

#[test]
fn subquery_in_a_subquery_names_the_query_directly_around_it() {
    check_on(
        &mut tables(),
        &[
            (
                "SELECT a, (SELECT (SELECT u.c + 1) FROM u WHERE u.a = 5) FROM t",
                "1,501 | 2,501 | NULL,501",
            ),
            (
                "SELECT a, (SELECT (SELECT COUNT(*) FROM u WHERE u.a = x.a) FROM t AS x \
                 WHERE x.b = 10) FROM t",
                "1,2 | 2,2 | NULL,2",
            ),
            (
                "SELECT a, (SELECT COUNT(*) FROM u WHERE c > (SELECT MAX(b) FROM t)) FROM t",
                "1,3 | 2,3 | NULL,3",
            ),
            (
                "SELECT a, (SELECT COUNT(*) FROM u WHERE u.a = t.a AND \
                 EXISTS(SELECT 1 FROM t AS z WHERE z.a = u.a)) FROM t",
                "1,2 | 2,0 | NULL,0",
            ),
            (
                "SELECT 1 FROM t WHERE a IN (SELECT u.a FROM u WHERE \
                 EXISTS(SELECT 1 FROM e WHERE e.a = u.a))",
                "",
            ),
            (
                "SELECT a, a IN (SELECT (SELECT u.a) FROM u) FROM t",
                "1,1 | 2,0 | NULL,NULL",
            ),
            // A name from two levels out. SQLite gives a value for each one.
            (
                "SELECT a, (SELECT (SELECT t.a)) FROM t",
                "error: unsupported syntax at Word(\"t\")",
            ),
            (
                "SELECT a, (SELECT (SELECT t.a FROM e) FROM u) FROM t",
                "error: no such column: t.a",
            ),
            (
                "SELECT a FROM t WHERE a IN (SELECT (SELECT t.a))",
                "error: unsupported syntax at Word(\"t\")",
            ),
            (
                "SELECT a FROM t WHERE EXISTS(SELECT 1 FROM u WHERE u.a IN (SELECT t.a))",
                "error: unsupported syntax at Word(\"t\")",
            ),
        ],
    );
}

#[test]
fn forms_of_a_subquery_that_sqlite_runs_are_errors() {
    let outside = "error: a column outside an aggregate function is not supported in a \
                   SELECT with an aggregate function";
    let over = "error: an aggregate function over a column of the outer query is not supported";
    let here = "error: a subquery is not supported in this statement";
    check_on(
        &mut tables(),
        &[
            // SQLite computes these aggregate functions over the rows of the outer query.
            ("SELECT (SELECT MAX(t.a) FROM u) FROM t", over),
            ("SELECT (SELECT COUNT(t.a) FROM u) FROM t", over),
            ("SELECT (SELECT MAX(a)) FROM t", over),
            // SQLite gives the value of one row of `t` for the subquery.
            (
                "SELECT (SELECT COUNT(*) FROM u WHERE u.a = t.a), COUNT(*) FROM t",
                outside,
            ),
            // A subquery in `FROM`, in the `VALUES` of an `INSERT` and in a `DELETE`, and a
            // row value.
            (
                "SELECT * FROM (SELECT 1)",
                "error: unsupported syntax at LeftParen",
            ),
            ("INSERT INTO e VALUES((SELECT 7))", here),
            ("INSERT INTO e VALUES(EXISTS(SELECT 1))", here),
            ("DELETE FROM e WHERE a = (SELECT 1)", here),
            ("DELETE FROM e WHERE EXISTS(SELECT 1)", here),
            (
                "SELECT (SELECT 1, 2) = (1, 2)",
                "error: sub-select returns 2 columns - expected 1",
            ),
            // SQLite gives an error for the rest.
            (
                "SELECT (SELECT 1) (SELECT 2)",
                "error: unsupported syntax at LeftParen",
            ),
            ("SELECT (SELECT 1", "error: unexpected end of the statement"),
            ("SELECT (SELECT)", "error: unexpected end of the statement"),
        ],
    );
}

/// A database with a table `d` of 10 rows, with the values 0 to 9 in the column `a`.
fn ten_rows() -> Database {
    let mut db = Database::new();
    db.execute_script(
        "CREATE TABLE d(a INTEGER); \
         INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)",
    )
    .unwrap();
    db
}

/// Runs the statement on a new database of `ten_rows` with a limit of `limit` row
/// combinations. Gives the number of rows, or the error text.
fn with_limit(sql: &str, limit: u64) -> Result<usize, String> {
    let mut db = ten_rows();
    db.set_row_combination_limit(limit);
    match db.execute(sql) {
        Ok(rows) => Ok(rows.len()),
        Err(error) => Err(error.to_string()),
    }
}

// The count of row combinations adds each run of a subquery.
#[test]
fn row_combination_limit_counts_each_run_of_a_subquery() {
    let too_many = |before: u64, limit: u64| {
        Err(format!(
            "too many row combinations: this SELECT reads 10, the statements before it read \
             {before}, and the limit is {limit}"
        ))
    };
    // A subquery that names an outer column runs for each row: 10 and 10 times 10.
    let each_row = "SELECT (SELECT COUNT(*) FROM d AS x WHERE x.a < d.a) FROM d";
    assert_eq!(with_limit(each_row, 110), Ok(10));
    assert_eq!(with_limit(each_row, 109), too_many(100, 109));
    let exists = "SELECT a FROM d WHERE EXISTS(SELECT 1 FROM d AS x WHERE x.a > d.a)";
    assert_eq!(with_limit(exists, 110), Ok(9));
    assert_eq!(with_limit(exists, 109), too_many(100, 109));
    // A subquery that names no outer column runs one time for a statement: 10 and 10.
    for one_time in [
        "SELECT (SELECT COUNT(*) FROM d) FROM d",
        "SELECT a FROM d WHERE EXISTS(SELECT 1 FROM d)",
        "SELECT a FROM d WHERE a < (SELECT MAX(a) FROM d) OR a IN ((SELECT a FROM d WHERE 0))",
    ] {
        let rows = with_limit(one_time, 1000).unwrap();
        let reads = if one_time.contains(" OR ") { 30 } else { 20 };
        assert_eq!(with_limit(one_time, reads), Ok(rows), "{one_time}");
        assert_eq!(
            with_limit(one_time, reads - 1),
            too_many(reads - 10, reads - 1),
            "{one_time}"
        );
    }
    // A subquery in a subquery that names no column around it runs one time, also when the
    // subquery around it runs for each row: 10, 10 times 10, and 10.
    let inner = "SELECT (SELECT COUNT(*) FROM d AS x WHERE x.a < d.a + (SELECT MIN(a) FROM d)) \
                 FROM d";
    assert_eq!(with_limit(inner, 120), Ok(10));
    assert!(with_limit(inner, 119).is_err());
    // An outer table with no row runs no subquery.
    let mut db = ten_rows();
    db.execute("DELETE FROM d").unwrap();
    db.set_row_combination_limit(0);
    assert_eq!(db.execute(each_row).unwrap().len(), 0);
}

// The heights that SQLite has for a subquery as an operand and for an `EXISTS`: the section
// `Parser::subselect`. A sum of `n` terms has the height of `n - 1` operators `~` before
// a literal, and `<operand> + 1` `n` times has the height of `n` operators before the operand.
#[test]
fn subquery_and_exists_have_the_heights_of_sqlite() {
    let around = |operand: &str, plus: usize| format!("SELECT {operand}{}", " + 1".repeat(plus));
    let mut tables = check(&[
        ("CREATE TABLE t(a INTEGER)", ""),
        ("INSERT INTO t VALUES(1)", ""),
    ]);
    for (operand, most) in [
        // A subquery is one level above its highest expression, and the height of that
        // expression adds to the height of the expression around the subquery.
        ("(SELECT 1)", 997),
        ("EXISTS(SELECT 1)", 997),
        ("(SELECT a FROM t)", 997),
        ("(SELECT * FROM t)", 997),
        ("(SELECT COUNT(*) FROM t)", 997),
        ("(SELECT a FROM t GROUP BY a)", 997),
        ("(SELECT a FROM t ORDER BY 1)", 997),
        // A column with its table has the height 2, and so has `1 = 1`.
        ("(SELECT t.a FROM t)", 995),
        ("(SELECT 1 FROM t WHERE 1 = 1)", 995),
        ("(SELECT a FROM t GROUP BY a HAVING 1 = 1)", 995),
        ("(SELECT a FROM t GROUP BY t.a)", 995),
        // `NOT` and `abs` are one level more, and a subquery in a subquery adds its height.
        ("(NOT EXISTS(SELECT 1))", 996),
        ("abs((SELECT 1))", 996),
        ("(SELECT (SELECT 1))", 994),
    ] {
        let works = run(&mut tables, &around(operand, most));
        assert!(!works.starts_with("error: "), "{operand}: {works}");
        assert_eq!(
            run(&mut tables, &around(operand, most + 1)),
            TOO_HIGH,
            "{operand}"
        );
    }
    check_on(
        &mut tables,
        &[
            (&format!("SELECT (SELECT {})", sum_of(499)), "499"),
            (&format!("SELECT (SELECT {})", sum_of(500)), TOO_HIGH),
            (&format!("SELECT EXISTS(SELECT {})", sum_of(499)), "1"),
            (&format!("SELECT EXISTS(SELECT {})", sum_of(500)), TOO_HIGH),
            // The height that adds is the height of the whole expression.
            (
                &format!("SELECT (SELECT 1) + (SELECT {})", sum_of(499)),
                "500",
            ),
            (
                &format!("SELECT (SELECT 1) + (SELECT {}) + 1", sum_of(499)),
                TOO_HIGH,
            ),
            (&around("1 FROM t WHERE (SELECT 1)", 0), "1"),
        ],
    );
}

/// A database with a table `t` of 1,000 rows, with the values 0 to 999 in the column `a`.
fn thousand_rows() -> Database {
    let values: Vec<String> = (0..1000).map(|value| format!("({value})")).collect();
    let mut db = Database::new();
    db.execute("CREATE TABLE t(a INTEGER)").unwrap();
    db.execute(&format!("INSERT INTO t VALUES{}", values.join(",")))
        .unwrap();
    db
}

// The subquery of an `IN` runs one time for a statement, and not one time for each row:
// 1,000 row combinations for the outer query and 1,000 for the subquery.
#[test]
fn subquery_of_an_in_runs_one_time_for_a_statement() {
    let sql = "SELECT a FROM t WHERE a IN (SELECT a FROM t)";
    let mut db = thousand_rows();
    db.set_row_combination_limit(2000);
    assert_eq!(db.execute(sql).unwrap().len(), 1000);
    let mut db = thousand_rows();
    db.set_row_combination_limit(1999);
    assert_eq!(
        db.execute(sql).unwrap_err().to_string(),
        "too many row combinations: this SELECT reads 1000, the statements before it read \
         1000, and the limit is 1999"
    );
}

// The heights that SQLite has for an `IN` with a subquery: the section `Parser::subselect`.
// A sum of `n` terms has the height of `n - 1` operators `~` before a literal.
#[test]
fn in_with_a_subquery_has_the_heights_of_sqlite() {
    let around = |plus: usize| format!("SELECT (1 IN (SELECT 1)){}", " + 1".repeat(plus));
    let not_around = |plus: usize| format!("SELECT (1 NOT IN (SELECT 1)){}", " + 1".repeat(plus));
    check(&[
        // The expression around the subquery and the expression of the subquery: the sum
        // of the two heights is 1000 at most.
        (&around(997), "998"),
        (&around(998), TOO_HIGH),
        (&format!("SELECT {} IN (SELECT 1)", sum_of(998)), "0"),
        (&format!("SELECT {} IN (SELECT 1)", sum_of(999)), TOO_HIGH),
        (&format!("SELECT 1 IN (SELECT {})", sum_of(499)), "0"),
        (&format!("SELECT 1 IN (SELECT {})", sum_of(500)), TOO_HIGH),
        // `NOT IN` is one level more.
        (&not_around(996), "996"),
        (&not_around(997), TOO_HIGH),
        (&format!("SELECT {} NOT IN (SELECT 1)", sum_of(997)), "1"),
        (
            &format!("SELECT {} NOT IN (SELECT 1)", sum_of(998)),
            TOO_HIGH,
        ),
    ]);
}

// A subquery in a subquery counts for the engine's own limit on nesting, so deep input is
// an error and not a stack overflow.
#[test]
fn deep_nesting_of_subqueries_is_an_error() {
    let nested = |depth: usize| {
        format!(
            "SELECT 1{}{}",
            " IN (SELECT 1".repeat(depth),
            ")".repeat(depth)
        )
    };
    check(&[
        (&nested(1), "1"),
        (&nested(40), "1"),
        (&nested(150), "error: the expression is nested too deep"),
        (&nested(5000), "error: the expression is nested too deep"),
    ]);
}
