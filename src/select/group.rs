//! `GROUP BY <term> {, <term>}` and `HAVING <expr>` in a `SELECT`, and the groups of a
//! `SELECT` with an aggregate function.
//!
//! A term is the number of a result column, the alias of one, or an expression. The result has
//! one row for each group: the row combinations that the `WHERE` keeps and that have the same
//! values in each term. With no `GROUP BY`, an aggregate function makes all of them one group.
//! Section 2.4 of https://www.sqlite.org/lang_select.html has the rules of SQLite.
//! An expression of a group names the terms and aggregate functions: each other column is
//! the rule of `Bare` in the module `aggregate`, or an error. SQLite gives a value.
//! Measurements: `docs/sqlite-measurements.md`, section `mod group`.

use std::collections::HashMap;

use super::aggregate::{Aggregates, Chosen, find, find_outside};
use super::order::{Order, compare_keys, integer};
use super::tables::{Item, Key, Output, Rows, Slot, key, lookup};
use super::tree::{Expr, Function, Id, Start, Tree};
use super::value::{Cell, text_in_expression};
use super::{Compute, Error, Parser};
use crate::lexer::Token;

/// The `GROUP BY` and the `HAVING` of one `SELECT`, as the parser read them, and what
/// `resolve` found in the expressions of the `SELECT`.
pub(super) struct Grouping {
    terms: Vec<Slot>,
    /// True when the `SELECT` has a `GROUP BY`. With none, all rows are one group, and that
    /// group is there with no row too.
    by: bool,
    having: Option<Id>,
    /// The aggregate functions of the items, the `HAVING` and the `ORDER BY`, from the left.
    aggregates: Vec<Id>,
    /// The columns that are no term and in no aggregate function, when the one aggregate
    /// function of the `SELECT` is a `MIN` or a `MAX`: `Bare` in the module `aggregate`.
    bare: Option<Vec<usize>>,
    /// True when the `HAVING` has such a column.
    having_bare: bool,
    /// True when one of `aggregates` is a `MIN` or a `MAX`. SQLite 3.46.1 then takes the
    /// value of a term from the row of the minimum or maximum, and not from the first row:
    /// `Groups::add`. Measurements: `docs/sqlite-measurements.md`, section `Groups`.
    min_max: bool,
    /// True when an item, the `HAVING` or an `ORDER BY` term reads a term outside an
    /// aggregate function. With none, the value of a term leaves no group: `Groups::add`.
    reads_terms: bool,
}

impl<'a> Parser<'a> {
    /// Reads `[GROUP BY <term> {, <term>}] [HAVING <expr>]`. Gives `None` when the `SELECT`
    /// has neither and `aggregate` is false: that is true when an item has an aggregate
    /// function. A `HAVING` with no `GROUP BY` and no such item is an error, as in SQLite.
    /// `outputs` are the result columns. The parser stops after the last part that it read.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::group_by`.
    pub(super) fn group_by(
        &mut self,
        outputs: &[Output<'a>],
        aggregate: bool,
    ) -> Result<Option<Grouping>, Error> {
        let by = self.keyword("GROUP");
        let mut terms = Vec::new();
        if by {
            if !self.keyword("BY") {
                return Err(self.unexpected());
            }
            loop {
                let term = self.group_term(outputs, terms.len() + 1)?;
                terms.push(term);
                if self.peek() != Some(Token::Comma) {
                    break;
                }
                self.pos += 1;
            }
        }
        let having = self.having(by || aggregate)?;
        if !by && !aggregate {
            return Ok(None);
        }
        Ok(Some(Grouping {
            terms,
            by,
            having,
            aggregates: Vec::new(),
            bare: None,
            having_bare: false,
            min_max: false,
            reads_terms: true,
        }))
    }

    /// Reads `HAVING <expr>`, or nothing when the next token is not `HAVING`. `grouped` is
    /// true for a `SELECT` with a `GROUP BY` or with an aggregate function in an item. For each
    /// other `SELECT`, SQLite gives "HAVING clause on a non-aggregate query", and the error
    /// here is the one for a token that the grammar does not permit.
    pub(super) fn having(&mut self, grouped: bool) -> Result<Option<Id>, Error> {
        if !self.at("HAVING") {
            return Ok(None);
        }
        if !grouped {
            return Err(self.unexpected());
        }
        self.pos += 1;
        Ok(Some(self.checked(false)?))
    }

    /// Reads one term of a `GROUP BY`: the term number `number`, from 1. A name that is a
    /// column of the `FROM` is that column, and if not, the first result column with that
    /// alias. An integer literal is the number of a result column, and each other expression
    /// is the term. An aggregate function in the term is the error of SQLite.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::group_by`.
    fn group_term(&mut self, outputs: &[Output<'a>], number: usize) -> Result<Slot, Error> {
        let alias = self
            .lone_name(&["HAVING", "ORDER", "LIMIT"])
            .filter(|(name, _)| matches!(lookup(&self.sources, None, name), Ok(None)))
            .and_then(|(name, tokens)| Some((Output::named(outputs, name)?, tokens)));
        let slot = if let Some((output, tokens)) = alias {
            self.pos += tokens;
            outputs[output].slot
        } else {
            let id = self.checked(false)?;
            match integer(&self.tree, id) {
                None => Slot::of(&self.tree, id),
                Some(written) => {
                    let column = usize::try_from(written)
                        .ok()
                        .filter(|column| (1..=outputs.len()).contains(column));
                    let Some(column) = column else {
                        return Err(Error(format!(
                            "GROUP BY term {number} out of range - should be between 1 and {}",
                            outputs.len()
                        )));
                    };
                    outputs[column - 1].slot
                }
            }
        };
        if let Slot::Expr(id) = slot
            && !find(&self.tree, id).aggregates.is_empty()
        {
            let error = "aggregate functions are not allowed in the GROUP BY clause";
            return Err(Error(error.to_string()));
        }
        Ok(slot)
    }
}

impl Grouping {
    /// True when the `SELECT` has a `GROUP BY`.
    pub(super) fn by(&self) -> bool {
        self.by
    }

    /// The `HAVING`.
    pub(super) fn having_expr(&self) -> Option<Id> {
        self.having
    }

    /// Finds the aggregate functions of the items, of the `HAVING` and of `hidden`, which are
    /// the `ORDER BY` terms that are no result column. A column that is no term and in no
    /// aggregate function is an error, but for the rule of `Bare` in the module `aggregate`.
    /// `Plan::prepare` calls it before a row is read.
    /// Measurements: `docs/sqlite-measurements.md`, sections `mod group` and `Bare`.
    pub(super) fn resolve(
        &mut self,
        tree: &Tree<'_>,
        items: &[Item],
        hidden: &[Slot],
    ) -> Result<(), Error> {
        let terms = &self.terms;
        let is_term = |column: &usize| terms.contains(&Slot::Column(*column));
        // True when an expression of a group reads a term outside an aggregate function.
        let reads = std::cell::Cell::new(false);
        // An expression that is a term has the same value in each row of a group.
        let covered = |id: Id| {
            let slot = Slot::of(tree, id);
            let covered = terms.iter().any(|term| term.same(slot, tree));
            reads.set(reads.get() || covered);
            covered
        };
        let mut aggregates = Vec::new();
        let mut bare: Vec<usize> = Vec::new();
        let mut scan = |id: Id, bare: &mut Vec<usize>| {
            let found = find_outside(tree, id, &covered);
            aggregates.extend(found.aggregates);
            reads.set(reads.get() || found.columns.iter().any(is_term));
            bare.extend(found.columns.iter().filter(|column| !is_term(column)));
        };
        for item in items {
            match item {
                Item::Columns(columns) => {
                    reads.set(reads.get() || columns.iter().any(is_term));
                    bare.extend(columns.iter().filter(|column| !is_term(column)));
                }
                Item::Expr(id) => scan(*id, &mut bare),
            }
        }
        let before = bare.len();
        if let Some(having) = self.having {
            scan(having, &mut bare);
        }
        let having_bare = bare.len() > before;
        for slot in hidden {
            match slot {
                Slot::Column(column) if is_term(column) => reads.set(true),
                Slot::Column(column) => bare.push(*column),
                Slot::Expr(id) => scan(*id, &mut bare),
            }
        }
        self.reads_terms = reads.get();
        self.bare = None;
        if !bare.is_empty() {
            let one = match aggregates[..] {
                [only] => matches!(
                    tree.get(only),
                    Expr::Start(Start::Call {
                        function: Function::Min | Function::Max,
                        ..
                    })
                ),
                _ => false,
            };
            if !one {
                return Err(Error(if self.by {
                    "a column that is not in the GROUP BY is not supported".to_string()
                } else {
                    "a column outside an aggregate function is not supported in a SELECT \
                     with an aggregate function"
                        .to_string()
                }));
            }
            bare.sort_unstable();
            bare.dedup();
            self.bare = Some(bare);
        }
        self.min_max = aggregates.iter().any(|id| {
            matches!(
                tree.get(*id),
                Expr::Start(Start::Call {
                    function: Function::Min | Function::Max,
                    ..
                })
            )
        });
        self.aggregates = aggregates;
        self.having_bare = having_bare;
        Ok(())
    }

    /// The empty groups of one run of the `SELECT`. `width` is the number of columns of the
    /// row of all tables. `ordered` is true when the engine and SQLite read the row
    /// combinations in the same order: `same_order` in the module `tables`. `bare_ordered`
    /// is that for the columns of `Bare`: `insert_order` in the module `tables`.
    pub(super) fn groups<'g>(
        &'g self,
        tree: &Tree<'_>,
        width: usize,
        ordered: bool,
        bare_ordered: bool,
    ) -> Groups<'g> {
        let bare = self.bare.as_deref();
        Groups {
            grouping: self,
            template: Aggregates::new(tree, &self.aggregates, bare, bare_ordered),
            width,
            ordered,
            index: HashMap::new(),
            list: Vec::new(),
        }
    }

    /// The order in which SQLite 3.46.1 gives the groups of a `GROUP BY`, when it reads no
    /// index. `keys` are the columns of the row that are an `INTEGER PRIMARY KEY`, and
    /// `tables` is the number of tables. A term that is such a key: `key_order`. Each other
    /// term is ascending, but when the `ORDER BY` has as many terms as the `GROUP BY`: then
    /// term `n` has the `DESC` of term `n` of the `ORDER BY`. `None` is an order that is not
    /// measured. Measurements: `docs/sqlite-measurements.md`, section `Grouping::directions`.
    pub(super) fn directions(
        &self,
        tree: &Tree<'_>,
        order: &Order,
        keys: &[usize],
        tables: usize,
    ) -> Option<GroupOrder> {
        let key = self.key_order(keys, tables);
        if let Some(Some(at)) = key {
            return Some(GroupOrder::Key(at));
        }
        let ascending = vec![false; self.terms.len()];
        if order.terms.len() != self.terms.len() {
            return Some(GroupOrder::Terms(ascending));
        }
        let descending = order.descending();
        if !descending.contains(&true) {
            return Some(GroupOrder::Terms(ascending));
        }
        let mut pairs = self.terms.iter().enumerate();
        let repeats = pairs.any(|(at, term)| self.terms[..at].iter().any(|t| t.same(*term, tree)));
        (key.is_none() && !repeats && !order.repeats()).then_some(GroupOrder::Terms(descending))
    }

    /// The term of an `INTEGER PRIMARY KEY` that gives the order of the groups in SQLite
    /// 3.46.1: it reads that table in the order of the key and makes no sort for the groups.
    /// With one table, a term that is its key; with more, the one term of a `GROUP BY` that
    /// is a key. `Some(None)` is a term that is a key next to other terms of more tables: an
    /// order that is measured with no `DESC` only. `None` is no such term.
    /// Measurements: `docs/sqlite-measurements.md`, section `Grouping::directions`.
    fn key_order(&self, keys: &[usize], tables: usize) -> Option<Option<usize>> {
        let is_key = |term: &Slot| matches!(term, Slot::Column(column) if keys.contains(column));
        let at = self.terms.iter().position(is_key)?;
        Some((tables == 1 || self.terms.len() == 1).then_some(at))
    }
}

/// The order of the groups of a `GROUP BY` in SQLite 3.46.1: `Grouping::directions`.
pub(super) enum GroupOrder {
    /// By the terms, each one with `DESC` when its entry is true.
    Terms(Vec<bool>),
    /// By the term at this place, ascending: an `INTEGER PRIMARY KEY`.
    Key(usize),
}

/// One group: its first row combination, the values of its terms in that row combination,
/// the number of its row combinations, and its aggregate functions.
struct Group {
    first: Vec<Cell>,
    keys: Vec<Cell>,
    rows: u64,
    aggregates: Aggregates,
}

/// The groups of one `SELECT`: one entry for each group, with one row combination.
/// Two row combinations are in one group when the keys of their terms are equal: `Key` has
/// the rule, so NULL is one group, and so are an integer and a real number with the same
/// value. An expression of a group has its value from the first row combination of the
/// group, as in SQLite. Measurements: `docs/sqlite-measurements.md`, section `Groups`.
pub(super) struct Groups<'g> {
    grouping: &'g Grouping,
    /// The empty aggregate functions of a new group.
    template: Aggregates,
    width: usize,
    ordered: bool,
    /// The place of each group in `list`.
    index: HashMap<Vec<Key>, usize>,
    /// The groups in the order of the first row combination of each one.
    list: Vec<Group>,
}

impl Groups<'_> {
    /// Puts the row combination of `compute`, which the `WHERE` keeps, into its group.
    /// A text value in a term is an error: SQLite compares the text of two rows. An integer
    /// and a real number with the same value in one group are an error when the first row
    /// combination of the group is not sure: `Grouping::groups` has `ordered`. They are an
    /// error next to a `MIN` or a `MAX` too: SQLite then takes the value of another row.
    /// With no expression that reads a term, `reads_terms`, the value of no term is shown.
    /// Each row combination that it groups is one unit of the work limit.
    pub(super) fn add(&mut self, compute: &mut Compute<'_, '_>) -> Result<(), Error> {
        compute.charge(1)?;
        let mut keys = Vec::with_capacity(self.grouping.terms.len());
        for term in &self.grouping.terms {
            keys.push(match term {
                Slot::Column(column) => match compute.row.get(*column) {
                    Some(Cell::Text(_)) => return Err(text_in_expression()),
                    Some(cell) => cell.clone(),
                    None => return Err(Error(format!("the row has no column {column}"))),
                },
                Slot::Expr(id) => Cell::of(compute.needed(*id)?),
            });
        }
        let next = self.list.len();
        let at = *self
            .index
            .entry(keys.iter().map(key).collect())
            .or_insert(next);
        if at == next {
            self.list.push(Group {
                first: compute.row.clone(),
                keys,
                rows: 0,
                aggregates: self.template.fresh(),
            });
        } else if (!self.ordered || self.grouping.min_max) && self.grouping.reads_terms {
            let mut pairs = keys.iter().zip(&self.list[at].keys);
            if pairs.any(|(new, old)| !new.identical(old)) {
                return Err(Error(
                    "a group with an integer and a real number of the same value in a GROUP \
                     BY term is not supported"
                        .to_string(),
                ));
            }
        }
        let group = &mut self.list[at];
        group.rows = group.rows.saturating_add(1);
        group.aggregates.add(compute)
    }

    /// The result rows: one for each group that the `HAVING` keeps. With `order`, of
    /// `Grouping::directions`, the groups come in the order of SQLite. With none they come
    /// in the order of the first row combination of each group: SQL makes no promise there.
    /// `hidden` is that of `emit`, and `rows` takes the rows: `DISTINCT` is after the groups.
    /// `presence` is for an `EXISTS`: a row then has no value, and the `HAVING` of each group
    /// is computed and no item. Measurements: `docs/sqlite-measurements.md`, section `Plan::run`.
    /// The sort of the groups is one unit of the work limit for each group.
    pub(super) fn rows(
        mut self,
        compute: &mut Compute<'_, '_>,
        items: &[Item],
        hidden: &[Slot],
        rows: &mut Rows<'_>,
        presence: bool,
        order: Option<&GroupOrder>,
    ) -> Result<(), Error> {
        if order.is_some() {
            compute.charge(u64::try_from(self.list.len()).unwrap_or(u64::MAX))?;
        }
        match order {
            Some(GroupOrder::Terms(directions)) => self
                .list
                .sort_by(|left, right| compare_keys(&left.keys, &right.keys, directions)),
            Some(GroupOrder::Key(at)) => self.list.sort_by(|left, right| {
                compare_keys(&left.keys[*at..=*at], &right.keys[*at..=*at], &[false])
            }),
            None => {}
        }
        // With no `GROUP BY`, the one group is there with no row combination too.
        if !self.grouping.by && self.list.is_empty() {
            self.list.push(Group {
                first: vec![Cell::Null; self.width],
                keys: Vec::new(),
                rows: 0,
                aggregates: self.template.fresh(),
            });
        }
        for group in self.list {
            if rows.full() {
                break;
            }
            compute.check()?;
            compute.aggregates = Some(group.aggregates.values()?);
            // The row of the group: the row of the one `MIN` or `MAX` for the columns of
            // `Bare`, and the first one if not. `unsure` is the error for a row of `Bare`
            // that the engine does not know. It is an error when an expression reads the row.
            let mut unsure = None;
            compute.row = match group.aggregates.chosen() {
                Chosen::Row(row) => row.to_vec(),
                _ if self.grouping.bare.is_none() || group.rows <= 1 => group.first,
                Chosen::Unsure => {
                    unsure = Some(
                        "a column outside the MIN or MAX, with two rows that have the minimum \
                         or the maximum, is not supported",
                    );
                    group.first
                }
                Chosen::NoValue => {
                    unsure = Some("a column outside a MIN or MAX with no value is not supported");
                    group.first
                }
            };
            let mut unsure = unsure.map(|text: &str| Error(text.to_string()));
            if self.grouping.having_bare
                && let Some(error) = unsure.take()
            {
                return Err(error);
            }
            let keep = match self.grouping.having {
                Some(having) => compute.holds(having)?,
                None => true,
            };
            if keep && presence {
                rows.present();
            } else if keep && !rows.skip_one() {
                if let Some(error) = unsure {
                    return Err(error);
                }
                rows.emit(compute, items, hidden)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
