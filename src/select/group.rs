//! `GROUP BY <term> {, <term>} [HAVING <expr>]` in a `SELECT` with `FROM`.
//!
//! A term is a column of a table of the `FROM`. The result has one row for each group: the
//! row combinations that the `WHERE` keeps and that have the same values in each term.
//! Section 2.4 of https://www.sqlite.org/lang_select.html has the rules of SQLite.
//! Errors here, where SQLite gives a value: a term that is a number, an alias or another
//! expression, an item or a `HAVING` that names a column that is no term, an aggregate
//! function in an item or in the `HAVING`, and a text value in a term.
//! Measurements: `docs/sqlite-measurements.md`, section `mod group`.

use std::collections::HashSet;

use super::aggregate::find;
use super::tables::{Item, Key, emit, key};
use super::tree::{Expr, Id, Start, Tree};
use super::value::{Cell, Num, text_in_expression};
use super::{Compute, Error, Parser};
use crate::lexer::Token;

/// The `GROUP BY` and the `HAVING` of one `SELECT`, as the parser read them.
pub(super) struct Grouping {
    /// The column of each term, as an index of the row of all tables.
    terms: Vec<usize>,
    having: Option<Id>,
}

impl<'a> Parser<'a> {
    /// Reads `GROUP BY <term> {, <term>} [HAVING <expr>]`, or nothing when the next token is
    /// not `GROUP`. A term is `<column>` or `<table> . <column>`, with the rules of `resolve`.
    /// The parser stops after the last term or after the `HAVING`.
    /// Measurements: `docs/sqlite-measurements.md`, section `Parser::group_by`.
    pub(super) fn group_by(&mut self) -> Result<Option<Grouping>, Error> {
        if !self.keyword("GROUP") {
            return Ok(None);
        }
        if !self.keyword("BY") {
            return Err(self.unexpected());
        }
        let not_a_column =
            || Error("a GROUP BY term that is not a column is not supported".to_string());
        let mut terms = Vec::new();
        loop {
            let name = match self.peek() {
                Some(Token::Word(name)) => name,
                Some(_) => return Err(not_a_column()),
                None => return Err(self.unexpected()),
            };
            let id = self.column(name);
            match self.tree.get(id) {
                Expr::Start(Start::Column { index, with_table }) => {
                    terms.push(*index);
                    // A term counts for the heights of a subquery: 1, or 2 with its table.
                    let height = 1 + usize::from(*with_table);
                    self.height = self.height.max(height);
                    self.load = self.load.max(height);
                }
                Expr::Start(Start::Broken { error, .. }) => return Err(Error(error.clone())),
                _ => return Err(not_a_column()),
            }
            match self.peek() {
                Some(Token::Comma) => self.pos += 1,
                // The end, `HAVING`, `ORDER`, or a word that the caller gives the error for.
                None | Some(Token::Word(_)) => break,
                // The term is the start of another expression, such as `a + 1`.
                Some(_) => return Err(not_a_column()),
            }
        }
        let having = if self.keyword("HAVING") {
            Some(self.checked(false)?)
        } else {
            None
        };
        Ok(Some(Grouping { terms, having }))
    }
}

impl Grouping {
    /// The error for an expression of a `SELECT` with `GROUP BY` that has an aggregate
    /// function, or that names a column that is no term. SQLite gives a value for both.
    fn check(&self, tree: &Tree<'_>, id: Id) -> Result<(), Error> {
        let found = find(tree, id);
        if !found.aggregates.is_empty() {
            return Err(Error(
                "an aggregate function in a SELECT with GROUP BY is not supported".to_string(),
            ));
        }
        self.only_terms(&found.columns)
    }

    fn only_terms(&self, columns: &[usize]) -> Result<(), Error> {
        if columns.iter().all(|column| self.terms.contains(column)) {
            return Ok(());
        }
        Err(Error(
            "a column that is not in the GROUP BY is not supported".to_string(),
        ))
    }

    /// The empty groups of a `SELECT` with these items. `width` is the number of columns of
    /// the row of all tables. Each item and the `HAVING` are checked here, before a row is read.
    /// `Plan::prepare` calls it for these errors, and `Plan::run` for the groups of one run.
    pub(super) fn groups(
        &self,
        tree: &Tree<'_>,
        items: &[Item],
        width: usize,
    ) -> Result<Groups, Error> {
        for item in items {
            match item {
                Item::Columns(columns) => self.only_terms(columns)?,
                Item::Expr(id) => self.check(tree, *id)?,
            }
        }
        if let Some(having) = self.having {
            self.check(tree, having)?;
        }
        Ok(Groups {
            terms: self.terms.clone(),
            having: self.having,
            width,
            keys: HashSet::new(),
            rows: Vec::new(),
        })
    }
}

/// The groups of one `SELECT`: one entry for each group, and no row combination.
/// Two row combinations are in one group when the keys of their terms are equal: `Key` has
/// the rule, so NULL is one group, and so are an integer and a real number with the same
/// value. The entry has the values of the first row combination of the group, as in SQLite.
/// Measurements: `docs/sqlite-measurements.md`, section `Groups`.
pub(super) struct Groups {
    terms: Vec<usize>,
    having: Option<Id>,
    width: usize,
    keys: HashSet<Vec<Key>>,
    /// The values of the terms of each group, in the order of the first row of each group.
    rows: Vec<Vec<Cell>>,
}

impl Groups {
    /// Puts one row combination that the `WHERE` keeps into its group.
    pub(super) fn add(&mut self, row: &[Cell]) -> Result<(), Error> {
        let mut cells = Vec::with_capacity(self.terms.len());
        for term in &self.terms {
            match row.get(*term) {
                // SQLite compares the text of two rows. That is not built.
                Some(Cell::Text(_)) => return Err(text_in_expression()),
                Some(cell) => cells.push(cell.clone()),
                None => return Err(Error(format!("the row has no column {term}"))),
            }
        }
        if self.keys.insert(cells.iter().map(key).collect()) {
            self.rows.push(cells);
        }
        Ok(())
    }

    /// The result rows: one for each group that the `HAVING` keeps, in the order of the
    /// first row combination of each group. SQLite makes no promise about that order.
    /// `seen` is the set of a `DISTINCT`, which removes equal rows after the groups are made.
    /// `presence` is for an `EXISTS`: a row then has no value, and the `HAVING` of each group
    /// is computed and no item. Measurements: `docs/sqlite-measurements.md`, section `Plan::run`.
    pub(super) fn rows(
        self,
        compute: &mut Compute<'_, '_>,
        items: &[Item],
        mut seen: Option<HashSet<Vec<Key>>>,
        presence: bool,
    ) -> Result<Vec<Vec<Cell>>, Error> {
        let mut result = Vec::new();
        for cells in self.rows {
            // The row of the group has a value only in the columns of the terms. No item
            // and no `HAVING` reads another column: `Grouping::groups` checked that.
            compute.row.clear();
            compute.row.resize(self.width, Cell::Null);
            for (term, cell) in self.terms.iter().zip(cells) {
                compute.row[*term] = cell;
            }
            let keep = match self.having {
                Some(having) => compute.needed(having)?.is_some_and(Num::truth),
                None => true,
            };
            if keep && presence {
                result.push(Vec::new());
            } else if keep {
                emit(compute, items, seen.as_mut(), &mut result)?;
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
