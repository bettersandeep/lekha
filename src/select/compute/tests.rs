//! Tests of `abs`, and of the forms that stop early: `CASE`, `COALESCE`, `AND`, `OR` and `IN`.
//! Each expected value is the answer of SQLite 3.46.1 for the same statement, except where a
//! comment says that SQLite gives a value and this engine an error.
//! Measurements: `docs/sqlite-measurements.md`, sections `abs`, `Parser::case`,
//! `Parser::expr`, `Parser::call`, `Parser::in_list` and `Compute::holds`.

use super::super::testing::{check, check_on};
use crate::Database;

/// A sum of `terms` times the literal 1: an expression of the height `terms`.
fn sum_of(terms: usize) -> String {
    vec!["1"; terms].join(" + ")
}

const TOO_HIGH: &str = "error: Expression tree is too large (maximum depth 1000)";

#[test]
fn abs_of_an_integer_a_real_number_and_null() {
    check(&[
        ("SELECT abs(-5), abs(5), abs(0), abs(NULL)", "5,5,0,NULL"),
        ("SELECT abs(-1.5), abs(2.5), abs(-1.0)", "1.5,2.5,1.0"),
        ("SELECT ABS(-3), Abs(-3), aBs (-3)", "3,3,3"),
        (
            "SELECT abs(-9223372036854775807), abs(9223372036854775807)",
            "9223372036854775807,9223372036854775807",
        ),
        (
            "SELECT abs(CAST(-9223372036854775807 - 1 AS REAL))",
            "9.223372036854776e18",
        ),
        // `ALL` and `DISTINCT` in front of the argument have no effect.
        ("SELECT abs(DISTINCT -1), abs(ALL -1)", "1,1"),
        ("SELECT abs(-5) AS abs", "5"),
    ]);
}

#[test]
fn abs_of_the_lowest_integer_is_an_error() {
    check(&[
        // SQLite gives "integer overflow" for the first one too. The literal is an error of
        // the lexer here, as in `SELECT -9223372036854775808`.
        (
            "SELECT abs(-9223372036854775808)",
            "error: unsupported number: 9223372036854775808",
        ),
        (
            "SELECT abs(-9223372036854775807 - 1)",
            "error: integer overflow",
        ),
        // SQLite does not compute the `abs` in the next three. Since ticket #199 the engine
        // does not compute it in the first two. SQLite gives 0 for the third one, and the
        // left operand of an empty list is computed here.
        ("SELECT COALESCE(1, abs(-9223372036854775807 - 1))", "1"),
        ("SELECT 1 IN (1, abs(-9223372036854775807 - 1))", "1"),
        (
            "SELECT abs(-9223372036854775807 - 1) IN ()",
            "error: integer overflow",
        ),
        // SQLite gives "integer overflow" for this one too.
        (
            "SELECT 1 IN (abs(-9223372036854775807 - 1), 1)",
            "error: integer overflow",
        ),
        // An overflow in the argument is a real number in SQLite, and `IN` removes it here.
        ("SELECT 1 IN (1, abs(9223372036854775807 + 1))", "1"),
        (
            "SELECT abs(9223372036854775807 + 1)",
            "error: integer overflow",
        ),
    ]);
}

#[test]
fn abs_with_a_wrong_number_of_arguments_is_an_error() {
    check(&[
        (
            "SELECT abs()",
            "error: wrong number of arguments to function abs",
        ),
        (
            "SELECT abs(1, 2)",
            "error: wrong number of arguments to function abs",
        ),
        (
            "SELECT ABS(1, 2, 3)",
            "error: wrong number of arguments to function ABS",
        ),
        // SQLite gives "wrong number of arguments to function abs()".
        ("SELECT abs(*)", "error: unsupported syntax at Star"),
        (
            "SELECT abs(1 AS a)",
            "error: unsupported syntax at Word(\"AS\")",
        ),
        ("SELECT abs(1", "error: unexpected end of the statement"),
        ("SELECT abs(1,)", "error: unsupported syntax at RightParen"),
        ("SELECT abs", "error: unsupported syntax at Word(\"abs\")"),
    ]);
}

#[test]
fn abs_keeps_the_negative_zero() {
    // SQLite gives -0.0 for `abs(-0.0)` and for `abs(0 * - CAST(1 AS REAL))`.
    let rows = super::super::select("SELECT abs(-0.0), abs(0 * - CAST(1 AS REAL)), abs(0.0)");
    let signs: Vec<bool> = rows
        .unwrap()
        .iter()
        .map(|value| match value {
            crate::Value::Real(real) => *real == 0.0 && real.is_sign_negative(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(signs, [true, true, false]);
    check(&[(
        "SELECT abs(-0.0) = 0, abs(-0.0) < 0, abs(-0.0) IS NULL",
        "1,0,0",
    )]);
}

#[test]
fn abs_is_not_an_aggregate_function() {
    check(&[
        ("CREATE TABLE t(a INTEGER, b INTEGER, c INTEGER)", ""),
        (
            "INSERT INTO t VALUES(-1, 5, 7),(2, 9, 3),(NULL, NULL, 1),(-4, 2, NULL)",
            "",
        ),
        ("SELECT abs(a) FROM t", "1 | 2 | NULL | 4"),
        (
            "SELECT abs(b-c), abs(a) FROM t",
            "2,1 | 6,2 | NULL,NULL | NULL,4",
        ),
        ("SELECT a FROM t WHERE abs(a) > 1", "2 | -4"),
        (
            "SELECT abs(MAX(a)), MAX(abs(a)), abs(COUNT(*)), SUM(abs(a)) FROM t",
            "2,4,4,7",
        ),
        // SQLite gives the two rows in the other order, and makes no promise about it.
        ("SELECT a FROM t GROUP BY a HAVING abs(a) > 1", "2 | -4"),
        ("SELECT ABS(-1) FROM t WHERE a = 2", "1"),
        // In the `VALUES` of an `INSERT` and in the `WHERE` of a `DELETE`.
        ("INSERT INTO t VALUES(abs(-8), abs(NULL), abs(-1.5))", ""),
        ("SELECT a, b, c FROM t WHERE a = 8", "8,NULL,1.5"),
        ("DELETE FROM t WHERE abs(a) = 8", ""),
        ("SELECT COUNT(*) FROM t", "4"),
    ]);
}

#[test]
fn abs_in_each_place_of_an_expression() {
    check(&[(
        "SELECT abs(abs(-1)), - abs(-2), abs(-2) + 1, abs(1) IN (1), \
         CASE abs(-1) WHEN 1 THEN 5 END, CAST(abs(-7) AS REAL), COALESCE(NULL, abs(-3)), \
         NOT abs(0)",
        "1,-2,3,1,5,7.0,3,1",
    )]);
}

// The height of `abs` is the height of its argument plus 1, as for each function call.
#[test]
fn abs_has_the_height_of_its_argument_plus_1() {
    check(&[
        (&format!("SELECT abs({})", sum_of(999)), "999"),
        (&format!("SELECT abs({})", sum_of(1000)), TOO_HIGH),
        (&format!("SELECT - abs({})", sum_of(999)), TOO_HIGH),
        (&format!("SELECT - abs({})", sum_of(998)), "-998"),
    ]);
}

/// `abs` of the lowest integer: an error in SQLite too.
const E: &str = "abs(-9223372036854775807 - 1)";
/// The same error on the row of `t` where `b` is 10, and 9223372036854775807 on each other row.
const R10: &str = "abs(-9223372036854775807 - (b = 10))";
const OVERFLOW: &str = "error: integer overflow";

/// The tables of the measurements: `t(a, b)` with `(1, 10)`, `(2, 20)` and `(NULL, 30)`, `u(a)`
/// with `1` and `2`, `w(a)` with `1` two times and an index on `a`, and `p` with an `INTEGER
/// PRIMARY KEY`.
fn tables() -> Vec<super::super::Table> {
    check(&[
        ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
        ("INSERT INTO t VALUES(1, 10),(2, 20),(NULL, 30)", ""),
        ("CREATE TABLE u(a INTEGER)", ""),
        ("INSERT INTO u VALUES(1),(2)", ""),
        ("CREATE TABLE w(a INTEGER)", ""),
        ("INSERT INTO w VALUES(1),(1)", ""),
        ("CREATE INDEX wi ON w(a)", ""),
        ("CREATE TABLE p(id INTEGER PRIMARY KEY, v INTEGER)", ""),
        ("INSERT INTO p VALUES(1, 5)", ""),
    ])
}

/// Runs each statement of `cases` on `tables`, with `E` and `R10` in place of `{E}` and `{R}`.
fn check_with(tables: &mut Vec<super::super::Table>, cases: &[(&str, &str)]) {
    for (sql, want) in cases {
        let sql = sql.replace("{E}", E).replace("{R}", R10);
        check_on(tables, &[(&sql, want)]);
    }
}

// Ticket #199: a `CASE` computes its conditions in order up to the first that matches, and
// only the result of that branch.
#[test]
fn case_computes_only_the_branch_that_it_takes() {
    check_with(
        &mut tables(),
        &[
            // An overflow is a real number in SQLite, and an error here when it is computed.
            (
                "SELECT CASE WHEN 1 THEN 1 ELSE 9223372036854775807 + 1 END",
                "1",
            ),
            (
                "SELECT CASE WHEN 0 THEN 9223372036854775807 + 1 ELSE 2 END",
                "2",
            ),
            (
                "SELECT CASE WHEN 1 THEN 1 WHEN 9223372036854775807 + 1 THEN 2 END",
                "1",
            ),
            ("SELECT CASE WHEN 1 THEN 1 ELSE {E} END", "1"),
            ("SELECT CASE WHEN 0 THEN {E} ELSE 2 END", "2"),
            ("SELECT CASE WHEN 1 THEN 1 WHEN {E} THEN 2 END", "1"),
            ("SELECT CASE WHEN 1 THEN 1 WHEN 1 THEN {E} END", "1"),
            ("SELECT CASE 1 WHEN 1 THEN 1 WHEN {E} THEN 2 END", "1"),
            (
                "SELECT CASE 1 WHEN 1 THEN 1 WHEN 2 THEN {E} ELSE {E} END",
                "1",
            ),
            ("SELECT CASE 2 WHEN 1 THEN {E} WHEN 2 THEN 5 END", "5"),
            // A subquery with two rows: SQLite gives its first row, and the order of the
            // groups is not sure here. It does not run in a branch that is not taken.
            (
                "SELECT (SELECT a FROM u GROUP BY a)",
                "error: a subquery with more than one row is not supported",
            ),
            (
                "SELECT CASE WHEN 1 THEN 1 ELSE (SELECT a FROM u GROUP BY a) END",
                "1",
            ),
            (
                "SELECT CASE WHEN 0 THEN (SELECT a FROM u GROUP BY a) ELSE 2 END",
                "2",
            ),
            (
                "SELECT CASE WHEN 1 THEN 1 WHEN (SELECT a FROM u GROUP BY a) THEN 2 END",
                "1",
            ),
            ("SELECT CASE WHEN 1 THEN 1 ELSE (SELECT a FROM u) END", "1"),
            // The parts up to the branch are computed, and their errors stay.
            ("SELECT CASE WHEN 0 THEN 1 WHEN {E} THEN 2 END", OVERFLOW),
            ("SELECT CASE {E} WHEN 1 THEN 2 END", OVERFLOW),
            ("SELECT CASE NULL WHEN {E} THEN 1 ELSE 2 END", OVERFLOW),
            // For each row.
            (
                "SELECT a, CASE WHEN a = 1 THEN 1 ELSE {E} END FROM t",
                OVERFLOW,
            ),
            (
                "SELECT a, CASE WHEN a > 0 THEN 1 ELSE {E} END FROM t WHERE a IS NOT NULL",
                "1,1 | 2,1",
            ),
            (
                "SELECT a, CASE WHEN a = 1 THEN 1 WHEN {R} THEN 2 END FROM t",
                "1,1 | 2,2 | NULL,2",
            ),
            (
                "SELECT a, CASE WHEN a IS NULL THEN {R} ELSE a END FROM t",
                "1,1 | 2,2 | NULL,9223372036854775807",
            ),
            // SQLite computes the argument of an aggregate function for each row.
            (
                "SELECT CASE WHEN 1 THEN 1 ELSE SUM({R}) END FROM t",
                OVERFLOW,
            ),
            // A name that is not there is an error before a value is computed, as in SQLite.
            (
                "SELECT a, CASE WHEN 1 THEN 1 ELSE nosuch END FROM t",
                "error: no such column: nosuch",
            ),
            // SQLite gives 1: the condition is a real number there.
            (
                "SELECT CASE WHEN 9223372036854775807 + 1 THEN 1 ELSE 2 END",
                OVERFLOW,
            ),
        ],
    );
}

// Ticket #199: in a condition of a `CASE`, `AND`, `OR` and `BETWEEN` compute their right part
// only when the decision depends on it, as SQLite does.
#[test]
fn condition_of_a_case_stops_when_it_is_decided() {
    check_with(
        &mut tables(),
        &[
            ("SELECT CASE WHEN 1 OR {E} THEN 1 END", "1"),
            ("SELECT CASE WHEN 0 AND {E} THEN 1 ELSE 2 END", "2"),
            ("SELECT CASE WHEN 1 - 1 AND {E} THEN 1 ELSE 2 END", "2"),
            ("SELECT CASE WHEN NULL AND {E} THEN 1 ELSE 2 END", "2"),
            (
                "SELECT CASE WHEN NOT (NULL AND {E}) THEN 1 ELSE 2 END",
                OVERFLOW,
            ),
            ("SELECT CASE WHEN NOT (1 OR {E}) THEN 1 ELSE 2 END", "2"),
            ("SELECT CASE WHEN NULL OR {E} THEN 1 ELSE 2 END", OVERFLOW),
            ("SELECT CASE WHEN NOT (NULL OR {E}) THEN 1 ELSE 2 END", "2"),
            ("SELECT CASE WHEN 0 OR {E} THEN 1 ELSE 2 END", OVERFLOW),
            (
                "SELECT CASE WHEN NOT (1 - 1 AND {E}) THEN 1 ELSE 2 END",
                "1",
            ),
            ("SELECT CASE WHEN NOT NOT (1 OR {E}) THEN 1 ELSE 2 END", "1"),
            ("SELECT CASE WHEN (1 OR {E}) AND 1 THEN 1 ELSE 2 END", "1"),
            // Under another operator, `OR` computes both operands.
            (
                "SELECT CASE WHEN (1 OR {E}) = 1 THEN 1 ELSE 2 END",
                OVERFLOW,
            ),
            (
                "SELECT CASE WHEN (1 OR {E}) IS NULL THEN 1 ELSE 2 END",
                OVERFLOW,
            ),
            (
                "SELECT CASE WHEN 1 BETWEEN 2 AND {E} THEN 1 ELSE 2 END",
                "2",
            ),
            (
                "SELECT CASE WHEN 3 BETWEEN 2 AND {E} THEN 1 ELSE 2 END",
                OVERFLOW,
            ),
            (
                "SELECT CASE WHEN 1 NOT BETWEEN 2 AND {E} THEN 1 ELSE 2 END",
                "1",
            ),
            (
                "SELECT CASE WHEN NOT 1 BETWEEN 2 AND {E} THEN 1 ELSE 2 END",
                "1",
            ),
            (
                "SELECT CASE WHEN NULL BETWEEN 2 AND {E} THEN 1 ELSE 2 END",
                "2",
            ),
            (
                "SELECT CASE WHEN 1 BETWEEN {E} AND 0 THEN 1 ELSE 2 END",
                OVERFLOW,
            ),
            (
                "SELECT CASE WHEN 1 BETWEEN NULL AND {E} THEN 1 ELSE 2 END",
                "2",
            ),
            (
                "SELECT CASE WHEN NOT (1 BETWEEN NULL AND {E}) THEN 1 ELSE 2 END",
                OVERFLOW,
            ),
            ("SELECT CASE WHEN 1 IN (1, {E}) THEN 1 ELSE 2 END", "1"),
            ("SELECT CASE WHEN 1 THEN 1 WHEN 1 OR {E} THEN 2 END", "1"),
            // A `WHEN` of a `CASE` with a base is a value, so its `OR` computes both.
            (
                "SELECT CASE 1 WHEN 2 THEN 1 WHEN 1 OR {E} THEN 2 END",
                OVERFLOW,
            ),
            (
                "SELECT CASE WHEN 1 OR (SELECT a FROM u GROUP BY a) THEN 1 END",
                "1",
            ),
            (
                "SELECT a, CASE WHEN a = 1 OR {R} THEN 1 ELSE 0 END FROM t",
                "1,1 | 2,1 | NULL,1",
            ),
            (
                "SELECT a, CASE WHEN a <> 1 AND {R} THEN 1 ELSE 0 END FROM t",
                "1,0 | 2,1 | NULL,0",
            ),
        ],
    );
}

// Ticket #199: outside a condition SQLite computes both operands of `AND` and `OR`, but for an
// `AND` with the literal 0, which its parser replaces with 0.
#[test]
fn and_and_or_compute_both_operands_outside_a_condition() {
    check_with(
        &mut tables(),
        &[
            ("SELECT 0 AND {E}", "0"),
            ("SELECT {E} AND 0", "0"),
            ("SELECT (1 IN ()) AND {E}", "0"),
            ("SELECT {E} AND (2 IN ())", "0"),
            ("SELECT 1 IN (1, {E}) AND 0", "0"),
            ("SELECT a, 0 AND {R} FROM t", "1,0 | 2,0 | NULL,0"),
            ("SELECT 1 OR {E}", OVERFLOW),
            ("SELECT {E} OR 1", OVERFLOW),
            ("SELECT NULL AND {E}", OVERFLOW),
            ("SELECT 1 AND {E}", OVERFLOW),
            ("SELECT 0 OR {E}", OVERFLOW),
            ("SELECT a, a = 1 OR {R} FROM t", OVERFLOW),
            ("SELECT a, a <> 1 AND {R} FROM t", OVERFLOW),
            ("SELECT a, (a = 1 OR {R}) + 0 FROM t", OVERFLOW),
            // In a `WHERE` SQLite computes the right operand only when the result depends on
            // it. Since ticket #219 the engine does too, for a table with no index.
            ("SELECT a FROM t WHERE a <> 1 AND {R}", "2"),
            ("SELECT a FROM t WHERE a = 1 OR {R}", "1 | 2 | NULL"),
            // The overflow is a real number in SQLite, and the other operand decides.
            (
                "SELECT 1 OR 9223372036854775807 + 1, 9223372036854775807 + 1 OR 1, \
                 1 - 1 AND 9223372036854775807 + 1, 9223372036854775807 + 1 AND 1 - 1",
                "1,1,0,0",
            ),
            ("SELECT 1 OR (SELECT a FROM u)", "1"),
            // SQLite gives 1: it gives the first row of the subquery.
            (
                "SELECT 1 OR (SELECT a FROM u GROUP BY a)",
                "error: a subquery with more than one row is not supported",
            ),
            // SQLite gives 0 for each row: its parser drops the name with the operand. Since
            // ticket #219 the engine does too.
            ("SELECT a, 0 AND nosuch FROM t", "1,0 | 2,0 | NULL,0"),
        ],
    );
}

// Ticket #199: `COALESCE` computes its arguments up to the first that is not NULL.
#[test]
fn coalesce_stops_at_the_first_value() {
    check_with(
        &mut tables(),
        &[
            ("SELECT COALESCE(1, {E})", "1"),
            ("SELECT COALESCE(NULL, 1, {E})", "1"),
            ("SELECT COALESCE(NULL, NULL, 2, {E})", "2"),
            ("SELECT COALESCE(NULL, {E}, 1)", OVERFLOW),
            ("SELECT COALESCE({E}, 1)", OVERFLOW),
            ("SELECT COALESCE(1, 9223372036854775807 + 1)", "1"),
            ("SELECT COALESCE(1, (SELECT a FROM u GROUP BY a))", "1"),
            (
                "SELECT a, COALESCE(a, {R}) FROM t",
                "1,1 | 2,2 | NULL,9223372036854775807",
            ),
            (
                "SELECT a, COALESCE(a, abs(-9223372036854775807 - (b = 30))) FROM t",
                OVERFLOW,
            ),
            (
                "SELECT a, COALESCE(1, nosuch) FROM t",
                "error: no such column: nosuch",
            ),
            // SQLite gives the real number 9.223372036854776e18 and stops there.
            (
                "SELECT COALESCE(NULL, 9223372036854775807 + 1, {E})",
                OVERFLOW,
            ),
        ],
    );
}

// Ticket #199, finding 1 of the review: an error that stops a `CASE` or a `COALESCE` stays.
// SQLite's value of the part with the error picks the branch or the next argument, and that
// can be an error in SQLite, so no `IN`, `AND` or `OR` around it removes the error.
#[test]
fn error_that_stops_a_case_or_a_coalesce_stays() {
    check_with(
        &mut tables(),
        &[
            (
                "SELECT 1 IN (CASE WHEN 9223372036854775807 + 1 THEN {E} END, 1)",
                OVERFLOW,
            ),
            (
                "SELECT 1 OR CASE WHEN 9223372036854775807 + 1 > 0 THEN {E} END",
                OVERFLOW,
            ),
            (
                "SELECT 1 IN (CASE 9223372036854775807 + 1 WHEN 1 THEN 2 ELSE {E} END, 1)",
                OVERFLOW,
            ),
            (
                "SELECT 1 OR CASE 1 WHEN 9223372036854775807 + 1 THEN 2 ELSE {E} END",
                OVERFLOW,
            ),
            (
                "SELECT 1 - 1 AND CASE WHEN 9223372036854775807 + 1 THEN {E} END",
                OVERFLOW,
            ),
            // SQLite gives NULL for the `NULLIF`, and then computes the second argument.
            (
                "SELECT 1 IN (COALESCE(NULLIF(1, (9223372036854775807 + 1) / 9223372036854775807), \
                 {E}), 1)",
                OVERFLOW,
            ),
            // SQLite gives 1 for these three: its branch or its argument is not the error.
            // The engine does not know that, so they are errors here.
            (
                "SELECT 1 IN (CASE WHEN 9223372036854775807 + 1 < 0 THEN {E} END, 1)",
                OVERFLOW,
            ),
            (
                "SELECT 1 IN (CASE WHEN 9223372036854775807 + 1 THEN 1 END, 1)",
                OVERFLOW,
            ),
            (
                "SELECT 1 IN (COALESCE(9223372036854775807 + 1, {E}), 1)",
                OVERFLOW,
            ),
            // An error of the branch that is taken is removed as before: SQLite gives 1.
            (
                "SELECT 1 IN (CASE WHEN 1 THEN 9223372036854775807 + 1 ELSE {E} END, 1)",
                "1",
            ),
            (
                "SELECT 1 IN (CASE WHEN 1 OR 9223372036854775807 + 1 THEN 3 ELSE {E} END, 1)",
                "1",
            ),
        ],
    );
}

// Ticket #199, finding 5 of the review: SQLite gives 1, 2 and 1. The literal 9223372036854775808
// is an error of the lexer here, also in a part of a `CASE` that is not computed.
#[test]
fn lowest_integer_literal_in_a_case_is_an_error_of_the_lexer() {
    let error = "error: unsupported number: 9223372036854775808";
    check(&[
        (
            "SELECT CASE WHEN 1 THEN 1 ELSE abs(-9223372036854775808) END",
            error,
        ),
        (
            "SELECT CASE WHEN 0 THEN abs(-9223372036854775808) ELSE 2 END",
            error,
        ),
        (
            "SELECT CASE WHEN 1 THEN 1 WHEN abs(-9223372036854775808) THEN 2 END",
            error,
        ),
    ]);
}

// Ticket #199: a list of `IN` stops at the first element that is equal, but a constant list of
// three or more elements, and an `IN` that SQLite can read with an index.
#[test]
fn in_list_stops_at_the_first_equal_element() {
    check_with(
        &mut tables(),
        &[
            ("SELECT 1 IN (1, {E})", "1"),
            ("SELECT 1 NOT IN (1, {E})", "0"),
            ("SELECT 1 IN (abs(-9223372036854775807 - 1), 1)", OVERFLOW),
            ("SELECT NULL IN (1, {E})", OVERFLOW),
            // A constant list of three or more: SQLite computes each element.
            ("SELECT 1 IN (2, 1, {E})", OVERFLOW),
            ("SELECT 1 IN (1, 2, {E})", OVERFLOW),
            ("SELECT 1 IN (1, 2, 3, {E})", OVERFLOW),
            ("SELECT NULL IN (1, 2, {E})", OVERFLOW),
            ("SELECT 1 IN (1, 2, CASE WHEN 1 THEN 3 ELSE {E} END)", "1"),
            (
                "SELECT 1 IN (1, 2, CASE WHEN 0 THEN 3 ELSE {E} END)",
                OVERFLOW,
            ),
            ("SELECT 1 IN (1, 2, 0 AND {E})", "1"),
            ("SELECT 1 IN (1, 2, (0 AND {E}), {E})", OVERFLOW),
            // A subquery and an aggregate function are not constant.
            ("SELECT 1 IN (1, (SELECT {E}))", "1"),
            ("SELECT 1 IN (1, 2, (SELECT {E}))", "1"),
            ("SELECT 1 IN (1, 2, 3, (SELECT {E}))", "1"),
            ("SELECT 1 IN ((SELECT 1), 2, {E})", "1"),
            ("SELECT 1 IN (1, 2, EXISTS (SELECT {E}))", "1"),
            (
                "SELECT 1 IN (1, 2, abs(-9223372036854775807 - COUNT(*)))",
                "1",
            ),
            ("SELECT 1 IN (1, (SELECT a FROM u GROUP BY a))", "1"),
            // A column.
            ("SELECT a, a IN (1, {R}) FROM t", "1,1 | 2,0 | NULL,NULL"),
            ("SELECT a, a IN (1, 2, {R}) FROM t", "1,1 | 2,1 | NULL,NULL"),
            ("SELECT a, a IN (2, {R}, 1) FROM t", OVERFLOW),
            ("SELECT a, 1 IN (a, {R}) FROM t", "1,1 | 2,0 | NULL,NULL"),
            (
                "SELECT a, a IN (NULL, 1, {R}) FROM t",
                "1,1 | 2,NULL | NULL,NULL",
            ),
            (
                "SELECT a, a NOT IN (1, 2, {R}) FROM t",
                "1,0 | 2,0 | NULL,NULL",
            ),
            (
                "SELECT a, a IN (1, 2, (SELECT abs(-9223372036854775807 - (t.b = 10)))) FROM t",
                "1,1 | 2,1 | NULL,NULL",
            ),
            // `IN ()` and an `AND` with the literal 0 are literals for SQLite, so constant.
            ("SELECT a IN (1, 2, (0 AND a), {E}) FROM w", OVERFLOW),
            ("SELECT a IN (1, 2, a IN (), {E}) FROM w", OVERFLOW),
            ("SELECT a IN (1, 2, a NOT IN (), {E}) FROM w", OVERFLOW),
            ("SELECT a IN (1, 2, (1 AND a), {E}) FROM w", "1 | 1"),
            ("SELECT a, a IN (1, {E}) FROM w", "1,1 | 1,1"),
            (
                "SELECT a, 1 IN (1, nosuch) FROM t",
                "error: no such column: nosuch",
            ),
        ],
    );
}

// Ticket #199: in a `WHERE` and a `HAVING`, an `IN` with a column on its left and only `AND`
// and `OR` above it computes each element: SQLite does when it reads it with an index.
#[test]
fn in_of_a_where_with_a_column_computes_each_element() {
    check_with(
        &mut tables(),
        &[
            ("SELECT a FROM w WHERE a IN (1, {E})", OVERFLOW),
            ("SELECT a FROM w WHERE 1 = 1 AND a IN (1, {E})", OVERFLOW),
            ("SELECT a FROM w WHERE a IN (1, {E}) OR a = 5", OVERFLOW),
            ("SELECT a FROM w GROUP BY a HAVING a IN (1, {E})", OVERFLOW),
            ("SELECT v FROM p WHERE id IN (1, {E})", OVERFLOW),
            // SQLite reads no index for these, so they stop at the first equal element.
            ("SELECT a FROM w WHERE (a IN (1, {E})) = 1", "1 | 1"),
            ("SELECT a FROM w WHERE NOT (a IN (1, {E}))", ""),
            ("SELECT a FROM w WHERE a NOT IN (1, {E})", ""),
            ("SELECT a FROM w WHERE a + 0 IN (1, {E})", "1 | 1"),
            (
                "SELECT a FROM w WHERE CASE WHEN a IN (1, {E}) THEN 1 END",
                "1 | 1",
            ),
            ("SELECT a FROM w WHERE COALESCE(a, {E})", "1 | 1"),
            // SQLite gives `5`: it reads no index there. This engine does not know which
            // columns of a table with an index or a key SQLite reads with it, so it gives an
            // error.
            ("SELECT v FROM p WHERE v IN (5, {E})", OVERFLOW),
            // A table with no index: since ticket #219 the value of SQLite.
            ("SELECT a FROM t WHERE a IN (1, {R})", "1"),
            ("DELETE FROM w WHERE a IN (1, {E})", OVERFLOW),
            ("SELECT COUNT(*) FROM w", "2"),
        ],
    );
}

/// A database with the table `d` of ten rows.
fn ten_rows() -> Database {
    let mut db = Database::new();
    db.execute_script(
        "CREATE TABLE d(a INTEGER); \
         INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9)",
    )
    .unwrap();
    db
}

// Ticket #199: a subquery in a part that is not computed does not run, so it adds nothing to
// the count of row combinations. Each subquery reads 10, above the limit of 5.
#[test]
fn subquery_that_is_not_computed_does_not_count() {
    let one = vec![vec![crate::Value::Integer(1)]];
    for sql in [
        "SELECT CASE WHEN 1 THEN 1 ELSE (SELECT COUNT(*) FROM d) END",
        "SELECT CASE WHEN 0 THEN (SELECT COUNT(*) FROM d) ELSE 1 END",
        "SELECT CASE WHEN 1 THEN 1 WHEN (SELECT COUNT(*) FROM d) THEN 2 END",
        "SELECT CASE WHEN 1 OR (SELECT COUNT(*) FROM d) THEN 1 END",
        "SELECT COALESCE(1, (SELECT COUNT(*) FROM d))",
        "SELECT 1 IN (1, (SELECT COUNT(*) FROM d))",
    ] {
        let mut db = ten_rows();
        db.set_row_combination_limit(5);
        assert_eq!(db.execute(sql).unwrap(), one, "{sql}");
    }
    // The same subquery in the part that is computed runs, and it is above the limit.
    for sql in [
        "SELECT CASE WHEN 0 THEN 1 ELSE (SELECT COUNT(*) FROM d) END",
        "SELECT COALESCE(NULL, (SELECT COUNT(*) FROM d))",
        "SELECT 2 IN (1, (SELECT COUNT(*) FROM d))",
    ] {
        let mut db = ten_rows();
        db.set_row_combination_limit(5);
        let error = db.execute(sql).unwrap_err().to_string();
        assert!(
            error.starts_with("too many row combinations: "),
            "{sql}: {error}"
        );
    }
}

/// The tables of `tables`, with `e(a, b)` with no row and `s(c)` with the row 1.
fn tables_219() -> Vec<super::super::Table> {
    let mut tables = tables();
    check_on(
        &mut tables,
        &[
            ("CREATE TABLE e(a INTEGER, b INTEGER)", ""),
            ("CREATE TABLE s(c INTEGER)", ""),
            ("INSERT INTO s VALUES(1)", ""),
        ],
    );
    tables
}

// Ticket #219: the three statements of the ticket that were errors give the value of SQLite,
// and the two that are errors in SQLite stay errors.
#[test]
fn statements_of_ticket_219() {
    check_with(
        &mut tables_219(),
        &[
            ("SELECT a FROM t WHERE a <> 1 AND {R}", "2"),
            ("SELECT 0 AND nosuch", "0"),
            ("SELECT 1 BETWEEN 2 AND 9223372036854775807 + 1", "0"),
            ("SELECT 1 OR {E}", OVERFLOW),
            ("SELECT 1 IN (1, 2, {E})", OVERFLOW),
        ],
    );
}

// Ticket #219: a `WHERE` on one table with no index computes its terms in the order of SQLite.
// Each term is a condition that stops where SQLite stops, and a term with no column is
// computed one time before the rows.
#[test]
fn where_of_a_table_with_no_index_stops_where_sqlite_stops() {
    check_with(
        &mut tables_219(),
        &[
            ("SELECT a FROM t WHERE {R} AND a <> 1", OVERFLOW),
            ("SELECT a FROM t WHERE {R} OR a = 1", OVERFLOW),
            ("SELECT a FROM t WHERE a <> 1 AND a <> 2 AND {R}", ""),
            ("SELECT a FROM t WHERE a <> 1 AND ({R} OR a = 5)", "2"),
            ("SELECT a FROM t WHERE (a <> 1 AND {R}) OR a = 7", "2"),
            ("SELECT a FROM t WHERE a = 7 OR (a <> 1 AND {R})", "2"),
            ("SELECT a FROM t WHERE NOT (a = 1 OR {R})", ""),
            ("SELECT a FROM t WHERE NOT (a = 1) AND {R}", "2"),
            ("SELECT a FROM t WHERE a BETWEEN 2 AND {R}", "2"),
            ("SELECT a FROM t WHERE a NOT BETWEEN 2 AND {R}", "1"),
            ("SELECT a FROM t WHERE a BETWEEN {R} AND 0", OVERFLOW),
            ("SELECT a FROM t WHERE b BETWEEN 15 AND {R}", "2 | NULL"),
            ("SELECT a FROM t WHERE a NOT IN (1, {R})", "2"),
            ("SELECT a FROM t WHERE a IN ({R}, 1)", OVERFLOW),
            ("SELECT a FROM t WHERE a <> 1 AND a IN (2, {R})", "2"),
            ("SELECT a FROM t WHERE a IN (1, 2, {R})", "1 | 2"),
            // A constant list of three or more: each element is computed.
            ("SELECT a FROM t WHERE a IN (1, 2, {E})", OVERFLOW),
            ("SELECT a FROM t WHERE a IN (1, {E})", OVERFLOW),
            // A term with no column is computed before the rows, also for no row.
            ("SELECT a FROM t WHERE a = 5 AND {E}", OVERFLOW),
            ("SELECT a FROM e WHERE {E}", OVERFLOW),
            ("SELECT a FROM e WHERE a = 5 AND {E}", OVERFLOW),
            ("SELECT COUNT(*) FROM t WHERE a = 5 AND {E}", OVERFLOW),
            ("SELECT a FROM t WHERE {R} AND 1 = 2", ""),
            ("SELECT a FROM t WHERE {R} AND 1 - 1", ""),
            ("SELECT a FROM t WHERE {R} AND NULL", ""),
            ("SELECT a FROM t WHERE 1 OR {E}", "1 | 2 | NULL"),
            ("SELECT a FROM t WHERE a = 1 OR {E}", OVERFLOW),
            ("SELECT a FROM e WHERE 1 = 2 AND {E}", ""),
            // A constant `abs` in a term with a column is computed with that term.
            ("SELECT a FROM t WHERE a = 5 AND b = {E}", ""),
            ("SELECT a FROM t WHERE a = 5 AND b + {E} > 0", ""),
            ("SELECT a FROM t WHERE a = 5 AND (b = 1 OR {E})", ""),
            ("SELECT a FROM t WHERE a = 5 AND b BETWEEN 1 AND {E}", ""),
            ("SELECT a FROM t WHERE a = 5 AND b IN (1, {E})", ""),
            ("SELECT a FROM t WHERE a = 5 AND b IN (1, 2, {E})", ""),
            (
                "SELECT a FROM t WHERE a = 5 AND CASE WHEN b > 0 THEN 1 ELSE {E} END",
                "",
            ),
            ("SELECT a FROM t WHERE a = 5 AND COALESCE(b, {E})", ""),
            // An overflow is a real number in SQLite. A term that is false after it decides.
            (
                "SELECT a FROM t WHERE 9223372036854775807 + b > 0 AND a = 5",
                "",
            ),
            (
                "SELECT a FROM t WHERE a BETWEEN 9223372036854775807 + b AND 0",
                "",
            ),
            (
                "SELECT a FROM t WHERE a = 5 AND 9223372036854775807 + b > 0",
                "",
            ),
            // SQLite gives `2` for these two, and the engine does not compute the real number.
            (
                "SELECT a FROM t WHERE a <> 1 AND 9223372036854775807 + 1 > 0",
                OVERFLOW,
            ),
            (
                "SELECT a FROM t WHERE a BETWEEN 2 AND 9223372036854775807 + b",
                OVERFLOW,
            ),
            // The rest of the statement does not change the order.
            ("SELECT COUNT(*) FROM t WHERE a <> 1 AND {R}", "1"),
            ("SELECT a FROM t WHERE a <> 1 AND {R} ORDER BY b", "2"),
            ("SELECT a FROM t WHERE a <> 1 AND {R} LIMIT 5", "2"),
            ("SELECT DISTINCT a FROM t WHERE a <> 1 AND {R}", "2"),
            (
                "SELECT x.a FROM t AS x WHERE x.a <> 1 AND abs(-9223372036854775807 - (x.b = 10))",
                "2",
            ),
            (
                "SELECT a, (SELECT COUNT(*) FROM t AS y WHERE y.a <> 1 AND \
                 abs(-9223372036854775807 - (y.b = 10))) FROM t",
                "1,1 | 2,1 | NULL,1",
            ),
            // SQLite gives `2` for each of these. The engine does not know its order there:
            // two tables, a subquery, and a `HAVING`. It computes each operand.
            ("SELECT t.a FROM t, s WHERE t.a <> 1 AND {R}", OVERFLOW),
            (
                "SELECT a FROM t WHERE a <> 1 AND {R} AND (SELECT 1)",
                OVERFLOW,
            ),
            (
                "SELECT a FROM t GROUP BY a HAVING a <> 1 AND \
                 abs(-9223372036854775807 - (a = 1))",
                OVERFLOW,
            ),
            // In a `SELECT`, SQLite puts the constant of `a = 1`, `b = 10`, `a = 9` and `a = 2`
            // in place of that column in the other terms, and computes a term with no column
            // left before the rows. Since finding 4 of the review, the engine does too.
            ("SELECT a FROM t WHERE a = 1 AND {R} AND b = 10", OVERFLOW),
            ("SELECT a FROM t WHERE a <> 1 AND {R} AND a = 9", OVERFLOW),
            ("SELECT a FROM t WHERE a > 1 AND a = 2 AND {R}", "2"),
            // A `DELETE` on a table with no index follows the same order, and it puts no
            // constant in place of a column.
            ("DELETE FROM t WHERE a <> 1 AND {R} AND a = 9", ""),
            (
                "DELETE FROM t WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))",
                "",
            ),
            (
                "DELETE FROM t WHERE abs(-9223372036854775807 - (a = 7)) AND a = 7",
                "",
            ),
            ("DELETE FROM t WHERE {R} AND a = 9", OVERFLOW),
            ("DELETE FROM e WHERE {E}", OVERFLOW),
            ("DELETE FROM t WHERE a = 9 AND {E}", OVERFLOW),
            ("SELECT COUNT(*) FROM t", "3"),
        ],
    );
}

/// "integer overflow" when `a` is 7, and 9223372036854775807 when it is not.
const A7: &str = "abs(-9223372036854775807 - (a = 7))";
/// "integer overflow" when `a` is 7 and `b` is 10, and `P2` when `a` is 2 and `b` is 10.
const P7: &str = "abs(-9223372036854775807 - (a = 7) * (b = 10))";
const P2: &str = "abs(-9223372036854775807 - (a = 2) * (b = 10))";

// Ticket #219, finding 4 of the review: in a `SELECT`, SQLite puts the constant of a term
// `column = constant` in place of that column in the other terms. A term with no column left is
// computed one time before the rows, and on one table with no index each other term for each
// row, in the order of the terms. Before the fix the first statement gave no row.
#[test]
fn where_puts_the_constant_of_a_column_in_its_place() {
    let mut tables = tables_219();
    check_on(
        &mut tables,
        &[
            ("CREATE TABLE r(a FLOAT, b INTEGER)", ""),
            ("INSERT INTO r VALUES(1, 1)", ""),
        ],
    );
    let cases = [
        ("SELECT a FROM t WHERE a = 7 AND {A7}", OVERFLOW),
        ("SELECT a FROM t WHERE {A7} AND a = 7", OVERFLOW),
        ("SELECT a FROM t WHERE 7 = a AND {A7}", OVERFLOW),
        ("SELECT a FROM t WHERE a = 1 + 6 AND {A7}", OVERFLOW),
        ("SELECT a FROM e WHERE a = 7 AND {A7}", OVERFLOW),
        ("SELECT COUNT(*) FROM t WHERE a = 7 AND {A7}", OVERFLOW),
        (
            "SELECT a FROM t WHERE a = NULL AND abs(-9223372036854775807 - (a IS NULL))",
            OVERFLOW,
        ),
        ("SELECT a FROM t WHERE (a = 7 AND b = 1) AND {A7}", OVERFLOW),
        (
            "SELECT a FROM t WHERE a = 7 AND abs(-9223372036854775807 - (a = 7) + 0 * a)",
            OVERFLOW,
        ),
        // The last term `column = constant` of a column gives its constant, and the terms with
        // no column are computed in their order, up to the first that is false.
        (
            "SELECT a FROM t WHERE abs(-9223372036854775807 - (a = 8)) AND a = 7 AND a = 8",
            OVERFLOW,
        ),
        ("SELECT a FROM t WHERE {A7} AND a = 7 AND a = 8", ""),
        ("SELECT a FROM t WHERE a = 7 AND 1 = 2 AND {A7}", ""),
        ("SELECT a FROM t WHERE a = 7 AND {A7} AND 1 = 2", OVERFLOW),
        // A constant that is a `CAST` or a column is not put in place of the column.
        ("SELECT a FROM t WHERE a = CAST(7 AS INTEGER) AND {A7}", ""),
        (
            "SELECT a FROM t WHERE a = CAST(7 AS INTEGER) + 0 AND {A7}",
            OVERFLOW,
        ),
        (
            "SELECT a FROM t WHERE a = 7 AND b = a AND abs(-9223372036854775807 - (b = 7))",
            "",
        ),
        (
            "SELECT a FROM t WHERE a = 7 AND b = a + 0 AND abs(-9223372036854775807 - (b = 7))",
            OVERFLOW,
        ),
        (
            "SELECT a FROM t WHERE abs(-9223372036854775807 - (b = 7)) AND b = a + 0 AND a = 7",
            OVERFLOW,
        ),
        (
            "SELECT a FROM t WHERE b = 7 AND b = a + 0 AND \
             abs(-9223372036854775807 - (a = 1) * (b = 7))",
            "",
        ),
        // The constant has the type of the column.
        ("SELECT a FROM r WHERE a = 7 AND {A7}", OVERFLOW),
        (
            "SELECT a FROM r WHERE a = 7 AND abs(-9223372036854775807 - (a / 2 = 3))",
            "",
        ),
        (
            "SELECT a FROM t WHERE a = 7.0 AND abs(-9223372036854775807 - (a / 2 = 3))",
            OVERFLOW,
        ),
        (
            "SELECT a FROM t WHERE a = 7.5 AND abs(-9223372036854775807 - (a * 2 = 15))",
            OVERFLOW,
        ),
        // A term with a column is computed for each row in the order of the terms.
        ("SELECT a FROM t WHERE a = 7 AND {P7}", ""),
        ("SELECT a FROM t WHERE {P7} AND a = 7", OVERFLOW),
        ("SELECT a FROM t WHERE b > 0 AND {P7} AND a = 7", OVERFLOW),
        ("SELECT a FROM t WHERE a = 7 AND b > 0 AND {P7}", ""),
        ("SELECT a FROM t WHERE a = 2 AND {P2}", "2"),
        ("SELECT a FROM t WHERE {P2} AND a = 2", OVERFLOW),
        ("SELECT a FROM t WHERE a = 7 AND (b = 1 OR {A7})", ""),
        ("SELECT a FROM t WHERE (a = 7) = 1 AND {A7}", ""),
        ("SELECT a FROM t WHERE a = 7 OR {A7}", "1 | 2"),
        // An index, a key, two tables and a subquery: the terms with no column left.
        ("SELECT a FROM w WHERE a = 7 AND {A7}", OVERFLOW),
        (
            "SELECT v FROM p WHERE id = 7 AND abs(-9223372036854775807 - (id = 7))",
            OVERFLOW,
        ),
        (
            "SELECT v FROM p WHERE v = 7 AND abs(-9223372036854775807 - (v = 7))",
            OVERFLOW,
        ),
        (
            "SELECT t.a FROM t, u WHERE t.a = 7 AND abs(-9223372036854775807 - (t.a = 7))",
            OVERFLOW,
        ),
        (
            "SELECT (SELECT y.a FROM t AS y WHERE y.a = 7 AND \
             abs(-9223372036854775807 - (y.a = 7)))",
            OVERFLOW,
        ),
        // Two tables, a term that keeps a column: the engine does not know the order of SQLite
        // there, and each such term with a constant in place is checked for an error. SQLite gives
        // the error for the second and the third, and no row for the first.
        (
            "SELECT t.a FROM t, u WHERE t.a = 7 AND \
             abs(-9223372036854775807 - (t.a = 7) * (t.b = 10))",
            OVERFLOW,
        ),
        (
            "SELECT t.a FROM t, u WHERE abs(-9223372036854775807 - (t.a = 7) * (t.b = 10)) \
             AND t.a = 7",
            OVERFLOW,
        ),
        (
            "SELECT t.a FROM t, u WHERE u.a = 7 AND \
             abs(-9223372036854775807 - (u.a = 7) + t.b - t.b)",
            OVERFLOW,
        ),
        ("SELECT t.a FROM t, u WHERE t.a = 7 AND t.b > 0", ""),
        (
            "SELECT t.a, u.a FROM t, u WHERE t.a = 2 AND t.b + u.a > 21",
            "2,2",
        ),
        (
            "SELECT a FROM t WHERE a = 7 AND (SELECT abs(-9223372036854775807 - (t.a = 7)))",
            "",
        ),
        ("SELECT a FROM t WHERE a = 7 AND {A7} LIMIT 0", ""),
        // A `DELETE` does not.
        ("DELETE FROM t WHERE a = 7 AND {A7}", ""),
        ("SELECT COUNT(*) FROM t", "3"),
    ];
    for (sql, want) in cases {
        let sql = sql
            .replace("{A7}", A7)
            .replace("{P7}", P7)
            .replace("{P2}", P2);
        check_on(&mut tables, &[(&sql, want)]);
    }
}

// Ticket #219: a condition of a `CASE` and a term of a `WHERE` go on after an operand whose
// value is a real number in SQLite, and an operand after it that decides gives the decision.
#[test]
fn condition_goes_on_after_an_overflow() {
    check(&[
        (
            "SELECT CASE WHEN 9223372036854775807 + 1 > 0 AND 1 = 2 THEN 1 ELSE 2 END",
            "2",
        ),
        (
            "SELECT CASE WHEN 9223372036854775807 + 1 < 0 OR 1 = 1 THEN 1 ELSE 2 END",
            "1",
        ),
    ]);
}

// Ticket #219: outside a condition SQLite computes each operand of `BETWEEN`. A comparison
// that is 0 decides, so an overflow in the other bound is no error.
#[test]
fn between_outside_a_condition_computes_each_operand() {
    check_with(
        &mut tables_219(),
        &[
            ("SELECT 3 BETWEEN 9223372036854775807 + 1 AND 2", "0"),
            ("SELECT 1 NOT BETWEEN 2 AND 9223372036854775807 + 1", "1"),
            ("SELECT 3 NOT BETWEEN 9223372036854775807 + 1 AND 2", "1"),
            (
                "SELECT 1 BETWEEN 2 AND (-9223372036854775807 - 1) / -1",
                "0",
            ),
            (
                "SELECT 1 BETWEEN (-9223372036854775807 - 1) / -1 AND 0",
                "0",
            ),
            ("SELECT 1 BETWEEN 2 AND 9223372036854775807 * 2", "0"),
            ("SELECT 1 BETWEEN 2 AND 1 / 0", "0"),
            ("SELECT 1 IN (1, 1 / 0)", "1"),
            ("SELECT 1 OR 1 % 0", "1"),
            ("SELECT 1 BETWEEN 2 AND {E}", OVERFLOW),
            ("SELECT 3 BETWEEN {E} AND 2", OVERFLOW),
            (
                "SELECT a, a BETWEEN 5 AND 9223372036854775807 + b FROM t WHERE a IS NOT NULL",
                "1,0 | 2,0",
            ),
            (
                "SELECT a, a NOT BETWEEN 5 AND 9223372036854775807 + b FROM t \
                 WHERE a IS NOT NULL",
                "1,1 | 2,1",
            ),
            (
                "SELECT a, a BETWEEN 9223372036854775807 + b AND 0 FROM t WHERE a IS NOT NULL",
                "1,0 | 2,0",
            ),
            ("SELECT a, a BETWEEN 2 AND {R} FROM t", OVERFLOW),
            ("SELECT a, a BETWEEN {R} AND 0 FROM t", OVERFLOW),
            // SQLite gives `1, 0, 0, 0, NULL, NULL`: the result needs the real number there.
            ("SELECT 1 BETWEEN 0 AND 9223372036854775807 + 1", OVERFLOW),
            ("SELECT 1 BETWEEN 9223372036854775807 + 1 AND 2", OVERFLOW),
            ("SELECT 9223372036854775807 + 1 BETWEEN 2 AND 3", OVERFLOW),
            (
                "SELECT 1 AND 9223372036854775807 + 1 BETWEEN 2 AND 3",
                OVERFLOW,
            ),
            (
                "SELECT NULL BETWEEN 2 AND 9223372036854775807 + 1",
                OVERFLOW,
            ),
            (
                "SELECT 1 BETWEEN NULL AND 9223372036854775807 + 1",
                OVERFLOW,
            ),
        ],
    );
}

// Ticket #219: SQLite's parser drops the operands of an `AND` with the literal 0 and the left
// operand of `IN ()` before it reads the names, so a name that is no column there is no error.
#[test]
fn name_in_an_operand_that_sqlite_drops_is_no_error() {
    let unsupported = "error: unsupported syntax at Word(\"nosuch\")";
    let no_column = "error: no such column: nosuch";
    check_with(
        &mut tables_219(),
        &[
            ("SELECT nosuch AND 0", "0"),
            ("SELECT 0 AND nosuch.x", "0"),
            ("SELECT 0 AND t.a", "0"),
            ("SELECT (0 AND nosuch) + 1", "1"),
            ("SELECT 0 AND (1 AND nosuch)", "0"),
            ("SELECT nosuch AND (1 AND 0)", "0"),
            ("SELECT 0 AND nosuch AND nosuch2", "0"),
            ("SELECT nosuch IN ()", "0"),
            ("SELECT nosuch NOT IN ()", "1"),
            ("SELECT CASE WHEN 0 AND nosuch THEN 1 ELSE 2 END", "2"),
            ("SELECT COALESCE(NULL, 0 AND nosuch)", "0"),
            ("SELECT 1 IN (1, 0 AND nosuch)", "1"),
            ("SELECT (SELECT 0 AND nosuch)", "0"),
            ("SELECT 1 LIMIT 0 AND nosuch", ""),
            ("SELECT a FROM t LIMIT 0 AND nosuch", ""),
            ("SELECT a FROM t LIMIT 1 OFFSET 0 AND nosuch", "1"),
            // A dropped aggregate function makes no aggregate query.
            ("SELECT 0 AND COUNT(*) FROM t", "0 | 0 | 0"),
            ("SELECT nosuch IN () AND COUNT(*) FROM t", "0 | 0 | 0"),
            ("SELECT 0 AND SUM(nosuch) FROM t", "0 | 0 | 0"),
            // SQLite gives "no such column: nosuch" for these. With no `FROM` the error here
            // is the one of a token that the grammar does not permit.
            ("SELECT 1 AND nosuch", unsupported),
            ("SELECT 1 OR nosuch", unsupported),
            ("SELECT 1 IN (1, nosuch)", unsupported),
            ("SELECT 1 BETWEEN 2 AND nosuch", unsupported),
            ("SELECT 0 AND nosuch, nosuch", unsupported),
            // SQLite gives "incomplete input".
            ("SELECT 0 AND (", "error: unexpected end of the statement"),
            (
                "SELECT 0 AND nosuch +",
                "error: unexpected end of the statement",
            ),
            // SQLite gives 0: its parser drops the call too. Only a name is no error here.
            (
                "SELECT 0 AND (nosuch + abs(1, 2))",
                "error: wrong number of arguments to function abs",
            ),
            (
                "SELECT 0 AND nosuch(1)",
                "error: unsupported syntax at Word(\"nosuch\")",
            ),
            // With `FROM`.
            ("SELECT a, nosuch AND 0 FROM t", "1,0 | 2,0 | NULL,0"),
            ("SELECT a, nosuch IN () FROM t", "1,0 | 2,0 | NULL,0"),
            ("SELECT a, 0 AND t.nosuch FROM t", "1,0 | 2,0 | NULL,0"),
            ("SELECT a, 0 AND x.a FROM t", "1,0 | 2,0 | NULL,0"),
            ("SELECT a FROM t WHERE 0 AND nosuch", ""),
            ("SELECT a FROM t WHERE nosuch AND 0", ""),
            ("SELECT a FROM t WHERE a = 1 OR (0 AND nosuch)", "1"),
            ("SELECT COUNT(*) FROM t WHERE 0 AND nosuch", "0"),
            ("SELECT 0 AND nosuch FROM e", ""),
            (
                "SELECT a, (SELECT 0 AND nosuch FROM e) FROM t",
                "1,NULL | 2,NULL | NULL,NULL",
            ),
            ("SELECT a FROM t GROUP BY a HAVING 0 AND nosuch", ""),
            ("SELECT a FROM t WHERE a = 1 OR nosuch", no_column),
            ("SELECT a FROM t WHERE a <> 1 AND nosuch", no_column),
            ("SELECT a, 1 AND nosuch FROM t", no_column),
            // The `AND` is the literal 0, so it is the number of a result column, and 0 is out
            // of range. SQLite gives "1st ORDER BY term out of range - should be between 1
            // and 1", and the same for `GROUP BY`.
            (
                "SELECT a FROM t ORDER BY 0 AND nosuch",
                "error: ORDER BY term 1 out of range - should be between 1 and 1",
            ),
            (
                "SELECT a FROM t ORDER BY 0 AND a",
                "error: ORDER BY term 1 out of range - should be between 1 and 1",
            ),
            (
                "SELECT a FROM t ORDER BY -(0 AND a)",
                "error: ORDER BY term 1 out of range - should be between 1 and 1",
            ),
            (
                "SELECT 1 ORDER BY 0 AND nosuch",
                "error: ORDER BY term 1 out of range - should be between 1 and 1",
            ),
            (
                "SELECT a FROM t GROUP BY 0 AND nosuch",
                "error: GROUP BY term 1 out of range - should be between 1 and 1",
            ),
            (
                "SELECT a FROM t GROUP BY 0 AND a",
                "error: GROUP BY term 1 out of range - should be between 1 and 1",
            ),
            // In a `DELETE` and in the `VALUES` of an `INSERT`.
            ("DELETE FROM t WHERE 0 AND nosuch", ""),
            ("DELETE FROM t WHERE a = 9 AND (0 AND nosuch)", ""),
            ("SELECT COUNT(*) FROM t", "3"),
            ("INSERT INTO e VALUES (0 AND nosuch, 1)", ""),
            ("SELECT a, b FROM e", "0,1"),
        ],
    );
}

/// The tables of ticket #231, each `(a INTEGER, b INTEGER, c INTEGER)`: `t` with no row and no
/// index, `ti` with no row and the index `ib` on `b`, `ta` with no row and the index `ia` on `a`,
/// `r` with the rows `(1, 10, 100)` and `(2, 20, 200)` and no index, and `ri` with the same rows
/// and an index on `b`.
fn tables_231() -> Vec<super::super::Table> {
    check(&[
        ("CREATE TABLE t(a INTEGER, b INTEGER, c INTEGER)", ""),
        ("CREATE TABLE ti(a INTEGER, b INTEGER, c INTEGER)", ""),
        ("CREATE INDEX ib ON ti(b)", ""),
        ("CREATE TABLE ta(a INTEGER, b INTEGER, c INTEGER)", ""),
        ("CREATE INDEX ia ON ta(a)", ""),
        ("CREATE TABLE r(a INTEGER, b INTEGER, c INTEGER)", ""),
        ("INSERT INTO r VALUES(1, 10, 100),(2, 20, 200)", ""),
        ("CREATE TABLE ri(a INTEGER, b INTEGER, c INTEGER)", ""),
        ("CREATE INDEX rib ON ri(b)", ""),
        ("INSERT INTO ri VALUES(1, 10, 100),(2, 20, 200)", ""),
    ])
}

// Ticket #231: each statement of the ticket, on the empty table `t(a, b, c)` with no index and
// with the index `ib` on `b`. A term of a `WHERE` with no column is computed one time before the
// rows on each plan, so its error is the error of the statement. Before the fix the statements
// with the index gave no row and `0`.
#[test]
fn statements_of_ticket_231() {
    let cases = [
        ("SELECT a FROM t WHERE {E}", OVERFLOW),
        ("SELECT a FROM t WHERE a = 1 AND {E}", OVERFLOW),
        ("SELECT a FROM t WHERE (NOT {E})", OVERFLOW),
        ("SELECT a FROM t WHERE ({E} IN (20))", OVERFLOW),
        ("SELECT count(*) FROM t WHERE {E}", OVERFLOW),
        ("SELECT {E} FROM t", ""),
    ];
    for index in [None, Some("CREATE INDEX ib ON t(b)")] {
        let mut tables = check(&[("CREATE TABLE t(a INTEGER, b INTEGER, c INTEGER)", "")]);
        if let Some(index) = index {
            check_on(&mut tables, &[(index, "")]);
        }
        check_with(&mut tables, &cases);
    }
}

// Ticket #231: a term of a `WHERE` with no column, alone and in `AND`, `OR`, `NOT`, `IN` and
// `BETWEEN`, with no index, with an index on a column that the `WHERE` reads and on one that it
// does not read. SQLite computes it one time before the rows, in the order of the terms, and up
// to the first that is false.
#[test]
fn constant_where_term_is_computed_before_the_rows_on_each_plan() {
    check_with(
        &mut tables_231(),
        &[
            ("SELECT a FROM ti WHERE {E}", OVERFLOW),
            ("SELECT a FROM ta WHERE {E}", OVERFLOW),
            ("SELECT a FROM ta WHERE a = 1 AND {E}", OVERFLOW),
            ("SELECT a FROM ta WHERE {E} AND a = 1", OVERFLOW),
            ("SELECT a FROM ti WHERE b = 1 AND {E}", OVERFLOW),
            ("SELECT a FROM ti WHERE {E} AND b = 1", OVERFLOW),
            ("SELECT a FROM ta WHERE (NOT {E})", OVERFLOW),
            ("SELECT a FROM ti WHERE 1 AND NOT {E}", OVERFLOW),
            ("SELECT a FROM ta WHERE ({E} IN (20))", OVERFLOW),
            ("SELECT a FROM ti WHERE 20 IN ({E})", OVERFLOW),
            ("SELECT a FROM ti WHERE 20 IN (20, {E})", ""),
            ("SELECT a FROM ti WHERE 20 IN (1, {E})", OVERFLOW),
            ("SELECT a FROM ti WHERE 20 IN (20, 2, {E})", OVERFLOW),
            ("SELECT a FROM t WHERE {E} BETWEEN 1 AND 2", OVERFLOW),
            ("SELECT a FROM ti WHERE {E} BETWEEN 1 AND 2", OVERFLOW),
            ("SELECT a FROM ti WHERE 5 BETWEEN 1 AND {E}", OVERFLOW),
            ("SELECT a FROM ti WHERE 5 BETWEEN {E} AND 9", OVERFLOW),
            ("SELECT a FROM t WHERE 5 BETWEEN 9 AND {E}", ""),
            ("SELECT a FROM ti WHERE 5 BETWEEN 9 AND {E}", ""),
            ("SELECT a FROM ti WHERE 0 OR {E}", OVERFLOW),
            ("SELECT a FROM ti WHERE 1 OR {E}", ""),
            ("SELECT a FROM ti WHERE 1 = 2 AND {E}", ""),
            ("SELECT a FROM ti WHERE {E} AND 1 = 2", OVERFLOW),
            ("SELECT a FROM ti WHERE b = 1 AND 1 = 2 AND {E}", ""),
            ("SELECT count(*) FROM ta WHERE a = 1 AND {E}", OVERFLOW),
            ("SELECT {E} FROM ti", ""),
            ("SELECT {E} FROM ta WHERE a = 1", ""),
            // A term with a column is computed with the rows, and the table has none.
            ("SELECT a FROM ti WHERE a = 1 OR {E}", ""),
            ("SELECT a FROM ti WHERE b = 1 OR {E}", ""),
            ("SELECT a FROM ti WHERE {E} OR b = 1", ""),
            // The rest of the statement does not change it.
            ("SELECT b FROM ti WHERE {E} GROUP BY b", OVERFLOW),
            ("SELECT a FROM ti WHERE {E} ORDER BY b", OVERFLOW),
            ("SELECT a FROM ti WHERE {E} LIMIT 0", ""),
            ("SELECT a FROM ti WHERE {E} LIMIT 1", OVERFLOW),
            ("SELECT DISTINCT a FROM ti WHERE {E}", OVERFLOW),
            ("SELECT EXISTS (SELECT 1 FROM ti WHERE {E})", OVERFLOW),
            // A subquery in another term: a subquery is computed with the rows.
            ("SELECT a FROM ti WHERE (SELECT 0) AND {E}", OVERFLOW),
            ("SELECT a FROM t WHERE (SELECT 0) AND {E}", OVERFLOW),
            ("SELECT a FROM t WHERE {E} AND (SELECT 0)", OVERFLOW),
            ("SELECT a FROM t WHERE a IN (SELECT 1) AND {E}", OVERFLOW),
            ("SELECT a FROM t WHERE EXISTS (SELECT 1) AND {E}", OVERFLOW),
            ("SELECT a FROM ti WHERE (SELECT {E})", ""),
            ("SELECT a FROM ri WHERE (SELECT {E})", OVERFLOW),
            ("SELECT a FROM ri WHERE 1 = 2 AND (SELECT {E})", ""),
            // With rows.
            ("SELECT a FROM ri WHERE b = 10 AND {E}", OVERFLOW),
            ("SELECT a FROM ri WHERE b > 0 AND 1 = 1", "1 | 2"),
            ("SELECT a FROM ri WHERE b = 10 OR {E}", OVERFLOW),
            ("SELECT a FROM ri WHERE {E} OR b = 10", OVERFLOW),
            ("SELECT a FROM ri WHERE b = 10 AND (1 OR {E})", "1"),
            ("SELECT a FROM ri WHERE b = 10 AND NOT (1 OR {E})", ""),
            (
                "SELECT a FROM ri WHERE b = 10 AND 5 NOT BETWEEN 9 AND {E}",
                "1",
            ),
            ("SELECT a FROM ri WHERE b = 10 AND 20 NOT IN (20, {E})", ""),
            ("SELECT a, {E} FROM ri WHERE b = 10", OVERFLOW),
            ("SELECT a, {E} FROM ri WHERE b = 99", ""),
            ("SELECT count(*) FROM ri WHERE {E}", OVERFLOW),
            (
                "SELECT a FROM ri WHERE a = 1 AND abs(-9223372036854775807 - (a = 7))",
                "1",
            ),
            (
                "SELECT a FROM ta WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))",
                OVERFLOW,
            ),
        ],
    );
}

// Ticket #231: in a condition, SQLite replaces `x OR 1` with 1 and `x AND (0 OR 0)` with 0, so it
// computes no `x`. Outside a condition it computes `x`.
#[test]
fn condition_with_an_operand_that_is_always_true_or_false() {
    check_with(
        &mut tables_231(),
        &[
            ("SELECT a FROM t WHERE {E} OR 1", ""),
            ("SELECT a FROM ti WHERE {E} OR 1", ""),
            ("SELECT a FROM r WHERE {E} OR 1", "1 | 2"),
            ("SELECT a FROM ri WHERE {E} OR 1", "1 | 2"),
            ("SELECT a FROM r WHERE {E} OR 2", "1 | 2"),
            ("SELECT a FROM r WHERE {E} OR (1)", "1 | 2"),
            ("SELECT a FROM r WHERE {E} OR (2 OR 1)", "1 | 2"),
            ("SELECT a FROM r WHERE {E} OR ({E} OR 1)", "1 | 2"),
            ("SELECT a FROM r WHERE ({E} OR 1) AND a = 1", "1"),
            ("SELECT a FROM r WHERE a = 1 AND ({E} OR 1)", "1"),
            ("SELECT a FROM ri WHERE ({E} OR 1) AND a = 1", "1"),
            ("SELECT a FROM r WHERE a = 1 OR {E} OR 1", "1 | 2"),
            ("SELECT a FROM r WHERE NOT ({E} OR 1)", ""),
            ("SELECT a FROM r WHERE NOT ({E} AND 0)", "1 | 2"),
            ("SELECT a FROM r WHERE {E} BETWEEN 1 AND 2 OR 1", "1 | 2"),
            ("SELECT a FROM r WHERE NOT ({E} AND (0 OR 0))", "1 | 2"),
            ("SELECT a FROM ri WHERE NOT ({E} AND (0 OR 0))", "1 | 2"),
            (
                "SELECT a FROM r WHERE NOT ({E} AND (1 AND 0 OR 0))",
                "1 | 2",
            ),
            ("SELECT a FROM r WHERE a = 1 OR ({E} AND (0 OR 0))", "1"),
            ("SELECT a FROM r WHERE ({E} AND (0 OR 0)) OR a = 1", "1"),
            ("SELECT a FROM ri WHERE {E} OR (1 AND 2)", "1 | 2"),
            ("SELECT CASE WHEN {E} OR 1 THEN 1 ELSE 2 END", "1"),
            ("SELECT CASE WHEN {E} AND (0 OR 0) THEN 1 ELSE 2 END", "2"),
            (
                "SELECT a FROM r WHERE CASE WHEN {E} OR (1 AND 2) THEN 1 END",
                "1 | 2",
            ),
            // The `AND`s at the top are terms, each one computed in its order.
            ("SELECT a FROM r WHERE {E} AND (0 OR 0)", OVERFLOW),
            ("SELECT a FROM ri WHERE {E} AND (0 OR 0)", OVERFLOW),
            ("SELECT a FROM ri WHERE {E} OR (0 OR 0)", OVERFLOW),
            // No integer literal that is not 0 on the right: `x` is computed.
            ("SELECT a FROM r WHERE {E} OR 1 = 1", OVERFLOW),
            ("SELECT a FROM r WHERE {E} OR -1", OVERFLOW),
            ("SELECT a FROM r WHERE {E} OR 1.5", OVERFLOW),
            ("SELECT a FROM r WHERE {E} OR 0", OVERFLOW),
            ("SELECT a FROM r WHERE {E} OR NULL", OVERFLOW),
            ("SELECT a FROM r WHERE {E} AND 1", OVERFLOW),
            ("SELECT a FROM r WHERE {E} OR a = 1", OVERFLOW),
            ("SELECT {E} OR 1", OVERFLOW),
            ("DELETE FROM r WHERE {E} OR 1", ""),
            ("SELECT count(*) FROM r", "0"),
        ],
    );
}

// Finding 2 of the review of ticket #231: in a subquery on one table, a term with a column of the
// query around it and no column of the subquery is computed before the rows of the subquery, for
// each row of the query around it, also on a table with an index and no row. Before the fix the
// statements with "integer overflow" gave `NULL`.
#[test]
fn term_with_a_column_of_the_query_around_is_computed_before_the_rows() {
    let mut tables = tables_231();
    check_on(
        &mut tables,
        &[
            ("CREATE TABLE o(x INTEGER)", ""),
            ("INSERT INTO o VALUES(1)", ""),
        ],
    );
    let x1 = "abs(-9223372036854775807 - (o.x = 1))";
    let x2 = "abs(-9223372036854775807 - (o.x = 2))";
    let cases = [
        ("SELECT (SELECT 1 FROM t WHERE o.x + {E}) FROM o", OVERFLOW),
        ("SELECT (SELECT 1 FROM ti WHERE o.x + {E}) FROM o", OVERFLOW),
        ("SELECT (SELECT 1 FROM ti WHERE {E}) FROM o", OVERFLOW),
        ("SELECT (SELECT 1 FROM ti WHERE {X1}) FROM o", OVERFLOW),
        ("SELECT (SELECT 1 FROM ti WHERE {X2}) FROM o", "NULL"),
        (
            "SELECT (SELECT 1 FROM ti WHERE o.x = 2 AND {E}) FROM o",
            "NULL",
        ),
        (
            "SELECT (SELECT 1 FROM t WHERE o.x = 2 AND {E}) FROM o",
            "NULL",
        ),
        (
            "SELECT (SELECT 1 FROM ti WHERE {E} AND o.x = 2) FROM o",
            OVERFLOW,
        ),
        (
            "SELECT (SELECT 1 FROM ri WHERE b = 99 AND {X1}) FROM o",
            OVERFLOW,
        ),
        (
            "SELECT (SELECT a FROM ri WHERE b = 10 AND o.x = 1) FROM o",
            "1",
        ),
        (
            "SELECT (SELECT a FROM ri WHERE b = 10 AND o.x = 2) FROM o",
            "NULL",
        ),
        (
            "SELECT (SELECT 1 FROM ti WHERE b = 1 OR {X1}) FROM o",
            "NULL",
        ),
        ("SELECT (SELECT 1 FROM ti WHERE NOT {X1}) FROM o", OVERFLOW),
        (
            "SELECT (SELECT 1 FROM ti WHERE o.x IN ({E})) FROM o",
            OVERFLOW,
        ),
        (
            "SELECT (SELECT 1 FROM ti WHERE o.x BETWEEN 0 AND {E}) FROM o",
            OVERFLOW,
        ),
        (
            "SELECT (SELECT 1 FROM ti WHERE o.x BETWEEN 5 AND {E}) FROM o",
            "NULL",
        ),
        (
            "SELECT (SELECT count(*) FROM ti WHERE {X1}) FROM o",
            OVERFLOW,
        ),
        (
            "SELECT EXISTS (SELECT 1 FROM ti WHERE {X1}) FROM o",
            OVERFLOW,
        ),
        (
            "SELECT x FROM o WHERE EXISTS (SELECT 1 FROM ti WHERE {X1})",
            OVERFLOW,
        ),
        ("SELECT (SELECT 1 FROM ti WHERE {X1} OR 1) FROM o", "NULL"),
        (
            "SELECT (SELECT 1 FROM ti WHERE (SELECT 0) AND {X1}) FROM o",
            OVERFLOW,
        ),
        ("DELETE FROM o", ""),
        ("SELECT (SELECT 1 FROM ti WHERE {X1}) FROM o", ""),
    ];
    for (sql, want) in cases {
        let sql = sql.replace("{X1}", x1).replace("{X2}", x2);
        check_with(&mut tables, &[(&sql, want)]);
    }
}

// Ticket #251: each statement of the ticket, on the empty tables `t(a, b)` and `u(c)`, and the
// `UPDATE` and the `DELETE` on `t` with the index `ib` on `b`. Before the fix the `SELECT` gave no
// row, and the `UPDATE` and the `DELETE` changed no row with no error.
#[test]
fn statements_of_ticket_251() {
    let mut tables = check(&[
        ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
        ("CREATE TABLE u(c INTEGER)", ""),
    ]);
    check_with(&mut tables, &[("SELECT a FROM t, u WHERE {E}", OVERFLOW)]);
    check_on(&mut tables, &[("CREATE INDEX ib ON t(b)", "")]);
    check_with(
        &mut tables,
        &[
            ("UPDATE t SET a = 1 WHERE {E}", OVERFLOW),
            ("DELETE FROM t WHERE {E}", OVERFLOW),
        ],
    );
}

// Ticket #251: on two tables or more, a term of a `WHERE` with no column is computed one time
// before the rows, in the order of the terms and up to the first that is false, with no row and
// with rows. The tables of `tables_231`, `u(c)` with no row and `ru(c)` with 1 and 2.
#[test]
fn constant_where_term_on_two_tables_is_computed_before_the_rows() {
    let mut tables = tables_231();
    check_on(
        &mut tables,
        &[
            ("CREATE TABLE u(c INTEGER)", ""),
            ("CREATE TABLE ru(c INTEGER)", ""),
            ("INSERT INTO ru VALUES (1), (2)", ""),
            ("CREATE TABLE o(x INTEGER)", ""),
            ("INSERT INTO o VALUES (1)", ""),
        ],
    );
    check_with(
        &mut tables,
        &[
            ("SELECT t.a FROM t, ti WHERE {E}", OVERFLOW),
            ("SELECT r.a FROM r, u WHERE {E}", OVERFLOW),
            ("SELECT r.a FROM r, ru WHERE {E}", OVERFLOW),
            ("SELECT ri.a FROM ri, ru WHERE {E}", OVERFLOW),
            ("SELECT a FROM t, u, ru WHERE {E}", OVERFLOW),
            ("SELECT a FROM t CROSS JOIN u WHERE {E}", OVERFLOW),
            ("SELECT count(*) FROM t, u WHERE {E}", OVERFLOW),
            ("SELECT a FROM t, u WHERE 1 = 2 AND {E}", ""),
            ("SELECT a FROM t, u WHERE {E} AND 1 = 2", OVERFLOW),
            ("SELECT ru.c FROM ru, ru AS v WHERE {E} AND 1 = 2", OVERFLOW),
            ("SELECT a FROM t, u WHERE t.a = u.c AND {E}", OVERFLOW),
            ("SELECT a FROM t, u WHERE {E} AND t.a = 1", OVERFLOW),
            ("SELECT a FROM t, u WHERE NOT {E}", OVERFLOW),
            ("SELECT a FROM t, u WHERE 0 OR {E}", OVERFLOW),
            ("SELECT a FROM t, u WHERE {E} LIMIT 0", ""),
            ("SELECT EXISTS (SELECT 1 FROM t, u WHERE {E})", OVERFLOW),
            ("SELECT a FROM t, u WHERE (SELECT 0) AND {E}", OVERFLOW),
            ("SELECT a FROM t, u WHERE changes() = 0 AND {E}", OVERFLOW),
            // The section `always`, and a term with a column: computed with the rows.
            ("SELECT a FROM t, u WHERE {E} OR 1", ""),
            ("SELECT ru.c FROM t, ru WHERE {E} OR 1", ""),
            ("SELECT a FROM t, u WHERE t.a = 1 OR {E}", ""),
            ("SELECT a FROM t, u WHERE {E} OR t.a = 1", ""),
            ("SELECT r.a FROM r, ru WHERE r.a = 1 OR {E}", OVERFLOW),
            // A term that is true keeps the rows of the other terms.
            ("SELECT r.a FROM r, ru WHERE r.a = ru.c AND 1 = 1", "1 | 2"),
            ("SELECT r.a FROM r, ru WHERE r.a = ru.c AND 1 = 2", ""),
            (
                "SELECT count(*) FROM ru, ru AS v WHERE 1 = 1 AND ru.c = 1",
                "2",
            ),
            // A constant in place of a column (the section `propagation`).
            (
                "SELECT a FROM t, u WHERE t.a = 7 AND abs(-9223372036854775807 - (t.a = 7))",
                OVERFLOW,
            ),
            // A column of the query around a subquery is a constant there.
            (
                "SELECT (SELECT 1 FROM t, u WHERE o.x + {E}) FROM o",
                OVERFLOW,
            ),
            (
                "SELECT (SELECT 1 FROM t, u WHERE abs(-9223372036854775807 - (o.x = 1))) FROM o",
                OVERFLOW,
            ),
            (
                "SELECT (SELECT 1 FROM t, u WHERE abs(-9223372036854775807 - (o.x = 2))) FROM o",
                "NULL",
            ),
        ],
    );
}

// Ticket #251: an `UPDATE` and a `DELETE` compute a term of the `WHERE` with no column one time
// before the rows, on a table with and with no index, with no row and with rows. They put no
// constant in place of a column. The tables of `tables_231`.
#[test]
fn constant_where_term_of_update_and_delete_is_computed_before_the_rows() {
    check_with(
        &mut tables_231(),
        &[
            ("UPDATE t SET a = 1 WHERE {E}", OVERFLOW),
            ("DELETE FROM t WHERE {E}", OVERFLOW),
            ("UPDATE ti SET a = 1 WHERE {E}", OVERFLOW),
            ("DELETE FROM ti WHERE {E}", OVERFLOW),
            ("UPDATE r SET a = 1 WHERE {E}", OVERFLOW),
            ("DELETE FROM r WHERE {E}", OVERFLOW),
            ("UPDATE ri SET a = 1 WHERE {E}", OVERFLOW),
            ("DELETE FROM ri WHERE {E}", OVERFLOW),
            ("SELECT a, b FROM r", "1,10 | 2,20"),
            ("SELECT a, b FROM ri", "1,10 | 2,20"),
            ("UPDATE ti SET a = 1 WHERE b = 1 AND {E}", OVERFLOW),
            ("DELETE FROM ti WHERE {E} AND b = 1", OVERFLOW),
            ("DELETE FROM ta WHERE a = 1 AND {E}", OVERFLOW),
            ("UPDATE ta SET b = 1 WHERE a = 1 AND {E}", OVERFLOW),
            ("UPDATE ti SET a = 1 WHERE 1 = 2 AND {E}", ""),
            ("DELETE FROM ti WHERE 1 = 2 AND {E}", ""),
            ("DELETE FROM ri WHERE 1 = 2 AND {E}", ""),
            ("DELETE FROM ri WHERE {E} AND 1 = 2", OVERFLOW),
            ("UPDATE ti SET a = 1 WHERE NOT {E}", OVERFLOW),
            ("DELETE FROM ti WHERE 0 OR {E}", OVERFLOW),
            ("UPDATE ti SET a = 1 WHERE {E} LIMIT 1", OVERFLOW),
            ("DELETE FROM ti WHERE {E} LIMIT 1", OVERFLOW),
            ("DELETE FROM ta WHERE {E} LIMIT 0", ""),
            ("UPDATE OR REPLACE ti SET a = 1 WHERE {E}", OVERFLOW),
            ("UPDATE ti SET a = 1 WHERE changes() = 0 AND {E}", OVERFLOW),
            ("DELETE FROM ri WHERE changes() = 5 AND {E}", OVERFLOW),
            // A term with a column is computed with the rows, and the section `always`.
            ("DELETE FROM ti WHERE b = 1 OR {E}", ""),
            ("UPDATE ti SET a = 1 WHERE {E} OR b = 1", ""),
            ("UPDATE ti SET a = 1 WHERE {E} OR 1", ""),
            ("UPDATE ri SET a = 5 WHERE b = 10 OR {E}", OVERFLOW),
            ("DELETE FROM ri WHERE {E} OR b = 10", OVERFLOW),
            // No constant in place of a column.
            (
                "DELETE FROM ta WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))",
                "",
            ),
            (
                "UPDATE ta SET b = 1 WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))",
                "",
            ),
            (
                "DELETE FROM t WHERE a = 7 AND abs(-9223372036854775807 - (a = 7))",
                "",
            ),
            // A term that is true keeps the rows of the other terms.
            ("UPDATE ri SET a = 7 WHERE b = 10 AND 1 = 1", ""),
            ("SELECT a, b FROM ri", "7,10 | 2,20"),
            ("UPDATE ri SET a = 1 WHERE b = 10 AND 1 = 2", ""),
            ("DELETE FROM ri WHERE b = 20 AND 1 = 1", ""),
            ("SELECT a, b FROM ri", "7,10"),
        ],
    );
}

// Ticket #251, review: an `UPDATE` with `FROM` computes a term of the `WHERE` with no column, or
// none left with a constant in place of a column, one time before the rows, as a `SELECT` on two
// tables or more does. Before the fix `UPDATE t SET a = 1 FROM u WHERE X` changed no row with no
// error. The tables of `tables_231`, `u(c)` with no row and `ru(c)` with 1 and 2.
#[test]
fn constant_where_term_of_update_with_from_is_computed_before_the_rows() {
    let mut tables = tables_231();
    check_on(
        &mut tables,
        &[
            ("CREATE TABLE u(c INTEGER)", ""),
            ("CREATE TABLE ru(c INTEGER)", ""),
            ("INSERT INTO ru VALUES (1), (2)", ""),
        ],
    );
    check_with(
        &mut tables,
        &[
            ("UPDATE t SET a = 1 FROM u WHERE {E}", OVERFLOW),
            ("UPDATE ti SET a = 1 FROM u WHERE {E}", OVERFLOW),
            ("UPDATE r SET a = 1 FROM u WHERE {E}", OVERFLOW),
            ("UPDATE t SET a = 1 FROM ru WHERE {E}", OVERFLOW),
            ("UPDATE r SET a = 1 FROM ru WHERE {E}", OVERFLOW),
            ("UPDATE ri SET a = 1 FROM ru WHERE {E}", OVERFLOW),
            (
                "UPDATE r SET a = 1 FROM ru WHERE r.a = ru.c AND {E}",
                OVERFLOW,
            ),
            ("UPDATE r SET a = 1 FROM ru, u WHERE {E}", OVERFLOW),
            ("SELECT a, b FROM r", "1,10 | 2,20"),
            ("UPDATE t SET a = 1 FROM u WHERE 1 = 2 AND {E}", ""),
            ("UPDATE r SET a = 1 FROM ru WHERE 1 = 2 AND {E}", ""),
            ("UPDATE t SET a = 1 FROM u WHERE {E} AND 1 = 2", OVERFLOW),
            ("UPDATE r SET a = 1 FROM ru WHERE {E} AND 1 = 2", OVERFLOW),
            ("UPDATE t SET a = 1 FROM u WHERE NOT {E}", OVERFLOW),
            (
                "UPDATE t SET a = 1 FROM u WHERE changes() = 0 AND {E}",
                OVERFLOW,
            ),
            ("UPDATE t SET a = 1 FROM u WHERE {E} OR 1", ""),
            ("UPDATE t SET a = 1 FROM u WHERE t.a = 1 OR {E}", ""),
            // A constant in place of a column of the table or of the `FROM` (`propagation`).
            (
                "UPDATE t SET a = 1 FROM u WHERE t.a = 7 AND abs(-9223372036854775807 - (t.a = 7))",
                OVERFLOW,
            ),
            (
                "UPDATE t SET a = 1 FROM u WHERE u.c = 7 AND abs(-9223372036854775807 - (u.c = 7))",
                OVERFLOW,
            ),
            // A term that is true keeps the rows of the other terms, and one that is false
            // changes no row.
            (
                "UPDATE r SET b = ru.c + 100 FROM ru WHERE r.a = ru.c AND 1 = 1",
                "",
            ),
            ("SELECT a, b FROM r", "1,101 | 2,102"),
            ("UPDATE r SET b = 5 FROM ru WHERE r.a = ru.c AND 1 = 2", ""),
            ("SELECT a, b FROM r", "1,101 | 2,102"),
            ("UPDATE r SET a = 1 FROM ru WHERE {E} OR 1", ""),
            ("SELECT a, b FROM r", "1,101 | 1,102"),
            // SQLite changes no row here and gives no error: `Compute::holds` computes each
            // operand of the `OR`, an error where SQLite gives none (a known difference).
            ("UPDATE r SET a = 1 FROM ru WHERE r.a = 1 OR {E}", OVERFLOW),
        ],
    );
}

// Ticket #231: SQLite computes a term with `changes()` with the rows, not before them, so a
// term with no column after it is computed first. After the `INSERT`, `changes()` is 2.
#[test]
fn where_term_with_changes_is_computed_with_the_rows() {
    let mut db = Database::new();
    let overflow = format!("SELECT a FROM r WHERE changes() = 0 AND {E}");
    super::super::testing::check_database(
        &mut db,
        &[
            ("CREATE TABLE r(a INTEGER, b INTEGER, c INTEGER)", ""),
            ("INSERT INTO r VALUES(1, 10, 100),(2, 20, 200)", ""),
            (&overflow, OVERFLOW),
            ("SELECT a FROM r WHERE changes() = 2 AND a = 1", "1"),
        ],
    );
}
