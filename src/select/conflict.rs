//! The conflict rules of https://www.sqlite.org/lang_conflict.html for `INSERT` and `UPDATE`:
//! `ROLLBACK`, `ABORT`, `FAIL`, `IGNORE` and `REPLACE`.
//!
//! The constraints of the engine are the `INTEGER PRIMARY KEY` and the unique indexes. A
//! statement changes a `Draft` of its table one row at a time, in the order of SQLite, and
//! each row is checked against the rows of the draft: the rows of the table with the changes
//! of the rows before it. A check is one lookup for each constraint: in the keys that the
//! statement changed, and then in `Table::keys` and `Table::places`. So its work follows the
//! rows of the statement, not the rows of the table. The table changes only after the last
//! row, or at the row that failed with `FAIL`, so a statement that is an error changes
//! nothing else. `Done::apply` makes the change and records the undo entries of an open
//! transaction. Measurements: `docs/sqlite-measurements.md`, section `mod conflict`.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::Parser;
use super::changes::Failed;
use super::tables::{Key, Table, key, stored, unique_failed};
use super::transaction::{Transaction, Undo};
use super::value::Cell;
use super::work::{Work, replaced, row_keys, unique_indexes, units};
use crate::Error;

/// The conflict rule of a statement. A statement with no `OR` has `Abort`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Rule {
    /// The error, no change by the statement, and the rollback of the open transaction.
    Rollback,
    /// The error, and no change by the statement.
    Abort,
    /// The error, and the changes of the rows before the row that failed stay.
    Fail,
    /// The row that fails is not changed or added, and the statement goes on.
    Ignore,
    /// The rows that the row clashes with are removed, and the statement goes on.
    Replace,
}

impl Parser<'_> {
    /// `OR (ROLLBACK | ABORT | FAIL | IGNORE | REPLACE)` after `INSERT` or `UPDATE`, or nothing
    /// when the next token is not `OR`. Each other word after `OR` is an error.
    pub(super) fn conflict_rule(&mut self) -> Result<Option<Rule>, Error> {
        if !self.keyword("OR") {
            return Ok(None);
        }
        let rules = [
            ("ROLLBACK", Rule::Rollback),
            ("ABORT", Rule::Abort),
            ("FAIL", Rule::Fail),
            ("IGNORE", Rule::Ignore),
            ("REPLACE", Rule::Replace),
        ];
        for (word, rule) in rules {
            if self.keyword(word) {
                return Ok(Some(rule));
            }
        }
        Err(self.unexpected())
    }
}

/// A row of a draft: a row of the table at its place, or a new row with its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Place {
    Old(usize),
    New(usize),
}

/// The key of a row for the columns of a unique constraint, as `Index` makes it. `None` for a
/// row with a NULL in one of the columns: such a row is equal to no row.
pub(super) fn entry(row: &[Cell], columns: &[usize]) -> Option<Vec<Key>> {
    columns
        .iter()
        .map(|column| match row.get(*column) {
            None | Some(Cell::Null) => None,
            Some(cell) => Some(key(cell)),
        })
        .collect()
}

/// Where the table keeps the keys of a unique constraint, with the place of each row.
#[derive(Clone, Copy)]
enum Source {
    /// `Table::keys`.
    Primary,
    /// The map of `Table::places` of the index at this place of `Table::indexes`.
    Index(usize),
}

/// One unique constraint of the table, with the keys that the statement changed.
struct Unique {
    columns: Vec<usize>,
    source: Source,
    /// Each key that the statement changed: the row that has it now, or `None` when no row
    /// has it now. Each other key is where the table has it.
    changed: HashMap<Vec<Key>, Option<Place>>,
}

#[cfg(test)]
thread_local! {
    /// The work of this thread: the keys that a draft looked up, and the rows whose places
    /// `Table::replace_places` made again. Only the tests read it.
    static WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// Counts one key that a draft looks up, for the tests.
fn count_lookup() {
    #[cfg(test)]
    WORK.with(|work| {
        let (lookups, moved) = work.get();
        work.set((lookups + 1, moved));
    });
}

/// Counts `rows` rows whose places are made again, for the tests.
pub(super) fn count_moved(rows: usize) {
    #[cfg(test)]
    WORK.with(|work| {
        let (lookups, moved) = work.get();
        work.set((lookups, moved + rows));
    });
    #[cfg(not(test))]
    let _ = rows;
}

/// The work of this thread since its start: the keys that drafts looked up, and the rows
/// whose places were made again.
#[cfg(test)]
pub(super) fn work() -> (usize, usize) {
    WORK.with(std::cell::Cell::get)
}

/// The table of one statement while the statement changes it.
pub(super) struct Draft<'t> {
    table: &'t Table,
    rule: Rule,
    /// The rows of the table that the statement changed: the new value, or `None` for a row
    /// that it removed.
    changed: HashMap<usize, Option<Vec<Cell>>>,
    /// The new rows, and `None` for a new row that a later row removed.
    added: Vec<Option<Vec<Cell>>>,
    /// The unique constraints that the statement can break, in the order of the checks of
    /// SQLite: the primary key, and then the unique indexes from the newest to the oldest.
    uniques: Vec<Unique>,
    /// True when `uniques` starts with the primary key.
    primary: bool,
    /// The rows that the statement added or changed: the count of `changes()`.
    count: usize,
    /// The work limit of the database: `REPLACE` counts the lookups of each row that it
    /// removes there (`resolve`).
    work: &'t Work,
}

impl<'t> Draft<'t> {
    /// A draft of `table` with no change. `touched` is true for each column that the
    /// statement can change: each column for an `INSERT`, and the assigned ones for an
    /// `UPDATE`. A constraint with no such column cannot fail, so it is not checked.
    /// The draft reads no row and no key of the table here.
    pub(super) fn new(
        table: &'t Table,
        rule: Rule,
        work: &'t Work,
        touched: &dyn Fn(usize) -> bool,
    ) -> Self {
        let mut uniques = Vec::new();
        let primary = table.primary_key.filter(|column| touched(*column));
        if let Some(column) = primary {
            uniques.push(Unique {
                columns: vec![column],
                source: Source::Primary,
                changed: HashMap::new(),
            });
        }
        for (at, index) in table.indexes.iter().enumerate().rev() {
            if index.is_unique() && index.columns().iter().any(|column| touched(*column)) {
                uniques.push(Unique {
                    columns: index.columns().to_vec(),
                    source: Source::Index(at),
                    changed: HashMap::new(),
                });
            }
        }
        Draft {
            table,
            rule,
            changed: HashMap::new(),
            added: Vec::new(),
            uniques,
            primary: primary.is_some(),
            count: 0,
            work,
        }
    }

    pub(super) fn table(&self) -> &'t Table {
        self.table
    }

    /// The units of the work limit of one row of the statement in the draft: one for the row,
    /// and for each constraint that it checks the lookup of its key, the lookup of the key that
    /// it replaces and the key that it writes.
    pub(super) fn row_units(&self) -> u64 {
        1 + units(self.uniques.len()).saturating_mul(3)
    }

    /// The row at `place` now, or `None` for a row that the statement removed.
    pub(super) fn row(&self, place: Place) -> Option<&[Cell]> {
        match place {
            Place::Old(at) => match self.changed.get(&at) {
                Some(state) => state.as_deref(),
                None => self.table.rows.get(at).map(Vec::as_slice),
            },
            Place::New(at) => self.added.get(at)?.as_deref(),
        }
    }

    /// The row whose primary key has the value `value` now. Only a draft of a statement that
    /// can change the primary key finds one: SQLite then finds the row of each rowid of its
    /// list in the table of now, also when that is another row than at the start.
    pub(super) fn keyed(&self, value: i64) -> Option<Place> {
        if !self.primary {
            return None;
        }
        self.lookup(0, &[Key::Integer(value)])
    }

    /// The row that has the key `entry` of the constraint at `at` of `uniques` now: one lookup
    /// in the keys that the statement changed, and if it is not there, one in the table.
    fn lookup(&self, at: usize, entry: &[Key]) -> Option<Place> {
        count_lookup();
        let unique = self.uniques.get(at)?;
        if let Some(state) = unique.changed.get(entry) {
            return *state;
        }
        let place = match unique.source {
            Source::Primary => match entry {
                [Key::Integer(value)] => self.table.keys.get(value),
                _ => None,
            },
            Source::Index(index) => self.table.places.get(index)?.get(entry),
        };
        place.copied().map(Place::Old)
    }

    /// The constraints that `row` breaks and the rows that it clashes with, in the order of the
    /// checks. `own` is the place of the row itself, which is no clash.
    fn clashes(&self, row: &[Cell], own: Option<Place>) -> Vec<(usize, Place)> {
        let mut found = Vec::new();
        for (at, unique) in self.uniques.iter().enumerate() {
            if let Some(entry) = entry(row, &unique.columns)
                && let Some(place) = self.lookup(at, &entry)
                && Some(place) != own
            {
                found.push((at, place));
            }
        }
        found
    }

    /// Follows the rule for the clashes `found` of a row: true when the row goes in, and false
    /// when `IGNORE` skips it. `REPLACE` removes each row that it clashes with, except the row
    /// at `keep`. Each other rule gives the error of the first constraint that it breaks.
    /// A row that `REPLACE` removes is one unit of the work limit for each constraint, the
    /// lookups of its keys, counted before the lookups: the charge of the next row of the
    /// statement, or `end`, then gives the error of the limit.
    fn resolve(&mut self, found: &[(usize, Place)], keep: Option<Place>) -> Result<bool, Error> {
        let Some((first, _)) = found.first() else {
            return Ok(true);
        };
        match self.rule {
            Rule::Ignore => Ok(false),
            Rule::Replace => {
                for (_, place) in found {
                    // A row that clashes through two constraints goes one time.
                    if Some(*place) == keep || self.row(*place).is_none() {
                        continue;
                    }
                    self.work.add(units(self.uniques.len()));
                    self.unkey(*place);
                    match *place {
                        Place::Old(at) => {
                            self.changed.insert(at, None);
                        }
                        Place::New(at) => self.added[at] = None,
                    }
                }
                Ok(true)
            }
            Rule::Rollback | Rule::Abort | Rule::Fail => {
                Err(unique_failed(self.table, &self.uniques[*first].columns))
            }
        }
    }

    /// Marks each key of the row at `place` as a key that no row has now.
    fn unkey(&mut self, place: Place) {
        let Some(row) = self.row(place) else {
            return;
        };
        let mut gone = Vec::new();
        for (at, unique) in self.uniques.iter().enumerate() {
            if let Some(entry) = entry(row, &unique.columns)
                && self.lookup(at, &entry) == Some(place)
            {
                gone.push((at, entry));
            }
        }
        for (at, entry) in gone {
            self.uniques[at].changed.insert(entry, None);
        }
    }

    /// Marks each key of `row` as the key of the row at `place`.
    fn key(&mut self, row: &[Cell], place: Place) {
        for unique in &mut self.uniques {
            if let Some(entry) = entry(row, &unique.columns) {
                unique.changed.insert(entry, Some(place));
            }
        }
    }

    /// Gives the row at `place` the value `row`, with its keys.
    fn put(&mut self, place: Place, row: Vec<Cell>) {
        self.unkey(place);
        self.key(&row, place);
        match place {
            Place::Old(at) => {
                self.changed.insert(at, Some(row));
            }
            Place::New(at) => self.added[at] = Some(row),
        }
    }

    /// Adds a new row, with the values that its columns store. True when it went in.
    /// With `REPLACE`, a new row whose primary key is the key of a row takes the place of that
    /// row, and each other row that it clashes with goes. The table then has the rows that
    /// SQLite has. The place of a row of a table with an `INTEGER PRIMARY KEY` is not seen:
    /// the engine reads it in the order of the key where the order counts (`key_order` in the
    /// module `tables`). `fill` uses that too.
    pub(super) fn insert(&mut self, row: Vec<Cell>) -> Result<bool, Error> {
        let found = self.clashes(&row, None);
        let slot = match found.first() {
            Some((0, place)) if self.primary && self.rule == Rule::Replace => Some(*place),
            _ => None,
        };
        if !self.resolve(&found, slot)? {
            return Ok(false);
        }
        match slot {
            Some(place) => self.put(place, row),
            None => {
                let place = Place::New(self.added.len());
                self.key(&row, place);
                self.added.push(Some(row));
            }
        }
        self.count += 1;
        Ok(true)
    }

    /// Gives the row at `place` the new value `row`. True when it changed.
    pub(super) fn update(&mut self, place: Place, row: Vec<Cell>) -> Result<bool, Error> {
        let found = self.clashes(&row, Some(place));
        if !self.resolve(&found, None)? {
            return Ok(false);
        }
        self.put(place, row);
        self.count += 1;
        Ok(true)
    }

    /// The changes of the draft, with no borrow of the table: `end` makes them.
    pub(super) fn finish(self) -> Done {
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for (at, state) in self.changed {
            match state {
                Some(row) => changed.push((at, row)),
                None => removed.push(at),
            }
        }
        changed.sort_unstable_by_key(|(at, _)| *at);
        removed.sort_unstable();
        Done {
            rule: self.rule,
            changed,
            removed,
            added: self.added.into_iter().flatten().collect(),
            count: self.count,
        }
    }
}

/// The changes of a statement: the rows that changed with their new values, the places of
/// the rows that it removed, both in the order of the places, and the new rows in their order.
pub(super) struct Done {
    rule: Rule,
    changed: Vec<(usize, Vec<Cell>)>,
    removed: Vec<usize>,
    added: Vec<Vec<Cell>>,
    count: usize,
}

impl Done {
    /// The units of the work limit of `apply` on `table`, with its undo entries in an open
    /// transaction, so that the statement can charge them before it changes the table. Each
    /// row that changes, comes or goes is one unit, with its keys out and in (`row_keys`), and so
    /// is each row that moves. A removed row with no `INTEGER PRIMARY KEY` moves each row
    /// after it (`shift`), and with one it can move one of the last rows (`fill`). The undo of
    /// the removed rows is the undo of a `DELETE`, which makes the places of each row again.
    /// It is a bound: no path of `apply` and of its undo does more.
    fn units(&self, table: &Table, transaction: &Transaction) -> u64 {
        let keys = row_keys(table);
        let changed = units(self.changed.len());
        let removed = units(self.removed.len());
        let added = units(self.added.len());
        let rows = table.rows.len();
        // The rows that move: after the first removed row with no primary key, and one of the
        // last rows for each removed row with one.
        let moved = match self.removed.first() {
            None => 0,
            Some(_) if table.primary_key.is_some() => removed,
            Some(first) => units(rows.saturating_sub(*first)),
        };
        let each = 1 + keys.saturating_mul(2);
        let apply = changed
            .saturating_add(moved)
            .saturating_add(added)
            .saturating_mul(each)
            .saturating_add(removed.saturating_mul(1 + keys));
        let mut undo = 0u64;
        if changed > 0 || moved > 0 {
            let update = changed.saturating_add(moved).saturating_mul(each);
            undo = undo.saturating_add(transaction.entry_units(update));
        }
        if removed > 0 {
            let unique = unique_indexes(table);
            let delete = removed
                .saturating_mul(1 + units(unique))
                .saturating_add(units(rows))
                .saturating_add(replaced(table, rows, table.indexes.len()));
            undo = undo.saturating_add(transaction.entry_units(delete));
        }
        if added > 0 {
            let insert = added.saturating_mul(1 + keys);
            undo = undo.saturating_add(transaction.entry_units(insert));
        }
        apply.saturating_add(undo)
    }

    /// Makes the changes in the table at the place `at` and gives the count of `changes()`.
    /// The keys of each changed or removed row leave first, so a new value can take the key
    /// of a row that goes. In an open transaction the entries are in this order: the removed
    /// rows, moved into the log, the old value of each changed row, moved into the log, and
    /// the number of rows before the new ones. `ROLLBACK` undoes them in reverse order, so a
    /// changed row gives back the key of a row that a `REPLACE` removed before that row comes
    /// back with the key. The places of the keys change only for the rows that move, so the
    /// work follows the rows of the statement, except for a removed row of a table with no
    /// `INTEGER PRIMARY KEY`: `shift`.
    fn apply(self, table: &mut Table, at: usize, transaction: &mut Transaction) -> usize {
        let Done {
            changed,
            removed,
            added,
            count,
            ..
        } = self;
        if removed.is_empty() {
            for (place, _) in &changed {
                drop_keys(table, *place);
            }
            put_changed(table, at, transaction, changed);
            append(table, at, transaction, added);
        } else if table.primary_key.is_some() {
            fill(table, at, transaction, changed, removed, added);
        } else {
            shift(table, at, transaction, changed, &removed, added);
        }
        count
    }
}

/// Gives each row at a place of `changed` its new value, with its keys, and records the old
/// values. The places go up, and the keys of the old values left before.
fn put_changed(
    table: &mut Table,
    at: usize,
    transaction: &mut Transaction,
    changed: Vec<(usize, Vec<Cell>)>,
) {
    let open = transaction.is_open();
    let mut old = Vec::new();
    for (place, row) in changed {
        let before = std::mem::replace(&mut table.rows[place], row);
        add_keys(table, place, true);
        if open {
            old.push((place, before));
        }
    }
    if !old.is_empty() {
        transaction.record(Undo::Update {
            table: at,
            changed: old,
        });
    }
}

/// Adds the new rows at the end of the table, with their keys, and records them.
fn append(table: &mut Table, at: usize, transaction: &mut Transaction, added: Vec<Vec<Cell>>) {
    if added.is_empty() {
        return;
    }
    transaction.record(Undo::Insert {
        table: at,
        rows: table.rows.len(),
    });
    let first = table.rows.len();
    table.rows.extend(added);
    for place in first..table.rows.len() {
        add_keys(table, place, true);
    }
}

/// The changes of a statement that removed rows of a table with an `INTEGER PRIMARY KEY`.
/// The engine reads such a table in the order of the key where the order counts
/// (`key_order` in the module `tables`), so the place of a row is not seen. A new row takes
/// the place of a removed row. Each removed row that no new row replaces leaves, and one of
/// the last rows of the table takes its place: the table loses its last rows. So only the
/// rows that the statement changes or adds, and one row for each such removed row, get new
/// places. The entries of the log: the last rows as they were, as a `DELETE` at the end of
/// the table, and the old value of each other place that changed, as an `UPDATE`.
fn fill(
    table: &mut Table,
    at: usize,
    transaction: &mut Transaction,
    changed: Vec<(usize, Vec<Cell>)>,
    removed: Vec<usize>,
    added: Vec<Vec<Cell>>,
) {
    let open = transaction.is_open();
    let mut changed: BTreeMap<usize, Vec<Cell>> = changed.into_iter().collect();
    let mut added = added.into_iter();
    // The removed rows that no new row replaces.
    let mut holes = Vec::new();
    for place in removed {
        match added.next() {
            Some(row) => {
                changed.insert(place, row);
            }
            None => holes.push(place),
        }
    }
    let added: Vec<Vec<Cell>> = added.collect();
    for place in changed.keys().chain(&holes) {
        drop_keys(table, *place);
    }
    if holes.is_empty() {
        put_changed(table, at, transaction, changed.into_iter().collect());
        append(table, at, transaction, added);
        return;
    }
    // Each new row took a place, so `added` is empty here. The last rows that are not holes
    // move to the holes before `end`.
    let end = table.rows.len() - holes.len();
    let gone: HashSet<usize> = holes.iter().copied().collect();
    let movers: Vec<usize> = (end..table.rows.len())
        .filter(|place| !gone.contains(place))
        .collect();
    for place in &movers {
        if !changed.contains_key(place) {
            drop_keys(table, *place);
        }
    }
    count_moved(movers.len());
    let mut last = table.rows.split_off(end);
    let targets = holes.iter().copied().filter(|place| *place < end);
    for (target, mover) in targets.zip(movers) {
        let row = match changed.remove(&mover) {
            Some(row) => row,
            None if open => last[mover - end].clone(),
            None => std::mem::take(&mut last[mover - end]),
        };
        changed.insert(target, row);
    }
    if open {
        transaction.record(Undo::Delete {
            table: at,
            removed: (end..).zip(last).collect(),
        });
    }
    put_changed(table, at, transaction, changed.into_iter().collect());
}

/// The changes of a statement that removed rows of a table with no `INTEGER PRIMARY KEY`. The
/// engine reads such a table in the order of its rows, so the removed rows leave and each row
/// after them moves up: the places of the keys change for the rows from the first removed row
/// to the end. `removed` is not empty, and its places go up.
fn shift(
    table: &mut Table,
    at: usize,
    transaction: &mut Transaction,
    changed: Vec<(usize, Vec<Cell>)>,
    removed: &[usize],
    added: Vec<Vec<Cell>>,
) {
    for (place, _) in &changed {
        drop_keys(table, *place);
    }
    for place in removed {
        drop_keys(table, *place);
    }
    let first = removed.first().copied().unwrap_or(table.rows.len());
    for place in first..table.rows.len() {
        table.unplace_row(place);
    }
    let goes: HashSet<usize> = removed.iter().copied().collect();
    let mut place = 0;
    let mut places = Vec::new();
    let gone: Vec<Vec<Cell>> = table
        .rows
        .extract_if(.., |_| {
            let leaves = goes.contains(&place);
            if leaves {
                places.push(place);
            }
            place += 1;
            leaves
        })
        .collect();
    if transaction.is_open() {
        transaction.record(Undo::Delete {
            table: at,
            removed: places.into_iter().zip(gone).collect(),
        });
    }
    // The place after the removed rows: no changed row is a removed row.
    let changed = changed
        .into_iter()
        .map(|(place, row)| (place - removed.partition_point(|gone| *gone < place), row))
        .collect();
    put_changed(table, at, transaction, changed);
    count_moved(table.rows.len().saturating_sub(first));
    for place in first..table.rows.len() {
        table.place_row(place);
    }
    append(table, at, transaction, added);
}

/// Removes the primary key value, the unique index keys and the places of the row at `place`
/// from the table.
fn drop_keys(table: &mut Table, place: usize) {
    table.unplace_row(place);
    let Table { rows, indexes, .. } = table;
    for index in indexes {
        index.remove_row(&rows[place]);
    }
}

/// Adds the unique index keys of the row at `place` to the table, and with `places` also its
/// primary key value and its places.
fn add_keys(table: &mut Table, place: usize, places: bool) {
    if places {
        table.place_row(place);
    }
    let Table { rows, indexes, .. } = table;
    for index in indexes {
        index.add_row(&rows[place]);
    }
}

/// The undo of `Undo::Update`: the old value of each row goes back to its place, with its
/// keys. The keys of the values of now leave first. `transaction::fits` checked the places.
pub(super) fn restore(table: &mut Table, changed: Vec<(usize, Vec<Cell>)>) {
    for (place, _) in &changed {
        drop_keys(table, *place);
    }
    for (place, row) in changed {
        table.rows[place] = row;
        add_keys(table, place, true);
    }
}

/// The end of a statement with the changes `done` of the draft of the table at `at`.
/// `failed` is the constraint error of the row that stopped it. With no error the changes go
/// in. With `FAIL` the changes of the rows before that row go in, and with each other rule
/// none. `OR ROLLBACK` then rolls back the open transaction: `Failed::rollback`.
/// The work of the changes is charged before they are made (`Done::units`), so a statement
/// that passes the work limit changes nothing, also with `FAIL`.
pub(super) fn end(
    tables: &mut [Table],
    at: usize,
    work: &Work,
    transaction: &mut Transaction,
    done: Done,
    failed: Option<Error>,
) -> Result<usize, Failed> {
    let rule = done.rule;
    if failed.is_none() || rule == Rule::Fail {
        work.charge(done.units(&tables[at], transaction))?;
    }
    match failed {
        None => Ok(done.apply(&mut tables[at], at, transaction)),
        Some(error) if rule == Rule::Fail => {
            let count = done.apply(&mut tables[at], at, transaction);
            Err(Failed::constraint(error, count, false))
        }
        Some(error) => Err(Failed::constraint(error, 0, rule == Rule::Rollback)),
    }
}

/// Adds the rows of an `INSERT` with the rule `rule` to the table at `at`, one at a time in
/// their order, as SQLite does. `next` gives each row with one value for each column. An
/// error of a value, also of a value that `store` does not store, is the error of the
/// statement with no change: SQLite stops a statement at such an error with each rule.
/// Each row is charged to the work limit before the draft checks it: `Draft::row_units`.
/// Measurements: `docs/sqlite-measurements.md`, section `mod conflict`.
pub(super) fn insert_rows(
    tables: &mut [Table],
    at: usize,
    rule: Rule,
    work: &Work,
    transaction: &mut Transaction,
    next: &mut dyn FnMut() -> Option<Result<Vec<Cell>, Error>>,
) -> Result<usize, Failed> {
    let mut draft = Draft::new(&tables[at], rule, work, &|_| true);
    let mut failed = None;
    while let Some(row) = next() {
        let row = stored(draft.table(), row?)?;
        work.charge(draft.row_units())?;
        if let Err(error) = draft.insert(row) {
            failed = Some(error);
            break;
        }
    }
    let done = draft.finish();
    end(tables, at, work, transaction, done, failed)
}

#[cfg(test)]
mod tests {
    use super::super::testing::check_database;
    use crate::Database;

    /// A new database with `t(a INTEGER PRIMARY KEY, b INTEGER)`, a unique index on `b` and
    /// the rows (1, 1), (2, 2), (3, 3).
    fn keyed() -> Database {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX tb ON t(b)", ""),
                ("INSERT INTO t VALUES (1, 1), (2, 2), (3, 3)", ""),
            ],
        );
        db
    }

    const PK: &str = "error: UNIQUE constraint failed: t.a";
    const INDEX: &str = "error: UNIQUE constraint failed: t.b";

    // The answers are the answers of SQLite 3.46.1: `docs/sqlite-measurements.md`, section
    // `mod conflict`.
    #[test]
    fn insert_follows_each_conflict_rule() {
        let mut db = keyed();
        check_database(
            &mut db,
            &[
                // ABORT, also with no OR: no row of the statement stays.
                ("INSERT INTO t VALUES (4, 4), (1, 5)", PK),
                ("INSERT OR ABORT INTO t VALUES (4, 4), (5, 1)", INDEX),
                ("SELECT a, b FROM t ORDER BY a", "1,1 | 2,2 | 3,3"),
                // FAIL: the rows before the row that failed stay.
                ("INSERT OR FAIL INTO t VALUES (4, 4), (1, 5), (6, 6)", PK),
                ("SELECT a, b FROM t ORDER BY a", "1,1 | 2,2 | 3,3 | 4,4"),
                ("SELECT changes()", "1"),
                // IGNORE: the rows that clash are skipped, also a clash with a row of the same
                // statement.
                (
                    "INSERT OR IGNORE INTO t VALUES (1, 9), (5, 5), (5, 6), (7, 5)",
                    "",
                ),
                ("SELECT changes()", "1"),
                (
                    "SELECT a, b FROM t ORDER BY a",
                    "1,1 | 2,2 | 3,3 | 4,4 | 5,5",
                ),
                // REPLACE: each row that a new row clashes with goes, also two rows for one
                // new row, and a new row of the same statement.
                ("INSERT OR REPLACE INTO t VALUES (1, 2), (8, 8), (9, 8)", ""),
                ("SELECT changes()", "3"),
                (
                    "SELECT a, b FROM t ORDER BY a",
                    "1,2 | 3,3 | 4,4 | 5,5 | 9,8",
                ),
                ("REPLACE INTO t VALUES (3, 30)", ""),
                (
                    "SELECT a, b FROM t ORDER BY a",
                    "1,2 | 3,30 | 4,4 | 5,5 | 9,8",
                ),
                // A row with a NULL in the index clashes with no row.
                ("INSERT OR FAIL INTO t VALUES (10, NULL), (11, NULL)", ""),
                ("SELECT count(*) FROM t", "7"),
            ],
        );
    }

    #[test]
    fn rollback_rule_ends_the_transaction_and_is_abort_outside_of_one() {
        let mut db = keyed();
        check_database(
            &mut db,
            &[
                ("BEGIN", ""),
                ("INSERT INTO t VALUES (4, 4)", ""),
                ("INSERT OR ROLLBACK INTO t VALUES (5, 5), (1, 6)", PK),
                ("SELECT a, b FROM t ORDER BY a", "1,1 | 2,2 | 3,3"),
                ("SELECT changes()", "0"),
                ("COMMIT", "error: cannot commit - no transaction is active"),
                ("INSERT OR ROLLBACK INTO t VALUES (6, 6), (1, 1)", PK),
                ("SELECT a, b FROM t ORDER BY a", "1,1 | 2,2 | 3,3"),
                ("UPDATE OR ROLLBACK t SET a = 2 WHERE a = 1", PK),
            ],
        );
        assert!(!db.in_transaction());
    }

    #[test]
    fn error_of_a_value_stops_the_statement_with_no_change_for_each_rule() {
        let mut db = keyed();
        let overflow = "abs(-9223372036854775807 - 1)";
        for rule in ["FAIL", "IGNORE", "REPLACE", "ROLLBACK"] {
            check_database(
                &mut db,
                &[(
                    &format!("INSERT OR {rule} INTO t VALUES (6, 6), (7, {overflow}), (1, 1)"),
                    "error: integer overflow",
                )],
            );
        }
        check_database(
            &mut db,
            &[("SELECT a, b FROM t ORDER BY a", "1,1 | 2,2 | 3,3")],
        );
        // The rows are computed one at a time: the clash of the second row stops the statement
        // before the third row is computed.
        check_database(
            &mut db,
            &[
                (
                    &format!("INSERT OR FAIL INTO t VALUES (4, 4), (1, 1), (5, {overflow})"),
                    PK,
                ),
                ("SELECT a, b FROM t ORDER BY a", "1,1 | 2,2 | 3,3 | 4,4"),
            ],
        );
    }

    #[test]
    fn rule_after_or_is_one_of_the_five() {
        let mut db = keyed();
        check_database(
            &mut db,
            &[
                (
                    "INSERT OR NOTHING INTO t VALUES (9, 9)",
                    "error: unsupported syntax at Word(\"NOTHING\")",
                ),
                (
                    "INSERT OR INTO t VALUES (9, 9)",
                    "error: unsupported syntax at Word(\"INTO\")",
                ),
                (
                    "REPLACE OR IGNORE INTO t VALUES (9, 9)",
                    "error: unsupported syntax at Word(\"OR\")",
                ),
                ("insert or ignore into t values (1, 1)", ""),
            ],
        );
    }

    /// The script of ticket #239: `t(a INTEGER PRIMARY KEY, b, c)` with a unique index on
    /// `(b, c)` and the rows -1, 1, 4 and 0, in that order.
    const TICKET_239: [(&str, &str); 6] = [
        (
            "CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER, c INTEGER)",
            "",
        ),
        ("CREATE UNIQUE INDEX ubc ON t(b, c)", ""),
        ("REPLACE INTO t VALUES(-1, 10, NULL)", ""),
        ("INSERT OR ROLLBACK INTO t VALUES(1, NULL, 3)", ""),
        ("INSERT OR REPLACE INTO t VALUES(4, 3, 2)", ""),
        ("REPLACE INTO t VALUES(0, 3, 3)", ""),
    ];

    const NOT_KNOWN_CLASH: &str = "error: an INSERT of the rows of a SELECT in an order that is \
                                   not known, where two rows can clash, is not supported";

    // Ticket #239. SQLite 3.46.1 reads `t` in the order of the key and adds the row 9 only.
    // The engine does not know whether SQLite reads `t` or its index, so it gives the error.
    // `docs/sqlite-measurements.md`, section `insert_order_known`.
    #[test]
    fn insert_or_fail_select_from_a_table_with_an_index_is_an_error() {
        let mut db = Database::new();
        check_database(&mut db, &TICKET_239);
        check_database(
            &mut db,
            &[
                (
                    "INSERT OR FAIL INTO t SELECT a + 10, b, c FROM t",
                    NOT_KNOWN_CLASH,
                ),
                (
                    "SELECT * FROM t ORDER BY a",
                    "-1,10,NULL | 0,3,3 | 1,NULL,3 | 4,3,2",
                ),
                // With no clash in any order, the order does not matter.
                ("INSERT OR FAIL INTO t SELECT a + 10, b, a FROM t", ""),
                ("SELECT count(*) FROM t", "8"),
                ("SELECT changes()", "4"),
            ],
        );
    }

    // The same rows in a table with no index: SQLite reads them in the order of the key, as
    // the engine does. The answers of SQLite 3.46.1: `docs/sqlite-measurements.md`, section
    // `insert_order_known`.
    #[test]
    fn insert_or_select_reads_a_table_in_the_order_of_its_key() {
        let mut db = Database::new();
        check_database(&mut db, &TICKET_239);
        check_database(
            &mut db,
            &[
                (
                    "CREATE TABLE s(a INTEGER PRIMARY KEY, b INTEGER, c INTEGER)",
                    "",
                ),
                (
                    "INSERT INTO s VALUES (-1, 10, NULL), (1, NULL, 3), (4, 3, 2), (0, 3, 3)",
                    "",
                ),
                (
                    "INSERT OR FAIL INTO t SELECT a + 10, b, c FROM s",
                    "error: UNIQUE constraint failed: t.b, t.c",
                ),
                ("SELECT changes()", "1"),
                (
                    "SELECT * FROM t ORDER BY a",
                    "-1,10,NULL | 0,3,3 | 1,NULL,3 | 4,3,2 | 9,10,NULL",
                ),
                ("INSERT OR IGNORE INTO t SELECT a + 20, b, 5 FROM s", ""),
                ("SELECT changes()", "3"),
                ("SELECT a FROM t WHERE a > 10 ORDER BY a", "19 | 20 | 21"),
                ("INSERT OR REPLACE INTO t SELECT a + 30, 7, 7 FROM s", ""),
                ("SELECT changes()", "4"),
                ("SELECT a FROM t WHERE b = 7", "34"),
                (
                    "INSERT OR REPLACE INTO t SELECT a + 30, 7, 7 FROM s ORDER BY a DESC",
                    "",
                ),
                ("SELECT a FROM t WHERE b = 7", "29"),
                (
                    "INSERT OR FAIL INTO t SELECT a + 40, b, c FROM s WHERE a > 0",
                    "error: UNIQUE constraint failed: t.b, t.c",
                ),
                ("SELECT changes()", "1"),
                ("SELECT a, b, c FROM t WHERE a > 40", "41,NULL,3"),
            ],
        );
    }

    // A table with no `INTEGER PRIMARY KEY` gets its rowids in the order of the rows. The
    // answers of SQLite 3.46.1: `docs/sqlite-measurements.md`, section `insert_order_known`.
    #[test]
    fn insert_select_into_a_table_with_no_key_takes_the_order_of_the_key() {
        let mut db = Database::new();
        check_database(&mut db, &TICKET_239);
        check_database(
            &mut db,
            &[
                ("CREATE TABLE s(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                (
                    "INSERT INTO s VALUES (-1, 10), (1, NULL), (4, 3), (0, 3)",
                    "",
                ),
                ("CREATE TABLE n(a INTEGER, b INTEGER)", ""),
                ("INSERT INTO n SELECT a, b FROM s", ""),
                ("SELECT a FROM n LIMIT 1", "-1"),
                ("SELECT a, b FROM n", "-1,10 | 0,3 | 1,NULL | 4,3"),
                ("INSERT INTO n SELECT a, b FROM t WHERE a < 2", ""),
                ("SELECT count(*) FROM n", "7"),
                // `ABORT` keeps each row or none, so it takes the rows in each order.
                (
                    "INSERT OR FAIL INTO t SELECT a + 10, b, c FROM t",
                    NOT_KNOWN_CLASH,
                ),
                (
                    "INSERT INTO t SELECT a + 10, b, c FROM t",
                    "error: UNIQUE constraint failed: t.b, t.c",
                ),
                ("SELECT changes()", "0"),
            ],
        );
    }

    // The rows of groups with an `ORDER BY` that is sure at each row go in in that order. The
    // answers of SQLite 3.46.1: `docs/sqlite-measurements.md`, section `insert_order_known`,
    // part "GROUP BY and ORDER BY".
    #[test]
    fn insert_or_select_of_groups_follows_a_sure_order_by() {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE s(a INTEGER PRIMARY KEY, g INTEGER)", ""),
                ("INSERT INTO s VALUES (1, 1), (2, 1), (3, 2), (4, 3)", ""),
                ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX ub ON t(b)", ""),
                (
                    "INSERT OR IGNORE INTO t SELECT g, count(*) FROM s GROUP BY g ORDER BY g DESC",
                    "",
                ),
                ("SELECT changes()", "2"),
                ("SELECT a, b FROM t ORDER BY a", "1,2 | 3,1"),
                ("DELETE FROM t", ""),
                (
                    "INSERT OR IGNORE INTO t SELECT g, count(*) FROM s GROUP BY g ORDER BY g",
                    "",
                ),
                ("SELECT changes()", "2"),
                ("SELECT a, b FROM t ORDER BY a", "1,2 | 2,1"),
                ("DELETE FROM t", ""),
                (
                    "INSERT OR REPLACE INTO t SELECT g, count(*) FROM s GROUP BY g ORDER BY g DESC",
                    "",
                ),
                ("SELECT changes()", "3"),
                ("SELECT a, b FROM t ORDER BY a", "1,2 | 2,1"),
                ("DELETE FROM t", ""),
                ("INSERT INTO t VALUES (9, 2)", ""),
                (
                    "INSERT OR FAIL INTO t SELECT g, count(*) FROM s GROUP BY g ORDER BY g DESC",
                    "error: UNIQUE constraint failed: t.b",
                ),
                ("SELECT changes()", "1"),
                ("SELECT a, b FROM t ORDER BY a", "3,1 | 9,2"),
                ("DELETE FROM t", ""),
                // The groups 2 and 3 tie in `count(*)`: the order is not sure.
                (
                    "INSERT OR IGNORE INTO t SELECT g, count(*) FROM s GROUP BY g ORDER BY count(*)",
                    NOT_KNOWN_CLASH,
                ),
                ("SELECT count(*) FROM t", "0"),
            ],
        );
    }

    /// The keys that drafts of this thread looked up, and the rows whose places were made
    /// again, while `sql` ran on `db`.
    fn work_of(db: &mut Database, sql: &[String]) -> (usize, usize) {
        let (lookups, moved) = super::work();
        for statement in sql {
            check_database(db, &[(statement.as_str(), "")]);
        }
        let (after_lookups, after_moved) = super::work();
        (after_lookups - lookups, after_moved - moved)
    }

    /// A database with `t(a INTEGER PRIMARY KEY, b INTEGER)`, a unique index on `b`, and the
    /// rows (k, k) for k from 1 to `rows`.
    fn upsert_table(rows: usize) -> Database {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX tb ON t(b)", ""),
            ],
        );
        for start in (1..=rows).step_by(1000) {
            let values: Vec<String> = (start..=rows.min(start + 999))
                .map(|k| format!("({k}, {k})"))
                .collect();
            let sql = format!("INSERT INTO t VALUES {}", values.join(", "));
            check_database(&mut db, &[(&sql, "")]);
        }
        db
    }

    /// 1,000 single-row upserts on the keys 1 to 10: `REPLACE` of a row that is there,
    /// `OR IGNORE` of a row that clashes in the key or in the index, and one `UPDATE OR
    /// IGNORE` in 50.
    fn upserts() -> Vec<String> {
        (0..1000)
            .map(|n| {
                let k = n % 10 + 1;
                match n % 5 {
                    0 => format!("INSERT OR REPLACE INTO t VALUES ({k}, {k})"),
                    1 => format!("REPLACE INTO t VALUES ({k}, {k})"),
                    2 => format!("INSERT OR IGNORE INTO t VALUES ({k}, {})", k + 1),
                    3 => format!("INSERT OR IGNORE INTO t VALUES ({}, {k})", 1_000_000 + n),
                    _ if n % 50 == 4 => format!("UPDATE OR IGNORE t SET b = b WHERE a = {k}"),
                    _ => format!("INSERT OR IGNORE INTO t VALUES ({k}, {k})"),
                }
            })
            .collect()
    }

    // Ticket #239: the conflict check reads only the keys that the statement changes or
    // adds. 1,000 single-row upserts look up the same number of keys on a table of 10 rows
    // and on a table of 100,000 rows, and make no place again.
    #[test]
    fn conflict_check_work_does_not_depend_on_the_rows_of_the_table() {
        let upserts = upserts();
        let mut small = upsert_table(10);
        let mut big = upsert_table(100_000);
        let (small_lookups, small_moved) = work_of(&mut small, &upserts);
        let (big_lookups, big_moved) = work_of(&mut big, &upserts);
        assert_eq!(small_lookups, big_lookups);
        assert!(big_lookups <= 10 * upserts.len(), "{big_lookups}");
        assert_eq!((small_moved, big_moved), (0, 0));
        // The rows are the rows of SQLite: each key from 1 to 10 has its own row.
        check_database(
            &mut big,
            &[
                ("SELECT count(*) FROM t", "100000"),
                (
                    "SELECT a, b FROM t WHERE a <= 3 ORDER BY a",
                    "1,1 | 2,2 | 3,3",
                ),
            ],
        );
    }

    /// 1,000 single-row upserts on the values 1 to 10 of `b`, each of which removes a row
    /// that is not the row of its key: a new key with the value of another row, a key that a
    /// row has with the value of another row, and a row whose key and value are new.
    fn removing_upserts() -> Vec<String> {
        (0..1000)
            .map(|n| {
                let k = n % 10 + 1;
                match n % 4 {
                    0 => format!("REPLACE INTO t VALUES ({}, {k})", 200_000 + n),
                    1 => format!("INSERT OR REPLACE INTO t VALUES ({k}, {k})"),
                    2 => format!("REPLACE INTO t VALUES ({k}, {})", k % 10 + 1),
                    _ => format!("INSERT OR REPLACE INTO t VALUES ({}, {k})", 300_000 + n),
                }
            })
            .collect()
    }

    // Review of ticket #239: a `REPLACE` that removes another row moves one row at most for
    // each removed row, and makes no place of the other rows again. Before the fix, each
    // such statement made the places of each row of the table again.
    #[test]
    fn upserts_that_remove_rows_move_no_row_of_the_rest_of_the_table() {
        let upserts = removing_upserts();
        let mut small = upsert_table(10);
        let mut big = upsert_table(100_000);
        let (small_lookups, small_moved) = work_of(&mut small, &upserts);
        let (big_lookups, big_moved) = work_of(&mut big, &upserts);
        assert_eq!(small_lookups, big_lookups);
        assert!(big_lookups <= 10 * upserts.len(), "{big_lookups}");
        assert!(small_moved <= upserts.len(), "{small_moved}");
        assert!(big_moved <= upserts.len(), "{big_moved}");
        // The two tables have the same rows with a value from 1 to 10, and the big one keeps
        // each other row.
        let rows = "SELECT a, b FROM t WHERE b <= 10 ORDER BY a";
        let want = match small.execute(rows) {
            Ok(rows) => super::super::testing::text(&rows),
            Err(error) => panic!("{error}"),
        };
        check_database(&mut big, &[(rows, &want)]);
        let count = match small.execute("SELECT count(*) FROM t") {
            Ok(rows) => super::super::testing::text(&rows),
            Err(error) => panic!("{error}"),
        };
        let count: usize = count.parse().unwrap_or(usize::MAX);
        check_database(
            &mut big,
            &[
                (
                    "SELECT count(*) FROM t",
                    &(count + 100_000 - 10).to_string(),
                ),
                ("SELECT count(*) FROM t WHERE b > 10", "99990"),
            ],
        );
        // Each key and each value is still found by its lookup.
        for k in 1..=10 {
            let sql = format!("INSERT OR IGNORE INTO t VALUES ({}, {k})", 500_000 + k);
            check_database(&mut big, &[(&sql, ""), ("SELECT changes()", "0")]);
        }
    }

    // Review of ticket #239: the rows, the counts and the rollback of SQLite 3.46.1 for upserts
    // that remove another row, on a table with an `INTEGER PRIMARY KEY` and on one with none.
    // `docs/sqlite-measurements.md`, section `mod conflict`, part "Upserts that remove rows".
    #[test]
    fn upserts_that_remove_rows_give_the_rows_of_sqlite() {
        let mut db = Database::new();
        let keyed = "1,5 | 2,6 | 3,4 | 20,2 | 21,20";
        let plain = "1,1 | 3,3 | 4,4 | 9,2";
        check_database(
            &mut db,
            &[
                ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX tb ON t(b)", ""),
                (
                    "INSERT INTO t VALUES (1, 1), (2, 2), (3, 3), (4, 4), (5, 5), (6, 6)",
                    "",
                ),
                ("REPLACE INTO t VALUES (20, 2)", ""),
                ("SELECT changes()", "1"),
                ("REPLACE INTO t VALUES (3, 4)", ""),
                ("SELECT changes()", "1"),
                ("UPDATE OR REPLACE t SET b = 5 WHERE a = 1", ""),
                ("SELECT changes()", "1"),
                ("INSERT OR REPLACE INTO t VALUES (2, 6), (21, 20)", ""),
                ("SELECT changes()", "2"),
                ("SELECT a, b FROM t ORDER BY a", keyed),
                ("BEGIN", ""),
                ("REPLACE INTO t VALUES (1, 4)", ""),
                ("REPLACE INTO t VALUES (30, 20)", ""),
                ("SELECT a, b FROM t ORDER BY a", "1,4 | 2,6 | 20,2 | 30,20"),
                ("ROLLBACK", ""),
                ("SELECT a, b FROM t ORDER BY a", keyed),
                ("SELECT a FROM t WHERE b = 5", "1"),
                ("INSERT OR IGNORE INTO t VALUES (99, 5)", ""),
                ("SELECT changes()", "0"),
                ("INSERT OR FAIL INTO t VALUES (1, 77)", PK),
                ("INSERT OR REPLACE INTO t VALUES (40, 4), (41, 6)", ""),
                ("SELECT changes()", "2"),
                (
                    "SELECT a, b FROM t ORDER BY a",
                    "1,5 | 20,2 | 21,20 | 40,4 | 41,6",
                ),
                ("CREATE TABLE u(x INTEGER, y INTEGER)", ""),
                ("CREATE UNIQUE INDEX uy ON u(y)", ""),
                ("INSERT INTO u VALUES (1, 1), (2, 2), (3, 3), (4, 4)", ""),
                ("REPLACE INTO u VALUES (9, 2)", ""),
                ("SELECT changes()", "1"),
                ("SELECT x, y FROM u ORDER BY x", plain),
                ("BEGIN", ""),
                ("REPLACE INTO u VALUES (8, 1)", ""),
                ("UPDATE OR REPLACE u SET y = 4 WHERE x = 3", ""),
                ("SELECT x, y FROM u ORDER BY x", "3,4 | 8,1 | 9,2"),
                ("ROLLBACK", ""),
                ("SELECT x, y FROM u ORDER BY x", plain),
                ("INSERT OR IGNORE INTO u VALUES (7, 3)", ""),
                ("SELECT changes()", "0"),
                ("UPDATE OR REPLACE u SET y = 9 WHERE x = 1", ""),
                ("SELECT x, y FROM u ORDER BY x", "1,9 | 3,3 | 4,4 | 9,2"),
            ],
        );
    }

    // Review of ticket #239: rows of the `SELECT` with the same value in each column clash
    // in no order that changes the rows that `IGNORE` and `REPLACE` keep. With `FAIL` the
    // order still counts. The answers of SQLite 3.46.1: `docs/sqlite-measurements.md`,
    // section `insert_order_known`, part "Rows with the same values".
    #[test]
    fn insert_or_select_of_identical_rows_follows_sqlite() {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                ("CREATE TABLE s(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("CREATE INDEX sb ON s(b)", ""),
                ("INSERT INTO s VALUES (1, 7), (2, 5), (3, 7), (4, 6)", ""),
                ("CREATE TABLE u(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX ub ON u(b)", ""),
                ("INSERT OR IGNORE INTO u SELECT 9, b FROM s WHERE b = 7", ""),
                ("SELECT changes()", "1"),
                ("SELECT a, b FROM u", "9,7"),
                (
                    "INSERT OR REPLACE INTO u SELECT 8, b FROM s WHERE b = 7",
                    "",
                ),
                ("SELECT changes()", "2"),
                ("SELECT a, b FROM u", "8,7"),
                ("INSERT OR IGNORE INTO u SELECT b, b FROM s", ""),
                ("SELECT changes()", "2"),
                ("SELECT a, b FROM u ORDER BY a", "5,5 | 6,6 | 8,7"),
                ("INSERT OR REPLACE INTO u SELECT b + 10, b FROM s", ""),
                ("SELECT changes()", "4"),
                ("SELECT a, b FROM u ORDER BY a", "15,5 | 16,6 | 17,7"),
                (
                    "INSERT OR FAIL INTO u SELECT b + 20, b + 20 FROM s",
                    NOT_KNOWN_CLASH,
                ),
                ("SELECT a, b FROM u ORDER BY a", "15,5 | 16,6 | 17,7"),
                // Two rows with the same key and another value still clash in an order that
                // counts.
                (
                    "INSERT OR IGNORE INTO u SELECT 30, a FROM s WHERE b = 7",
                    NOT_KNOWN_CLASH,
                ),
                ("CREATE TABLE w(a INTEGER, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX wb ON w(b)", ""),
                ("INSERT OR IGNORE INTO w SELECT 1, b FROM s", ""),
                ("SELECT changes()", "3"),
                ("SELECT a, b FROM w ORDER BY b", "1,5 | 1,6 | 1,7"),
                ("INSERT OR REPLACE INTO w SELECT 2, b FROM s", ""),
                ("SELECT changes()", "4"),
                ("SELECT a, b FROM w ORDER BY b", "2,5 | 2,6 | 2,7"),
            ],
        );
    }

    // Review of ticket #239: a probe of `INSERT OR ... SELECT` with `GROUP BY`, `HAVING`,
    // `DISTINCT`, `LIMIT` and an `ORDER BY` on a table with an index, so the order of the rows
    // of the table is not known. Each statement gives the rows and the count of SQLite 3.46.1,
    // or the error of an order that is not known with no change. `docs/sqlite-measurements.md`,
    // section `insert_order_known`, part "A probe of ORDER BY".
    #[test]
    fn insert_or_select_with_order_by_follows_sqlite_or_is_an_error() {
        let mut db = Database::new();
        check_database(
            &mut db,
            &[
                (
                    "CREATE TABLE s(a INTEGER PRIMARY KEY, g INTEGER, h INTEGER)",
                    "",
                ),
                ("CREATE INDEX sg ON s(g)", ""),
                (
                    "INSERT INTO s VALUES (1, 2, 30), (2, 1, 10), (3, 2, 20), (4, 3, 10), \
                     (5, 1, 40), (6, 4, 20), (7, 3, 50), (8, 2, 10)",
                    "",
                ),
                ("CREATE TABLE t(a INTEGER PRIMARY KEY, b INTEGER)", ""),
                ("CREATE UNIQUE INDEX ub ON t(b)", ""),
            ],
        );
        // The statement, the rows that SQLite has before it, the error of SQLite or "", the
        // count of `changes()` and the rows after it.
        let probe: [(&str, &str, &str, &str, &str); 15] = [
            (
                "INSERT OR IGNORE INTO t SELECT g, count(*) FROM s GROUP BY g ORDER BY g DESC",
                "",
                "",
                "3",
                "2,3 | 3,2 | 4,1",
            ),
            (
                "INSERT OR REPLACE INTO t SELECT g, sum(h) FROM s GROUP BY g ORDER BY sum(h), g",
                "",
                "",
                "4",
                "1,50 | 3,60 | 4,20",
            ),
            (
                "INSERT OR FAIL INTO t SELECT g + 10, max(h) FROM s GROUP BY g ORDER BY max(h)",
                "INSERT INTO t VALUES (100, 50)",
                "error: UNIQUE constraint failed: t.b",
                "3",
                "11,40 | 12,30 | 14,20 | 100,50",
            ),
            (
                "INSERT OR IGNORE INTO t SELECT a, h FROM s ORDER BY h, a",
                "",
                "",
                "5",
                "1,30 | 2,10 | 3,20 | 5,40 | 7,50",
            ),
            (
                "INSERT OR REPLACE INTO t SELECT a, h FROM s ORDER BY h DESC, a DESC",
                "",
                "",
                "8",
                "1,30 | 2,10 | 3,20 | 5,40 | 7,50",
            ),
            (
                "INSERT OR FAIL INTO t SELECT a + 50, h FROM s ORDER BY a DESC",
                "INSERT INTO t VALUES (100, 20)",
                "error: UNIQUE constraint failed: t.b",
                "2",
                "57,50 | 58,10 | 100,20",
            ),
            (
                "INSERT OR IGNORE INTO t SELECT 1, min(a) FROM s GROUP BY g \
                 HAVING count(*) > 1 ORDER BY 2 DESC",
                "",
                "",
                "1",
                "1,4",
            ),
            (
                "INSERT OR REPLACE INTO t SELECT DISTINCT h, g FROM s ORDER BY h, g",
                "",
                "",
                "8",
                "20,4 | 30,2 | 40,1 | 50,3",
            ),
            (
                "INSERT OR IGNORE INTO t SELECT g * 10, count(*) FROM s GROUP BY g \
                 ORDER BY count(*) DESC, g",
                "",
                "",
                "3",
                "10,2 | 20,3 | 40,1",
            ),
            (
                "INSERT OR IGNORE INTO t SELECT a, h FROM s ORDER BY h",
                "",
                "",
                "5",
                "1,30 | 2,10 | 3,20 | 5,40 | 7,50",
            ),
            (
                "INSERT OR IGNORE INTO t SELECT 1, h FROM s ORDER BY h DESC, a LIMIT 4",
                "",
                "",
                "1",
                "1,50",
            ),
            (
                "INSERT OR REPLACE INTO t SELECT g % 2, max(a) FROM s WHERE h > 10 GROUP BY g \
                 ORDER BY g",
                "",
                "",
                "4",
                "0,6 | 1,7",
            ),
            (
                "INSERT OR REPLACE INTO t SELECT 1, g FROM s GROUP BY g ORDER BY count(*)",
                "",
                "",
                "4",
                "1,2",
            ),
            (
                "INSERT OR FAIL INTO t SELECT h, a FROM s ORDER BY a % 3, a",
                "",
                "error: UNIQUE constraint failed: t.a",
                "1",
                "20,3",
            ),
            (
                "INSERT OR FAIL INTO t SELECT -g, count(*) FROM s GROUP BY g ORDER BY -g",
                "",
                "error: UNIQUE constraint failed: t.b",
                "3",
                "-4,1 | -3,2 | -2,3",
            ),
        ];
        let mut followed = 0;
        for (sql, before, error, count, rows) in probe {
            check_database(&mut db, &[("DELETE FROM t", "")]);
            if !before.is_empty() {
                check_database(&mut db, &[(before, "")]);
            }
            let start = match db.execute("SELECT a, b FROM t ORDER BY a") {
                Ok(rows) => super::super::testing::text(&rows),
                Err(error) => panic!("{error}"),
            };
            match db.execute(sql) {
                Err(got) if format!("error: {got}") == NOT_KNOWN_CLASH => {
                    check_database(&mut db, &[("SELECT a, b FROM t ORDER BY a", &start)]);
                }
                result => {
                    let got = match result {
                        Ok(_) => String::new(),
                        Err(got) => format!("error: {got}"),
                    };
                    assert_eq!(got, error, "{sql}");
                    check_database(
                        &mut db,
                        &[
                            ("SELECT changes()", count),
                            ("SELECT a, b FROM t ORDER BY a", rows),
                        ],
                    );
                    followed += 1;
                }
            }
        }
        // The two statements whose `ORDER BY` has equal terms are errors, and each other one
        // follows SQLite.
        assert_eq!(followed, 13);
    }
}
