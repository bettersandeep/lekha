//! Tests of the order of the rows with no `ORDER BY`, ticket #209. Each expected value is the
//! answer of SQLite 3.46.1 for the same statement, file `.yt/cases.sql` of the section
//! `mod scan` of `docs/sqlite-measurements.md`, except where a comment says that SQLite gives
//! a value and this engine an error.

use super::super::execute;
use super::super::testing::{check, check_database};
use crate::{Database, Value};

const UNSURE: &str =
    "error: a LIMIT or an OFFSET between two rows with no sure order is not supported";

/// The rows of the ticket, and a row with NULL, in an order that is not the order of the key.
const ROWS: &str = "VALUES (86, 15), (2, 48), (56, 7), (4, 26), (54, 32), (9, NULL)";

/// The rows of `ROWS` in the order of the key.
const KEY_ORDER: &str = "2,48 | 4,26 | 9,NULL | 54,32 | 56,7 | 86,15";

#[test]
fn table_with_a_key_and_no_index_gives_the_order_of_the_key_with_no_limit_too() {
    let insert = format!("INSERT INTO q {ROWS}");
    check(&[
        ("CREATE TABLE q(id INTEGER PRIMARY KEY, v INTEGER)", ""),
        (&insert, ""),
        ("SELECT id, v FROM q", KEY_ORDER),
        ("SELECT * FROM q", KEY_ORDER),
        ("SELECT id, v FROM q WHERE v > 23", "2,48 | 4,26 | 54,32"),
        (
            "SELECT id, v FROM q WHERE id > 3 LIMIT 2 OFFSET 1",
            "9,NULL | 54,32",
        ),
        (
            "SELECT (SELECT id FROM q LIMIT 1), (SELECT v FROM q WHERE id > 50 LIMIT 1)",
            "2,32",
        ),
        // SQLite gives `2,32` with no `LIMIT` too. A subquery of more than one row with no
        // `LIMIT` stays the error of the section `first`.
        (
            "SELECT (SELECT id FROM q), (SELECT v FROM q WHERE id > 50)",
            "error: a subquery with more than one row is not supported",
        ),
    ]);
}

#[test]
fn index_on_one_column_gives_the_order_of_the_key_with_no_term_of_the_index() {
    let insert = format!("INSERT INTO t {ROWS}");
    check(&[
        ("CREATE TABLE t(id INTEGER PRIMARY KEY, v INTEGER)", ""),
        (&insert, ""),
        ("CREATE INDEX tv ON t(v)", ""),
        // `SCAN t`.
        ("SELECT id, v FROM t", KEY_ORDER),
        ("SELECT * FROM t LIMIT 2 OFFSET 1", "4,26 | 9,NULL"),
        // `SEARCH t USING INTEGER PRIMARY KEY (rowid>?)`.
        (
            "SELECT id, v FROM t WHERE id > 3",
            "4,26 | 9,NULL | 54,32 | 56,7 | 86,15",
        ),
        (
            "SELECT id, v FROM t WHERE id BETWEEN 3 AND 60 LIMIT 2",
            "4,26 | 9,NULL",
        ),
        // `SCAN t`: these terms use no index.
        (
            "SELECT id, v FROM t WHERE v + 0 > 23 LIMIT 2",
            "2,48 | 4,26",
        ),
        ("SELECT id, v FROM t WHERE v <> 26 LIMIT 2", "2,48 | 54,32"),
        // One value of the column: the order of the index is the order of the key.
        ("SELECT id, v FROM t WHERE v = 26 AND id > 3", "4,26"),
    ]);
}

#[test]
fn index_on_one_column_gives_its_order_with_a_term_of_its_column() {
    let insert = format!("INSERT INTO t {ROWS}");
    check(&[
        ("CREATE TABLE t(id INTEGER PRIMARY KEY, v INTEGER)", ""),
        (&insert, ""),
        ("CREATE INDEX tv ON t(v)", ""),
        // `SEARCH t USING COVERING INDEX tv (v>?)`: the example of the ticket.
        (
            "SELECT id, v FROM t WHERE v > 23 LIMIT 3",
            "4,26 | 54,32 | 2,48",
        ),
        ("SELECT id, v FROM t WHERE v > 23", "4,26 | 54,32 | 2,48"),
        (
            "SELECT id, v FROM t WHERE v > 10 LIMIT 2 OFFSET 1",
            "4,26 | 54,32",
        ),
        ("SELECT id, v FROM t WHERE 23 < v LIMIT 2", "4,26 | 54,32"),
        // `SEARCH t USING COVERING INDEX tv (v=?)`, with and without the `+`.
        ("SELECT id, v FROM t WHERE v = +26", "4,26"),
        ("SELECT id, v FROM t WHERE v = 26", "4,26"),
        // `SEARCH t USING COVERING INDEX tv (v>? AND v<?)`.
        (
            "SELECT id, v FROM t WHERE v IS NOT NULL AND v < 40",
            "56,7 | 86,15 | 4,26 | 54,32",
        ),
        (
            "SELECT id, v FROM t WHERE v IS NOT NULL LIMIT 3",
            "56,7 | 86,15 | 4,26",
        ),
        ("SELECT id, v FROM t WHERE v IS NULL", "9,NULL"),
        (
            "SELECT id, v FROM t WHERE v BETWEEN 10 AND 40",
            "86,15 | 4,26 | 54,32",
        ),
        ("SELECT id, v FROM t WHERE v IN (48, 7)", "56,7 | 2,48"),
        ("SELECT id, v FROM t WHERE v <= 26 LIMIT 2", "56,7 | 86,15"),
        (
            "SELECT (SELECT id FROM t LIMIT 1), (SELECT id FROM t WHERE v > 23 LIMIT 1), \
             (SELECT v FROM t WHERE v < 30 LIMIT 1 OFFSET 1)",
            "2,4,15",
        ),
        // `SEARCH t USING INTEGER PRIMARY KEY (rowid>?)`: SQLite picks by its costs. SQLite
        // gives `4,26`, and this engine the error.
        (
            "SELECT id, v FROM t WHERE v > 23 AND id > 3 LIMIT 1",
            UNSURE,
        ),
    ]);
}

#[test]
fn index_on_a_real_column_gives_its_order() {
    check(&[
        ("CREATE TABLE r(id INTEGER PRIMARY KEY, v FLOAT)", ""),
        (
            "INSERT INTO r VALUES (5, 2.5), (1, 0.5), (3, NULL), (2, 2), (4, 1.5)",
            "",
        ),
        ("CREATE INDEX rv ON r(v)", ""),
        (
            "SELECT id, v FROM r WHERE v > 0 LIMIT 3",
            "1,0.5 | 4,1.5 | 2,2.0",
        ),
        (
            "SELECT id, v FROM r",
            "1,0.5 | 2,2.0 | 3,NULL | 4,1.5 | 5,2.5",
        ),
        (
            "SELECT id, v FROM r WHERE v BETWEEN 1 AND 2.5",
            "4,1.5 | 2,2.0 | 5,2.5",
        ),
        ("SELECT id FROM r WHERE v < 2", "1 | 4"),
        ("SELECT id, v FROM r WHERE v IN (2.5, 0.5)", "1,0.5 | 5,2.5"),
        (
            "SELECT id, v FROM r WHERE v >= 1.5 LIMIT 2 OFFSET 1",
            "2,2.0 | 5,2.5",
        ),
        ("SELECT id, v FROM r WHERE v IS NULL", "3,NULL"),
    ]);
}

#[test]
fn wider_table_reads_the_index_when_it_has_each_column_that_the_statement_reads() {
    check(&[
        (
            "CREATE TABLE u(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)",
            "",
        ),
        (
            "INSERT INTO u VALUES (86, 15, 1), (2, 48, 2), (56, 7, 3), (4, 26, 4), (54, 32, 5), \
             (9, NULL, 6)",
            "",
        ),
        ("CREATE INDEX uv ON u(v)", ""),
        // `SCAN u`.
        ("SELECT * FROM u LIMIT 3", "2,48,2 | 4,26,4 | 9,NULL,6"),
        (
            "SELECT * FROM u WHERE v IS NOT NULL LIMIT 2",
            "2,48,2 | 4,26,4",
        ),
        ("SELECT id, v FROM u WHERE w > 2 LIMIT 2", "4,26 | 9,NULL"),
        ("SELECT id, w FROM u WHERE id > 3 LIMIT 2", "4,4 | 9,6"),
        // `SCAN u USING COVERING INDEX uv`.
        (
            "SELECT id, v FROM u",
            "9,NULL | 56,7 | 86,15 | 4,26 | 54,32 | 2,48",
        ),
        ("SELECT v FROM u LIMIT 2", "NULL | 7"),
        (
            "SELECT id, v FROM u WHERE v + 0 > 10 LIMIT 2",
            "86,15 | 4,26",
        ),
        // `SEARCH u USING INDEX uv (v>?)`.
        ("SELECT * FROM u WHERE v > 20", "4,26,4 | 54,32,5 | 2,48,2"),
        ("SELECT w FROM u WHERE v < 30 LIMIT 2", "3 | 1"),
        // `IS NOT NULL` with each column in the index is not measured on generated tables.
        // SQLite gives `56,7 | 86,15` (`.yt/cases2.sql`), and the engine the error.
        ("SELECT id, v FROM u WHERE v IS NOT NULL LIMIT 2", UNSURE),
    ]);
}

#[test]
fn index_with_desc_has_no_rule_and_its_drop_clears_it_also_after_a_rollback() {
    let mut db = Database::new();
    // SQLite: `SEARCH e USING COVERING INDEX ev (v>?)` gives `2,48 | 54,32` with `DESC`.
    let desc = ("SELECT id, v FROM e WHERE v > 10 LIMIT 2", UNSURE);
    let key = ("SELECT id, v FROM e WHERE v > 10 LIMIT 2", "2,48 | 4,26");
    let index = ("SELECT id, v FROM e WHERE v > 10 LIMIT 2", "86,15 | 4,26");
    check_database(
        &mut db,
        &[
            ("CREATE TABLE e(id INTEGER PRIMARY KEY, v INTEGER)", ""),
            (
                "INSERT INTO e VALUES (86, 15), (2, 48), (56, 7), (4, 26), (54, 32)",
                "",
            ),
            ("CREATE INDEX ev ON e(v DESC)", ""),
            desc,
            // The `DROP INDEX` of the last `DESC` index, and its `ROLLBACK`.
            ("BEGIN", ""),
            ("DROP INDEX ev", ""),
            key,
            ("ROLLBACK", ""),
            desc,
            // A new ascending index with the same name, and the `ROLLBACK` of both.
            ("BEGIN", ""),
            ("DROP INDEX ev", ""),
            ("CREATE INDEX ev ON e(v)", ""),
            index,
            ("ROLLBACK", ""),
            desc,
            // With no transaction.
            ("DROP INDEX ev", ""),
            key,
            ("CREATE INDEX ev ON e(v)", ""),
            index,
            // The `ROLLBACK` of a `DESC` index in place of the ascending one.
            ("BEGIN", ""),
            ("DROP INDEX ev", ""),
            ("CREATE INDEX ev ON e(v DESC)", ""),
            desc,
            ("ROLLBACK", ""),
            index,
            // `ASC` is ascending, and a second index or a unique one has no rule.
            ("DROP INDEX ev", ""),
            ("CREATE INDEX ev ON e(v ASC)", ""),
            index,
            ("CREATE INDEX ew ON e(v)", ""),
            desc,
            ("DROP INDEX ew", ""),
            ("DROP INDEX ev", ""),
            ("CREATE UNIQUE INDEX eu ON e(v)", ""),
            desc,
        ],
    );
}

// The rows of an `INSERT` come in the order of the read: `d` has no key, so its rows stay in
// the order of the inserts in SQLite too (`.yt/changed.sql`).
#[test]
fn insert_with_select_reads_the_index_in_the_order_of_sqlite() {
    let insert = format!("INSERT INTO t {ROWS}");
    check(&[
        ("CREATE TABLE t(id INTEGER PRIMARY KEY, v INTEGER)", ""),
        (&insert, ""),
        ("CREATE INDEX tv ON t(v)", ""),
        ("CREATE TABLE d(v INTEGER)", ""),
        ("INSERT INTO d SELECT v FROM t WHERE v > 23", ""),
        ("INSERT INTO d SELECT v FROM t", ""),
        (
            "SELECT v FROM d",
            "26 | 32 | 48 | 48 | 26 | NULL | 32 | 7 | 15",
        ),
    ]);
}

/// The rows of SQLite 3.46.1 for the 400 statements of `probe_statement`: the `id`s of each
/// result with `,` between them, and the results with `|` between them. File `.yt/probe.sql`
/// of the section `mod scan` of `docs/sqlite-measurements.md`.
const PROBE: &str = "3,30|16,43,53|29,39,56,66|5|18,28|14,51,78|-20,-10,0,7|40|-11,-1|||18|\
-16,-6|-3|-7,20,30,47|6|-8,9||-2,8,18,28|||||26|22,39|45,62|75|24|-10,-7|40||39|25,42|75||-20|\
3,23|36|49,76||||44|3|16,33|29|52,79|-19|-16,-6|34,61|47,74|-4|36,46|32,-5,12|-2,8,25,35|-16|\
-13|-17,-7|-4,6|26|2,12|-12,25|28|14|0,10|23,40,50|36,53,63,73|29||-9|41,68|54|40,57||-8|15|\
-9,1||-10,17,27,34|47|60,70|46,73|32,59,69|||||60|36,56|||1|24,51|27,37,47|23,40,60|-11|-15,-5|\
62,72,79|75|4|-10,17|30|26,43|2|5,15|28||44|-14,-7|6,33|19,46,56|5|8,18|68|71|57|60,70|\
66,19,36|5,15,22,32||||0,10|-4|-1,9|39,49|45,62|1|-3,7|||||15,-12,79|11,28,38,55|78|10,37|||56|\
69||31,41,68|-20|-17,-7|-11,-4,6|2,9,19,29|42|-9,1|||-17|-4,23|36,46||45|-6,11|-20,-3,7|\
-17,-7,20,30|50|-1,26||||-3,14|54,64,27|40,50,60,67|16||||41|-10,17|30,57,67|53,70,80|2|5,15|\
65,75|68,78|||33,6|19,46,73|||11,21|17,24,34|-7|6,16|||-12|-16,1|24,34,51|27,37,47,64|60|9,36|\
66,76,39|-19,-12,-2,15|-9|4,14|-10|3|63|2,12|5,15||-6|-10,0|20,57|33,43,70|19||45,18,-9||34|\
47,57|70||22|35,62|11,21,75|-3,34,61,71|10|13,23||||1,21|||||||55|4,14|17,54,74|-4,30,40,67|6|\
-8,19|69,79|55|-6|-20,27|-7,57,77|-11,6,33,70|29|-12,5|8|-16,21|61|-17,10|23,33|36,46|-5|-2,8|\
31,38,48|44,51,54,61||50,77|26|39,49,76||38,65|-3|0,10|-4|-11,-1|||28|31,41|44,54,64|\
40,57,67,77|63|76|32,15,62||||||46|5,22|-2,8,45|4,21,48,58|-20|-17,-7||-1,36,63,73||-12,25|48|\
61|47|-4,23|-18,19,36|-5,22,32,49|79|-9,1|41,51,78|54,64|13|-1,16|56,66,76|69,79|38|-6,-3|||43|\
46||-9,8,18,28|-16|-10,-3|47,57||73|49,59|72|75|-3|10,74|70,-4|46,56,63,73||45|||37|13,40|||\
-12|-16,-9|4,14,24|10,17,27,37|67||66,56,19||-19|14,78||-17|-4|-18,-8|-5,59|8,35,45,72|-6|7,34|\
|-4,6,23,33|36|||75|24|64,74|50||76|-2,15|21,48,65|-3,61|0|3,13|||79|18,28||0,64|30|80||\
-2,5,15,25|8|31,58|||-4|-18,-8|32,42,59|45,55,72|11|-3,17|37|-14,23,50,60||12,22|-12,-2,8|\
-16,11,21|24|0,10|-4,6,23|-18,9,19|39";

/// The statements of case `s` of the probe, 1 to 400, as `.yt/probe.sql` makes them: a table
/// `t(id INTEGER PRIMARY KEY, v INTEGER)` of 3 to 12 rows, with the index `tv` on `v` for an
/// even `s`, and one `SELECT id, v FROM t [WHERE ...] LIMIT n OFFSET m`.
fn probe_statements(s: i64) -> Vec<String> {
    let mut statements = vec!["CREATE TABLE t(id INTEGER PRIMARY KEY, v INTEGER)".to_string()];
    if s % 2 == 0 {
        statements.push("CREATE INDEX tv ON t(v)".to_string());
    }
    let rows: Vec<String> = (1..=3 + s % 10)
        .map(|x| {
            let id = (x * 37 + s * 13) % 101 - 20;
            let v = if (x + s) % 9 == 0 {
                "NULL".to_string()
            } else {
                ((x * x * 7 + s * 3) % 50).to_string()
            };
            format!("({id}, {v})")
        })
        .collect();
    statements.push(format!("INSERT INTO t VALUES {}", rows.join(", ")));
    let (c, k) = (s * 7 % 50, s * 11 % 100 - 20);
    let filter = match s / 2 % 8 {
        0 => String::new(),
        1 => format!(" WHERE id > {k}"),
        2 => format!(" WHERE v > {c}"),
        3 => format!(" WHERE v < {c}"),
        4 => format!(" WHERE v BETWEEN {c} AND {}", c + 25),
        5 => format!(" WHERE id < {k} AND v > {c}"),
        6 => " WHERE v IS NOT NULL".to_string(),
        _ => format!(" WHERE v + 0 > {c}"),
    };
    let (count, offset) = (1 + s % 4, s / 16 % 3);
    statements.push(format!(
        "SELECT id, v FROM t{filter} LIMIT {count} OFFSET {offset}"
    ));
    statements
}

// The probe of the ticket: 400 statements with a `LIMIT` on a table with an `INTEGER PRIMARY
// KEY`, half of them with an index. No case gives other rows than SQLite, and none gives the
// rows of SQLite in another order. The numbers are printed for the report.
#[test]
fn probe_gives_the_rows_of_sqlite_in_its_order_or_an_error() {
    let want: Vec<&str> = PROBE.split('|').collect();
    assert_eq!(want.len(), 400);
    let (mut same, mut errors, mut other_order, mut other_rows) = (0, 0, 0, 0);
    for s in 1..=400 {
        let mut tables = Vec::new();
        let statements = probe_statements(s);
        let (select, setup) = statements.split_last().expect("statements");
        for sql in setup {
            assert!(execute(&mut tables, sql).is_ok(), "{sql}");
        }
        let Ok(rows) = execute(&mut tables, select) else {
            errors += 1;
            continue;
        };
        let mut ids: Vec<i64> = rows
            .iter()
            .map(|row| match row.first() {
                Some(Value::Integer(id)) => *id,
                _ => i64::MIN,
            })
            .collect();
        let text = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        let expected = want[usize::try_from(s - 1).unwrap_or_default()];
        if text == expected {
            same += 1;
            continue;
        }
        let mut sqlite: Vec<i64> = expected
            .split(',')
            .filter(|id| !id.is_empty())
            .map(|id| id.parse().unwrap_or(i64::MAX))
            .collect();
        ids.sort_unstable();
        sqlite.sort_unstable();
        if ids == sqlite {
            other_order += 1;
        } else {
            other_rows += 1;
        }
        println!("probe case {s}: {select}: lekha {text}, SQLite {expected}");
    }
    println!(
        "probe: {same} in the order of SQLite, {errors} errors, {other_order} in another \
         order, {other_rows} with other rows"
    );
    assert_eq!((other_order, other_rows), (0, 0));
    assert_eq!(same + errors, 400);
}
