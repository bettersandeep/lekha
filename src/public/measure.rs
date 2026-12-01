// The scripts of the measurement of `public::WORK` (ticket #218): the slowest scripts of at
// most `public::MAX_SCRIPT_BYTES` bytes of the kinds that the ticket names, and a timer.
// This file has no `use`. The module that includes it names `Database` and `public`, so the
// engine crate can include it in a test, and so can a crate that uses the engine.

/// The table `d` with the 10 rows 0 to 9.
const TEN: &str = "CREATE TABLE d(a INTEGER);\
INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9);";

/// The number of each row combination of five tables `d`: 0 to 99,999.
const NUMBER: &str = "v.a+10*w.a+100*x.a+1000*y.a+10000*z.a";

/// Five tables `d`: 100,000 row combinations, the limit of `public::LIMITS`.
const FIVE: &str = "d v,d w,d x,d y,d z";

/// The table `t(a, b)` of 100,000 rows, `a` from 0 to 99,999, in one `INSERT ... SELECT`. The
/// limit of 1,000 result rows of `public::LIMITS` counts the rows of that `SELECT`, so a
/// database with that limit cannot run it: `reference` runs it with no such limit.
pub fn build() -> String {
    format!(
        "{TEN}CREATE TABLE t(a INTEGER,b INTEGER);INSERT INTO t SELECT {NUMBER},v.a FROM {FIVE};"
    )
}

/// The start of a script with the table `t(a, b)` of `thousands` times 1,000 rows, which a
/// database with `public::LIMITS` can make: `k` has the 1,000 rows 0 to 999, and each
/// `INSERT` adds them to `t` with a new thousand. `a` is different in each row.
pub fn table(thousands: usize) -> String {
    let mut script = format!(
        "{TEN}CREATE TABLE k(a INTEGER);INSERT INTO k SELECT v.a+10*w.a+100*x.a FROM d v,d w,d x;\
         CREATE TABLE t(a INTEGER,b INTEGER);"
    );
    for thousand in 0..thousands {
        script.push_str(&format!("INSERT INTO t SELECT a+{thousand}000,a FROM k;"));
    }
    script
}

/// `start`, and then the pieces `piece(0)`, `piece(1)` and so on while the script has at most
/// `public::MAX_SCRIPT_BYTES` bytes.
fn fill(start: &str, piece: impl Fn(usize) -> String) -> String {
    let mut script = start.to_string();
    for number in 0.. {
        let next = piece(number);
        if script.len() + next.len() > public::MAX_SCRIPT_BYTES {
            break;
        }
        script.push_str(&next);
    }
    script
}

/// `count` unique indexes on `t(a)`.
fn indexes(count: usize) -> String {
    (0..count)
        .map(|number| format!("CREATE UNIQUE INDEX i{number} ON t(a);"))
        .collect()
}

/// `start`, then the sum `<column>+<column>+...` as long as the script has room for it and
/// for `end`, and then `end`.
fn long_sum(start: &str, column: &str, end: &str) -> String {
    let mut script = format!("{start}{column}");
    while script.len() + 1 + column.len() + end.len() <= public::MAX_SCRIPT_BYTES {
        script.push('+');
        script.push_str(column);
    }
    script.push_str(end);
    script
}

/// Nine subqueries in each other, on the table `o` of one row. Each one names the column of
/// the query around it, so it runs one time for each row of that query.
fn nested() -> String {
    let mut nested = String::from("(SELECT o9.a+o8.a FROM o o9)");
    for level in (1..=8).rev() {
        let around = if level == 1 {
            "y.a".to_string()
        } else {
            format!("o{}.a", level - 1)
        };
        nested = format!("(SELECT o{level}.a+{around}+{nested} FROM o o{level})");
    }
    nested
}

/// The kinds of scripts. Each kind has its candidates, each with a label and its SQL, and the
/// measurement takes the slowest one with no work limit. Each candidate has at most
/// `public::MAX_SCRIPT_BYTES` bytes.
pub fn kinds() -> Vec<(&'static str, Vec<(String, String)>)> {
    // The sizes of `t` to try, in thousands of rows.
    let sizes = || (1..=60).step_by(3);
    let each = |make: &dyn Fn(usize) -> String| -> Vec<(String, String)> {
        sizes()
            .map(|thousands| (format!("{thousands},000 rows"), make(thousands)))
            .filter(|(_, sql)| sql.len() <= public::MAX_SCRIPT_BYTES)
            .collect()
    };
    let mut with_indexes = Vec::new();
    for thousands in sizes() {
        for count in (5..=40).step_by(5) {
            let start = format!("{}{}", table(thousands), indexes(count));
            let sql = fill(&start, |number| format!("DELETE FROM t WHERE a={number};"));
            if sql.len() > start.len() {
                with_indexes.push((format!("{thousands},000 rows, {count} indexes"), sql));
            }
        }
    }
    let mut insert_indexes = Vec::new();
    for count in (5..=55).step_by(5) {
        let start = format!(
            "{}{}",
            table(0),
            indexes(count)
        );
        let sql = fill(&start, |thousand| {
            format!("INSERT INTO t SELECT a+{thousand}000,a FROM k;")
        });
        insert_indexes.push((format!("{count} indexes"), sql));
    }
    vec![
        (
            "INSERT ... SELECT: the largest table",
            vec![(String::new(), fill(&table(0), |thousand| {
                format!("INSERT INTO t SELECT a+{thousand}000,a FROM k;")
            }))],
        ),
        ("INSERT ... SELECT into a table with unique indexes", insert_indexes),
        (
            "index churn: CREATE UNIQUE INDEX and DROP INDEX",
            each(&|thousands| {
                fill(&table(thousands), |_| {
                    "CREATE UNIQUE INDEX i ON t(a);DROP INDEX i;".to_string()
                })
            }),
        ),
        (
            "index churn: CREATE INDEX and DROP INDEX",
            each(&|thousands| {
                fill(&table(thousands), |_| "CREATE INDEX i ON t(a);DROP INDEX i;".to_string())
            }),
        ),
        (
            "DELETE scans that remove no row",
            each(&|thousands| fill(&table(thousands), |_| "DELETE FROM t WHERE b<0;".to_string())),
        ),
        (
            "DELETE scans that remove one row each",
            each(&|thousands| {
                fill(&table(thousands), |number| format!("DELETE FROM t WHERE a={number};"))
            }),
        ),
        ("DELETE scans on a table with unique indexes", with_indexes),
        (
            "DELETE with a long WHERE",
            each(&|thousands| long_sum(&format!("{}DELETE FROM t WHERE ", table(thousands)), "a", "<0;")),
        ),
        (
            "BEGIN, DELETE and ROLLBACK",
            each(&|thousands| {
                fill(&table(thousands), |_| "BEGIN;DELETE FROM t;ROLLBACK;".to_string())
            }),
        ),
        (
            "BEGIN, DELETE of one row and ROLLBACK",
            each(&|thousands| {
                fill(&table(thousands), |number| {
                    format!("BEGIN;DELETE FROM t WHERE a={number};ROLLBACK;")
                })
            }),
        ),
        (
            "BEGIN and COMMIT",
            each(&|thousands| fill(&table(thousands), |_| "BEGIN;COMMIT;".to_string())),
        ),
        (
            "ORDER BY of 100,000 rows",
            vec![(
                String::new(),
                format!("{TEN}SELECT v.a FROM {FIVE} WHERE 1 ORDER BY -({NUMBER}) LIMIT 1;"),
            )],
        ),
        (
            "GROUP BY of 100,000 rows",
            vec![(
                String::new(),
                format!(
                    "{TEN}SELECT MAX({NUMBER}) FROM {FIVE} GROUP BY v.a,w.a,x.a,y.a,z.a \
                     ORDER BY 1 DESC LIMIT 1;"
                ),
            )],
        ),
        (
            "DISTINCT of 100,000 rows",
            vec![(
                String::new(),
                format!("{TEN}SELECT DISTINCT {NUMBER} FROM {FIVE} WHERE 1 ORDER BY 1 DESC LIMIT 1;"),
            )],
        ),
        (
            "GROUP BY, DISTINCT and ORDER BY of 100,000 rows",
            vec![(
                String::new(),
                format!(
                    "{TEN}SELECT DISTINCT MAX({NUMBER}) FROM {FIVE} WHERE 1 \
                     GROUP BY v.a,w.a,x.a,y.a,z.a ORDER BY 1 DESC LIMIT 1;"
                ),
            )],
        ),
        (
            "nested subqueries",
            vec![(
                String::new(),
                format!(
                    "{TEN}CREATE TABLE o(a INTEGER);INSERT INTO o VALUES(1);\
                     SELECT COUNT(*) FROM d v,d w,d x,d y WHERE {}>0;",
                    nested()
                ),
            )],
        ),
        (
            "SELECT with a long WHERE",
            vec![(
                String::new(),
                long_sum(&format!("{TEN}SELECT COUNT(*) FROM {FIVE} WHERE "), "v.a", "<0;"),
            )],
        ),
    ]
}

/// A new database with the limits of `public::LIMITS`, and the work limit `work`.
pub fn database(work: Option<u64>) -> Database {
    let mut database = Database::new();
    if let Some(limit) = public::LIMITS.row_combinations {
        database.set_row_combination_limit(limit);
    }
    if let Some(limit) = public::LIMITS.result_rows {
        database.set_result_row_limit(limit);
    }
    if let Some(limit) = work {
        database.set_work_limit(limit);
    }
    database
}

/// The time of one run of the script on the database, in milliseconds, from the start of the
/// script to the end of the drop of the database, and the answer, shortened.
fn once(sql: &str, mut database: Database) -> (f64, String) {
    let start = std::time::Instant::now();
    let result = database.execute_script(sql);
    drop(database);
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let answer = match result {
        Ok(rows) => format!("ok, {} rows", rows.len()),
        Err(error) => error.to_string().chars().take(120).collect(),
    };
    (ms, answer)
}

/// The fastest of 3 runs of `once` on a new database with the work limit `work`.
pub fn time(sql: &str, work: Option<u64>) -> (f64, String) {
    let mut best = (f64::MAX, String::new());
    for _ in 0..3 {
        let run = once(sql, database(work));
        if run.0 < best.0 {
            best = run;
        }
    }
    best
}

/// The report of the measurement: the time of `build` with no limit of result rows, and for
/// each kind its slowest candidate with no work limit: its bytes, its time, and its time with
/// each limit of `limits`, with the answers.
pub fn report(limits: &[u64]) -> String {
    let mut out = String::new();
    let mut reference = Database::new();
    if let Some(limit) = public::LIMITS.row_combinations {
        reference.set_row_combination_limit(limit);
    }
    let (ms, answer) = once(&build(), reference);
    out.push_str(&format!(
        "build a table of 100,000 rows with no limit of result rows | {} bytes | {ms:.1} ms, {answer}\n",
        build().len()
    ));
    for (kind, candidates) in kinds() {
        let mut slowest: Option<(f64, String, String)> = None;
        for (label, sql) in candidates {
            let (ms, _) = once(&sql, database(None));
            if slowest.as_ref().is_none_or(|(best, _, _)| ms > *best) {
                slowest = Some((ms, label, sql));
            }
        }
        let Some((_, label, sql)) = slowest else {
            out.push_str(&format!("{kind}: no candidate\n"));
            continue;
        };
        let (before, answer) = time(&sql, None);
        out.push_str(&format!(
            "{kind} ({label}) | {} bytes | no work limit: {before:.1} ms, {answer}\n",
            sql.len()
        ));
        for limit in limits {
            let (after, answer) = time(&sql, Some(*limit));
            out.push_str(&format!("    work limit {limit}: {after:.1} ms, {answer}\n"));
        }
        out.push_str(&format!("    sql: {sql}\n"));
    }
    out
}
