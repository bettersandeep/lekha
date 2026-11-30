//! Tests of `abs`. Each expected value is the answer of SQLite 3.46.1 for the same statement,
//! except where a comment says that SQLite gives a value and this engine an error.
//! Measurements: `docs/sqlite-measurements.md`, section `abs`.

use super::super::testing::check;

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
        // SQLite gives 1 for the next two and 0 for the third one: it does not compute the
        // `abs` there. Here each argument, each element and each left operand is computed.
        (
            "SELECT COALESCE(1, abs(-9223372036854775807 - 1))",
            "error: integer overflow",
        ),
        (
            "SELECT 1 IN (1, abs(-9223372036854775807 - 1))",
            "error: integer overflow",
        ),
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
