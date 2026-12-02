//! Subqueries in an expression of a `SELECT`: `<expr> [NOT] IN ( <select> )`, `( <select> )`
//! as an operand, and `EXISTS ( <select> )`.
//!
//! The parser reads a subquery to its `)` with a parser of its own, and keeps the `Plan`.
//! A subquery that names no column of the query around it runs one time for a statement.
//! A subquery that names one runs for each row of that query. In an `IN`, a name is only a
//! column of the subquery. A subquery is an error in each statement that is not a `SELECT`.
//! The syntax and the values are from https://www.sqlite.org/lang_expr.html.
//! Measurements: `docs/sqlite-measurements.md`, sections `mod subquery`, `Parser::subselect`,
//! `Rows`, `Parser::outer_column`, `Compute::subquery` and `own_aggregates`.

use std::cell::OnceCell;
use std::collections::HashSet;

use super::aggregate::find;
use super::compute::{Compute, truth_value};
use super::rules::too_high;
use super::tables::{Key, Need, Plan, key, lookup, resolve};
use super::tree::{After, Expr, Id, Start};
use super::value::{Cell, Num, text_in_expression};
use super::{Error, MAX_DEPTH, MAX_EXPR_HEIGHT, Parser, too_deep};
use crate::lexer::Token;

/// One subquery of a statement.
pub(super) struct Subquery<'a> {
    plan: Plan<'a>,
    /// True when the subquery names a column of the query around it.
    correlated: bool,
    /// The rows of the subquery of an `IN`, after its one run.
    rows: OnceCell<Rows>,
    /// The value of an operand or of an `EXISTS` that is not `correlated`, after its one run.
    value: OnceCell<Option<Num>>,
}

/// The place of a subquery in an expression.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    /// `x IN ( <select> )`: one result column, and no name of the query around it.
    In,
    /// `( <select> )` as an operand: one result column.
    Operand,
    /// `EXISTS ( <select> )`: each number of result columns.
    Exists,
}

/// The rows of the subquery of an `IN`, as a set: the list of the matrix of section 8 of
/// https://www.sqlite.org/lang_expr.html. `Key` has the rule for two values that are equal.
/// SQLite compares an integer and a real number of an `IN` with a subquery by their exact
/// numbers, or as two real numbers: that depends on the types of the columns. For an integer
/// that no real number is equal to, the two can differ, so `has` gives an error there.
/// Measurements: `docs/sqlite-measurements.md`, section `Rows`.
struct Rows {
    keys: HashSet<Key>,
    /// True when the subquery has no row.
    empty: bool,
    /// True when a row is NULL.
    null: bool,
    /// True when a row is a real number.
    real: bool,
    /// True when a row is an integer that no real number is equal to.
    wide: bool,
}

/// True when a real number is equal to the integer.
fn has_real(integer: i64) -> bool {
    (integer as f64) as i128 == i128::from(integer)
}

impl Rows {
    /// The set of the rows of a subquery with one result column.
    fn of(rows: Vec<Vec<Cell>>) -> Result<Rows, Error> {
        let mut set = Rows {
            keys: HashSet::new(),
            empty: rows.is_empty(),
            null: false,
            real: false,
            wide: false,
        };
        for row in rows {
            match row.first() {
                Some(Cell::Null) => set.null = true,
                Some(Cell::Int(integer)) => set.wide |= !has_real(*integer),
                Some(Cell::Real(_)) => set.real = true,
                // SQLite compares the text. That is not built.
                Some(Cell::Text(_)) => return Err(text_in_expression()),
                None => return Err(Error("the row of the subquery has no value".to_string())),
            }
            if let Some(cell) = row.first().filter(|cell| **cell != Cell::Null) {
                set.keys.insert(key(cell));
            }
        }
        Ok(set)
    }

    /// The value of `x IN` these rows: 0 for no row, also when `x` is NULL, and the matrix
    /// for one row or more.
    fn has(&self, x: Option<Num>) -> Result<Option<Num>, Error> {
        if self.empty {
            return Ok(Some(Num::Int(0)));
        }
        let Some(x) = x else {
            return Ok(None);
        };
        let unclear = match x {
            Num::Int(integer) => self.real && !has_real(integer),
            Num::Real(_) => self.wide,
        };
        if unclear {
            return Err(Error(
                "IN with a subquery that compares a real number and an integer that no real \
                 number is equal to is not supported"
                    .to_string(),
            ));
        }
        let found = self.keys.contains(&key(&Cell::of(Some(x))));
        Ok(truth_value(if found {
            Some(true)
        } else if self.null {
            None
        } else {
            Some(false)
        }))
    }
}

/// The error of SQLite for a subquery with `columns` result columns where one is needed.
fn one_column(columns: usize) -> Result<(), Error> {
    if columns == 1 {
        return Ok(());
    }
    Err(Error(format!(
        "sub-select returns {columns} columns - expected 1"
    )))
}

/// The error for an aggregate function in a subquery, when its argument names a column of
/// the query around the subquery and no column of the subquery. SQLite computes such a
/// function over the rows of the query around the subquery. That is not built.
/// `roots` are the expressions of the subquery that can have an aggregate function: its
/// items, its `HAVING` and the terms of its `ORDER BY`.
/// Measurements: `docs/sqlite-measurements.md`, section `own_aggregates`.
pub(super) fn own_aggregates(parser: &Parser<'_>, roots: &[Id]) -> Result<(), Error> {
    if parser.outer_used.is_empty() {
        return Ok(());
    }
    let tree = &parser.tree;
    for id in roots {
        for aggregate in find(tree, *id).aggregates {
            // The expressions of the arguments, with no recursion.
            let mut todo = Vec::new();
            tree.parts(aggregate, &mut todo);
            let (mut own, mut outer) = (false, false);
            while let Some(id) = todo.pop() {
                match tree.get(id) {
                    Expr::Start(Start::Column { .. }) => own = true,
                    Expr::Start(Start::Outer { .. }) => outer = true,
                    _ => tree.parts(id, &mut todo),
                }
            }
            if outer && !own {
                return Err(Error(
                    "an aggregate function over a column of the outer query is not supported"
                        .to_string(),
                ));
            }
        }
    }
    Ok(())
}

impl<'a> Parser<'a> {
    /// The rest of `x [NOT] IN ( <select> )`. The parser is at `SELECT`, after the `(`.
    /// `NOT IN` is the `NOT` of the `IN`, and one level higher.
    /// Measurements: `docs/sqlite-measurements.md`, section `mod subquery`.
    pub(super) fn in_select(&mut self, x: Id, not: bool) -> Id {
        let (index, height) = match self.subselect(Form::In) {
            Ok(subquery) => subquery,
            Err(error) => return self.stop(vec![x], error),
        };
        let inside = self.after(x, After::InSelect { index, height });
        if not {
            self.after(inside, After::Not)
        } else {
            inside
        }
    }

    /// `x IN ( ( <select> ) )`: SQLite reads a list whose one element is a subquery as
    /// `x IN ( <select> )`, so the rows of the subquery are the list. Gives `None` for each
    /// other element. A subquery that names a column of this query is an error there, as
    /// it is in the subquery of each `IN`. SQLite gives a value.
    /// Measurements: `docs/sqlite-measurements.md`, section `mod subquery`.
    pub(super) fn in_one_subquery(&mut self, x: Id, element: Id) -> Option<Id> {
        let Expr::Start(Start::Subquery {
            index,
            exists: false,
            height,
            outer,
        }) = self.tree.get(element)
        else {
            return None;
        };
        let (index, height, correlated) = (*index, *height, !outer.is_empty());
        if correlated {
            let error = "IN with a subquery that names a column of the outer query is not \
                         supported";
            return Some(self.stop(vec![x], Error(error.to_string())));
        }
        Some(self.after(x, After::InSelect { index, height }))
    }

    /// `( <select> )` as an operand. The parser is at `SELECT`, after the `(`.
    /// Its value is the first column of the first row of the subquery: `Compute::subquery`
    /// has it.
    pub(super) fn operand_select(&mut self) -> Id {
        self.subquery(Form::Operand)
    }

    /// `EXISTS ( <select> )`. The parser is at `EXISTS`. Each other token after `EXISTS` is
    /// an error, as in SQLite. `NOT EXISTS` is the `NOT` of `Parser::unary` around it.
    pub(super) fn exists(&mut self) -> Id {
        self.pos += 1;
        if self.peek() != Some(Token::LeftParen) || !self.word_at(1, "SELECT") {
            return self.stop_unexpected(Vec::new());
        }
        self.pos += 1;
        self.subquery(Form::Exists)
    }

    /// The expression of a subquery that is an operand or an `EXISTS`.
    fn subquery(&mut self, form: Form) -> Id {
        match self.subselect(form) {
            Ok((index, height)) => {
                let outer = self.subqueries[index].plan.parser.outer_used.clone();
                self.start(Start::Subquery {
                    index,
                    exists: form == Form::Exists,
                    height,
                    outer,
                })
            }
            Err(error) => self.stop(Vec::new(), error),
        }
    }

    /// Reads a subquery to its `)`. The parser is at `SELECT`, after the `(`. Gives the place
    /// of the subquery in `subqueries`, and the height of its highest expression.
    /// The subquery is each `SELECT` that the engine runs, and each error of it that does not
    /// depend on a row is an error here. It counts for `MAX_DEPTH`.
    /// Measurements and the heights: `docs/sqlite-measurements.md`, section `Parser::subselect`.
    fn subselect(&mut self, form: Form) -> Result<(usize, usize), Error> {
        let Some(tables) = self.database else {
            let error = "a subquery is not supported in this statement";
            return Err(Error(error.to_string()));
        };
        if self.depth == MAX_DEPTH {
            return Err(too_deep());
        }
        // The `)` of the subquery.
        let mut open = 0usize;
        let mut end = None;
        for (at, token) in self.tokens.iter().enumerate().skip(self.pos) {
            match token {
                Token::LeftParen => open += 1,
                Token::RightParen if open == 0 => {
                    end = Some(at);
                    break;
                }
                Token::RightParen => open -= 1,
                _ => {}
            }
        }
        let Some(end) = end else {
            return Err(Error("unexpected end of the statement".to_string()));
        };
        let mut inner = Parser::new(self.tokens[self.pos..end].to_vec());
        inner.database = Some(tables);
        inner.depth = self.depth + 1;
        // The subquery of an `IN` has no name of this query: the decision of ticket #119.
        if form != Form::In {
            inner.outer = self.sources.clone();
        }
        let plan = if form == Form::Exists {
            Plan::prepare(inner, tables, &|_| Ok(()))?
        } else {
            Plan::prepare(inner, tables, &one_column)?
        };
        self.pos = end + 1;
        // A `*` and the number of an `ORDER BY` have height 1.
        let height = plan.parser.height.max(1);
        self.inside = self.inside.max(plan.parser.load.max(1));
        self.subqueries.push(Subquery {
            correlated: !plan.parser.outer_used.is_empty(),
            plan,
            rows: OnceCell::new(),
            value: OnceCell::new(),
        });
        Ok((self.subqueries.len() - 1, height))
    }

    /// A name in a subquery that is no column of the `FROM` of the subquery: a column of
    /// the `FROM` of the query around it, with the rules of `resolve`. A name that is no
    /// column there is an error, also when a query two levels out has it. SQLite gives a
    /// value for that one. Such a name is `Parser::no_column`, and an ambiguous name stops.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::outer_column`.
    pub(super) fn outer_column(&mut self, table: Option<&str>, column: &str) -> Id {
        match resolve(&self.outer, table, column) {
            Ok(index) => {
                if !self.outer_used.contains(&index) {
                    self.outer_used.push(index);
                }
                self.start(Start::Outer {
                    index,
                    with_table: table.is_some(),
                })
            }
            Err(error) if matches!(lookup(&self.outer, table, column), Ok(None)) => {
                self.no_column(error)
            }
            Err(error) => self.stop(Vec::new(), error),
        }
    }

    /// Counts the expression of the height `height` that `checked` read, for the heights of
    /// a subquery. SQLite adds the height of an expression of a subquery to the height of the
    /// expression around the subquery, and the sum is 1000 at most.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::subselect`.
    pub(super) fn measured(&mut self, height: usize) -> Result<(), Error> {
        let load = height + self.inside;
        if load > MAX_EXPR_HEIGHT {
            return Err(too_high());
        }
        self.height = self.height.max(height);
        self.load = self.load.max(load);
        Ok(())
    }
}

impl<'t, 'a> Compute<'t, 'a> {
    /// The value of `x IN ( <select> )` for the subquery `index` of the statement.
    /// `start` is the mark of `deferred` before `x`: a subquery with no row does not need
    /// `x`, so the errors of arithmetic of `x` are removed, as for an empty list.
    /// Each error of the subquery stays: no `IN` around it removes it.
    pub(super) fn in_select(&mut self, x: Option<Num>, index: usize, start: usize) -> Option<Num> {
        let rows = match self.rows(index) {
            Ok(rows) => rows,
            Err(error) => return self.deferred.stays(Err(error)),
        };
        if rows.empty {
            self.deferred.forget(start);
        }
        let value = rows.has(x);
        self.deferred.stays(value)
    }

    /// The rows of the subquery `index` of an `IN`. The first call runs the subquery, and
    /// each later call of the statement has the same rows: the subquery names no column of
    /// the query around it. So the limit of row combinations counts it one time.
    fn rows(&mut self, index: usize) -> Result<&'t Rows, Error> {
        let subquery = self.at(index)?;
        if let Some(rows) = subquery.rows.get() {
            return Ok(rows);
        }
        let rows = Rows::of(self.run(subquery, Need::Each)?)?;
        Ok(subquery.rows.get_or_init(|| rows))
    }

    /// The subquery `index` of the statement.
    fn at(&self, index: usize) -> Result<&'t Subquery<'a>, Error> {
        let subqueries: &'t [Subquery<'a>] = self.subqueries;
        match subqueries.get(index) {
            Some(subquery) => Ok(subquery),
            None => Err(Error(format!("the statement has no subquery {index}"))),
        }
    }

    /// Runs a subquery for the row of this query. Each run counts its row combinations for
    /// the limit of the database, and its rows do not count for the limit of result rows.
    /// `need` says which rows the caller needs: `Plan::run` has the rules.
    fn run(&mut self, subquery: &Subquery<'_>, need: Need) -> Result<Vec<Vec<Cell>>, Error> {
        let Some(limits) = self.limits.as_deref_mut() else {
            let error = "a subquery is not supported in this statement";
            return Err(Error(error.to_string()));
        };
        subquery.plan.run(limits, &self.row, need)
    }

    /// The value of the subquery `index` as an operand: the first column of its first row, and
    /// NULL when it has no row. `first` in the module `tables` has the rule of the first row.
    /// `EXISTS` gives 1 when the subquery has one row or more, and 0 when it has none, and
    /// computes no item of the subquery: `Plan::run` has that rule.
    /// A subquery that names no column of this query runs one time for a statement. Each run is
    /// one unit of the work limit, besides its rows, and the value of a run before is none.
    /// Each error of the subquery stays: no `IN` around it removes it.
    /// Measurements: `docs/sqlite-measurements.md`, section `Compute::subquery`.
    pub(super) fn subquery(&mut self, index: usize, exists: bool) -> Option<Num> {
        let value = self.answer(index, exists);
        self.deferred.stays(value)
    }

    fn answer(&mut self, index: usize, exists: bool) -> Result<Option<Num>, Error> {
        let subquery = self.at(index)?;
        if let Some(value) = subquery.value.get() {
            return Ok(*value);
        }
        // One unit of the work limit for each run.
        self.tick(1);
        let value = if exists {
            let rows = self.run(subquery, Need::Presence)?;
            Some(Num::Int(i64::from(!rows.is_empty())))
        } else {
            let rows = self.run(subquery, Need::First)?;
            match rows.first().and_then(|row| row.first()) {
                None | Some(Cell::Null) => None,
                Some(Cell::Int(integer)) => Some(Num::Int(*integer)),
                Some(Cell::Real(real)) => Some(Num::Real(*real)),
                // SQLite gives the text. A text is no value of an expression here.
                Some(Cell::Text(_)) => return Err(text_in_expression()),
            }
        };
        if !subquery.correlated {
            subquery.value.get_or_init(|| value);
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests;
