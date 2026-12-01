//! `DROP TABLE`, `DROP INDEX` and `DELETE`.
//!
//! The syntax is from https://www.sqlite.org/lang_droptable.html,
//! https://www.sqlite.org/lang_dropindex.html and https://www.sqlite.org/lang_delete.html.
//! An index lives in its table, so a table that is dropped takes its indexes with it.
//! The module `target` reads the table, the `WHERE`, the `ORDER BY` and the `LIMIT` of a
//! `DELETE`.
//! Measurements: `docs/sqlite-measurements.md`, sections `drop`, `delete` and `kept`.

use super::index;
use super::tables::Table;
use super::target::Target;
use super::transaction::{Transaction, Undo};
use super::value::Cell;
use super::work::units;
use super::{Compute, Failed, Limits, Parser, Work};
use crate::Error;
use crate::lexer::Token;

/// Runs `DROP TABLE [IF EXISTS] <name>` and `DROP INDEX [IF EXISTS] <name>`.
/// A table goes with its rows and its indexes, and an index goes with its unique check.
/// A name that is no table, or no index, is the error of SQLite, and no error with
/// `IF EXISTS`. `DROP VIEW`, `DROP TRIGGER` and a schema name are errors here.
/// Measurements: `docs/sqlite-measurements.md`, section `drop`.
/// In an open transaction the entry of the undo log is one unit of work, counted before the
/// change.
pub(super) fn drop(
    tables: &mut Vec<Table>,
    work: &Work,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<(), Error> {
    let mut parser = Parser::new(tokens);
    if !parser.keyword("DROP") {
        return Err(parser.unexpected());
    }
    let is_table = parser.keyword("TABLE");
    if !is_table && !parser.keyword("INDEX") {
        return Err(parser.unexpected());
    }
    let if_exists = parser.keyword("IF");
    if if_exists && !parser.keyword("EXISTS") {
        return Err(parser.unexpected());
    }
    let name = parser.name()?;
    if parser.pos < parser.tokens.len() {
        return Err(parser.unexpected());
    }
    if is_table {
        let found = tables
            .iter()
            .position(|table| table.name.eq_ignore_ascii_case(name));
        match found {
            Some(at) => {
                // The table moves into the undo log of an open transaction.
                work.charge(u64::from(transaction.is_open()))?;
                let table = tables.remove(at);
                transaction.record(Undo::DropTable { at, table });
            }
            None if if_exists => {}
            None => return Err(Error(format!("no such table: {name}"))),
        }
    } else {
        match index::find(tables, name) {
            Some((table, at)) => {
                work.charge(u64::from(transaction.is_open()))?;
                let index = tables[table].indexes.remove(at);
                transaction.record(Undo::DropIndex { table, at, index });
            }
            None if if_exists => {}
            None => return Err(Error(format!("no such index: {name}"))),
        }
    }
    Ok(())
}

/// Runs `DELETE FROM <table> [AS <alias>] [WHERE <expr>] [ORDER BY <terms>] [LIMIT <limit>]`
/// and gives the number of rows that it removed. The module `target` picks the rows. The
/// keys of the primary key and of each unique index are made again from the rows that stay.
/// In an open transaction the removed rows move into its undo log, with their places.
/// `INDEXED BY` and `RETURNING` are errors here.
/// Before the change it counts the units of work of the keys that it makes again, one for
/// each row that stays and each unique constraint, and of each row that moves into the log.
/// Measurements: `docs/sqlite-measurements.md`, sections `delete` and `mod target`.
pub(super) fn delete(
    tables: &mut [Table],
    limits: &Limits,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<usize, Failed> {
    let (at, stays) = kept(tables, limits, tokens)?;
    let count = stays.iter().filter(|stays| !**stays).count();
    if count == 0 {
        return Ok(0);
    }
    let keys = units(stays.len() - count, tables[at].unique_constraints());
    let logged = if transaction.is_open() {
        units(count, 1)
    } else {
        0
    };
    limits.work.charge(keys.saturating_add(logged))?;
    let table = &mut tables[at];
    let mut stays = stays.into_iter();
    let removed: Vec<(usize, Vec<Cell>)> = if transaction.is_open() {
        let mut place = 0;
        let mut places = Vec::new();
        let gone: Vec<Vec<Cell>> = table
            .rows
            .extract_if(.., |_| {
                let goes = !stays.next().unwrap_or(true);
                if goes {
                    places.push(place);
                }
                place += 1;
                goes
            })
            .collect();
        places.into_iter().zip(gone).collect()
    } else {
        table.rows.retain(|_| stays.next().unwrap_or(true));
        Vec::new()
    };
    table.keys = match table.primary_key {
        Some(column) => table
            .rows
            .iter()
            .filter_map(|row| match row[column] {
                Cell::Int(key) => Some(key),
                _ => None,
            })
            .collect(),
        None => Default::default(),
    };
    for index in &mut table.indexes {
        index.refill(&table.rows);
    }
    transaction.record(Undo::Delete { table: at, removed });
    Ok(count)
}

/// The table of a `DELETE` as its place in `tables`, and for each of its rows whether the
/// row stays. The `WHERE` follows the rules of the `WHERE` of a `SELECT` on that one table,
/// and a row goes when the value is not 0 and not NULL: `target::decisions`. With no `LIMIT`
/// the `WHERE` reads the rows in the order of the inserts. Each row that it reads is one unit
/// of work, and with no `WHERE` and no `LIMIT` it reads each row to remove it.
/// Measurements: `docs/sqlite-measurements.md`, sections `kept` and `where_terms`.
fn kept<'a>(
    tables: &'a [Table],
    limits: &Limits,
    tokens: Vec<Token<'a>>,
) -> Result<(usize, Vec<bool>), Error> {
    let mut parser = Parser::new(tokens);
    if !(parser.keyword("DELETE") && parser.keyword("FROM")) {
        return Err(parser.unexpected());
    }
    let Target { at, table } = parser.target(tables)?;
    let choice = parser.choice("DELETE")?;
    if choice.filter.is_none() && !choice.limited() {
        limits.work.charge(units(table.rows.len(), 1))?;
        return Ok((at, vec![false; table.rows.len()]));
    }
    let mut compute = Compute::new(&parser.tree);
    compute.changes = limits.changes;
    compute.work = Some(&limits.work);
    let mut stays = vec![true; table.rows.len()];
    for place in choice.chosen(&mut compute, &parser.tree, table, false)? {
        stays[place] = false;
    }
    Ok((at, stays))
}

#[cfg(test)]
mod tests;
