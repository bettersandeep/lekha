use super::MAX_EXPR_HEIGHT;
use crate::lexer::Token;
use crate::{Error, Value};

/// An expression that the parser read: its value, and its height in SQLite's expression tree.
///
/// The parser builds no tree, so each parse function returns the height with the value.
/// The rules are measured on SQLite 3.46.1. `H` is an expression of height 1000 (999 `~` before
/// a literal, or a sum of 1000 terms), and `G` is one of height 999. SQLite gives
/// "Expression tree is too large (maximum depth 1000)" for a height above 1000.
/// - An integer literal, `NULL` and `COUNT(*)` have height 1: `G + 1` and 999 `~` before `NULL`
///   or before `COUNT(*)` work.
/// - Parentheses add nothing: `(H)` works.
/// - Unary `-`, unary `+` and `NOT` have the height of the operand plus 1: `- H`, `+ H` and
///   `NOT H` are errors, `- G` and `NOT G` work.
/// - A binary operator has the height of its highest operand plus 1. This holds for the
///   arithmetic (`H + 1` is an error), for the comparisons (`H = 1`, `1 = H`, `H < 1` and
///   `H <> 1` are errors, `G = 1` works) and for `OR` (`H OR 1`, `H OR 0` and `1 OR H` are
///   errors, `G OR 1` works).
///   Each comparison operator is measured on the two sides. With `H` as 999 `~` before `1` and
///   `G` as 998 `~` before `1`: `H op 1` and `1 op H` are errors, and `G op 1` and `1 op G`
///   work, for each `op` of `<=`, `>`, `>=`, `==` and `!=`. `1 < H` and `1 <> H` are errors,
///   `1 < G` and `1 <> G` work.
/// - `IS NULL` and `IS NOT NULL` have the height of the operand plus 1: `H IS NULL` and
///   `H IS NOT NULL` are errors, the same with `G` works.
/// - `AND` has the height of its highest operand plus 1: `H AND 1`, `1 AND H` and `H AND NULL`
///   are errors, `G AND 1` works. There is one exception. When an operand is the integer
///   literal 0, SQLite's parser replaces the `AND` with the literal 0, which has height 1:
///   `H AND 0`, `0 AND H`, `H AND 00`, `H AND (0)` and `- (H AND 0)` work. The replacement is
///   such a literal too: `H AND (1 AND 0)` and `(H AND 0) AND H` work. An expression that only
///   has the value 0 is not the literal: `H AND - 0` and `H AND + 0` are errors.
/// - `CAST` has the height of its operand plus 1: `CAST(H AS INTEGER)` is an error,
///   `CAST(G AS INTEGER)` works and `- CAST(G AS INTEGER)` is an error.
/// - `CASE` has the height of its highest part plus 1. The parts are the base, each `WHEN`,
///   each `THEN` and the `ELSE`: `CASE WHEN H THEN 1 END`, `CASE WHEN 1 THEN H END`,
///   `CASE WHEN 0 THEN 1 ELSE H END`, `CASE H WHEN 1 THEN 1 END`, `CASE 1 WHEN H THEN 1 END`
///   and `CASE WHEN 0 THEN 1 WHEN 1 THEN H END` are errors, `CASE WHEN G THEN 1 END` and
///   `CASE G WHEN 1 THEN 1 END` work.
/// - A function call has the height of its highest argument plus 1, with or without
///   `DISTINCT`: `COALESCE(NULL, H)`, `COALESCE(H, 1)`, `NULLIF(H, 1)`, `COUNT(H)`,
///   `COUNT(DISTINCT H)`, `MIN(H)`, `MAX(H)` and `SUM(H)` are errors, `COALESCE(NULL, G)`,
///   `NULLIF(1, G)`, `COUNT(G)` and `SUM(G)` work.
#[derive(Clone, Copy)]
pub(super) struct Node {
    /// `None` is the SQL NULL.
    pub(super) value: Option<Num>,
    pub(super) height: usize,
    /// True when the expression is the integer literal 0 for SQLite's parser.
    /// Only `AND` reads it.
    pub(super) zero: bool,
}

/// A value that is not NULL: an integer or a real number.
///
/// A real number comes only from `CAST ( ... AS REAL )`, from `AVG` and from arithmetic with a
/// real operand. There is no real literal, and integer overflow is an error and not a real
/// number (the decision of ticket #2).
/// Each real number is finite: `finite` is the one place that makes a real result of
/// arithmetic, and it gives an error for an infinity and for a NaN.
/// SQLite 3.46.1 keeps an infinity: the product of 17 times
/// `CAST ( 9223372036854775807 AS REAL )` has the type `real` there.
#[derive(Clone, Copy)]
pub(super) enum Num {
    Int(i64),
    Real(f64),
}

impl Num {
    /// A real value is true when it is not zero.
    /// SQLite 3.46.1 gives `2, 1, 2` for `SELECT CASE WHEN CAST(0 AS REAL) THEN 1 ELSE 2 END,
    /// CASE WHEN CAST(1 AS REAL) / 2 THEN 1 ELSE 2 END,
    /// CASE WHEN 0 * - CAST(1 AS REAL) THEN 1 ELSE 2 END`. The last one is the negative zero.
    pub(super) fn truth(self) -> bool {
        match self {
            Num::Int(i) => i != 0,
            Num::Real(r) => r != 0.0,
        }
    }

    /// The value as a real number: the operand of real arithmetic, and `CAST ( ... AS REAL )`.
    /// An integer becomes the nearest real number.
    /// SQLite 3.46.1 gives `9007199254740992` for
    /// `SELECT CAST(CAST(9007199254740993 AS REAL) AS INTEGER)`.
    pub(super) fn real(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Real(r) => r,
        }
    }

    /// The value as an integer: `CAST ( ... AS INTEGER )`, and each operand of `%`.
    /// Section 13 of https://www.sqlite.org/lang_expr.html: "A cast of a REAL value into an
    /// INTEGER results in the integer between the REAL value and zero that is closest to the
    /// REAL value", and a real above the greatest integer gives the greatest integer, and a
    /// real below the least integer gives the least integer.
    /// The `as` of Rust does the same: it truncates toward zero and stops at the two limits.
    /// SQLite 3.46.1 gives `3, -3, 9223372036854775807, -9223372036854775808` for
    /// `SELECT CAST(CAST(7 AS REAL) / 2 AS INTEGER), CAST(- CAST(7 AS REAL) / 2 AS INTEGER),
    /// CAST(CAST(9223372036854775807 AS REAL) * 4 AS INTEGER),
    /// CAST(- CAST(9223372036854775807 AS REAL) * 4 AS INTEGER)`.
    pub(super) fn integer(self) -> i64 {
        match self {
            Num::Int(i) => i,
            Num::Real(r) => r as i64,
        }
    }

    /// The result value of a statement.
    pub(super) fn value(self) -> Value {
        match self {
            Num::Int(i) => Value::Integer(i),
            Num::Real(r) => Value::Real(r),
        }
    }
}

/// The real result of arithmetic. A result that is not a finite number is an error.
pub(super) fn finite(real: f64) -> Result<Option<Num>, Error> {
    if real.is_finite() {
        Ok(Some(Num::Real(real)))
    } else {
        Err(Error("the result is not a finite number".to_string()))
    }
}

/// Compares two values by their exact numbers.
///
/// Two values always have an order, and this is the one place that says why.
/// Only a NaN has no order, and no value is a NaN: each real number of a `Num` is finite (`Num`
/// has the reason, and `finite` is the gate). An integer always has an order.
/// So the result is an `Ordering` and not an `Option`, and the compiler holds that no caller
/// has a path for "no order". For two real numbers the order is `f64::total_cmp`, which the
/// standard library defines for each pair. The test `order_of_finite_reals_is_the_numeric_order`
/// holds that it is the numeric order for finite numbers.
///
/// An integer and a real number are compared without a conversion that loses digits.
/// SQLite 3.46.1 gives `0, 1, 0, 1, 1` for
/// `SELECT CAST(9223372036854775807 AS REAL) = 9223372036854775807,
/// CAST(9223372036854775807 AS REAL) > 9223372036854775807,
/// CAST(9007199254740993 AS REAL) = 9007199254740993,
/// CAST(9007199254740993 AS REAL) < 9007199254740993,
/// CAST(-9223372036854775807 AS REAL) < -9223372036854775807`.
/// A comparison as two real numbers gives 1 for the first one.
/// The negative zero is equal to 0: `SELECT 0 * - CAST(1 AS REAL) = 0` gives 1.
pub(super) fn order(left: Num, right: Num) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    /// 2 to the power 63. Each integer is below it, and no integer is below its negative.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    let int_real = |i: i64, r: f64| {
        if r >= LIMIT {
            Ordering::Less
        } else if r < -LIMIT {
            Ordering::Greater
        } else {
            // The part of `r` before the point fits an integer, so the cast is exact.
            // When that part is equal to `i`, the part after the point decides.
            let whole = r.trunc();
            i.cmp(&(whole as i64)).then(if r > whole {
                Ordering::Less
            } else if r < whole {
                Ordering::Greater
            } else {
                Ordering::Equal
            })
        }
    };
    match (left, right) {
        (Num::Int(a), Num::Int(b)) => a.cmp(&b),
        // `total_cmp` puts the negative zero below 0, and the two are equal here.
        // The sum with 0.0 changes only the negative zero, to 0.0 (IEEE 754, round to nearest).
        (Num::Real(a), Num::Real(b)) => (a + 0.0).total_cmp(&(b + 0.0)),
        (Num::Int(a), Num::Real(b)) => int_real(a, b),
        (Num::Real(a), Num::Int(b)) => int_real(b, a).reverse(),
    }
}

/// True when two values are the same number. `NULLIF` and a `CASE` with a base use it.
pub(super) fn equal(left: Num, right: Num) -> bool {
    order(left, right).is_eq()
}

impl Node {
    /// An expression of height 1.
    pub(super) fn leaf(value: Option<Num>) -> Node {
        Node {
            value,
            height: 1,
            zero: false,
        }
    }

    /// An expression that is one level above operands, and `below` is the height of the
    /// highest operand.
    pub(super) fn above(value: Option<Num>, below: usize) -> Result<Node, Error> {
        if below >= MAX_EXPR_HEIGHT {
            return Err(Error(format!(
                "Expression tree is too large (maximum depth {MAX_EXPR_HEIGHT})"
            )));
        }
        Ok(Node {
            value,
            height: below + 1,
            zero: false,
        })
    }
}

pub(super) fn overflow() -> Error {
    Error("integer overflow".to_string())
}

/// Applies a binary operator with the rules of SQLite.
///
/// Section 2 of https://www.sqlite.org/lang_expr.html: "The % operator casts both of its
/// operands to type INTEGER and then computes the remainder after dividing the left integer by
/// the right integer. The other arithmetic operators perform integer arithmetic if both operands
/// are integers and no overflow would result, or floating point arithmetic, per IEEE Standard
/// 754, if either operand is a real value".
///
/// The rest is measured on SQLite 3.46.1.
/// - A real number divided by zero is NULL, for each kind of zero:
///   `SELECT CAST(1 AS REAL) / 0, CAST(1 AS REAL) / CAST(0 AS REAL), 1 / CAST(0 AS REAL),
///   CAST(0 AS REAL) / 0, - CAST(1 AS REAL) / 0, CAST(1 AS REAL) / (0 * - CAST(1 AS REAL))`
///   gives NULL six times.
/// - `%` with a real operand gives a real number: `typeof(CAST(7 AS REAL) % 2)` and
///   `typeof(7 % CAST(2 AS REAL))` are `real`, and the values are `1.0`.
/// - `%` gives NULL when the right operand is 0 after the cast to INTEGER:
///   `SELECT CAST(7 AS REAL) % 0, 7 % CAST(0 AS REAL), 7 % (CAST(1 AS REAL) / 2),
///   7 % (- CAST(1 AS REAL) / 2)` gives NULL four times.
/// - The cast of `%` stops at the limits of an integer:
///   `(CAST(9223372036854775807 AS REAL) * 4) % 10` is `7.0`, the same with a minus sign before
///   the CAST is `-8.0`, and `CAST(-9223372036854775807 - 1 AS REAL) % - 1` is `0.0`.
pub(super) fn apply(
    op: Token,
    left: Option<Num>,
    right: Option<Num>,
) -> Result<Option<Num>, Error> {
    // Arithmetic with NULL gives NULL.
    let (Some(left), Some(right)) = (left, right) else {
        return Ok(None);
    };
    if let (Num::Int(a), Num::Int(b)) = (left, right) {
        return Ok(apply_integers(op, a, b)?.map(Num::Int));
    }
    if op == Token::Percent {
        let (a, b) = (left.integer(), right.integer());
        if b == 0 {
            return Ok(None);
        }
        // An integer remainder is finite. `i64::MIN % -1` is 0.
        return Ok(Some(Num::Real(a.wrapping_rem(b) as f64)));
    }
    let (a, b) = (left.real(), right.real());
    finite(match op {
        Token::Plus => a + b,
        Token::Minus => a - b,
        Token::Star => a * b,
        Token::Slash if b == 0.0 => return Ok(None),
        Token::Slash => a / b,
        _ => return Err(Error(format!("{op:?} is not a binary operator"))),
    })
}

/// Applies a binary operator to two integers, with the integer rules of SQLite.
fn apply_integers(op: Token, a: i64, b: i64) -> Result<Option<i64>, Error> {
    let result = match op {
        Token::Plus => a.checked_add(b),
        Token::Minus => a.checked_sub(b),
        Token::Star => a.checked_mul(b),
        // Division or modulo by zero gives NULL.
        Token::Slash | Token::Percent if b == 0 => return Ok(None),
        // The division truncates toward zero. Only `i64::MIN / -1` overflows.
        Token::Slash => a.checked_div(b),
        // The result has the sign of the left operand. `i64::MIN % -1` is 0.
        Token::Percent => Some(a.wrapping_rem(b)),
        _ => return Err(Error(format!("{op:?} is not a binary operator"))),
    };
    result.map(Some).ok_or_else(overflow)
}

/// Applies a comparison operator to two values. The result is the integer 1 or 0, or NULL.
/// "The result of any binary operator is either a numeric value or NULL" and a comparison
/// with a NULL operand gives NULL: https://www.sqlite.org/datatype3.html section 4.
/// SQLite 3.46.1 gives `1, 0, 1, 0, 1, 1, 0, 0` for
/// `SELECT 1 = 1, 1 == 2, 1 <> 2, 1 != 1, 1 < 2, 2 <= 2, 1 > 2, 2 >= 3`,
/// and NULL for each of them when one operand is NULL.
/// With a real operand the result is an integer too: `typeof(CAST(1 AS REAL) = 1)` is
/// `integer`. `order` has the rules for an integer and a real number.
pub(super) fn compare(
    op: Token,
    left: Option<Num>,
    right: Option<Num>,
) -> Result<Option<Num>, Error> {
    let (Some(a), Some(b)) = (left, right) else {
        return Ok(None);
    };
    let order = order(a, b);
    let result = match op {
        Token::Equal => order.is_eq(),
        Token::NotEqual => order.is_ne(),
        Token::Less => order.is_lt(),
        Token::LessEqual => order.is_le(),
        Token::Greater => order.is_gt(),
        Token::GreaterEqual => order.is_ge(),
        _ => return Err(Error(format!("{op:?} is not a comparison operator"))),
    };
    Ok(Some(Num::Int(i64::from(result))))
}
