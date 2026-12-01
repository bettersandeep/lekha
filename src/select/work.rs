//! The work limit of a database: one budget of units of work for all its statements.
//!
//! A unit is one row that a statement reads or writes, one operator, comparison, function
//! call or element of a list that the engine computes, one entry of the undo log, or one
//! key of a unique constraint. `README.md`, section "The limits", has the rule of each kind.
//! The count is a `Cell`, so each part of a statement can add to it through a shared
//! reference. Each part adds before it does the work, and a statement checks the count
//! before it changes a table, so a statement above the limit is an error that changes
//! nothing. This is a limit of the engine for the SQL of a stranger, not a limit of SQLite.

use std::cell::Cell;

use crate::Error;

/// The work limit of a database and the units of work of its statements so far.
#[derive(Default)]
pub struct Work {
    /// The highest number of units of work of the database. `None` is no limit.
    pub limit: Option<u64>,
    /// The units of work of each statement so far, also of each statement that was an
    /// error: that work was done. No statement and no `ROLLBACK` gives units back.
    done: Cell<u64>,
    /// `done` at the start of the statement that runs now, for the text of the error.
    before: Cell<u64>,
}

impl Work {
    /// Marks the start of a statement: the error text names the units of before it.
    pub(super) fn start(&self) {
        self.before.set(self.done.get());
    }

    /// Adds units with no check. The computation of an expression adds one unit for each
    /// operator: `Compute::tick`. The next `check` of the statement sees them.
    pub(super) fn add(&self, units: u64) {
        self.done.set(self.done.get().saturating_add(units));
    }

    /// The error of the work limit when the units so far are above it. The count never goes
    /// down, so each later check of the database is the error too.
    pub(super) fn check(&self) -> Result<(), Error> {
        match self.limit {
            Some(limit) if self.done.get() > limit => Err(Error(format!(
                "too much work: the statements before this one did {} units of work, and this \
                 one passes the work limit of {limit} units",
                self.before.get()
            ))),
            _ => Ok(()),
        }
    }

    /// Adds units for work that the statement is about to do, and checks them.
    pub(super) fn charge(&self, units: u64) -> Result<(), Error> {
        self.add(units);
        self.check()
    }

    /// The units of work so far. The tests read it.
    #[cfg(test)]
    pub(crate) fn done(&self) -> u64 {
        self.done.get()
    }
}

/// `count` times `each` as units, and the largest number of 64 bits when it does not fit.
pub(super) fn units(count: usize, each: usize) -> u64 {
    let count = u64::try_from(count).unwrap_or(u64::MAX);
    let each = u64::try_from(each).unwrap_or(u64::MAX);
    count.saturating_mul(each)
}
