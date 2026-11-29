//! Parses and evaluates expressions, and `SELECT` without `FROM`.
//! The module `tables` has `CREATE TABLE`, `INSERT` and `SELECT` with `FROM`.
//!
//! The parser computes each value while it reads the tokens.
//! `None` is the SQL NULL.
//! Each function argument is computed, so an error in an argument is an error for the statement.
//! SQLite 3.49.1 does not compute the arguments of `COALESCE` after the first one that is not NULL:
//! `SELECT COALESCE(1, abs(-9223372036854775807 - 1))` gives 1 there and an error here.
//! A `CAST` is not a function call. Its supported target types are `INTEGER` and `REAL`.
//! A value is an integer or a real number. `Num` has the rules for a real number.
//! Each part of a `CASE` is computed too, by the same decision as for `COALESCE`.
//! SQLite 3.46.1 does not compute the parts after the first match:
//! `SELECT CASE WHEN 1 THEN 2 ELSE abs(-9223372036854775807 - 1) END` gives 2 there and an error here.

use crate::lexer::{Token, is_blank, lex, lex_from};
use crate::{Error, Value};

mod tables;

pub use tables::Table;

/// The keywords of SQLite, from https://www.sqlite.org/lang_keywords.html.
/// A keyword is not accepted as an alias.
/// SQLite accepts some of them, but `ISNULL` and `NOTNULL` are operators that change the value.
#[rustfmt::skip]
const KEYWORDS: [&str; 147] = [
    "ABORT", "ACTION", "ADD", "AFTER", "ALL", "ALTER", "ALWAYS", "ANALYZE", "AND", "AS", "ASC",
    "ATTACH", "AUTOINCREMENT", "BEFORE", "BEGIN", "BETWEEN", "BY", "CASCADE", "CASE", "CAST",
    "CHECK", "COLLATE", "COLUMN", "COMMIT", "CONFLICT", "CONSTRAINT", "CREATE", "CROSS",
    "CURRENT", "CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP", "DATABASE", "DEFAULT",
    "DEFERRABLE", "DEFERRED", "DELETE", "DESC", "DETACH", "DISTINCT", "DO", "DROP", "EACH",
    "ELSE", "END", "ESCAPE", "EXCEPT", "EXCLUDE", "EXCLUSIVE", "EXISTS", "EXPLAIN", "FAIL",
    "FILTER", "FIRST", "FOLLOWING", "FOR", "FOREIGN", "FROM", "FULL", "GENERATED", "GLOB",
    "GROUP", "GROUPS", "HAVING", "IF", "IGNORE", "IMMEDIATE", "IN", "INDEX", "INDEXED",
    "INITIALLY", "INNER", "INSERT", "INSTEAD", "INTERSECT", "INTO", "IS", "ISNULL", "JOIN", "KEY",
    "LAST", "LEFT", "LIKE", "LIMIT", "MATCH", "MATERIALIZED", "NATURAL", "NO", "NOT", "NOTHING",
    "NOTNULL", "NULL", "NULLS", "OF", "OFFSET", "ON", "OR", "ORDER", "OTHERS", "OUTER", "OVER",
    "PARTITION", "PLAN", "PRAGMA", "PRECEDING", "PRIMARY", "QUERY", "RAISE", "RANGE",
    "RECURSIVE", "REFERENCES", "REGEXP", "REINDEX", "RELEASE", "RENAME", "REPLACE", "RESTRICT",
    "RETURNING", "RIGHT", "ROLLBACK", "ROW", "ROWS", "SAVEPOINT", "SELECT", "SET", "TABLE",
    "TEMP", "TEMPORARY", "THEN", "TIES", "TO", "TRANSACTION", "TRIGGER", "UNBOUNDED", "UNION",
    "UNIQUE", "UPDATE", "USING", "VACUUM", "VALUES", "VIEW", "VIRTUAL", "WHEN", "WHERE",
    "WINDOW", "WITH", "WITHOUT",
];

/// True if `word` is a keyword of SQLite.
fn is_keyword(word: &str) -> bool {
    KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(word))
}

/// ponytail: a fixed limit on nested parentheses and unary operators.
/// Deeper input is an error and not a stack overflow.
/// This is the engine's own limit on the recursion of the parser. It is not a limit of SQLite,
/// and it is not the height that `MAX_EXPR_HEIGHT` bounds.
/// SQLite 3.46.1 gives 7 for `SELECT (((7)))` with 1001 pairs of parentheses and with 1002
/// pairs, so SQLite has no limit of 1000 there. It also accepts 999 unary minus signs.
/// This limit stops both at 100. Raise the limit if real queries need it.
const MAX_DEPTH: usize = 100;

/// The highest number of result columns of a SELECT.
/// https://www.sqlite.org/limits.html: "The default setting for SQLITE_MAX_COLUMN is 2000",
/// and it bounds "the number of columns in the result set of a SELECT statement".
/// SQLite 3.46.1 gives a row for a SELECT with 2000 columns and
/// "too many columns in result set" for 2001.
const MAX_COLUMNS: usize = 2000;

/// The highest number of arguments of a function call.
/// https://www.sqlite.org/limits.html, SQLITE_MAX_FUNCTION_ARG: "the default was raised to 1000
/// beginning with SQLite version 3.48.0 (2025-01-14)".
/// SQLite 3.46.1 has the older limit of 127, so this value is from the document only.
const MAX_FUNCTION_ARGS: usize = 1000;

/// The highest height of an expression tree.
/// https://www.sqlite.org/limits.html: "The SQLITE_MAX_EXPR_DEPTH parameter determines the
/// maximum expression tree depth" and "The current implementation has a default value of 1000."
/// `Node` has the rules for the height.
const MAX_EXPR_HEIGHT: usize = 1000;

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
struct Node {
    /// `None` is the SQL NULL.
    value: Option<Num>,
    height: usize,
    /// True when the expression is the integer literal 0 for SQLite's parser.
    /// Only `AND` reads it.
    zero: bool,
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
enum Num {
    Int(i64),
    Real(f64),
}

impl Num {
    /// A real value is true when it is not zero.
    /// SQLite 3.46.1 gives `2, 1, 2` for `SELECT CASE WHEN CAST(0 AS REAL) THEN 1 ELSE 2 END,
    /// CASE WHEN CAST(1 AS REAL) / 2 THEN 1 ELSE 2 END,
    /// CASE WHEN 0 * - CAST(1 AS REAL) THEN 1 ELSE 2 END`. The last one is the negative zero.
    fn truth(self) -> bool {
        match self {
            Num::Int(i) => i != 0,
            Num::Real(r) => r != 0.0,
        }
    }

    /// The value as a real number: the operand of real arithmetic, and `CAST ( ... AS REAL )`.
    /// An integer becomes the nearest real number.
    /// SQLite 3.46.1 gives `9007199254740992` for
    /// `SELECT CAST(CAST(9007199254740993 AS REAL) AS INTEGER)`.
    fn real(self) -> f64 {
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
    fn integer(self) -> i64 {
        match self {
            Num::Int(i) => i,
            Num::Real(r) => r as i64,
        }
    }

    /// The result value of a statement.
    fn value(self) -> Value {
        match self {
            Num::Int(i) => Value::Integer(i),
            Num::Real(r) => Value::Real(r),
        }
    }
}

/// The real result of arithmetic. A result that is not a finite number is an error.
fn finite(real: f64) -> Result<Option<Num>, Error> {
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
fn order(left: Num, right: Num) -> std::cmp::Ordering {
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
fn equal(left: Num, right: Num) -> bool {
    order(left, right).is_eq()
}

impl Node {
    /// An expression of height 1.
    fn leaf(value: Option<Num>) -> Node {
        Node {
            value,
            height: 1,
            zero: false,
        }
    }

    /// An expression that is one level above operands, and `below` is the height of the
    /// highest operand.
    fn above(value: Option<Num>, below: usize) -> Result<Node, Error> {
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

fn overflow() -> Error {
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
fn apply(op: Token, left: Option<Num>, right: Option<Num>) -> Result<Option<Num>, Error> {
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
fn compare(op: Token, left: Option<Num>, right: Option<Num>) -> Result<Option<Num>, Error> {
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

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    pos: usize,
    /// The number of `unary` calls that are in progress. A `NOT` is one of them.
    depth: usize,
    /// True while the parser reads the argument of an aggregate function.
    in_aggregate: bool,
    /// The number of aggregate function calls that the parser read.
    /// `in_list` reads it to know if a list element has an aggregate function in it.
    aggregates: usize,
    /// The errors of arithmetic that no result needed so far, in the order of the statement.
    /// `computed` has the rule. `select` returns the first one that is left at the end.
    deferred: Vec<Error>,
    /// True when an aggregate function is an error: in the `VALUES` of an `INSERT`, and in
    /// a `SELECT` with `FROM`. `call` has the reason.
    no_aggregates: bool,
    /// The tables of the `FROM`. It is empty when the statement has no `FROM`, and a name
    /// is then no column.
    sources: Vec<tables::Source<'a>>,
    /// The row that the columns have their values from: the rows of the tables of
    /// `sources`, one after the other.
    row: Vec<Option<i64>>,
    /// The number of column names that the parser read.
    /// `in_list` reads it to know if a list element has a column in it.
    names: usize,
}

impl<'a> Parser<'a> {
    fn new(tokens: Vec<Token<'a>>) -> Self {
        Parser {
            tokens,
            pos: 0,
            depth: 0,
            in_aggregate: false,
            aggregates: 0,
            deferred: Vec::new(),
            no_aggregates: false,
            sources: Vec::new(),
            row: Vec::new(),
            names: 0,
        }
    }

    /// The value of arithmetic. An error is kept in `deferred`, and the value is then NULL.
    ///
    /// Each error of arithmetic here is a value that this engine does not compute and SQLite
    /// does: a real number after an integer overflow, or an infinity.
    /// SQLite 3.46.1 gives `real` five times for `SELECT typeof(9223372036854775807 + 1),
    /// typeof((-9223372036854775807 - 1) / -1), typeof(- (-9223372036854775807 - 1)),
    /// typeof(9223372036854775807 * 2), typeof(-9223372036854775807 - 2)`, and `real` for the
    /// `typeof` of the product of 17 times `CAST(9223372036854775807 AS REAL)`.
    /// So the statement is an error when a result needs that value, and it is not an error
    /// when SQLite's result does not depend on it. Only `in_list` removes such an error.
    /// The NULL is a placeholder: a statement with an error that is left returns no value.
    fn computed(&mut self, result: Result<Option<Num>, Error>) -> Option<Num> {
        result.unwrap_or_else(|error| {
            self.deferred.push(error);
            None
        })
    }

    fn peek(&self) -> Option<Token<'a>> {
        self.tokens.get(self.pos).copied()
    }

    /// The error for a token that the grammar does not permit here.
    fn unexpected(&self) -> Error {
        match self.peek() {
            Some(token) => Error(format!("unsupported syntax at {token:?}")),
            None => Error("unexpected end of the statement".to_string()),
        }
    }

    /// True if the next token is `keyword`.
    fn at(&self, keyword: &str) -> bool {
        matches!(self.peek(), Some(Token::Word(w)) if w.eq_ignore_ascii_case(keyword))
    }

    /// Consumes the next token if it is `keyword`.
    fn keyword(&mut self, keyword: &str) -> bool {
        let found = self.at(keyword);
        if found {
            self.pos += 1;
        }
        found
    }

    /// `and {OR and}`
    ///
    /// The precedence of the operators is the table in section 2 of
    /// https://www.sqlite.org/lang_expr.html. From the lowest to the highest:
    /// `OR`, `AND`, `NOT`, the row of `=`, `IS`, `BETWEEN` and `IN`, the row of `<`, `+ -`,
    /// `* / %`, unary.
    /// Operators of one row group from left to right.
    ///
    /// The three-valued logic is from https://www.sqlite.org/nulls.html and from SQLite 3.46.1:
    /// `SELECT NULL OR 1, 1 OR NULL, NULL OR 0, 0 OR NULL, NULL OR NULL` gives
    /// `1, 1, NULL, NULL, NULL`.
    /// A value is true when it is not 0 and not NULL: `SELECT 0 OR - 3` gives 1.
    /// The right operand is computed in each case, so an error in it is an error for the statement.
    fn expr(&mut self) -> Result<Node, Error> {
        let mut left = self.and()?;
        while self.keyword("OR") {
            let right = self.and()?;
            let value = match (left.value.map(Num::truth), right.value.map(Num::truth)) {
                (Some(true), _) | (_, Some(true)) => Some(Num::Int(1)),
                (Some(false), Some(false)) => Some(Num::Int(0)),
                _ => None,
            };
            left = Node::above(value, left.height.max(right.height))?;
        }
        Ok(left)
    }

    /// `equality {AND equality}`
    ///
    /// SQLite 3.46.1: `SELECT NULL AND 0, 0 AND NULL, NULL AND 1, 1 AND NULL, NULL AND NULL` gives
    /// `0, 0, NULL, NULL, NULL`, and `SELECT 2 AND - 3` gives 1.
    /// There is no level for `NOT` between this one and `equality`.
    /// A `NOT` is read in `unary`, and the comment there says why.
    ///
    /// An `AND` with the integer literal 0 as an operand is the literal 0 for SQLite's parser,
    /// with height 1. The comment of `Node` has the queries.
    fn and(&mut self) -> Result<Node, Error> {
        let mut left = self.equality()?;
        while self.keyword("AND") {
            let right = self.equality()?;
            if left.zero || right.zero {
                left = Node {
                    value: Some(Num::Int(0)),
                    height: 1,
                    zero: true,
                };
                continue;
            }
            let value = match (left.value.map(Num::truth), right.value.map(Num::truth)) {
                (Some(false), _) | (_, Some(false)) => Some(Num::Int(0)),
                (Some(true), Some(true)) => Some(Num::Int(1)),
                _ => None,
            };
            left = Node::above(value, left.height.max(right.height))?;
        }
        Ok(left)
    }

    /// `comparison {(= | == | <> | !=) comparison | IS [NOT] NULL
    /// | [NOT] BETWEEN equality AND comparison | [NOT] IN ( [expr {, expr}] )}`
    ///
    /// `BETWEEN` and `IN` are in the row of `=` too. `between` and `in_list` have their rules.
    /// SQLite 3.46.1: `SELECT 2 = 2 BETWEEN 1 AND 1, 3 < 2 BETWEEN 0 AND 0, 1 = 2 IN (0),
    /// 1 < 2 IN (1), 1 IS NULL IN (0), 2 IN (2) BETWEEN 1 AND 1` gives `1, 1, 1, 1, 1, 1`.
    ///
    /// `IS` and `IS NOT` are in the row of `=`, so they group from left to right with it.
    /// SQLite 3.46.1: `SELECT 1 = 2 IS NULL, NULL IS NULL = 1, NULL IS NULL IS NULL` gives `0, 1, 0`.
    /// `IS NULL` and `IS NOT NULL` give 1 or 0, and never NULL.
    ///
    /// The right side of `IS` is an expression in SQLite, and only the literal `NULL` is supported.
    /// An operator of a higher row after that `NULL` belongs to the right side:
    /// SQLite 3.46.1 reads `1 IS NULL + 1` as `1 IS (NULL + 1)` and gives 0.
    /// That is an error here. So are `IS DISTINCT FROM` and each other right side.
    fn equality(&mut self) -> Result<Node, Error> {
        // `left` is all that this call read, so each error of `left` is after this mark.
        let start = self.deferred.len();
        let mut left = self.comparison()?;
        loop {
            if let Some(op @ (Token::Equal | Token::NotEqual)) = self.peek() {
                self.pos += 1;
                let right = self.comparison()?;
                left = Node::above(
                    compare(op, left.value, right.value)?,
                    left.height.max(right.height),
                )?;
            } else if self.keyword("IS") {
                let not = self.keyword("NOT");
                if !self.keyword("NULL") {
                    return Err(Error(
                        "IS with a right side that is not NULL is not supported".to_string(),
                    ));
                }
                if self.at_higher_row() {
                    return Err(Error(
                        "IS with a right side that is not NULL is not supported".to_string(),
                    ));
                }
                left = Node::above(
                    Some(Num::Int(i64::from(left.value.is_none() != not))),
                    left.height,
                )?;
            } else {
                // `NOT BETWEEN` and `NOT IN`. Each other `NOT` after an operand is not read
                // here, so `1 NOT NULL` stays an error.
                let not = usize::from(self.at("NOT"));
                if self.word_at(not, "BETWEEN") {
                    self.pos += not + 1;
                    left = self.between(left, not == 1)?;
                } else if self.word_at(not, "IN") {
                    self.pos += not + 1;
                    left = self.in_list(left, not == 1, start)?;
                    // The IN with all that is on its left is the left operand of an operator
                    // of a higher row that comes after the list. Those operators then group
                    // by their own rows, and the next operator of the row of `=` has all of
                    // it as its left operand. Measured on SQLite 3.46.1:
                    // - `SELECT 1 IN (1) + 1, 3 + 1 IN (4) * 2, 1 IN (1) < 1, 1 IN (1) * 5`
                    //   gives `2, 2, 0, 5`.
                    // - `SELECT 1 IN (1) + 2 * 3, 1 IN (1) * 2 + 3, 1 IN (1) + 1 = 2,
                    //   0 = 1 IN (1) + 1, 2 + 1 IN (3) + 1, 5 < 1 IN (1) + 1` gives
                    //   `7, 5, 1, 1, 2, 1`.
                    // - `SELECT NOT 1 IN (1) + 1, 1 IN (1) + 1 IN (2), 1 NOT IN (2) + 1,
                    //   1 IN () + 1, 1 IN (1) - 1 AND 1, 1 IN (1) < 2 + 3` gives
                    //   `0, 1, 2, 1, 0, 1`.
                    // - `SELECT 1 IN (1) + 1 BETWEEN 2 AND 2, 1 BETWEEN 0 AND 1 IN (1) + 1,
                    //   1 IN (1) + 1 IS NULL, 1 IN (1) + 4 / 2, 1 IN (1) >= 1 < 1` gives
                    //   `1, 2, 0, 3, 0`.
                    // The height is the height of a binary operator: with `G` of height 999
                    // and `F` of height 998, `1 IN (2, G) + 1`, `1 IN (2, F) + 1 < 5` and
                    // `1 IN (2) + H` are errors, and `1 IN (2, F) + 1`, `1 IN (2) + G` and
                    // `1 IN () + G` work.
                    left = self.term_rest(left)?;
                    left = self.sum_rest(left)?;
                    left = self.comparison_rest(left)?;
                } else {
                    return Ok(left);
                }
            }
        }
    }

    /// True if the token at `offset` after the next token is `keyword`.
    fn word_at(&self, offset: usize, keyword: &str) -> bool {
        matches!(
            self.tokens.get(self.pos + offset),
            Some(Token::Word(w)) if w.eq_ignore_ascii_case(keyword)
        )
    }

    /// True if the next token is a binary operator of a row above the row of `=`.
    fn at_higher_row(&self) -> bool {
        matches!(
            self.peek(),
            Some(
                Token::Plus
                    | Token::Minus
                    | Token::Star
                    | Token::Slash
                    | Token::Percent
                    | Token::Less
                    | Token::LessEqual
                    | Token::Greater
                    | Token::GreaterEqual
            )
        )
    }

    /// The rest of `x [NOT] BETWEEN y AND z`. The parser is after `BETWEEN`.
    ///
    /// Section 6 of https://www.sqlite.org/lang_expr.html: "The BETWEEN operator is logically
    /// equivalent to a pair of comparisons. "x BETWEEN y AND z" is equivalent to
    /// "x>=y AND x<=z" except that with BETWEEN, the x expression is only evaluated once."
    /// So the result is the three-valued `AND` of the two comparisons, and `compare` has the
    /// rules for an integer and a real number.
    /// SQLite 3.46.1 gives `1, 1, 1, 0, 0` for `SELECT 1 BETWEEN 0 AND 2, 0 BETWEEN 0 AND 2,
    /// 2 BETWEEN 0 AND 2, 3 BETWEEN 0 AND 2, 1 BETWEEN 2 AND 0`, and `NULL, NULL, NULL, 0, 0`
    /// for `SELECT NULL BETWEEN 0 AND 2, 1 BETWEEN NULL AND 2, 1 BETWEEN 0 AND NULL,
    /// 1 BETWEEN 2 AND NULL, 1 BETWEEN NULL AND 0`.
    /// `NOT BETWEEN` is the `NOT` of that: 0 and 1 change places and NULL stays NULL.
    ///
    /// `BETWEEN` is in the row of `=` in the precedence table of section 2 of that document.
    /// The parts, measured on SQLite 3.46.1:
    /// - `y` takes each operator above the logical `AND`, also a `NOT` and one of the row of
    ///   `=`: `SELECT 1 BETWEEN 2 = 2 AND 2, 1 BETWEEN 1 BETWEEN 0 AND 2 AND 3,
    ///   1 BETWEEN NOT 0 AND 2` gives `1, 1, 1`. With an `OR` in `y` there is no `AND` for the
    ///   `BETWEEN`: `SELECT 1 BETWEEN 0 OR 1 AND 2` gives "incomplete input".
    /// - `z` takes the operators of the rows above the row of `=`, and the next operator of
    ///   the row of `=` has the whole `BETWEEN` as its left operand:
    ///   `SELECT 0 BETWEEN 0 AND 2 < 1, 5 BETWEEN 0 AND 2 + 3, 1 BETWEEN 0 AND 2 = 1,
    ///   1 BETWEEN 0 AND 2 IS NULL` gives `1, 1, 1, 0`.
    /// - So the `AND` after `z` is the logical one:
    ///   `SELECT 1 BETWEEN 0 AND 2 AND 0, 3 BETWEEN 0 AND 5 AND 1` gives `0, 1`.
    ///
    /// The height, measured on SQLite 3.46.1 with the `H` and `G` of the comment of `Node`:
    /// `BETWEEN` has the height of `x` plus 1, and `y` and `z` do not count.
    /// `H BETWEEN 1 AND 2` and `- (G BETWEEN 1 AND 2)` are errors, and `G BETWEEN 1 AND 2`,
    /// `- (1 BETWEEN H AND 2)` and `- (1 BETWEEN 1 AND H)` work.
    /// `NOT BETWEEN` is one level more: `G NOT BETWEEN 1 AND 2` is an error, the same with an
    /// `x` of height 998 works, and `- - (1 NOT BETWEEN H AND H)` works.
    ///
    /// A `BETWEEN` in `y` is a recursion of the parser that does not go through `unary`, so
    /// it counts for `MAX_DEPTH` here.
    /// The three operands are computed in each case. SQLite 3.46.1 does that too:
    /// `SELECT 1 BETWEEN 2 AND abs(-9223372036854775807 - 1)` gives "integer overflow".
    fn between(&mut self, x: Node, not: bool) -> Result<Node, Error> {
        if self.depth == MAX_DEPTH {
            return Err(Error("the expression is nested too deep".to_string()));
        }
        self.depth += 1;
        let low = self.equality()?;
        self.depth -= 1;
        if !self.keyword("AND") {
            return Err(self.unexpected());
        }
        let high = self.comparison()?;
        let above_low = compare(Token::GreaterEqual, x.value, low.value)?;
        let below_high = compare(Token::LessEqual, x.value, high.value)?;
        let inside = match (above_low.map(Num::truth), below_high.map(Num::truth)) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), Some(true)) => Some(true),
            _ => None,
        };
        let node = Node::above(inside.map(|v| Num::Int(i64::from(v))), x.height)?;
        if not {
            Node::above(inside.map(|v| Num::Int(i64::from(!v))), node.height)
        } else {
            Ok(node)
        }
    }

    /// The rest of `x [NOT] IN ( [expr {, expr}] )`. The parser is after `IN`.
    ///
    /// Section 8 of https://www.sqlite.org/lang_expr.html: "When the right operand is an empty
    /// set, the result of IN is false and the result of NOT IN is true, regardless of the left
    /// operand and even if the left operand is NULL." The matrix of that section, for a list
    /// that is not empty:
    /// - the left operand is NULL: `IN` and `NOT IN` are NULL;
    /// - the left operand is found in the list: `IN` is true and `NOT IN` is false, also when
    ///   the list has a NULL;
    /// - the left operand is not found and the list has a NULL: both are NULL;
    /// - the left operand is not found and the list has no NULL: `IN` is false and `NOT IN`
    ///   is true.
    ///
    /// SQLite 3.46.1 gives `1, 0, 1, NULL, NULL, NULL, 1, NULL` for `SELECT 1 IN (1), 1 IN (2),
    /// 1 IN (2, 1), NULL IN (1), NULL IN (NULL), 1 IN (NULL), 1 IN (NULL, 1), 1 IN (2, NULL)`
    /// and `0, 1, 0, 1` for `SELECT 1 IN (), 1 NOT IN (), NULL IN (), NULL NOT IN ()`.
    /// An integer and a real number are equal by their exact numbers, as for `=`:
    /// `SELECT CAST(9007199254740993 AS REAL) IN (9007199254740993), 1 IN (CAST(1 AS REAL))`
    /// gives `0, 1`.
    /// `IN` is in the row of `=` in the precedence table of section 2 of that document.
    ///
    /// Only a list in parentheses is supported. A subquery and a table name on the right
    /// side give a value in SQLite and an error here, and so does a row value on a side.
    ///
    /// A value that this engine does not compute is an error of arithmetic in `deferred`, and
    /// `computed` says why SQLite has a value there. `start` is the length of `deferred`
    /// before the left operand. Two results do not depend on such a value:
    /// - An empty list. SQLite 3.46.1 gives `0, 1, 0, 0` for `SELECT
    ///   9223372036854775807 + 1 IN (), 9223372036854775807 + 1 NOT IN (),
    ///   1 = 9223372036854775807 + 1 IN (), 2 * (9223372036854775807 + 1) IN ()`. It does not
    ///   compute the left operand at all: `SELECT abs(-9223372036854775807 - 1) IN ()` gives 0.
    ///   So the errors of the left operand are removed.
    /// - A list with an element that is equal to a left operand that is not NULL. The result
    ///   is true for each value of the other elements. SQLite 3.46.1 gives `1, 1, 1, 1, 0` for
    ///   `SELECT 1 IN (1, 9223372036854775807 + 1), 1 IN (9223372036854775807 + 1, 1),
    ///   1 IN (9223372036854775807 + 1, 1, 2), 1 IN (2, 1, 9223372036854775807 + 1),
    ///   1 NOT IN (9223372036854775807 + 1, 1)`. So the errors of the elements are removed.
    ///   An element with an error has no value, so it is never the element that is equal:
    ///   `SELECT 1 IN (COALESCE(9223372036854775807 + 1, 1))` gives 0 there and an error here.
    ///
    /// In each other case the error stays: SQLite 3.46.1 gives `0, NULL` for
    /// `SELECT 1 IN (2, 9223372036854775807 + 1), NULL IN (9223372036854775807 + 1)`, and they
    /// are errors here.
    /// This is not the rule for an element that is an error in SQLite too. No such element can
    /// be written here. For `abs(-9223372036854775807 - 1)` as `E`, SQLite 3.46.1 gives 1 for
    /// `1 IN (1, E)` and "integer overflow" for `1 IN (E, 1)`, `1 IN (2, 1, E)` and
    /// `NULL IN (1, E)`.
    /// A list has no limit on its length here. SQLite 3.46.1 gives 1 for a list of 2001
    /// elements, so the limit of the result columns is not a limit of the list.
    ///
    /// The height, measured on SQLite 3.46.1 with the `H` and `G` of the comment of `Node`,
    /// and with `F` of height 998:
    /// - A list of two or more elements: the height of the highest of `x` and the elements,
    ///   plus 1. `H IN (1, 2)`, `1 IN (2, H)`, `1 IN (H, 2)` and `- (G IN (1, 2))` are errors,
    ///   `G IN (1, 2)`, `1 IN (2, G)` and `1 IN (G, 2)` work.
    /// - A list of one element with an aggregate function in it: the same.
    ///   `1 IN (COUNT(*) + G)` and `H IN (COUNT(*))` are errors, `1 IN (COUNT(*) + F)`,
    ///   `1 IN (SUM(F))`, `1 IN (COALESCE(COUNT(*), F))` and `G IN (COUNT(*))` work.
    /// - A list of one element with no aggregate function in it: the element counts with one
    ///   level more. SQLite's parser reads `x IN (e)` as `x = + e` when `e` is a constant.
    ///   `1 IN (G)`, `1 IN (COALESCE(NULL, F))`, `1 IN (CAST(F AS INTEGER))`,
    ///   `1 IN (CASE WHEN 1 THEN F END)` and `H IN (1)` are errors, `1 IN (F)` and `G IN (1)`
    ///   work.
    /// - `NOT IN` is one level more: `G NOT IN (1)`, `G NOT IN (1, 2)`, `1 NOT IN (2, G)` and
    ///   `1 NOT IN (F)` are errors, `F NOT IN (1)`, `F NOT IN (1, 2)` and `1 NOT IN (2, F)`
    ///   work.
    /// - An empty list makes the literal 0 for `IN` and the literal 1 for `NOT IN`, with
    ///   height 1: 999 `~` before `(1 IN ())` and before `(1 NOT IN ())` work, and `H IN ()`
    ///   works. The 0 is the literal 0 for `AND`: `H AND 1 IN ()` and `1 IN () AND H` work,
    ///   and `H AND 1 NOT IN ()` and `H AND 1 IN (2)` are errors.
    fn in_list(&mut self, x: Node, not: bool, start: usize) -> Result<Node, Error> {
        if self.peek() != Some(Token::LeftParen) {
            return Err(Error(
                "IN with a right side that is not a list in parentheses is not supported"
                    .to_string(),
            ));
        }
        self.pos += 1;
        if self.peek() == Some(Token::RightParen) {
            self.pos += 1;
            self.deferred.truncate(start);
            return Ok(Node {
                value: Some(Num::Int(i64::from(not))),
                height: 1,
                zero: !not,
            });
        }
        let aggregates = self.aggregates;
        let names = self.names;
        // The length of `deferred` before the list.
        let list = self.deferred.len();
        let mut count = 0;
        // The height of the highest element.
        let mut below = 0;
        let mut found = false;
        let mut has_null = false;
        loop {
            let before = self.deferred.len();
            let element = self.expr()?;
            count += 1;
            below = below.max(element.height);
            // An element with an error has no value: it is not equal and it is not a NULL.
            if self.deferred.len() == before {
                match (x.value, element.value) {
                    (Some(left), Some(right)) => found |= equal(left, right),
                    (_, None) => has_null = true,
                    (None, Some(_)) => {}
                }
            }
            match self.peek() {
                Some(Token::Comma) => self.pos += 1,
                Some(Token::RightParen) => break,
                _ => return Err(self.unexpected()),
            }
        }
        self.pos += 1;
        if found {
            self.deferred.truncate(list);
        }
        // The unary `+` that SQLite's parser puts on one constant element.
        // An element with a column in it is not constant. Measured on SQLite 3.46.1 with a
        // table `t(a)` of one row, `~` as the operator of the chain and `1 IN (<chain> a)`:
        // a chain of 998 works and a chain of 999 is an error, so the element of height 999
        // counts with no level more. With a constant element and a column on the left,
        // `a IN (<chain> 1)`, a chain of 997 works and a chain of 998 is an error.
        if count == 1 && self.aggregates == aggregates && self.names == names {
            below = Node::above(None, below)?.height;
        }
        let inside = if x.value.is_none() {
            None
        } else if found {
            Some(true)
        } else if has_null {
            None
        } else {
            Some(false)
        };
        let node = Node::above(inside.map(|v| Num::Int(i64::from(v))), x.height.max(below))?;
        if not {
            Node::above(inside.map(|v| Num::Int(i64::from(!v))), node.height)
        } else {
            Ok(node)
        }
    }

    /// `sum {(< | <= | > | >=) sum}`
    ///
    /// SQLite 3.46.1: `SELECT 1 < 2 < 3, 3 > 2 > 1, 1 = 2 < 3, 0 = 1 < 2` gives `1, 0, 1, 0`.
    fn comparison(&mut self) -> Result<Node, Error> {
        let left = self.sum()?;
        self.comparison_rest(left)
    }

    /// The operators of `comparison` after the left operand `left`.
    fn comparison_rest(&mut self, mut left: Node) -> Result<Node, Error> {
        while let Some(
            op @ (Token::Less | Token::LessEqual | Token::Greater | Token::GreaterEqual),
        ) = self.peek()
        {
            self.pos += 1;
            let right = self.sum()?;
            left = Node::above(
                compare(op, left.value, right.value)?,
                left.height.max(right.height),
            )?;
        }
        Ok(left)
    }

    /// `term {(+ | -) term}`
    fn sum(&mut self) -> Result<Node, Error> {
        let left = self.term()?;
        self.sum_rest(left)
    }

    /// The operators of `sum` after the left operand `left`.
    fn sum_rest(&mut self, mut left: Node) -> Result<Node, Error> {
        while let Some(op @ (Token::Plus | Token::Minus)) = self.peek() {
            self.pos += 1;
            let right = self.term()?;
            let value = self.computed(apply(op, left.value, right.value));
            left = Node::above(value, left.height.max(right.height))?;
        }
        Ok(left)
    }

    /// `unary {(* | / | %) unary}`
    fn term(&mut self) -> Result<Node, Error> {
        let left = self.unary()?;
        self.term_rest(left)
    }

    /// The operators of `term` after the left operand `left`.
    fn term_rest(&mut self, mut left: Node) -> Result<Node, Error> {
        while let Some(op @ (Token::Star | Token::Slash | Token::Percent)) = self.peek() {
            self.pos += 1;
            let right = self.unary()?;
            let value = self.computed(apply(op, left.value, right.value));
            left = Node::above(value, left.height.max(right.height))?;
        }
        Ok(left)
    }

    /// A function call. The parser is at the name, and the next token is `(`.
    /// `COALESCE ( expr , expr {, expr} )` and `NULLIF ( expr , expr )` are from
    /// https://www.sqlite.org/lang_corefunc.html.
    /// `COUNT ( * )` and `(COUNT | MIN | MAX | SUM | AVG) ( [ALL | DISTINCT] expr )` are from
    /// https://www.sqlite.org/lang_aggfunc.html.
    /// A SELECT without FROM has one row, so each aggregate sees one value.
    ///
    /// `AVG`, from the same document: "The result of avg() is always a floating point value
    /// whenever there is at least one non-NULL input even if all inputs are integers. The
    /// result of avg() is NULL if there are no non-NULL inputs."
    /// SQLite 3.46.1 gives `real, 1.0, NULL, 3.0, -4.0, NULL, 3.5` for
    /// `SELECT typeof(AVG(1)), CAST(AVG(1) AS TEXT), AVG(NULL), CAST(AVG(ALL 3) AS TEXT),
    /// CAST(AVG(DISTINCT - 4) AS TEXT), AVG(DISTINCT NULL), CAST(AVG(CAST(7 AS REAL) / 2) AS TEXT)`.
    /// It gives "misuse of aggregate function AVG()" for `SELECT SUM(AVG(1))` and
    /// "misuse of aggregate function COUNT()" for `SELECT AVG(COUNT(*))`.
    ///
    /// The other aggregates keep the type of a real value, and `COUNT` gives an integer:
    /// SQLite 3.46.1 gives `integer, real, real, real` for `SELECT typeof(COUNT(CAST(1 AS REAL))),
    /// typeof(MIN(CAST(1 AS REAL))), typeof(MAX(CAST(1 AS REAL))), typeof(SUM(CAST(1 AS REAL)))`.
    /// `COALESCE` and `NULLIF` return an argument with its type:
    /// `typeof(COALESCE(2, CAST(1 AS REAL)))` and `typeof(NULLIF(1, CAST(2 AS REAL)))` are
    /// `integer`, and `typeof(NULLIF(CAST(1 AS REAL), 2))` is `real`.
    /// `NULLIF` compares numbers: `SELECT NULLIF(CAST(1 AS REAL), 1), NULLIF(1, CAST(1 AS REAL)),
    /// NULLIF(0 * - CAST(1 AS REAL), 0)` gives NULL three times.
    fn call(&mut self, name: &str) -> Result<Node, Error> {
        let function = name.to_ascii_uppercase();
        let aggregate = matches!(function.as_str(), "COUNT" | "MIN" | "MAX" | "SUM" | "AVG");
        if !aggregate && function != "COALESCE" && function != "NULLIF" {
            return Err(self.unexpected());
        }
        // "An aggregate sees one value" is the rule of a SELECT without FROM only. With the
        // rows of a table an aggregate function needs all rows, and that is not built.
        // In the VALUES of an INSERT, SQLite 3.46.1 gives "misuse of aggregate function
        // COUNT()" for `INSERT INTO t VALUES(COUNT(*), 1)`, and the same for `MAX(1)`.
        // In a WHERE it gives "misuse of aggregate function MAX()" for
        // `SELECT a FROM t WHERE MAX(a) > 0`.
        if aggregate && self.no_aggregates {
            return Err(Error(format!(
                "the aggregate function {name} is not supported in a statement with a table"
            )));
        }
        self.pos += 2;
        if aggregate {
            self.aggregates += 1;
            // SQLite 3.49.1 gives "misuse of aggregate function COUNT()" for `SELECT MAX(COUNT(*))`.
            if self.in_aggregate {
                return Err(Error(format!("misuse of aggregate function {name}")));
            }
            // The number of rows.
            if function == "COUNT"
                && self.tokens[self.pos..].starts_with(&[Token::Star, Token::RightParen])
            {
                self.pos += 2;
                return Ok(Node::leaf(Some(Num::Int(1))));
            }
            // One value has no duplicates, so DISTINCT changes nothing.
            if !self.keyword("ALL") {
                self.keyword("DISTINCT");
            }
            self.in_aggregate = true;
        }
        let mut args = Vec::new();
        // The height of the highest argument.
        let mut below = 0;
        loop {
            let arg = self.expr()?;
            below = below.max(arg.height);
            args.push(arg.value);
            // The source of the limit is at `MAX_FUNCTION_ARGS`.
            if args.len() > MAX_FUNCTION_ARGS {
                return Err(Error(format!("too many arguments on function {name}")));
            }
            match self.peek() {
                Some(Token::Comma) => self.pos += 1,
                Some(Token::RightParen) => break,
                _ => return Err(self.unexpected()),
            }
        }
        self.pos += 1;
        if aggregate {
            self.in_aggregate = false;
        }
        let value = match (function.as_str(), &args[..]) {
            // The first argument that is not NULL, or NULL.
            ("COALESCE", [_, _, ..]) => args.iter().find_map(|arg| *arg),
            // NULL if the arguments are the same, else the first argument.
            // If `a` is NULL, the two branches give the same result.
            // If only `b` is NULL, the arguments are different.
            ("NULLIF", [a, b]) => match (a, b) {
                (Some(x), Some(y)) if equal(*x, *y) => None,
                _ => *a,
            },
            // The number of values that are not NULL.
            ("COUNT", [arg]) => Some(Num::Int(i64::from(arg.is_some()))),
            // The minimum, the maximum and the sum of one value are that value.
            // Each one is NULL when there is no value that is not NULL.
            ("MIN" | "MAX" | "SUM", [arg]) => *arg,
            // The average of one value is that value as a real number.
            ("AVG", [arg]) => arg.map(|value| Num::Real(value.real())),
            // With two or more arguments, these are scalar functions in SQLite.
            // See `max(X,Y,...)` in https://www.sqlite.org/lang_corefunc.html.
            ("MIN" | "MAX", [_, _, ..]) => {
                return Err(Error(format!(
                    "the function {name} with more than one argument is not supported"
                )));
            }
            _ => {
                return Err(Error(format!(
                    "wrong number of arguments to function {name}"
                )));
            }
        };
        Node::above(value, below)
    }

    /// `CAST ( expr AS (INTEGER | REAL) )`. The parser is at `CAST`, and the next token is `(`.
    /// The syntax is from https://www.sqlite.org/lang_expr.html#castexpr.
    /// Section 13 of that document: "If the value of expr is NULL, then the result of the CAST
    /// expression is also NULL."
    /// SQLite 3.46.1 gives `1, -5, NULL` for
    /// `SELECT CAST(1 AS INTEGER), CAST(- 5 AS INTEGER), CAST(NULL AS INTEGER)`,
    /// so a cast of an integer to INTEGER returns its argument without change.
    /// It gives `real, 1.0, NULL, 5.0` for `SELECT typeof(CAST(1 AS REAL)),
    /// CAST(CAST(1 AS REAL) AS TEXT), CAST(NULL AS REAL), CAST(CAST(CAST(5 AS REAL) AS REAL) AS TEXT)`.
    /// `Num::integer` has the rule for a cast of a real number to INTEGER.
    /// SQLite accepts each type name, and also no type name. Only `INTEGER` and `REAL` are
    /// supported here. `FLOAT` and `DOUBLE` give a real number in SQLite and an error here.
    fn cast(&mut self) -> Result<Node, Error> {
        self.pos += 2;
        let operand = self.expr()?;
        if !self.keyword("AS") {
            return Err(self.unexpected());
        }
        let to_real = match self.peek() {
            Some(Token::Word(name)) if name.eq_ignore_ascii_case("INTEGER") => false,
            Some(Token::Word(name)) if name.eq_ignore_ascii_case("REAL") => true,
            Some(Token::Word(name)) => {
                return Err(Error(format!("CAST to {name} is not supported")));
            }
            _ => return Err(self.unexpected()),
        };
        self.pos += 1;
        if self.peek() != Some(Token::RightParen) {
            return Err(self.unexpected());
        }
        self.pos += 1;
        let value = operand.value.map(|value| {
            if to_real {
                Num::Real(value.real())
            } else {
                Num::Int(value.integer())
            }
        });
        Node::above(value, operand.height)
    }

    /// `CASE [expr] WHEN expr THEN expr {WHEN expr THEN expr} [ELSE expr] END`.
    /// The parser is at `CASE`.
    /// The rules are from section 7 of https://www.sqlite.org/lang_expr.html:
    /// - Without a base, the result is the THEN of the first WHEN that is true.
    ///   "A NULL result is considered untrue when evaluating WHEN terms."
    /// - With a base, the base and each WHEN are the two operands of `=`,
    ///   so a NULL base or a NULL WHEN never matches.
    /// - With no match, the result is the ELSE, or NULL when there is no ELSE.
    ///
    /// SQLite 3.46.1 gives `2, NULL, 3, 2, 2, NULL, 2, 2, 5` for
    /// `SELECT CASE WHEN 1 THEN 2 END, CASE WHEN 0 THEN 2 END, CASE WHEN NULL THEN 2 ELSE 3 END,
    /// CASE WHEN - 1 THEN 2 ELSE 3 END, CASE 1 WHEN 1 THEN 2 END, CASE 1 WHEN 2 THEN 3 END,
    /// CASE NULL WHEN NULL THEN 1 ELSE 2 END, CASE 1 WHEN NULL THEN 1 ELSE 2 END,
    /// CASE 1 WHEN NULL THEN 1 WHEN 1 THEN 5 END`.
    /// It gives a syntax error for a CASE with no WHEN, for a WHEN with no THEN, for a second
    /// ELSE, for a WHEN after the ELSE and for a missing END.
    ///
    /// Each part is computed, so an error in a part that SQLite does not compute is an error here.
    ///
    /// With real values, SQLite 3.46.1 gives `5, 5, 7, real, integer` for
    /// `SELECT CASE CAST(1 AS REAL) WHEN 1 THEN 5 ELSE 6 END,
    /// CASE 1 WHEN CAST(1 AS REAL) THEN 5 ELSE 6 END,
    /// CASE CAST(7 AS REAL) / 2 WHEN 3 THEN 5 WHEN CAST(7 AS REAL) / 2 THEN 7 ELSE 6 END,
    /// typeof(CASE WHEN 1 THEN CAST(1 AS REAL) ELSE 2 END),
    /// typeof(CASE WHEN 0 THEN CAST(1 AS REAL) ELSE 2 END)`.
    /// So the base compares as a number, and the result keeps the type of its part.
    fn case(&mut self) -> Result<Node, Error> {
        self.pos += 1;
        // The height of the highest part.
        let mut below = 0;
        let base = if self.at("WHEN") {
            None
        } else {
            let base = self.expr()?;
            below = base.height;
            Some(base.value)
        };
        if !self.at("WHEN") {
            return Err(self.unexpected());
        }
        // The THEN of the first WHEN that matched.
        let mut found = None;
        while self.keyword("WHEN") {
            let when = self.expr()?;
            if !self.keyword("THEN") {
                return Err(self.unexpected());
            }
            let then = self.expr()?;
            below = below.max(when.height).max(then.height);
            let matched = match (base, when.value) {
                (None, when) => when.is_some_and(Num::truth),
                (Some(Some(base)), Some(when)) => equal(base, when),
                (Some(_), _) => false,
            };
            if matched && found.is_none() {
                found = Some(then.value);
            }
        }
        let otherwise = if self.keyword("ELSE") {
            let otherwise = self.expr()?;
            below = below.max(otherwise.height);
            otherwise.value
        } else {
            None
        };
        if !self.keyword("END") {
            return Err(self.unexpected());
        }
        Node::above(found.unwrap_or(otherwise), below)
    }

    /// `+ unary`, `- unary`, `NOT equality`, an integer literal, `NULL`, `( expr )`, a `CASE`, a `CAST` or a function call.
    /// Each recursion of the parser goes through this function.
    /// There is no real literal: the lexer gives an error for `1.5`.
    fn unary(&mut self) -> Result<Node, Error> {
        if self.depth == MAX_DEPTH {
            return Err(Error("the expression is nested too deep".to_string()));
        }
        self.depth += 1;
        let node = match self.peek() {
            Some(Token::Plus) => {
                self.pos += 1;
                let operand = self.unary()?;
                Node::above(operand.value, operand.height)?
            }
            Some(Token::Minus) => {
                self.pos += 1;
                let operand = self.unary()?;
                // A real value stays real: SQLite 3.46.1 gives `real` for
                // `typeof(- CAST(1 AS REAL))` and `-3.5` for
                // `CAST(- (CAST(7 AS REAL) / 2) AS TEXT)`.
                let value = match operand.value {
                    Some(Num::Int(v)) => {
                        let negated = v.checked_neg().map(|v| Some(Num::Int(v)));
                        self.computed(negated.ok_or_else(overflow))
                    }
                    Some(Num::Real(v)) => Some(Num::Real(-v)),
                    None => None,
                };
                Node::above(value, operand.height)?
            }
            // Each spelling of zero is the literal 0 for SQLite's parser:
            // the comment of `Node` has the queries with `0`, `00` and `(0)`.
            Some(Token::Integer(v)) => {
                self.pos += 1;
                Node {
                    value: Some(Num::Int(v)),
                    height: 1,
                    zero: v == 0,
                }
            }
            // `NOT` takes each operator of a higher row into its operand, and stops before
            // `AND` and `OR`. That is its row in the precedence table.
            // It is read here because SQLite accepts a `NOT` as the operand of each operator,
            // and the `NOT` then takes the rest of the expression in the same way.
            // SQLite 3.46.1: `SELECT - NOT 0 = 5, 1 + NOT 0 = 5, 1 = NOT 0 = 1, 3 - NOT 1 - 1`
            // gives `-1, 2, 1, 2`, so `- NOT 0 = 5` is `- (NOT (0 = 5))`.
            // `BETWEEN` and `IN` are in the row of `=`, so they are in the operand too:
            // `SELECT NOT 5 IN (1), NOT 5 BETWEEN 1 AND 1, NOT 5 NOT IN (1)` gives `1, 1, 0`,
            // and `(NOT 5) IN (1)` is 0.
            // After the operand, the next token is not an operator of a higher row,
            // so the callers of `unary` do not continue with one.
            // `NOT NULL` is NULL, `NOT 0` is 1, and `NOT` of each other value is 0.
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("NOT") => {
                self.pos += 1;
                let operand = self.equality()?;
                Node::above(
                    operand.value.map(|v| Num::Int(i64::from(!v.truth()))),
                    operand.height,
                )?
            }
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("NULL") => {
                self.pos += 1;
                Node::leaf(None)
            }
            // This arm is before the function call, because `CASE (1) WHEN ...` is not a call.
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("CASE") => self.case()?,
            Some(Token::Word(name)) if self.tokens.get(self.pos + 1) == Some(&Token::LeftParen) => {
                if name.eq_ignore_ascii_case("CAST") {
                    self.cast()?
                } else {
                    self.call(name)?
                }
            }
            // A column of a table of the `FROM`. `column` in the module `tables` has the rules.
            Some(Token::Word(name)) if !self.sources.is_empty() => self.column(name)?,
            // Parentheses add no height, and `(0)` is still the literal 0.
            Some(Token::LeftParen) => {
                self.pos += 1;
                let inner = self.expr()?;
                if self.peek() != Some(Token::RightParen) {
                    return Err(self.unexpected());
                }
                self.pos += 1;
                inner
            }
            _ => return Err(self.unexpected()),
        };
        self.depth -= 1;
        Ok(node)
    }
}

/// The two limits of a database on its `SELECT`s, and the count for the first one.
/// They are limits of this engine, for a caller that runs the SQL of a stranger. They are not
/// limits of SQLite. A new database has no limit.
#[derive(Default)]
pub struct Limits {
    /// The highest number of row combinations that the `SELECT`s of the database read.
    pub combination_limit: Option<u64>,
    /// The row combinations that the `SELECT`s of the database read so far. No statement
    /// and no script sets it back, so it adds up over each call on one database.
    combinations: u64,
    /// The highest number of rows in the result of one `SELECT`.
    pub result_row_limit: Option<usize>,
}

impl Limits {
    /// Counts the row combinations of one `SELECT` with `FROM`, before it reads them.
    /// A `SELECT` that takes the count above the limit is an error, and it reads none.
    /// The count then stays as it is.
    ///
    /// `combinations` is `None` for a number that does not fit 64 bits. Such a number is
    /// above each limit, also above the largest one, and so is a count that does not fit
    /// after the addition. A `SELECT` that reads no row combination is never an error.
    /// With no limit, the count stops at the largest number of 64 bits.
    fn count(&mut self, combinations: Option<u64>) -> Result<(), Error> {
        if combinations == Some(0) {
            return Ok(());
        }
        let total = combinations.and_then(|reads| self.combinations.checked_add(reads));
        let Some(limit) = self.combination_limit else {
            self.combinations = total.unwrap_or(u64::MAX);
            return Ok(());
        };
        match total {
            Some(total) if total <= limit => {
                self.combinations = total;
                Ok(())
            }
            _ => {
                let reads = match combinations {
                    Some(reads) => reads.to_string(),
                    None => format!("more than {}", u64::MAX),
                };
                Err(Error(format!(
                    "too many row combinations: this SELECT reads {reads}, the statements \
                     before it read {}, and the limit is {limit}",
                    self.combinations
                )))
            }
        }
    }

    /// The error for a result that has `rows` rows, when that is above the limit.
    /// A `SELECT` with `FROM` calls this before it adds a row, so its result never has more
    /// rows than the limit.
    fn result_rows(&self, rows: usize) -> Result<(), Error> {
        match self.result_row_limit {
            Some(limit) if rows > limit => {
                Err(Error(format!("the result has more than {limit} rows")))
            }
            _ => Ok(()),
        }
    }
}

/// Runs one statement on the tables of a database, with no limit, and returns its rows.
#[cfg(test)]
pub fn execute(tables: &mut Vec<Table>, sql: &str) -> Result<Vec<Vec<Value>>, Error> {
    execute_one(tables, &mut Limits::default(), sql)
}

/// Runs one statement on the tables of a database and returns its result rows.
pub fn execute_one(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
    sql: &str,
) -> Result<Vec<Vec<Value>>, Error> {
    run(tables, limits, lex(sql)?)
}

/// Runs the statements of a script in order and returns the rows of the last one.
///
/// The rules of a script are decisions of ticket #79. They are not copied from a document
/// of SQLite. Measured on SQLite 3.46.1 with one text for each call: `SELECT 3;` gives the
/// row 3, and the text `;` gives no rows and no error, so the error for a text with no
/// statement differs from SQLite. The interface of that measurement runs one statement
/// for each call, so it does not show what SQLite does with `SELECT 1;; SELECT 2`.
///
/// The text is cut at each `;`. This engine has no string literal and no comment, and a
/// statement with one of them is an error. So a script with a `;` inside one of them is
/// an error too, with another text.
///
/// - One `;` after the last statement is allowed. A text with no statement is an error.
/// - An empty statement between two `;` is an error.
/// - The script stops at the first statement that is an error, and the tables keep the
///   changes of the statements before it. The error text starts with `statement <n>: `,
///   where `<n>` counts from 1. A script with one statement gives the error of `execute`
///   with no such start, so one statement has one answer with and without the script.
///
/// A byte number in an error text is the place in the whole script.
pub fn execute_script(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
    sql: &str,
) -> Result<Vec<Vec<Value>>, Error> {
    // The first byte of each statement, and the byte after its last one.
    let mut statements = Vec::new();
    let mut start = 0;
    for (at, _) in sql.match_indices(';') {
        statements.push((start, at));
        start = at + 1;
    }
    // The text after the last `;` is a statement when it has a token.
    if !is_blank(&sql[start..]) {
        statements.push((start, sql.len()));
    }
    if statements
        .iter()
        .all(|(from, to)| is_blank(&sql[*from..*to]))
    {
        return Err(Error("the script has no statement".to_string()));
    }
    let numbered = statements.len() > 1;
    let mut rows = Vec::new();
    for (index, (start, end)) in statements.into_iter().enumerate() {
        let result = if is_blank(&sql[start..end]) {
            Err(Error("the statement is empty".to_string()))
        } else {
            lex_from(&sql[..end], start).and_then(|tokens| run(tables, limits, tokens))
        };
        rows = match result {
            Ok(rows) => rows,
            Err(error) if numbered => {
                return Err(Error(format!("statement {}: {error}", index + 1)));
            }
            Err(error) => return Err(error),
        };
    }
    Ok(rows)
}

/// Runs the tokens of one statement and returns its result rows.
/// `CREATE TABLE` and `INSERT` give no rows.
/// A statement with the keyword `FROM` outside of parentheses is a `SELECT` with `FROM`.
/// No expression of this engine has that keyword, and there is no subquery.
fn run(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
    tokens: Vec<Token<'_>>,
) -> Result<Vec<Vec<Value>>, Error> {
    let first = match tokens.first() {
        Some(Token::Word(word)) => word.to_ascii_uppercase(),
        _ => String::new(),
    };
    match first.as_str() {
        "CREATE" => {
            tables::create(tables, tokens)?;
            Ok(Vec::new())
        }
        "INSERT" => {
            tables::insert(tables, tokens)?;
            Ok(Vec::new())
        }
        _ => match tables::from_at(&tokens) {
            Some(from_at) => tables::select_from(tables, limits, tokens, from_at),
            None => {
                let row = select_row(tokens)?;
                // A `SELECT` without `FROM` reads no table, so it adds nothing to the count
                // of row combinations. Its result has one row.
                limits.result_rows(1)?;
                Ok(vec![row])
            }
        },
    }
}

/// Runs a `SELECT` without `FROM`.
#[cfg(test)]
pub fn select(sql: &str) -> Result<Vec<Value>, Error> {
    select_row(lex(sql)?)
}

/// Runs `SELECT [ALL | DISTINCT] <item> {, <item>}` and returns its one row.
/// An item is `<expr> [[AS] <alias>]`.
/// Returns an error for each other statement.
fn select_row(tokens: Vec<Token<'_>>) -> Result<Vec<Value>, Error> {
    let mut parser = Parser::new(tokens);
    if !parser.keyword("SELECT") {
        return Err(parser.unexpected());
    }
    // One row has no duplicates, so DISTINCT changes nothing.
    if !parser.keyword("ALL") {
        parser.keyword("DISTINCT");
    }
    let mut row = Vec::new();
    loop {
        row.push(parser.expr()?.value.map_or(Value::Null, Num::value));
        // The source of the limit is at `MAX_COLUMNS`.
        if row.len() > MAX_COLUMNS {
            return Err(Error("too many columns in result set".to_string()));
        }
        // The alias has no effect on the result.
        let has_as = parser.keyword("AS");
        match parser.peek() {
            Some(Token::Word(word)) if !is_keyword(word) => {
                parser.pos += 1;
            }
            _ if has_as => return Err(parser.unexpected()),
            _ => {}
        }
        if parser.peek() != Some(Token::Comma) {
            break;
        }
        parser.pos += 1;
    }
    if parser.pos < parser.tokens.len() {
        return Err(parser.unexpected());
    }
    // A result needed a value that the engine did not compute.
    if let Some(error) = parser.deferred.into_iter().next() {
        return Err(error);
    }
    Ok(row)
}

#[cfg(test)]
mod tests {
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
            run(
                "SELECT COALESCE(NULL, NULL), COALESCE(NULL, 1 / 0, - NULL), 1 + COALESCE(NULL, NULL)"
            ),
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
        for sql in [
            // SQLite gives 1 for the first three. It does not compute the second argument.
            "SELECT COALESCE(1, 9223372036854775807 + 1)",
            "SELECT COALESCE(1, abs(1))",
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
            "SELECT abs(1)",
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
            select("SELECT abs (1)").unwrap_err().to_string(),
            "unsupported syntax at Word(\"abs\")"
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
            format!("SELECT COALESCE(1, {})", product(17)),
            format!("SELECT CAST({} AS INTEGER)", product(17)),
        ] {
            assert_eq!(
                select(&sql).unwrap_err().to_string(),
                "the result is not a finite number"
            );
        }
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
            // A real literal stays an error. SQLite gives a value.
            "SELECT 1.5",
            "SELECT .5",
            "SELECT 1e5",
            "SELECT 1.",
            "SELECT CAST(1.5 AS REAL)",
            "SELECT AVG(1.5)",
            "SELECT 1.0 + CAST(1 AS REAL)",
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
            "SELECT CAST(abs(1) AS INTEGER)",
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
            run(
                "SELECT 1 + 2 < 4, 1 < 2 + 3, 2 * 3 = 6, 1 < 2 = 1, 1 = 2 < 3, 0 = 1 < 2, 2 = 1 + 1"
            ),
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
        // An error in the right operand is an error, also when the left operand decides.
        // SQLite gives 0 for the first one. The overflow is a real number there.
        for sql in [
            "SELECT 0 AND 9223372036854775807 + 1",
            "SELECT 1 OR 9223372036854775807 + 1",
            "SELECT 1 OR abs(1)",
        ] {
            assert!(select(sql).is_err(), "no error: {sql}");
        }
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
        for sql in [
            // SQLite 3.46.1 gives a value for each one up to the `iif` lines.
            // It does not compute the part with the error, or the overflow is a real number.
            "SELECT CASE WHEN 1 THEN 2 ELSE 9223372036854775807 + 1 END",
            "SELECT CASE WHEN 1 THEN 2 ELSE abs(-9223372036854775807 - 1) END",
            "SELECT CASE WHEN 1 THEN 2 WHEN abs(-9223372036854775807 - 1) THEN 3 END",
            "SELECT CASE WHEN 0 THEN abs(-9223372036854775807 - 1) ELSE 3 END",
            "SELECT CASE 1 WHEN 1 THEN 2 WHEN abs(-9223372036854775807 - 1) THEN 3 END",
            "SELECT CASE WHEN 1 THEN 2 WHEN 1 THEN 4611686018427387904 * 2 END",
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
            "SELECT 1 ORDER BY 1",
            "SELECT 1 LIMIT 1",
            "SELECT 1; SELECT 2",
            "SELECT 1;",
            "SELECT 'a'",
            "SELECT 1.5",
            "SELECT 1e5",
            "SELECT 0x10",
            "SELECT a",
            "SELECT abs(1)",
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
            let chain =
                |terms: usize| format!("SELECT {}", vec!["1"; terms].join(&format!(" {op} ")));
            assert!(select(&chain(1000)).is_ok(), "{op}");
            assert_eq!(select(&chain(1001)).unwrap_err().to_string(), TOO_HIGH);
        }
        let is_null = |count: usize| format!("SELECT 1{}", " IS NULL".repeat(count));
        assert_eq!(run(&is_null(999)), ints(&[0]));
        assert_eq!(select(&is_null(1000)).unwrap_err().to_string(), TOO_HIGH);
    }

    // The comment of `Node` has the answers of SQLite 3.46.1 for these statements.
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
            // A subquery and a table-valued right side.
            "SELECT 1 IN (SELECT 1)",
            "SELECT 1 NOT IN (SELECT 1)",
            // A row value.
            "SELECT (1, 2) IN ((1, 2))",
            "SELECT (1, 2) BETWEEN (0, 0) AND (3, 3)",
            // The function `abs` is not built.
            "SELECT 1 IN (1, abs(-9223372036854775807 - 1))",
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

    // Each comparison operator on the two sides. The comment of `Node` has the answers of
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
}
