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

use std::collections::{HashMap, HashSet};

use super::Parser;
use super::changes::Failed;
use super::tables::{Key, Table, key, stored, unique_failed};
use super::transaction::{Transaction, Undo};
use super::value::Cell;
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
}

impl<'t> Draft<'t> {
    /// A draft of `table` with no change. `touched` is true for each column that the
    /// statement can change: each column for an `INSERT`, and the assigned ones for an
    /// `UPDATE`. A constraint with no such column cannot fail, so it is not checked.
    /// The draft reads no row and no key of the table here.
    pub(super) fn new(table: &'t Table, rule: Rule, touched: &dyn Fn(usize) -> bool) -> Self {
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
        }
    }

    pub(super) fn table(&self) -> &'t Table {
        self.table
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
    fn resolve(&mut self, found: &[(usize, Place)], keep: Option<Place>) -> Result<bool, Error> {
        let Some((first, _)) = found.first() else {
            return Ok(true);
        };
        match self.rule {
            Rule::Ignore => Ok(false),
            Rule::Replace => {
                for (_, place) in found {
                    if Some(*place) == keep {
                        continue;
                    }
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
    /// SQLite has, and no row moves: the engine reads a table with an `INTEGER PRIMARY KEY` in
    /// the order of the key where the order counts (`key_order` in the module `tables`).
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
    /// Makes the changes in the table at the place `at` and gives the count of `changes()`.
    /// The keys of each changed or removed row leave first, so a new value can take the key
    /// of a row that goes. Then the removed rows leave, the changed rows get their new values
    /// at their places after that, and the new rows come at the end. In an open transaction the
    /// entries are in that order: the removed rows, moved into the log, the old value of each
    /// changed row, moved into the log, and the number of rows before the new ones. `ROLLBACK`
    /// undoes them in reverse order, so a changed row gives back the key of a row that a
    /// `REPLACE` removed before that row comes back with the key. With no removed row no row
    /// moves, and the places of the keys change for the changed and the new rows only.
    fn apply(self, table: &mut Table, at: usize, transaction: &mut Transaction) -> usize {
        let Done {
            changed,
            removed,
            added,
            count,
            ..
        } = self;
        for (place, _) in &changed {
            drop_keys(table, *place);
        }
        for place in &removed {
            drop_keys(table, *place);
        }
        let open = transaction.is_open();
        if !removed.is_empty() {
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
            if open {
                transaction.record(Undo::Delete {
                    table: at,
                    removed: places.into_iter().zip(gone).collect(),
                });
            }
        }
        let moved = !removed.is_empty();
        let mut old = Vec::new();
        for (place, row) in changed {
            // The place after the removed rows: no changed row is a removed row.
            let place = place - removed.partition_point(|gone| *gone < place);
            let before = std::mem::replace(&mut table.rows[place], row);
            add_keys(table, place, !moved);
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
        if !added.is_empty() {
            transaction.record(Undo::Insert {
                table: at,
                rows: table.rows.len(),
            });
            let first = table.rows.len();
            table.rows.extend(added);
            for place in first..table.rows.len() {
                add_keys(table, place, !moved);
            }
        }
        // The rows after a removed row moved, so the places are made again.
        if moved {
            table.replace_places();
        }
        count
    }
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
pub(super) fn end(
    tables: &mut [Table],
    at: usize,
    transaction: &mut Transaction,
    done: Done,
    failed: Option<Error>,
) -> Result<usize, Failed> {
    let rule = done.rule;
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
/// Measurements: `docs/sqlite-measurements.md`, section `mod conflict`.
pub(super) fn insert_rows(
    tables: &mut [Table],
    at: usize,
    rule: Rule,
    transaction: &mut Transaction,
    next: &mut dyn FnMut() -> Option<Result<Vec<Cell>, Error>>,
) -> Result<usize, Failed> {
    let mut draft = Draft::new(&tables[at], rule, &|_| true);
    let mut failed = None;
    while let Some(row) = next() {
        let row = stored(draft.table(), row?)?;
        if let Err(error) = draft.insert(row) {
            failed = Some(error);
            break;
        }
    }
    let done = draft.finish();
    end(tables, at, transaction, done, failed)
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
}
