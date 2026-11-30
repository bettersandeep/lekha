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
            // SQLite gives the value of the first row: 1, 100, and 1 for each row of `t`.
            ("SELECT (SELECT a FROM u)", rows),
            ("SELECT (SELECT c FROM u)", rows),
            ("SELECT a, (SELECT a FROM u) FROM t", rows),
            ("SELECT (SELECT a FROM t ORDER BY 1)", rows),
            ("SELECT (SELECT DISTINCT a FROM u)", rows),
            ("SELECT (SELECT a FROM u GROUP BY a)", rows),
            // One row for each row of `t` that needs the subquery, so the last one works.
            ("SELECT a, (SELECT c FROM u WHERE u.a = t.a) FROM t", rows),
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
            // No `IN` removes the error of a subquery. SQLite gives 1.
            ("SELECT 1 IN (1, (SELECT a FROM u))", rows),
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
    // SQLite gives 1 for each one. Here the items of a subquery with `GROUP BY`, and of one
    // with an aggregate function and no `FROM`, are computed.
    for sql in [
        format!("SELECT EXISTS(SELECT {lowest} FROM t GROUP BY a)"),
        "SELECT EXISTS(SELECT abs(COUNT(*) - 9223372036854775807 - 2))".to_string(),
    ] {
        assert_eq!(run(&mut tables, &sql), overflow, "{sql}");
    }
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
