//! `DROP TABLE`, `DROP INDEX` and `DELETE`.
//!
//! The syntax is from https://www.sqlite.org/lang_droptable.html,
//! https://www.sqlite.org/lang_dropindex.html and https://www.sqlite.org/lang_delete.html.
//! An index lives in its table, so a table that is dropped takes its indexes with it.
//! The module `target` reads the table, the `WHERE`, the `ORDER BY` and the `LIMIT` of a
//! `DELETE`.
//! Measurements: `docs/sqlite-measurements.md`, sections `drop`, `delete` and `kept`.

use super::index::{self, Index};
use super::tables::Table;
use super::target::Target;
use super::transaction::{Transaction, Undo};
use super::value::Cell;
use super::work::{Work, replaced, row_keys, unique_indexes, units};
use super::{Compute, Failed, Limits, Parser};
use crate::Error;
use crate::lexer::Token;

/// Runs `DROP TABLE [IF EXISTS] <name>` and `DROP INDEX [IF EXISTS] <name>`.
/// A table goes with its rows and its indexes, and an index goes with its unique check.
/// A name that is no table, or no index, is the error of SQLite, and no error with
/// `IF EXISTS`. `DROP VIEW`, `DROP TRIGGER` and a schema name are errors here.
/// The work limit counts the undo entry, and for an index the keys that go with it and the
/// places that it makes again (`replaced`), which its undo makes again too.
/// Measurements: `docs/sqlite-measurements.md`, section `drop`.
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
                work.charge(transaction.entry_units(0))?;
                let table = tables.remove(at);
                transaction.record(Undo::DropTable { at, table });
            }
            None if if_exists => {}
            None => return Err(Error(format!("no such table: {name}"))),
        }
    } else {
        match index::find(tables, name) {
            Some((table, at)) => {
                work.charge(drop_index_units(&tables[table], at, transaction))?;
                let index = tables[table].indexes.remove(at);
                let descending = &mut tables[table].descending;
                let direction = (at < descending.len()).then(|| descending.remove(at));
                tables[table].replace_places();
                transaction.record(Undo::DropIndex { table, at, index });
                // The undo of the entry puts the direction back with the index.
                transaction.keep_direction(direction.flatten());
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
/// The work of the removal is charged before it: `delete_units`.
/// Measurements: `docs/sqlite-measurements.md`, sections `delete` and `mod target`.
pub(super) fn delete(
    tables: &mut [Table],
    limits: &Limits,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<usize, Failed> {
    // A table or a column that is not there is an error of SQLite before the statement runs.
    let (at, stays) = kept(tables, limits, tokens).map_err(Failed::of_name)?;
    let count = stays.iter().filter(|stays| !**stays).count();
    if count == 0 {
        return Ok(0);
    }
    limits
        .work
        .charge(delete_units(&tables[at], count, transaction))?;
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
    // The rows after a removed row moved, so the places are made again.
    table.replace_places();
    for index in &mut table.indexes {
        index.refill(&table.rows);
    }
    transaction.record(Undo::Delete { table: at, removed });
    Ok(count)
}

/// The table of a `DELETE` as its place in `tables`, and for each of its rows whether the
/// row stays. The `WHERE` follows the rules of the `WHERE` of a `SELECT` on that one table,
/// and a row goes when the value is not 0 and not NULL: `target::decisions`. With no `LIMIT`
/// the `WHERE` reads the rows in the order of the inserts.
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

/// The units of the work limit of `DROP INDEX` of the index at `at` of `table`: the keys of a
/// unique index, which go with it, the places of the indexes that stay (`replaced`), and in an
/// open transaction the undo entry, whose undo makes the places of each index again.
fn drop_index_units(table: &Table, at: usize, transaction: &Transaction) -> u64 {
    let rows = table.rows.len();
    let before = table.indexes.len();
    let unique = table.indexes.get(at).is_some_and(Index::is_unique);
    let after = before.saturating_sub(1);
    let keys = if unique { units(rows) } else { 0 };
    let undo = transaction.entry_units(replaced(table, rows, before));
    keys.saturating_add(replaced(table, rows, after))
        .saturating_add(undo)
}

/// The units of the work limit of a `DELETE` that removes `removed` rows of `table`: one for
/// each removed row, and for each row that stays one for its move and its keys (`row_keys`),
/// which the `DELETE` makes again. In an open transaction the `Undo::Delete`: its undo puts
/// each removed row back with its keys in the unique indexes, moves the rows after them, and
/// makes the places of each row again (`replaced`).
fn delete_units(table: &Table, removed: usize, transaction: &Transaction) -> u64 {
    let rows = table.rows.len();
    let stay = rows.saturating_sub(removed);
    let unique = unique_indexes(table);
    let apply = units(removed).saturating_add(units(stay).saturating_mul(1 + row_keys(table)));
    let undo = units(removed)
        .saturating_mul(1 + units(unique))
        .saturating_add(units(stay))
        .saturating_add(replaced(table, rows, table.indexes.len()));
    apply.saturating_add(transaction.entry_units(undo))
}

#[cfg(test)]
mod tests;
