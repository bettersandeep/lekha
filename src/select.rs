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

mod keywords;
mod tables;
#[cfg(test)]
mod tests;
mod value;

use keywords::is_keyword;
pub use tables::Table;
use value::{Node, Num, apply, compare, equal, overflow};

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
