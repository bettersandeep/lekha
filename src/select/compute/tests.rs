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
            // SQLite gives `2` and the three rows. In a `WHERE` it computes the right operand
            // only when the result depends on it. Both are computed here.
            ("SELECT a FROM t WHERE a <> 1 AND {R}", OVERFLOW),
            ("SELECT a FROM t WHERE a = 1 OR {R}", OVERFLOW),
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
            // SQLite gives 0 for each row: its parser drops the name with the operand.
            (
                "SELECT a, 0 AND nosuch FROM t",
                "error: no such column: nosuch",
            ),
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
            // SQLite gives `5` and `1`: it reads no index there. This engine does not know
            // which columns SQLite reads with an index, so it gives an error.
            ("SELECT v FROM p WHERE v IN (5, {E})", OVERFLOW),
            ("SELECT a FROM t WHERE a IN (1, {R})", OVERFLOW),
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
