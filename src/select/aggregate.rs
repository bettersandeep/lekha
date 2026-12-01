//! Aggregate functions over the row combinations of one group of a `SELECT` with `FROM`.
//!
//! The functions are those of https://www.sqlite.org/lang_aggfunc.html: `COUNT(*)`, `COUNT`,
//! `SUM`, `MIN`, `MAX` and `AVG`, each with `ALL` or `DISTINCT`. With no `GROUP BY`, all rows
//! are one group. Each aggregate function of a group has one `Accumulator`. The module
//! `group` gives it each row combination of the group, one time. With one `MIN` or `MAX`, a
//! column outside an aggregate function has the value of the row of the minimum or maximum.
//! Each other such column is an error here. SQLite gives a value of one row.
//! Measurements: `docs/sqlite-measurements.md`, sections `mod aggregate` and `Bare`.

use std::collections::HashSet;

use super::compute::zero;
use super::tables::{Key, key};
use super::tree::{After, Expr, Function, Id, Start, Tree};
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
/// An `AND` with the literal 0 and `IN ()` are literals of SQLite's parser: no operand of them
/// is walked. Measurements: `docs/sqlite-measurements.md`, section `Parser::and`.
pub(super) fn find(tree: &Tree<'_>, id: Id) -> Found {
    find_outside(tree, id, &|_| false)
}

/// The work of `find`, for the parts of the expression `id` that are in no expression for
/// which `covered` is true: the module `group` gives the terms of a `GROUP BY` with it.
pub(super) fn find_outside(tree: &Tree<'_>, id: Id, covered: &dyn Fn(Id) -> bool) -> Found {
    let mut found = Found {
        aggregates: Vec::new(),
        columns: Vec::new(),
    };
    let mut todo = vec![id];
    while let Some(id) = todo.pop() {
        if covered(id) {
            continue;
        }
        match tree.get(id) {
            Expr::Start(Start::CountStar { .. }) => found.aggregates.push(id),
            Expr::Start(Start::Call { function, .. }) if function.is_aggregate() => {
                found.aggregates.push(id);
            }
            Expr::Start(Start::Column { index, .. }) => found.columns.push(*index),
            // A subquery reads the columns of this query that it names.
            Expr::Start(Start::Subquery { outer, .. }) => found.columns.extend(outer),
            // A literal of SQLite's parser: `find` has the rule.
            Expr::After {
                rest: After::EmptyIn { .. },
                ..
            } => {}
            Expr::After {
                rest: After::And(_),
                ..
            } if zero(tree, id) => {}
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

impl Accumulator {
    /// The empty state of the aggregate function at `id`.
    fn new(id: Id, function: Function, arg: Option<Id>, distinct: bool) -> Accumulator {
        Accumulator {
            id,
            function,
            arg,
            seen: distinct.then(HashSet::new),
            count: 0,
            sum: Sum::default(),
            best: None,
        }
    }
}

/// The row that the columns outside the one `MIN` or `MAX` of a group have their values from:
/// the row of the minimum or maximum. Ticket #154 gives this rule from the section "Bare
/// columns in an aggregate query" of https://www.sqlite.org/lang_select.html. Of two rows
/// with the minimum, SQLite 3.46.1 takes the first one that it reads, and with `DISTINCT` in
/// the function another one. Here two such rows with other values are sure only in the order
/// of the inserts of one table. Measurements: `docs/sqlite-measurements.md`, section `Bare`.
struct Bare {
    /// The columns outside the function, as indexes of the row.
    columns: Vec<usize>,
    /// True when the engine and SQLite read the row combinations in the same order.
    ordered: bool,
    /// The row combination of the minimum or maximum so far.
    row: Option<Vec<Cell>>,
    /// The last row combination with NULL in the function, while the function has no value
    /// and `ordered` is true: SQLite 3.46.1 takes that row when each value is NULL.
    null_row: Option<Vec<Cell>>,
    /// True when SQLite took the row before this one as the row of the bare columns, and
    /// true after the first NULL of the group. With `DISTINCT` in the function, SQLite does
    /// for a value that it saw before what it did for the row before it: `step`.
    loaded: bool,
    null_seen: bool,
    /// True when another row combination has the same minimum or maximum, has another value
    /// in one of `columns`, and the first one of the two is not sure.
    unsure: bool,
}

/// What `Aggregates::chosen` gives: the row of the minimum or maximum of a group.
pub(super) enum Chosen<'r> {
    Row(&'r [Cell]),
    /// The function has no value: the group has no row, or only NULL.
    NoValue,
    /// Two rows have the minimum or maximum, and SQLite's choice of one is not copied.
    Unsure,
}

/// The aggregate functions of one group of a `SELECT`.
pub(super) struct Aggregates {
    list: Vec<Accumulator>,
    bare: Option<Bare>,
}

impl Aggregates {
    /// The empty state of the aggregate functions at `ids`. `bare` has the columns outside
    /// the one `MIN` or `MAX`, when the `SELECT` has such columns: `Bare` has the rule, and
    /// `ordered` is its field.
    pub(super) fn new(
        tree: &Tree<'_>,
        ids: &[Id],
        bare: Option<&[usize]>,
        ordered: bool,
    ) -> Aggregates {
        let list = ids
            .iter()
            .map(|id| match tree.get(*id) {
                Expr::Start(Start::Call {
                    function,
                    args,
                    distinct,
                    ..
                }) => Accumulator::new(*id, *function, args.first().copied(), *distinct),
                _ => Accumulator::new(*id, Function::Count, None, false),
            })
            .collect();
        let bare = bare.map(|columns| Bare {
            columns: columns.to_vec(),
            ordered,
            row: None,
            null_row: None,
            loaded: false,
            null_seen: false,
            unsure: false,
        });
        Aggregates { list, bare }
    }

    /// The empty state of the same aggregate functions, for another group.
    pub(super) fn fresh(&self) -> Aggregates {
        let list = self
            .list
            .iter()
            .map(|a| Accumulator::new(a.id, a.function, a.arg, a.seen.is_some()))
            .collect();
        let bare = self.bare.as_ref().map(|bare| Bare {
            columns: bare.columns.clone(),
            ordered: bare.ordered,
            row: None,
            null_row: None,
            loaded: false,
            null_seen: false,
            unsure: false,
        });
        Aggregates { list, bare }
    }

    /// Adds the row combination of `compute` to each aggregate function.
    /// A NULL counts only for `COUNT(*)`.
    /// Each aggregate function is one unit of work for each row combination that it adds.
    pub(super) fn add(&mut self, compute: &mut Compute<'_, '_>) -> Result<(), Error> {
        for aggregate in &mut self.list {
            compute.tick();
            if let Some(arg) = aggregate.arg {
                let Some(value) = compute.needed(arg)? else {
                    if let Some(bare) = &mut self.bare
                        && matches!(aggregate.function, Function::Min | Function::Max)
                    {
                        bare.step_null(&compute.row, aggregate.seen.is_some());
                    }
                    continue;
                };
                // `MIN` and `MAX` are before the `DISTINCT`: a value that was there before
                // changes neither, and `Bare` needs each row combination with that value.
                let lower = aggregate.function == Function::Min;
                if matches!(aggregate.function, Function::Min | Function::Max) {
                    let against = aggregate.best.map(|best| order(value, best));
                    let better = match against {
                        None => true,
                        Some(order) if lower => order.is_lt(),
                        Some(order) => order.is_gt(),
                    };
                    if better {
                        aggregate.best = Some(value);
                    }
                    if let Some(bare) = &mut self.bare {
                        let distinct = aggregate.seen.is_some();
                        let equal = against.is_some_and(|order| order.is_eq());
                        // With `DISTINCT`: a value that the function saw before.
                        let again = aggregate
                            .seen
                            .as_ref()
                            .is_some_and(|seen| seen.contains(&key(&Cell::of(Some(value)))));
                        bare.step(&compute.row, better, equal, distinct, again);
                    }
                }
                if let Some(seen) = &mut aggregate.seen
                    && !seen.insert(key(&Cell::of(Some(value))))
                {
                    continue;
                }
                if matches!(aggregate.function, Function::Sum | Function::Avg) {
                    aggregate.sum.step(value);
                }
            }
            aggregate.count = aggregate.count.checked_add(1).ok_or_else(overflow)?;
        }
        Ok(())
    }

    /// The row of the minimum or maximum of the group, for the columns of `Bare`. When each
    /// value of the function is NULL, it is the last row combination of the group, as in
    /// SQLite 3.46.1, when the engine reads them in the order of SQLite.
    /// Measurements: `docs/sqlite-measurements.md`, section `Bare`, ticket #205.
    pub(super) fn chosen(&self) -> Chosen<'_> {
        match &self.bare {
            Some(bare) if bare.unsure => Chosen::Unsure,
            Some(Bare { row: Some(row), .. }) => Chosen::Row(row),
            Some(Bare {
                null_row: Some(row),
                ..
            }) => Chosen::Row(row),
            _ => Chosen::NoValue,
        }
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
                Function::Coalesce | Function::Nullif | Function::Abs | Function::Changes => {
                    return Err(Error("not an aggregate function".to_string()));
                }
            };
            values.push((aggregate.id, value));
        }
        Ok(values)
    }
}

impl Bare {
    /// Takes the row combination `row` for one value of the `MIN` or `MAX`. `better` is true
    /// when the value is the new minimum or maximum, and `equal` when it is equal to it.
    /// `distinct` is true for a `DISTINCT` in the function, and `again` for a value that the
    /// function saw before: SQLite 3.46.1 then does what it did for the row before, so a
    /// row that it takes and that has other values is not sure here.
    /// Measurements: `docs/sqlite-measurements.md`, section `Bare`, ticket #205.
    fn step(&mut self, row: &[Cell], better: bool, equal: bool, distinct: bool, again: bool) {
        if again {
            self.unsure |= self.loaded && self.differs(row);
        } else {
            self.loaded = better;
        }
        if better {
            self.row = Some(row.to_vec());
            self.unsure = false;
        } else if equal && (distinct || !self.ordered) {
            self.unsure |= self.differs(row);
        }
    }

    /// True when `row` has another value than the kept row in one of the columns.
    fn differs(&self, row: &[Cell]) -> bool {
        let Some(kept) = &self.row else {
            return false;
        };
        let differs = |column: &usize| match (row.get(*column), kept.get(*column)) {
            (Some(new), Some(old)) => !new.identical(old),
            _ => true,
        };
        self.columns.iter().any(differs)
    }

    /// Takes the row combination `row` with NULL in the `MIN` or `MAX`. While the function
    /// has no value, SQLite 3.46.1 takes the last such row, and the engine keeps it when it
    /// reads the rows in the order of SQLite. After a value, a NULL changes nothing. With
    /// `DISTINCT` in the function, a second NULL is a value that the function saw before:
    /// the rule of `step`. Measurements: `docs/sqlite-measurements.md`, section `Bare`.
    fn step_null(&mut self, row: &[Cell], distinct: bool) {
        if !(distinct && self.null_seen) {
            self.loaded = self.row.is_none();
        }
        self.null_seen = true;
        if !self.loaded {
            return;
        }
        if self.row.is_some() {
            self.unsure |= self.differs(row);
        } else if self.ordered {
            self.null_row = Some(row.to_vec());
        }
    }
}

#[cfg(test)]
mod tests;
