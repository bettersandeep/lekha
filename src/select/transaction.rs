//! `BEGIN`, `COMMIT`, `END` and `ROLLBACK`: transactions on the tables in memory.
//!
//! The syntax and the rules are from https://www.sqlite.org/lang_transaction.html.
//! `BEGIN` starts an empty undo log, `COMMIT` drops it, and `ROLLBACK` checks it and applies it
//! in reverse order: the tables of the `BEGIN` come back, or nothing changes. `Undo` has the
//! rule for each code path that changes stored data. A statement that is an error changes
//! nothing, inside a transaction too, and the transaction stays open. The counts of the limits
//! of the database are not in the log, so a `ROLLBACK` gives back no count, and its undo is work.
//! `SAVEPOINT`, `RELEASE` and `ROLLBACK TO` are errors here.
//! Measurements: `docs/sqlite-measurements.md`, section `mod transaction`.

use super::index::Index;
use super::tables::Table;
use super::value::Cell;
use super::{Limits, Parser};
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
/// added. Before the change, the statement counts the units of work of the entry with
/// `Limits::logged`: one for each row of the entry, and for a `DELETE` also one for each key
/// that its undo puts back. `fit` gives the `ROLLBACK` that applies it one unit for each row.
/// A future `UPDATE` (ticket #158) follows the same rules.
///
/// `ROLLBACK` applies the entries in reverse order, so the tables before each entry are the
/// tables just after its change: each place in a list is right at that time. Before it
/// changes a table, `fits` checks each entry in that order. The work of a
/// `ROLLBACK` follows the rows that changed since the `BEGIN`; the undo of a `DELETE` puts
/// its rows back in place and moves each row after its first place one time, as the
/// `DELETE` did. The work of `BEGIN` and `COMMIT` does not depend on the number of rows.
pub(super) enum Undo {
    /// An `INSERT` that added rows at the end of the table at `table`: the number of rows
    /// before it. A table can only grow at its end, so the new rows are the last ones. The
    /// entry holds no key: the undo takes the primary key values and the keys of each unique
    /// index from the rows that it removes.
    Insert { table: usize, rows: usize },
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
    limits: &mut Limits,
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
    let Some(log) = &transaction.log else {
        let what = if commit { "commit" } else { "rollback" };
        return Err(Error(format!("cannot {what} - no transaction is active")));
    };
    // A log that does not fit is an error before any change: the tables and the log stay as
    // they are, and the transaction stays open. So is a log whose undo takes the count of
    // work above the work limit: `fits` gives the units, and a `ROLLBACK` gives back no work.
    if !commit {
        let units = fits(tables, log)?;
        limits.work(Some(units))?;
    }
    let log = transaction.log.take().unwrap_or_default();
    if !commit {
        for undo in log.into_iter().rev() {
            apply(tables, undo);
        }
    }
    Ok(())
}

/// What `apply` reads of one table: the number of its columns, of its rows and of its
/// indexes.
struct Shape {
    columns: usize,
    rows: usize,
    indexes: usize,
}

impl Shape {
    fn of(table: &Table) -> Shape {
        Shape {
            columns: table.columns.len(),
            rows: table.rows.len(),
            indexes: table.indexes.len(),
        }
    }
}

/// Checks each entry of the log against the tables, in the order in which `ROLLBACK` applies
/// them: from the last entry to the first. It changes no table. It follows the shape of each
/// table as the entries before would change it, so an entry is checked against the tables
/// just before its undo. When each entry fits, `apply` reads no place that is not there.
/// Otherwise the error names the first entry that does not fit, in that order.
/// It gives the units of work of the undo: `fit` has them.
fn fits(tables: &[Table], log: &[Undo]) -> Result<u64, Error> {
    let mut shapes: Vec<Shape> = tables.iter().map(Shape::of).collect();
    let mut units: u64 = 0;
    for (at, undo) in log.iter().enumerate().rev() {
        let Some(entries) = fit(&mut shapes, undo) else {
            return Err(Error(format!(
                "the undo log does not fit the tables at entry {} of {}: {}",
                at + 1,
                log.len(),
                name(undo)
            )));
        };
        units = units.saturating_add(u64::try_from(entries).unwrap_or(u64::MAX));
    }
    Ok(units)
}

/// The units of work of the undo of the entry, when it fits the shapes, and `None` when it
/// does not. Then the shapes become those after its undo. An entry of an `INSERT` is one unit
/// for each row that its undo removes, an entry of a `DELETE` one for each row that it puts
/// back, and each other entry one unit. The statement that wrote the entry counted these
/// units too, and for a `DELETE` also the keys that the undo puts back: `Limits::logged`.
fn fit(shapes: &mut Vec<Shape>, undo: &Undo) -> Option<usize> {
    match undo {
        Undo::Insert { table, rows } => match shapes.get_mut(*table) {
            Some(shape) if *rows <= shape.rows => {
                let removed = shape.rows - *rows;
                shape.rows = *rows;
                Some(removed)
            }
            _ => None,
        },
        Undo::Delete { table, removed } => {
            let shape = shapes.get_mut(*table)?;
            // The places go up, the last one is a place of the table after the undo, and each
            // row has one cell for each column.
            let total = shape.rows + removed.len();
            let ascending = removed.windows(2).all(|pair| pair[0].0 < pair[1].0);
            let inside = removed.last().is_none_or(|(at, _)| *at < total);
            let wide = removed.iter().all(|(_, row)| row.len() == shape.columns);
            shape.rows = total;
            (ascending && inside && wide).then_some(removed.len())
        }
        Undo::CreateTable => shapes.pop().map(|_| 1),
        Undo::DropTable { at, table } => {
            if *at > shapes.len() {
                return None;
            }
            shapes.insert(*at, Shape::of(table));
            Some(1)
        }
        Undo::CreateIndex { table } => match shapes.get_mut(*table) {
            Some(shape) if shape.indexes > 0 => {
                shape.indexes -= 1;
                Some(1)
            }
            _ => None,
        },
        Undo::DropIndex { table, at, index } => match shapes.get_mut(*table) {
            Some(shape) if *at <= shape.indexes && index.fits(shape.columns) => {
                shape.indexes += 1;
                Some(1)
            }
            _ => None,
        },
    }
}

/// The entry in words, for the error of `fits`.
fn name(undo: &Undo) -> String {
    match undo {
        Undo::Insert { table, rows } => {
            format!("the undo of an INSERT on the table at place {table}, back to {rows} rows")
        }
        Undo::Delete { table, removed } => {
            let rows = match removed.len() {
                1 => "1 row".to_string(),
                count => format!("{count} rows"),
            };
            format!("the undo of a DELETE of {rows} on the table at place {table}")
        }
        Undo::CreateTable => "the undo of a CREATE TABLE".to_string(),
        Undo::DropTable { at, table } => {
            format!("the undo of a DROP TABLE of {} at place {at}", table.name)
        }
        Undo::CreateIndex { table } => {
            format!("the undo of a CREATE INDEX on the table at place {table}")
        }
        Undo::DropIndex { table, at, index } => format!(
            "the undo of a DROP INDEX of {} at place {at} of the table at place {table}",
            index.name
        ),
    }
}

/// Undoes one change. The tables are those just after the change. `fits` checked each place
/// that it reads.
fn apply(tables: &mut Vec<Table>, undo: Undo) {
    match undo {
        Undo::Insert { table, rows } => {
            // Each row of the table has its own primary key value and its own key in each
            // unique index, so the keys of the rows that go are the keys that the `INSERT`
            // added.
            let table = &mut tables[table];
            for row in table.rows.drain(rows..) {
                if let Some(column) = table.primary_key
                    && let Some(Cell::Int(key)) = row.get(column)
                {
                    table.keys.remove(key);
                }
                for index in &mut table.indexes {
                    index.remove_row(&row);
                }
            }
        }
        Undo::Delete { table, removed } => put_back(&mut tables[table], removed),
        Undo::CreateTable => {
            tables.pop();
        }
        Undo::DropTable { at, table } => tables.insert(at, table),
        Undo::CreateIndex { table } => {
            tables[table].indexes.pop();
        }
        Undo::DropIndex { table, at, index } => tables[table].indexes.insert(at, index),
    }
}

/// Puts the rows of a `DELETE` back at their places, with their primary key values and the
/// keys of each unique index. A `DELETE` makes the keys again from the rows that stay, and
/// each key is the key of one row, so the keys of the rows that come back are the keys that
/// it removed. `fits` checked that the places go up and that the last one is inside the
/// table after the undo.
///
/// The rows go back in place, from the end: the vector of the rows grows by the removed rows,
/// in the room that the `DELETE` left, and only the rows after the first place move. The rows
/// before it stay where they are, and no new vector is made.
fn put_back(table: &mut Table, removed: Vec<(usize, Vec<Cell>)>) {
    let stayed = table.rows.len();
    let total = stayed + removed.len();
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
}

#[cfg(test)]
mod tests;
