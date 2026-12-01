//! `BEGIN`, `COMMIT`, `END` and `ROLLBACK`: transactions on the tables in memory.
//!
//! The syntax and the rules are from https://www.sqlite.org/lang_transaction.html.
//! `BEGIN` starts an empty undo log, `COMMIT` drops it, and `ROLLBACK` checks it and applies it
//! in reverse order: the tables of the `BEGIN` come back, or nothing changes. `Undo` has the
//! rule for each code path that changes stored data. A statement that is an error changes
//! nothing, inside a transaction too, and the transaction stays open. The limits of the
//! database are not in the log, so a `ROLLBACK` gives back no count and no unit of work.
//! `SAVEPOINT`, `RELEASE` and `ROLLBACK TO` are errors here.
//! Measurements: `docs/sqlite-measurements.md`, section `mod transaction`.

use super::conflict;
use super::index::Index;
use super::tables::Table;
use super::value::Cell;
use super::work::units;
use super::{Parser, Work};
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
/// added. An `UPDATE` moves the old value of each changed row into its entry. A statement of
/// the module `conflict` records up to three entries, in this order: the rows that it
/// removed, the rows that it changed and the rows that it added. `OR FAIL` records them for
/// the rows before the row that failed. `Done::apply` in the module `conflict` has the rule.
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
    /// An `UPDATE` on the table at `table`: the place of each changed row with its old value,
    /// in the order of the places, after the rows that a `REPLACE` of the same statement
    /// removed. The rows stay at their places, so the undo puts each old value back at its
    /// place, with its primary key value and its unique index keys.
    Update {
        table: usize,
        changed: Vec<(usize, Vec<Cell>)>,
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
    work: &Work,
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
    if !transaction.is_open() {
        let what = if commit { "commit" } else { "rollback" };
        return Err(Error(format!("cannot {what} - no transaction is active")));
    };
    if commit {
        transaction.log = None;
        return Ok(());
    }
    roll_back(tables, work, transaction)
}

/// The work of `ROLLBACK`, also for a constraint error of `OR ROLLBACK`: the tables of the
/// `BEGIN` come back and the transaction ends. A log that does not fit is an error before any
/// change: the tables and the log stay as they are, and the transaction stays open. With no
/// open transaction it changes nothing. The units of work of the undo (`cost`) are counted
/// before any change too, and a log above the work limit is that error in the same way.
pub(super) fn roll_back(
    tables: &mut Vec<Table>,
    work: &Work,
    transaction: &mut Transaction,
) -> Result<(), Error> {
    let Some(log) = &transaction.log else {
        return Ok(());
    };
    fits(tables, log)?;
    work.charge(cost(tables, log))?;
    let log = transaction.log.take().unwrap_or_default();
    for undo in log.into_iter().rev() {
        apply(tables, undo);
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
fn fits(tables: &[Table], log: &[Undo]) -> Result<(), Error> {
    let mut shapes: Vec<Shape> = tables.iter().map(Shape::of).collect();
    for (at, undo) in log.iter().enumerate().rev() {
        if !fit(&mut shapes, undo) {
            return Err(Error(format!(
                "the undo log does not fit the tables at entry {} of {}: {}",
                at + 1,
                log.len(),
                name(undo)
            )));
        }
    }
    Ok(())
}

/// True when the entry fits the shapes. Then the shapes become those after its undo.
fn fit(shapes: &mut Vec<Shape>, undo: &Undo) -> bool {
    match undo {
        Undo::Insert { table, rows } => match shapes.get_mut(*table) {
            Some(shape) if *rows <= shape.rows => {
                shape.rows = *rows;
                true
            }
            _ => false,
        },
        Undo::Delete { table, removed } => {
            let Some(shape) = shapes.get_mut(*table) else {
                return false;
            };
            // The places go up, the last one is a place of the table after the undo, and each
            // row has one cell for each column.
            let total = shape.rows + removed.len();
            let ascending = removed.windows(2).all(|pair| pair[0].0 < pair[1].0);
            let inside = removed.last().is_none_or(|(at, _)| *at < total);
            let wide = removed.iter().all(|(_, row)| row.len() == shape.columns);
            shape.rows = total;
            ascending && inside && wide
        }
        // The places go up, each one is a place of the table, and each old row has one cell
        // for each column. The shape stays.
        Undo::Update { table, changed } => {
            let Some(shape) = shapes.get(*table) else {
                return false;
            };
            let ascending = changed.windows(2).all(|pair| pair[0].0 < pair[1].0);
            let inside = changed.last().is_none_or(|(at, _)| *at < shape.rows);
            let wide = changed.iter().all(|(_, row)| row.len() == shape.columns);
            ascending && inside && wide
        }
        Undo::CreateTable => shapes.pop().is_some(),
        Undo::DropTable { at, table } => {
            if *at > shapes.len() {
                return false;
            }
            shapes.insert(*at, Shape::of(table));
            true
        }
        Undo::CreateIndex { table } => match shapes.get_mut(*table) {
            Some(shape) if shape.indexes > 0 => {
                shape.indexes -= 1;
                true
            }
            _ => false,
        },
        Undo::DropIndex { table, at, index } => match shapes.get_mut(*table) {
            Some(shape) if *at <= shape.indexes && index.fits(shape.columns) => {
                shape.indexes += 1;
                true
            }
            _ => false,
        },
    }
}

/// What `cost` reads of one table: its rows, and the unique constraints of its rows.
struct Keyed {
    rows: usize,
    primary: bool,
    /// For each index, in its order, true when it is unique.
    unique: Vec<bool>,
}

impl Keyed {
    fn of(table: &Table) -> Keyed {
        Keyed {
            rows: table.rows.len(),
            primary: table.primary_key.is_some(),
            unique: table.indexes.iter().map(Index::is_unique).collect(),
        }
    }

    /// The keys of one row: one for the primary key and one for each unique index.
    fn keys(&self) -> usize {
        usize::from(self.primary) + self.unique.iter().filter(|unique| **unique).count()
    }
}

/// The units of work of the undo of the log, which `fits` checked: in the order of `ROLLBACK`,
/// one for each row that an entry puts back or removes and one for each key of such a row, two
/// for the keys of a row of an `UPDATE` (the keys of now leave and the old keys come back), and
/// one for each entry of a `CREATE` or a `DROP`. It follows the tables as `fits` does.
fn cost(tables: &[Table], log: &[Undo]) -> u64 {
    let mut shapes: Vec<Keyed> = tables.iter().map(Keyed::of).collect();
    let mut cost: u64 = 0;
    for undo in log.iter().rev() {
        let step = match undo {
            Undo::Insert { table, rows } => match shapes.get_mut(*table) {
                Some(shape) => {
                    let removed = shape.rows.saturating_sub(*rows);
                    shape.rows = *rows;
                    units(removed, 1 + shape.keys())
                }
                None => 0,
            },
            Undo::Delete { table, removed } => match shapes.get_mut(*table) {
                Some(shape) => {
                    shape.rows += removed.len();
                    units(removed.len(), 1 + shape.keys())
                }
                None => 0,
            },
            Undo::Update { table, changed } => match shapes.get(*table) {
                Some(shape) => units(changed.len(), 1 + 2 * shape.keys()),
                None => 0,
            },
            Undo::CreateTable => {
                shapes.pop();
                1
            }
            Undo::DropTable { at, table } => {
                if *at <= shapes.len() {
                    shapes.insert(*at, Keyed::of(table));
                }
                1
            }
            Undo::CreateIndex { table } => {
                if let Some(shape) = shapes.get_mut(*table) {
                    shape.unique.pop();
                }
                1
            }
            Undo::DropIndex { table, at, index } => {
                if let Some(shape) = shapes.get_mut(*table)
                    && *at <= shape.unique.len()
                {
                    shape.unique.insert(*at, index.is_unique());
                }
                1
            }
        };
        cost = cost.saturating_add(step);
    }
    cost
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
        Undo::Update { table, changed } => {
            let rows = match changed.len() {
                1 => "1 row".to_string(),
                count => format!("{count} rows"),
            };
            format!("the undo of an UPDATE of {rows} on the table at place {table}")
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
        Undo::Update { table, changed } => conflict::restore(&mut tables[table], changed),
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
