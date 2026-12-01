//! `DROP TABLE`, `DROP INDEX` and `DELETE`.
//!
//! The syntax is from https://www.sqlite.org/lang_droptable.html,
//! https://www.sqlite.org/lang_dropindex.html and https://www.sqlite.org/lang_delete.html.
//! An index lives in its table, so a table that is dropped takes its indexes with it.
//! Measurements: `docs/sqlite-measurements.md`, sections `drop`, `delete` and `kept`.

use super::compute::where_terms;
use super::index;
use super::tables::{Source, Table, no_index};
use super::transaction::{Transaction, Undo};
use super::value::Cell;
use super::{Compute, Limits, Parser, units};
use crate::Error;
use crate::lexer::Token;

/// Runs `DROP TABLE [IF EXISTS] <name>` and `DROP INDEX [IF EXISTS] <name>`.
/// A table goes with its rows and its indexes, and an index goes with its unique check.
/// A name that is no table, or no index, is the error of SQLite, and no error with
/// `IF EXISTS`. `DROP VIEW`, `DROP TRIGGER` and a schema name are errors here.
/// Measurements: `docs/sqlite-measurements.md`, section `drop`.
pub(super) fn drop(
    tables: &mut Vec<Table>,
    limits: &mut Limits,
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
    // The one entry of the undo log is the work of a `DROP` that drops something.
    let entry = units(Some(Limits::logged(transaction, 1)));
    if is_table {
        let found = tables
            .iter()
            .position(|table| table.name.eq_ignore_ascii_case(name));
        match found {
            Some(at) => {
                limits.work(entry)?;
                // The table moves into the undo log of an open transaction.
                let table = tables.remove(at);
                transaction.record(Undo::DropTable { at, table });
            }
            None if if_exists => {}
            None => return Err(Error(format!("no such table: {name}"))),
        }
    } else {
        match index::find(tables, name) {
            Some((table, at)) => {
                limits.work(entry)?;
                let index = tables[table].indexes.remove(at);
                transaction.record(Undo::DropIndex { table, at, index });
            }
            None if if_exists => {}
            None => return Err(Error(format!("no such index: {name}"))),
        }
    }
    Ok(())
}

/// Runs `DELETE FROM <table> [WHERE <expr>]`: removes each row for which the expression is
/// true, or each row when there is no `WHERE`. When the `WHERE` is an error for one row,
/// the statement removes no row. Then the keys of the primary key and of each unique index
/// are made again from the rows that stay, so a new row can have the values of a row that
/// is gone. An alias, `INDEXED BY`, `ORDER BY`, `LIMIT` and `RETURNING` are errors here.
/// In an open transaction the removed rows move into its undo log, with their places.
/// The work: `kept` counts the rows that it reads, and a `DELETE` that removes a row counts
/// one unit for each row of the table, which goes or moves, and one for each row that stays
/// for the primary key and for each unique index, whose keys it makes again. In an open
/// transaction, each removed row is one unit more for the undo log, and one more for the
/// primary key and for each unique index, whose keys the undo puts back. It counts them
/// before it changes the table.
/// Measurements: `docs/sqlite-measurements.md`, section `delete`.
pub(super) fn delete(
    tables: &mut [Table],
    limits: &mut Limits,
    transaction: &mut Transaction,
    tokens: Vec<Token<'_>>,
) -> Result<(), Error> {
    let (at, stays) = kept(tables, limits, tokens)?;
    let removed = stays.iter().filter(|stays| !**stays).count();
    if removed == 0 {
        return Ok(());
    }
    let table = &mut tables[at];
    let keyed = usize::from(table.primary_key.is_some()) + table.unique_indexes();
    // The entry of the undo log holds the removed rows, and its undo puts back their keys.
    let logged = removed
        .checked_mul(1 + keyed)
        .map(|entry| Limits::logged(transaction, entry));
    let work = (stays.len() - removed)
        .checked_mul(keyed)
        .and_then(|keys| keys.checked_add(stays.len()))
        .and_then(|work| work.checked_add(logged?));
    limits.work(units(work))?;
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
    Ok(())
}

/// The table of a `DELETE` as its place in `tables`, and for each of its rows whether the
/// row stays. The `WHERE` follows the rules of the `WHERE` of a `SELECT` on that one table:
/// a name is a column of the table, an aggregate function and a text value are errors, and
/// a row goes when the value is not 0 and not NULL. A table with no index computes the terms
/// in the order of SQLite, as a `SELECT` does: `compute::where_terms`.
/// Before it reads the rows, it counts one unit of work for each row of the table, also for
/// a `WHERE` that is false before the rows: it then still gives one answer for each row.
/// Measurements: `docs/sqlite-measurements.md`, sections `kept` and `where_terms`.
fn kept<'a>(
    tables: &'a [Table],
    limits: &mut Limits,
    tokens: Vec<Token<'a>>,
) -> Result<(usize, Vec<bool>), Error> {
    let end = tokens.len();
    let mut parser = Parser::new(tokens);
    if !(parser.keyword("DELETE") && parser.keyword("FROM")) {
        return Err(parser.unexpected());
    }
    let name = parser.name()?;
    let found = tables
        .iter()
        .position(|table| table.name.eq_ignore_ascii_case(name));
    let Some(at) = found else {
        return Err(Error(format!("no such table: {name}")));
    };
    let table = &tables[at];
    let filter = if parser.keyword("WHERE") {
        parser.sources.push(Source::of(table));
        Some(parser.checked(true)?)
    } else {
        None
    };
    if parser.pos < end {
        return Err(parser.unexpected());
    }
    limits.work(units(Some(table.rows.len())))?;
    let Some(filter) = filter else {
        return Ok((at, vec![false; table.rows.len()]));
    };
    let mut compute = Compute::new(&parser.tree);
    // A `DELETE` puts no constant in place of a column: `compute::where_terms`.
    let ordered = no_index(table)
        .then(|| where_terms(&parser.tree, filter, false))
        .flatten();
    let mut each = ordered.as_ref().map(|(terms, _, _)| &terms[..]);
    if let Some((terms, first, _)) = &ordered {
        match compute.before_rows(&terms[..*first])? {
            Some(false) => return Ok((at, vec![true; table.rows.len()])),
            Some(true) => each = Some(&terms[*first..]),
            None => {}
        }
    }
    let mut kept = Vec::with_capacity(table.rows.len());
    for row in &table.rows {
        compute.row.clear();
        compute.row.extend_from_slice(row);
        let goes = match each {
            Some(terms) => compute.keeps(terms)?,
            None => compute.holds(filter)?,
        };
        kept.push(!goes);
    }
    Ok((at, kept))
}

#[cfg(test)]
mod tests;
