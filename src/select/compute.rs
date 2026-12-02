//! Computes the value of an expression tree for one row.
//!
//! `None` is the SQL NULL.
//! As in SQLite, a `CASE` computes its parts up to the branch that it takes, `COALESCE` stops at
//! the first argument that is not NULL, and a list of `IN` stops at the first equal element.
//! `AND`, `OR` and `BETWEEN` compute each operand, but in a condition of a `CASE` and in a
//! `WHERE` whose order of terms is known (`where_terms`): there they stop where SQLite stops.
//! The module `rules` checks a tree before its first value is computed.
//! The comment of each parse function of `Parser` names the section of
//! `docs/sqlite-measurements.md` with the measurements of the values of its expression.

use super::Limits;
use super::changes::Changes;
use super::subquery::Subquery;
use super::tree::{After, Expr, Function, Id, Start, Tree};
use super::value::{Cell, Deferred, Num, apply, compare, equal, overflow};
use super::work::Work;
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
    /// The operators above the left operands that are in work, for each `value` that runs,
    /// with the place of each one in the tree.
    chain: Vec<(Id, &'t After<'a>)>,
    /// The `IN` with a list that computes each element: `Compute::holds` has the rule.
    full_lists: Vec<Id>,
    /// The `WHERE` and the `HAVING` whose lists of `IN` are in `full_lists`.
    planned: Vec<Id>,
    /// The columns of a `WHERE` whose constant SQLite puts in their place (`propagation`): the
    /// place of each one in the row, the value of its constant or its error, and the term that is
    /// its source. `decide_term` puts each value in each term but its source.
    pub(super) fixed: Vec<(usize, Result<Cell, String>, Id)>,
    /// `None` in a statement without `FROM`: an aggregate function sees one value there.
    /// In a `SELECT` with `FROM` it has the value of each aggregate function that the module
    /// `aggregate` computed, and an aggregate function with no value here is an error.
    pub(super) aggregates: Option<Vec<(Id, Option<Num>)>>,
    /// The limits of the database. `None` in a statement that is not a `SELECT`: it counts
    /// no row combination and no result row, and a subquery is an error there.
    pub(super) limits: Option<&'t mut Limits>,
    /// The work limit of the database in a statement that is not a `SELECT`. A `SELECT` counts
    /// its work in `limits`. With neither, the work is not counted: only a test does that.
    pub(super) work: Option<&'t Work>,
    /// True for the run of a statement, and false for the run of a subquery: the limit of
    /// result rows counts only the rows of the result of a statement.
    pub(super) result_limit: bool,
    /// The subqueries of the statement: the list of its parser.
    pub(super) subqueries: &'t [Subquery<'a>],
    /// The row of the query around this one, when this one is a subquery.
    pub(super) outer: &'t [Cell],
    /// The value of `changes()` for this statement: the count of before it. `Unknown` where
    /// the caller sets none, so `changes()` is an error there.
    pub(super) changes: Changes,
}

impl<'t, 'a> Compute<'t, 'a> {
    pub(super) fn new(tree: &'t Tree<'a>) -> Self {
        Compute {
            tree,
            row: Vec::new(),
            deferred: Deferred::default(),
            chain: Vec::new(),
            full_lists: Vec::new(),
            planned: Vec::new(),
            fixed: Vec::new(),
            aggregates: None,
            limits: None,
            work: None,
            result_limit: false,
            subqueries: &[],
            outer: &[],
            changes: Changes::Unknown,
        }
    }

    /// Counts the row combinations of one run of a `SELECT`: `Limits::count` has the rules.
    pub(super) fn count(&mut self, combinations: Option<u64>) -> Result<(), Error> {
        match &mut self.limits {
            Some(limits) => limits.count(combinations),
            None => Ok(()),
        }
    }

    /// The work limit of the database, when the statement counts its work.
    fn meter(&self) -> Option<&Work> {
        match &self.limits {
            Some(limits) => Some(&limits.work),
            None => self.work,
        }
    }

    /// Counts `units` units of work, and goes on: the next `check` or `charge` of the
    /// statement, or its end, gives the error of the limit. The module `work` has the rule.
    pub(super) fn tick(&self, units: u64) {
        if let Some(work) = self.meter() {
            work.add(units);
        }
    }

    /// Counts `units` units of work, and gives the error of the work limit when the statement
    /// passed it.
    pub(super) fn charge(&self, units: u64) -> Result<(), Error> {
        match self.meter() {
            Some(work) => work.charge(units),
            None => Ok(()),
        }
    }

    /// The error of the work limit when the statement passed it: a loop over the rows calls it
    /// for each row, so a statement stops at the first row after the limit.
    pub(super) fn check(&self) -> Result<(), Error> {
        match self.meter() {
            Some(work) => work.check(),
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

    /// True when the `WHERE` or the `HAVING` `id` keeps the row. Its value is computed as
    /// each other expression, with one difference: an `IN` with a column on its left and a
    /// list, with only `AND` and `OR` above it, computes each element of the list. SQLite can
    /// read such an `IN` with an index, and then it computes each element.
    /// Measurements: `docs/sqlite-measurements.md`, section `Compute::holds`.
    pub(super) fn holds(&mut self, id: Id) -> Result<bool, Error> {
        self.plan(id);
        Ok(self.needed(id)?.is_some_and(Num::truth))
    }

    /// `holds` for the `AND` of the terms `terms` of a `WHERE`, with each operand computed. The
    /// caller leaves out the terms that `before_rows` found true: a term that is true with no
    /// error changes neither the value of an `AND` nor which errors `decides` removes, and SQLite
    /// does not compute it again for each row. Section `constant_term` of
    /// `docs/sqlite-measurements.md`.
    pub(super) fn holds_terms(&mut self, terms: &[Id]) -> Result<bool, Error> {
        for term in terms {
            self.plan(*term);
        }
        // Each error of an expression before this one is gone: `first` takes all out.
        self.deferred.first();
        let start = self.deferred.mark();
        let mut value = Some(true);
        for term in terms {
            let middle = self.deferred.mark();
            let right = self.value(*term).map(Num::truth);
            self.decides(start, middle, value, right, false);
            value = and(value, right);
        }
        match self.deferred.first() {
            Some(error) => Err(error),
            None => Ok(value == Some(true)),
        }
    }

    /// Puts each `IN` of the `WHERE` or the `HAVING` `id` that computes each element of its list
    /// in `full_lists`: `holds` has the rule.
    fn plan(&mut self, id: Id) {
        if !self.planned.contains(&id) {
            self.planned.push(id);
            let mut todo = vec![id];
            while let Some(at) = todo.pop() {
                match self.tree.get(at) {
                    Expr::After {
                        left,
                        rest: After::And(right) | After::Or(right),
                    } => todo.extend([*left, *right]),
                    Expr::After {
                        left,
                        rest: After::In { .. },
                    } if matches!(self.tree.get(*left), Expr::Start(Start::Column { .. })) => {
                        self.full_lists.push(at);
                    }
                    _ => {}
                }
            }
        }
    }

    /// True when the terms `terms` of a `WHERE` keep the row: the order of `terms`. Each term is
    /// a condition, as a `WHEN` of a `CASE` (`decide`), and a term that is false or NULL stops
    /// the `WHERE`, as in SQLite. Section `where_terms` of `docs/sqlite-measurements.md`.
    pub(super) fn keeps(&mut self, terms: &[Id]) -> Result<bool, Error> {
        // Each error of an expression before this one is gone: `first` takes all out.
        self.deferred.first();
        let decision = self.decide_all(terms);
        match (self.deferred.first(), decision) {
            (Some(error), _) => Err(error),
            (None, Some(keep)) => Ok(keep),
            (None, None) => Err(Error("the WHERE has no decision".to_string())),
        }
    }

    /// The decision of the terms `terms` of a `WHERE` that have no column, before the rows,
    /// as in SQLite: false keeps no row, and also a table with no row has their error. An
    /// error that `Deferred::forget` removes gives `None`: each row then computes them again.
    /// Section `where_terms` of `docs/sqlite-measurements.md`.
    pub(super) fn before_rows(&mut self, terms: &[Id]) -> Result<Option<bool>, Error> {
        self.deferred.first();
        let decision = self.decide_all(terms);
        self.deferred.forget(0);
        match self.deferred.first() {
            Some(error) => Err(error),
            None => Ok(decision),
        }
    }

    /// The error of the terms `terms` of a `WHERE` with a constant in place of a column
    /// (`decide_term`), for a `WHERE` whose order the engine does not know (`fixed_terms`): an
    /// error that stays, which SQLite can give when it computes such a term before the others.
    /// Each term is computed. Section `propagation` of `docs/sqlite-measurements.md`.
    pub(super) fn check_fixed(&mut self, terms: &[Id]) -> Result<(), Error> {
        // Each error of an expression before this one is gone: `first` takes all out.
        self.deferred.first();
        for term in terms {
            self.decide_term(*term);
        }
        self.deferred.forget(0);
        match self.deferred.first() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// The decision of the `AND` of the conditions `terms`, in their order, for a `WHERE`: a
    /// NULL is false. A term is computed after a term with an error too, and a later term that
    /// is false decides with each value of that error: the error is then removed, if
    /// `Deferred::forget` removes it. `None` when the decision has an error.
    fn decide_all(&mut self, terms: &[Id]) -> Option<bool> {
        let start = self.deferred.mark();
        let mut known = true;
        for term in terms {
            match self.decide_term(*term) {
                Some(true) => {}
                Some(false) => {
                    self.deferred.forget(start);
                    return (self.deferred.mark() == start).then_some(false);
                }
                None => known = false,
            }
        }
        known.then_some(true)
    }

    /// The decision of the term `term` of a `WHERE`, with the value of each column of `fixed` in
    /// place of that column, but in the term that is its source. A term with a column whose
    /// constant has an error has that error, and it stays: the engine has no value for it.
    /// Section `propagation` of `docs/sqlite-measurements.md`.
    fn decide_term(&mut self, term: Id) -> Option<bool> {
        let mut saved = Vec::new();
        let mut unknown = None;
        for (column, value, source) in &self.fixed {
            if *source == term {
                continue;
            }
            match value {
                Ok(value) => {
                    if let Some(cell) = self.row.get_mut(*column) {
                        saved.push((*column, std::mem::replace(cell, value.clone())));
                    }
                }
                Err(error) if unknown.is_none() && uses(self.tree, term, *column) => {
                    unknown = Some(error.clone());
                }
                Err(_) => {}
            }
        }
        let decision = match unknown {
            Some(error) => {
                self.deferred.stays(Err(Error(error)));
                None
            }
            None => self.decide(term, false),
        };
        for (column, cell) in saved {
            self.row[column] = cell;
        }
        decision
    }

    /// The value of the expression `id` for the row. An error of arithmetic is kept in
    /// `deferred`, and the value is then NULL.
    /// The left operands of a chain of operators are computed in a loop, from the first one.
    /// An `AND` that is the literal 0 for SQLite's parser is 0, and no operand of it is
    /// computed: `zero` has the rule.
    /// Each operator that is computed is one unit of the work limit: `Compute::tick`.
    pub(super) fn value(&mut self, id: Id) -> Option<Num> {
        // Each error of this expression is after this mark.
        let start = self.deferred.mark();
        let base = self.chain.len();
        let tree = self.tree;
        let mut expr = tree.get(id);
        // The place of `expr` in the tree.
        let mut at = id;
        // True under an `AND` of the chain that is not the literal 0: so no `AND` right under
        // it is, and `zero` does not walk the chain again.
        let mut checked = false;
        // The operators of the chain: one unit each.
        let mut operators = 0;
        let mut value = loop {
            match expr {
                Expr::After { left, rest } => {
                    if let After::And(_) = rest {
                        if !checked && zero(tree, at) {
                            break Some(Num::Int(0));
                        }
                        checked = true;
                    } else {
                        checked = false;
                    }
                    operators += 1;
                    self.chain.push((at, rest));
                    at = *left;
                    expr = tree.get(*left);
                }
                Expr::Start(first) => break self.start(at, first),
            }
        };
        self.tick(operators);
        while self.chain.len() > base {
            let Some((at, rest)) = self.chain.pop() else {
                break;
            };
            value = self.after(at, rest, value, start);
        }
        value
    }

    /// The decision of a condition of a `CASE`: true when its value is true, and when it is
    /// NULL and `null` is true. `None` when its value has an error, which stays in `deferred`.
    /// As in SQLite, `AND`, `OR` and `BETWEEN` compute their right part only when the decision
    /// depends on it (`after_error` for a left part with an error), and `NOT x` decides the
    /// opposite of `x` with the opposite `null`. The chain of left operands is taken in a loop.
    /// Each `AND`, `OR`, `NOT` and `BETWEEN` that it takes is a unit of the work limit, as an
    /// operator of `value` is.
    /// Measurements: `docs/sqlite-measurements.md`, sections `Parser::case` and `where_terms`.
    fn decide(&mut self, id: Id, null: bool) -> Option<bool> {
        let tree = self.tree;
        // Each error of the left operands is after this mark.
        let start = self.deferred.mark();
        // The `AND`, `OR` and `NOT` above the left operand in work, each with its `null`.
        let mut chain = Vec::new();
        let mut at = id;
        let mut null = null;
        let mut checked = false;
        let mut decision = loop {
            match tree.get(at) {
                Expr::After { left, rest } => match rest {
                    After::And(_) if !checked && zero(tree, at) => break Some(false),
                    // `x OR 1` is true and `x AND (0 OR 0)` false with no `x`: `always`.
                    After::Or(right) if always(tree, *right) == Some(true) => {
                        self.tick(1);
                        break Some(true);
                    }
                    After::And(right) if always(tree, *right) == Some(false) => {
                        self.tick(1);
                        break Some(false);
                    }
                    After::And(_) | After::Or(_) | After::Not => {
                        self.tick(1);
                        checked = matches!(rest, After::And(_));
                        chain.push((rest, null));
                        if let After::Not = rest {
                            null = !null;
                        }
                        at = *left;
                    }
                    After::Between { low, high } => {
                        break self.between(*left, *low, *high, null);
                    }
                    _ => break self.decided(at, null),
                },
                Expr::Start(Start::Not(operand)) => {
                    self.tick(1);
                    break self.decide(*operand, !null).map(|decision| !decision);
                }
                Expr::Start(_) => break self.decided(at, null),
            }
        };
        while let Some((rest, null)) = chain.pop() {
            decision = match (rest, decision) {
                (After::And(right), Some(true)) | (After::Or(right), Some(false)) => {
                    self.decide(*right, null)
                }
                (After::And(right), None) => self.after_error(start, *right, null, false),
                (After::Or(right), None) => self.after_error(start, *right, null, true),
                (After::Not, decision) => decision.map(|known| !known),
                (_, decision) => decision,
            };
        }
        decision
    }

    /// The decision of an `AND` (`decider` false) or an `OR` (`decider` true) whose left
    /// operand has an error, after the mark `start`. SQLite has a value for an error that
    /// `Deferred::forget` removes, and it computes the right operand when that value does not
    /// decide. A right operand whose decision is `decider` decides with each value of the left
    /// one, so the error is removed. A left error that stays, and each other case, is `None`.
    /// Measurements: `docs/sqlite-measurements.md`, section `where_terms`.
    fn after_error(&mut self, start: usize, right: Id, null: bool, decider: bool) -> Option<bool> {
        if self.decide(right, null) == Some(decider) {
            self.deferred.forget(start);
            if self.deferred.mark() == start {
                return Some(decider);
            }
        }
        None
    }

    /// The decision of the expression `id` from its value, for `decide`.
    fn decided(&mut self, id: Id, null: bool) -> Option<bool> {
        let before = self.deferred.mark();
        let value = self.value(id);
        (self.deferred.mark() == before).then(|| value.map_or(null, Num::truth))
    }

    /// The decision of `x BETWEEN low AND high` for `decide`: SQLite computes `x` one time,
    /// and then `x >= low AND x <= high` as a condition, so `high` only when it decides.
    /// An error of `low` does not stop it, as for `AND` in `after_error`.
    /// Measurements: `docs/sqlite-measurements.md`, sections `Parser::case` and `where_terms`.
    fn between(&mut self, x: Id, low: Id, high: Id, null: bool) -> Option<bool> {
        // One unit of the work limit for each comparison that is computed: the second one only
        // when the first does not decide.
        let before = self.deferred.mark();
        let x = self.value(x);
        if self.deferred.mark() != before {
            return None;
        }
        let low = self.value(low);
        self.tick(1);
        let above_low = compare(Token::GreaterEqual, x, low);
        let above_low = self.deferred.computed(above_low);
        let middle = self.deferred.mark();
        if middle == before && !above_low.map_or(null, Num::truth) {
            return Some(false);
        }
        let high = self.value(high);
        self.tick(1);
        let below_high = compare(Token::LessEqual, x, high);
        let below_high = self.deferred.computed(below_high);
        let below = below_high.map_or(null, Num::truth);
        if self.deferred.mark() == middle && !below {
            self.deferred.forget(before);
            return (self.deferred.mark() == before).then_some(false);
        }
        (self.deferred.mark() == before).then_some(below)
    }

    /// The value of an expression that does not start with an operand. `at` is its place.
    /// A unary operator, a function call, a `CAST` and a `CASE` are one unit of the work limit
    /// each, and a literal and a column are none. A subquery is one unit for each run, and none
    /// for the value of a run before: `Compute::answer` charges it.
    fn start(&mut self, at: Id, start: &Start<'_>) -> Option<Num> {
        if !matches!(
            start,
            Start::Integer(_)
                | Start::Real(_)
                | Start::Null
                | Start::Column { .. }
                | Start::Outer { .. }
                | Start::Broken { .. }
                | Start::Subquery { .. }
        ) {
            self.tick(1);
        }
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
                // The count of the database. With no count it is an error that stays, as a
                // text value is: SQLite gives a value. The module `changes` has the rule.
                if *function == Function::Changes {
                    let count = self.changes.value();
                    return self
                        .deferred
                        .stays(count.map(|count| Some(Num::Int(count))));
                }
                // The first argument that is not NULL, as in SQLite: no argument after it is
                // computed. An argument with an error stops it too, and no `IN`, `AND` or `OR`
                // removes that error (`Deferred::keep`): SQLite's value of it can be NULL.
                // Measurements: `docs/sqlite-measurements.md`, section `Parser::call`.
                if *function == Function::Coalesce && args.len() >= 2 {
                    for arg in args {
                        let before = self.deferred.mark();
                        let value = self.value(*arg);
                        if self.deferred.mark() != before {
                            self.deferred.keep(before);
                            return value;
                        }
                        if value.is_some() {
                            return value;
                        }
                    }
                    return None;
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
                // The base, the conditions in order up to the first that matches, and the
                // result of that branch only, or the ELSE. A part with an error stops the
                // `CASE`: the branch is not known, and no `IN`, `AND` or `OR` removes the error
                // (`Deferred::keep`), since the branch of SQLite can be an error.
                // Measurements: `docs/sqlite-measurements.md`, section `Parser::case`.
                let before = self.deferred.mark();
                let base = (*base).map(|base| self.value(base));
                if self.deferred.mark() != before {
                    self.deferred.keep(before);
                    return None;
                }
                for (when, then) in whens {
                    let matched = match base {
                        None => self.decide(*when, false),
                        Some(base) => {
                            // The comparison with the base.
                            self.tick(1);
                            let when = self.value(*when);
                            (self.deferred.mark() == before).then(|| match (base, when) {
                                (Some(base), Some(when)) => equal(base, when),
                                _ => false,
                            })
                        }
                    };
                    match matched {
                        Some(true) => return self.value(*then),
                        Some(false) => {}
                        None => {
                            self.deferred.keep(before);
                            return None;
                        }
                    }
                }
                (*otherwise).and_then(|otherwise| self.value(otherwise))
            }
            // `rules::check` gives this error before a value is computed, but for a name in an
            // operand that SQLite's parser drops. No value of an `AND` with the literal 0 is
            // computed, and `IN ()` removes the errors of its left operand.
            Start::Broken { error, .. } => self.deferred.computed(Err(Error(error.clone()))),
        }
    }

    /// The value of an operator after its left operand, which has the value `left`.
    /// `at` is the place of the operator in the tree, and `start` is the mark of `deferred`
    /// before the left operand.
    fn after(&mut self, at: Id, rest: &After<'_>, left: Option<Num>, start: usize) -> Option<Num> {
        match rest {
            After::Arithmetic(op, right) => {
                let right = self.value(*right);
                self.deferred.computed(apply(*op, left, right))
            }
            After::Comparison(op, right) => {
                let right = self.value(*right);
                self.deferred.computed(compare(*op, left, right))
            }
            // The three-valued logic. The right operand is computed in each case, as SQLite
            // does outside a condition. An operand that is 0 decides an `AND`, and one that is
            // true decides an `OR`: the errors of the other one are then removed.
            // Measurements: `docs/sqlite-measurements.md`, section `Parser::expr`.
            After::And(right) => {
                let middle = self.deferred.mark();
                let right = self.value(*right);
                let (left, right) = (left.map(Num::truth), right.map(Num::truth));
                self.decides(start, middle, left, right, false);
                truth_value(and(left, right))
            }
            After::Or(right) => {
                let middle = self.deferred.mark();
                let right = self.value(*right);
                let (left, right) = (left.map(Num::truth), right.map(Num::truth));
                self.decides(start, middle, left, right, true);
                match (left, right) {
                    (Some(true), _) | (_, Some(true)) => Some(Num::Int(1)),
                    (Some(false), Some(false)) => Some(Num::Int(0)),
                    _ => None,
                }
            }
            // `IS NULL` and `IS NOT NULL` give 1 or 0, and never NULL.
            After::IsNull { not } => Some(Num::Int(i64::from(left.is_none() != *not))),
            After::Between { low, high } => self.between_value(left, *low, *high),
            After::In { list } => self.in_list(at, left, list),
            After::InSelect { index, .. } => self.in_select(left, *index, start),
            // An empty list does not need its left operand, so the errors of it are removed.
            After::EmptyIn { not } => {
                self.deferred.forget(start);
                Some(Num::Int(i64::from(*not)))
            }
            After::Not => not(left),
        }
    }

    /// The value of `x BETWEEN low AND high` for an `x` with the value `x`: `x >= low AND
    /// x <= high`, with the three-valued `AND`. Each operand is computed, as SQLite does outside
    /// a condition. A comparison that is 0 decides, as an operand of `AND` does: the errors of
    /// the other one are then removed (`decides`).
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::between`.
    fn between_value(&mut self, x: Option<Num>, low: Id, high: Id) -> Option<Num> {
        // The second comparison: the `BETWEEN` of the chain of `value` is the first one.
        self.tick(1);
        let middle = self.deferred.mark();
        let low = self.value(low);
        let above_low = compare(Token::GreaterEqual, x, low);
        let above_low = self.deferred.computed(above_low).map(Num::truth);
        let high_mark = self.deferred.mark();
        let high = self.value(high);
        let below_high = compare(Token::LessEqual, x, high);
        let below_high = self.deferred.computed(below_high).map(Num::truth);
        self.decides(middle, high_mark, above_low, below_high, false);
        truth_value(and(above_low, below_high))
    }

    /// Removes the errors of the operand of an `AND` or an `OR` that the result does not need:
    /// the other operand has the value `decider` (0 for `AND`, true for `OR`) and no error.
    /// The two comparisons of a `BETWEEN` are the operands of an `AND` here.
    /// `start` is the mark before the left operand and `middle` the mark before the right one.
    /// An error that stays, such as the overflow of `abs`, is an error in SQLite too.
    fn decides(
        &mut self,
        start: usize,
        middle: usize,
        left: Option<bool>,
        right: Option<bool>,
        decider: bool,
    ) {
        if middle == start && left == Some(decider) {
            self.deferred.forget(middle);
        } else if self.deferred.mark() == middle && right == Some(decider) {
            self.deferred.forget(start);
        }
    }

    /// The value of `x IN ( list )` for a list with one element or more: the matrix of section
    /// 8 of https://www.sqlite.org/lang_expr.html. `at` is the place of the `IN`. As in SQLite,
    /// the elements are computed up to the first equal one, which removes the errors before it.
    /// Each element is computed for a constant list of three or more (`constant`), and for an
    /// `IN` that SQLite can read with an index (`Compute::holds`), as SQLite does.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::in_list`.
    fn in_list(&mut self, at: Id, x: Option<Num>, list: &[Id]) -> Option<Num> {
        let tree = self.tree;
        let full = self.full_lists.contains(&at);
        // True when each element is computed. It is known at the first equal element.
        let mut each = None;
        // The mark of `deferred` before the list.
        let before_list = self.deferred.mark();
        let mut found = false;
        let mut has_null = false;
        for element in list {
            // Each element that is computed and compared is one unit of the work limit.
            self.tick(1);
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
            if found && each.is_none() {
                each = Some(full || (list.len() > 2 && constant(tree, list)));
            }
            if each == Some(false) {
                break;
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

/// True when the expression `id` is the integer literal 0 for SQLite's parser: the literal 0,
/// an `AND` with such an operand, and `IN ()`. It is the `zero` of `Shape` in the module `rules`.
/// SQLite's parser replaces such an `AND` with the literal 0, so it computes no operand of it.
/// The chain of left operands is walked in a loop. Sections `Parser::and` and `Shape` of
/// `docs/sqlite-measurements.md`.
pub(super) fn zero(tree: &Tree<'_>, mut id: Id) -> bool {
    loop {
        match tree.get(id) {
            Expr::Start(Start::Integer(0)) => return true,
            Expr::After {
                rest: After::EmptyIn { not },
                ..
            } => return !not,
            Expr::After {
                left,
                rest: After::And(right),
            } => {
                if zero(tree, *right) {
                    return true;
                }
                id = *left;
            }
            _ => return false,
        }
    }
}

/// The truth of the expression `id` in a condition when SQLite knows it with no value computed:
/// an integer literal, and an `AND` or an `OR` that SQLite's code of a condition replaces with
/// such an operand (`x OR 1` is 1, `x AND (0 OR 0)` is 0), with its operands replaced first.
/// `None` for each other expression. Section `always` of `docs/sqlite-measurements.md`.
fn always(tree: &Tree<'_>, id: Id) -> Option<bool> {
    let Expr::After { left, rest } = tree.get(id) else {
        return match tree.get(id) {
            Expr::Start(Start::Integer(integer)) => Some(*integer != 0),
            _ => None,
        };
    };
    let (and, right) = match rest {
        After::And(right) => (true, *right),
        After::Or(right) => (false, *right),
        _ => return None,
    };
    let (left, right) = (always(tree, *left), always(tree, right));
    // The operand that is left: the other one for a left operand that is true or a right one
    // that is false, and for a right operand that is true or a left one that is false.
    if left == Some(true) || right == Some(false) {
        if and { right } else { left }
    } else if right == Some(true) || left == Some(false) {
        if and { left } else { right }
    } else {
        None
    }
}

/// The terms of the `WHERE` `filter` of one table that SQLite reads with no index: the operands
/// of the `AND`s at the top, in the order of SQLite, the number of the first ones, which have
/// no column (`constant_term`) and come one time before the rows, and with `propagate` (a
/// `SELECT`) the columns whose constant SQLite puts in their place (`propagation`). `None` when
/// the order is not known here: a subquery or a column of the query around it.
/// Section `where_terms` of `docs/sqlite-measurements.md`.
pub(super) fn where_terms(
    tree: &Tree<'_>,
    filter: Id,
    propagate: bool,
) -> Option<(Vec<Id>, usize, Vec<Fixed>)> {
    let mut todo = vec![filter];
    while let Some(id) = todo.pop() {
        match tree.get(id) {
            Expr::Start(Start::Subquery { .. } | Start::Outer { .. })
            | Expr::After {
                rest: After::InSelect { .. },
                ..
            } => return None,
            _ => tree.parts(id, &mut todo),
        }
    }
    let split = split(tree, filter);
    let fixed = if propagate {
        propagation(tree, &split)
    } else {
        Vec::new()
    };
    let (mut ordered, rest): (Vec<Id>, Vec<Id>) = split
        .into_iter()
        .partition(|term| constant_term(tree, *term, &fixed, false));
    let first = ordered.len();
    ordered.extend(rest);
    Some((ordered, first, fixed))
}

/// The terms of a `WHERE` of a `SELECT` that `where_terms` does not order (an index, two tables
/// or more, a subquery). Sections `propagation` and `constant_term` of
/// `docs/sqlite-measurements.md`.
pub(super) struct OtherTerms {
    /// The terms that SQLite computes one time before the rows, in their order: no column, or
    /// none left after `propagation`.
    pub(super) before: Vec<Id>,
    /// Each other term, for `Compute::holds_terms`.
    pub(super) each: Vec<Id>,
    /// The terms of `each` with a column of `propagation` and no subquery, for
    /// `Compute::check_fixed`. A term with a subquery is not checked: the check would run the
    /// subquery one more time.
    pub(super) checked: Vec<Id>,
    /// The columns of `propagation`.
    pub(super) fixed: Vec<Fixed>,
}

/// The `OtherTerms` of the `WHERE` `filter` of a `SELECT`. With `one` (one table) a column of the
/// query around a subquery is a constant in `before`. With `one` false (two tables or more)
/// `before` has the terms only when one of them has a column of `propagation`: the rule of
/// before ticket #231, which computes no term with no column before the rows there.
pub(super) fn fixed_terms(tree: &Tree<'_>, filter: Id, one: bool) -> OtherTerms {
    let split = split(tree, filter);
    let fixed = propagation(tree, &split);
    let has_fixed = |term: &Id| {
        fixed
            .iter()
            .any(|one| one.source != *term && uses(tree, *term, one.column))
    };
    let (mut before, each): (Vec<Id>, Vec<Id>) = split
        .iter()
        .copied()
        .partition(|term| constant_term(tree, *term, &fixed, one));
    if !one && !before.iter().any(has_fixed) {
        before.clear();
    }
    let checked = each
        .iter()
        .copied()
        .filter(|term| has_fixed(term) && !subquery(tree, *term))
        .collect();
    OtherTerms {
        before,
        each,
        checked,
        fixed,
    }
}

/// True when the expression `id` has a subquery.
fn subquery(tree: &Tree<'_>, id: Id) -> bool {
    let mut todo = vec![id];
    while let Some(at) = todo.pop() {
        match tree.get(at) {
            Expr::Start(Start::Subquery { .. })
            | Expr::After {
                rest: After::InSelect { .. },
                ..
            } => return true,
            _ => tree.parts(at, &mut todo),
        }
    }
    false
}

/// The operands of the `AND`s at the top of the `WHERE` `filter`, in the order of the tokens.
/// No `AND` under the top is the literal 0 when the top is not: `zero` has the rule.
fn split(tree: &Tree<'_>, filter: Id) -> Vec<Id> {
    let whole = zero(tree, filter);
    let mut split = Vec::new();
    let mut todo = vec![filter];
    while let Some(id) = todo.pop() {
        match tree.get(id) {
            Expr::After {
                left,
                rest: After::And(right),
            } if !whole => todo.extend([*right, *left]),
            _ => split.push(id),
        }
    }
    split
}

/// A column of a `WHERE` whose constant SQLite puts in its place in each term but `source`.
#[derive(Clone, Copy)]
pub(super) struct Fixed {
    /// The place of the column in the row.
    pub(super) column: usize,
    /// The constant.
    pub(super) constant: Id,
    /// The term `column = constant` or `constant = column`.
    pub(super) source: Id,
}

/// The columns of the terms `terms` of the `WHERE` of a `SELECT` whose constant SQLite puts in
/// their place, in the order in which their constants are computed. A term `column = constant`
/// or `constant = column` gives one: the last such term of a column, and not a constant that is
/// a `CAST` or a column. A column in place of which a constant is put counts as a constant in a
/// later round, as in `a = 7 AND b = a + 0`. Section `propagation` of
/// `docs/sqlite-measurements.md`.
fn propagation(tree: &Tree<'_>, terms: &[Id]) -> Vec<Fixed> {
    let mut fixed: Vec<Fixed> = Vec::new();
    loop {
        let mut found: Vec<Fixed> = Vec::new();
        for term in terms.iter().rev() {
            let Some((column, constant)) = source(tree, *term, &fixed) else {
                continue;
            };
            let known = |other: &Fixed| other.column == column;
            if !fixed.iter().any(known) && !found.iter().any(known) {
                found.push(Fixed {
                    column,
                    constant,
                    source: *term,
                });
            }
        }
        if found.is_empty() {
            return fixed;
        }
        fixed.extend(found);
    }
}

/// The column and the constant of the term `term`, when it is `column = constant` or
/// `constant = column` with the columns of `fixed`: `propagation` has the rule.
fn source(tree: &Tree<'_>, term: Id, fixed: &[Fixed]) -> Option<(usize, Id)> {
    let Expr::After {
        left,
        rest: After::Comparison(Token::Equal, right),
    } = tree.get(term)
    else {
        return None;
    };
    let in_term = |index: usize| is_fixed(fixed, term, index);
    for (column, value) in [(*left, *right), (*right, *left)] {
        let Expr::Start(Start::Column { index, .. }) = tree.get(column) else {
            continue;
        };
        let typed = matches!(
            tree.get(value),
            Expr::Start(Start::Column { .. } | Start::Outer { .. } | Start::Cast { .. })
        );
        if !typed && !in_term(*index) && constant_with(tree, &[value], &in_term, false) {
            return Some((*index, value));
        }
    }
    None
}

/// True when the expression `id` has the column `column`.
pub(super) fn uses(tree: &Tree<'_>, id: Id, column: usize) -> bool {
    let mut todo = vec![id];
    while let Some(at) = todo.pop() {
        match tree.get(at) {
            Expr::Start(Start::Column { index, .. }) if *index == column => return true,
            _ => tree.parts(at, &mut todo),
        }
    }
    false
}

/// True when the column `index` of the term `term` has a constant in its place (`fixed`).
fn is_fixed(fixed: &[Fixed], term: Id, index: usize) -> bool {
    fixed
        .iter()
        .any(|one| one.column == index && one.source != term)
}

/// True when the term `term` of a `WHERE` is constant with the constants of `fixed` in place of
/// their columns: SQLite computes it one time before the rows, on each plan. With `outer` a column
/// of the query around a subquery is a constant too: SQLite computes such a term before the rows
/// of the subquery, for each row of the query around it. A term with `changes()` is not
/// constant: SQLite computes it with the rows. Section `constant_term` of
/// `docs/sqlite-measurements.md`.
fn constant_term(tree: &Tree<'_>, term: Id, fixed: &[Fixed], outer: bool) -> bool {
    constant_with(tree, &[term], &|index| is_fixed(fixed, term, index), outer)
        && !changes(tree, term)
}

/// True when the expression `id` reads nothing of a row: no column, no column of the query
/// around it, no subquery, no aggregate function and no `changes()`. Each row then gets the
/// same value of it. Unlike `constant`, an `AND` that is the literal 0 with a column in it is
/// no such expression: the engine can compute its column.
pub(super) fn reads_no_row(tree: &Tree<'_>, id: Id) -> bool {
    let mut todo = vec![id];
    while let Some(at) = todo.pop() {
        match tree.get(at) {
            Expr::Start(
                Start::Column { .. }
                | Start::Outer { .. }
                | Start::Subquery { .. }
                | Start::CountStar { .. }
                | Start::Call {
                    function: Function::Changes,
                    ..
                },
            )
            | Expr::After {
                rest: After::InSelect { .. },
                ..
            } => return false,
            Expr::Start(Start::Call { function, .. }) if function.is_aggregate() => {
                return false;
            }
            _ => tree.parts(at, &mut todo),
        }
    }
    true
}

/// True when the expression `id` calls `changes()`.
fn changes(tree: &Tree<'_>, id: Id) -> bool {
    let mut todo = vec![id];
    while let Some(at) = todo.pop() {
        match tree.get(at) {
            Expr::Start(Start::Call {
                function: Function::Changes,
                ..
            }) => return true,
            _ => tree.parts(at, &mut todo),
        }
    }
    false
}

/// True when each element of `list` is constant for SQLite: it has no column, no column of
/// the query around it, no aggregate function and no subquery. An `IN ()` and an `AND` that is
/// the literal 0 (`zero`) are literals there, also with a column in them. It walks with a list.
/// Measurements: `docs/sqlite-measurements.md`, section `Parser::in_list`.
fn constant(tree: &Tree<'_>, list: &[Id]) -> bool {
    constant_with(tree, list, &|_| false, false)
}

/// `constant`, where a column `index` with `fixed(index)` is a constant too, and with `outer` a
/// column of the query around it.
fn constant_with(tree: &Tree<'_>, list: &[Id], fixed: &dyn Fn(usize) -> bool, outer: bool) -> bool {
    let mut todo = list.to_vec();
    while let Some(id) = todo.pop() {
        match tree.get(id) {
            Expr::Start(Start::Column { index, .. }) if fixed(*index) => {}
            Expr::Start(Start::Outer { .. }) if outer => {}
            Expr::Start(
                Start::Column { .. }
                | Start::Outer { .. }
                | Start::Subquery { .. }
                | Start::CountStar { .. },
            )
            | Expr::After {
                rest: After::InSelect { .. },
                ..
            } => return false,
            Expr::Start(Start::Call { function, .. }) if function.is_aggregate() => {
                return false;
            }
            Expr::After {
                rest: After::EmptyIn { .. },
                ..
            } => {}
            Expr::After {
                left,
                rest: After::And(right),
            } => {
                if zero(tree, id) {
                    continue;
                }
                // No `AND` of the chain of left operands is the literal 0 either, so the
                // chain goes into the list without a second `zero` for each `AND` of it.
                todo.push(*right);
                let mut left = *left;
                while let Expr::After {
                    left: next,
                    rest: After::And(right),
                } = tree.get(left)
                {
                    todo.push(*right);
                    left = *next;
                }
                todo.push(left);
            }
            _ => tree.parts(id, &mut todo),
        }
    }
    true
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
