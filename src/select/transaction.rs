//! `BEGIN`, `COMMIT`, `END` and `ROLLBACK`: transactions on the tables in memory.
//!
//! The syntax and the rules are from https://www.sqlite.org/lang_transaction.html.
//! `BEGIN` keeps a copy of the tables, `COMMIT` drops the copy, and `ROLLBACK` puts the copy
//! back: the rows, the tables and the indexes of the `BEGIN`. A statement that is an error
//! changes nothing, inside a transaction too, and the transaction stays open.
//! The two limits of the database are not in the copy, so a `ROLLBACK` gives back no count.
//! `SAVEPOINT`, `RELEASE` and `ROLLBACK TO` are errors here.
//! Measurements: `docs/sqlite-measurements.md`, section `mod transaction`.

use super::Parser;
use super::tables::Table;
use crate::Error;
use crate::lexer::Token;

/// The open transaction of a database, when it has one.
#[derive(Default)]
pub struct Transaction {
    /// The tables at the `BEGIN` of the open transaction. `None` when no transaction is open.
    /// The copy has the rows and the keys, and shares each text with the tables.
    saved: Option<Vec<Table>>,
}

impl Transaction {
    /// True between a `BEGIN` and its `COMMIT`, `END` or `ROLLBACK`.
    pub fn is_open(&self) -> bool {
        self.saved.is_some()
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
        transaction.saved = Some(tables.clone());
        return Ok(());
    }
    let Some(saved) = transaction.saved.take() else {
        let what = if commit { "commit" } else { "rollback" };
        return Err(Error(format!("cannot {what} - no transaction is active")));
    };
    if !commit {
        *tables = saved;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
