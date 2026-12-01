//! The limits of the public server of `server/` and of the page of `site/`, which run the SQL
//! of strangers. Both take each of their limits from here, so they cannot differ.
//! `README.md`, section "The limits", has the rule of each limit, and the section "The page
//! and the server" has the numbers and the measurement of `WORK`.

use crate::{Database, Limits};

/// The longest script of one request of the server and of one run of the page, in bytes of
/// UTF-8.
pub const MAX_SCRIPT_BYTES: usize = 2000;

/// The units of work of one script: `Database::set_work_limit`. The number comes from the
/// measurement of ticket #218, of the slowest scripts of `MAX_SCRIPT_BYTES` of the kinds that
/// the ticket names: with it, each one took less than 200 ms in a release build, the slowest
/// 134 ms. With 1,000,000, an `INSERT ... SELECT` into a table with 30 unique indexes took
/// 202 ms. `README.md`, section "The page and the server", has the scripts and their times.
pub const WORK: u64 = 500_000;

/// The limits of the database of one request of the server and of one run of the page.
pub const LIMITS: Limits = Limits {
    row_combinations: Some(100_000),
    result_rows: Some(1000),
    work: Some(WORK),
};

/// A new database with `LIMITS`: the database of one request or one run.
pub fn database() -> Database {
    let mut database = Database::new();
    if let Some(limit) = LIMITS.row_combinations {
        database.set_row_combination_limit(limit);
    }
    if let Some(limit) = LIMITS.result_rows {
        database.set_result_row_limit(limit);
    }
    if let Some(limit) = LIMITS.work {
        database.set_work_limit(limit);
    }
    database
}

/// The scripts of the measurement of `WORK`, and the timer.
#[cfg(test)]
mod measure {
    use crate::{Database, public};
    include!("public/measure.rs");
}

#[cfg(test)]
mod tests;
