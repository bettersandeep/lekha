//! `BEGIN`, `COMMIT`, `END` and `ROLLBACK`: transactions on the tables in memory.
//!
//! The syntax and the rules are from https://www.sqlite.org/lang_transaction.html.
//! `BEGIN` starts an empty undo log, `COMMIT` drops it, and `ROLLBACK` applies it in reverse
//! order: the rows, the tables and the indexes of the `BEGIN` come back. `Undo` has the rule
//! for each code path that changes stored data. A statement that is an error changes nothing,
//! inside a transaction too, and the transaction stays open. The two limits of the database
//! are not in the log, so a `ROLLBACK` gives back no count.
//! `SAVEPOINT`, `RELEASE` and `ROLLBACK TO` are errors here.
//! Measurements: `docs/sqlite-measurements.md`, section `mod transaction`.

use super::Parser;
use super::index::Index;
use super::tables::{Key, Table};
use super::value::Cell;
use crate::Error;
use crate::lexer::Token;

/// The open transaction of a database, when it has one.
#[derive(Default)]
pub struct Transaction {
    /// The undo log of the open transaction: one entry for each change since its `BEGIN`, in
    /// the order of the changes. `None` when no transaction is open.
    log: Option<Vec<Undo>>,
}

/// What undoes one change of the stored data.
///
/// The rule: each code path that changes stored data records its entry with
/// `Transaction::record` while a transaction is open, after the change and only when the
/// statement is done, so a statement that is an error records nothing. The entry moves what
/// the change removed into the log, with no copy, or says how to remove what the change
/// added. A future `UPDATE` (ticket #158) follows the same rule.
///
/// `ROLLBACK` applies the entries in reverse order, so the tables before each entry are the
/// tables just after its change: each place in a list is right at that time. The work of a
/// `ROLLBACK` follows the rows that changed since the `BEGIN`; the undo of a `DELETE` puts
/// its rows back in place and moves each row after its first place one time, as the
/// `DELETE` did. The work of `BEGIN` and `COMMIT` does not depend on the number of rows.
pub(super) enum Undo {
    /// An `INSERT` that added rows at the end of the table at `table`: the number of rows
    /// before it, the primary key values of its rows, and for each index of the table the
    /// keys that it added. A table can only grow at its end, so the new rows are the last ones.
    Insert {
        table: usize,
        rows: usize,
        keys: Vec<i64>,
        entries: Vec<Vec<Vec<Key>>>,
    },
    /// A `DELETE` on the table at `table`: each removed row with its place in the table of
    /// before the statement, in the order of the places.
    Delete {
        table: usize,
        removed: Vec<(usize, Vec<Cell>)>,
    },
    /// A `CREATE TABLE`: the new table is the last one of the list.
    CreateTable,
    /// A `DROP TABLE`: the table with its rows and indexes, and its place in the list.
    DropTable { at: usize, table: Table },
    /// A `CREATE INDEX` on the table at `table`: the new index is the last one of the table.
    CreateIndex { table: usize },
    /// A `DROP INDEX`: the index, the place of its table, and its place in the table.
    DropIndex {
        table: usize,
        at: usize,
        index: Index,
    },
}

impl Transaction {
    /// True between a `BEGIN` and its `COMMIT`, `END` or `ROLLBACK`.
    pub fn is_open(&self) -> bool {
        self.log.is_some()
    }

    /// Adds the entry to the log of the open transaction. With no open transaction the entry
    /// is dropped: a caller whose entry costs work to build checks `is_open` first.
    pub(super) fn record(&mut self, undo: Undo) {
        if let Some(log) = &mut self.log {
            log.push(undo);
        }
    }
}

/// True when the statement with this first word, in upper case, is one of this module.
pub(super) fn is_transaction(first: &str) -> bool {
    matches!(first, "BEGIN" | "COMMIT" | "END" | "ROLLBACK")
}

/// Runs `BEGIN [DEFERRED | IMMEDIATE | EXCLUSIVE] [TRANSACTION]`, `(COMMIT | END)
/// [TRANSACTION]` or `ROLLBACK [TRANSACTION]`. The syntax is checked first, and then the
/// state: the error texts of a `BEGIN` inside a transaction, and of a `COMMIT`, `END` or
/// `ROLLBACK` with no transaction, are the texts of SQLite. A name after `TRANSACTION` and
/// `ROLLBACK TO` are errors here.
/// Measurements: `docs/sqlite-measurements.md`, section `mod transaction`.
pub(super) fn run(
    tables: &mut Vec<Table>,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<(), Error> {
    let mut parser = Parser::new(tokens);
    let begin = parser.keyword("BEGIN");
    let commit = !begin && (parser.keyword("COMMIT") || parser.keyword("END"));
    if !begin && !commit && !parser.keyword("ROLLBACK") {
        return Err(parser.unexpected());
    }
    // In SQLite the three kinds differ in when the transaction starts to read and to write the
    // database file, and so in its locks. Here there is no file and no lock: one kind.
    if begin && !parser.keyword("DEFERRED") && !parser.keyword("IMMEDIATE") {
        parser.keyword("EXCLUSIVE");
    }
    parser.keyword("TRANSACTION");
    if parser.pos < parser.tokens.len() {
        return Err(parser.unexpected());
    }
    if begin {
        if transaction.is_open() {
            return Err(Error(
                "cannot start a transaction within a transaction".to_string(),
            ));
        }
        transaction.log = Some(Vec::new());
        return Ok(());
    }
    let Some(log) = transaction.log.take() else {
        let what = if commit { "commit" } else { "rollback" };
        return Err(Error(format!("cannot {what} - no transaction is active")));
    };
    if !commit {
        for undo in log.into_iter().rev() {
            apply(tables, undo)?;
        }
    }
    Ok(())
}

/// The error for an entry of the log that does not fit the tables. The order of `run` makes
/// each entry fit, so no statement gives it.
fn misfit() -> Error {
    Error("the undo log of the transaction does not fit the tables".to_string())
}

/// Undoes one change. The tables are those just after the change.
fn apply(tables: &mut Vec<Table>, undo: Undo) -> Result<(), Error> {
    match undo {
        Undo::Insert {
            table,
            rows,
            keys,
            entries,
        } => {
            let table = tables.get_mut(table).ok_or_else(misfit)?;
            table.rows.truncate(rows);
            for key in &keys {
                table.keys.remove(key);
            }
            for (index, entries) in table.indexes.iter_mut().zip(entries) {
                index.remove_entries(entries);
            }
        }
        Undo::Delete { table, removed } => {
            let table = tables.get_mut(table).ok_or_else(misfit)?;
            put_back(table, removed)?;
        }
        Undo::CreateTable => {
            tables.pop().ok_or_else(misfit)?;
        }
        Undo::DropTable { at, table } => {
            if at > tables.len() {
                return Err(misfit());
            }
            tables.insert(at, table);
        }
        Undo::CreateIndex { table } => {
            let table = tables.get_mut(table).ok_or_else(misfit)?;
            table.indexes.pop().ok_or_else(misfit)?;
        }
        Undo::DropIndex { table, at, index } => {
            let table = tables.get_mut(table).ok_or_else(misfit)?;
            if at > table.indexes.len() {
                return Err(misfit());
            }
            table.indexes.insert(at, index);
        }
    }
    Ok(())
}

/// Puts the rows of a `DELETE` back at their places, with their primary key values and the
/// keys of each unique index. A `DELETE` makes the keys again from the rows that stay, and
/// each key is the key of one row, so the keys of the rows that come back are the keys that
/// it removed.
///
/// The rows go back in place, from the end: the vector of the rows grows by the removed rows,
/// in the room that the `DELETE` left, and only the rows after the first place move. The rows
/// before it stay where they are, and no new vector is made.
fn put_back(table: &mut Table, removed: Vec<(usize, Vec<Cell>)>) -> Result<(), Error> {
    let stayed = table.rows.len();
    let total = stayed + removed.len();
    let ascending = removed.windows(2).all(|pair| pair[0].0 < pair[1].0);
    if !ascending || removed.last().is_some_and(|(at, _)| *at >= total) {
        return Err(misfit());
    }
    // An empty row allocates nothing. The empty rows are the room for the removed rows: they
    // are always the rows from `next` to `end`, one for each removed row not yet back.
    table.rows.resize_with(total, Vec::new);
    let rows = &mut table.rows;
    let mut next = stayed;
    let mut end = total;
    for (at, row) in removed.into_iter().rev() {
        // The places go up and the last one is below `total`, so the place of the `k`-th
        // removed row is at least `k`, and a row that stayed is there to move.
        while end > at + 1 {
            next -= 1;
            end -= 1;
            rows.swap(next, end);
        }
        end -= 1;
        if let Some(column) = table.primary_key
            && let Some(Cell::Int(key)) = row.get(column)
        {
            table.keys.insert(*key);
        }
        for index in &mut table.indexes {
            index.add_row(&row);
        }
        rows[at] = row;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
