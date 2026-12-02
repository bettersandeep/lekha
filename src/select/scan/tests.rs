use super::super::Table;
use super::super::testing::{check_database, run};

/// Runs each statement and checks that it gives no row and no error.
fn setup(tables: &mut Vec<Table>, statements: &[&str]) {
    for sql in statements {
        assert_eq!(run(tables, sql), "", "{sql}");
    }
}

/// Runs each case `<statement> => <rows>` and checks its rows as `run` gives them.
fn cases(tables: &mut Vec<Table>, cases: &[&str]) {
    for case in cases {
        let (sql, want) = case.split_once(" => ").expect("a case has ` => `");
        assert_eq!(run(tables, sql), want, "{sql}");
    }
}

/// The tables of the section `mod scan` of `docs/sqlite-measurements.md`, part "The rows of
/// each form", file `.yt/cases.sql`: `n` has no index, `t` and `p` have an index on `v`, `d`
/// one with `DESC` and `f` one on a `FLOAT` column. Each one has the same rows in this order.
fn tables() -> Vec<Table> {
    let mut tables = Vec::new();
    setup(
        &mut tables,
        &[
            "CREATE TABLE n(id INTEGER PRIMARY KEY, v INTEGER)",
            "CREATE TABLE t(id INTEGER PRIMARY KEY, v INTEGER)",
            "CREATE TABLE p(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)",
            "CREATE TABLE d(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)",
            "CREATE TABLE f(id INTEGER PRIMARY KEY, v FLOAT, w INTEGER)",
            "CREATE INDEX tv ON t(v)",
            "CREATE INDEX pv ON p(v)",
            "CREATE INDEX dv ON d(v DESC)",
            "CREATE INDEX fv ON f(v)",
            "INSERT INTO n VALUES (86,15),(2,48),(56,7),(4,26),(54,32),(9,NULL),(30,26),(71,7)",
            "INSERT INTO t VALUES (86,15),(2,48),(56,7),(4,26),(54,32),(9,NULL),(30,26),(71,7)",
            "INSERT INTO p VALUES (86,15,1),(2,48,2),(56,7,3),(4,26,4),(54,32,5),(9,NULL,6),\
             (30,26,7),(71,7,8)",
            "INSERT INTO d VALUES (86,15,1),(2,48,2),(56,7,3),(4,26,4),(54,32,5),(9,NULL,6),\
             (30,26,7),(71,7,8)",
            "INSERT INTO f VALUES (86,15.5,1),(2,48.0,2),(56,7.25,3),(4,26.0,4),(54,32.5,5),\
             (9,NULL,6),(30,26.0,7),(71,7.25,8)",
        ],
    );
    tables
}

// Ticket #209. A table with an `INTEGER PRIMARY KEY` and no index gives its rows in the order
// of the key, also with no `LIMIT`, and so do an `ORDER BY` with equal values and a `DISTINCT`.
// The rows are those of SQLite 3.46.1, file `.yt/cases.sql`.
#[test]
fn table_with_a_key_and_no_index_reads_the_order_of_the_key_with_no_limit() {
    let mut tables = tables();
    cases(
        &mut tables,
        &[
            "SELECT * FROM n => 2,48 | 4,26 | 9,NULL | 30,26 | 54,32 | 56,7 | 71,7 | 86,15",
            "SELECT id FROM n WHERE v > 10 => 2 | 4 | 30 | 54 | 86",
            "SELECT v FROM n WHERE id > 5 => NULL | 26 | 32 | 7 | 7 | 15",
            "SELECT id, v FROM n WHERE v IS NOT NULL => \
             2,48 | 4,26 | 30,26 | 54,32 | 56,7 | 71,7 | 86,15",
            "SELECT id, v FROM n ORDER BY v => \
             9,NULL | 56,7 | 71,7 | 86,15 | 4,26 | 30,26 | 54,32 | 2,48",
            "SELECT DISTINCT v FROM n => 48 | 26 | NULL | 32 | 7 | 15",
            "SELECT id FROM n WHERE id IN (54, 2, 71) => 2 | 54 | 71",
            "SELECT v FROM n LIMIT 3 OFFSET 2 => NULL | 26 | 32",
        ],
    );
}

// Ticket #209. With no term of the `WHERE` that SQLite reads an index with, SQLite reads the
// index in place of the table when the index has each column that the statement reads and
// is narrower than the table: on a table of 3 columns. On `t`, of 2 columns, it reads the
// table. A `DESC` index gives its values the other way, and a `FLOAT` column as an integer one.
#[test]
fn index_with_each_column_of_a_wide_table_gives_its_order() {
    let mut tables = tables();
    cases(
        &mut tables,
        &[
            "SELECT * FROM t => 2,48 | 4,26 | 9,NULL | 30,26 | 54,32 | 56,7 | 71,7 | 86,15",
            "SELECT id FROM t => 2 | 4 | 9 | 30 | 54 | 56 | 71 | 86",
            "SELECT v FROM t => 48 | 26 | NULL | 26 | 32 | 7 | 7 | 15",
            "SELECT v, id FROM t => 48,2 | 26,4 | NULL,9 | 26,30 | 32,54 | 7,56 | 7,71 | 15,86",
            "SELECT id, v FROM p => 9,NULL | 56,7 | 71,7 | 86,15 | 4,26 | 30,26 | 54,32 | 2,48",
            "SELECT v FROM p => NULL | 7 | 7 | 15 | 26 | 26 | 32 | 48",
            "SELECT id FROM p => 9 | 56 | 71 | 86 | 4 | 30 | 54 | 2",
            "SELECT * FROM p => \
             2,48,2 | 4,26,4 | 9,NULL,6 | 30,26,7 | 54,32,5 | 56,7,3 | 71,7,8 | 86,15,1",
            "SELECT w FROM p => 2 | 4 | 6 | 7 | 5 | 3 | 8 | 1",
            "SELECT id, v FROM d => 2,48 | 54,32 | 4,26 | 30,26 | 86,15 | 56,7 | 71,7 | 9,NULL",
            "SELECT id, v FROM f => \
             9,NULL | 56,7.25 | 71,7.25 | 86,15.5 | 4,26.0 | 30,26.0 | 54,32.5 | 2,48.0",
        ],
    );
}

// Ticket #209. A term on the key alone: SQLite reads the table in the order of the key.
#[test]
fn term_on_the_key_reads_the_order_of_the_key() {
    let mut tables = tables();
    cases(
        &mut tables,
        &[
            "SELECT * FROM t WHERE id > 5 => 9,NULL | 30,26 | 54,32 | 56,7 | 71,7 | 86,15",
            "SELECT id FROM t WHERE id < 60 => 2 | 4 | 9 | 30 | 54 | 56",
            "SELECT * FROM t WHERE id BETWEEN 3 AND 60 => 4,26 | 9,NULL | 30,26 | 54,32 | 56,7",
            "SELECT v FROM t WHERE id IN (86, 4, 30) => 26 | 26 | 15",
            "SELECT id, v FROM p WHERE id > 5 => 9,NULL | 30,26 | 54,32 | 56,7 | 71,7 | 86,15",
            "SELECT * FROM t WHERE id = 4 => 4,26",
            "SELECT * FROM t WHERE id <> 4 => 2,48 | 9,NULL | 30,26 | 54,32 | 56,7 | 71,7 | 86,15",
        ],
    );
}

// Ticket #209. A term on the column of the index: SQLite reads the index. `=` and `IS NULL`
// give rows of one value, so the order of the key. `<>`, `NOT BETWEEN`, `NOT IN`, `+v` and
// `v + 0` read no index. `IS NOT NULL` alone reads the index when it has each column.
#[test]
fn term_on_the_column_of_the_index_reads_the_order_of_the_index() {
    let mut tables = tables();
    cases(
        &mut tables,
        &[
            "SELECT id, v FROM t WHERE v > 23 => 4,26 | 30,26 | 54,32 | 2,48",
            "SELECT id, v FROM t WHERE v = 26 => 4,26 | 30,26",
            "SELECT id, v FROM t WHERE v = +26 => 4,26 | 30,26",
            "SELECT id, v FROM t WHERE v IN (48, 7, 26) => 56,7 | 71,7 | 4,26 | 30,26 | 2,48",
            "SELECT id, v FROM t WHERE v BETWEEN 7 AND 30 => 56,7 | 71,7 | 86,15 | 4,26 | 30,26",
            "SELECT id, v FROM t WHERE v IS NULL => 9,NULL",
            "SELECT id, v FROM t WHERE v IS NOT NULL => \
             56,7 | 71,7 | 86,15 | 4,26 | 30,26 | 54,32 | 2,48",
            "SELECT id, v FROM t WHERE v IS NOT NULL AND v < 30 => \
             56,7 | 71,7 | 86,15 | 4,26 | 30,26",
            "SELECT id, v FROM t WHERE v <> 26 => 2,48 | 54,32 | 56,7 | 71,7 | 86,15",
            "SELECT id, v FROM t WHERE v + 0 > 10 => 2,48 | 4,26 | 30,26 | 54,32 | 86,15",
            "SELECT id, v FROM t WHERE +v > 10 => 2,48 | 4,26 | 30,26 | 54,32 | 86,15",
            "SELECT id, v FROM t WHERE 23 < v => 4,26 | 30,26 | 54,32 | 2,48",
            "SELECT id, v FROM t WHERE v NOT BETWEEN 10 AND 30 => 2,48 | 54,32 | 56,7 | 71,7",
            "SELECT id, v FROM t WHERE v NOT IN (7, 26) => 2,48 | 54,32 | 86,15",
            "SELECT * FROM p WHERE v > 10 => 86,15,1 | 4,26,4 | 30,26,7 | 54,32,5 | 2,48,2",
            "SELECT * FROM p WHERE v IS NOT NULL => \
             2,48,2 | 4,26,4 | 30,26,7 | 54,32,5 | 56,7,3 | 71,7,8 | 86,15,1",
            "SELECT id, v FROM p WHERE v IS NOT NULL => \
             56,7 | 71,7 | 86,15 | 4,26 | 30,26 | 54,32 | 2,48",
            "SELECT id, w FROM p WHERE v < 30 => 56,3 | 71,8 | 86,1 | 4,4 | 30,7",
            "SELECT * FROM d WHERE v > 10 => 2,48,2 | 54,32,5 | 4,26,4 | 30,26,7 | 86,15,1",
            "SELECT id, v FROM f WHERE v > 10.5 => 86,15.5 | 4,26.0 | 30,26.0 | 54,32.5 | 2,48.0",
        ],
    );
}

// Ticket #209. Terms on the key and on the column of the index together: the combinations
// that the generated tables measured.
#[test]
fn terms_on_the_key_and_the_index_follow_the_measured_combinations() {
    let mut tables = tables();
    cases(
        &mut tables,
        &[
            "SELECT id, v FROM t WHERE id > 5 AND v > 10 => 30,26 | 54,32 | 86,15",
            "SELECT id, v FROM t WHERE id >= 5 AND v BETWEEN 7 AND 30 => \
             56,7 | 71,7 | 86,15 | 30,26",
            "SELECT id, v FROM t WHERE id > 5 AND v IN (7, 26) => 56,7 | 71,7 | 30,26",
            "SELECT id, v FROM t WHERE id IN (2, 4, 30, 54) AND v > 10 => \
             2,48 | 4,26 | 30,26 | 54,32",
            "SELECT id, v FROM t WHERE id BETWEEN 3 AND 60 AND v > 10 => 4,26 | 30,26 | 54,32",
            "SELECT id, v FROM t WHERE id < 60 AND v IS NOT NULL => \
             2,48 | 4,26 | 30,26 | 54,32 | 56,7",
            "SELECT id, v FROM p WHERE id > 5 AND v > 10 => 86,15 | 30,26 | 54,32",
        ],
    );
}

// Ticket #209. A `LIMIT` and an `OFFSET` cut the rows in the order of the index or of the key.
// The first statement is the example of the ticket. A form with no rule, an `OR`, stays the
// error of a cut between two rows whose order is not sure: SQLite gives `86,15 | 4,26`.
#[test]
fn limit_cuts_the_rows_in_the_order_of_the_index() {
    let mut tables = tables();
    cases(
        &mut tables,
        &[
            "SELECT id, v FROM t WHERE v > 23 LIMIT 3 => 4,26 | 30,26 | 54,32",
            "SELECT * FROM t LIMIT 3 OFFSET 2 => 9,NULL | 30,26 | 54,32",
            "SELECT id FROM t WHERE v > 10 LIMIT 2 OFFSET 1 => 4 | 30",
            "SELECT id, v FROM p LIMIT 3 OFFSET 1 => 56,7 | 71,7 | 86,15",
            "SELECT * FROM p WHERE v > 10 LIMIT 2 OFFSET 2 => 30,26,7 | 54,32,5",
            "SELECT id, v FROM d WHERE v BETWEEN 7 AND 30 LIMIT 3 => 4,26 | 30,26 | 86,15",
            "SELECT id, v FROM t WHERE v > 10 OR id < 5 LIMIT 2 => error: a LIMIT or an OFFSET \
             between two rows with no sure order is not supported",
        ],
    );
}

// Ticket #209 and ticket #250: the `SELECT` of an `INSERT` reads in the same order, so the
// new rows come in the order of SQLite.
#[test]
fn insert_of_a_select_adds_the_rows_in_the_order_of_sqlite() {
    let mut tables = tables();
    setup(
        &mut tables,
        &[
            "CREATE TABLE r(a INTEGER, b INTEGER)",
            "INSERT INTO r SELECT id, v FROM t WHERE v > 10",
            "INSERT INTO r SELECT id, v FROM p",
            "INSERT INTO r SELECT id, v FROM n",
        ],
    );
    cases(
        &mut tables,
        &[
            "SELECT * FROM r => 86,15 | 4,26 | 30,26 | 54,32 | 2,48 | 9,NULL | 56,7 | 71,7 | \
             86,15 | 4,26 | 30,26 | 54,32 | 2,48 | 2,48 | 4,26 | 9,NULL | 30,26 | 54,32 | 56,7 | \
             71,7 | 86,15",
        ],
    );
}

// Ticket #209, from the review of the first run (pull request #255). The direction of an index
// leaves with its `DROP INDEX` and comes back with its `ROLLBACK`, also when a new index with the
// same name and another direction was made in between. The rows are those of SQLite 3.46.1.
#[test]
fn drop_index_and_rollback_keep_the_direction_of_the_index() {
    let mut db = crate::Database::new();
    for sql in [
        "CREATE TABLE d(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)",
        "CREATE INDEX dv ON d(v DESC)",
        "INSERT INTO d VALUES (86,15,1),(2,48,2),(56,7,3),(4,26,4),(54,32,5),(9,NULL,6),\
         (30,26,7),(71,7,8)",
    ] {
        assert!(db.execute(sql).is_ok(), "{sql}");
    }
    let key = "2,48 | 4,26 | 9,NULL | 30,26 | 54,32 | 56,7 | 71,7 | 86,15";
    let down = "2,48 | 54,32 | 4,26 | 30,26 | 86,15 | 56,7 | 71,7 | 9,NULL";
    let up = "9,NULL | 56,7 | 71,7 | 86,15 | 4,26 | 30,26 | 54,32 | 2,48";
    let above = "2,48 | 54,32 | 4,26 | 30,26 | 86,15";
    check_database(
        &mut db,
        &[
            ("BEGIN", ""),
            ("DROP INDEX dv", ""),
            ("SELECT id, v FROM d", key),
            ("CREATE INDEX dv ON d(v)", ""),
            ("SELECT id, v FROM d", up),
            ("ROLLBACK", ""),
            ("SELECT id, v FROM d", down),
            ("BEGIN", ""),
            ("DROP INDEX dv", ""),
            ("ROLLBACK", ""),
            ("SELECT id, v FROM d WHERE v > 10", above),
            ("DROP INDEX dv", ""),
            ("SELECT id, v FROM d", key),
        ],
    );
}

/// The shapes of the files `.yt/gen.sql` and `.yt/gen2.sql`, one on each line: the number,
/// the items, the table, the `WHERE`, the order that SQLite 3.46.1 gave on each of the 400
/// rounds, and `limit` for a shape with `LIMIT <l> OFFSET <o>`. `{c1}` and the other names in
/// braces are the values of the round. Shape 50, an `OR`, has no rule and is not here.
const SHAPES: &str = r"
1;id, v;a;;id;
2;id, v;a;v > {c1};id;
3;id, v;a;id > {k1};id;limit
5;id, v;b;;id;
6;v;b;;id;
7;id, v;b;v > {c1};v, id;
8;id, v;b;v = {c1};id;
9;id, v;b;v IN ({c1}, {c2}, {c1} + 4);v, id;
10;id, v;b;v BETWEEN {c1} AND {c2};v, id;
11;id, v;b;v IS NULL;id;
12;id, v;b;v IS NOT NULL;v, id;
13;id, v;b;v IS NOT NULL AND v < {c2};v, id;
14;id, v;b;v <> {c1};id;
15;id, v;b;v + 0 > {c1};id;
16;id, v;b;id > {k1};id;
17;id, v;b;id > {k1} AND v > {c1};id;
18;id, v;b;id < {k2} AND v < {c2};id;
19;id, v;b;v = +{c1};id;
20;id, v;b;+v > {c1};id;
21;id, v;b;{c1} < v;v, id;
22;id, v;b;v NOT BETWEEN {c1} AND {c2};id;
23;id, v;b;v NOT IN ({c1}, {c2});id;
24;id, v;b;id IN ({keys}) AND v > {c1};id;
25;id, v;b;v > {c1};v, id;limit
26;id, v;b;;id;limit
27;*;c;;id;
28;id, v;c;;v, id;
29;v;c;;v, id;
30;id;c;;v, id;
31;w;c;;id;
32;*;c;v > {c1};v, id;
33;id, v;c;w > 1;id;
34;*;c;v IS NOT NULL;id;
35;id, v;c;v IS NOT NULL;v, id;
36;id, w;c;v < {c2};v, id;
37;id, v;c;id > {k1};id;
38;id, v;c;v <> {c1};v, id;
39;id, v;c;;v, id;limit
40;*;c;v > {c1};v, id;limit
41;id, v;d;;v DESC, id;
42;*;d;v > {c1};v DESC, id;
43;id, v;d;v BETWEEN {c1} AND {c2};v DESC, id;limit
44;*;d;;id;
45;id, w;e;w > {c3};w, id;
46;id, w;e;;w, id;
47;*;e;w < {c3};w, id;limit
48;id, v;b;v > {c1} AND v < {c2} + 2;v, id;
49;id, v;b;v >= {c1} AND id <> {k1};v, id;
51;id, v;b;id BETWEEN {k1} AND {k2};id;
52;id, v;b;id IN ({keys});id;
53;id, v;d;v IS NOT NULL;v DESC, id;
54;id, v;b;id > {k1} AND v IN ({c1}, {c2});v, id;
55;id, v;b;id >= {k1} AND v BETWEEN {c1} AND {c2};v, id;
61;*;c;v IS NOT NULL AND v < {c2};v, id;
62;*;c;v IN ({c1}, {c2}, {c1} + 4);v, id;
63;*;c;v BETWEEN {c1} AND {c2};v, id;
64;*;d;v IS NOT NULL;id;
65;id, v;b;id BETWEEN {k1} AND {k2} AND v > {c1};id;
66;id, v;b;v > {c1} AND v < {c2} + 2 AND id > {k1};v, id;
67;id, v;h;;v, id;
68;id, v;h;v > {c1} + 0.5;v, id;
69;*;h;id > {k1};id;limit
70;id, v;f;;v, id;
71;*;f;;id;
72;id, v;f;v < {c2};v, id;limit
73;id, v;b;id < {k2} AND v IS NOT NULL;id;
74;id, v;c;id > {k1} AND v > {c1};v, id;
75;*;c;id > {k1} AND v BETWEEN {c1} AND {c2};v, id;
76;id, v;b;id > {k1} AND v > {c1};id;limit
77;id, v;b;v > {c1} AND id IN ({keys});id;
78;id, v;b;v BETWEEN {c1} AND {c2} AND id >= {k1};v, id;
79;id, v;b;v IN ({c1}, {c2}) AND id > {k1};v, id;
80;id, v;b;v > {c1} AND id > {k1};id;
81;id, v;b;v = {c1} AND id > {k1};id;
82;id, v;c;v > {c1} AND w = 2;v, id;
83;id;b;v > {c1};v, id;limit
84;v;a;v > {c1};id;limit
";

/// The statements that make the tables of the round of the seed `s`, with the formulas of the
/// files `.yt/gen.sql` and `.yt/gen2.sql` and the rows in the same order.
fn round_tables(s: i64) -> Vec<String> {
    let mut statements: Vec<String> = [
        "CREATE TABLE a(id INTEGER PRIMARY KEY, v INTEGER)",
        "CREATE TABLE b(id INTEGER PRIMARY KEY, v INTEGER)",
        "CREATE INDEX bv ON b(v)",
        "CREATE TABLE c(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)",
        "CREATE INDEX cv ON c(v)",
        "CREATE TABLE d(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)",
        "CREATE INDEX dv ON d(v DESC)",
        "CREATE TABLE e(id INTEGER PRIMARY KEY, v INTEGER, w INTEGER)",
        "CREATE UNIQUE INDEX ew ON e(w)",
        "CREATE TABLE h(id INTEGER PRIMARY KEY, v FLOAT, w INTEGER)",
        "CREATE INDEX hv ON h(v)",
        "CREATE TABLE f(id INTEGER PRIMARY KEY, v INTEGER, t TEXT)",
        "CREATE INDEX fv ON f(v)",
    ]
    .iter()
    .map(|sql| sql.to_string())
    .collect();
    let mut lists: [Vec<String>; 7] = Default::default();
    for x in 1..=3 + (s * 7) % 12 {
        let id = (x * 37 + s * 13) % 41 - 8;
        let null = (x + s) % 9 == 0;
        let v = (x * x + s * x) % 7;
        let w = (x * 3 + s * x) % 5;
        let half = v as f64 + 0.5 * (x % 2) as f64;
        let (v, half) = match null {
            true => ("NULL".to_string(), "NULL".to_string()),
            false => (v.to_string(), format!("{half:?}")),
        };
        lists[0].push(format!("({id}, {v})"));
        lists[1].push(format!("({id}, {v})"));
        lists[2].push(format!("({id}, {v}, {w})"));
        lists[3].push(format!("({id}, {v}, {w})"));
        lists[4].push(format!("({id}, {v}, {})", (x * 7 + s) % 53));
        lists[5].push(format!("({id}, {half}, {w})"));
        lists[6].push(format!("({id}, {v}, 'r{x}')"));
    }
    for (name, list) in ["a", "b", "c", "d", "e", "h", "f"].iter().zip(lists) {
        statements.push(format!("INSERT INTO {name} VALUES {}", list.join(", ")));
    }
    statements
}

/// The statements of the shapes for the seed `s`: the number, the statement, and the same
/// statement with the `ORDER BY` of the order of SQLite, before the `LIMIT`.
fn shapes(s: i64) -> Vec<(u32, String, String)> {
    let k1 = (s * 3) % 41 - 8;
    let keys = format!("{k1}, {k1} + 3, {k1} + 7, {k1} + 12, {k1} + 20");
    let values = [
        ("{keys}", keys),
        ("{c1}", (s % 7 - 1).to_string()),
        ("{c2}", (s % 7 + 1).to_string()),
        ("{k1}", k1.to_string()),
        ("{k2}", ((s * 3) % 41 + 7).to_string()),
        ("{c3}", ((s * 5) % 53).to_string()),
    ];
    let cut = format!(" LIMIT {} OFFSET {}", 1 + s % 5, (s / 5) % 4);
    let mut all = Vec::new();
    for line in SHAPES.lines().filter(|line| !line.is_empty()) {
        let mut line = line.to_string();
        for (name, value) in &values {
            line = line.replace(name, value);
        }
        let parts: Vec<&str> = line.split(';').collect();
        let &[number, items, table, filter, order, limited] = parts.as_slice() else {
            panic!("a shape has six parts: {line}");
        };
        let filter = match filter {
            "" => String::new(),
            filter => format!(" WHERE {filter}"),
        };
        let tail = if limited == "limit" { cut.as_str() } else { "" };
        let base = format!("SELECT {items} FROM {table}{filter}");
        let number = number.parse().unwrap_or(0);
        all.push((
            number,
            format!("{base}{tail}"),
            format!("{base} ORDER BY {order}{tail}"),
        ));
    }
    all.push((
        4,
        "SELECT id, v FROM a ORDER BY v".to_string(),
        "SELECT id, v FROM a ORDER BY v, id".to_string(),
    ));
    all.push((
        56,
        "SELECT DISTINCT v FROM a".to_string(),
        "SELECT v FROM a GROUP BY v ORDER BY min(id)".to_string(),
    ));
    all
}

/// The counts of a probe: the rows of SQLite in its order, an error, the rows of SQLite in
/// another order, and other rows.
#[derive(Default, Debug)]
struct Counts {
    agree: usize,
    refused: usize,
    other_order: usize,
    other_rows: usize,
}

impl Counts {
    fn add(&mut self, got: &str, want: &str) {
        let sorted = |text: &str| {
            let mut rows: Vec<String> = text.split(" | ").map(str::to_string).collect();
            rows.sort_unstable();
            rows
        };
        if got == want {
            self.agree += 1;
        } else if got.starts_with("error: ") {
            self.refused += 1;
        } else if sorted(got) == sorted(want) {
            self.other_order += 1;
        } else {
            self.other_rows += 1;
        }
    }
}

// Ticket #209. The generated tables of the section `mod scan`: 400 rounds of the shapes of
// `SHAPES`, with the seeds of the files `.yt/gen.sql` and `.yt/gen2.sql`. SQLite 3.46.1 gave
// the order of the `ORDER BY` of each shape on each of the 400 rounds, so a statement here
// gives the rows of SQLite when it gives the rows of that `ORDER BY` here. The test prints the
// counts. `probe` has the form of the probe of pull request 208: one table `(id INTEGER
// PRIMARY KEY, v INTEGER)`, with no index (`a`) and with an index on `v` (`b`), and a `LIMIT`
// with an `OFFSET`.
#[test]
fn generated_rounds_give_the_order_of_sqlite() {
    let mut all = Counts::default();
    let mut probe = Counts::default();
    let mut differ = Vec::new();
    for s in 1..=400 {
        let mut tables = Vec::new();
        for sql in round_tables(s) {
            assert_eq!(run(&mut tables, &sql), "", "{sql}");
        }
        for (number, sql, ordered) in shapes(s) {
            let want = run(&mut tables, &ordered);
            assert!(!want.starts_with("error: "), "{ordered}: {want}");
            let got = run(&mut tables, &sql);
            all.add(&got, &want);
            if [3, 25, 26, 76, 83, 84].contains(&number) {
                probe.add(&got, &want);
            }
            if got != want && differ.len() < 5 {
                differ.push(format!("seed {s}, shape {number}: {sql}: {got} / {want}"));
            }
        }
    }
    println!("scan rounds: {all:?}");
    println!("scan probe of the form of pull request 208: {probe:?}");
    assert_eq!(differ, Vec::<String>::new());
    assert_eq!((all.agree, probe.agree), (400 * 79, 400 * 6));
}
