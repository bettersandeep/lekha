//! Helpers of the unit tests of the modules of `select`.

use super::{Table, execute};
use crate::{Database, Value};

/// The result of a statement as text: the values of a row with `,` between them, the
/// rows with ` | ` between them, and `error: <text>` for an error. A real value has a
/// point or an exponent, and a text value has `'` around it, so the type shows.
pub(super) fn run(tables: &mut Vec<Table>, sql: &str) -> String {
    match execute(tables, sql) {
        Err(error) => format!("error: {error}"),
        Ok(rows) => text(&rows),
    }
}

/// The rows of a result as text, as `run` gives them.
pub(super) fn text(rows: &[Vec<Value>]) -> String {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|value| match value {
                    Value::Null => "NULL".to_string(),
                    Value::Integer(integer) => integer.to_string(),
                    Value::Real(real) => format!("{real:?}"),
                    Value::Text(text) => format!("'{text}'"),
                })
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Runs each statement on one new database and checks its result. Gives the database.
pub(super) fn check(cases: &[(&str, &str)]) -> Vec<Table> {
    let mut tables = Vec::new();
    check_on(&mut tables, cases);
    tables
}

/// Runs each statement on the database and checks its result.
pub(super) fn check_on(tables: &mut Vec<Table>, cases: &[(&str, &str)]) {
    for (sql, want) in cases {
        assert_eq!(run(tables, sql), *want, "{sql}");
    }
}

/// Runs each statement on a `Database`, which keeps the count of `changes()` and an open
/// transaction from one statement to the next, and checks its result as `run` gives it.
pub(super) fn check_database(db: &mut Database, cases: &[(&str, &str)]) {
    for (sql, want) in cases {
        let got = match db.execute(sql) {
            Err(error) => format!("error: {error}"),
            Ok(rows) => text(&rows),
        };
        assert_eq!(got, *want, "{sql}");
    }
}
