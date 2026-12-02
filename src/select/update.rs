//! `UPDATE`: https://www.sqlite.org/lang_update.html.
//!
//! `UPDATE [OR <rule>] <table> [AS <alias>] SET <assignment> {, <assignment>} [FROM <tables>]
//! [WHERE <expr>] [ORDER BY <terms>] [LIMIT <limit>]`. An assignment is `<column> = <value>`
//! or `( <column> {, <column>} ) = ( <value> {, <value>} )`, and of two assignments of a column
//! the last one counts. Each value is computed from the row before its change. The rows
//! change one at a time, and the module `conflict` checks each one: `Visit` has the order.
//! Measurements: `docs/sqlite-measurements.md`, section `mod update`.

use std::collections::HashSet;
use std::sync::Arc;

use super::changes::Failed;
use super::compute::fixed_terms;
use super::conflict::{self, Draft, Place, Rule, entry};
use super::tables::{Entry, Slot, Table, fix, from_at, store};
use super::target::{decisions, rowid_order};
use super::tree::Tree;
use super::value::Cell;
use super::{Compute, Limits, Parser, is_keyword};
use crate::Error;
use crate::lexer::{Token, string_text};

/// One assignment: the column of the table and the value as the parser read it.
type Assignment<'a> = (usize, Entry<'a>);

impl<'a> Parser<'a> {
    /// `<assignment> {, <assignment>}`. A column that the table does not have is the error of
    /// SQLite, and so is a list of columns with another number of values.
    fn assignments(&mut self, table: &Table) -> Result<Vec<Assignment<'a>>, Error> {
        let mut list = Vec::new();
        loop {
            if self.peek() == Some(Token::LeftParen) {
                self.pos += 1;
                let mut columns = Vec::new();
                loop {
                    columns.push(self.set_column(table)?);
                    match self.peek() {
                        Some(Token::Comma) => self.pos += 1,
                        Some(Token::RightParen) => break,
                        _ => return Err(self.unexpected()),
                    }
                }
                self.pos += 1;
                self.equal_sign()?;
                let mut values = Vec::new();
                if self.peek() == Some(Token::LeftParen) && !self.word_at(1, "SELECT") {
                    self.pos += 1;
                    loop {
                        values.push(self.set_value()?);
                        match self.peek() {
                            Some(Token::Comma) => self.pos += 1,
                            Some(Token::RightParen) => break,
                            _ => return Err(self.unexpected()),
                        }
                    }
                    self.pos += 1;
                } else {
                    values.push(self.set_value()?);
                }
                if values.len() != columns.len() {
                    return Err(Error(format!(
                        "{} columns assigned {} values",
                        columns.len(),
                        values.len()
                    )));
                }
                list.extend(columns.into_iter().zip(values));
            } else {
                let column = self.set_column(table)?;
                self.equal_sign()?;
                list.push((column, self.set_value()?));
            }
            if self.peek() != Some(Token::Comma) {
                return Ok(list);
            }
            self.pos += 1;
        }
    }

    /// The column with the name of the next token, as an index of the columns of the table.
    fn set_column(&mut self, table: &Table) -> Result<usize, Error> {
        let name = self.name()?;
        let found = table
            .columns
            .iter()
            .position(|column| column.eq_ignore_ascii_case(name));
        found.ok_or_else(|| Error(format!("no such column: {name}")))
    }

    fn equal_sign(&mut self) -> Result<(), Error> {
        if self.peek() != Some(Token::Equal) {
            return Err(self.unexpected());
        }
        self.pos += 1;
        Ok(())
    }

    /// A value of an assignment: an expression, or a string literal that is the whole value.
    /// In an expression a string literal is the error of `Parser::unary`.
    fn set_value(&mut self) -> Result<Entry<'a>, Error> {
        if let Some(Token::Text(raw)) = self.peek() {
            let ends = match self.tokens.get(self.pos + 1) {
                None | Some(Token::Comma | Token::RightParen) => true,
                Some(Token::Word(word)) => is_keyword(word),
                Some(_) => false,
            };
            if ends {
                self.pos += 1;
                return Ok(Entry::Text(raw));
            }
        }
        Ok(Entry::Expr(self.checked(true)?))
    }
}

/// The new value of the row of `compute`: each assigned column gets its value, with the type
/// of its column (`store`), and each other column keeps its value. `assigned` has one
/// assignment for each column, in the order of the columns. A value that is only a column is
/// a copy of that value, so it can be a text, as an item of a `SELECT` can.
fn assign(
    compute: &mut Compute<'_, '_>,
    tree: &Tree<'_>,
    table: &Table,
    assigned: &[(usize, &Entry<'_>)],
) -> Result<Vec<Cell>, Error> {
    let width = table.columns.len();
    let Some(old) = compute.row.get(..width) else {
        return Err(Error("the row has too few values".to_string()));
    };
    let mut row = old.to_vec();
    let mut values = Vec::with_capacity(assigned.len());
    for (column, entry) in assigned {
        let value = match entry {
            Entry::Text(raw) => Cell::Text(Arc::from(string_text(raw))),
            Entry::Expr(id) => match Slot::of(tree, *id) {
                slot @ Slot::Column(_) => slot.cell(compute)?,
                Slot::Expr(id) => Cell::of(compute.needed(id)?),
            },
        };
        let primary = table.primary_key == Some(*column);
        values.push((*column, store(table.types[*column], primary, value)?));
    }
    for (column, value) in values {
        row[column] = value;
    }
    Ok(row)
}

/// True when the new values `updates` of the rows at their places give no clash with a
/// unique index of a column that the statement changes, in each order of the rows: each new
/// key is the key of no other row of the table, and no two new keys are equal. Then the rows
/// change in each order with the same result, and the order of SQLite does not matter.
fn independent(
    table: &Table,
    touched: &dyn Fn(usize) -> bool,
    updates: &[(usize, Vec<Cell>)],
) -> bool {
    for (at, index) in table.indexes.iter().enumerate() {
        if !index.is_unique() || !index.columns().iter().any(|column| touched(*column)) {
            continue;
        }
        let columns = index.columns();
        let Some(keys) = table.places.get(at) else {
            return false;
        };
        let mut new = HashSet::new();
        for (place, row) in updates {
            let Some(entry) = entry(row, columns) else {
                continue;
            };
            if keys.get(&entry).is_some_and(|other| other != place) || !new.insert(entry) {
                return false;
            }
        }
    }
    true
}

/// The error for an `UPDATE` whose result depends on an order of the rows that the engine
/// does not know.
fn order_not_known() -> Error {
    Error(
        "an UPDATE whose rows can clash in a unique index, in an order of the rows that is \
         not known, is not supported"
            .to_string(),
    )
}

/// Runs an `UPDATE` and gives the number of rows that it changed: the count of `changes()`.
/// The rows change in the order of SQLite 3.46.1 (`Visit` in the comments below), or the
/// statement is an error where that order is an order of an index or of a join and two rows
/// can clash. With `FROM`, a row that matches two rows with other values is an error.
/// The work limit counts each row that it reads and each new value (`Draft::row_units`), and
/// the change with its undo entry before it is made: `conflict::end`.
/// Measurements: `docs/sqlite-measurements.md`, section `mod update`.
pub(super) fn update(
    tables: &mut [Table],
    limits: &mut Limits,
    transaction: &mut super::Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<usize, Failed> {
    let mut parser = Parser::new(tokens);
    if !parser.keyword("UPDATE") {
        return Err(parser.unexpected().into());
    }
    let rule = parser.conflict_rule()?.unwrap_or(Rule::Abort);
    let target = parser.target(tables).map_err(Failed::of_name)?;
    let (at, table) = (target.at, target.table);
    if !parser.keyword("SET") {
        return Err(parser.unexpected().into());
    }
    // The tables of a `FROM` come before the assignments, so their names are columns there.
    let set_at = parser.pos;
    let from = from_at(&parser.tokens[set_at..]).map(|from| set_at + from);
    let mut picked = Vec::new();
    let mut rest_at = None;
    if let Some(from) = from {
        parser.pos = from + 1;
        picked = parser.table_list(tables)?;
        let name = parser.sources[0].name();
        if let Some(same) = parser.sources[1..]
            .iter()
            .find(|source| source.name().eq_ignore_ascii_case(name))
        {
            return Err(Error(format!(
                "target object/alias may not appear in FROM clause: {}",
                same.name()
            ))
            .into());
        }
        rest_at = Some(parser.pos);
        parser.pos = set_at;
    }
    // A column that is not there and a list with another number of values are errors of
    // SQLite before the statement runs.
    let assignments = parser.assignments(table).map_err(|error| {
        if error.0.contains(" columns assigned ") {
            Failed::before_run(error)
        } else {
            Failed::of_name(error)
        }
    })?;
    if let (Some(from), Some(rest_at)) = (from, rest_at) {
        if parser.pos != from {
            return Err(parser.unexpected().into());
        }
        parser.pos = rest_at;
    }
    let choice = parser.choice("UPDATE").map_err(Failed::of_name)?;
    // The last assignment of each column, in the order of the columns.
    let mut assigned: Vec<(usize, &Entry<'_>)> = Vec::new();
    for column in 0..table.columns.len() {
        if let Some((_, entry)) = assignments.iter().rev().find(|(c, _)| *c == column) {
            assigned.push((column, entry));
        }
    }
    let touched = |column: usize| assigned.iter().any(|(c, _)| *c == column);
    let primary = table.primary_key.is_some_and(touched);
    let tree = &parser.tree;
    // The tables of the join of a `FROM`: the table of the statement first, as in the row.
    let joined: Vec<&Table> = std::iter::once(table)
        .chain(picked.iter().copied())
        .collect();

    // `Visit` with `FROM`: SQLite joins the tables first, so each `WHERE` and each value is
    // computed before a row changes, and the rows change in the order of the join, which is
    // not known here. lang_update.html: of two rows of the join for one row, SQLite uses one,
    // and which one "is arbitrary".
    if !picked.is_empty() {
        if primary {
            let error = "an UPDATE with FROM of the INTEGER PRIMARY KEY column is not supported";
            return Err(Error(error.to_string()).into());
        }
        if choice.limited() {
            let error = "an ORDER BY or a LIMIT in an UPDATE with FROM is not supported";
            return Err(Error(error.to_string()).into());
        }
        // A table with no row makes the product 0, as in `Plan::run`. `None` is a product that
        // does not fit 64 bits: `Limits::count` has the rule. The row combinations are units of
        // the work limit too, so a row combination of the join is no other unit.
        if joined.iter().all(|joined| !joined.rows.is_empty()) {
            let mut combinations = Some(1u64);
            for joined in &joined {
                let rows = u64::try_from(joined.rows.len()).ok();
                combinations = match (combinations, rows) {
                    (Some(product), Some(rows)) => product.checked_mul(rows),
                    _ => None,
                };
            }
            limits.count(combinations)?;
        }
    }
    let work = &limits.work;
    let mut compute = Compute::new(tree);
    compute.changes = limits.changes;
    compute.work = Some(work);
    if !picked.is_empty() {
        // As the `WHERE` of a `SELECT` on two tables or more (`Plan::run`): the terms with no
        // column, or none left with a constant in place of a column (`fixed_terms`), are
        // computed one time before the rows, after the count of the row combinations above.
        // Their error is the error of the statement, and when one is false the statement reads
        // no row. For each row, `Compute::check_fixed` checks the other terms with such a
        // column. Sections `constant_term` and `propagation` of `docs/sqlite-measurements.md`.
        let mut others = None;
        let mut reads = true;
        let mut checked = Vec::new();
        if let Some(filter) = choice.filter {
            let terms = fixed_terms(tree, filter, true);
            fix(&mut compute, tree, &joined, &terms.fixed);
            let decision = compute.before_rows(&terms.before);
            compute.row.clear();
            match decision? {
                Some(false) => reads = false,
                Some(true) if !terms.before.is_empty() => others = Some(terms.each),
                _ => {}
            }
            checked = terms.checked;
        }
        let places = if reads {
            rowid_order(&compute, table)?
        } else {
            Vec::new()
        };
        let mut updates = Vec::new();
        for place in places {
            let mut found: Option<Vec<Cell>> = None;
            let mut at_row = vec![0; picked.len()];
            let mut more = picked.iter().all(|from| !from.rows.is_empty());
            while more {
                compute.check()?;
                compute.row.clear();
                compute.row.extend_from_slice(&table.rows[place]);
                for (from, index) in picked.iter().zip(&at_row) {
                    compute.row.extend_from_slice(&from.rows[*index]);
                }
                if !checked.is_empty() {
                    compute.check_fixed(&checked)?;
                }
                let keep = match (choice.filter, &others) {
                    (Some(_), Some(terms)) => compute.holds_terms(terms)?,
                    (Some(filter), None) => compute.holds(filter)?,
                    (None, _) => true,
                };
                if keep {
                    let row = assign(&mut compute, tree, table, &assigned)?;
                    match &found {
                        Some(other) if !same_row(other, &row) => {
                            let error = "an UPDATE with FROM where a row matches two rows of \
                                         the FROM with other values is not supported";
                            return Err(Error(error.to_string()).into());
                        }
                        Some(_) => {}
                        None => found = Some(row),
                    }
                }
                // The next combination of the rows of the `FROM`.
                more = false;
                for (number, index) in at_row.iter_mut().enumerate().rev() {
                    *index += 1;
                    if *index < picked[number].rows.len() {
                        more = true;
                        break;
                    }
                    *index = 0;
                }
            }
            updates.extend(found.map(|row| (place, row)));
        }
        if updates.len() >= 2 && !independent(table, &touched, &updates) {
            return Err(order_not_known().into());
        }
        let mut draft = Draft::new(table, rule, work, &touched);
        let mut failed = None;
        for (place, row) in updates {
            compute.charge(draft.row_units())?;
            if let Err(error) = draft.update(Place::Old(place), row) {
                failed = Some(error);
                break;
            }
        }
        let done = draft.finish();
        return conflict::end(tables, at, work, transaction, done, failed);
    }

    // `Visit` with no `FROM`. SQLite first makes the list of the rowids of the `WHERE` when the
    // statement changes the `INTEGER PRIMARY KEY`, has `REPLACE` or has a `LIMIT`, and then
    // changes the row of each rowid of the list in the table of that time, in the order of the
    // rowids: a row that a `REPLACE` removed is skipped, and a row that took a rowid of the
    // list is changed again. Else it changes each row when the `WHERE` reads it: in the order
    // of the rowids with no `WHERE` or with no index, and maybe in the order of an index if not.
    let two_pass = primary || rule == Rule::Replace || choice.limited();
    let sure = two_pass || choice.filter.is_none() || table.indexes.is_empty();
    // The rows in the order of the rowids, with the decision of the `WHERE` for each one.
    let visits: Vec<(usize, Result<bool, Error>)> = if two_pass {
        let chosen = choice.chosen(&mut compute, tree, table, true)?;
        chosen.into_iter().map(|place| (place, Ok(true))).collect()
    } else {
        let order = rowid_order(&compute, table)?;
        let decisions = decisions(&mut compute, tree, table, choice.filter, &order)?;
        order.into_iter().zip(decisions).collect()
    };
    if !sure {
        let mut updates = Vec::new();
        for (place, decision) in &visits {
            match decision {
                Ok(true) => {
                    compute.check()?;
                    compute.row.clear();
                    compute.row.extend_from_slice(&table.rows[*place]);
                    updates.push((*place, assign(&mut compute, tree, table, &assigned)?));
                }
                Ok(false) => {}
                Err(error) => return Err(Error(error.0.clone()).into()),
            }
        }
        if updates.len() >= 2 && !independent(table, &touched, &updates) {
            return Err(order_not_known().into());
        }
    }
    // The rowid of each row of the list, when the statement changes the primary key.
    let key = |place: usize| match table.primary_key.map(|column| &table.rows[place][column]) {
        Some(Cell::Int(value)) => Some(*value),
        _ => None,
    };
    let mut draft = Draft::new(table, rule, work, &touched);
    let mut failed = None;
    for (place, decision) in visits {
        if !decision? {
            continue;
        }
        // The read of the row, and its new value in the draft.
        compute.charge(1 + draft.row_units())?;
        let place = if primary {
            match key(place).and_then(|value| draft.keyed(value)) {
                Some(place) => place,
                None => continue,
            }
        } else {
            Place::Old(place)
        };
        let Some(row) = draft.row(place) else {
            continue;
        };
        compute.row.clear();
        compute.row.extend_from_slice(row);
        let row = assign(&mut compute, tree, table, &assigned)?;
        if let Err(error) = draft.update(place, row) {
            failed = Some(error);
            break;
        }
    }
    let done = draft.finish();
    conflict::end(tables, at, work, transaction, done, failed)
}

/// True when the two rows have the same values with the same types.
fn same_row(left: &[Cell], right: &[Cell]) -> bool {
    left.len() == right.len() && left.iter().zip(right).all(|(a, b)| a.identical(b))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{check, check_database};
    use crate::Database;

    // The answers are the answers of SQLite 3.46.1: `docs/sqlite-measurements.md`, section
    // `mod update`.
    #[test]
    fn update_sets_the_columns_of_each_row_of_the_where() {
        check(&[
            ("CREATE TABLE t(a INTEGER, b INTEGER, c TEXT)", ""),
            (
                "INSERT INTO t VALUES (1, 1, 'x'), (2, 2, 'y'), (3, 3, NULL)",
                "",
            ),
            ("UPDATE t SET b = b + 10 WHERE a > 1", ""),
            ("SELECT * FROM t", "1,1,'x' | 2,12,'y' | 3,13,NULL"),
            // Each value is computed from the row before its change.
            ("UPDATE t SET a = b, b = a", ""),
            ("SELECT a, b FROM t", "1,1 | 12,2 | 13,3"),
            // The last assignment of a column counts, also in a list.
            ("UPDATE t SET a = 3, a = 4, a = 5", ""),
            ("SELECT a FROM t", "5 | 5 | 5"),
            ("UPDATE t SET (a, b) = (b + 10, a + 20) WHERE b = 1", ""),
            ("SELECT a, b FROM t", "11,25 | 5,2 | 5,3"),
            ("UPDATE t SET a = 1, (a, b) = (7, 8) WHERE b = 2", ""),
            ("SELECT a, b FROM t", "11,25 | 7,8 | 5,3"),
            // A string literal is a whole value, and a column with a text is copied.
            ("UPDATE t SET c = 'it''s' WHERE a = 7", ""),
            ("UPDATE t SET c = c WHERE a = 5", ""),
            ("SELECT c FROM t", "'x' | 'it's' | NULL"),
            // An alias is the only name of the table.
            ("UPDATE t AS x SET a = x.a + 100 WHERE x.b = 3", ""),
            ("SELECT a FROM t", "11 | 7 | 105"),
            ("UPDATE t AS x SET a = t.a", "error: no such column: t.a"),
        ]);
    }

    #[test]
    fn errors_of_sqlite_and_forms_that_are_not_built() {
        check(&[
            ("CREATE TABLE t(a INTEGER, b INTEGER, c TEXT)", ""),
            ("INSERT INTO t VALUES (1, 1, 'x')", ""),
            ("UPDATE t SET nosuch = 1", "error: no such column: nosuch"),
            (
                "UPDATE t SET a = 1 WHERE nosuch = 1",
                "error: no such column: nosuch",
            ),
            (
                "UPDATE t SET (a, b) = (1, 2, 3)",
                "error: 2 columns assigned 3 values",
            ),
            (
                "UPDATE t SET (a, b) = 5",
                "error: 2 columns assigned 1 values",
            ),
            ("UPDATE nosuch SET a = 1", "error: no such table: nosuch"),
            (
                "UPDATE t SET a = max(a)",
                "error: the aggregate function max is not supported in a statement with a table",
            ),
            (
                "UPDATE t SET a = (SELECT 1)",
                "error: a subquery is not supported in this statement",
            ),
            (
                "UPDATE t SET a = 1 RETURNING a",
                "error: unsupported syntax at Word(\"RETURNING\")",
            ),
            ("UPDATE t a = 1", "error: unsupported syntax at Word(\"a\")"),
            // A text in an expression and in a number column are errors. SQLite gives values.
            (
                "UPDATE t SET a = c",
                "error: text in a column of the type INTEGER or FLOAT is not supported",
            ),
            (
                "UPDATE t SET b = c + 1",
                "error: text in an expression is not supported",
            ),
            ("SELECT * FROM t", "1,1,'x'"),
        ]);
    }

    #[test]
    fn update_checks_each_row_against_the_rows_before_it() {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE u(a INTEGER, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX ua ON u(a)", ""),
                ("INSERT INTO u VALUES (1, 1), (2, 2), (3, 3)", ""),
                // The first row clashes with the second one: no row changes.
                (
                    "UPDATE u SET a = a + 1",
                    "error: UNIQUE constraint failed: u.a",
                ),
                ("SELECT * FROM u", "1,1 | 2,2 | 3,3"),
                ("UPDATE u SET a = a + 10", ""),
                ("SELECT changes()", "3"),
                ("UPDATE u SET a = a - 10", ""),
                ("UPDATE OR FAIL u SET a = 1 + b * 10 WHERE b <> 2", ""),
                ("SELECT * FROM u", "11,1 | 2,2 | 31,3"),
                (
                    "UPDATE OR FAIL u SET a = 5",
                    "error: UNIQUE constraint failed: u.a",
                ),
                ("SELECT * FROM u", "5,1 | 2,2 | 31,3"),
                ("SELECT changes()", "1"),
                ("UPDATE OR IGNORE u SET a = 13", ""),
                ("SELECT * FROM u", "13,1 | 2,2 | 31,3"),
                ("SELECT changes()", "1"),
                ("UPDATE OR REPLACE u SET a = 100", ""),
                ("SELECT * FROM u", "100,3"),
                ("SELECT changes()", "3"),
            ],
        );
    }

    #[test]
    fn update_of_the_primary_key_finds_each_rowid_in_the_table_of_now() {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE p(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("INSERT INTO p VALUES (1, 1), (2, 2), (3, 3)", ""),
                (
                    "UPDATE p SET a = a + 1",
                    "error: UNIQUE constraint failed: p.a",
                ),
                // REPLACE: the row of rowid 1 goes to 2, and then the row of rowid 2 is that
                // row, and so on.
                ("UPDATE OR REPLACE p SET a = a + 1", ""),
                ("SELECT * FROM p", "4,1"),
                ("SELECT changes()", "3"),
                ("INSERT INTO p VALUES (1, 10), (3, 30)", ""),
                ("UPDATE OR IGNORE p SET a = a + 2", ""),
                ("SELECT * FROM p ORDER BY a", "1,10 | 5,30 | 6,1"),
                // The rows go in the order of the key, also with an index.
                ("CREATE INDEX pb ON p(b)", ""),
                (
                    "UPDATE OR FAIL p SET a = 50 WHERE b > 0",
                    "error: UNIQUE constraint failed: p.a",
                ),
                ("SELECT * FROM p ORDER BY a", "5,30 | 6,1 | 50,10"),
            ],
        );
    }

    // A `ROLLBACK` undoes the change of a row before it puts back the row that the `REPLACE`
    // removed, so the key of that row is in the index again.
    #[test]
    fn rollback_of_an_update_or_replace_gives_back_each_key() {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE u(a INTEGER, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX ua ON u(a)", ""),
                ("INSERT INTO u VALUES (1, 1), (2, 2), (3, 3)", ""),
                ("BEGIN", ""),
                ("UPDATE OR REPLACE u SET a = a + 1 WHERE b < 3", ""),
                ("SELECT * FROM u", "2,1 | 3,3"),
                ("UPDATE u SET b = 0 WHERE a = 2", ""),
                ("ROLLBACK", ""),
                ("SELECT * FROM u", "1,1 | 2,2 | 3,3"),
                (
                    "INSERT INTO u VALUES (2, 9)",
                    "error: UNIQUE constraint failed: u.a",
                ),
                ("INSERT INTO u VALUES (4, 4)", ""),
            ],
        );
    }

    #[test]
    fn order_of_an_index_is_an_error_only_where_it_matters() {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE v(a INTEGER, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX va ON v(a)", ""),
                ("CREATE INDEX vb ON v(b)", ""),
                ("INSERT INTO v VALUES (1, 30), (2, 20), (3, 10)", ""),
                // SQLite reads the rows in the order of `vb`, which the engine does not follow.
                (
                    "UPDATE OR IGNORE v SET a = 100 WHERE b > 0",
                    "error: an UPDATE whose rows can clash in a unique index, in an order of the \
                     rows that is not known, is not supported",
                ),
                // No clash in each order, one row, and the order of the rowids with REPLACE.
                ("UPDATE v SET a = a + 10 WHERE b > 0", ""),
                ("UPDATE OR IGNORE v SET a = 7 WHERE b = 20", ""),
                ("UPDATE OR REPLACE v SET a = 100 WHERE b > 0", ""),
                ("SELECT * FROM v", "100,10"),
                // A column of no unique index: no clash.
                ("UPDATE v SET b = 1 WHERE a > 0", ""),
                ("SELECT * FROM v", "100,1"),
            ],
        );
    }

    #[test]
    fn update_with_from_changes_each_row_one_time() {
        check(&[
            ("CREATE TABLE n(a INTEGER, b INTEGER)", ""),
            ("INSERT INTO n VALUES (1, 0), (2, 0), (3, 0)", ""),
            ("CREATE TABLE m(k INTEGER, v INTEGER)", ""),
            ("INSERT INTO m VALUES (1, 100), (2, 300), (2, 300)", ""),
            ("UPDATE n SET b = m.v FROM m WHERE m.k = n.a", ""),
            ("SELECT * FROM n", "1,100 | 2,300 | 3,0"),
            // The `FROM` reads the rows of before the statement.
            (
                "UPDATE n SET b = x.b + 1 FROM n AS x WHERE x.a = n.a + 1",
                "",
            ),
            ("SELECT * FROM n", "1,301 | 2,1 | 3,0"),
            ("UPDATE n AS q SET b = 1 FROM m WHERE m.k = q.a", ""),
            ("SELECT * FROM n", "1,1 | 2,1 | 3,0"),
            (
                "UPDATE n SET b = 5 FROM n",
                "error: target object/alias may not appear in FROM clause: n",
            ),
            // Two rows of the `FROM` with other values for one row: SQLite takes one of them.
            ("INSERT INTO m VALUES (1, 200)", ""),
            (
                "UPDATE n SET b = m.v FROM m WHERE m.k = n.a",
                "error: an UPDATE with FROM where a row matches two rows of the FROM with other \
                 values is not supported",
            ),
            (
                "UPDATE n SET a = m.v FROM m LIMIT 1",
                "error: an ORDER BY or a LIMIT in an UPDATE with FROM is not supported",
            ),
            ("UPDATE n SET b = 7 FROM m, m AS m2 WHERE m.k = 3", ""),
            ("SELECT * FROM n", "1,1 | 2,1 | 3,0"),
            (
                "UPDATE n SET b = m.v FROM m JOIN m AS m2",
                "error: unsupported syntax at Word(\"JOIN\")",
            ),
        ]);
    }

    // Finding 1 of the review of ticket #251: an `UPDATE` with `FROM` puts the constant of a
    // term `column = constant` in place of that column, as a `SELECT` on two tables does.
    // Sections `propagation` and `constant_term` of `docs/sqlite-measurements.md`.
    #[test]
    fn update_with_from_puts_a_constant_in_place_of_a_column() {
        check(&[
            ("CREATE TABLE r(a INTEGER, b INTEGER)", ""),
            ("INSERT INTO r VALUES (1, 10), (2, 20)", ""),
            ("CREATE TABLE s(c INTEGER)", ""),
            ("INSERT INTO s VALUES (1), (2)", ""),
            ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
            ("CREATE TABLE u(c INTEGER)", ""),
            (
                "UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND abs(-9223372036854775807 - (s.c = 7))",
                "error: integer overflow",
            ),
            (
                "UPDATE r SET a = 1 FROM s WHERE r.b = 7 AND abs(-9223372036854775807 - (r.b = 7))",
                "error: integer overflow",
            ),
            (
                "UPDATE r SET a = 1 FROM s WHERE abs(-9223372036854775807 - (s.c = 7)) AND s.c = 7",
                "error: integer overflow",
            ),
            // Also with no row.
            (
                "UPDATE t SET a = 1 FROM u WHERE u.c = 7 AND abs(-9223372036854775807 - (u.c = 7))",
                "error: integer overflow",
            ),
            (
                "UPDATE r SET a = 1 FROM u WHERE u.c = 7 AND abs(-9223372036854775807 - (u.c = 7))",
                "error: integer overflow",
            ),
            // A term that keeps a column, with the constant in place.
            (
                "UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND abs(-9223372036854775807 - (s.c = 7)) \
                 + r.a",
                "error: integer overflow",
            ),
            (
                "UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND 1 = 2 AND \
                 abs(-9223372036854775807 - (s.c = 7))",
                "",
            ),
            (
                "UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND abs(-9223372036854775807 - (s.c = 7)) \
                 AND 1 = 2",
                "error: integer overflow",
            ),
            (
                "UPDATE r SET a = 1 FROM s WHERE s.c = 7 AND abs(-9223372036854775807 - (s.c = 8))",
                "",
            ),
            ("SELECT * FROM r", "1,10 | 2,20"),
            // The value of an assignment has no constant in place of a column.
            (
                "UPDATE r SET a = s.c + 4 FROM s WHERE s.c = 2 AND r.b = 10 * s.c",
                "",
            ),
            ("SELECT * FROM r", "1,10 | 6,20"),
        ]);
    }

    #[test]
    fn update_with_from_that_can_clash_in_a_unique_index_is_an_error() {
        check(&[
            ("CREATE TABLE t(a INTEGER, b INTEGER)", ""),
            ("CREATE UNIQUE INDEX ta ON t(a)", ""),
            ("INSERT INTO t VALUES (1, 30), (2, 20), (3, 10)", ""),
            ("CREATE TABLE s(k INTEGER, v INTEGER)", ""),
            ("INSERT INTO s VALUES (30, 7), (20, 7), (10, 8)", ""),
            (
                "UPDATE OR FAIL t SET a = s.v FROM s WHERE s.k = t.b",
                "error: an UPDATE whose rows can clash in a unique index, in an order of the \
                 rows that is not known, is not supported",
            ),
            (
                "UPDATE t SET a = s.v + t.a * 100 FROM s WHERE s.k = t.b",
                "",
            ),
            ("SELECT * FROM t", "107,30 | 207,20 | 308,10"),
        ]);
    }
}
