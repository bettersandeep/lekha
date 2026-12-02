//! Tests of the order of the rows of a `SELECT` with no `ORDER BY`, ticket #209. Each expected
//! value is the answer of SQLite 3.46.1 for the same statement, file `.yt/lit.sql` of the
//! section `mod read` of `docs/sqlite-measurements.md`, except where a comment says that SQLite
//! gives a value and this engine an error.

use super::super::testing::{check, check_database};
use crate::Database;

const UNSURE: &str =
    "error: a LIMIT or an OFFSET between two rows with no sure order is not supported";

/// `t` of the measurements: an `INTEGER PRIMARY KEY` and an index on `v`, with the rows in an
/// order that is neither the key nor the index. `p` has the same rows and no index: SQLite reads
/// it in the order of the key, whatever the order of the inserts.
const TABLES: [(&str, &str); 5] = [
    ("CREATE TABLE t(id INTEGER PRIMARY KEY, v INTEGER)", ""),
    ("CREATE INDEX tv ON t(v)", ""),
    (
        "INSERT INTO t VALUES (86, 15), (2, 48), (56, 7), (4, 26), (54, 32), (7, NULL), \
         (31, 26), (-5, 2.5), (19, 48), (60, 7)",
        "",
    ),
    ("CREATE TABLE p(id INTEGER PRIMARY KEY, v INTEGER)", ""),
    (
        "INSERT INTO p VALUES (2, 48), (19, 48), (54, 32), (4, 26), (31, 26), (86, 15), \
         (56, 7), (60, 7), (-5, 2.5), (7, NULL)",
        "",
    ),
];

/// The rows of `t` in the order of the key.
const KEY: &str = "-5,2.5 | 2,48 | 4,26 | 7,NULL | 19,48 | 31,26 | 54,32 | 56,7 | 60,7 | 86,15";

/// Checks each statement against its result, on the tables of `TABLES`.
fn on_tables(cases: &[(&str, &str)]) {
    let mut all = TABLES.to_vec();
    all.extend_from_slice(cases);
    check(&all);
}

// With no `WHERE`, SQLite scans the table: `SCAN t`. The order of the key, with and without a
// `LIMIT`, on a table with an index and on one with none.
#[test]
fn no_where_gives_the_order_of_the_key() {
    on_tables(&[
        ("SELECT * FROM t", KEY),
        ("SELECT * FROM p", KEY),
        (
            "SELECT v FROM t",
            "2.5 | 48 | 26 | NULL | 48 | 26 | 32 | 7 | 7 | 15",
        ),
        ("SELECT id FROM t LIMIT 3", "-5 | 2 | 4"),
        ("SELECT id, v FROM t LIMIT 2 OFFSET 4", "19,48 | 31,26"),
        ("SELECT * FROM t LIMIT -1 OFFSET 7", "56,7 | 60,7 | 86,15"),
        ("SELECT id FROM p LIMIT 3 OFFSET 2", "4 | 7 | 19"),
    ]);
}

// A `WHERE` on the key: `SEARCH t USING INTEGER PRIMARY KEY`. On `p` each `WHERE` gives it.
#[test]
fn where_on_the_key_gives_the_order_of_the_key() {
    on_tables(&[
        (
            "SELECT * FROM t WHERE id > 10",
            "19,48 | 31,26 | 54,32 | 56,7 | 60,7 | 86,15",
        ),
        (
            "SELECT * FROM t WHERE id < 10",
            "-5,2.5 | 2,48 | 4,26 | 7,NULL",
        ),
        (
            "SELECT id FROM t WHERE id BETWEEN 3 AND 60",
            "4 | 7 | 19 | 31 | 54 | 56 | 60",
        ),
        (
            "SELECT * FROM t WHERE id IN (60, 2, 86, -5)",
            "-5,2.5 | 2,48 | 60,7 | 86,15",
        ),
        ("SELECT * FROM t WHERE 50 < id LIMIT 2", "54,32 | 56,7"),
        (
            "SELECT * FROM t WHERE id >= 4 LIMIT 3 OFFSET 1",
            "7,NULL | 19,48 | 31,26",
        ),
        (
            "SELECT * FROM p WHERE v > 20",
            "2,48 | 4,26 | 19,48 | 31,26 | 54,32",
        ),
    ]);
}

// A range or an `IN` list on the column of the index: `SEARCH t USING COVERING INDEX tv`. The
// order of the index, NULL first and the key for equal values. The example of the ticket is
// the second statement.
#[test]
fn where_on_the_column_of_the_index_gives_the_order_of_the_index() {
    on_tables(&[
        (
            "SELECT * FROM t WHERE v > 23",
            "4,26 | 31,26 | 54,32 | 2,48 | 19,48",
        ),
        (
            "SELECT id, v FROM t WHERE v > 23 LIMIT 3",
            "4,26 | 31,26 | 54,32",
        ),
        (
            "SELECT * FROM t WHERE v < 20",
            "-5,2.5 | 56,7 | 60,7 | 86,15",
        ),
        (
            "SELECT * FROM t WHERE v BETWEEN 7 AND 32",
            "56,7 | 60,7 | 86,15 | 4,26 | 31,26 | 54,32",
        ),
        (
            "SELECT * FROM t WHERE v >= 7 AND v <= 26",
            "56,7 | 60,7 | 86,15 | 4,26 | 31,26",
        ),
        (
            "SELECT * FROM t WHERE v IN (48, 7, 26)",
            "56,7 | 60,7 | 4,26 | 31,26 | 2,48 | 19,48",
        ),
        (
            "SELECT * FROM t WHERE v IS NOT NULL",
            "-5,2.5 | 56,7 | 60,7 | 86,15 | 4,26 | 31,26 | 54,32 | 2,48 | 19,48",
        ),
        ("SELECT id FROM t WHERE 20 < v", "4 | 31 | 54 | 2 | 19"),
        (
            "SELECT * FROM t WHERE v > -1 LIMIT 3 OFFSET 2",
            "60,7 | 86,15 | 4,26",
        ),
        ("SELECT v FROM t WHERE v <= 26 LIMIT 4", "2.5 | 7 | 7 | 15"),
    ]);
}

// An `=` or `IS NULL` on the column of the index: one value of the index, in the order of the
// key.
#[test]
fn equal_on_the_column_of_the_index_gives_the_order_of_the_key() {
    on_tables(&[
        ("SELECT * FROM t WHERE v = 26", "4,26 | 31,26"),
        ("SELECT * FROM t WHERE v = 48", "2,48 | 19,48"),
        ("SELECT * FROM t WHERE v IS NULL", "7,NULL"),
        ("SELECT * FROM t WHERE v = 7 LIMIT 1", "56,7"),
        ("SELECT * FROM t WHERE v = 26 LIMIT 1 OFFSET 1", "31,26"),
        ("SELECT * FROM t WHERE v = 26 AND id > 0", "4,26 | 31,26"),
        (
            "SELECT * FROM t WHERE v = 48 AND id IN (19, 2, 4)",
            "2,48 | 19,48",
        ),
    ]);
}

// Terms on the key and on the column of the index: `rule` picks the side of SQLite.
#[test]
fn terms_on_both_columns_give_the_order_of_the_plan_of_sqlite() {
    on_tables(&[
        // `SEARCH t USING INTEGER PRIMARY KEY (rowid>?)`.
        (
            "SELECT * FROM t WHERE v > 10 AND id > 3",
            "4,26 | 19,48 | 31,26 | 54,32 | 86,15",
        ),
        (
            "SELECT id FROM t WHERE v > 10 AND id > 3 LIMIT 2 OFFSET 1",
            "19 | 31",
        ),
        (
            "SELECT * FROM t WHERE v > 10 AND id BETWEEN 0 AND 60",
            "2,48 | 4,26 | 19,48 | 31,26 | 54,32",
        ),
        (
            "SELECT * FROM t WHERE v > 10 AND id IN (86, 2, 31, 19)",
            "2,48 | 19,48 | 31,26 | 86,15",
        ),
        (
            "SELECT * FROM t WHERE v IN (48, 26, 7) AND id IN (31, 2, 19)",
            "2,48 | 19,48 | 31,26",
        ),
        (
            "SELECT * FROM t WHERE v BETWEEN 7 AND 48 AND id BETWEEN 0 AND 60",
            "2,48 | 4,26 | 19,48 | 31,26 | 54,32 | 56,7 | 60,7",
        ),
        (
            "SELECT * FROM t WHERE v < 30 AND id < 60",
            "-5,2.5 | 4,26 | 31,26 | 56,7",
        ),
        (
            "SELECT * FROM t WHERE v IS NOT NULL AND id > 3",
            "4,26 | 19,48 | 31,26 | 54,32 | 56,7 | 60,7 | 86,15",
        ),
        // `SEARCH t USING COVERING INDEX tv`: the index has two ends, or an `IN` list.
        (
            "SELECT * FROM t WHERE v BETWEEN 7 AND 48 AND id > 3",
            "56,7 | 60,7 | 86,15 | 4,26 | 31,26 | 54,32 | 19,48",
        ),
        (
            "SELECT id FROM t WHERE v BETWEEN 7 AND 48 AND id > 3 LIMIT 2 OFFSET 1",
            "60 | 86",
        ),
        (
            "SELECT * FROM t WHERE v IN (48, 7, 26) AND id > 3",
            "56,7 | 60,7 | 4,26 | 31,26 | 19,48",
        ),
        (
            "SELECT * FROM t WHERE v IN (48, 26, 7) AND id BETWEEN 0 AND 60",
            "56,7 | 60,7 | 4,26 | 31,26 | 2,48 | 19,48",
        ),
        (
            "SELECT * FROM t WHERE v BETWEEN 7 AND 48 AND id < 60",
            "56,7 | 4,26 | 31,26 | 54,32 | 2,48 | 19,48",
        ),
    ]);
}

// The forms that no rule has. SQLite gives the rows, and here a `LIMIT` that cuts between two
// rows is an error, as before the ticket: two ends of one side, a term that SQLite cannot use
// with the index, an `OR`, a `DISTINCT`, a `GROUP BY`, a longer `IN` list on the key, and an
// index with `DESC`, a `UNIQUE` index or a third column.
#[test]
fn forms_with_no_rule_stay_an_error_at_a_cut() {
    on_tables(&[
        // SQLite: `4, 31`, the order of the index.
        ("SELECT id FROM t WHERE v > 10 AND v > 20 LIMIT 2", UNSURE),
        // SQLite: `-5, 2`, the order of the key.
        ("SELECT id FROM t WHERE v <> 26 LIMIT 2", UNSURE),
        ("SELECT id FROM t WHERE v + 0 > 10 LIMIT 2", UNSURE),
        // SQLite: `86, 4`, a `MULTI-INDEX OR`.
        ("SELECT id FROM t WHERE v > 10 OR id = 7 LIMIT 2", UNSURE),
        // `SEARCH t USING COVERING INDEX tv (v=? AND rowid=?)`, which gives no row here.
        (
            "SELECT id FROM t WHERE v IN (2, 4) AND id IN (1, 2, 3, 4, 5) LIMIT 1",
            "",
        ),
        (
            "SELECT id FROM t WHERE v IN (7, 26) AND id IN (4, 31, 56) LIMIT 1",
            UNSURE,
        ),
        ("CREATE TABLE d(id INTEGER PRIMARY KEY, v INTEGER)", ""),
        ("CREATE INDEX dv ON d(v DESC)", ""),
        (
            "INSERT INTO d VALUES (4, 26), (2, 48), (19, 48), (86, 15)",
            "",
        ),
        // SQLite: `2, 19`, the order `v DESC`.
        ("SELECT id FROM d WHERE v > 10 LIMIT 2", UNSURE),
        // The mark stays after the index is gone.
        ("DROP INDEX dv", ""),
        ("CREATE INDEX dv ON d(v)", ""),
        ("SELECT id FROM d WHERE v > 10 LIMIT 2", UNSURE),
        ("CREATE TABLE q(id INTEGER PRIMARY KEY, v INTEGER)", ""),
        ("CREATE UNIQUE INDEX qv ON q(v)", ""),
        (
            "INSERT INTO q VALUES (5, 30), (3, 10), (9, 20), (1, NULL)",
            "",
        ),
        // SQLite: `3, 9`.
        ("SELECT id FROM q WHERE v > 5 LIMIT 2", UNSURE),
        (
            "CREATE TABLE w(id INTEGER PRIMARY KEY, v INTEGER, x INTEGER)",
            "",
        ),
        ("CREATE INDEX wv ON w(v)", ""),
        (
            "INSERT INTO w VALUES (86, 15, 2), (4, 26, 1), (31, 26, 1)",
            "",
        ),
        // SQLite: `86, 4`, `SCAN w USING COVERING INDEX wv`.
        ("SELECT id FROM w LIMIT 2", UNSURE),
    ]);
}

// Ticket #209, review round 1: a `ROLLBACK` gives back the `descending` mark of the `BEGIN`.
// The index with `DESC` is gone after the `ROLLBACK`, so a later index on the column gives the
// order of the index again. SQLite 3.46.1, file `.yt/rb.sql` of the section `mod read`.
#[test]
fn rollback_of_an_index_with_desc_clears_its_mark() {
    let mut db = Database::new();
    check_database(
        &mut db,
        &[
            ("CREATE TABLE t(id INTEGER PRIMARY KEY, v INTEGER)", ""),
            (
                "INSERT INTO t VALUES (86, 15), (2, 48), (56, 7), (4, 26), (54, 32), (7, NULL), \
                 (31, 26), (-5, 2.5), (19, 48), (60, 7)",
                "",
            ),
            ("BEGIN", ""),
            ("CREATE INDEX td ON t(v DESC)", ""),
            // SQLite: `2, 19`, the order `v DESC`.
            ("SELECT id FROM t WHERE v > 10 LIMIT 2", UNSURE),
            ("ROLLBACK", ""),
            ("CREATE INDEX tv ON t(v)", ""),
            ("SELECT id FROM t WHERE v > 10", "86 | 4 | 31 | 54 | 2 | 19"),
            (
                "SELECT id, v FROM t WHERE v > 23 LIMIT 3",
                "4,26 | 31,26 | 54,32",
            ),
        ],
    );
    // A `COMMIT` keeps the mark: the index with `DESC` stays.
    check_database(
        &mut db,
        &[
            ("DROP INDEX tv", ""),
            ("BEGIN", ""),
            ("CREATE INDEX td ON t(v DESC)", ""),
            ("COMMIT", ""),
            ("SELECT id FROM t WHERE v > 10 LIMIT 2", UNSURE),
        ],
    );
}
