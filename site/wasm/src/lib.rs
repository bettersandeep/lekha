//! The lekha engine as a WebAssembly module for the playground page.
//!
//! The engine crate forbids `unsafe` and has no dependency.
//! The page and the module share memory through raw pointers, and that needs `unsafe`.
//! All of that `unsafe` is in this file.
//!
//! A panic of the engine is a trap on this target, and Rust code cannot catch it.
//! `site.js` catches the trap and makes a new instance of the module.
//!
//! One run is three calls: `load`, `run` and `take_answer`. `run` runs only the statements, so
//! the page times that call alone, as the server times the script (`query_timed`).

use std::cell::RefCell;

use lekha::{Database, Value};

/// The longest SQL that `load` accepts, in bytes. `site.js` has the same limit. The engine
/// has the number for the page and the server.
const MAX_SQL: usize = lekha::PUBLIC_SQL_BYTES;

/// Gives the page `len` bytes of memory, for the SQL.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Frees memory that the page got from `alloc` or from `take_answer`.
///
/// # Safety
///
/// `ptr` and `len` are those of one buffer from `alloc` or `take_answer`, and the buffer is not
/// freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
}

type Rows = Vec<Vec<Value>>;

/// A script with its new database, which has the limits of `new_database`.
struct Script {
    database: Database,
    sql: String,
}

/// The state of the module between the three calls of one run.
enum Step {
    /// No script, or its answer was taken.
    Empty,
    /// The script did not run: the text of the error.
    Refused(String),
    /// The script is ready to run.
    Loaded(Script),
    /// The script ran. It keeps its database, so `run` frees nothing: `take_answer` does.
    Ran(Script, Result<Rows, lekha::Error>),
}

thread_local! {
    static STEP: RefCell<Step> = const { RefCell::new(Step::Empty) };
}

/// Takes the SQL in the `len` bytes at `ptr`, and makes a new database for it.
/// Returns 1 when the script is ready for `run`, and 0 when it cannot run: then
/// `take_answer` gives the error.
///
/// # Safety
///
/// `ptr` points to `len` bytes that can be read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn load(ptr: *const u8, len: usize) -> u32 {
    let sql = unsafe { std::slice::from_raw_parts(ptr, len) };
    let step = load_step(sql);
    let ready = matches!(step, Step::Loaded(_));
    STEP.set(step);
    u32::from(ready)
}

/// Runs the statements of the script of `load`, from the first to the end of the last one.
/// It builds no JSON and frees nothing, so the time of this call is the time of the script.
#[unsafe(no_mangle)]
pub extern "C" fn run() {
    let step = STEP.replace(Step::Empty);
    STEP.set(run_step(step));
}

/// Returns the answer of the last run as JSON, and frees its database.
/// The return value is `ptr << 32 | len` of a new buffer, which the page frees with `dealloc`.
#[unsafe(no_mangle)]
pub extern "C" fn take_answer() -> u64 {
    let json = answer_json(STEP.replace(Step::Empty))
        .into_bytes()
        .into_boxed_slice();
    let len = json.len() as u64;
    ((Box::into_raw(json).cast::<u8>() as u64) << 32) | len
}

/// The first call: the checks of the text, and a new database with the limits.
fn load_step(sql: &[u8]) -> Step {
    if sql.len() > MAX_SQL {
        return Step::Refused(format!("The SQL is longer than {MAX_SQL} bytes."));
    }
    let Ok(sql) = std::str::from_utf8(sql) else {
        return Step::Refused("The SQL is not UTF-8.".to_string());
    };
    Step::Loaded(Script {
        database: new_database(),
        sql: sql.to_string(),
    })
}

/// The database of one run: a new one, with the limits of the engine for the SQL of a
/// stranger, `lekha::PUBLIC_LIMITS`. The server has the same limits, so the page and the
/// server give the same answer.
fn new_database() -> Database {
    let mut database = Database::new();
    database.set_limits(lekha::PUBLIC_LIMITS);
    database
}

/// The second call: the statements of the script. Each other step stays as it is.
fn run_step(step: Step) -> Step {
    match step {
        Step::Loaded(mut script) => {
            let result = script.database.execute_script(&script.sql);
            Step::Ran(script, result)
        }
        other => other,
    }
}

/// The answer to one SQL script: `{"ok":true,"rows":[[...]]}` or `{"ok":false,"error":"..."}`.
/// The script runs on a new database, and the rows are those of its last statement.
/// Nothing is kept after the run.
/// The three steps of the page in one call, for the tests.
#[cfg(test)]
fn answer(sql: &[u8]) -> String {
    answer_json(run_step(load_step(sql)))
}

/// The third call: the JSON of the answer.
/// A value is a JSON string, so a large integer keeps each digit, and NULL is `null`.
fn answer_json(step: Step) -> String {
    let rows = match step {
        Step::Ran(script, result) => {
            // The database of the script is freed here, after the time of `run`.
            drop(script);
            match result {
                Ok(rows) => rows,
                Err(e) => return error(&e.to_string()),
            }
        }
        Step::Refused(message) => return error(&message),
        Step::Empty | Step::Loaded(_) => return error("The engine has no answer: no script ran."),
    };
    let mut json = String::from("{\"ok\":true,\"rows\":[");
    for (i, row) in rows.iter().enumerate() {
        json.push_str(if i == 0 { "[" } else { ",[" });
        for (j, value) in row.iter().enumerate() {
            if j > 0 {
                json.push(',');
            }
            match value {
                Value::Null => json.push_str("null"),
                Value::Integer(i) => quote(&mut json, &i.to_string()),
                Value::Text(s) => quote(&mut json, s),
                // The text of SQLite for `CAST ( <real> AS TEXT )`, from the engine.
                // A value that is not a finite number has no such text. The page does not guess.
                Value::Real(r) => match lekha::real_text(*r) {
                    Some(text) => quote(&mut json, &text),
                    None => return error("The page cannot show a number that is not finite."),
                },
            }
        }
        json.push(']');
    }
    json.push_str("]}");
    json
}

fn error(message: &str) -> String {
    let mut json = String::from("{\"ok\":false,\"error\":");
    quote(&mut json, message);
    json.push('}');
    json
}

/// Appends `text` as a JSON string.
fn quote(json: &mut String, text: &str) {
    json.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => json.extend(['\\', c]),
            c if c < ' ' => json.push_str(&format!("\\u{:04x}", c as u32)),
            c => json.push(c),
        }
    }
    json.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answer_is_json() {
        assert_eq!(
            answer(b"SELECT 7 / 2, 1 / 0"),
            r#"{"ok":true,"rows":[["3",null]]}"#
        );
        assert_eq!(
            answer(b"SELECT 1 FROM t"),
            r#"{"ok":false,"error":"no such table: t"}"#
        );
        assert_eq!(
            answer(b"\xff"),
            r#"{"ok":false,"error":"The SQL is not UTF-8."}"#
        );
    }

    /// `CREATE TABLE <name>(a INTEGER); INSERT INTO <name> VALUES ...; ` with `rows` rows.
    fn table(name: &str, rows: usize) -> String {
        let values: Vec<String> = (0..rows).map(|row| format!("({row})")).collect();
        format!(
            "CREATE TABLE {name}(a INTEGER); INSERT INTO {name} VALUES{}; ",
            values.join(",")
        )
    }

    // The rows are the answer of SQLite 3.46.1 for the same statements.
    #[test]
    fn answer_of_a_script_with_a_table() {
        let script = b"CREATE TABLE t(a INTEGER, b INTEGER);\n\
                       INSERT INTO t VALUES(1, 10), (2, 20), (3, 30);\n\
                       SELECT a, b FROM t WHERE b > 10;";
        assert_eq!(
            answer(script),
            r#"{"ok":true,"rows":[["2","20"],["3","30"]]}"#
        );
        assert_eq!(
            answer(b"SELECT 1; CREATE TABLE t(a INTEGER)"),
            r#"{"ok":true,"rows":[]}"#
        );
        // Nothing is kept after a run: the table of the script above is gone.
        assert_eq!(
            answer(b"SELECT a FROM t"),
            r#"{"ok":false,"error":"no such table: t"}"#
        );
        // The error names the statement when the script has more than one.
        assert_eq!(
            answer(b"CREATE TABLE t(a INTEGER); SELECT b FROM t; SELECT 1"),
            r#"{"ok":false,"error":"statement 2: no such column: b"}"#
        );
        assert_eq!(
            answer(b";"),
            r#"{"ok":false,"error":"the script has no statement"}"#
        );
    }

    /// One run has one budget of row combinations for all its `SELECT`s.
    #[test]
    fn two_selects_of_60000_row_combinations_in_one_run_are_an_error() {
        // 10 * 10 * 10 * 10 * 6 row combinations, and no row in the result.
        let select = "SELECT 1 FROM d, d, d, d, s WHERE 0";
        let tables = format!("{}{}", table("d", 10), table("s", 6));
        assert_eq!(
            answer(format!("{tables}{select}; SELECT 5").as_bytes()),
            r#"{"ok":true,"rows":[["5"]]}"#
        );
        assert_eq!(
            answer(format!("{tables}{select}; {select}; SELECT 5").as_bytes()),
            concat!(
                r#"{"ok":false,"error":"statement 6: too many row combinations: "#,
                r#"this SELECT reads 60000, the statements before it read 60000, "#,
                r#"and the limit is 100000"}"#
            )
        );
        // 100,000 row combinations in one SELECT work.
        let most = format!("{}SELECT 1 FROM d, d, d, d, d WHERE 0", table("d", 10));
        assert_eq!(answer(most.as_bytes()), r#"{"ok":true,"rows":[]}"#);
    }

    #[test]
    fn answer_with_more_than_1000_rows_is_an_error() {
        // 10 * 10 * 10 rows are an answer.
        let most = format!("{}SELECT 1 FROM d, d, d", table("d", 10));
        assert_eq!(
            answer(most.as_bytes()),
            format!(
                r#"{{"ok":true,"rows":[{}]}}"#,
                vec![r#"["1"]"#; 1000].join(",")
            )
        );
        // 7 * 11 * 13 rows are 1,001 rows.
        let tables = format!("{}{}{}", table("p", 7), table("q", 11), table("r", 13));
        assert_eq!(
            answer(format!("{tables}SELECT 1 FROM p, q, r").as_bytes()),
            r#"{"ok":false,"error":"statement 7: the result has more than 1000 rows"}"#
        );
    }

    /// The parts of `text` that are between `start` and the next `end`.
    fn between<'a>(text: &'a str, start: &str, end: &str) -> Vec<&'a str> {
        text.split(start)
            .skip(1)
            .map(|rest| rest.split(end).next().unwrap_or(rest))
            .collect()
    }

    /// The heading of the list of examples that are not built yet.
    const NOT_BUILT: &str = "<h3>Not built yet: these give a clear error, never a guess</h3>";

    /// The two lists of examples of the page: "Examples that work" and the list that is not
    /// built yet. Each one runs to the end of its `<ul>`.
    fn lists(page: &str) -> (&str, &str) {
        let (_, after) = page.split_once("<h3>Examples that work</h3>").unwrap();
        let (works, after) = after.split_once(NOT_BUILT).unwrap();
        let (not_built, _) = after.split_once("</ul>").unwrap();
        (works, not_built)
    }

    /// The examples of one list: the name and the SQL of each one, with `&lt;` and `&gt;`
    /// as `<` and `>`. Each item of the list must have this form.
    fn examples(list: &str) -> Vec<(String, String)> {
        let unescape = |text: &str| text.replace("&lt;", "<").replace("&gt;", ">");
        let items: Vec<(String, String)> =
            between(list, "<li><span class=\"name\">", "</button></li>")
                .into_iter()
                .map(|item| {
                    let (name, sql) = item.split_once("</span><button type=\"button\">").unwrap();
                    (unescape(name), unescape(sql))
                })
                .collect();
        assert_eq!(items.len(), list.matches("<li>").count());
        items
    }

    /// Each example that the page says works gives the rows of SQLite, and each other one an
    /// error. No JavaScript runs in this test: it reads the text of the page.
    /// The rows are the answer of SQLite 3.46.1 for the statements of each example, one by
    /// one in a new database (`yt sqlite`, 1 Dec 2026).
    #[test]
    fn examples_of_the_page() {
        let page = include_str!("../../index.html");
        // The box holds a script, and has room for 6 lines.
        assert!(page.contains("<textarea id=\"sql\" rows=\"6\" "));
        let (works, not_built) = lists(page);
        let expected = [
            ("Group, count and sort", r#"[["2","1","5"],["1","2","30"]]"#),
            (
                "Make a table and filter it with WHERE",
                r#"[["2","20"],["3","30"]]"#,
            ),
            ("Sort and keep the first rows", r#"[["4"],["3"]]"#),
            ("Join two tables", r#"[["1","10"],["2","20"],["2","30"]]"#),
            ("Find rows with a subquery", r#"[["2"],["3"]]"#),
            (
                "Choose a value with CASE",
                r#"[["5","1"],["50","2"],["500","3"]]"#,
            ),
            ("Division by zero gives NULL, as in SQLite", "[[null,null]]"),
            (
                "Integer division drops the fraction, as in SQLite",
                r#"[["3","-3","1"]]"#,
            ),
            ("A comparison with NULL gives NULL", r#"[[null,"1","1"]]"#),
            ("Undo with ROLLBACK", r#"[["1"]]"#),
        ];
        let works = examples(works);
        assert_eq!(works.len(), expected.len());
        for ((name, sql), (expected_name, rows)) in works.iter().zip(expected) {
            assert_eq!(name, expected_name);
            assert_eq!(
                answer(sql.as_bytes()),
                format!(r#"{{"ok":true,"rows":{rows}}}"#),
                "{sql}"
            );
        }
        // The first example has a table, `GROUP BY`, `ORDER BY` and `LIMIT`.
        assert_eq!(
            works[0].1,
            "CREATE TABLE t(a INTEGER, b INTEGER); INSERT INTO t VALUES(1, 10), (1, 20), (2, 5); \
             SELECT a, count(*), sum(b) FROM t GROUP BY a ORDER BY a DESC LIMIT 10"
        );
        // On load, the box holds the first example that works.
        assert_eq!(
            between(page, "autocomplete=\"off\">", "</textarea>"),
            [works[0].1.as_str()]
        );
        // SQLite 3.46.1 gives 4 for the first one, the row 1, 1 for the second one, and no row
        // and no error for the third one.
        let not_built: Vec<String> = examples(not_built)
            .into_iter()
            .map(|(_, sql)| sql)
            .collect();
        assert_eq!(
            not_built,
            [
                "SELECT 1 << 2",
                "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); \
                 SELECT * FROM t JOIN t AS u ON t.a = u.a",
                "SAVEPOINT s"
            ]
        );
        for sql in not_built {
            assert!(
                answer(sql.as_bytes()).starts_with(r#"{"ok":false"#),
                "{sql}"
            );
        }
    }

    /// The example of the page with a transaction. SQLite 3.46.1 gives the count 1: the
    /// `ROLLBACK` undoes the two rows of the transaction. The section `mod transaction` of
    /// `docs/sqlite-measurements.md` has the measurement.
    #[test]
    fn example_of_the_page_with_a_transaction() {
        let page = include_str!("../../index.html");
        let (works, _) = lists(page);
        let sql = "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); BEGIN; \
                   INSERT INTO t VALUES(2), (3); ROLLBACK; SELECT count(*) FROM t";
        let examples = examples(works);
        assert_eq!(
            examples.last(),
            Some(&("Undo with ROLLBACK".to_string(), sql.to_string()))
        );
        assert_eq!(answer(sql.as_bytes()), r#"{"ok":true,"rows":[["1"]]}"#);
        assert_eq!(
            answer(b"SAVEPOINT s"),
            r#"{"ok":false,"error":"unsupported syntax at Word(\"SAVEPOINT\")"}"#
        );
    }

    // Each text is the answer of SQLite 3.46.1 for `SELECT CAST(<expr> AS TEXT)`.
    #[test]
    fn answer_has_the_text_of_sqlite_for_a_real_value() {
        assert_eq!(
            answer(
                b"SELECT CAST(1 AS REAL), CAST(7 AS REAL) / 2, - CAST(7 AS REAL) / 2, AVG(3), \
                  CAST(1 AS REAL) / 3, CAST(9223372036854775807 AS REAL), \
                  CAST(1 AS REAL) / 100000, 0 * - CAST(1 AS REAL), CAST(NULL AS REAL), \
                  CAST(999999999999999 AS REAL), CAST(1000000000000000 AS REAL), \
                  CAST(1000000000000025 AS REAL), CAST(1 AS REAL) / 10000"
            ),
            concat!(
                r#"{"ok":true,"rows":[["1.0","3.5","-3.5","3.0","0.333333333333333","#,
                r#""9.22337203685478e+18","1.0e-05","0.0",null,"999999999999999.0","#,
                r#""1.0e+15","1.00000000000003e+15","0.0001"]]}"#
            )
        );
        // The example of the page with a real value.
        assert_eq!(
            answer(b"SELECT AVG(7), CAST(7 AS REAL) / 2, CAST(1 AS REAL) / 3"),
            r#"{"ok":true,"rows":[["7.0","3.5","0.333333333333333"]]}"#
        );
        // The real literal `1.` is not built, and a result that is not finite is an error.
        assert_eq!(
            answer(b"SELECT 1."),
            r#"{"ok":false,"error":"unsupported character at byte 8"}"#
        );
        let seventeen = ["CAST(9223372036854775807 AS REAL)"; 17].join(" * ");
        assert_eq!(
            answer(format!("SELECT {seventeen}").as_bytes()),
            r#"{"ok":false,"error":"the result is not a finite number"}"#
        );
    }

    #[test]
    fn answer_has_a_size_limit() {
        let long = format!("SELECT {}", " ".repeat(MAX_SQL));
        assert_eq!(
            answer(long.as_bytes()),
            r#"{"ok":false,"error":"The SQL is longer than 2000 bytes."}"#
        );
        let sql = format!("SELECT 1{}", " ".repeat(MAX_SQL - 8));
        assert_eq!(answer(sql.as_bytes()), r#"{"ok":true,"rows":[["1"]]}"#);
    }

    /// `run`, the call that the page times, runs the statements and builds no JSON: after it,
    /// the module holds the rows, and only `take_answer` writes their JSON. A text that cannot
    /// run does not run, and `load` says so.
    #[test]
    fn run_runs_the_script_and_builds_no_json() {
        let sql = b"CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1), (2); SELECT a FROM t";
        // The steps as the exports do them, without a raw pointer.
        STEP.set(load_step(sql));
        assert!(STEP.with_borrow(|step| matches!(step, Step::Loaded(_))));
        run();
        STEP.with_borrow(|step| match step {
            Step::Ran(_, Ok(rows)) => {
                assert_eq!(rows, &[vec![Value::Integer(1)], vec![Value::Integer(2)]]);
            }
            _ => panic!("run did not leave the rows of the script"),
        });
        assert_eq!(
            answer_json(STEP.replace(Step::Empty)),
            r#"{"ok":true,"rows":[["1"],["2"]]}"#
        );
        // An error of the script is kept as the error of the engine. Its text is JSON work.
        STEP.set(load_step(b"SELECT 1 FROM t"));
        run();
        assert!(STEP.with_borrow(|step| matches!(step, Step::Ran(_, Err(_)))));
        assert_eq!(
            answer_json(STEP.replace(Step::Empty)),
            r#"{"ok":false,"error":"no such table: t"}"#
        );
        // A text that is not UTF-8 is refused at `load`, and `run` does not change that.
        STEP.set(load_step(b"\xff"));
        run();
        assert!(STEP.with_borrow(|step| matches!(step, Step::Refused(_))));
        // Without `load`, there is no answer, and the page gets an error and not a guess.
        assert_eq!(
            answer_json(Step::Empty),
            r#"{"ok":false,"error":"The engine has no answer: no script ran."}"#
        );
    }

    #[test]
    fn quote_escapes() {
        let mut json = String::new();
        quote(&mut json, "a\"b\\c\nd\u{e9}");
        assert_eq!(json, "\"a\\\"b\\\\c\\u000ad\u{e9}\"");
    }

    // Ticket #218: the page takes each of its limits from the engine, as the server does, so
    // the two cannot differ.
    #[test]
    fn database_of_a_run_has_the_limits_of_the_engine() {
        assert_eq!(new_database().limits(), lekha::PUBLIC_LIMITS);
        assert_eq!(MAX_SQL, lekha::PUBLIC_SQL_BYTES);
        STEP.set(load_step(b"SELECT 1"));
        STEP.with_borrow(|step| match step {
            Step::Loaded(script) => assert_eq!(script.database.limits(), lekha::PUBLIC_LIMITS),
            _ => panic!("load made no database"),
        });
        STEP.set(Step::Empty);
    }

    // Ticket #218: a `WHERE` of 2,000 bytes on 100,000 row combinations is within the limit of
    // row combinations, and its work is the rows times the size of the `WHERE`. The work limit
    // ends it.
    #[test]
    fn long_where_on_100000_row_combinations_ends_with_the_work_limit() {
        let start = format!(
            "{}SELECT count(*) FROM d, d AS e, d AS f, d AS g, d AS h WHERE d.a",
            table("d", 10)
        );
        let sql = format!(
            "{start}{} > 0",
            "+d.a".repeat((MAX_SQL - start.len() - 4) / 4)
        );
        assert!(
            sql.len() <= MAX_SQL && sql.len() > MAX_SQL - 8,
            "{}",
            sql.len()
        );
        let answer = answer(sql.as_bytes());
        assert!(
            answer.starts_with(r#"{"ok":false,"error":"statement 3: too much work: "#),
            "{answer}"
        );
        let limit = lekha::PUBLIC_LIMITS.work.unwrap_or_default();
        assert!(answer.ends_with(&format!("{limit} units\"}}")), "{answer}");
    }
}
