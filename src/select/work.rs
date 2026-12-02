//! The work limit of a database: one count of work units for all the statements of a database.
//!
//! This is a limit of the engine for a caller that runs the SQL of a stranger, not a limit of
//! SQLite. `README.md`, section "The limits", has the rule of each kind of unit. A statement
//! charges the work of a change before it makes the change, so a statement that passes the
//! limit changes nothing. An undo entry is charged when it is written, with the work of its
//! apply, so a `ROLLBACK` charges nothing and never fails on the limit. The count never goes
//! back: the work of a statement that is an error stays counted.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::tables::Table;
use crate::Error;

/// The work limit of a database and its count. Only a call that holds the database mutably
/// reaches it, so the loads and the stores never race. The atomics keep `Database` `Sync`.
#[derive(Default)]
pub struct Work {
    /// The highest number of units, or `None` for no limit.
    limit: Option<u64>,
    /// The units of each statement of the database so far. It can be above the limit after the
    /// statement that passed it, and it stops at the largest number of 64 bits.
    used: AtomicU64,
    /// True after a unit above the limit in the statement that runs now: `begin` sets it back.
    failed: AtomicBool,
}

impl Work {
    /// Sets the limit, or no limit with `None`.
    pub(crate) fn set_limit(&mut self, limit: Option<u64>) {
        self.limit = limit;
    }

    /// The limit, or `None` for no limit.
    pub(crate) fn limit(&self) -> Option<u64> {
        self.limit
    }

    /// The units of the database so far.
    #[cfg(test)]
    pub(crate) fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }

    /// The start of a statement: no unit of it is above the limit yet.
    pub(super) fn begin(&self) {
        self.failed.store(false, Ordering::Relaxed);
    }

    /// Counts `units` units. A unit above the limit marks the statement: `check` and
    /// `charge` are then its error, and `run` in the parent module makes it the error of the
    /// statement. The caller can go on to the end of the value that it computes.
    /// A sum that does not fit 64 bits is above each limit, also above the largest one.
    pub(super) fn add(&self, units: u64) {
        if units == 0 {
            return;
        }
        match self.used.load(Ordering::Relaxed).checked_add(units) {
            Some(used) => {
                self.used.store(used, Ordering::Relaxed);
                if self.limit.is_some_and(|limit| used > limit) {
                    self.failed.store(true, Ordering::Relaxed);
                }
            }
            None => self.beyond(),
        }
    }

    /// Counts a number of units that does not fit 64 bits: it is above each limit, also above
    /// the largest one. With no limit, the count stops at the largest number of 64 bits.
    pub(super) fn beyond(&self) {
        self.used.store(u64::MAX, Ordering::Relaxed);
        if self.limit.is_some() {
            self.failed.store(true, Ordering::Relaxed);
        }
    }

    /// Counts `units` units, and gives the error of the limit when the statement passed it.
    pub(super) fn charge(&self, units: u64) -> Result<(), Error> {
        self.add(units);
        self.check()
    }

    /// The error of the limit when the statement that runs now passed it.
    pub(super) fn check(&self) -> Result<(), Error> {
        if self.failed() {
            Err(self.error())
        } else {
            Ok(())
        }
    }

    /// True when the statement that runs now passed the limit.
    pub(super) fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    /// The error of a statement that passed the limit. It names the limit.
    pub(super) fn error(&self) -> Error {
        let limit = self.limit.unwrap_or(u64::MAX);
        Error(format!(
            "too much work: the statements of this database need more than the work limit of \
             {limit} units"
        ))
    }
}

/// A number of rows or keys as units.
pub(super) fn units(count: usize) -> u64 {
    u64::try_from(count).unwrap_or(u64::MAX)
}

/// The keys of one row of `table` in its key maps: the primary key value in `Table::keys`, for
/// each unique index the key in `Table::places` and in the index, and for each other index its
/// place in `Table::firsts`. A change that adds or removes a row with each of its keys writes or
/// removes this many keys.
// ponytail: the place of a unique index in `firsts` is not counted: that index already counts
// two keys for each row, so the count stays within a small factor of the work.
pub(super) fn row_keys(table: &Table) -> u64 {
    let unique = unique_indexes(table);
    let others = table.indexes.len() - unique;
    u64::from(table.primary_key.is_some()) + units(unique).saturating_mul(2) + units(others)
}

/// The work of `Table::replace_places` on a table of `rows` rows: each row is read, and its
/// primary key value, its places in the unique indexes and its places in `Table::firsts` for
/// the other indexes are written again. `indexes` is the number of indexes of the table at that
/// time.
pub(super) fn replaced(table: &Table, rows: usize, indexes: usize) -> u64 {
    let keys = u64::from(table.primary_key.is_some()) + units(indexes);
    units(rows).saturating_mul(1 + keys)
}

/// The number of unique indexes of `table`.
pub(super) fn unique_indexes(table: &Table) -> usize {
    table
        .indexes
        .iter()
        .filter(|index| index.is_unique())
        .count()
}
