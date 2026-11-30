//! Computes the value of an expression tree for one row.
//!
//! `None` is the SQL NULL.
//! Each function argument and each part of a `CASE` is computed, so an error in one of them
//! is an error for the statement. SQLite does not compute each of them.
//! The module `rules` checks a tree before its first value is computed.
//! The comment of each parse function of `Parser` names the section of
//! `docs/sqlite-measurements.md` with the measurements of the values of its expression.

use super::Limits;
use super::subquery::Subquery;
use super::tree::{After, Expr, Function, Id, Start, Tree};
use super::value::{Cell, Deferred, Num, apply, compare, equal, overflow};
use crate::Error;
use crate::lexer::Token;

/// The state of the computation of the expressions of one statement.
pub(super) struct Compute<'t, 'a> {
    tree: &'t Tree<'a>,
    /// The row that the columns have their values from: the rows of the tables of the
    /// `FROM`, one after the other. It is empty when the statement has no `FROM`.
    pub(super) row: Vec<Cell>,
    /// The errors of arithmetic that no result needed so far.
    pub(super) deferred: Deferred,
    /// The operators above the left operands that are in work, for each `value` that runs.
    chain: Vec<&'t After<'a>>,
    /// `None` in a statement without `FROM`: an aggregate function sees one value there.
    /// In a `SELECT` with `FROM` it has the value of each aggregate function that the module
    /// `aggregate` computed, and an aggregate function with no value here is an error.
    pub(super) aggregates: Option<Vec<(Id, Option<Num>)>>,
    /// The limits of the database. `None` in a statement that is not a `SELECT`: it counts
    /// no row combination and no result row, and a subquery is an error there.
    pub(super) limits: Option<&'t mut Limits>,
    /// True for the run of a statement, and false for the run of a subquery: the limit of
    /// result rows counts only the rows of the result of a statement.
    pub(super) result_limit: bool,
    /// The subqueries of the statement: the list of its parser.
    pub(super) subqueries: &'t [Subquery<'a>],
    /// The row of the query around this one, when this one is a subquery.
    pub(super) outer: &'t [Cell],
}

impl<'t, 'a> Compute<'t, 'a> {
    pub(super) fn new(tree: &'t Tree<'a>) -> Self {
        Compute {
            tree,
            row: Vec::new(),
            deferred: Deferred::default(),
            chain: Vec::new(),
            aggregates: None,
            limits: None,
            result_limit: false,
            subqueries: &[],
            outer: &[],
        }
    }

    /// Counts the row combinations of one run of a `SELECT`: `Limits::count` has the rules.
    pub(super) fn count(&mut self, combinations: Option<u64>) -> Result<(), Error> {
        match &mut self.limits {
            Some(limits) => limits.count(combinations),
            None => Ok(()),
        }
    }

    /// The error for a result of `rows` rows that is above the limit of the database.
    /// The limit is for the result of a statement. The rows of a subquery are no result of
    /// a statement, so no number of them is this error: the limit of row combinations is
    /// the bound of a subquery.
    pub(super) fn result_rows(&self, rows: usize) -> Result<(), Error> {
        match &self.limits {
            Some(limits) if self.result_limit => limits.result_rows(rows),
            _ => Ok(()),
        }
    }

    /// The limit of result rows of the database, when it has one.
    pub(super) fn result_row_limit(&self) -> Option<usize> {
        self.limits.as_ref()?.result_row_limit
    }

    /// The error of `result_rows` for the rows that a statement with a `LIMIT` holds after
    /// its offset: `Rows::emit` in the module `tables` calls it, and only for a statement.
    pub(super) fn held_rows(&self, rows: usize) -> Result<(), Error> {
        match &self.limits {
            Some(limits) => limits.result_rows(rows),
            None => Ok(()),
        }
    }

    /// The value of the aggregate function at `at`, when the statement has a `FROM`.
    fn aggregated(&mut self, at: Id) -> Option<Option<Num>> {
        let found = self
            .aggregates
            .as_ref()?
            .iter()
            .find(|(id, _)| *id == at)
            .map(|(_, value)| *value);
        Some(found.unwrap_or_else(|| {
            let error = "an aggregate function is not supported here";
            self.deferred.computed(Err(Error(error.to_string())))
        }))
    }

    /// The value of the expression `id` for the row, when a result needs it.
    /// A value that the engine does not compute is an error. `Deferred::computed` has the rule.
    pub(super) fn needed(&mut self, id: Id) -> Result<Option<Num>, Error> {
        // Each error of an expression before this one is gone: `first` takes all out.
        self.deferred.first();
        let value = self.value(id);
        match self.deferred.first() {
            Some(error) => Err(error),
            None => Ok(value),
        }
    }

    /// The value of the expression `id` for the row. An error of arithmetic is kept in
    /// `deferred`, and the value is then NULL.
    /// The left operands of a chain of operators are computed in a loop, from the first one.
    pub(super) fn value(&mut self, id: Id) -> Option<Num> {
        // Each error of this expression is after this mark.
        let start = self.deferred.mark();
        let base = self.chain.len();
        let tree = self.tree;
        let mut expr = tree.get(id);
        // The place of `expr` in the tree.
        let mut at = id;
        let mut value = loop {
            match expr {
                Expr::After { left, rest } => {
                    self.chain.push(rest);
                    at = *left;
                    expr = tree.get(*left);
                }
                Expr::Start(first) => break self.start(at, first),
            }
        };
        while self.chain.len() > base {
            let Some(rest) = self.chain.pop() else {
                break;
            };
            value = self.after(rest, value, start);
        }
        value
    }

    /// The value of an expression that does not start with an operand. `at` is its place.
    fn start(&mut self, at: Id, start: &Start<'_>) -> Option<Num> {
        match start {
            Start::Integer(integer) => Some(Num::Int(*integer)),
            Start::Real(real) => Some(Num::Real(*real)),
            Start::Null => None,
            Start::Column { index, .. } => match self.row.get(*index) {
                Some(Cell::Null) => None,
                Some(Cell::Int(integer)) => Some(Num::Int(*integer)),
                Some(Cell::Real(real)) => Some(Num::Real(*real)),
                // A text value in an expression. SQLite gives a value. No `IN` removes
                // this error.
                Some(Cell::Text(_)) => self.deferred.text(),
                None => {
                    let error = Error(format!("the row has no column {index}"));
                    self.deferred.computed(Err(error))
                }
            },
            // A column of the query around this subquery, with the rules of a column.
            Start::Outer { index, .. } => match self.outer.get(*index) {
                Some(Cell::Null) => None,
                Some(Cell::Int(integer)) => Some(Num::Int(*integer)),
                Some(Cell::Real(real)) => Some(Num::Real(*real)),
                Some(Cell::Text(_)) => self.deferred.text(),
                None => {
                    let error = Error(format!("the outer row has no column {index}"));
                    self.deferred.stays(Err(error))
                }
            },
            Start::Subquery { index, exists, .. } => self.subquery(*index, *exists),
            Start::Plus(operand) => self.value(*operand),
            // A real value stays real.
            // Measurements: `docs/sqlite-measurements.md`, section `Parser::unary`.
            Start::Minus(operand) => match self.value(*operand) {
                Some(Num::Int(v)) => {
                    let negated = v.checked_neg().map(|v| Some(Num::Int(v)));
                    self.deferred.computed(negated.ok_or_else(overflow))
                }
                Some(Num::Real(v)) => Some(Num::Real(-v)),
                None => None,
            },
            Start::Not(operand) => not(self.value(*operand)),
            // The number of rows. Without FROM, an aggregate function sees one row.
            // With FROM, the module `aggregate` has the value.
            Start::CountStar { .. } => match self.aggregated(at) {
                Some(value) => value,
                None => Some(Num::Int(1)),
            },
            Start::Call {
                name,
                function,
                args,
                ..
            } => {
                if function.is_aggregate()
                    && let Some(value) = self.aggregated(at)
                {
                    return value;
                }
                let args: Vec<_> = args.iter().map(|arg| self.value(*arg)).collect();
                let result = call(name, *function, &args);
                // The overflow of `abs` is an error in SQLite too, so no `IN` removes it.
                if *function == Function::Abs {
                    self.deferred.stays(result)
                } else {
                    self.deferred.computed(result)
                }
            }
            // `Num::integer` has the rule for a cast of a real number to INTEGER.
            Start::Cast { operand, to_real } => self.value(*operand).map(|value| {
                if *to_real {
                    Num::Real(value.real())
                } else {
                    Num::Int(value.integer())
                }
            }),
            Start::Case {
                base,
                whens,
                otherwise,
            } => {
                let base = (*base).map(|base| self.value(base));
                // The THEN of the first WHEN that matched.
                let mut found = None;
                for (when, then) in whens {
                    let when = self.value(*when);
                    let then = self.value(*then);
                    let matched = match (base, when) {
                        (None, when) => when.is_some_and(Num::truth),
                        (Some(Some(base)), Some(when)) => equal(base, when),
                        (Some(_), _) => false,
                    };
                    if matched && found.is_none() {
                        found = Some(then);
                    }
                }
                let otherwise = (*otherwise).and_then(|otherwise| self.value(otherwise));
                found.unwrap_or(otherwise)
            }
            // `rules::check` gives this error before a value is computed.
            Start::Broken { error, .. } => self.deferred.computed(Err(Error(error.clone()))),
        }
    }

    /// The value of an operator after its left operand, which has the value `left`.
    /// `start` is the mark of `deferred` before the left operand.
    fn after(&mut self, rest: &After<'_>, left: Option<Num>, start: usize) -> Option<Num> {
        match rest {
            After::Arithmetic(op, right) => {
                let right = self.value(*right);
                self.deferred.computed(apply(*op, left, right))
            }
            After::Comparison(op, right) => {
                let right = self.value(*right);
                self.deferred.computed(compare(*op, left, right))
            }
            // The three-valued logic. The right operand is computed in each case.
            After::And(right) => {
                let right = self.value(*right);
                truth_value(and(left.map(Num::truth), right.map(Num::truth)))
            }
            After::Or(right) => {
                let right = self.value(*right);
                match (left.map(Num::truth), right.map(Num::truth)) {
                    (Some(true), _) | (_, Some(true)) => Some(Num::Int(1)),
                    (Some(false), Some(false)) => Some(Num::Int(0)),
                    _ => None,
                }
            }
            // `IS NULL` and `IS NOT NULL` give 1 or 0, and never NULL.
            After::IsNull { not } => Some(Num::Int(i64::from(left.is_none() != *not))),
            // `x >= low AND x <= high`, with the three-valued `AND`.
            After::Between { low, high } => {
                let low = self.value(*low);
                let high = self.value(*high);
                let above_low = compare(Token::GreaterEqual, left, low);
                let above_low = self.deferred.computed(above_low);
                let below_high = compare(Token::LessEqual, left, high);
                let below_high = self.deferred.computed(below_high);
                truth_value(and(above_low.map(Num::truth), below_high.map(Num::truth)))
            }
            After::In { list } => self.in_list(left, list),
            After::InSelect { index, .. } => self.in_select(left, *index, start),
            // An empty list does not need its left operand, so the errors of it are removed.
            After::EmptyIn { not } => {
                self.deferred.forget(start);
                Some(Num::Int(i64::from(*not)))
            }
            After::Not => not(left),
        }
    }

    /// The value of `x IN ( list )` for a list with one element or more: the matrix of
    /// section 8 of https://www.sqlite.org/lang_expr.html.
    /// An element that is equal removes the errors of the elements.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::in_list`.
    fn in_list(&mut self, x: Option<Num>, list: &[Id]) -> Option<Num> {
        // The mark of `deferred` before the list.
        let before_list = self.deferred.mark();
        let mut found = false;
        let mut has_null = false;
        for element in list {
            let before = self.deferred.mark();
            let element = self.value(*element);
            // An element with an error has no value: it is not equal and it is not a NULL.
            if self.deferred.mark() == before {
                match (x, element) {
                    (Some(left), Some(right)) => found |= equal(left, right),
                    (_, None) => has_null = true,
                    (None, Some(_)) => {}
                }
            }
        }
        if found {
            self.deferred.forget(before_list);
        }
        let inside = if x.is_none() {
            None
        } else if found {
            Some(true)
        } else if has_null {
            None
        } else {
            Some(false)
        };
        truth_value(inside)
    }
}

#[cfg(test)]
mod tests;

/// The three-valued `AND` of two truth values. `None` is NULL.
fn and(left: Option<bool>, right: Option<bool>) -> Option<bool> {
    match (left, right) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

/// A truth value as the integer 1 or 0, or NULL.
pub(super) fn truth_value(truth: Option<bool>) -> Option<Num> {
    truth.map(|truth| Num::Int(i64::from(truth)))
}

/// `NOT NULL` is NULL, `NOT 0` is 1, and `NOT` of each other value is 0.
fn not(value: Option<Num>) -> Option<Num> {
    value.map(|value| Num::Int(i64::from(!value.truth())))
}

/// The value of `abs ( arg )`, the function of https://www.sqlite.org/lang_corefunc.html#abs:
/// the absolute value of an integer as an integer and of a real number as a real number, and
/// NULL for NULL. The integer -9223372036854775808 is the error `integer overflow`, as in
/// SQLite. The negative zero stays the negative zero, as in SQLite.
/// Measurements: `docs/sqlite-measurements.md`, section `abs`.
fn abs(arg: Option<Num>) -> Result<Option<Num>, Error> {
    Ok(match arg {
        None => None,
        Some(Num::Int(integer)) => Some(Num::Int(integer.checked_abs().ok_or_else(overflow)?)),
        Some(Num::Real(real)) if real < 0.0 => Some(Num::Real(-real)),
        Some(Num::Real(real)) => Some(Num::Real(real)),
    })
}

/// The value of a function call. `name` is the name as written.
/// An aggregate function sees one value: the rule of a `SELECT` without `FROM`.
/// `rules::check` gives the error for each other number of arguments before this runs.
/// Measurements: `docs/sqlite-measurements.md`, section `Parser::call`.
fn call(name: &str, function: Function, args: &[Option<Num>]) -> Result<Option<Num>, Error> {
    Ok(match (function, args) {
        // The first argument that is not NULL, or NULL.
        (Function::Coalesce, [_, _, ..]) => args.iter().find_map(|arg| *arg),
        // NULL if the arguments are the same, else the first argument.
        // If `a` is NULL, the two branches give the same result.
        // If only `b` is NULL, the arguments are different.
        (Function::Nullif, [a, b]) => match (a, b) {
            (Some(x), Some(y)) if equal(*x, *y) => None,
            _ => *a,
        },
        (Function::Abs, [arg]) => abs(*arg)?,
        // The number of values that are not NULL.
        (Function::Count, [arg]) => Some(Num::Int(i64::from(arg.is_some()))),
        // The minimum, the maximum and the sum of one value are that value.
        // Each one is NULL when there is no value that is not NULL.
        (Function::Min | Function::Max | Function::Sum, [arg]) => *arg,
        // The average of one value is that value as a real number.
        (Function::Avg, [arg]) => arg.map(|value| Num::Real(value.real())),
        _ => {
            return Err(Error(format!(
                "wrong number of arguments to function {name}"
            )));
        }
    })
}
