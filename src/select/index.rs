//! `CREATE INDEX`, and the check of a unique index for the new rows of a table.
//!
//! The syntax is from https://www.sqlite.org/lang_createindex.html.
//! The engine keeps the name, the table and the columns of an index, and in its table the
//! direction of an index of one column and the rows of each value of its first column
//! (`Table::firsts`, for `scan::lookup`), and the order of the rows of a `SELECT` with no
//! `ORDER BY` follows the index (module `scan`). A unique index keeps the key of each row too,
//! so the check of a new row is one lookup and does not read the rows.
//! Measurements: `docs/sqlite-measurements.md`, sections `mod index`, `Index`, `NewKeys::check`
//! and `create_index`.

use std::collections::HashSet;

use super::Parser;
use super::tables::{Key, Table, key, unique_failed};
use super::transaction::{Transaction, Undo};
use super::value::Cell;
use super::work::{Work, replaced, unique_indexes, units};
use crate::Error;
use crate::lexer::Token;

/// One index of a table. It lives in its table, so a table that is gone has no index.
/// Only the tests copy an index: a transaction keeps an undo log (module `transaction`).
/// Measurements: `docs/sqlite-measurements.md`, section `Index`.
#[cfg_attr(test, derive(Clone, PartialEq))]
pub(super) struct Index {
    pub(super) name: String,
    /// The columns of the index, as indexes of the columns of its table, in their order.
    columns: Vec<usize>,
    /// For a unique index: the key of each row of the table that has no NULL in a column
    /// of the index. `None` for an index that is not unique.
    unique: Option<HashSet<Vec<Key>>>,
}

impl Index {
    /// The key of a row for a unique index: the keys of its values in the columns of the
    /// index. `None` for a row with a NULL in one of them: such a row is equal to no row.
    /// An integer and a real number with the same value have one key, and a text is equal
    /// to a text with the same bytes.
    /// Measurements: `docs/sqlite-measurements.md`, section `Index`.
    fn entry(&self, row: &[Cell]) -> Option<Vec<Key>> {
        self.columns
            .iter()
            .map(|column| match &row[*column] {
                Cell::Null => None,
                cell => Some(key(cell)),
            })
            .collect()
    }

    /// Makes the keys of a unique index again from the rows of its table. A `DELETE` calls
    /// this, so a new row can have the values of a row that is gone.
    pub(super) fn refill(&mut self, rows: &[Vec<Cell>]) {
        if self.unique.is_some() {
            let keys = rows.iter().filter_map(|row| self.entry(row)).collect();
            self.unique = Some(keys);
        }
    }

    /// Adds the key of a row to a unique index: the undo of a `DELETE` puts the row back.
    /// An index that is not unique keeps no key, so it reads no value of the row.
    pub(super) fn add_row(&mut self, row: &[Cell]) {
        if self.unique.is_none() {
            return;
        }
        if let Some(entry) = self.entry(row)
            && let Some(seen) = &mut self.unique
        {
            seen.insert(entry);
        }
    }

    /// Removes the key of a row from a unique index: the undo of an `INSERT` removes the row.
    /// The key comes from the row, as `add_row` makes it. An index that is not unique keeps
    /// no key, so it reads no value of the row.
    pub(super) fn remove_row(&mut self, row: &[Cell]) {
        if self.unique.is_none() {
            return;
        }
        if let Some(entry) = self.entry(row)
            && let Some(seen) = &mut self.unique
        {
            seen.remove(&entry);
        }
    }

    /// The columns of the index, as indexes of the columns of its table, in their order.
    pub(super) fn columns(&self) -> &[usize] {
        &self.columns
    }

    /// True for a unique index.
    pub(super) fn is_unique(&self) -> bool {
        self.unique.is_some()
    }

    /// True when each column of the index is a column of a table with `columns` columns:
    /// the check of the undo log before a `ROLLBACK` puts the index back in a table.
    pub(super) fn fits(&self, columns: usize) -> bool {
        self.columns.iter().all(|column| *column < columns)
    }
}

/// The table and the place of the index with this name. Index names are case-insensitive,
/// and one name is one index of the database.
/// Measurements: `docs/sqlite-measurements.md`, section `create_index`.
pub(super) fn find(tables: &[Table], name: &str) -> Option<(usize, usize)> {
    tables.iter().enumerate().find_map(|(table, entry)| {
        let index = entry
            .indexes
            .iter()
            .position(|index| index.name.eq_ignore_ascii_case(name))?;
        Some((table, index))
    })
}

/// The keys of the new rows of one statement, for each index of one table.
pub(super) struct NewKeys(Vec<HashSet<Vec<Key>>>);

impl NewKeys {
    pub(super) fn of(table: &Table) -> NewKeys {
        NewKeys(table.indexes.iter().map(|_| HashSet::new()).collect())
    }

    /// Checks one new row against each unique index of the table: the rows of the table, and
    /// the rows of this statement before it. A row that is equal to one of them in each
    /// column of an index is the error of SQLite. The newest index is checked first, as
    /// in SQLite, so a row that breaks two indexes names the newest one.
    /// Measurements: `docs/sqlite-measurements.md`, section `NewKeys::check`.
    pub(super) fn check(&mut self, table: &Table, row: &[Cell]) -> Result<(), Error> {
        for (index, new) in table.indexes.iter().zip(&mut self.0).rev() {
            let Some(seen) = &index.unique else {
                continue;
            };
            let Some(entry) = index.entry(row) else {
                continue;
            };
            if seen.contains(&entry) || !new.insert(entry) {
                return Err(unique_failed(table, &index.columns));
            }
        }
        Ok(())
    }

    /// Adds the keys to the indexes of the table. The caller adds the rows.
    pub(super) fn commit(self, table: &mut Table) {
        for (index, new) in table.indexes.iter_mut().zip(self.0) {
            if let Some(seen) = &mut index.unique {
                seen.extend(new);
            }
        }
    }
}

/// Runs `CREATE [UNIQUE] INDEX <index> ON <table> ( <column> [ASC | DESC] {, ...} )`.
/// Each other form is an error here, also where SQLite makes an index. The errors of
/// SQLite come in its order: the table, the name of the index, and then the columns.
/// A unique index is an error when two rows of the table are equal in each of its columns.
/// The work limit counts each row that it reads, each key of a unique index, the places that
/// it makes again (`replaced`) and the undo entry, whose undo makes them again with the indexes
/// of before. The rows are charged before they are read, and the rest before the change.
/// Measurements: `docs/sqlite-measurements.md`, section `create_index`.
pub(super) fn create_index(
    tables: &mut [Table],
    work: &Work,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<(), Error> {
    let mut parser = Parser::new(tokens);
    if !parser.keyword("CREATE") {
        return Err(parser.unexpected());
    }
    let unique = parser.keyword("UNIQUE");
    if !parser.keyword("INDEX") {
        return Err(parser.unexpected());
    }
    let name = parser.name()?;
    if !parser.keyword("ON") {
        return Err(parser.unexpected());
    }
    let table_name = parser.name()?;
    if parser.peek() != Some(Token::LeftParen) {
        return Err(parser.unexpected());
    }
    parser.pos += 1;
    let mut names = Vec::new();
    let mut descending = false;
    loop {
        names.push(parser.name()?);
        // The direction of an index of one column gives the order in which SQLite reads its
        // rows: the module `scan`.
        if !parser.keyword("ASC") && parser.keyword("DESC") {
            descending = true;
        }
        match parser.peek() {
            Some(Token::Comma) => parser.pos += 1,
            Some(Token::RightParen) => break,
            _ => return Err(parser.unexpected()),
        }
    }
    parser.pos += 1;
    if parser.pos < parser.tokens.len() {
        return Err(parser.unexpected());
    }

    let Some(at) = tables
        .iter()
        .position(|table| table.name.eq_ignore_ascii_case(table_name))
    else {
        return Err(Error(format!("no such table: main.{table_name}")));
    };
    if find(tables, name).is_some() {
        return Err(Error(format!("index {name} already exists")));
    }
    if tables
        .iter()
        .any(|table| table.name.eq_ignore_ascii_case(name))
    {
        return Err(Error(format!("there is already a table named {name}")));
    }
    if name
        .get(..7)
        .is_some_and(|start| start.eq_ignore_ascii_case("sqlite_"))
    {
        return Err(Error(format!(
            "object name reserved for internal use: {name}"
        )));
    }
    let table = &mut tables[at];
    let mut columns = Vec::new();
    for column in names {
        let found = table
            .columns
            .iter()
            .position(|name| name.eq_ignore_ascii_case(column));
        let Some(found) = found else {
            return Err(Error(format!("no such column: {column}")));
        };
        columns.push(found);
    }
    let mut index = Index {
        name: name.to_string(),
        columns,
        unique: None,
    };
    let rows = table.rows.len();
    if unique {
        // Each row that the scan reads and its key, before it reads the row: the scan stops at
        // the first key that is there already, so it charges only the rows up to that one.
        let mut keys = HashSet::new();
        for row in &table.rows {
            work.charge(2)?;
            if let Some(entry) = index.entry(row)
                && !keys.insert(entry)
            {
                return Err(unique_failed(table, &index.columns));
            }
        }
        index.unique = Some(keys);
    } else {
        work.charge(units(rows))?;
    }
    let before = unique_indexes(table);
    let after = before + usize::from(unique);
    let undo = transaction.entry_units(replaced(table, rows, before));
    work.charge(replaced(table, rows, after).saturating_add(undo))?;
    let one_column = index.columns.len() == 1;
    table.descending.push(one_column.then_some(descending));
    table.indexes.push(index);
    table.replace_places();
    transaction.record(Undo::CreateIndex { table: at });
    Ok(())
}

#[cfg(test)]
mod tests;
