use std::sync::Arc;

use crate::lexer::Token;
use crate::{Error, Value};

/// The errors of arithmetic that no result needed so far, in the order of the statement.
/// `computed` has the rule.
#[derive(Default)]
pub(super) struct Deferred {
    /// Each error, and true when it stays: `forget` does not remove it.
    errors: Vec<(Error, bool)>,
}

impl Deferred {
    /// The error for a text value in an expression. It stays: no `IN` removes it, so a text
    /// value is an error in each expression. SQLite gives a value. The value here is NULL.
    /// Measurements: `docs/sqlite-measurements.md`, section `Cell`.
    pub(super) fn text(&mut self) -> Option<Num> {
        self.errors.push((text_in_expression(), true));
        None
    }

    /// The value of arithmetic. An error is kept here, and the value is then NULL.
    /// Each such error is a value that this engine does not compute and SQLite does: a real
    /// number after an integer overflow, or an infinity. The statement is an error when a
    /// result needs that value. Only an `IN` removes such an error, with `forget`.
    /// The NULL is a placeholder: a statement with an error that is left returns no value.
    /// Measurements: `docs/sqlite-measurements.md`, section `Deferred::computed`.
    pub(super) fn computed(&mut self, result: Result<Option<Num>, Error>) -> Option<Num> {
        result.unwrap_or_else(|error| {
            self.errors.push((error, false));
            None
        })
    }

    /// The value of a computation whose error is an error in SQLite too, or one that the
    /// result always needs here. The error stays: no `IN` removes it. The value is then NULL.
    pub(super) fn stays(&mut self, result: Result<Option<Num>, Error>) -> Option<Num> {
        result.unwrap_or_else(|error| {
            self.errors.push((error, true));
            None
        })
    }

    /// The number of errors that are kept. Each later error is after this mark.
    pub(super) fn mark(&self) -> usize {
        self.errors.len()
    }

    /// Makes each error after the mark `mark` stay, so `forget` does not remove it. For the part
    /// whose error stops a `CASE` or a `COALESCE`: SQLite's value of that part picks the parts
    /// that SQLite computes after it, and one of them can be an error in SQLite.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::case`.
    pub(super) fn keep(&mut self, mark: usize) {
        for (_, stays) in self.errors.iter_mut().skip(mark) {
            *stays = true;
        }
    }

    /// Removes each error that is after the mark `mark`, but not an error of `text`.
    pub(super) fn forget(&mut self, mark: usize) {
        let mut at = 0;
        self.errors.retain(|(_, stays)| {
            at += 1;
            at <= mark || *stays
        });
    }

    /// Removes each error that is after the mark `mark`, also an error that stays.
    pub(super) fn truncate(&mut self, mark: usize) {
        self.errors.truncate(mark);
    }

    /// Takes all errors out, and gives the first one in the order of the statement.
    pub(super) fn first(&mut self) -> Option<Error> {
        self.errors.drain(..).next().map(|(error, _)| error)
    }
}

/// One value of a row of a table, and one value of a result row.
/// An expression computes with `Num`, which has no text: `text_in_expression` is the error
/// for a text value there. The text is shared, so a copy of a row copies no text.
/// Measurements: `docs/sqlite-measurements.md`, section `Cell`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Text(Arc<str>),
}

impl Cell {
    /// The value of an expression as a cell.
    pub(super) fn of(value: Option<Num>) -> Cell {
        match value {
            None => Cell::Null,
            Some(Num::Int(integer)) => Cell::Int(integer),
            Some(Num::Real(real)) => Cell::Real(real),
        }
    }

    /// True when the two cells are the same value with the same type. The integer 1 and the
    /// real number 1.0 are equal in each comparison, and they are not the same value.
    pub(super) fn identical(&self, other: &Cell) -> bool {
        match (self, other) {
            (Cell::Real(left), Cell::Real(right)) => left.to_bits() == right.to_bits(),
            _ => self == other,
        }
    }

    /// The result value of a statement.
    pub(super) fn value(self) -> Value {
        match self {
            Cell::Null => Value::Null,
            Cell::Int(integer) => Value::Integer(integer),
            Cell::Real(real) => Value::Real(real),
            Cell::Text(text) => Value::Text(text.to_string()),
        }
    }
}

/// The error for a text value in an expression. SQLite gives a value there.
/// A text value is a result only as a whole item of a `SELECT`: `select_from` has the rule.
pub(super) fn text_in_expression() -> Error {
    Error("text in an expression is not supported".to_string())
}

/// A value that is not NULL: an integer or a real number.
/// A real number comes from a real literal, from a column, from `CAST ( ... AS REAL )`, from
/// `AVG` and from arithmetic with a real operand. Integer overflow is an error and not a real
/// number (the decision of ticket #2). Each real number is finite: `finite` is the one place
/// that makes a real result of arithmetic, and an infinity and a NaN are errors there.
/// Measurements: `docs/sqlite-measurements.md`, section `Num`.
#[derive(Clone, Copy)]
pub(super) enum Num {
    Int(i64),
    Real(f64),
}

impl Num {
    /// A real value is true when it is not zero. The negative zero is a zero.
    /// Measurements: `docs/sqlite-measurements.md`, section `Num::truth`.
    pub(super) fn truth(self) -> bool {
        match self {
            Num::Int(i) => i != 0,
            Num::Real(r) => r != 0.0,
        }
    }

    /// The value as a real number: the operand of real arithmetic, and `CAST ( ... AS REAL )`.
    /// An integer becomes the nearest real number.
    /// Measurements: `docs/sqlite-measurements.md`, section `Num::real`.
    pub(super) fn real(self) -> f64 {
        match self {
            Num::Int(i) => i as f64,
            Num::Real(r) => r,
        }
    }

    /// The value as an integer: `CAST ( ... AS INTEGER )`, and each operand of `%`.
    /// Section 13 of https://www.sqlite.org/lang_expr.html: the cast truncates toward zero,
    /// and a real number outside the range of an integer gives the nearest limit of the range.
    /// The `as` of Rust does the same: it truncates toward zero and stops at the two limits.
    /// Measurements: `docs/sqlite-measurements.md`, section `Num::integer`.
    pub(super) fn integer(self) -> i64 {
        match self {
            Num::Int(i) => i,
            Num::Real(r) => r as i64,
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

/// Compares two values by their exact numbers, without a conversion that loses digits.
/// Two values always have an order: only a NaN has none, and each real number of a `Num` is
/// finite (`finite` is the gate). So the result is an `Ordering` and not an `Option`.
/// For two real numbers the order is `f64::total_cmp`, and the negative zero is equal to 0.
/// The test `order_of_finite_reals_is_the_numeric_order` holds that it is the numeric order.
/// Measurements: `docs/sqlite-measurements.md`, section `order`.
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

pub(super) fn overflow() -> Error {
    Error("integer overflow".to_string())
}

/// Applies a binary operator with the rules of SQLite.
/// Section 2 of https://www.sqlite.org/lang_expr.html: `%` casts both operands to INTEGER,
/// and the other operators do real arithmetic when an operand is real.
/// A real number divided by zero is NULL. `%` with a real operand gives a real number, and
/// it gives NULL when the right operand is 0 after the cast.
/// Measurements: `docs/sqlite-measurements.md`, section `apply`.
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
/// With a real operand the result is an integer too.
/// `order` has the rules for an integer and a real number.
/// Measurements: `docs/sqlite-measurements.md`, section `compare`.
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
