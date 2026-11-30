//! Aggregate functions over the row combinations of a `SELECT` with `FROM` and no `GROUP BY`.
//!
//! The functions are those of https://www.sqlite.org/lang_aggfunc.html: `COUNT(*)`, `COUNT`,
//! `SUM`, `MIN`, `MAX` and `AVG`, each with `ALL` or `DISTINCT`. The result is one row.
//! Each aggregate function has one `Accumulator`. `Plan::run` gives it each row combination
//! that the `WHERE` keeps, one time, and it keeps no row combination.
//! A column outside an aggregate function is an error here. SQLite gives a value of one row.
//! Measurements: `docs/sqlite-measurements.md`, section `mod aggregate`.

use std::collections::HashSet;

use super::tables::{Item, Key, key};
use super::tree::{Expr, Function, Id, Start, Tree};
use super::value::{Cell, Num, finite, order, overflow};
use super::{Compute, Error};

/// What an expression has in it: its aggregate functions, and the columns that are in no
/// argument of an aggregate function, as indexes of the row.
pub(super) struct Found {
    pub(super) aggregates: Vec<Id>,
    pub(super) columns: Vec<usize>,
}

/// Walks the expression `id` with a list and no recursion, so a long chain is no deep stack.
/// The aggregate functions and the columns come in the order of the statement, from the
/// left: `Aggregates::add` computes the arguments in that order, so the error of a
/// statement with two errors is the one of the left argument, as for each other expression.
pub(super) fn find(tree: &Tree<'_>, id: Id) -> Found {
    let mut found = Found {
        aggregates: Vec::new(),
        columns: Vec::new(),
    };
    let mut todo = vec![id];
    while let Some(id) = todo.pop() {
        match tree.get(id) {
            Expr::Start(Start::CountStar { .. }) => found.aggregates.push(id),
            Expr::Start(Start::Call { function, .. }) if function.is_aggregate() => {
                found.aggregates.push(id);
            }
            Expr::Start(Start::Column { index, .. }) => found.columns.push(*index),
            // A subquery reads the columns of this query that it names.
            Expr::Start(Start::Subquery { outer, .. }) => found.columns.extend(outer),
            _ => {
                // `todo` gives its last entry first, so the parts go in from the right.
                let from = todo.len();
                tree.parts(id, &mut todo);
                todo[from..].reverse();
            }
        }
    }
    found
}

/// 2 to the power 52. `Sum` cuts an integer that is not between its negative and it in two.
const CUT: i64 = 4_503_599_627_370_496;

/// The sum of the values of `SUM` and `AVG`, as the functions `sumStep`, `sumFinalize` and
/// `avgFinalize` of `src/func.c` of SQLite 3.46.1 compute it.
/// It is an integer while each value is an integer and the sum fits. After that it is a real
/// sum with a correction term (Kahan-Babuska-Neumaier), so `1.0 + 2^63 - 2^63` is 1.0.
/// An integer overflow with no real value after it is the error of SQLite for `SUM`.
/// Measurements: `docs/sqlite-measurements.md`, section `Sum`.
#[derive(Default)]
struct Sum {
    integer: i64,
    /// True when the sum is `real + correction` and not `integer`.
    approx: bool,
    /// True after an integer overflow, until the next real value.
    overflow: bool,
    real: f64,
    correction: f64,
}

impl Sum {
    fn step_real(&mut self, value: f64) {
        let sum = self.real;
        let total = sum + value;
        if sum.abs() > value.abs() {
            self.correction += (sum - total) + value;
        } else {
            self.correction += (value - total) + sum;
        }
        self.real = total;
    }

    fn step_integer(&mut self, value: i64) {
        if value <= -CUT || value >= CUT {
            let small = value % 16384;
            self.step_real((value - small) as f64);
            self.step_real(small as f64);
        } else {
            self.step_real(value as f64);
        }
    }

    /// Changes from the integer sum to the real sum.
    fn start_real(&mut self) {
        let value = self.integer;
        if value <= -CUT || value >= CUT {
            let small = value % 16384;
            self.real = (value - small) as f64;
            self.correction = small as f64;
        } else {
            self.real = value as f64;
            self.correction = 0.0;
        }
        self.approx = true;
    }

    fn step(&mut self, value: Num) {
        match (self.approx, value) {
            (false, Num::Int(integer)) => match self.integer.checked_add(integer) {
                Some(sum) => self.integer = sum,
                None => {
                    self.overflow = true;
                    self.start_real();
                    self.step_integer(integer);
                }
            },
            (false, Num::Real(real)) => {
                self.start_real();
                self.step_real(real);
            }
            (true, Num::Int(integer)) => self.step_integer(integer),
            (true, Num::Real(real)) => {
                self.overflow = false;
                self.step_real(real);
            }
        }
    }

    /// The sum as a real number: the operand of the division of `AVG`.
    fn as_real(&self) -> f64 {
        if !self.approx {
            self.integer as f64
        } else if self.correction.is_nan() {
            self.real
        } else {
            self.real + self.correction
        }
    }

    /// The value of `SUM` for one value or more.
    fn total(&self) -> Result<Option<Num>, Error> {
        if !self.approx {
            Ok(Some(Num::Int(self.integer)))
        } else if self.overflow {
            Err(overflow())
        } else {
            finite(self.as_real())
        }
    }
}

/// The state of one aggregate function.
struct Accumulator {
    /// The place of the function in the tree.
    id: Id,
    function: Function,
    /// The argument. `COUNT(*)` has none.
    arg: Option<Id>,
    /// The values so far, for `DISTINCT`. The first one of two equal values counts.
    seen: Option<HashSet<Key>>,
    /// The number of rows for `COUNT(*)`, and of values that are not NULL for the others.
    count: i64,
    sum: Sum,
    /// The lowest value for `MIN` and the highest for `MAX`. The first one of two equal
    /// values stays, so the integer 1 before the real number 1.0 gives the integer.
    best: Option<Num>,
}

/// The aggregate functions of the items of one `SELECT`.
pub(super) struct Aggregates {
    list: Vec<Accumulator>,
}

impl Aggregates {
    /// The aggregate functions of `items`, or `None` when they have none.
    /// A column in no argument of an aggregate function, also the column of a `*`, is an
    /// error when an item has an aggregate function. SQLite gives a value of one row.
    pub(super) fn of(tree: &Tree<'_>, items: &[Item]) -> Result<Option<Aggregates>, Error> {
        let mut list = Vec::new();
        let mut column = false;
        for item in items {
            match item {
                Item::Columns(_) => column = true,
                Item::Expr(id) => {
                    let found = find(tree, *id);
                    column |= !found.columns.is_empty();
                    for id in found.aggregates {
                        let (function, arg, distinct) = match tree.get(id) {
                            Expr::Start(Start::Call {
                                function,
                                args,
                                distinct,
                                ..
                            }) => (*function, args.first().copied(), *distinct),
                            _ => (Function::Count, None, false),
                        };
                        list.push(Accumulator {
                            id,
                            function,
                            arg,
                            seen: distinct.then(HashSet::new),
                            count: 0,
                            sum: Sum::default(),
                            best: None,
                        });
                    }
                }
            }
        }
        if list.is_empty() {
            return Ok(None);
        }
        if column {
            return Err(Error(
                "a column outside an aggregate function is not supported in a SELECT with an \
                 aggregate function"
                    .to_string(),
            ));
        }
        Ok(Some(Aggregates { list }))
    }

    /// Adds the row combination of `compute` to each aggregate function.
    /// A NULL counts only for `COUNT(*)`.
    pub(super) fn add(&mut self, compute: &mut Compute<'_, '_>) -> Result<(), Error> {
        for aggregate in &mut self.list {
            if let Some(arg) = aggregate.arg {
                let Some(value) = compute.needed(arg)? else {
                    continue;
                };
                if let Some(seen) = &mut aggregate.seen
                    && !seen.insert(key(&Cell::of(Some(value))))
                {
                    continue;
                }
                match aggregate.function {
                    Function::Sum | Function::Avg => aggregate.sum.step(value),
                    Function::Min => {
                        if aggregate.best.is_none_or(|best| order(value, best).is_lt()) {
                            aggregate.best = Some(value);
                        }
                    }
                    Function::Max => {
                        if aggregate.best.is_none_or(|best| order(value, best).is_gt()) {
                            aggregate.best = Some(value);
                        }
                    }
                    Function::Count | Function::Coalesce | Function::Nullif | Function::Abs => {}
                }
            }
            aggregate.count = aggregate.count.checked_add(1).ok_or_else(overflow)?;
        }
        Ok(())
    }

    /// The value of each aggregate function after the last row combination, for
    /// `Compute::aggregates`. With no value, `COUNT` gives 0 and each other function NULL.
    pub(super) fn values(&self) -> Result<Vec<(Id, Option<Num>)>, Error> {
        let mut values = Vec::with_capacity(self.list.len());
        for aggregate in &self.list {
            let value = match aggregate.function {
                Function::Count => Some(Num::Int(aggregate.count)),
                _ if aggregate.count == 0 => None,
                Function::Sum => aggregate.sum.total()?,
                Function::Avg => finite(aggregate.sum.as_real() / aggregate.count as f64)?,
                Function::Min | Function::Max => aggregate.best,
                Function::Coalesce | Function::Nullif | Function::Abs => {
                    return Err(Error("not an aggregate function".to_string()));
                }
            };
            values.push((aggregate.id, value));
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests;
