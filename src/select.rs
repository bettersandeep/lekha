//! Parses expressions, runs statements, and reads a `SELECT` without `FROM`.
//! The modules `tables`, `index`, `remove`, `subquery` and `transaction` have the rest.
//!
//! The parser reads the tokens of a statement one time and gives a tree: the module `tree`.
//! It computes no value. The module `rules` checks a tree, and `compute` computes its value.
//! A `CASE`, `COALESCE` and a list of `IN` compute their parts up to the one that decides, as
//! SQLite does. The module `compute` has the rules.
//! A `CAST` is not a function call. Its supported target types are `INTEGER` and `REAL`.
//! An expression has an integer or a real value: `Num`. A table also holds text: `Cell`.
//! Measurements: `docs/sqlite-measurements.md`, section `mod select`.

use crate::lexer::{Token, is_blank, lex, lex_from};
use crate::{Error, Value};

mod aggregate;
mod compute;
mod group;
mod index;
mod keywords;
mod limit;
mod order;
mod remove;
mod rules;
mod subquery;
mod tables;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
mod transaction;
mod tree;
mod value;

use compute::Compute;
use keywords::is_keyword;
pub use tables::Table;
pub use transaction::Transaction;
use tree::{After, Expr, Function, Id, Start, Tree};
use value::Cell;

/// ponytail: a fixed limit on nested parentheses and unary operators.
/// Deeper input is an error and not a stack overflow.
/// This is the engine's own limit on the recursion of the parser. It is not a limit of SQLite,
/// and it is not the height that `MAX_EXPR_HEIGHT` bounds.
/// Raise the limit if real queries need it.
/// Measurements: `docs/sqlite-measurements.md`, section `MAX_DEPTH`.
const MAX_DEPTH: usize = 100;

/// The highest number of result columns of a SELECT.
/// https://www.sqlite.org/limits.html: "The default setting for SQLITE_MAX_COLUMN is 2000",
/// and it bounds "the number of columns in the result set of a SELECT statement".
/// Measurements: `docs/sqlite-measurements.md`, section `MAX_COLUMNS`.
const MAX_COLUMNS: usize = 2000;

/// The highest number of arguments of a function call.
/// https://www.sqlite.org/limits.html, SQLITE_MAX_FUNCTION_ARG: "the default was raised to 1000
/// beginning with SQLite version 3.48.0 (2025-01-14)".
/// The value is from the document only.
/// Measurements: `docs/sqlite-measurements.md`, section `MAX_FUNCTION_ARGS`.
const MAX_FUNCTION_ARGS: usize = 1000;

/// The highest height of an expression tree.
/// https://www.sqlite.org/limits.html: "The SQLITE_MAX_EXPR_DEPTH parameter determines the
/// maximum expression tree depth" and "The current implementation has a default value of 1000."
/// `Shape` in the module `rules` has the rules for the height.
const MAX_EXPR_HEIGHT: usize = 1000;

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    pos: usize,
    /// The number of `unary` calls that are in progress. A `NOT` is one of them.
    depth: usize,
    /// The expressions that the parser read.
    tree: Tree<'a>,
    /// The tables of the `FROM`. It is empty when the statement has no `FROM`, and a name
    /// is then no column.
    sources: Vec<tables::Source<'a>>,
    /// The tables of the database, for the `FROM` of a subquery. `None` in a statement
    /// where a subquery is an error: each statement that is not a `SELECT`.
    database: Option<&'a [Table]>,
    /// The subqueries of the expressions, in the order of the tokens.
    subqueries: Vec<subquery::Subquery<'a>>,
    /// In a subquery that can name a column of the query around it: the tables of the
    /// `FROM` of that query. `outer_used` has the columns of them that this query names.
    outer: Vec<tables::Source<'a>>,
    outer_used: Vec<usize>,
    /// The height of the highest expression that `checked` read, and the highest sum of
    /// such a height and `inside`. The module `subquery` has the rule of SQLite for them.
    height: usize,
    load: usize,
    /// The highest `load` of the subqueries of the expression that `checked` reads now.
    inside: usize,
}

impl<'a> Parser<'a> {
    fn new(tokens: Vec<Token<'a>>) -> Self {
        Parser {
            tokens,
            pos: 0,
            depth: 0,
            tree: Tree::default(),
            sources: Vec::new(),
            database: None,
            subqueries: Vec::new(),
            outer: Vec::new(),
            outer_used: Vec::new(),
            height: 0,
            load: 0,
            inside: 0,
        }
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

    /// Adds an expression that does not start with an operand to the tree.
    fn start(&mut self, start: Start<'a>) -> Id {
        self.tree.add(Expr::Start(start))
    }

    /// Adds an operator after its left operand `left` to the tree.
    fn after(&mut self, left: Id, rest: After<'a>) -> Id {
        self.tree.add(Expr::After { left, rest })
    }

    /// Stops the parser with the error `error`, and gives the place as an expression.
    /// `parts` are the expressions that the parse function read and that are in no other
    /// expression. The parser is then at the end of the tokens, so each parse function that
    /// is in progress reads no token more and returns.
    fn stop(&mut self, parts: Vec<Id>, error: Error) -> Id {
        self.pos = self.tokens.len();
        self.start(Start::Broken {
            parts,
            error: error.0,
            name: false,
        })
    }

    /// The place of a name that is no column, with the error `error`. The parser reads on
    /// after it: SQLite reads the names after its parser, and its parser drops the operands of
    /// an `AND` with the literal 0 and the left operand of `IN ()`. The module `rules` gives the
    /// error in each other place. Measurements: `docs/sqlite-measurements.md`, `Parser::and`.
    fn no_column(&mut self, error: Error) -> Id {
        self.start(Start::Broken {
            parts: Vec::new(),
            error: error.0,
            name: true,
        })
    }

    /// Stops the parser at a token that the grammar does not permit here. `stop` has `parts`.
    fn stop_unexpected(&mut self, parts: Vec<Id>) -> Id {
        let error = self.unexpected();
        self.stop(parts, error)
    }

    /// Reads one expression and checks the rules of the module `rules` on its tree.
    /// The error is the first one of the expression in the order of the tokens.
    /// `no_aggregates` is true when an aggregate function is an error: `rules::check` has it.
    fn checked(&mut self, no_aggregates: bool) -> Result<Id, Error> {
        self.inside = 0;
        let id = self.expr();
        let height = rules::check(&self.tree, id, no_aggregates)?;
        self.measured(height)?;
        Ok(id)
    }

    /// `and {OR and}`
    /// The precedence of the operators is the table in section 2 of
    /// https://www.sqlite.org/lang_expr.html, and operators of one row group from left to right.
    /// The three-valued logic is from https://www.sqlite.org/nulls.html. A value is true when
    /// it is not 0 and not NULL. The right operand is computed, but in a condition of a `CASE`.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::expr`.
    fn expr(&mut self) -> Id {
        let mut left = self.and();
        while self.keyword("OR") {
            let right = self.and();
            left = self.after(left, After::Or(right));
        }
        left
    }

    /// `equality {AND equality}`
    /// There is no level for `NOT` between this one and `equality`.
    /// A `NOT` is read in `unary`, and the comment there says why.
    /// An `AND` with the integer literal 0 as an operand is the literal 0 for SQLite's parser,
    /// with height 1. The module `rules` has that rule.
    /// Measurements: `docs/sqlite-measurements.md`, sections `Parser::and` and `Shape`.
    fn and(&mut self) -> Id {
        let mut left = self.equality();
        while self.keyword("AND") {
            let right = self.equality();
            left = self.after(left, After::And(right));
        }
        left
    }

    /// `comparison {(= | == | <> | !=) comparison | IS [NOT] NULL
    /// | [NOT] BETWEEN equality AND comparison | [NOT] IN ( [expr {, expr}] | select )}`
    /// `IS`, `BETWEEN` and `IN` are in the row of `=`, and the row groups from left to right.
    /// `IS NULL` and `IS NOT NULL` give 1 or 0, and never NULL. Each other right side of `IS`
    /// is an error here, also a `NULL` with an operator of a higher row after it.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::equality`.
    fn equality(&mut self) -> Id {
        let mut left = self.comparison();
        loop {
            if let Some(op @ (Token::Equal | Token::NotEqual)) = self.peek() {
                self.pos += 1;
                let right = self.comparison();
                left = self.after(left, After::Comparison(op, right));
            } else if self.keyword("IS") {
                let not = self.keyword("NOT");
                if !self.keyword("NULL") || self.at_higher_row() {
                    let error = "IS with a right side that is not NULL is not supported";
                    return self.stop(vec![left], Error(error.to_string()));
                }
                left = self.after(left, After::IsNull { not });
            } else {
                // `NOT BETWEEN` and `NOT IN`. Each other `NOT` after an operand is not read
                // here, so `1 NOT NULL` stays an error.
                let not = usize::from(self.at("NOT"));
                if self.word_at(not, "BETWEEN") {
                    self.pos += not + 1;
                    left = self.between(left, not == 1);
                } else if self.word_at(not, "IN") {
                    self.pos += not + 1;
                    left = self.in_list(left, not == 1);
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
                    left = self.term_rest(left);
                    left = self.sum_rest(left);
                    left = self.comparison_rest(left);
                } else {
                    return left;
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
    /// Section 6 of https://www.sqlite.org/lang_expr.html: it is `x >= y AND x <= z`, so the
    /// result is the three-valued `AND` of the two comparisons. `NOT BETWEEN` is its `NOT`.
    /// `y` takes each operator above the logical `AND`, and `z` those above the row of `=`.
    /// The height is the height of `x` plus 1. A `BETWEEN` in `y` counts for `MAX_DEPTH`.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::between`.
    fn between(&mut self, x: Id, not: bool) -> Id {
        if self.depth == MAX_DEPTH {
            return self.stop(vec![x], too_deep());
        }
        self.depth += 1;
        let low = self.equality();
        self.depth -= 1;
        if !self.keyword("AND") {
            return self.stop_unexpected(vec![x, low]);
        }
        let high = self.comparison();
        let between = self.after(x, After::Between { low, high });
        if not {
            self.after(between, After::Not)
        } else {
            between
        }
    }

    /// The rest of `x [NOT] IN ( [expr {, expr}] )`. The parser is after `IN`.
    /// The result is the matrix of section 8 of https://www.sqlite.org/lang_expr.html.
    /// A list in parentheses and a subquery are supported: `Parser::in_select` has the subquery.
    /// An empty list does not need its left operand, and an element that is equal decides:
    /// `Compute::in_list` stops there, and removes the errors that the result does not need.
    /// Measurements and the heights: `docs/sqlite-measurements.md`, section `Parser::in_list`.
    fn in_list(&mut self, x: Id, not: bool) -> Id {
        if self.peek() != Some(Token::LeftParen) {
            let error = "IN with a right side that is not a list in parentheses is not supported";
            return self.stop(vec![x], Error(error.to_string()));
        }
        self.pos += 1;
        if self.at("SELECT") {
            return self.in_select(x, not);
        }
        if self.peek() == Some(Token::RightParen) {
            self.pos += 1;
            return self.after(x, After::EmptyIn { not });
        }
        let mut list = Vec::new();
        loop {
            list.push(self.expr());
            match self.peek() {
                Some(Token::Comma) => self.pos += 1,
                Some(Token::RightParen) => break,
                _ => {
                    list.insert(0, x);
                    return self.stop_unexpected(list);
                }
            }
        }
        self.pos += 1;
        // SQLite reads a list of one subquery as that subquery: `x IN ( ( <select> ) )`.
        let one = match list[..] {
            [only] => self.in_one_subquery(x, only),
            _ => None,
        };
        let inside = match one {
            Some(inside) => inside,
            None => self.after(x, After::In { list }),
        };
        if not {
            self.after(inside, After::Not)
        } else {
            inside
        }
    }

    /// `sum {(< | <= | > | >=) sum}`
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::comparison`.
    fn comparison(&mut self) -> Id {
        let left = self.sum();
        self.comparison_rest(left)
    }

    /// The operators of `comparison` after the left operand `left`.
    fn comparison_rest(&mut self, mut left: Id) -> Id {
        while let Some(
            op @ (Token::Less | Token::LessEqual | Token::Greater | Token::GreaterEqual),
        ) = self.peek()
        {
            self.pos += 1;
            let right = self.sum();
            left = self.after(left, After::Comparison(op, right));
        }
        left
    }

    /// `term {(+ | -) term}`
    fn sum(&mut self) -> Id {
        let left = self.term();
        self.sum_rest(left)
    }

    /// The operators of `sum` after the left operand `left`.
    fn sum_rest(&mut self, mut left: Id) -> Id {
        while let Some(op @ (Token::Plus | Token::Minus)) = self.peek() {
            self.pos += 1;
            let right = self.term();
            left = self.after(left, After::Arithmetic(op, right));
        }
        left
    }

    /// `unary {(* | / | %) unary}`
    fn term(&mut self) -> Id {
        let left = self.unary();
        self.term_rest(left)
    }

    /// The operators of `term` after the left operand `left`.
    fn term_rest(&mut self, mut left: Id) -> Id {
        while let Some(op @ (Token::Star | Token::Slash | Token::Percent)) = self.peek() {
            self.pos += 1;
            let right = self.unary();
            left = self.after(left, After::Arithmetic(op, right));
        }
        left
    }

    /// A function call. The parser is at the name, and the next token is `(`.
    /// `COALESCE ( expr , expr {, expr} )`, `NULLIF ( expr , expr )` and
    /// `ABS ( [ALL | DISTINCT] expr )` are from https://www.sqlite.org/lang_corefunc.html.
    /// `COUNT ( * )` and `(COUNT | MIN | MAX | SUM | AVG) ( [ALL | DISTINCT] expr )` are from
    /// https://www.sqlite.org/lang_aggfunc.html. Without FROM, each aggregate sees one value.
    /// With FROM, the module `aggregate` computes them over the row combinations.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::call`.
    fn call(&mut self, name: &'a str) -> Id {
        let Some(function) = Function::named(name) else {
            return self.stop_unexpected(Vec::new());
        };
        self.pos += 2;
        let mut distinct = false;
        if function.is_aggregate() {
            // The number of rows.
            if function == Function::Count
                && self.tokens[self.pos..].starts_with(&[Token::Star, Token::RightParen])
            {
                self.pos += 2;
                return self.start(Start::CountStar { name });
            }
            // Without FROM, one value has no duplicates, so DISTINCT changes nothing there.
            if !self.keyword("ALL") {
                distinct = self.keyword("DISTINCT");
            }
        } else if function == Function::Abs {
            // `abs()` is a call with no argument, and `rules` has its error.
            if self.peek() == Some(Token::RightParen) {
                self.pos += 1;
                return self.start(Start::Call {
                    name,
                    function,
                    args: Vec::new(),
                    distinct,
                });
            }
            // SQLite reads `ALL` and `DISTINCT` in front of the argument, with no effect.
            if !self.keyword("ALL") {
                self.keyword("DISTINCT");
            }
        }
        // `rules` has the errors for the number of arguments, and for an aggregate function
        // where it is an error.
        let mut args = Vec::new();
        loop {
            args.push(self.expr());
            match self.peek() {
                Some(Token::Comma) => self.pos += 1,
                Some(Token::RightParen) => {
                    self.pos += 1;
                    break;
                }
                // The place is an argument, so that the call is around it in the tree.
                _ => {
                    args.push(self.stop_unexpected(Vec::new()));
                    break;
                }
            }
        }
        self.start(Start::Call {
            name,
            function,
            args,
            distinct,
        })
    }

    /// `CAST ( expr AS (INTEGER | REAL) )`. The parser is at `CAST`, and the next token is `(`.
    /// The syntax is from https://www.sqlite.org/lang_expr.html#castexpr.
    /// A cast of NULL is NULL, and a cast of an integer to INTEGER returns it without change.
    /// `Num::integer` has the rule for a cast of a real number to INTEGER.
    /// Each other type name, and no type name, is an error here. SQLite accepts them.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::cast`.
    fn cast(&mut self) -> Id {
        self.pos += 2;
        let operand = self.expr();
        if !self.keyword("AS") {
            return self.stop_unexpected(vec![operand]);
        }
        let to_real = match self.peek() {
            Some(Token::Word(name)) if name.eq_ignore_ascii_case("INTEGER") => false,
            Some(Token::Word(name)) if name.eq_ignore_ascii_case("REAL") => true,
            Some(Token::Word(name)) => {
                let error = Error(format!("CAST to {name} is not supported"));
                return self.stop(vec![operand], error);
            }
            _ => return self.stop_unexpected(vec![operand]),
        };
        self.pos += 1;
        if self.peek() != Some(Token::RightParen) {
            return self.stop_unexpected(vec![operand]);
        }
        self.pos += 1;
        self.start(Start::Cast { operand, to_real })
    }

    /// `CASE [expr] WHEN expr THEN expr {WHEN expr THEN expr} [ELSE expr] END`.
    /// The parser is at `CASE`. The rules are from section 7 of
    /// https://www.sqlite.org/lang_expr.html: the THEN of the first WHEN that is true, or that
    /// is equal to the base, and the ELSE or NULL with no match. A NULL never matches.
    /// As in SQLite, only the parts up to the branch that it takes, and that branch, are computed.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::case`.
    fn case(&mut self) -> Id {
        self.pos += 1;
        // The parts that the parser read, in the order of the tokens, for `stop`.
        let mut parts = Vec::new();
        let base = if self.at("WHEN") {
            None
        } else {
            let base = self.expr();
            parts.push(base);
            Some(base)
        };
        if !self.at("WHEN") {
            return self.stop_unexpected(parts);
        }
        let mut whens = Vec::new();
        while self.keyword("WHEN") {
            let when = self.expr();
            parts.push(when);
            if !self.keyword("THEN") {
                return self.stop_unexpected(parts);
            }
            let then = self.expr();
            parts.push(then);
            whens.push((when, then));
        }
        let otherwise = if self.keyword("ELSE") {
            let otherwise = self.expr();
            parts.push(otherwise);
            Some(otherwise)
        } else {
            None
        };
        if !self.keyword("END") {
            return self.stop_unexpected(parts);
        }
        self.start(Start::Case {
            base,
            whens,
            otherwise,
        })
    }

    /// `+ unary`, `- unary`, `NOT equality`, an integer literal, a real literal, `NULL`,
    /// `( expr )`, a `CASE`, a `CAST`, a function call, `( select )` or `EXISTS ( select )`.
    /// Each recursion of the parser goes through this function.
    /// A string literal is an error here: `text in an expression is not supported`.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::unary`.
    fn unary(&mut self) -> Id {
        if self.depth == MAX_DEPTH {
            return self.stop(Vec::new(), too_deep());
        }
        self.depth += 1;
        let id = match self.peek() {
            Some(Token::Plus) => {
                self.pos += 1;
                let operand = self.unary();
                self.start(Start::Plus(operand))
            }
            // A real value stays real: SQLite 3.46.1 gives `real` for
            // `typeof(- CAST(1 AS REAL))` and `-3.5` for
            // `CAST(- (CAST(7 AS REAL) / 2) AS TEXT)`.
            Some(Token::Minus) => {
                self.pos += 1;
                let operand = self.unary();
                self.start(Start::Minus(operand))
            }
            Some(Token::Integer(v)) => {
                self.pos += 1;
                self.start(Start::Integer(v))
            }
            Some(Token::Real(v)) => {
                self.pos += 1;
                self.start(Start::Real(v))
            }
            // A string literal is a value only as a whole value of the `VALUES` of an
            // `INSERT`, and `Parser::value_lists` reads it there. SQLite gives a value here.
            Some(Token::Text(_)) => return self.stop(Vec::new(), value::text_in_expression()),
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
                let operand = self.equality();
                self.start(Start::Not(operand))
            }
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("NULL") => {
                self.pos += 1;
                self.start(Start::Null)
            }
            // This arm is before the function call, because `CASE (1) WHEN ...` is not a call.
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("CASE") => self.case(),
            // `EXISTS ( <select> )` is not a call. The module `subquery` has it.
            Some(Token::Word(word)) if word.eq_ignore_ascii_case("EXISTS") => self.exists(),
            Some(Token::Word(name)) if self.tokens.get(self.pos + 1) == Some(&Token::LeftParen) => {
                if name.eq_ignore_ascii_case("CAST") {
                    self.cast()
                } else {
                    self.call(name)
                }
            }
            // A column of a table of the `FROM`, or of the `FROM` of the query around a
            // subquery. `column` in the module `tables` has the rules.
            Some(Token::Word(name)) if !self.sources.is_empty() || !self.outer.is_empty() => {
                self.column(name)
            }
            // A name with no table: no column. SQLite gives "no such column: <name>", and
            // the error here is the one of a token that the grammar does not permit, at the
            // name. `<name> . <name>` is one name.
            Some(Token::Word(name)) if !is_keyword(name) => {
                let error = self.unexpected();
                self.pos += 1;
                if self.peek() == Some(Token::Dot)
                    && matches!(self.tokens.get(self.pos + 1), Some(Token::Word(word)) if !is_keyword(word))
                {
                    self.pos += 2;
                }
                self.no_column(error)
            }
            // A subquery as an operand: `( <select> )`. The module `subquery` has it.
            Some(Token::LeftParen) if self.word_at(1, "SELECT") => {
                self.pos += 1;
                self.operand_select()
            }
            // Parentheses are not in the tree: they add no height, and `(0)` is still the
            // literal 0.
            Some(Token::LeftParen) => {
                self.pos += 1;
                let inner = self.expr();
                if self.peek() != Some(Token::RightParen) {
                    return self.stop_unexpected(vec![inner]);
                }
                self.pos += 1;
                inner
            }
            _ => return self.stop_unexpected(Vec::new()),
        };
        self.depth -= 1;
        id
    }
}

/// The error for an expression that is nested deeper than `MAX_DEPTH`.
fn too_deep() -> Error {
    Error("the expression is nested too deep".to_string())
}

/// The three limits of a database, and the counts for the limit of row combinations and for
/// the limit of work. They are limits of this engine, for a caller that runs the SQL of a
/// stranger. They are not limits of SQLite. A new database has no limit.
#[derive(Default)]
pub struct Limits {
    /// The highest number of row combinations that the `SELECT`s of the database read.
    pub combination_limit: Option<u64>,
    /// The row combinations that the `SELECT`s of the database read so far. No statement
    /// that works and no script sets it back, so it adds up over each call on one database.
    /// A statement that is an error adds nothing: `run` has the rule.
    combinations: u64,
    /// The highest number of rows in the result of one `SELECT`. The rows of a subquery are
    /// not counted.
    pub result_row_limit: Option<usize>,
    /// The highest number of units of work of the statements of the database. `work` has the
    /// rule, and `README.md`, section "The limits", has the units of each statement.
    pub work_limit: Option<u64>,
    /// The units of work of the statements of the database so far. It adds up as
    /// `combinations` does, and a statement that is an error adds nothing.
    work: u64,
    /// The units of work of the statements before the one that runs: `run` sets it. The error
    /// of the work limit gives the two numbers.
    work_before: u64,
}

impl Limits {
    /// Counts the row combinations of one run of a `SELECT` with `FROM`, before it reads them:
    /// the statement, or one run of a subquery. A run that takes the count above the limit is
    /// an error, and it reads none. `run` then sets the count back to the number of before the
    /// statement. `combinations` is `None` for a number that does not fit 64 bits. Such a number
    /// is above each limit, also above the largest one, and so is a count that does not fit after
    /// the addition. A `SELECT` that reads no row combination is never an error.
    /// With no limit, the count stops at the largest number of 64 bits.
    /// Each row combination is one unit of work too. The limit of row combinations is checked
    /// first, so its error comes before the error of the work limit.
    fn count(&mut self, combinations: Option<u64>) -> Result<(), Error> {
        if combinations == Some(0) {
            return Ok(());
        }
        let total = combinations.and_then(|reads| self.combinations.checked_add(reads));
        let counted = match (self.combination_limit, total) {
            (None, total) => total.unwrap_or(u64::MAX),
            (Some(limit), Some(total)) if total <= limit => total,
            (Some(limit), _) => {
                let reads = match combinations {
                    Some(reads) => reads.to_string(),
                    None => format!("more than {}", u64::MAX),
                };
                return Err(Error(format!(
                    "too many row combinations: this SELECT reads {reads}, the statements \
                     before it read {}, and the limit is {limit}",
                    self.combinations
                )));
            }
        };
        self.work(combinations)?;
        self.combinations = counted;
        Ok(())
    }

    /// Counts `units` units of work of the statement that runs, before it does them. A count
    /// above the work limit is an error that names the limit, and it adds nothing: the
    /// statement then stops, and `run` sets the count back to the number of before the
    /// statement. `units` is `None` for a number that does not fit 64 bits, and such a number
    /// is above each limit. With no limit, the count stops at the largest number of 64 bits.
    pub(super) fn work(&mut self, units: Option<u64>) -> Result<(), Error> {
        let total = units.and_then(|units| self.work.checked_add(units));
        let Some(limit) = self.work_limit else {
            self.work = total.unwrap_or(u64::MAX);
            return Ok(());
        };
        match total {
            Some(total) if total <= limit => {
                self.work = total;
                Ok(())
            }
            _ => {
                let before = self.work_before.min(self.work);
                let needs = units.and_then(|units| (self.work - before).checked_add(units));
                let needs = match needs {
                    Some(needs) => format!("{needs} units of work or more"),
                    None => format!("more than {} units of work", u64::MAX),
                };
                Err(Error(format!(
                    "too much work: this statement needs {needs}, the statements before it did \
                     {before}, and the work limit is {limit}"
                )))
            }
        }
    }

    /// The units of work of a change that writes `entries` entries into the undo log: the
    /// entries with an open transaction, and none with no open transaction.
    pub(super) fn logged(transaction: &Transaction, entries: usize) -> usize {
        if transaction.is_open() { entries } else { 0 }
    }
}

/// A number of units of work for `Limits::work`. `None`, a number that did not fit, stays
/// `None`.
fn units(count: Option<usize>) -> Option<u64> {
    count.and_then(|count| u64::try_from(count).ok())
}

impl Limits {
    /// The error for a result that has `rows` rows, when that is above the limit.
    /// A `SELECT` with `FROM` and no `LIMIT` calls this before it adds a row, so its result
    /// never has more rows than the limit. With a `LIMIT`, `Plan::run` calls it for the rows
    /// after the cut. A subquery does not call it: `Compute::result_rows` has the rule.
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

/// Runs one statement on the tables of a database, outside of a transaction, and returns
/// its rows. A transaction that a `BEGIN` here starts ends with the call, and the tables
/// keep its changes. The tests use it, and `Database` uses `execute_statement`.
#[cfg(test)]
pub fn execute_one(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
    sql: &str,
) -> Result<Vec<Vec<Value>>, Error> {
    execute_statement(tables, limits, &mut Transaction::default(), sql)
}

/// Runs one statement on the tables of a database and returns its result rows.
/// `transaction` is the open transaction of the database, when it has one.
pub fn execute_statement(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
    transaction: &mut Transaction,
    sql: &str,
) -> Result<Vec<Vec<Value>>, Error> {
    run(tables, limits, transaction, lex(sql)?)
}

/// Runs the statements of a script in order and returns the rows of the last one.
/// The rules of a script are decisions of ticket #79, and `Database::execute_script` has them.
/// The text is cut at each `;`, also inside a string literal or a comment, and such a script
/// is an error. A byte number in an error text is the place in the whole script.
/// A transaction can cover more than one statement, and an error does not end it, as in SQLite.
/// Measurements: `docs/sqlite-measurements.md`, section `execute_script`.
pub fn execute_script(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
    transaction: &mut Transaction,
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
            lex_from(&sql[..end], start).and_then(|tokens| run(tables, limits, transaction, tokens))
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
/// A statement that is an error adds nothing to the count of row combinations and to the
/// count of work: each count goes back to the number of before the statement, also when a
/// subquery or the `SELECT` of an `INSERT` counted before the error. This is a rule of this
/// engine, not of SQLite.
fn run(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<Vec<Vec<Value>>, Error> {
    let before = (limits.combinations, limits.work);
    limits.work_before = limits.work;
    let result = statement(tables, limits, transaction, tokens);
    if result.is_err() {
        (limits.combinations, limits.work) = before;
    }
    result
}

/// The work of `run`. Only a `SELECT` gives rows. The first word says which statement it is.
/// A `SELECT` with the keyword `FROM` outside of parentheses is a `SELECT` with `FROM`.
/// No expression of this engine has that keyword outside of the parentheses of a subquery.
fn statement(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<Vec<Vec<Value>>, Error> {
    let first = match tokens.first() {
        Some(Token::Word(word)) => word.to_ascii_uppercase(),
        _ => String::new(),
    };
    // `BEGIN`, `COMMIT`, `END` and `ROLLBACK` go to the module `transaction`.
    if transaction::is_transaction(&first) {
        transaction::run(tables, limits, transaction, tokens)?;
        return Ok(Vec::new());
    }
    // `CREATE INDEX` and `CREATE UNIQUE INDEX` go to the module `index`.
    let index = matches!(
        tokens.get(1),
        Some(Token::Word(word))
            if word.eq_ignore_ascii_case("INDEX") || word.eq_ignore_ascii_case("UNIQUE")
    );
    match first.as_str() {
        // Each statement that changes stored data records its undo entry in an open
        // transaction: `transaction::Undo` has the rule. It counts its work, with the entry,
        // before it changes anything: `Limits::work`.
        "CREATE" if index => {
            index::create_index(tables, limits, transaction, tokens)?;
            Ok(Vec::new())
        }
        "CREATE" => {
            tables::create(tables, limits, transaction, tokens)?;
            Ok(Vec::new())
        }
        "INSERT" => {
            tables::insert(tables, limits, transaction, tokens)?;
            Ok(Vec::new())
        }
        "DROP" => {
            remove::drop(tables, limits, transaction, tokens)?;
            Ok(Vec::new())
        }
        "DELETE" => {
            remove::delete(tables, limits, transaction, tokens)?;
            Ok(Vec::new())
        }
        // A `SELECT` without `FROM` reads no table, so it adds only the row combinations of
        // its subqueries to the count. Its result has one row.
        _ => tables::select_from(tables, limits, tokens),
    }
}

/// Runs the `SELECT` of an `INSERT` and gives its rows.
/// It is each `SELECT` that the engine runs, and the limits of the database count it.
/// `columns` gets the number of result columns before a value is computed, a row is read or
/// a limit is counted. Its error is the error of SQLite for a wrong number of values.
/// Measurements: `docs/sqlite-measurements.md`, section `insert`.
fn query<'a>(
    tables: &'a [Table],
    limits: &mut Limits,
    tokens: Vec<Token<'a>>,
    columns: &dyn Fn(usize) -> Result<(), Error>,
) -> Result<Vec<Vec<Cell>>, Error> {
    tables::select_cells(tables, limits, tokens, columns)
}

/// Runs a `SELECT` without `FROM` on a database with no table, and gives its one row.
#[cfg(test)]
pub fn select(sql: &str) -> Result<Vec<Value>, Error> {
    let rows = tables::select_from(&[], &mut Limits::default(), lex(sql)?)?;
    let none = || Error("the SELECT gave no row".to_string());
    rows.into_iter().next().ok_or_else(none)
}

/// The parts of a `SELECT` without `FROM` that `Parser::items_without_from` read.
struct WithoutFrom {
    items: Vec<Id>,
    having: Option<Id>,
    limit: Option<limit::Limit>,
}

impl<'a> Parser<'a> {
    /// Reads `SELECT [ALL | DISTINCT] <item> {, <item>} [HAVING <expr>] [ORDER BY <terms>]
    /// [LIMIT <limit>]`, a `SELECT` without `FROM`, to the end of the statement. An item is
    /// `<expr> [[AS] <alias>]`, and the modules `group`, `order` and `limit` have the rest.
    /// Gives the items, the `HAVING` and the `LIMIT`. `columns` gets the number of items
    /// after the statement is parsed to its end. A `GROUP BY` is an error here.
    /// Returns an error for each other statement.
    fn items_without_from(
        &mut self,
        columns: &dyn Fn(usize) -> Result<(), Error>,
    ) -> Result<WithoutFrom, Error> {
        if !self.keyword("SELECT") {
            return Err(self.unexpected());
        }
        // One row has no duplicates, so DISTINCT changes nothing.
        if !self.keyword("ALL") {
            self.keyword("DISTINCT");
        }
        let mut items = Vec::new();
        let mut names = Vec::new();
        loop {
            items.push(self.checked(false)?);
            // The source of the limit is at `MAX_COLUMNS`.
            if items.len() > MAX_COLUMNS {
                return Err(Error("too many columns in result set".to_string()));
            }
            // The alias has no effect on the values of the result.
            let has_as = self.keyword("AS");
            names.push(match self.peek() {
                Some(Token::Word(word)) if !is_keyword(word) => {
                    self.pos += 1;
                    Some(word)
                }
                _ if has_as => return Err(self.unexpected()),
                _ => None,
            });
            if self.peek() != Some(Token::Comma) {
                break;
            }
            self.pos += 1;
        }
        let outputs = tables::Output::of_items(&items, names);
        let aggregate = items
            .iter()
            .any(|id| !aggregate::find(&self.tree, *id).aggregates.is_empty());
        let having = self.having(aggregate)?;
        // The result has one row, so an `ORDER BY` changes no result. Its terms are checked.
        let order = self.order_by(&outputs)?;
        let limit = self.limit()?;
        if self.pos < self.tokens.len() {
            return Err(self.unexpected());
        }
        columns(items.len())?;
        order::terms(&self.tree, &order, &outputs, false)?;
        Ok(WithoutFrom {
            items,
            having,
            limit,
        })
    }
}
