use super::value::{Num, finite, order};
use super::*;

// Two findings of the review of ticket #79. This test reads no table, so it fails and
// does not hang when `count` takes a number above the largest limit.
#[test]
fn count_of_row_combinations_has_no_number_above_the_largest_limit() {
    let mut limits = Limits {
        combination_limit: Some(u64::MAX),
        ..Limits::default()
    };
    // A number that does not fit 64 bits is above the largest limit.
    assert!(limits.count(None).is_err());
    assert_eq!(limits.combinations, 0);
    assert!(limits.count(Some(u64::MAX - 1)).is_ok());
    // The count after the addition does not fit: 2 more are above the limit, 1 is not.
    let error = limits.count(Some(2)).unwrap_err().to_string();
    assert_eq!(
        error,
        "too many row combinations: this SELECT reads 2, the statements before it read \
         18446744073709551614, and the limit is 18446744073709551615"
    );
    assert!(limits.count(Some(1)).is_ok());
    assert_eq!(limits.combinations, u64::MAX);
    assert!(limits.count(Some(1)).is_err());
    // A SELECT that reads no row combination is never above a limit.
    assert!(limits.count(Some(0)).is_ok());
    limits.combination_limit = Some(5);
    assert!(limits.count(Some(0)).is_ok());
    // With no limit, the count stops at the largest number.
    let mut limits = Limits::default();
    assert!(limits.count(None).is_ok());
    assert!(limits.count(Some(7)).is_ok());
    assert_eq!(limits.combinations, u64::MAX);
}

fn run(sql: &str) -> Vec<Value> {
    select(sql).unwrap_or_else(|error| panic!("{sql}: {error}"))
}

fn ints(values: &[i64]) -> Vec<Value> {
    values.iter().map(|v| Value::Integer(*v)).collect()
}

/// Holds the claim of `order`: each pair of finite real numbers has an order, and
/// `order` gives the numeric one. `finite` lets no other real number become a value.
#[test]
fn order_of_finite_reals_is_the_numeric_order() {
    let reals = [
        f64::MIN,
        -9_223_372_036_854_775_808.0,
        -1.5,
        -f64::MIN_POSITIVE,
        -f64::from_bits(1),
        -0.0,
        0.0,
        f64::from_bits(1),
        f64::MIN_POSITIVE,
        0.5,
        1.0,
        9_007_199_254_740_992.0,
        9_223_372_036_854_775_808.0,
        f64::MAX,
    ];
    for a in reals {
        assert!(finite(a).is_ok(), "{a}");
        for b in reals {
            assert_eq!(
                Some(order(Num::Real(a), Num::Real(b))),
                a.partial_cmp(&b),
                "{a} and {b}"
            );
        }
    }
    for real in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(finite(real).is_err(), "{real}");
    }
}

#[test]
fn precedence_and_left_associativity() {
    assert_eq!(run("SELECT 2 + 3 * 4, (2 + 3) * 4"), ints(&[14, 20]));
    assert_eq!(run("SELECT 10 - 4 - 3, 10 - (4 - 3)"), ints(&[3, 9]));
    assert_eq!(run("SELECT 100 / 5 / 2, 100 / (5 / 2)"), ints(&[10, 50]));
    assert_eq!(run("SELECT 7 - 2 * 3 % 4, 20 % 7 * 2"), ints(&[5, 12]));
    assert_eq!(run("SELECT - 2 * 3, 2 * - 3, - 2 + 3"), ints(&[-6, -6, 1]));
}

#[test]
fn unary_chains() {
    assert_eq!(
        run("SELECT - - + 5, + + 5, - + - - 5, -(-(5)), 3 - - 2, 3 - -2, +(-0)"),
        ints(&[5, 5, -5, 5, 5, 5, 0])
    );
}

#[test]
fn division_and_modulo_signs() {
    assert_eq!(
        run("SELECT 7 / 2, -7 / 2, 7 / -2, -7 / -2"),
        ints(&[3, -3, -3, 3])
    );
    assert_eq!(
        run("SELECT 7 % 3, -7 % 3, 7 % -3, -7 % -3"),
        ints(&[1, -1, 1, -1])
    );
}

#[test]
fn zero_division_and_null() {
    assert_eq!(
        run("SELECT 1 / 0, 1 % 0, 0 / 0, 1 / 0 + 1, 2 * (3 % 0), 4 - 1 / 0, - (1 / 0), 0 / 5"),
        [
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Integer(0),
        ]
    );
    assert_eq!(
        run("SELECT (1 / 0) / 0, 1 / 0 % 0"),
        [Value::Null, Value::Null]
    );
}

#[test]
fn null_literal_and_arithmetic() {
    assert_eq!(
        run(
            "SELECT NULL, null, Null, - NULL, + NULL, - - nULL, (NULL), NULL + 1, 1 - NULL, \
             NULL * 0, NULL / 0, 0 % NULL, NULL % NULL, 2 * (3 + NULL), NULL AS a, NULL b"
        ),
        [const { Value::Null }; 16]
    );
    for sql in [
        "SELECT NULL NULL",
        "SELECT 1 NULL",
        "SELECT 1 AS NULL",
        "SELECT NULL(1)",
        "SELECT NULL 1",
        // SQLite gives NULL. The overflow is a real number there.
        "SELECT NULL + (9223372036854775807 + 1)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn coalesce_returns_the_first_value_that_is_not_null() {
    assert_eq!(
        run(
            "SELECT COALESCE(NULL, 2), COALESCE(1, 2), COALESCE(0, 1), COALESCE(NULL, NULL, 3), \
             COALESCE(1 / 0, 7 % 0, - 9, 4), COALESCE(NULL, COALESCE(NULL, 5), 6)"
        ),
        ints(&[2, 1, 0, 3, -9, 5])
    );
    assert_eq!(
        run("SELECT COALESCE(NULL, NULL), COALESCE(NULL, 1 / 0, - NULL), 1 + COALESCE(NULL, NULL)"),
        [Value::Null, Value::Null, Value::Null]
    );
    assert_eq!(
        run("SELECT - COALESCE(NULL, 5) * 2, COALESCE(1, 2) + NULLIF(3, 4) x"),
        ints(&[-10, 4])
    );
}

#[test]
fn nullif_compares_its_two_arguments() {
    assert_eq!(
        run(
            "SELECT NULLIF(1, 2), NULLIF(1, NULL), NULLIF(0, NULL), NULLIF(0, 1 / 0), \
             NULLIF(-1, 1), NULLIF(COALESCE(NULL, 2), 3)"
        ),
        ints(&[1, 1, 0, 0, -1, 2])
    );
    assert_eq!(
        run(
            "SELECT NULLIF(1, 1), NULLIF(NULL, 1), NULLIF(NULL, NULL), NULLIF(1 / 0, 1 / 0), \
             NULLIF(2, 1 + 1), NULLIF(-0, 0), 3 + NULLIF(4, 4), NULLIF(COALESCE(NULL, 2), 2)"
        ),
        [const { Value::Null }; 8]
    );
}

#[test]
fn function_names_ignore_case_and_white_space() {
    assert_eq!(
        run(
            "SELECT coalesce(NULL, 1), CoAlEsCe (NULL, 2), COALESCE\t\r\n  (\nNULL ,3 ), \
             nullif(4, 5), NuLlIf (5, 6), NULLIF\n(\t6 , 7\n)"
        ),
        ints(&[1, 2, 3, 4, 5, 6])
    );
    // The two names are not keywords, so each one can be an alias.
    assert_eq!(run("SELECT 1 coalesce, 2 AS nullif"), ints(&[1, 2]));
    for sql in [
        "SELECT coalesce",
        "SELECT nullif",
        "SELECT 1 coalesce(2, 3)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn wrong_argument_count_is_an_error() {
    for sql in [
        "SELECT COALESCE()",
        "SELECT COALESCE(1)",
        "SELECT COALESCE(NULL)",
        "SELECT NULLIF()",
        "SELECT NULLIF(1)",
        "SELECT NULLIF(1, 2, 3)",
        "SELECT NULLIF(NULL, NULL, NULL)",
        "SELECT COALESCE(1, NULLIF(1))",
        "SELECT 1, COALESCE(2)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT nullif(1)").unwrap_err().to_string(),
        "wrong number of arguments to function nullif"
    );
}

#[test]
fn error_in_an_argument_is_an_error() {
    // Ticket #199: as in SQLite, no argument after the first one that is not NULL is computed.
    assert_eq!(
        run("SELECT COALESCE(1, 9223372036854775807 + 1)"),
        ints(&[1])
    );
    for sql in [
        // SQLite 3.46.1 gives 1 for the first one, and an error for the second one.
        // `ifnull` is not a function here.
        "SELECT COALESCE(1, ifnull(1, 2))",
        "SELECT COALESCE(1, 2, COALESCE(3))",
        "SELECT COALESCE(1, x)",
        "SELECT COALESCE(1, 'a')",
        "SELECT COALESCE(9223372036854775807 + 1, 1)",
        "SELECT NULLIF(1, 9223372036854775807 + 1)",
        "SELECT NULLIF(NULL, - (-9223372036854775807 - 1))",
        "SELECT NULLIF(1, 1 +)",
        "SELECT COALESCE(1, 2,)",
        "SELECT COALESCE(, 1, 2)",
        "SELECT COALESCE(1 2)",
        "SELECT COALESCE(1, 2",
        "SELECT COALESCE(1, 2))",
        "SELECT COALESCE(1 AS a, 2)",
        "SELECT COALESCE(*)",
        "SELECT COALESCE((1, 2), 3)",
        // SQLite gives 1 for the next two.
        "SELECT COALESCE(DISTINCT 1, 2)",
        "SELECT COALESCE(ALL 1, 2)",
        "SELECT COALESCE(1, 2) FILTER (WHERE 1)",
        "SELECT COALESCE(1, 2) OVER ()",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn each_other_function_is_an_error() {
    for sql in [
        "SELECT ifnull(NULL, 2)",
        "SELECT max(1, 2)",
        "SELECT iif(1, 2, 3)",
        "SELECT coalesce2(1, 2)",
        "SELECT nullifx(1, 2)",
        "SELECT null_if(1, 2)",
        "SELECT COALESCE(NULL, ifnull(NULL, 2))",
        "SELECT main.coalesce(1, 2)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT ifnull (1, 2)").unwrap_err().to_string(),
        "unsupported syntax at Word(\"ifnull\")"
    );
}

#[test]
fn count_of_the_one_row() {
    assert_eq!(
        run(
            "SELECT COUNT(*), count ( * ), COUNT(1), COUNT(0), COUNT(ALL 5), COUNT(DISTINCT 5), \
             COUNT(- 1), COUNT(ALL(2)), COUNT(DISTINCT(3))"
        ),
        ints(&[1; 9])
    );
    assert_eq!(
        run(
            "SELECT COUNT(NULL), COUNT(ALL NULL), COUNT(DISTINCT NULL), COUNT(1 / 0), \
             COUNT(NULLIF(2, 2)), COUNT(1 + NULL)"
        ),
        ints(&[0; 6])
    );
    for sql in [
        // SQLite gives 1 for the next two.
        "SELECT COUNT()",
        "SELECT COUNT(ALL)",
        "SELECT COUNT(DISTINCT)",
        "SELECT COUNT(DISTINCT *)",
        "SELECT COUNT(ALL *)",
        "SELECT COUNT(1, 2)",
        "SELECT COUNT(DISTINCT 1, 2)",
        "SELECT COUNT(*, 1)",
        "SELECT COUNT(1, *)",
        "SELECT COUNT(**)",
        "SELECT COUNT((*))",
        "SELECT COUNT(DISTINCT ALL 1)",
        "SELECT COUNT(ALL DISTINCT 1)",
        "SELECT COUNT(*",
        "SELECT COUNT(1 AS a)",
        // SQLite gives 1. The overflow is a real number there.
        "SELECT COUNT(9223372036854775807 + 1)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn min_max_and_sum_of_one_value() {
    assert_eq!(
        run(
            "SELECT MIN(3), MAX(4), SUM(5), min(ALL 6), Max ( DISTINCT 7 ), sUm(DISTINCT - 8), \
             SUM(ALL(0)), MIN(2 * 3), MAX(-9223372036854775807 - 1), SUM(9223372036854775807)"
        ),
        ints(&[3, 4, 5, 6, 7, -8, 0, 6, i64::MIN, i64::MAX])
    );
    assert_eq!(
        run(
            "SELECT MIN(NULL), MAX(NULL), SUM(NULL), SUM(ALL NULL), MIN(DISTINCT NULL), \
             MAX(1 / 0), SUM(NULLIF(3, 3))"
        ),
        [const { Value::Null }; 7]
    );
    for sql in [
        "SELECT SUM()",
        "SELECT MIN()",
        "SELECT MAX()",
        "SELECT SUM(*)",
        "SELECT MIN(*)",
        "SELECT MAX(*)",
        "SELECT SUM(1, 2)",
        "SELECT SUM(DISTINCT)",
        "SELECT SUM(DISTINCT DISTINCT 1)",
        "SELECT MAX(1",
        "SELECT SUM(9223372036854775807 + 1)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT Sum()").unwrap_err().to_string(),
        "unsupported syntax at RightParen"
    );
    assert_eq!(
        select("SELECT Sum(1, 2)").unwrap_err().to_string(),
        "wrong number of arguments to function Sum"
    );
}

#[test]
fn aggregate_in_a_larger_expression() {
    assert_eq!(
        run(
            "SELECT - COUNT(*) * 2 + MAX(3), - MIN(- 3), (COUNT(*)), COUNT(*) * COUNT(*), \
             COALESCE(COUNT(NULL), 5), COALESCE(SUM(NULL), 5), COALESCE(NULL, MAX(4)), \
             NULLIF(MAX(3), 4), SUM(COALESCE(NULL, 6)), MIN(COALESCE(NULL, - 7))"
        ),
        ints(&[1, 3, 1, 1, 0, 5, 4, 3, 6, -7])
    );
    assert_eq!(
        run(
            "SELECT 1 + SUM(NULL), MIN(4) / COUNT(NULL), MAX(7) % COUNT(NULL), \
             NULLIF(COUNT(*), 1), NULLIF(SUM(1), SUM(1)), MAX(NULLIF(3, 3))"
        ),
        [const { Value::Null }; 6]
    );
    // Aggregates and plain expressions in one list, with ALL, DISTINCT and aliases.
    assert_eq!(
        run("SELECT COUNT(*), 5, MAX(2) + 1, NULL, COALESCE(NULL, 3)"),
        [
            Value::Integer(1),
            Value::Integer(5),
            Value::Integer(3),
            Value::Null,
            Value::Integer(3),
        ]
    );
    assert_eq!(
        run("SELECT DISTINCT COUNT(*) AS c, MAX(1) m, 2 count, 3 AS max"),
        ints(&[1, 1, 2, 3])
    );
    assert_eq!(run("SELECT ALL MAX(1), 4 min, 5 AS sum"), ints(&[1, 4, 5]));
    for sql in [
        // SQLite gives a real number.
        "SELECT SUM(9223372036854775807) + 1",
        "SELECT COUNT(*) COUNT(*)",
        "SELECT 1 count(*)",
        "SELECT count",
        "SELECT COUNT *",
        // SQLite gives 1 for the next three.
        "SELECT COUNT(*) OVER ()",
        "SELECT COUNT(*) FILTER (WHERE 1)",
        "SELECT SUM(1 ORDER BY 1)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn aggregate_inside_an_aggregate_is_an_error() {
    for sql in [
        "SELECT COUNT(COUNT(*))",
        "SELECT MAX(MIN(1))",
        "SELECT SUM(1 + COUNT(*))",
        "SELECT MIN(- SUM(2))",
        "SELECT SUM((COUNT(1)))",
        "SELECT COUNT(DISTINCT COUNT(*))",
        "SELECT COUNT(COALESCE(NULL, MAX(1)))",
        "SELECT COUNT(NULLIF(COUNT(*), 1))",
        "SELECT COALESCE(1, COUNT(COUNT(*)))",
        "SELECT MIN(1) + MAX(SUM(2))",
        "SELECT 1, MAX(MAX(1))",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT MAX(Count(*))").unwrap_err().to_string(),
        "misuse of aggregate function Count"
    );
    // An aggregate after the end of an aggregate is not inside it.
    assert_eq!(
        run(
            "SELECT MAX(1) + MAX(2), COALESCE(SUM(NULL), MIN(4)), COUNT(COALESCE(NULL, 2)) + COUNT(*)"
        ),
        ints(&[3, 4, 2])
    );
}

#[test]
fn other_aggregates_and_scalar_min_max_are_errors() {
    for sql in [
        // SQLite gives a value for each of these.
        "SELECT MIN(1, 2)",
        "SELECT MAX(1, 2)",
        "SELECT MAX(1, 2, 3)",
        "SELECT MIN(1, NULL)",
        "SELECT MIN(DISTINCT 1, 2)",
        "SELECT MAX(COUNT(*), 0)",
        "SELECT MAX(MAX(1), 2)",
        "SELECT MAX(MAX(1, 2))",
        "SELECT TOTAL(1)",
        "SELECT GROUP_CONCAT(1)",
        "SELECT COUNT(*) + TOTAL(1)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT max(1, 2)").unwrap_err().to_string(),
        "the function max with more than one argument is not supported"
    );
    assert_eq!(
        select("SELECT 1 + TOTAL (1)").unwrap_err().to_string(),
        "unsupported syntax at Word(\"TOTAL\")"
    );
}

fn reals(values: &[f64]) -> Vec<Value> {
    values.iter().map(|v| Value::Real(*v)).collect()
}

/// Runs a statement of one column and returns the SQL type of the value with its text.
/// A test compares it with `typeof(x)` and `CAST(x AS TEXT)` of SQLite.
fn typed(sql: &str) -> String {
    match &run(sql)[..] {
        [Value::Null] => "null".to_string(),
        [Value::Integer(i)] => format!("integer {i}"),
        [Value::Real(r)] => format!("real {}", crate::real_text(*r).unwrap()),
        row => panic!("{sql}: {row:?}"),
    }
}

// The expected values of the tests from here to `real_values_that_stay_errors` are the
// answers of SQLite 3.46.1. For a real value, the type is from `typeof(...)` and the text
// is from `CAST(... AS TEXT)` of the same expression.
#[test]
fn cast_to_real_gives_a_real_value() {
    for (expr, want) in [
        ("CAST(1 AS REAL)", "real 1.0"),
        ("CAST ( - 5 AS REAL )", "real -5.0"),
        ("cast(0 as real)", "real 0.0"),
        ("CAST(NULL AS REAL)", "null"),
        ("CAST(1 / 0 AS REAL)", "null"),
        ("CAST(CAST(5 AS REAL) AS REAL)", "real 5.0"),
        ("CAST(2 * 3 + 1 AS REAL)", "real 7.0"),
        ("CAST(COUNT(*) AS REAL)", "real 1.0"),
        ("CAST(1 < 2 AS REAL)", "real 1.0"),
        (
            "CAST(9223372036854775807 AS REAL)",
            "real 9.22337203685478e+18",
        ),
        (
            "CAST(-9223372036854775807 - 1 AS REAL)",
            "real -9.22337203685478e+18",
        ),
        // A CAST to INTEGER truncates toward zero and stops at the limits of an integer.
        ("CAST(CAST(1 AS REAL) AS INTEGER)", "integer 1"),
        ("CAST(CAST(7 AS REAL) / 2 AS INTEGER)", "integer 3"),
        ("CAST(- CAST(7 AS REAL) / 2 AS INTEGER)", "integer -3"),
        ("CAST(CAST(1 AS REAL) / 2 AS INTEGER)", "integer 0"),
        ("CAST(- CAST(1 AS REAL) / 2 AS INTEGER)", "integer 0"),
        ("CAST(0 * - CAST(1 AS REAL) AS INTEGER)", "integer 0"),
        (
            "CAST(CAST(9223372036854775807 AS REAL) AS INTEGER)",
            "integer 9223372036854775807",
        ),
        (
            "CAST(CAST(9223372036854775807 AS REAL) * 4 AS INTEGER)",
            "integer 9223372036854775807",
        ),
        (
            "CAST(- CAST(9223372036854775807 AS REAL) * 4 AS INTEGER)",
            "integer -9223372036854775808",
        ),
        (
            "CAST(CAST(-9223372036854775807 - 1 AS REAL) AS INTEGER)",
            "integer -9223372036854775808",
        ),
        (
            "CAST(CAST(9007199254740993 AS REAL) AS INTEGER)",
            "integer 9007199254740992",
        ),
        ("CAST(CAST(NULL AS REAL) AS INTEGER)", "null"),
    ] {
        assert_eq!(typed(&format!("SELECT {expr}")), want, "{expr}");
    }
    // Three records of `random/expr/slt_good_0.test`. Their SQL is at the lines 368, 525
    // and 712, and the expected values are those of the file.
    assert_eq!(
        run(
            "SELECT ALL 25 * + COUNT ( * ) + - 0 - + - 6 + + - ( + + CASE + CAST ( + + 38 AS \
             REAL ) WHEN 3 THEN NULL WHEN + 42 THEN NULL WHEN - 80 THEN NULL ELSE 14 END ) \
             AS col1, - 31 AS col0"
        ),
        ints(&[17, -31])
    );
    assert_eq!(
        run("SELECT - MAX ( + - CAST ( NULL AS REAL ) )"),
        [Value::Null]
    );
    assert_eq!(
        run(
            "SELECT ALL COALESCE ( + CASE + COUNT ( * ) WHEN - 85 + - AVG ( 23 ) + CASE - \
             COUNT ( * ) WHEN + - 67 THEN - 10 + - + 52 WHEN + - 11 THEN - + SUM ( ALL - 46 ) \
             / - - 81 WHEN - 39 + COUNT ( * ) THEN NULL ELSE NULL END / + 46 THEN MAX ( \
             DISTINCT - 41 ) WHEN 10 THEN 14 ELSE NULL END, - ( 73 ) ) + - COUNT ( * ) AS col1"
        ),
        ints(&[-74])
    );
}

#[test]
fn avg_gives_a_real_value() {
    for (expr, want) in [
        ("AVG(1)", "real 1.0"),
        ("avg ( ALL 3 )", "real 3.0"),
        ("AVG(DISTINCT - 4)", "real -4.0"),
        ("AVG(NULL)", "null"),
        ("AVG(ALL NULL)", "null"),
        ("AVG(DISTINCT NULL)", "null"),
        ("AVG(1 / 0)", "null"),
        ("AVG(CAST(2 AS REAL))", "real 2.0"),
        ("AVG(CAST(7 AS REAL) / 2)", "real 3.5"),
        ("AVG(0 * - CAST(1 AS REAL))", "real 0.0"),
        ("- AVG(2) + COUNT(*)", "real -1.0"),
        ("COALESCE(AVG(NULL), 5)", "integer 5"),
        ("CAST(AVG(7) AS INTEGER)", "integer 7"),
    ] {
        assert_eq!(typed(&format!("SELECT {expr}")), want, "{expr}");
    }
    assert_eq!(
        run("SELECT AVG(1) AS a, AVG(2) b, 3 avg"),
        [Value::Real(1.0), Value::Real(2.0), Value::Integer(3)]
    );
    // The rules for an aggregate inside an aggregate are those of SUM.
    for (sql, name) in [
        ("SELECT AVG(AVG(1))", "AVG"),
        ("SELECT SUM(AVG(1))", "AVG"),
        ("SELECT AVG(COUNT(*))", "COUNT"),
        ("SELECT MAX(avg(1))", "avg"),
        ("SELECT AVG(1 + CAST(MIN(1) AS REAL))", "MIN"),
        ("SELECT COUNT(CASE WHEN 1 THEN AVG(1) END)", "AVG"),
    ] {
        assert_eq!(
            select(sql).unwrap_err().to_string(),
            format!("misuse of aggregate function {name}")
        );
    }
    assert_eq!(
        run("SELECT AVG(1) + AVG(2), SUM(1) + AVG(2)"),
        reals(&[3.0, 3.0])
    );
    for sql in [
        "SELECT AVG()",
        "SELECT AVG(*)",
        "SELECT AVG(1, 2)",
        "SELECT AVG(DISTINCT)",
        "SELECT AVG(DISTINCT 1, 2)",
        "SELECT AVG(ALL DISTINCT 1)",
        "SELECT AVG(1",
        "SELECT AVG",
        "SELECT AVG(9223372036854775807 + 1)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT avg(1, 2)").unwrap_err().to_string(),
        "wrong number of arguments to function avg"
    );
    // The height of an AVG is the height of its argument plus 1, as for each function.
    let (g, h) = (sum_of(999), sum_of(1000));
    assert_eq!(run(&format!("SELECT AVG({g})")), reals(&[999.0]));
    assert_eq!(
        select(&format!("SELECT AVG({h})")).unwrap_err().to_string(),
        TOO_HIGH
    );
    assert_eq!(
        select(&format!("SELECT CAST({h} AS REAL)"))
            .unwrap_err()
            .to_string(),
        TOO_HIGH
    );
}

#[test]
fn arithmetic_with_a_real_operand_is_real() {
    for (expr, want) in [
        ("CAST(1 AS REAL) + 1", "real 2.0"),
        ("1 - CAST(3 AS REAL)", "real -2.0"),
        ("2 * CAST(3 AS REAL)", "real 6.0"),
        ("CAST(7 AS REAL) / 2", "real 3.5"),
        ("7 / CAST(2 AS REAL)", "real 3.5"),
        ("- CAST(7 AS REAL) / 2", "real -3.5"),
        ("- (CAST(7 AS REAL) / 2)", "real -3.5"),
        ("+ CAST(1 AS REAL)", "real 1.0"),
        ("- CAST(0 AS REAL)", "real 0.0"),
        ("0 * - CAST(1 AS REAL)", "real 0.0"),
        ("CAST(1 AS REAL) / 3", "real 0.333333333333333"),
        ("CAST(1 AS REAL) / 10 + CAST(2 AS REAL) / 10", "real 0.3"),
        ("CAST(1 AS REAL) + NULL", "null"),
        ("NULL * CAST(1 AS REAL)", "null"),
        // An integer limit is not a limit for a real operand.
        (
            "CAST(9223372036854775807 AS REAL) + 1",
            "real 9.22337203685478e+18",
        ),
        (
            "9223372036854775807 + CAST(1 AS REAL)",
            "real 9.22337203685478e+18",
        ),
        (
            "CAST(4611686018427387904 AS REAL) * 2",
            "real 9.22337203685478e+18",
        ),
        (
            "- CAST(-9223372036854775807 - 1 AS REAL)",
            "real 9.22337203685478e+18",
        ),
        (
            "CAST(-9223372036854775807 - 1 AS REAL) / - 1",
            "real 9.22337203685478e+18",
        ),
    ] {
        assert_eq!(typed(&format!("SELECT {expr}")), want, "{expr}");
    }
}

#[test]
fn real_division_by_zero_and_modulo() {
    // A real number divided by zero is NULL.
    for expr in [
        "CAST(1 AS REAL) / 0",
        "CAST(1 AS REAL) / CAST(0 AS REAL)",
        "1 / CAST(0 AS REAL)",
        "CAST(0 AS REAL) / 0",
        "CAST(0 AS REAL) / CAST(0 AS REAL)",
        "- CAST(1 AS REAL) / 0",
        "CAST(1 AS REAL) / (0 * - CAST(1 AS REAL))",
        // `%` with a right operand that is 0 after the cast to INTEGER is NULL.
        "CAST(7 AS REAL) % 0",
        "7 % CAST(0 AS REAL)",
        "CAST(7 AS REAL) % CAST(0 AS REAL)",
        "7 % (CAST(1 AS REAL) / 2)",
        "CAST(7 AS REAL) % (CAST(1 AS REAL) / 2)",
        "CAST(0 AS REAL) % 0",
        "7 % (- CAST(1 AS REAL) / 2)",
        "CAST(7 AS REAL) % NULL",
    ] {
        assert_eq!(typed(&format!("SELECT {expr}")), "null", "{expr}");
    }
    // `%` casts both operands to INTEGER, and the result is real.
    for (expr, want) in [
        ("CAST(7 AS REAL) % 2", "real 1.0"),
        ("7 % CAST(2 AS REAL)", "real 1.0"),
        ("CAST(7 AS REAL) % CAST(2 AS REAL)", "real 1.0"),
        ("- CAST(7 AS REAL) % 2", "real -1.0"),
        ("CAST(7 AS REAL) % - 2", "real 1.0"),
        ("(CAST(15 AS REAL) / 2) % 2", "real 1.0"),
        ("7 % (CAST(5 AS REAL) / 2)", "real 1.0"),
        ("CAST(7 AS REAL) % - 1", "real 0.0"),
        ("CAST(-9223372036854775807 - 1 AS REAL) % - 1", "real 0.0"),
        ("(CAST(9223372036854775807 AS REAL) * 4) % 10", "real 7.0"),
        ("7 % (CAST(9223372036854775807 AS REAL) * 4)", "real 7.0"),
        (
            "(- CAST(9223372036854775807 AS REAL) * 4) % 10",
            "real -8.0",
        ),
        ("CAST(0 AS REAL) % 5", "real 0.0"),
        ("(0 * - CAST(1 AS REAL)) % 5", "real 0.0"),
        ("- 1 % CAST(5 AS REAL)", "real -1.0"),
    ] {
        assert_eq!(typed(&format!("SELECT {expr}")), want, "{expr}");
    }
}

#[test]
fn comparison_with_a_real_operand() {
    assert_eq!(
        run(
            "SELECT CAST(1 AS REAL) = 1, 1 = CAST(1 AS REAL), CAST(1 AS REAL) <> 1, \
             CAST(7 AS REAL) / 2 > 3, CAST(7 AS REAL) / 2 < 4, 3 < CAST(7 AS REAL) / 2, \
             4 <= CAST(7 AS REAL) / 2, CAST(7 AS REAL) / 2 >= CAST(7 AS REAL) / 2, \
             CAST(1 AS REAL) = NULL, NULL < CAST(1 AS REAL)"
        ),
        vals(&[
            Some(1),
            Some(1),
            Some(0),
            Some(1),
            Some(1),
            Some(1),
            Some(0),
            Some(1),
            None,
            None,
        ])
    );
    // An integer and a real number compare by their exact numbers.
    assert_eq!(
        run(
            "SELECT CAST(9223372036854775807 AS REAL) = 9223372036854775807, \
             CAST(9223372036854775807 AS REAL) > 9223372036854775807, \
             9223372036854775807 < CAST(9223372036854775807 AS REAL), \
             CAST(9007199254740993 AS REAL) = 9007199254740993, \
             CAST(9007199254740993 AS REAL) < 9007199254740993, \
             CAST(9007199254740993 AS REAL) = 9007199254740992, \
             CAST(-9223372036854775807 - 1 AS REAL) = -9223372036854775807 - 1, \
             CAST(-9223372036854775807 AS REAL) < -9223372036854775807, \
             - CAST(7 AS REAL) / 2 < - 3, - CAST(7 AS REAL) / 2 > - 4, \
             - 3 > - CAST(7 AS REAL) / 2, \
             CAST(9223372036854775807 AS REAL) * 4 > 9223372036854775807, \
             - CAST(9223372036854775807 AS REAL) * 4 < -9223372036854775807 - 1"
        ),
        ints(&[0, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1])
    );
    // The negative zero is equal to 0.
    assert_eq!(
        run(
            "SELECT 0 * - CAST(1 AS REAL) = 0, 0 * - CAST(1 AS REAL) = CAST(0 AS REAL), \
             0 * - CAST(1 AS REAL) < 0"
        ),
        ints(&[1, 1, 0])
    );
}

#[test]
fn boolean_operators_and_case_with_real_values() {
    assert_eq!(
        run(
            "SELECT NOT CAST(0 AS REAL), NOT CAST(1 AS REAL) / 2, NOT CAST(1 AS REAL), \
             CAST(1 AS REAL) / 2 AND 1, CAST(0 AS REAL) AND 1, CAST(0 AS REAL) AND NULL, \
             NULL AND CAST(0 AS REAL), CAST(1 AS REAL) / 2 AND NULL, CAST(0 AS REAL) OR 0, \
             CAST(1 AS REAL) / 2 OR 0, CAST(0 AS REAL) OR NULL, NULL OR CAST(1 AS REAL) / 2, \
             NOT 0 * - CAST(1 AS REAL), CAST(1 AS REAL) IS NULL, CAST(1 AS REAL) IS NOT NULL, \
             CAST(NULL AS REAL) IS NULL"
        ),
        vals(&[
            Some(1),
            Some(0),
            Some(0),
            Some(1),
            Some(0),
            Some(0),
            Some(0),
            None,
            Some(0),
            Some(1),
            None,
            Some(1),
            Some(1),
            Some(0),
            Some(1),
            Some(1),
        ])
    );
    for (expr, want) in [
        ("CASE WHEN CAST(0 AS REAL) THEN 1 ELSE 2 END", "integer 2"),
        (
            "CASE WHEN CAST(1 AS REAL) / 2 THEN 1 ELSE 2 END",
            "integer 1",
        ),
        (
            "CASE WHEN 0 * - CAST(1 AS REAL) THEN 1 ELSE 2 END",
            "integer 2",
        ),
        ("CASE CAST(1 AS REAL) WHEN 1 THEN 5 ELSE 6 END", "integer 5"),
        ("CASE 1 WHEN CAST(1 AS REAL) THEN 5 ELSE 6 END", "integer 5"),
        (
            "CASE CAST(7 AS REAL) / 2 WHEN 3 THEN 5 WHEN CAST(7 AS REAL) / 2 THEN 7 ELSE 6 END",
            "integer 7",
        ),
        ("CASE WHEN 1 THEN CAST(1 AS REAL) ELSE 2 END", "real 1.0"),
        ("CASE WHEN 0 THEN CAST(1 AS REAL) ELSE 2 END", "integer 2"),
        ("CASE WHEN 1 THEN CAST(7 AS REAL) / 2 END", "real 3.5"),
        ("NOT CAST(0 AS REAL)", "integer 1"),
        ("CAST(1 AS REAL) AND 1", "integer 1"),
        ("CAST(1 AS REAL) = 1", "integer 1"),
    ] {
        assert_eq!(typed(&format!("SELECT {expr}")), want, "{expr}");
    }
}

#[test]
fn functions_with_real_values() {
    for (expr, want) in [
        ("COALESCE(NULL, CAST(1 AS REAL))", "real 1.0"),
        ("COALESCE(CAST(1 AS REAL), 2)", "real 1.0"),
        ("COALESCE(2, CAST(1 AS REAL))", "integer 2"),
        (
            "COALESCE(CAST(NULL AS REAL), CAST(7 AS REAL) / 2)",
            "real 3.5",
        ),
        ("NULLIF(CAST(1 AS REAL), 1)", "null"),
        ("NULLIF(1, CAST(1 AS REAL))", "null"),
        ("NULLIF(CAST(1 AS REAL), 2)", "real 1.0"),
        ("NULLIF(1, CAST(2 AS REAL))", "integer 1"),
        ("NULLIF(CAST(7 AS REAL) / 2, 3)", "real 3.5"),
        ("NULLIF(CAST(7 AS REAL) / 2, CAST(7 AS REAL) / 2)", "null"),
        ("NULLIF(CAST(1 AS REAL), NULL)", "real 1.0"),
        ("NULLIF(0 * - CAST(1 AS REAL), 0)", "null"),
        ("COUNT(CAST(1 AS REAL))", "integer 1"),
        ("COUNT(CAST(NULL AS REAL))", "integer 0"),
        ("COUNT(DISTINCT CAST(0 AS REAL))", "integer 1"),
        ("MIN(CAST(1 AS REAL))", "real 1.0"),
        ("MAX(CAST(1 AS REAL))", "real 1.0"),
        ("SUM(CAST(1 AS REAL))", "real 1.0"),
        ("MIN(CAST(7 AS REAL) / 2)", "real 3.5"),
        ("MAX(ALL - CAST(7 AS REAL) / 2)", "real -3.5"),
        ("SUM(DISTINCT CAST(7 AS REAL) / 2)", "real 3.5"),
        ("SUM(CAST(NULL AS REAL))", "null"),
        ("MIN(CAST(NULL AS REAL))", "null"),
        ("SUM(1)", "integer 1"),
        ("SUM(0 * - CAST(1 AS REAL))", "real 0.0"),
        ("MIN(0 * - CAST(1 AS REAL))", "real 0.0"),
    ] {
        assert_eq!(typed(&format!("SELECT {expr}")), want, "{expr}");
    }
}

#[test]
fn real_values_that_stay_errors() {
    let big = "CAST(9223372036854775807 AS REAL)";
    // SQLite 3.46.1 gives `2.74306203439684e+303` for the product of 16 and `Inf` for the
    // product of 17. A result that is not a finite number is an error here.
    let product = |count: usize| vec![big; count].join(" * ");
    assert_eq!(
        typed(&format!("SELECT {}", product(16))),
        "real 2.74306203439684e+303"
    );
    for sql in [
        format!("SELECT {}", product(17)),
        format!("SELECT - {}", product(17)),
        format!("SELECT {} + {}", product(16), product(17)),
        format!("SELECT CAST({} AS INTEGER)", product(17)),
    ] {
        assert_eq!(
            select(&sql).unwrap_err().to_string(),
            "the result is not a finite number"
        );
    }
    // Ticket #199: as in SQLite, `COALESCE` does not compute its second argument here.
    assert_eq!(
        run(&format!("SELECT COALESCE(1, {})", product(17))),
        ints(&[1])
    );
    // A result that is too small for a real number is zero, and that is finite.
    assert_eq!(
        typed(&format!("SELECT 1 / ({}) / {big} / {big}", product(16))),
        "real 0.0"
    );
    for sql in [
        // Integer overflow stays an error. SQLite gives a real number.
        "SELECT 9223372036854775807 + 1",
        "SELECT CAST(9223372036854775807 + 1 AS REAL)",
        "SELECT AVG(4611686018427387904 * 2)",
        "SELECT CAST(1 AS REAL) + (9223372036854775807 + 1)",
        "SELECT - (-9223372036854775807 - 1) + CAST(1 AS REAL)",
        // A real literal of another form than `<digits>.<digits>` stays an error. SQLite
        // gives a value.
        "SELECT 1.5e3",
        "SELECT .5",
        "SELECT 1e5",
        "SELECT 1.",
        "SELECT CAST(1.5e3 AS REAL)",
        "SELECT AVG(.5)",
        "SELECT 1. + CAST(1 AS REAL)",
        // SQLite gives a real number for the next four type names.
        "SELECT CAST(1 AS FLOAT)",
        "SELECT CAST(1 AS DOUBLE)",
        "SELECT CAST(1 AS REAL(5))",
        "SELECT CAST(1 AS REALS)",
        // SQLite gives an error too.
        "SELECT 1 AS real(2)",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    // `REAL` is not a keyword of SQLite, so it can be an alias.
    assert_eq!(run("SELECT 1 real, 2 AS REAL"), ints(&[1, 2]));
}

// The expected values of the four `cast_` tests are the answers of SQLite 3.46.1.
#[test]
fn cast_to_integer_returns_the_argument() {
    assert_eq!(
        run(
            "SELECT CAST(1 AS INTEGER), CAST(- 5 AS INTEGER), CAST(2 * 3 + 1 AS INTEGER), \
             CAST((7) AS INTEGER), CAST(9223372036854775807 AS INTEGER), \
             CAST(-9223372036854775807 - 1 AS INTEGER), CAST(0 AS INTEGER)"
        ),
        ints(&[1, -5, 7, 7, i64::MAX, i64::MIN, 0])
    );
    assert_eq!(
        run("SELECT CAST(NULL AS INTEGER), CAST(1 / 0 AS INTEGER), 1 + CAST(NULL AS INTEGER)"),
        [const { Value::Null }; 3]
    );
    // Two records of `random/expr/slt_good_0.test`.
    assert_eq!(
        run("SELECT 20 / - - 96 + CAST ( 90 AS INTEGER ) AS col2"),
        ints(&[90])
    );
    assert_eq!(
        run("SELECT - MAX ( ALL + CAST ( NULL AS INTEGER ) )"),
        [Value::Null]
    );
}

#[test]
fn cast_ignores_case_and_white_space() {
    assert_eq!(
        run("SELECT cast(1 as integer), CaSt (2 aS InTeGeR), CAST\t\r\n (\n3 AS INTEGER )"),
        ints(&[1, 2, 3])
    );
    assert_eq!(
        run("SELECT CAST(1 AS INTEGER) AS x, CAST(2 AS INTEGER) y, CAST(3 AS INTEGER)z"),
        ints(&[1, 2, 3])
    );
}

#[test]
fn cast_with_each_other_expression() {
    assert_eq!(
        run(
            "SELECT CAST(COUNT(*) AS INTEGER), CAST(MAX(DISTINCT 4) AS INTEGER), \
             CAST(COALESCE(NULL, 2) AS INTEGER), CAST(NULLIF(3, 4) AS INTEGER), \
             CAST(MIN(1) + SUM(2) AS INTEGER), CAST(COUNT(NULL) AS INTEGER)"
        ),
        ints(&[1, 4, 2, 3, 3, 0])
    );
    assert_eq!(
        run(
            "SELECT COUNT(CAST(NULL AS INTEGER)), SUM(CAST(5 AS INTEGER)), \
             COALESCE(CAST(NULL AS INTEGER), 7), - CAST(3 AS INTEGER) * 2, \
             (CAST(4 AS INTEGER)), CAST(CAST(6 AS INTEGER) AS INTEGER), \
             CAST(- CAST(8 AS INTEGER) AS INTEGER), MIN(ALL CAST(9 AS INTEGER)), \
             NULLIF(CAST(1 AS INTEGER), 2), CAST(MAX(1) AS INTEGER) + CAST(MAX(2) AS INTEGER)"
        ),
        ints(&[0, 5, 7, -6, 4, 6, -8, 9, 1, 3])
    );
    assert_eq!(
        run(
            "SELECT CAST(SUM(NULL) AS INTEGER), CAST(NULLIF(3, 3) AS INTEGER), \
             NULLIF(CAST(1 AS INTEGER), 1), MAX(CAST(NULL AS INTEGER))"
        ),
        [const { Value::Null }; 4]
    );
    // A CAST does not hide an aggregate that is inside an aggregate.
    for sql in [
        "SELECT MAX(CAST(COUNT(*) AS INTEGER))",
        "SELECT CAST(MAX(COUNT(*)) AS INTEGER)",
    ] {
        assert_eq!(
            select(sql).unwrap_err().to_string(),
            "misuse of aggregate function COUNT"
        );
    }
    // Each CAST is one level of nesting.
    let casts = |depth: usize| {
        let (open, close) = ("CAST(".repeat(depth), " AS INTEGER)".repeat(depth));
        format!("SELECT {open}7{close}")
    };
    assert_eq!(run(&casts(MAX_DEPTH - 1)), ints(&[7]));
    assert!(select(&casts(MAX_DEPTH)).is_err());
}

#[test]
fn cast_errors() {
    for sql in [
        // SQLite gives a value for each one up to `CAST(1 AS)`.
        "SELECT CAST(1 AS INT)",
        "SELECT CAST(1 AS SIGNED)",
        "SELECT CAST(1 AS BIGINT)",
        "SELECT CAST(1 AS TEXT)",
        "SELECT CAST(1 AS NUMERIC)",
        "SELECT CAST(1 AS BLOB)",
        "SELECT CAST(NULL AS TEXT)",
        "SELECT CAST(1 AS INTEGERS)",
        "SELECT CAST(1 AS INTEGER(10))",
        "SELECT CAST(1 AS INTEGER INTEGER)",
        "SELECT CAST(1 AS UNSIGNED INTEGER)",
        "SELECT CAST(1 AS \"INTEGER\")",
        // The overflow is a real number there, and the cast gives 9223372036854775807.
        "SELECT CAST(9223372036854775807 + 1 AS INTEGER)",
        "SELECT CAST(1 AS)",
        "SELECT CAST(1 INTEGER)",
        "SELECT CAST(1)",
        "SELECT CAST()",
        "SELECT CAST(AS INTEGER)",
        "SELECT CAST(1 AS INTEGER 2)",
        "SELECT CAST(1 AS INTEGER, 2)",
        "SELECT CAST(1, 2 AS INTEGER)",
        "SELECT CAST(1 AS INTEGER",
        "SELECT CAST(1 AS x AS INTEGER)",
        "SELECT CAST(1 x AS INTEGER)",
        "SELECT CAST(1 AS INTEGER AS INTEGER)",
        "SELECT CAST(1 AS INTEGER) 2",
        "SELECT CAST(1 AS INTEGER))",
        "SELECT CAST 1 AS INTEGER",
        "SELECT CAST",
        "SELECT CAST(ALL 1 AS INTEGER)",
        "SELECT CAST(DISTINCT 1 AS INTEGER)",
        "SELECT CAST(* AS INTEGER)",
        "SELECT COUNT(CAST(* AS INTEGER))",
        "SELECT CAST(1 AS INTEGER) OVER ()",
        "SELECT CAST(ifnull(1, 2) AS INTEGER)",
        "SELECT 1 CAST(2 AS INTEGER)",
        // SQLite gives 1.
        "SELECT 1 AS CAST",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT CAST(1 AS text)").unwrap_err().to_string(),
        "CAST to text is not supported"
    );
    assert_eq!(
        select("SELECT CAST(1 AS)").unwrap_err().to_string(),
        "unsupported syntax at RightParen"
    );
}

/// Turns `None` into NULL and a number into an integer.
fn vals(values: &[Option<i64>]) -> Vec<Value> {
    values
        .iter()
        .map(|v| v.map_or(Value::Null, Value::Integer))
        .collect()
}

// The expected values of the tests from here to `other_operators_are_errors` are the
// answers of SQLite 3.46.1 for the same statements.
#[test]
fn comparison_gives_one_zero_or_null() {
    assert_eq!(
        run("SELECT 1 = 1, 1 == 2, 1 <> 2, 1 != 1, 1 < 2, 2 <= 2, 1 > 2, 2 >= 3"),
        ints(&[1, 0, 1, 0, 1, 1, 0, 0])
    );
    assert_eq!(
        run("SELECT 1=2, 2==2, 2<>2, 1!=2, 2<1, 3<=2, 2>1, 3>=3, 1<-2, 1=+1, -1<0, -1=-1"),
        ints(&[0, 1, 0, 1, 0, 0, 1, 1, 0, 1, 1, 1])
    );
    assert_eq!(
        run(
            "SELECT NULL = 1, 1 == NULL, NULL <> NULL, 1 != NULL, NULL < 1, 1 <= NULL, \
             NULL > 1, NULL >= NULL, 1 / 0 = 1 / 0"
        ),
        [const { Value::Null }; 9]
    );
    assert_eq!(
        run("SELECT -9223372036854775807 - 1 < 9223372036854775807, \
             9223372036854775807 > -9223372036854775807 - 1"),
        ints(&[1, 1])
    );
}

#[test]
fn not_and_or_follow_three_valued_logic() {
    assert_eq!(
        run("SELECT NOT 0, NOT 1, NOT 5, NOT - 3, NOT NULL, NOT NOT 7, not not null"),
        vals(&[Some(1), Some(0), Some(0), Some(0), None, Some(1), None])
    );
    assert_eq!(
        run(
            "SELECT 0 AND 0, 0 AND 1, 1 AND 0, 1 AND 1, 2 AND - 3, NULL AND 0, 0 AND NULL, \
             NULL AND 1, 1 AND NULL, NULL AND NULL"
        ),
        vals(&[
            Some(0),
            Some(0),
            Some(0),
            Some(1),
            Some(1),
            Some(0),
            Some(0),
            None,
            None,
            None,
        ])
    );
    assert_eq!(
        run(
            "SELECT 0 OR 0, 0 OR 1, 1 OR 0, 1 OR 1, 0 OR - 3, NULL OR 0, 0 OR NULL, \
             NULL OR 1, 1 OR NULL, NULL OR NULL"
        ),
        vals(&[
            Some(0),
            Some(1),
            Some(1),
            Some(1),
            Some(1),
            None,
            None,
            Some(1),
            Some(1),
            None,
        ])
    );
    assert_eq!(
        run("SELECT 1 and NOT 0, 1 Or nOt 1, NOT 0 OR NOT 0, NOT 1 AND NOT 1, 0 OR NOT NULL"),
        vals(&[Some(1), Some(1), Some(1), Some(0), None])
    );
}

#[test]
fn is_null_and_is_not_null_give_one_or_zero() {
    assert_eq!(
        run(
            "SELECT 1 IS NULL, NULL IS NULL, 1 IS NOT NULL, NULL IS NOT NULL, 1 / 0 IS NULL, \
             0 IS NULL, 0 is not null, (NULL = 1) IS NULL, NULL + 1 IS NOT NULL"
        ),
        ints(&[0, 1, 1, 0, 1, 0, 1, 1, 0])
    );
}

#[test]
fn precedence_of_comparison_and_boolean_operators() {
    // Arithmetic, then `<`, then `=`.
    assert_eq!(
        run("SELECT 1 + 2 < 4, 1 < 2 + 3, 2 * 3 = 6, 1 < 2 = 1, 1 = 2 < 3, 0 = 1 < 2, 2 = 1 + 1"),
        ints(&[1, 1, 1, 1, 1, 0, 1])
    );
    // Operators of one row group from left to right.
    assert_eq!(
        run(
            "SELECT 1 < 2 < 3, 3 > 2 > 1, 1 = 1 = 1, 2 = 2 = 2, 1 <> 2 <> 1, 3 < 2 < 1, \
             5 >= 5 <= 0"
        ),
        ints(&[1, 0, 1, 0, 0, 1, 0])
    );
    // `IS` is in the row of `=`.
    assert_eq!(
        run(
            "SELECT NULL IS NULL = 1, 1 = 2 IS NULL, NULL = 1 IS NULL, NULL IS NULL IS NULL, \
             1 IS NOT NULL IS NULL, 2 = 2 IS NOT NULL, 1 IS NOT NULL = 1, 1 IS NULL = 0, \
             1 = 1 IS NULL, NULL IS NULL <> 1"
        ),
        ints(&[1, 0, 1, 0, 0, 1, 1, 1, 0, 0])
    );
    // `NOT` is below the row of `=` and above `AND`.
    assert_eq!(
        run(
            "SELECT NOT 1 = 2, NOT 0 = 0, NOT 1 + 1, NOT 0 < 1, NOT 1 IS NULL, \
             NOT NULL IS NULL, NOT 1 IS NOT NULL"
        ),
        ints(&[1, 0, 0, 0, 1, 0, 0])
    );
    // `AND` is above `OR`.
    assert_eq!(
        run(
            "SELECT 1 OR 0 AND 0, (1 OR 0) AND 0, 0 AND 0 OR 1, 0 AND (0 OR 1), NOT 0 AND 0, \
             NOT (0 AND 0), NOT 1 OR 1, NOT (1 OR 1), 1 IS NULL AND 1, NULL IS NULL OR 0"
        ),
        ints(&[1, 0, 1, 0, 0, 1, 1, 0, 0, 1])
    );
}

#[test]
fn not_as_an_operand_takes_the_rest_of_the_expression() {
    assert_eq!(
        run(
            "SELECT - NOT 0 = 5, 1 + NOT 0 = 5, 1 + NOT 0 AND 0, 1 = NOT 0 = 1, \
             2 * NOT 0 + 3, - NOT 0, 5 - NOT 1 < 1"
        ),
        ints(&[-1, 2, 0, 1, 0, -1, 4])
    );
    assert_eq!(
        run("SELECT 1 < NOT 0, 1 < NOT 0 + 1, 2 > NOT 0 > 0, 3 - NOT 1 - 1, 3 * NOT 1 = 0"),
        ints(&[0, 0, 1, 2, 3])
    );
}

#[test]
fn comparison_result_is_an_integer_operand() {
    assert_eq!(
        run(
            "SELECT (1 < 2) + (2 < 3), (1 = 1) * 5, - (1 = 1), COALESCE(NULL = 1, 7), \
             NULLIF(1 = 1, 1), COUNT(NULL = 1), SUM(2 > 1), MAX(1 AND NULL), MIN(NOT 0), \
             CAST(1 < 2 AS INTEGER)"
        ),
        vals(&[
            Some(2),
            Some(5),
            Some(-1),
            Some(7),
            None,
            Some(0),
            Some(1),
            None,
            Some(1),
            Some(1),
        ])
    );
    assert_eq!(
        run(
            "SELECT COUNT(DISTINCT 1 IS NULL), MAX(ALL NOT 1), COALESCE(NOT NULL, 1 OR 0), \
             COUNT(*) = 1, MAX(3) > MIN(2) AND SUM(1)"
        ),
        ints(&[1, 0, 1, 1, 1])
    );
    assert_eq!(run("SELECT NOT 1 x, 1 = 1 AS y"), ints(&[0, 1]));
    // Two conditions of `random/expr/slt_good_0.test`, lines 92 and 2444.
    assert_eq!(
        run("SELECT NOT ( NOT - 79 >= NULL ), NOT NULL <> COUNT ( * )"),
        [Value::Null, Value::Null]
    );
    for sql in [
        "SELECT MAX(1 = COUNT(*))",
        "SELECT COUNT(NOT COUNT(*))",
        "SELECT SUM(1 AND MAX(1))",
        "SELECT MIN(COUNT(*) IS NULL)",
    ] {
        assert!(
            select(sql)
                .unwrap_err()
                .to_string()
                .starts_with("misuse of aggregate function"),
            "{sql}"
        );
    }
    // A `NOT` is one level of nesting.
    assert_eq!(
        run(&format!("SELECT {}1", "NOT ".repeat(MAX_DEPTH - 1))),
        ints(&[0])
    );
    assert!(select(&format!("SELECT {}1", "NOT ".repeat(MAX_DEPTH))).is_err());
    assert!(select(&format!("SELECT {}1", "NOT ".repeat(100_000))).is_err());
}

#[test]
fn other_operators_are_errors() {
    for sql in [
        // SQLite gives a value for each one up to `1 IS NULL ISNULL`.
        "SELECT ~1",
        "SELECT ~ 1",
        "SELECT 1 || 2",
        "SELECT 1 & 3",
        "SELECT 1 | 2",
        "SELECT 1 << 2",
        "SELECT 8 >> 1",
        "SELECT 1 LIKE 1",
        "SELECT 1 NOT LIKE 1",
        "SELECT 1 GLOB 1",
        "SELECT 1 ISNULL",
        "SELECT NULL ISNULL",
        "SELECT 1 NOTNULL",
        "SELECT NULL notnull",
        "SELECT 1 NOT NULL",
        "SELECT NULL NOT NULL",
        "SELECT (1) NOT NULL",
        "SELECT NOT 1 NOT NULL",
        "SELECT NOT NULL ISNULL",
        "SELECT 1 = 1 NOTNULL",
        "SELECT 1 IS 1",
        "SELECT 1 IS NOT 1",
        "SELECT NULL IS 1",
        "SELECT 1 IS (NULL)",
        "SELECT 1 IS NOT (NULL)",
        "SELECT 1 IS - NULL",
        "SELECT 1 IS DISTINCT FROM 1",
        "SELECT 1 IS NOT DISTINCT FROM 1",
        "SELECT 1 IS DISTINCT FROM NULL",
        "SELECT 1 IS NOT NOT NULL",
        // SQLite reads the next six as `1 IS (NULL + 1)` and so on.
        "SELECT 1 IS NULL + 1",
        "SELECT 1 IS NULL < 2",
        "SELECT NULL IS NOT NULL + 1",
        "SELECT 1 IS NULL * 0",
        "SELECT 1 IS NOT NULL - 1",
        "SELECT 1 IS NULL >= 0",
        "SELECT 1 IS NULL NOT NULL",
        "SELECT 1 IS NULL ISNULL",
        // SQLite gives an error for the rest.
        "SELECT 1 == = 1",
        "SELECT 1 = = 1",
        "SELECT 1 < > 2",
        "SELECT 1 ! = 2",
        "SELECT 1 < = 2",
        "SELECT 1 =< 2",
        "SELECT 1 => 2",
        "SELECT 1 >< 2",
        "SELECT 1 ! 2",
        "SELECT 1 AND",
        "SELECT NOT",
        "SELECT AND 1",
        "SELECT 1 OR OR 1",
        "SELECT 1 IS",
        "SELECT 1 IS NOT",
        "SELECT 1 NOT 1",
        "SELECT = 1",
        "SELECT 1 <",
        "SELECT 1 AS not",
        "SELECT 1 and",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT 1 IS 1").unwrap_err().to_string(),
        "IS with a right side that is not NULL is not supported"
    );
    assert_eq!(
        select("SELECT 1 IS NULL + 1").unwrap_err().to_string(),
        "IS with a right side that is not NULL is not supported"
    );
    // Ticket #199: the overflow is a real number in SQLite, and the left operand decides, so
    // the result does not need the value. SQLite gives 0 and 1.
    assert_eq!(
        run("SELECT 0 AND 9223372036854775807 + 1, 1 OR 9223372036854775807 + 1"),
        ints(&[0, 1])
    );
    // A name that is not there is an error. SQLite gives 1 for this one.
    let sql = "SELECT 1 OR ifnull(1, 2)";
    assert!(select(sql).is_err(), "no error: {sql}");
}

// The expected values of the `case_` tests are the answers of SQLite 3.46.1 for the same
// statements, except where a comment says that SQLite gives a value and this engine an error.
#[test]
fn case_without_a_base_takes_the_first_true_when() {
    assert_eq!(
        run(
            "SELECT CASE WHEN 1 THEN 2 END, CASE WHEN 0 THEN 2 END, CASE WHEN NULL THEN 2 END, \
             CASE WHEN NULL THEN 2 ELSE 3 END, CASE WHEN - 1 THEN 2 ELSE 3 END, \
             CASE WHEN 0 THEN 2 ELSE 3 END"
        ),
        vals(&[Some(2), None, None, Some(3), Some(2), Some(3)])
    );
    assert_eq!(
        run(
            "SELECT CASE WHEN 0 THEN 1 WHEN 1 THEN 2 WHEN 1 THEN 3 ELSE 4 END, \
             CASE WHEN 0 THEN 1 WHEN NULL THEN 2 ELSE 4 END, \
             CASE WHEN 0 THEN 1 WHEN NULL THEN 2 END, CASE WHEN 5 THEN NULL ELSE 4 END, \
             CASE WHEN 1 THEN 2 ELSE NULL END"
        ),
        vals(&[Some(2), Some(4), None, None, Some(2)])
    );
    assert_eq!(
        run("SELECT CASE WHEN 1 IS NULL THEN 1 ELSE 2 END, \
             CASE WHEN NULL IS NULL THEN 1 ELSE 2 END, CASE 1 IS NULL WHEN 0 THEN 3 END, \
             CASE WHEN NOT 0 THEN NOT 1 ELSE NOT NULL END"),
        ints(&[2, 1, 3, 0])
    );
}

#[test]
fn case_with_a_base_takes_the_first_equal_when() {
    assert_eq!(
        run(
            "SELECT CASE 1 WHEN 1 THEN 2 END, CASE 1 WHEN 2 THEN 3 END, \
             CASE 1 WHEN 2 THEN 3 ELSE 4 END, \
             CASE 3 WHEN 1 THEN 10 WHEN 3 THEN 30 WHEN 3 THEN 31 ELSE 40 END, \
             CASE 0 WHEN 0 THEN 7 END"
        ),
        vals(&[Some(2), None, Some(4), Some(30), Some(7)])
    );
    // A NULL base or a NULL value never matches.
    assert_eq!(
        run(
            "SELECT CASE NULL WHEN NULL THEN 1 ELSE 2 END, CASE NULL WHEN NULL THEN 1 END, \
             CASE 1 WHEN NULL THEN 1 ELSE 2 END, CASE NULL WHEN 1 THEN 1 ELSE 2 END, \
             CASE 1 WHEN NULL THEN 1 WHEN 1 THEN 5 END, \
             CASE 1 / 0 WHEN 1 / 0 THEN 1 ELSE 2 END"
        ),
        vals(&[Some(2), None, Some(2), Some(2), Some(5), Some(2)])
    );
    // The base and each value are full expressions.
    assert_eq!(
        run(
            "SELECT CASE 2 WHEN 1 = 1 THEN 5 ELSE 6 END, CASE 1 WHEN 1 = 1 THEN 5 ELSE 6 END, \
             CASE 1 + 1 WHEN 2 THEN 3 END, CASE NOT 0 WHEN 1 THEN 5 END, \
             CASE 1 = 1 WHEN 1 THEN 5 END, CASE 0 OR 1 WHEN 1 THEN 5 END"
        ),
        ints(&[6, 5, 3, 5, 5, 5])
    );
}

#[test]
fn case_with_each_other_expression() {
    assert_eq!(
        run(
            "SELECT 1 + CASE WHEN 1 THEN 2 END * 3, - CASE WHEN 1 THEN 2 END, \
             NOT CASE WHEN 1 THEN 2 END, CASE WHEN 1 THEN 2 END IS NULL, \
             CASE WHEN 0 THEN 2 END IS NULL, CASE WHEN 1 THEN 2 END = 2, \
             (CASE WHEN 1 THEN 2 END)"
        ),
        ints(&[7, -2, 0, 0, 1, 1, 2])
    );
    assert_eq!(
        run(
            "SELECT CASE WHEN 1 THEN 2 END + 1, CASE WHEN 1 THEN 2 ELSE 3 END * 4, \
             CASE WHEN 0 THEN 2 ELSE 3 + 4 END * 2, CASE WHEN 1 THEN 2 + 3 ELSE 9 END, \
             CASE WHEN 1 = 2 OR 3 < 4 THEN 1 AND 0 ELSE 9 END"
        ),
        ints(&[3, 8, 14, 5, 0])
    );
    assert_eq!(
        run(
            "SELECT 2 * CASE WHEN 1 THEN 3 END + 1, 10 - CASE 1 WHEN 1 THEN 3 END - 1, \
             1 < CASE WHEN 1 THEN 3 END, CASE WHEN 1 THEN 0 END OR 1, \
             1 AND CASE WHEN 1 THEN 0 END"
        ),
        ints(&[7, 6, 1, 1, 0])
    );
    // A CASE inside a CASE, in each part.
    assert_eq!(
        run(
            "SELECT CASE WHEN CASE WHEN 1 THEN 0 END THEN 1 ELSE CASE 2 WHEN 2 THEN 22 END END, \
             CASE CASE 1 WHEN 1 THEN 2 END WHEN CASE WHEN 1 THEN 2 END \
             THEN CASE WHEN 0 THEN 1 ELSE 8 END END"
        ),
        ints(&[22, 8])
    );
    assert_eq!(
        run("SELECT CASE WHEN COUNT(*) THEN MAX(3) ELSE MIN(4) END, \
             CASE COUNT(*) WHEN 1 THEN SUM(5) END, MAX(CASE WHEN 1 THEN 2 END), \
             COUNT(CASE WHEN 0 THEN 2 END), SUM(DISTINCT CASE 1 WHEN 1 THEN 6 END)"),
        ints(&[3, 5, 2, 0, 6])
    );
    assert_eq!(
        run(
            "SELECT COALESCE(CASE WHEN 0 THEN 1 END, 7), NULLIF(CASE WHEN 1 THEN 1 END, 1), \
             CAST(CASE WHEN 1 THEN 4 END AS INTEGER), \
             CASE WHEN COALESCE(NULL, 1) THEN NULLIF(1, 2) ELSE CAST(3 AS INTEGER) END"
        ),
        vals(&[Some(7), None, Some(4), Some(1)])
    );
    // A CASE does not hide an aggregate that is inside an aggregate.
    for sql in [
        "SELECT MAX(CASE WHEN 1 THEN COUNT(*) END)",
        "SELECT CASE WHEN MAX(COUNT(*)) THEN 1 END",
        "SELECT SUM(CASE COUNT(*) WHEN 1 THEN 2 END)",
        "SELECT MIN(CASE WHEN 0 THEN 1 ELSE COUNT(*) END)",
    ] {
        assert_eq!(
            select(sql).unwrap_err().to_string(),
            "misuse of aggregate function COUNT"
        );
    }
    // Three records of `random/expr/slt_good_0.test`, lines 93, 199 and 1576.
    assert_eq!(
        run(
            "SELECT ALL 74 * - COALESCE ( + CASE - CASE WHEN NOT ( NOT - 79 >= NULL ) THEN 48 \
             END WHEN + + COUNT ( * ) THEN 6 END, MIN ( ALL + - 30 ) * 45 * 77 ) * - 14"
        ),
        ints(&[-107692200])
    );
    assert_eq!(
        run(
            "SELECT 58 + + 78 + - COALESCE ( ( + CASE 68 WHEN - 77 - - 38 THEN NULL ELSE \
             COUNT ( * ) END ), + 81 + - COUNT ( * ) + + CAST ( NULL AS INTEGER ), \
             + + 34 * - 30 * + COUNT ( * ) ) * 15 * 38 AS col1"
        ),
        ints(&[-434])
    );
    assert_eq!(
        run("SELECT ALL CASE 64 WHEN + 89 THEN + - 61 END - - 17 AS col2"),
        [Value::Null]
    );
    // Each CASE is one level of nesting.
    let cases = |depth: usize| {
        let (open, close) = ("CASE WHEN 1 THEN ".repeat(depth), " END".repeat(depth));
        format!("SELECT {open}7{close}")
    };
    assert_eq!(run(&cases(MAX_DEPTH - 1)), ints(&[7]));
    assert!(select(&cases(MAX_DEPTH)).is_err());
    assert!(select(&cases(100_000)).is_err());
}

#[test]
fn case_keywords_ignore_case_and_white_space() {
    assert_eq!(
        run(
            "SELECT case when 1 then 2 else 3 end, CaSe 1 wHeN 1 tHeN 2 eLsE 3 EnD, \
             CASE(1)WHEN(1)THEN(2)ELSE(3)END, CASE WHEN 1 THEN 2 END AS x, \
             CASE WHEN 1 THEN 2 END y, CASE\t\r\nWHEN\n0\nTHEN\n1\nELSE\n5\nEND"
        ),
        ints(&[2, 2, 2, 2, 2, 5])
    );
}

#[test]
fn case_errors() {
    for sql in [
        // SQLite gives an error for each one up to `SELECT 1 AS when`.
        "SELECT CASE END",
        "SELECT CASE 1 END",
        "SELECT CASE ELSE 1 END",
        "SELECT CASE 1 ELSE 1 END",
        "SELECT CASE WHEN 1 END",
        "SELECT CASE WHEN 1 THEN END",
        "SELECT CASE WHEN THEN 1 END",
        "SELECT CASE WHEN 1 THEN 2",
        "SELECT CASE WHEN 1 THEN 2 ELSE 3",
        "SELECT CASE WHEN 1 THEN 2 ELSE END",
        "SELECT CASE WHEN 1 THEN 2 ELSE 3 ELSE 4 END",
        "SELECT CASE WHEN 1 THEN 2 ELSE 3 WHEN 1 THEN 2 END",
        "SELECT CASE 1 WHEN 1 END",
        "SELECT CASE 1 THEN 2 END",
        "SELECT CASE WHEN 1 THEN 2 WHEN 3 END",
        "SELECT CASE WHEN 1 THEN 2 THEN 3 END",
        "SELECT CASE WHEN 1 THEN 2, 3 END",
        "SELECT CASE 1, 2 WHEN 1 THEN 2 END",
        "SELECT CASE WHEN 1 THEN 2 END 3",
        "SELECT CASE",
        "SELECT CASE WHEN",
        "SELECT WHEN 1 THEN 2 END",
        "SELECT CASE WHEN 1 THEN 2 AS a END",
        "SELECT CASE(1, 2)",
        "SELECT 1 AS case",
        "SELECT 1 AS when",
        // SQLite 3.46.1 gives a value for the rest.
        // It accepts END as an alias. No keyword is an alias here.
        "SELECT CASE WHEN 1 THEN 2 END END",
        "SELECT 1 AS end",
        // `NOT NULL` as a postfix operator is not supported.
        "SELECT CASE WHEN 1 THEN 2 END NOT NULL",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT CASE 1 END").unwrap_err().to_string(),
        "unsupported syntax at Word(\"END\")"
    );
    assert_eq!(
        select("SELECT CASE WHEN 1 THEN 2").unwrap_err().to_string(),
        "unexpected end of the statement"
    );
}

#[test]
fn error_in_a_part_of_a_case_is_an_error() {
    // Ticket #199: SQLite 3.46.1 does not compute these parts, and neither does the engine.
    for (sql, want) in [
        (
            "SELECT CASE WHEN 1 THEN 2 ELSE 9223372036854775807 + 1 END",
            2,
        ),
        (
            "SELECT CASE WHEN 1 THEN 2 ELSE abs(-9223372036854775807 - 1) END",
            2,
        ),
        (
            "SELECT CASE WHEN 1 THEN 2 WHEN abs(-9223372036854775807 - 1) THEN 3 END",
            2,
        ),
        (
            "SELECT CASE WHEN 0 THEN abs(-9223372036854775807 - 1) ELSE 3 END",
            3,
        ),
        (
            "SELECT CASE 1 WHEN 1 THEN 2 WHEN abs(-9223372036854775807 - 1) THEN 3 END",
            2,
        ),
        (
            "SELECT CASE WHEN 1 THEN 2 WHEN 1 THEN 4611686018427387904 * 2 END",
            2,
        ),
    ] {
        assert_eq!(run(sql), ints(&[want]), "{sql}");
    }
    for sql in [
        // SQLite 3.46.1 gives a value for each one up to the `iif` lines.
        // It does not compute the part with the error. The parser stops at `IS 1` here.
        "SELECT CASE WHEN 0 THEN 1 IS 1 ELSE 3 END",
        // `iif` is a function of SQLite and is not supported here.
        "SELECT iif(1, 2, 3)",
        "SELECT CASE WHEN 1 THEN iif(1, 2, 3) END",
        "SELECT CASE WHEN 1 THEN 2 ELSE iif(1, 2, 3) END",
        "SELECT CASE iif(1, 2, 3) WHEN 2 THEN 1 END",
        // SQLite gives an error for the rest.
        "SELECT CASE NULL WHEN abs(-9223372036854775807 - 1) THEN 3 ELSE 4 END",
        "SELECT CASE WHEN 1 THEN 2 ELSE nosuch(1) END",
        "SELECT CASE WHEN 1 THEN 2 ELSE x END",
        "SELECT CASE 9223372036854775808 WHEN 1 THEN 2 END",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn select_list_keywords_and_aliases() {
    assert_eq!(run("select all 1 AS a, 2 b ,3"), ints(&[1, 2, 3]));
    assert_eq!(run("SeLeCt DiStInCt 1 aS col0, 1 _x9"), ints(&[1, 1]));
    assert_eq!(run("\tSELECT\n1\r\n"), ints(&[1]));
    assert_eq!(run("SELECT(1)x,2"), ints(&[1, 2]));
}

#[test]
fn i64_limits() {
    assert_eq!(
        run("SELECT 9223372036854775807, -9223372036854775807 - 1"),
        ints(&[i64::MAX, i64::MIN])
    );
    assert_eq!(run("SELECT (-9223372036854775807 - 1) % -1"), ints(&[0]));
}

#[test]
fn overflow_is_an_error() {
    for sql in [
        "SELECT 9223372036854775807 + 1",
        "SELECT -9223372036854775807 - 2",
        "SELECT 4611686018427387904 * 2",
        "SELECT (-9223372036854775807 - 1) / -1",
        "SELECT - (-9223372036854775807 - 1)",
        "SELECT 9223372036854775808",
        "SELECT -9223372036854775808",
        "SELECT 1, 9223372036854775807 + 1",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn unsupported_input_is_an_error() {
    for sql in [
        "",
        "SELECT",
        "SELECT ,",
        "SELECT 1,",
        "SELECT 1 2",
        "SELECT 1 a b",
        "SELECT 1 AS",
        "SELECT 1 AS from",
        "SELECT 1 AS 2",
        "SELECT (1",
        "SELECT 1)",
        "SELECT ()",
        "SELECT (1, 2)",
        "SELECT 1 +",
        "SELECT * 2",
        "SELECT 2 * / 2",
        "SELECT ALL DISTINCT 1",
        "SELECT DISTINCT ALL 1",
        "SELECT 1 FROM t",
        "SELECT 1 FROM",
        "SELECT * FROM t",
        "SELECT 1 WHERE 1",
        "SELECT 1 UNION SELECT 2",
        "SELECT 1 ORDER BY x",
        "SELECT 1 LIMIT '1'",
        "SELECT 1; SELECT 2",
        "SELECT 1;",
        "SELECT 'a'",
        "SELECT 1.5e3",
        "SELECT 1e5",
        "SELECT 0x10",
        "SELECT a",
        "SELECT ifnull(1, 2)",
        "SELECT 5 ISNULL",
        "SELECT 5 notnull",
        "SELECT ~1",
        "SELECT 1 -- 2",
        "SELECT 1 --2",
        "SELECT 4 /* x */ / 2",
        "VALUES (1)",
        "CREATE TABLE t(a)",
        "INSERT INTO t VALUES(1)",
        "1",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn deep_nesting_is_an_error() {
    let nested = |depth: usize| format!("SELECT {}1{}", "(".repeat(depth), ")".repeat(depth));
    assert_eq!(run(&nested(MAX_DEPTH - 1)), ints(&[1]));
    assert!(select(&nested(MAX_DEPTH)).is_err());
    assert!(select(&nested(100_000)).is_err());
    assert_eq!(
        run(&format!("SELECT {}1", "- ".repeat(MAX_DEPTH - 1))),
        ints(&[-1])
    );
    assert!(select(&format!("SELECT {}1", "- ".repeat(100_000))).is_err());
    let calls = |depth: usize| {
        let (open, close) = ("COALESCE(NULL, ".repeat(depth), ")".repeat(depth));
        format!("SELECT {open}7{close}")
    };
    assert_eq!(run(&calls(MAX_DEPTH - 1)), ints(&[7]));
    assert!(select(&calls(MAX_DEPTH)).is_err());
}

/// A sum of `terms` terms. Its height in SQLite's expression tree is `terms`.
fn sum_of(terms: usize) -> String {
    vec!["1"; terms].join(" + ")
}

const TOO_HIGH: &str = "Expression tree is too large (maximum depth 1000)";

#[test]
fn column_limit() {
    let columns = |count: usize| format!("SELECT {}", vec!["1"; count].join(", "));
    assert_eq!(run(&columns(MAX_COLUMNS)), ints(&[1; MAX_COLUMNS]));
    assert_eq!(
        select(&columns(MAX_COLUMNS + 1)).unwrap_err().to_string(),
        "too many columns in result set"
    );
    assert_eq!(MAX_COLUMNS, 2000);
}

#[test]
fn function_argument_limit() {
    let call = |count: usize| format!("SELECT COALESCE(NULL{})", ", 7".repeat(count - 1));
    assert_eq!(run(&call(MAX_FUNCTION_ARGS)), ints(&[7]));
    assert_eq!(
        select(&call(MAX_FUNCTION_ARGS + 1))
            .unwrap_err()
            .to_string(),
        "too many arguments on function COALESCE"
    );
    assert_eq!(MAX_FUNCTION_ARGS, 1000);
}

#[test]
fn height_limit_of_the_ticket() {
    assert_eq!(run(&format!("SELECT {}", sum_of(1000))), ints(&[1000]));
    assert_eq!(
        select(&format!("SELECT {}", sum_of(1001)))
            .unwrap_err()
            .to_string(),
        TOO_HIGH
    );
    assert_eq!(
        run(&format!("SELECT COALESCE(NULL, {})", sum_of(999))),
        ints(&[999])
    );
    assert_eq!(
        select(&format!("SELECT COALESCE(NULL, {})", sum_of(1000)))
            .unwrap_err()
            .to_string(),
        TOO_HIGH
    );
    // SQLite accepts 999 unary minus signs before a literal, and 1000 are an error there.
    // The engine's own nesting limit stops both.
    for count in [999, 1000] {
        assert_eq!(
            select(&format!("SELECT {}1", "- ".repeat(count)))
                .unwrap_err()
                .to_string(),
            "the expression is nested too deep"
        );
    }
    // Each chain of binary operators is a loop in the parser, and each one has a height.
    for op in ["*", "=", "<", "AND", "OR"] {
        let chain = |terms: usize| format!("SELECT {}", vec!["1"; terms].join(&format!(" {op} ")));
        assert!(select(&chain(1000)).is_ok(), "{op}");
        assert_eq!(select(&chain(1001)).unwrap_err().to_string(), TOO_HIGH);
    }
    let is_null = |count: usize| format!("SELECT 1{}", " IS NULL".repeat(count));
    assert_eq!(run(&is_null(999)), ints(&[0]));
    assert_eq!(select(&is_null(1000)).unwrap_err().to_string(), TOO_HIGH);
}

// The section `Shape` has the answers of SQLite 3.46.1 for these statements.
// There the deep operand is a chain of `~`, which this engine does not support.
#[test]
fn height_of_each_expression() {
    // Height 999 and height 1000.
    let (g, h) = (sum_of(999), sum_of(1000));
    for (sql, expected) in [
        (format!("SELECT ({h})"), Some(1000)),
        (format!("SELECT - ({g})"), Some(-999)),
        (format!("SELECT + ({g})"), Some(999)),
        (format!("SELECT NOT {g}"), Some(0)),
        (format!("SELECT NULL + {g}"), None),
        (format!("SELECT COUNT(*) + {g}"), Some(1000)),
        (format!("SELECT (0) + {g}"), Some(999)),
        (format!("SELECT {g} = 1"), Some(0)),
        (format!("SELECT {g} IS NULL"), Some(0)),
        (format!("SELECT {g} IS NOT NULL"), Some(1)),
        (format!("SELECT {g} AND 1"), Some(1)),
        (format!("SELECT {g} OR 1"), Some(1)),
        (format!("SELECT CAST({g} AS INTEGER)"), Some(999)),
        (format!("SELECT CASE WHEN {g} THEN 1 END"), Some(1)),
        (format!("SELECT CASE {g} WHEN 999 THEN 7 END"), Some(7)),
        (format!("SELECT CASE WHEN 1 THEN {g} END"), Some(999)),
        (format!("SELECT COALESCE(NULL, {g})"), Some(999)),
        (format!("SELECT NULLIF(1, {g})"), Some(1)),
        (format!("SELECT COUNT({g})"), Some(1)),
        (format!("SELECT COUNT(DISTINCT {g})"), Some(1)),
        (format!("SELECT SUM({g})"), Some(999)),
        // An AND with the integer literal 0 is the literal 0, with height 1.
        (format!("SELECT {h} AND 0"), Some(0)),
        (format!("SELECT 0 AND {h}"), Some(0)),
        (format!("SELECT {h} AND 00"), Some(0)),
        (format!("SELECT {h} AND (0)"), Some(0)),
        (format!("SELECT {h} AND ((0))"), Some(0)),
        (format!("SELECT {h} AND (1 AND 0)"), Some(0)),
        (format!("SELECT ({h} AND 0) AND {h}"), Some(0)),
        (format!("SELECT - ({h} AND 0)"), Some(0)),
        (format!("SELECT NULL AND 0 AND {h}"), Some(0)),
    ] {
        assert_eq!(run(&sql), vals(&[expected]), "{sql}");
    }
    for sql in [
        format!("SELECT - ({h})"),
        format!("SELECT + ({h})"),
        format!("SELECT NOT {h}"),
        format!("SELECT - 1 + {g}"),
        format!("SELECT COUNT(1) + {g}"),
        format!("SELECT CAST(1 AS INTEGER) + {g}"),
        format!("SELECT {h} = 1"),
        format!("SELECT 1 = {h}"),
        format!("SELECT {h} < 1"),
        format!("SELECT {h} <> 1"),
        format!("SELECT {h} IS NULL"),
        format!("SELECT {h} IS NOT NULL"),
        format!("SELECT {h} AND 1"),
        format!("SELECT 1 AND {h}"),
        format!("SELECT {h} AND NULL"),
        format!("SELECT {h} AND - 0"),
        format!("SELECT {h} AND + 0"),
        format!("SELECT {h} OR 1"),
        format!("SELECT {h} OR 0"),
        format!("SELECT 1 OR {h}"),
        format!("SELECT CAST({h} AS INTEGER)"),
        format!("SELECT - CAST({g} AS INTEGER)"),
        format!("SELECT CASE WHEN {h} THEN 1 END"),
        format!("SELECT CASE WHEN 1 THEN {h} END"),
        format!("SELECT CASE WHEN 0 THEN 1 ELSE {h} END"),
        format!("SELECT CASE {h} WHEN 1 THEN 1 END"),
        format!("SELECT CASE 1 WHEN {h} THEN 1 END"),
        format!("SELECT CASE WHEN 0 THEN 1 WHEN 1 THEN {h} END"),
        format!("SELECT COALESCE(NULL, {h})"),
        format!("SELECT COALESCE({h}, 1)"),
        format!("SELECT NULLIF({h}, 1)"),
        format!("SELECT COUNT({h})"),
        format!("SELECT COUNT(DISTINCT {h})"),
        format!("SELECT MIN({h})"),
        format!("SELECT MAX({h})"),
        format!("SELECT SUM({h})"),
        format!("SELECT 1, {h} + 1"),
    ] {
        assert_eq!(select(&sql).unwrap_err().to_string(), TOO_HIGH, "{sql}");
    }
}

// The expected values of the tests from here to `height_of_between_and_in` are the answers
// of SQLite 3.46.1 for the same statements, measured for ticket #69.
#[test]
fn between_is_a_pair_of_comparisons() {
    assert_eq!(
        run(
            "SELECT 1 BETWEEN 0 AND 2, 0 BETWEEN 0 AND 2, 2 BETWEEN 0 AND 2, \
             3 BETWEEN 0 AND 2, - 1 BETWEEN 0 AND 2, 1 NOT BETWEEN 0 AND 2, \
             3 NOT BETWEEN 0 AND 2, - 1 NOT BETWEEN 0 AND 2"
        ),
        ints(&[1, 1, 1, 0, 0, 0, 1, 1])
    );
    // `y` is larger than `z`.
    assert_eq!(
        run(
            "SELECT 1 BETWEEN 2 AND 0, 1 NOT BETWEEN 2 AND 0, 2 BETWEEN 2 AND 0, \
             0 BETWEEN 2 AND 0, 2 NOT BETWEEN 2 AND 0, 2 BETWEEN 2 AND 2"
        ),
        ints(&[0, 1, 0, 0, 1, 1])
    );
    assert_eq!(
        run(
            "SELECT NULL BETWEEN 0 AND 2, 1 BETWEEN NULL AND 2, 1 BETWEEN 0 AND NULL, \
             1 BETWEEN 2 AND NULL, 1 BETWEEN NULL AND 0, 3 BETWEEN NULL AND 2, \
             - 1 BETWEEN 0 AND NULL, 1 BETWEEN NULL AND NULL, NULL BETWEEN NULL AND NULL, \
             NULL BETWEEN 2 AND 0, NULL BETWEEN NULL AND 0, NULL BETWEEN 0 AND NULL"
        ),
        vals(&[
            None,
            None,
            None,
            Some(0),
            Some(0),
            Some(0),
            Some(0),
            None,
            None,
            None,
            None,
            None
        ])
    );
    assert_eq!(
        run(
            "SELECT NULL NOT BETWEEN 0 AND 2, 1 NOT BETWEEN NULL AND 2, \
             1 NOT BETWEEN 0 AND NULL, 1 NOT BETWEEN 2 AND NULL, 1 NOT BETWEEN NULL AND 0, \
             3 NOT BETWEEN NULL AND 2, - 1 NOT BETWEEN 0 AND NULL, \
             1 NOT BETWEEN NULL AND NULL, NULL NOT BETWEEN NULL AND NULL, \
             NULL NOT BETWEEN 2 AND 0, NULL NOT BETWEEN NULL AND 0, \
             NULL NOT BETWEEN 0 AND NULL"
        ),
        vals(&[
            None,
            None,
            None,
            Some(1),
            Some(1),
            Some(1),
            Some(1),
            None,
            None,
            None,
            None,
            None
        ])
    );
}

#[test]
fn in_follows_the_matrix_of_section_8() {
    assert_eq!(
        run(
            "SELECT 1 IN (1), 1 IN (2), 1 IN (2, 1), 1 IN (2, 3), NULL IN (1), \
             NULL IN (1, 2), NULL IN (NULL), 1 IN (NULL), 1 IN (NULL, 1), 1 IN (1, NULL), \
             1 IN (2, NULL), NULL IN (NULL, 1), 1 IN (NULL, 2, 3), 1 IN (1, 1)"
        ),
        vals(&[
            Some(1),
            Some(0),
            Some(1),
            Some(0),
            None,
            None,
            None,
            None,
            Some(1),
            Some(1),
            None,
            None,
            None,
            Some(1)
        ])
    );
    assert_eq!(
        run(
            "SELECT 1 NOT IN (1), 1 NOT IN (2), 1 NOT IN (2, 1), 1 NOT IN (2, 3), \
             NULL NOT IN (1), NULL NOT IN (1, 2), NULL NOT IN (NULL), 1 NOT IN (NULL), \
             1 NOT IN (NULL, 1), 1 NOT IN (1, NULL), 1 NOT IN (2, NULL), \
             NULL NOT IN (NULL, 1), 1 NOT IN (NULL, 2, 3), 1 NOT IN (1, 1)"
        ),
        vals(&[
            Some(0),
            Some(1),
            Some(0),
            Some(1),
            None,
            None,
            None,
            None,
            Some(0),
            Some(0),
            None,
            None,
            None,
            Some(0)
        ])
    );
    // An empty list.
    assert_eq!(
        run("SELECT 1 IN (), 1 NOT IN (), NULL IN (), NULL NOT IN (), 1 / 0 IN ( )"),
        ints(&[0, 1, 0, 1, 0])
    );
    // An element is each expression.
    assert_eq!(
        run(
            "SELECT 1 IN (0) OR 1, 1 IN (1) AND 2, 2 IN (1 + 1, 5), 1 IN ((1)), \
             1 IN (1 IN (1)), 3 IN (1, 2, 1 + 2), 1 IN (2 = 2), 0 IN (1 AND 0), \
             1 IN (NOT 0), 1 IN (0 OR 1), 2 IN (CASE WHEN 1 THEN 2 END)"
        ),
        ints(&[1; 11])
    );
    // A list of 2001 elements works in SQLite 3.46.1.
    assert_eq!(
        run(&format!(
            "SELECT 1 IN ({}1), 1 NOT IN ({}2)",
            "0,".repeat(2000),
            "0,".repeat(2000)
        )),
        ints(&[1, 1])
    );
}

#[test]
fn between_and_in_bind_as_the_row_of_equal() {
    assert_eq!(
        run(
            "SELECT NOT 5 IN (1), NOT 5 BETWEEN 1 AND 1, NOT 5 NOT IN (1), \
             NOT 5 NOT BETWEEN 1 AND 1, NOT 1 IN (1), NOT 1 BETWEEN 0 AND 2, \
             NOT NULL IN (1), NOT NULL BETWEEN 0 AND 2, NOT NOT 5 IN (1)"
        ),
        vals(&[
            Some(1),
            Some(1),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
            None,
            None,
            Some(0)
        ])
    );
    // The `AND` of a `BETWEEN` is not the logical `AND`.
    assert_eq!(
        run("SELECT 1 BETWEEN 0 AND 2 AND 0, 3 BETWEEN 0 AND 5 AND 1, \
             1 BETWEEN 0 AND 2 AND 5, 1 BETWEEN 1 AND 1 AND 1, 0 AND 1 BETWEEN 0 AND 2, \
             3 BETWEEN 0 AND 5 AND 4 BETWEEN 0 AND 3, 1 BETWEEN 0 AND 2 OR 0, \
             0 OR 3 BETWEEN 0 AND 2"),
        ints(&[0, 1, 1, 1, 0, 0, 1, 0])
    );
    assert_eq!(
        run(
            "SELECT 2 = 2 BETWEEN 1 AND 1, 1 BETWEEN 0 AND 2 = 1, 0 BETWEEN 0 AND 2 < 1, \
             5 BETWEEN 0 AND 2 + 3, 3 < 2 BETWEEN 0 AND 0, 1 BETWEEN 2 = 2 AND 2, \
             1 BETWEEN 1 BETWEEN 0 AND 2 AND 3, 1 BETWEEN NOT 0 AND 2, \
             1 BETWEEN 0 AND NOT 0 = 5, 1 BETWEEN 0 AND NOT 0 = 0"
        ),
        ints(&[1, 1, 1, 1, 1, 1, 1, 1, 1, 0])
    );
    assert_eq!(
        run(
            "SELECT 1 BETWEEN 0 AND 2 BETWEEN 1 AND 1, 5 BETWEEN 0 AND 2 BETWEEN 0 AND 0, \
             1 BETWEEN 0 AND 2 IN (1), 1 BETWEEN 0 AND 2 IS NULL, 1 BETWEEN 0 AND 2 <> 1, \
             2 * 3 BETWEEN 5 AND 3 + 4, 1 BETWEEN 0 < 1 AND 2 > 1, \
             1 BETWEEN 1 IN (1) AND 1"
        ),
        ints(&[1, 1, 1, 0, 0, 1, 1, 1])
    );
    assert_eq!(
        run(
            "SELECT 1 IN (1) IN (1), 2 IN (2) = 1, 1 = 2 IN (0), 1 < 2 IN (1), \
             2 + 1 IN (3), 2 IN (2) BETWEEN 1 AND 1, 1 IN (1) IS NULL, \
             NULL IS NULL IN (1), 1 IS NULL BETWEEN 0 AND 0, - 1 IN (- 1), \
             - 1 BETWEEN - 2 AND 0, 1 + NOT 0 IN (5), 1 NOT IN (2) NOT IN (0), \
             1 NOT BETWEEN 0 AND 2 NOT BETWEEN 0 AND 0"
        ),
        ints(&[1, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 2, 1, 0])
    );
    assert_eq!(
        run("SELECT 1 IS NULL IN (0), 1 IS NOT NULL BETWEEN 1 AND 1, 1 IS NULL NOT IN (0)"),
        ints(&[1, 1, 0])
    );
    // The example of `site/index.html`.
    assert_eq!(
        run("SELECT 5 BETWEEN 1 AND 10, 3 IN (1, 2, 3), 4 NOT IN (1, NULL)"),
        vals(&[Some(1), Some(1), None])
    );
    // The keywords ignore the case, and an alias can follow.
    assert_eq!(
        run(
            "SELECT 1 between 0 and 2, 1 in (1), 1 Not In (2), 1 nOt BeTwEeN 0 aNd 2, \
             1 IN(1), 1 BETWEEN(0)AND(2)"
        ),
        ints(&[1, 1, 1, 0, 1, 1])
    );
    assert_eq!(
        run("SELECT 1 IN (1) AS a, 1 BETWEEN 0 AND 2 b, 1 NOT IN (1) c"),
        ints(&[1, 1, 0])
    );
    assert_eq!(
        run(
            "SELECT CASE WHEN 1 IN (1) THEN 5 ELSE 6 END, CASE 1 IN (1) WHEN 1 THEN 5 END, \
             CASE WHEN 1 BETWEEN 2 AND 3 THEN 5 ELSE 6 END, COALESCE(NULL IN (1), 7), \
             NULLIF(1 BETWEEN 0 AND 2, 1)"
        ),
        vals(&[Some(5), Some(5), Some(6), Some(7), None])
    );
}

#[test]
fn between_and_in_compare_real_values_by_exact_value() {
    let max = "9223372036854775807";
    let odd = "9007199254740993";
    assert_eq!(
        run(&format!(
            "SELECT CAST(1 AS REAL) BETWEEN 1 AND 1, \
             1 BETWEEN CAST(1 AS REAL) AND CAST(1 AS REAL), \
             CAST({max} AS REAL) BETWEEN {max} AND {max}, \
             {max} BETWEEN 0 AND CAST({max} AS REAL), \
             CAST({max} AS REAL) BETWEEN 0 AND {max}, \
             CAST(7 AS REAL) / 2 BETWEEN 3 AND 4, 3 BETWEEN CAST(7 AS REAL) / 2 AND 4, \
             4 BETWEEN 3 AND CAST(7 AS REAL) / 2, \
             CAST({odd} AS REAL) BETWEEN {odd} AND {odd}, \
             {odd} NOT BETWEEN 0 AND CAST({odd} AS REAL)"
        )),
        ints(&[1, 1, 0, 1, 0, 1, 0, 0, 0, 1])
    );
    assert_eq!(
        run(&format!(
            "SELECT CAST({odd} AS REAL) IN ({odd}), {odd} IN (CAST({odd} AS REAL)), \
             CAST({odd} AS REAL) IN (9007199254740992), 1 IN (CAST(1 AS REAL)), \
             CAST(1 AS REAL) IN (1), CAST(7 AS REAL) / 2 IN (3, 4), \
             CAST(7 AS REAL) / 2 IN (3, CAST(7 AS REAL) / 2), 0 * - CAST(1 AS REAL) IN (0), \
             CAST({max} AS REAL) IN ({max}), CAST({max} AS REAL) NOT IN ({max}, NULL), \
             1 NOT IN (CAST(1 AS REAL))"
        )),
        vals(&[
            Some(0),
            Some(0),
            Some(1),
            Some(1),
            Some(1),
            Some(0),
            Some(1),
            Some(1),
            Some(0),
            None,
            Some(0)
        ])
    );
    // The result is an integer, also for real operands. SQLite gives `integer` for the
    // `typeof` of each one.
    assert_eq!(
        run(
            "SELECT CAST(1 AS REAL) BETWEEN 0 AND 2, CAST(1 AS REAL) IN (CAST(1 AS REAL)), \
             CAST(1 AS REAL) NOT IN (CAST(2 AS REAL)), CAST(1 AS REAL) NOT BETWEEN 0 AND 2"
        ),
        ints(&[1, 1, 1, 0])
    );
    assert_eq!(run("SELECT CAST(1 IN (1) AS REAL)"), reals(&[1.0]));
}

// Ticket #64. A `CASE` with a base compares the base with each `WHEN` value by exact
// value: the integer is not changed to a real number first. The real number cannot hold
// 9007199254740993, so its CAST is 9007199254740992. The expected values are the answers
// of SQLite 3.46.1 for the same statement.
#[test]
fn case_with_a_base_compares_real_values_by_exact_value() {
    let max = "9223372036854775807";
    let odd = "9007199254740993";
    assert_eq!(
        run(&format!(
            "SELECT CASE {odd} WHEN CAST({odd} AS REAL) THEN 1 ELSE 0 END, \
             CASE CAST({odd} AS REAL) WHEN {odd} THEN 1 ELSE 0 END, \
             CASE CAST({odd} AS REAL) WHEN 9007199254740992 THEN 1 ELSE 0 END, \
             CASE 9007199254740992 WHEN CAST({odd} AS REAL) THEN 1 ELSE 0 END, \
             CASE {max} WHEN CAST({max} AS REAL) THEN 1 ELSE 0 END, \
             CASE CAST({max} AS REAL) WHEN {max} THEN 1 ELSE 0 END, \
             CASE {odd} WHEN CAST({odd} AS REAL) THEN 1 WHEN {odd} THEN 2 ELSE 0 END, \
             CASE 1 WHEN CAST(1 AS REAL) THEN 1 ELSE 0 END, \
             CASE {odd} WHEN CAST({odd} AS REAL) THEN 1 END"
        )),
        vals(&[
            Some(0),
            Some(0),
            Some(1),
            Some(1),
            Some(0),
            Some(0),
            Some(2),
            Some(1),
            None
        ])
    );
}

// Ticket #64. `NULLIF` compares its two arguments by exact value, as `=` does. The
// expected values are the answers of SQLite 3.46.1 for the same statements.
#[test]
fn nullif_compares_real_values_by_exact_value() {
    let max = "9223372036854775807";
    let odd = "9007199254740993";
    // The first argument is the integer. A result that is not NULL is that integer.
    assert_eq!(
        run(&format!(
            "SELECT NULLIF({odd}, CAST({odd} AS REAL)), \
             NULLIF(9007199254740992, CAST({odd} AS REAL)), \
             NULLIF({max}, CAST({max} AS REAL)), NULLIF(1, CAST(1 AS REAL)), \
             NULLIF(-{max} - 1, CAST(-{max} - 1 AS REAL)), \
             NULLIF(-{max}, CAST(-{max} AS REAL))"
        )),
        vals(&[
            Some(9007199254740993),
            None,
            Some(i64::MAX),
            None,
            None,
            Some(-i64::MAX)
        ])
    );
    // The first argument is the real number. A result that is not NULL is that real
    // number, with its type: SQLite 3.46.1 gives `9007199254740992.0, real`, `NULL, null`
    // and `9.223372036854776e+18, real` for the value and the `typeof` of the first three.
    assert_eq!(
        run(&format!(
            "SELECT NULLIF(CAST({odd} AS REAL), {odd}), \
             NULLIF(CAST({odd} AS REAL), 9007199254740992), \
             NULLIF(CAST({max} AS REAL), {max}), NULLIF(CAST(1 AS REAL), 1)"
        )),
        [
            Value::Real(9007199254740992.0),
            Value::Null,
            Value::Real(9223372036854775808.0),
            Value::Null
        ]
    );
}

#[test]
fn between_and_in_with_aggregates() {
    assert_eq!(
        run(
            "SELECT COUNT(*) BETWEEN 1 AND 1, COUNT(*) IN (1), SUM(2) IN (2, 3), \
             SUM(NULL) IN (1), 1 IN (COUNT(*)), 1 IN (SUM(NULL)), \
             SUM(2) BETWEEN COUNT(*) AND MAX(3), SUM(NULL) BETWEEN 0 AND 1, \
             COUNT(NULL) NOT IN (0), AVG(2) IN (2), \
             1 NOT BETWEEN COUNT(*) AND SUM(NULL), 2 NOT BETWEEN COUNT(*) AND SUM(NULL), \
             COUNT(*) NOT BETWEEN SUM(2) AND MIN(3)"
        ),
        vals(&[
            Some(1),
            Some(1),
            Some(1),
            None,
            Some(1),
            None,
            Some(1),
            None,
            Some(0),
            Some(1),
            None,
            None,
            Some(1)
        ])
    );
    assert_eq!(
        run(
            "SELECT COUNT(1 IN (1)), SUM(1 BETWEEN 0 AND 2), MAX(2 NOT IN (1)), \
             COUNT(NULL IN (1)), SUM(DISTINCT 3 NOT BETWEEN 0 AND 2)"
        ),
        ints(&[1, 1, 1, 0, 1])
    );
    // SQLite gives "misuse of aggregate function COUNT()" for each one.
    for sql in [
        "SELECT SUM(1 IN (COUNT(*)))",
        "SELECT SUM(COUNT(*) BETWEEN 0 AND 2)",
        "SELECT SUM(1 BETWEEN COUNT(*) AND 2)",
    ] {
        assert_eq!(
            select(sql).unwrap_err().to_string(),
            "misuse of aggregate function COUNT",
            "{sql}"
        );
    }
}

#[test]
fn records_of_the_ticket_for_between_and_in() {
    // The records at the lines 12911, 13881, 29971 and 63283 of
    // `tests/slt/random/expr/slt_good_0.test`, with their expected results.
    assert_eq!(
        run(
            "SELECT + NULLIF ( + 67, + + NULLIF ( + + 46, 66 - CASE WHEN 51 IN ( + 91 ) \
             THEN + SUM ( CAST ( NULL AS INTEGER ) ) + - 92 ELSE - ( - 47 ) END ) ) / \
             - CAST ( NULL AS INTEGER ) + + NULLIF ( - COALESCE ( CAST ( - 35 AS INTEGER ), \
             + 6, COUNT ( ALL 28 ) ), 75 + 14 )"
        ),
        [Value::Null]
    );
    assert_eq!(
        run(
            "SELECT SUM ( + 73 ) * - CASE WHEN NOT ( NOT 27 BETWEEN 15 AND - NULLIF ( - 63, \
             - 28 + + 76 ) ) THEN NULL ELSE + 77 * + 69 END / - CAST ( - 69 AS INTEGER ) \
             AS col0"
        ),
        [Value::Null]
    );
    assert_eq!(
        run(
            "SELECT CASE WHEN + - 44 <> 44 * - - 17 + 30 AND NOT NULL IS NOT NULL THEN \
             COUNT ( * ) WHEN NULL NOT IN ( COUNT ( DISTINCT + 86 ) * - COUNT ( * ) ) THEN \
             + 53 ELSE ( 66 ) * - CAST ( NULL AS INTEGER ) + 10 END"
        ),
        ints(&[1])
    );
    assert_eq!(
        run(
            "SELECT - CASE WHEN NOT + 74 NOT IN ( + 91 / 76 * + COUNT ( DISTINCT - 24 ) * \
             + + 0 / 66 ) THEN NULL WHEN ( + 61 + CAST ( NULL AS INTEGER ) ) = + MAX ( 96 ) \
             THEN + 77 END AS col2"
        ),
        [Value::Null]
    );
}

/// Finding 1 of the review of ticket #69. Each value is measured on SQLite 3.46.1.
#[test]
fn in_is_the_left_operand_of_an_operator_of_a_higher_row() {
    assert_eq!(
        run("SELECT 1 IN (1) + 1, 3 + 1 IN (4) * 2, 1 IN (1) < 1, 1 IN (1) * 5"),
        ints(&[2, 2, 0, 5])
    );
    assert_eq!(
        run(
            "SELECT 1 IN (1) + 2 * 3, 1 IN (1) * 2 + 3, 1 IN (1) + 1 = 2, 0 = 1 IN (1) + 1, \
             2 + 1 IN (3) + 1, 5 < 1 IN (1) + 1"
        ),
        ints(&[7, 5, 1, 1, 2, 1])
    );
    assert_eq!(
        run(
            "SELECT NOT 1 IN (1) + 1, 1 IN (1) + 1 IN (2), 1 NOT IN (2) + 1, 1 IN () + 1, \
             1 IN (1) - 1 AND 1, 1 IN (1) < 2 + 3"
        ),
        ints(&[0, 1, 2, 1, 0, 1])
    );
    assert_eq!(
        run(
            "SELECT 1 IN (1) + 1 BETWEEN 2 AND 2, 1 BETWEEN 0 AND 1 IN (1) + 1, \
             1 IN (1) + 1 IS NULL, 1 IN (1) + 4 / 2, 1 IN (1) >= 1 < 1"
        ),
        ints(&[1, 2, 0, 3, 0])
    );
    assert_eq!(
        run(
            "SELECT 1 IN (1) - - 1, 1 IN (1) / 2, 7 IN (7) % 2, 1 IN (2) <= 0, 1 IN (1) > 0, \
             1 BETWEEN 1 IN (1) + 0 AND 2, 1 IN (1) + NOT 0 = 5"
        ),
        ints(&[2, 0, 1, 1, 1, 1, 2])
    );
    assert_eq!(
        run("SELECT 1 IN (1) + 1 * 2 < 4 = 1, 2 IN (2) * 3 - 1 IN (2), \
             1 IN (1) + 1 NOT IN (2) + 5"),
        ints(&[1, 1, 5])
    );
    // The height. SQLite 3.46.1 is measured with a chain of `~`, which is not built
    // here. A sum of `n` terms in parentheses has the same height `n`.
    let sum = |terms: usize| format!("({})", vec!["1"; terms].join(" + "));
    let too_large = "Expression tree is too large (maximum depth 1000)";
    for sql in [
        format!("SELECT 1 IN (2, {}) + 1", sum(999)),
        format!("SELECT 1 IN (2, {}) + 1 < 5", sum(998)),
        format!("SELECT 1 IN (2) + {}", sum(1000)),
    ] {
        assert_eq!(select(&sql).unwrap_err().to_string(), too_large);
    }
    assert_eq!(
        run(&format!("SELECT 1 IN (2, {}) + 1", sum(998))),
        ints(&[1])
    );
    assert_eq!(
        run(&format!("SELECT 1 IN (2) + {}", sum(999))),
        ints(&[999])
    );
    assert_eq!(run(&format!("SELECT 1 IN () + {}", sum(999))), ints(&[999]));
}

/// Finding 4 of the review of ticket #69. Each value is measured on SQLite 3.46.1.
#[test]
fn in_does_not_need_a_value_that_cannot_change_its_result() {
    // An empty list does not need its left operand.
    assert_eq!(
        run(
            "SELECT 9223372036854775807 + 1 IN (), 9223372036854775807 + 1 NOT IN (), \
             1 = 9223372036854775807 + 1 IN (), 2 * (9223372036854775807 + 1) IN ()"
        ),
        ints(&[0, 1, 0, 0])
    );
    // An element that is equal decides, before or after the element with the overflow.
    assert_eq!(
        run(
            "SELECT 1 IN (1, 9223372036854775807 + 1), 1 IN (9223372036854775807 + 1, 1), \
             1 IN (9223372036854775807 + 1, 1, 2), 1 IN (2, 1, 9223372036854775807 + 1), \
             1 NOT IN (9223372036854775807 + 1, 1)"
        ),
        ints(&[1, 1, 1, 1, 0])
    );
    // Each kind of overflow, and an IN inside and after.
    assert_eq!(
        run("SELECT 1 IN (1, (-9223372036854775807 - 1) / -1), \
             1 IN (1, - (-9223372036854775807 - 1)), 1 IN (1, 9223372036854775807 * 2), \
             1 IN (1, -9223372036854775807 - 2)"),
        ints(&[1, 1, 1, 1])
    );
    assert_eq!(
        run("SELECT (9223372036854775807 + 1 IN (1)) IN (), \
             1 IN (1, 9223372036854775807 + 1 IN (5)), 1 IN (1, 9223372036854775807 + 1) + 1, \
             9223372036854775807 + 1 NOT IN () + 1"),
        ints(&[0, 1, 2, 2])
    );
    // The product of 17 real numbers is an infinity in SQLite.
    let infinity = ["CAST(9223372036854775807 AS REAL)"; 17].join(" * ");
    assert_eq!(
        run(&format!("SELECT 1 IN (1, {infinity}), {infinity} IN ()")),
        ints(&[1, 0])
    );
    // The result needs the value, so the error stays. SQLite 3.46.1 gives `0, NULL, 0`
    // for the first three, 0 for the fourth, and a real number for the others.
    for sql in [
        "SELECT 1 IN (2, 9223372036854775807 + 1)",
        "SELECT NULL IN (9223372036854775807 + 1)",
        "SELECT 1 IN (COALESCE(9223372036854775807 + 1, 1))",
        "SELECT 9223372036854775807 + 1 IN (1)",
        "SELECT 9223372036854775807 + 1",
        "SELECT 1, 9223372036854775807 + 1, 1 IN ()",
        "SELECT 9223372036854775807 + 1 + (1 IN ())",
    ] {
        assert_eq!(
            select(sql).unwrap_err().to_string(),
            "integer overflow",
            "{sql}"
        );
    }
    // An error of the syntax in an element that is not needed is still an error.
    // SQLite 3.46.1 gives a syntax error and "misuse of aggregate function COUNT()".
    for sql in ["SELECT 1 IN (1, 5 5)", "SELECT 1 IN (1, COUNT(COUNT(*)))"] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
}

#[test]
fn unsupported_forms_of_between_and_in_are_errors() {
    for sql in [
        // SQLite 3.46.1 gives a value for each one up to the row value lines.
        // A row value.
        "SELECT (1, 2) IN ((1, 2))",
        "SELECT (1, 2) BETWEEN (0, 0) AND (3, 3)",
        // The overflow of `abs` is an error that no `IN` removes. SQLite does not compute the
        // left operand of an empty list. Since ticket #199 the engine does not compute an
        // element after the first equal one: `abs_of_the_lowest_integer_is_an_error`.
        "SELECT abs(-9223372036854775807 - 1) IN ()",
        // Postfix operators that are not built.
        "SELECT 1 IN (1) NOT NULL",
        "SELECT 1 IN (1) ISNULL",
        // SQLite gives an error for the rest.
        "SELECT 1 IN t",
        "SELECT 1 NOT IN t",
        "SELECT 1 IN ((1, 2))",
        "SELECT 1 IN 1",
        "SELECT 1 IN (1,)",
        "SELECT 1 IN (, 1)",
        "SELECT 1 BETWEEN 0",
        "SELECT 1 BETWEEN 0 AND",
        "SELECT 1 BETWEEN AND 2",
        "SELECT 1 BETWEEN 0, 2",
        "SELECT 1 BETWEEN 0 OR 1 AND 2",
        "SELECT 1 NOT NOT IN (1)",
        "SELECT BETWEEN 1 AND 2",
        "SELECT IN (1)",
        "SELECT 1 IN",
        "SELECT 1 IN (1",
        "SELECT 1 NOT (1)",
        "SELECT 1 NOT 1",
        "SELECT 1 IN (1) (2)",
        "SELECT 1 IN (1 AS a)",
        "SELECT 1 IN (abs(-9223372036854775807 - 1), 1)",
        "SELECT 1 BETWEEN 2 AND abs(-9223372036854775807 - 1)",
        "SELECT 1 AS between",
        "SELECT 1 AS in",
    ] {
        assert!(select(sql).is_err(), "no error: {sql}");
    }
    assert_eq!(
        select("SELECT 1 IN t").unwrap_err().to_string(),
        "IN with a right side that is not a list in parentheses is not supported"
    );
    // A `BETWEEN` in `y` is one level of nesting. This is the engine's own limit, and
    // these statements are not measured on SQLite.
    let nested = |depth: usize| {
        format!(
            "SELECT {}1{}",
            "1 BETWEEN ".repeat(depth),
            " AND 1".repeat(depth)
        )
    };
    assert_eq!(run(&nested(MAX_DEPTH - 1)), ints(&[1]));
    assert_eq!(
        select(&nested(MAX_DEPTH)).unwrap_err().to_string(),
        "the expression is nested too deep"
    );
    assert!(select(&nested(100_000)).is_err());
}

// The comments of `between` and `in_list` have the answers of SQLite 3.46.1.
// There the deep operand is a chain of `~`. Here it is a sum, which has the same height.
#[test]
fn height_of_between_and_in() {
    // Height 997, 998, 999 and 1000.
    let (e, f, g, h) = (sum_of(997), sum_of(998), sum_of(999), sum_of(1000));
    // An expression that is `levels` above `expr`.
    let over = |expr: &str, levels: usize| format!("SELECT ({expr}){}", " + 1".repeat(levels));
    for sql in [
        // BETWEEN: the height of `x` plus 1. `y` and `z` do not count.
        format!("SELECT {g} BETWEEN 1 AND 2"),
        format!("SELECT 1 BETWEEN {h} AND 2"),
        format!("SELECT 1 BETWEEN 1 AND {h}"),
        format!("SELECT - (1 BETWEEN {h} AND 2)"),
        format!("SELECT - (1 BETWEEN 1 AND {h})"),
        over("1 BETWEEN - 1 AND - 1", 998),
        // NOT BETWEEN: one level more.
        format!("SELECT {f} NOT BETWEEN 1 AND 2"),
        format!("SELECT 1 NOT BETWEEN {g} AND 2"),
        format!("SELECT 1 NOT BETWEEN 1 AND {g}"),
        format!("SELECT - - (1 NOT BETWEEN {h} AND {h})"),
        over("1 NOT BETWEEN - 1 AND - 1", 997),
        // IN with two or more elements: the highest of `x` and the elements, plus 1.
        format!("SELECT {g} IN (1, 2)"),
        format!("SELECT 1 IN (2, {g})"),
        format!("SELECT 1 IN ({g}, 2)"),
        over("1 IN (2, 3)", 998),
        // IN with one element that has an aggregate function: the same.
        format!("SELECT {g} IN (COUNT(*))"),
        format!("SELECT 1 IN (COUNT(*) + {f})"),
        format!("SELECT 1 IN (SUM({f}))"),
        format!("SELECT 1 IN (COALESCE(COUNT(*), {f}))"),
        format!("SELECT 1 IN ({f} + MAX(1))"),
        over("1 IN (COUNT(*))", 998),
        // IN with one constant element: the element counts with one level more.
        format!("SELECT {g} IN (1)"),
        format!("SELECT 1 IN ({f})"),
        format!("SELECT COUNT(*) IN ({f})"),
        format!("SELECT 1 IN (COALESCE(NULL, {e}))"),
        format!("SELECT SUM(1 IN ({e}))"),
        over("1 IN (NULL)", 997),
        // NOT IN: one level more.
        format!("SELECT {f} NOT IN (1)"),
        format!("SELECT 1 NOT IN ({e})"),
        format!("SELECT {f} NOT IN (1, 2)"),
        format!("SELECT 1 NOT IN (2, {f})"),
        format!("SELECT {f} NOT IN (COUNT(*))"),
        // An empty list makes a literal of height 1, and the 0 is the literal 0 of AND.
        format!("SELECT {h} IN ()"),
        format!("SELECT {h} NOT IN ()"),
        over("1 IN ()", 999),
        over("1 NOT IN ()", 999),
        format!("SELECT ({h}) AND 1 IN ()"),
        format!("SELECT 1 IN () AND {h}"),
        format!("SELECT ({h}) AND NULL IN ()"),
    ] {
        assert!(select(&sql).is_ok(), "{sql}");
    }
    assert_eq!(
        run(&format!(
            "SELECT {h} IN (), {h} NOT IN (), ({h}) AND 1 IN ()"
        )),
        ints(&[0, 1, 0])
    );
    for sql in [
        format!("SELECT {h} BETWEEN 1 AND 2"),
        format!("SELECT - ({g} BETWEEN 1 AND 2)"),
        over("1 BETWEEN - 1 AND - 1", 999),
        format!("SELECT {g} NOT BETWEEN 1 AND 2"),
        format!("SELECT - ({f} NOT BETWEEN 1 AND 2)"),
        over("1 NOT BETWEEN - 1 AND - 1", 998),
        format!("SELECT {h} IN (1, 2)"),
        format!("SELECT 1 IN (2, {h})"),
        format!("SELECT 1 IN ({h}, 2)"),
        format!("SELECT - ({g} IN (1, 2))"),
        over("1 IN (2, 3)", 999),
        format!("SELECT {h} IN (COUNT(*))"),
        format!("SELECT 1 IN (COUNT(*) + {g})"),
        format!("SELECT 1 IN (SUM({g}))"),
        over("1 IN (COUNT(*))", 999),
        format!("SELECT {h} IN (1)"),
        format!("SELECT 1 IN ({g})"),
        format!("SELECT - ({g} IN (1))"),
        format!("SELECT COUNT(*) IN ({g})"),
        format!("SELECT 1 IN (COALESCE(NULL, {f}))"),
        format!("SELECT 1 IN (NULLIF({f}, 5))"),
        format!("SELECT 1 IN (CAST({f} AS INTEGER))"),
        format!("SELECT 1 IN (CASE WHEN 1 THEN {f} END)"),
        format!("SELECT SUM(1 IN ({f}))"),
        over("1 IN (NULL)", 998),
        format!("SELECT {g} NOT IN (1)"),
        format!("SELECT 1 NOT IN ({f})"),
        format!("SELECT {g} NOT IN (1, 2)"),
        format!("SELECT 1 NOT IN (2, {g})"),
        format!("SELECT - ({f} NOT IN (1))"),
        format!("SELECT - ({f} NOT IN (1, 2))"),
        format!("SELECT {g} NOT IN (COUNT(*))"),
        over("1 IN ()", 1000),
        over("1 NOT IN ()", 1000),
        format!("SELECT ({h}) AND 1 NOT IN ()"),
        format!("SELECT ({h}) AND 1 IN (2)"),
        format!("SELECT ({h}) AND 1 BETWEEN 2 AND 3"),
        format!("SELECT ({h}) AND 0 BETWEEN 0 AND 0"),
    ] {
        assert_eq!(select(&sql).unwrap_err().to_string(), TOO_HIGH, "{sql}");
    }
}

// Each comparison operator on the two sides. The section `Shape` has the answers of
// SQLite 3.46.1: a height of 1000 on one side is an error, and a height of 999 works.
#[test]
fn height_of_each_comparison_operator() {
    let (g, h) = (sum_of(999), sum_of(1000));
    // The values of `999 op 1` and of `1 op 999`.
    for (op, left, right) in [
        ("=", 0, 0),
        ("==", 0, 0),
        ("<>", 1, 1),
        ("!=", 1, 1),
        ("<", 0, 1),
        ("<=", 0, 1),
        (">", 1, 0),
        (">=", 1, 0),
    ] {
        assert_eq!(run(&format!("SELECT {g} {op} 1")), ints(&[left]), "{op}");
        assert_eq!(run(&format!("SELECT 1 {op} {g}")), ints(&[right]), "{op}");
        for sql in [format!("SELECT {h} {op} 1"), format!("SELECT 1 {op} {h}")] {
            assert_eq!(select(&sql).unwrap_err().to_string(), TOO_HIGH, "{op}");
        }
    }
}

// Ticket #103. A statement with two errors gives the one that the engine of before the
// expression tree gave. An error of arithmetic is kept back, so each other error is first.
#[test]
fn error_of_arithmetic_is_after_each_other_error() {
    let overflow = "9223372036854775807 + 1";
    let high = sum_of(1001);
    for (rest, want) in [
        (" +", "unexpected end of the statement"),
        (", 1 2", "unsupported syntax at Integer(2)"),
        (", x", "unsupported syntax at Word(\"x\")"),
        (" )", "unsupported syntax at RightParen"),
        (", ifnull(1)", "unsupported syntax at Word(\"ifnull\")"),
        (", MAX(COUNT(*))", "misuse of aggregate function COUNT"),
        (
            ", COALESCE(1)",
            "wrong number of arguments to function COALESCE",
        ),
        (
            ", 1 IS 2",
            "IS with a right side that is not NULL is not supported",
        ),
        (", CAST(1 AS TEXT)", "CAST to TEXT is not supported"),
        (high.as_str(), TOO_HIGH),
    ] {
        let sql = format!("SELECT {overflow}{rest}");
        assert_eq!(select(&sql).unwrap_err().to_string(), want, "{sql}");
    }
    // With no other error, the error of arithmetic is the answer.
    assert_eq!(
        select(&format!("SELECT {overflow}, 1"))
            .unwrap_err()
            .to_string(),
        "integer overflow"
    );
}

// Ticket #103. Two errors that are not kept back: the first one in the order of the tokens
// is the answer. An aggregate function is an error at its name, before its arguments.
// The number of arguments and the height are errors at the end of the expression.
#[test]
fn first_error_in_the_order_of_the_tokens_is_the_answer() {
    let misuse = "misuse of aggregate function COUNT";
    let arguments = "wrong number of arguments to function COALESCE";
    for (sql, want) in [
        ("SELECT MAX(COUNT(+))".to_string(), misuse),
        ("SELECT MAX(COUNT(1, 2))".to_string(), misuse),
        ("SELECT MAX(1, COUNT(*))".to_string(), misuse),
        ("SELECT MAX(COUNT(*)) +".to_string(), misuse),
        ("SELECT CAST(MAX(COUNT(*)) AS TEXT)".to_string(), misuse),
        ("SELECT MAX(COUNT(*)) IS 2".to_string(), misuse),
        ("SELECT COALESCE(1) +".to_string(), arguments),
        (format!("SELECT COALESCE({})", sum_of(1000)), arguments),
        (
            "SELECT COALESCE(1, +)".to_string(),
            "unsupported syntax at RightParen",
        ),
        (
            "SELECT ifnull(MAX(COUNT(*)))".to_string(),
            "unsupported syntax at Word(\"ifnull\")",
        ),
        (
            "SELECT CAST(1 AS TEXT) +".to_string(),
            "CAST to TEXT is not supported",
        ),
        (
            "SELECT 1 IS 2, MAX(COUNT(*))".to_string(),
            "IS with a right side that is not NULL is not supported",
        ),
        (format!("SELECT {} )", sum_of(1001)), TOO_HIGH),
        (format!("SELECT {}, 1 2", sum_of(1001)), TOO_HIGH),
        (format!("SELECT MAX({}, COUNT(*))", sum_of(1001)), TOO_HIGH),
        (format!("SELECT MAX(COUNT(*), {})", sum_of(1001)), misuse),
        (
            format!("SELECT 1 2, {}", sum_of(1001)),
            "unsupported syntax at Integer(2)",
        ),
    ] {
        assert_eq!(select(&sql).unwrap_err().to_string(), want, "{sql}");
    }
}

// Ticket #103. The parser stops no chain of operators now, so a chain of each length is a
// tree. The height is the answer for it, and an `AND` with the literal 0 has height 1.
#[test]
fn long_chain_of_operators_is_an_error_or_a_value() {
    for op in ["+", "=", "<", "AND", "OR", "IN (1) +", "NOT IN (2) +"] {
        let sql = format!("SELECT {}", vec!["1"; 200_000].join(&format!(" {op} ")));
        assert_eq!(select(&sql).unwrap_err().to_string(), TOO_HIGH, "{op}");
    }
    let sql = format!("SELECT 1{}", " IS NULL".repeat(200_000));
    assert_eq!(select(&sql).unwrap_err().to_string(), TOO_HIGH);
    let sql = format!("SELECT 1{}", " BETWEEN 0 AND 1".repeat(200_000));
    assert_eq!(select(&sql).unwrap_err().to_string(), TOO_HIGH);
    assert_eq!(
        run(&format!("SELECT {}", vec!["0"; 200_000].join(" AND "))),
        ints(&[0])
    );
    assert_eq!(
        run(&format!("SELECT 5{}", " IN ()".repeat(200_000))),
        ints(&[0])
    );
    // Each level of parentheses has an `AND` with the literal 0 and a sum of height 999.
    let mut nested = "0".to_string();
    for _ in 0..MAX_DEPTH - 2 {
        nested = format!("0 AND {} + ({nested})", sum_of(998));
    }
    assert_eq!(run(&format!("SELECT {nested}")), ints(&[0]));
    // An `IN` in the list of an `IN` is one level more for each one: 999 of them are a
    // tree of height 1000.
    let lists = |count: usize| {
        let (open, close) = ("1 IN (2, ".repeat(count), ")".repeat(count));
        format!("SELECT {open}1{close}")
    };
    assert_eq!(run(&lists(999)), ints(&[1]));
    assert_eq!(select(&lists(1000)).unwrap_err().to_string(), TOO_HIGH);
}

// Finding 2 of the review of ticket #218: a number of work units that does not fit 64 bits is
// above the largest work limit. This test reads no table, so it fails and does not hang.
#[test]
fn work_that_does_not_fit_64_bits_is_above_the_largest_work_limit() {
    let largest = || {
        let mut limits = Limits::default();
        limits.work.set_limit(Some(u64::MAX));
        limits
    };
    // A number of row combinations that does not fit, with no limit of row combinations.
    let mut limits = largest();
    assert!(limits.count(None).is_err());
    assert_eq!(limits.work.used(), u64::MAX);
    // The largest number fits, and one more unit does not.
    let mut limits = largest();
    assert!(limits.count(Some(u64::MAX)).is_ok());
    assert!(limits.count(Some(1)).is_err());
    let limits = largest();
    limits.work.add(u64::MAX - 1);
    assert!(limits.work.check().is_ok());
    limits.work.add(2);
    assert!(limits.work.check().is_err());
    assert_eq!(limits.work.used(), u64::MAX);
    // With no work limit, the count stops at the largest number and is no error.
    let mut limits = Limits::default();
    assert!(limits.count(None).is_ok());
    limits.work.add(5);
    assert!(limits.work.check().is_ok());
    assert_eq!(limits.work.used(), u64::MAX);
}
