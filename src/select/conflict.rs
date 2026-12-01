//! The conflict rules of https://www.sqlite.org/lang_conflict.html for `INSERT` and `UPDATE`:
//! `ROLLBACK`, `ABORT`, `FAIL`, `IGNORE` and `REPLACE`.
//!
//! The constraints of the engine are the `INTEGER PRIMARY KEY` and the unique indexes. A
//! statement changes a `Draft` of its table one row at a time, in the order of SQLite, and
//! each row is checked against the rows of the draft: the rows of the table with the changes
//! of the rows before it. The table changes only after the last row, or at the row that
//! failed with `FAIL`, so a statement that is an error changes nothing else.
//! `Done::apply` makes the change and records the undo entries of an open transaction.
//! Measurements: `docs/sqlite-measurements.md`, section `mod conflict`.

use std::collections::{HashMap, HashSet};

use super::changes::Failed;
use super::tables::{Key, Table, key, stored, unique_failed};
use super::transaction::{Transaction, Undo};
use super::value::Cell;
use super::work::units;
use super::{Parser, Work};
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

/// One unique constraint of the table, with the key of each row of the draft that has one.
struct Unique {
    columns: Vec<usize>,
    keys: HashMap<Vec<Key>, Place>,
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
    /// The draft reads the key of each row of the table for each constraint: that many units
    /// of `work`, counted before it reads them.
    pub(super) fn new(
        table: &'t Table,
        rule: Rule,
        touched: &dyn Fn(usize) -> bool,
        work: &Work,
    ) -> Result<Self, Error> {
        let mut constraints = Vec::new();
        let primary = table.primary_key.filter(|column| touched(*column));
        constraints.extend(primary.map(|column| vec![column]));
        for index in table.indexes.iter().rev() {
            if index.is_unique() && index.columns().iter().any(|column| touched(*column)) {
                constraints.push(index.columns().to_vec());
            }
        }
        work.charge(units(table.rows.len(), constraints.len()))?;
        let uniques = constraints
            .into_iter()
            .map(|columns| {
                let mut keys = HashMap::new();
                for (at, row) in table.rows.iter().enumerate() {
                    if let Some(entry) = entry(row, &columns) {
                        keys.insert(entry, Place::Old(at));
                    }
                }
                Unique { columns, keys }
            })
            .collect();
        Ok(Draft {
            table,
            rule,
            changed: HashMap::new(),
            added: Vec::new(),
            uniques,
            primary: primary.is_some(),
            count: 0,
        })
    }

    pub(super) fn table(&self) -> &'t Table {
        self.table
    }

    /// The units of work of the check of one row: one for each constraint of the draft. The
    /// caller counts them before `insert` or `update`, so the error of the work limit is never
    /// a constraint error of the row.
    pub(super) fn checks(&self) -> u64 {
        units(self.uniques.len(), 1)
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
        let unique = self.uniques.first().filter(|_| self.primary)?;
        unique.keys.get(&vec![Key::Integer(value)]).copied()
    }

    /// The constraints that `row` breaks and the rows that it clashes with, in the order of the
    /// checks. `own` is the place of the row itself, which is no clash.
    fn clashes(&self, row: &[Cell], own: Option<Place>) -> Vec<(usize, Place)> {
        let mut found = Vec::new();
        for (at, unique) in self.uniques.iter().enumerate() {
            if let Some(entry) = entry(row, &unique.columns)
                && let Some(place) = unique.keys.get(&entry)
                && Some(*place) != own
            {
                found.push((at, *place));
            }
        }
        found
    }

    /// Follows the rule for the clashes of `row`: true when the row goes in, and false when
    /// `IGNORE` skips it. `REPLACE` removes each row that it clashes with. Each other rule
    /// gives the error of the first constraint that it breaks.
    fn resolve(&mut self, row: &[Cell], own: Option<Place>) -> Result<bool, Error> {
        let found = self.clashes(row, own);
        let Some((first, _)) = found.first() else {
            return Ok(true);
        };
        match self.rule {
            Rule::Ignore => Ok(false),
            Rule::Replace => {
                for (_, place) in found {
                    self.unkey(place);
                    match place {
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

    /// Removes the keys of the row at `place` from each constraint.
    fn unkey(&mut self, place: Place) {
        let Some(row) = self.row(place) else {
            return;
        };
        let entries: Vec<Option<Vec<Key>>> = self
            .uniques
            .iter()
            .map(|unique| entry(row, &unique.columns))
            .collect();
        for (unique, entry) in self.uniques.iter_mut().zip(entries) {
            if let Some(entry) = entry
                && unique.keys.get(&entry) == Some(&place)
            {
                unique.keys.remove(&entry);
            }
        }
    }

    /// Adds the keys of `row` at `place` to each constraint.
    fn key(&mut self, row: &[Cell], place: Place) {
        for unique in &mut self.uniques {
            if let Some(entry) = entry(row, &unique.columns) {
                unique.keys.insert(entry, place);
            }
        }
    }

    /// Adds a new row, with the values that its columns store. True when it went in.
    pub(super) fn insert(&mut self, row: Vec<Cell>) -> Result<bool, Error> {
        if !self.resolve(&row, None)? {
            return Ok(false);
        }
        let place = Place::New(self.added.len());
        self.key(&row, place);
        self.added.push(Some(row));
        self.count += 1;
        Ok(true)
    }

    /// Gives the row at `place` the new value `row`. True when it changed.
    pub(super) fn update(&mut self, place: Place, row: Vec<Cell>) -> Result<bool, Error> {
        if !self.resolve(&row, Some(place))? {
            return Ok(false);
        }
        self.unkey(place);
        self.key(&row, place);
        match place {
            Place::Old(at) => {
                self.changed.insert(at, Some(row));
            }
            Place::New(at) => self.added[at] = Some(row),
        }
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
    /// The units of work of `apply` on `table`: one for each row that it writes (a changed row
    /// and a new row), one for each key that it removes or adds (each unique constraint of
    /// the table for each changed or removed row, and again for each changed or new row), and
    /// in an open transaction one for each row that moves into the undo log and one for the
    /// entry of the new rows.
    fn cost(&self, table: &Table, open: bool) -> u64 {
        let (changed, removed, added) = (self.changed.len(), self.removed.len(), self.added.len());
        let keys = table.unique_constraints();
        let mut cost = units(changed + added, 1)
            .saturating_add(units(changed + removed, keys))
            .saturating_add(units(changed + added, keys));
        if open {
            cost = cost
                .saturating_add(units(removed + changed, 1))
                .saturating_add(u64::from(added > 0));
        }
        cost
    }

    /// Makes the changes in the table at the place `at` and gives the count of `changes()`.
    /// The keys of each changed or removed row leave first, so a new value can take the key
    /// of a row that goes. Then the removed rows leave, the changed rows get their new values
    /// at their places after that, and the new rows come at the end. In an open transaction the
    /// entries are in that order: the removed rows, moved into the log, the old value of each
    /// changed row, moved into the log, and the number of rows before the new ones. `ROLLBACK`
    /// undoes them in reverse order, so a changed row gives back the key of a row that a
    /// `REPLACE` removed before that row comes back with the key.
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
        let mut old = Vec::new();
        for (place, row) in changed {
            // The place after the removed rows: no changed row is a removed row.
            let place = place - removed.partition_point(|gone| *gone < place);
            add_keys(table, &row);
            let before = std::mem::replace(&mut table.rows[place], row);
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
            for row in &added {
                add_keys(table, row);
            }
            table.rows.extend(added);
        }
        count
    }
}

/// Removes the primary key value and the unique index keys of the row at `place` from the
/// table.
fn drop_keys(table: &mut Table, place: usize) {
    let Table {
        rows,
        keys,
        indexes,
        primary_key,
        ..
    } = table;
    let row = &rows[place];
    if let Some(column) = primary_key
        && let Some(Cell::Int(value)) = row.get(*column)
    {
        keys.remove(value);
    }
    for index in indexes {
        index.remove_row(row);
    }
}

/// Adds the primary key value and the unique index keys of `row` to the table.
fn add_keys(table: &mut Table, row: &[Cell]) {
    if let Some(column) = table.primary_key
        && let Some(Cell::Int(value)) = row.get(column)
    {
        table.keys.insert(*value);
    }
    for index in &mut table.indexes {
        index.add_row(row);
    }
}

/// The undo of `Undo::Update`: the old value of each row goes back to its place, with its
/// keys. The keys of the values of now leave first. `transaction::fits` checked the places.
pub(super) fn restore(table: &mut Table, changed: Vec<(usize, Vec<Cell>)>) {
    for (place, _) in &changed {
        drop_keys(table, *place);
    }
    for (place, row) in changed {
        add_keys(table, &row);
        table.rows[place] = row;
    }
}

/// The end of a statement with the changes `done` of the draft of the table at `at`.
/// `failed` is the constraint error of the row that stopped it. With no error the changes go
/// in. With `FAIL` the changes of the rows before that row go in, and with each other rule
/// none. `OR ROLLBACK` then rolls back the open transaction: `Failed::rollback`.
/// Changes that go in count their units of work first (`Done::cost`): above the work limit
/// the statement is that error, and it changes nothing.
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
        work.charge(done.cost(&tables[at], transaction.is_open()))?;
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
/// Measurements: `docs/sqlite-measurements.md`, section `mod conflict`.
pub(super) fn insert_rows(
    tables: &mut [Table],
    at: usize,
    rule: Rule,
    work: &Work,
    transaction: &mut Transaction,
    next: &mut dyn FnMut() -> Option<Result<Vec<Cell>, Error>>,
) -> Result<usize, Failed> {
    let mut draft = Draft::new(&tables[at], rule, &|_| true, work)?;
    let mut failed = None;
    while let Some(row) = next() {
        let row = stored(draft.table(), row?)?;
        work.charge(draft.checks())?;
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
}
