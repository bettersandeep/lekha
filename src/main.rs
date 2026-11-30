//! The command line of lekha. `lekha run` reads SQL statements from its standard input, one
//! in each line, and writes each result in a fixed text form. `README.md`, section
//! "The command line", has the protocol.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::io::{self, BufRead, BufWriter, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;

use lekha::{Database, Value};

/// The highest number of row combinations that the `SELECT`s of one database read.
const ROW_COMBINATION_LIMIT: u64 = 50_000_000;

/// The highest number of rows in the result of one `SELECT`.
const RESULT_ROW_LIMIT: usize = 100_000;

const USAGE: &str = "usage: lekha [--version | run]";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let first = args.first().and_then(|arg| arg.to_str());
    match (args.len(), first) {
        (0, _) | (1, Some("--version")) => {
            println!("lekha {}", lekha::VERSION);
            ExitCode::SUCCESS
        }
        (1, Some("run")) => {
            let input = io::stdin().lock();
            let output = BufWriter::new(io::stdout().lock());
            match run(input, output, engine_database) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("lekha: {}", error.message());
                    ExitCode::from(error.exit_code())
                }
            }
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The result of one statement: its rows, or the text of its error.
type Outcome = Result<Vec<Vec<Value>>, String>;

/// A new database of the engine with the two limits, as the function that runs one statement
/// on it.
fn engine_database() -> impl FnMut(&str) -> Outcome {
    let mut database = Database::new();
    database.set_row_combination_limit(ROW_COMBINATION_LIMIT);
    database.set_result_row_limit(RESULT_ROW_LIMIT);
    move |sql| database.execute(sql).map_err(|error| error.to_string())
}

/// The reason why `run` stopped before the end of the input.
#[derive(Debug)]
enum RunError {
    /// The input gave an error. The number is the line that was not read.
    Read(u64, io::Error),
    /// The line with this number, from 1, is not UTF-8.
    NotUtf8(u64),
    /// The output did not take the text.
    Write(io::Error),
}

/// The exit code for an input that is not UTF-8 or cannot be read. It has no other use.
const EXIT_INPUT: u8 = 1;

/// The exit code for an output that cannot be written. Code 2 is the usage error.
const EXIT_OUTPUT: u8 = 3;

impl RunError {
    fn exit_code(&self) -> u8 {
        match self {
            RunError::Read(..) | RunError::NotUtf8(_) => EXIT_INPUT,
            RunError::Write(_) => EXIT_OUTPUT,
        }
    }

    fn message(&self) -> String {
        match self {
            RunError::Read(line, error) => format!("cannot read line {line} of the input: {error}"),
            RunError::NotUtf8(line) => format!("line {line} of the input is not UTF-8"),
            RunError::Write(error) => format!("cannot write the output: {error}"),
        }
    }
}

/// The database that the statements of the input run on now.
struct Current<E> {
    execute: E,
    /// A statement of this database had a panic, so no later statement runs on it.
    panicked: bool,
}

/// Runs the protocol: reads `input` line by line and writes the result of each statement to
/// `output` before it reads the next line. `new_database` makes the function that runs one
/// statement on a new database. The tests give another one, for a panic and for a text value.
fn run<R, W, F, E>(mut input: R, mut output: W, mut new_database: F) -> Result<(), RunError>
where
    R: BufRead,
    W: Write,
    F: FnMut() -> E,
    E: FnMut(&str) -> Outcome,
{
    // `None` until the first statement of a database, so a database with no statement writes
    // no `end` line.
    let mut current: Option<Current<E>> = None;
    let mut line = Vec::new();
    let mut line_number: u64 = 0;
    let mut text = String::new();
    loop {
        line.clear();
        line_number += 1;
        let read = input
            .read_until(b'\n', &mut line)
            .map_err(|error| RunError::Read(line_number, error))?;
        if read == 0 {
            break;
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        let Ok(sql) = std::str::from_utf8(&line) else {
            return Err(RunError::NotUtf8(line_number));
        };
        let written = if sql.bytes().all(|byte| byte == b' ') {
            if current.take().is_none() {
                continue;
            }
            output.write_all(b"end\n")
        } else {
            let database = current.get_or_insert_with(|| Current {
                execute: new_database(),
                panicked: false,
            });
            write_statement(&mut output, &mut text, database, sql)
        };
        written
            .and_then(|()| output.flush())
            .map_err(RunError::Write)?;
    }
    if current.is_some() {
        output.write_all(b"end\n").map_err(RunError::Write)?;
    }
    output.flush().map_err(RunError::Write)
}

/// Writes the header line and the row lines of one statement to `output`. `line` is the
/// buffer for one output line. Each row is written before the next one is formatted, so the
/// text of a large result is never in memory as a whole.
fn write_statement<W, E>(
    output: &mut W,
    line: &mut String,
    database: &mut Current<E>,
    sql: &str,
) -> io::Result<()>
where
    W: Write,
    E: FnMut(&str) -> Outcome,
{
    if database.panicked {
        return output.write_all(b"error skipped after a panic\n");
    }
    // The database is not used again after a panic, so a state that the panic left half
    // changed is never read.
    let outcome = catch_unwind(AssertUnwindSafe(|| (database.execute)(sql)));
    let out = line;
    out.clear();
    match outcome {
        Ok(Ok(rows)) => {
            let _ = writeln!(out, "ok {}", rows.len());
            // Each row is dropped after its line, so the rows and their text do not add up.
            for row in rows {
                output.write_all(out.as_bytes())?;
                out.clear();
                for (index, value) in row.iter().enumerate() {
                    if index > 0 {
                        out.push('\t');
                    }
                    value_text(out, value);
                }
                out.push('\n');
            }
        }
        Ok(Err(error)) => {
            out.push_str("error ");
            one_line(out, &error);
            out.push('\n');
        }
        Err(payload) => {
            database.panicked = true;
            let message = if let Some(message) = payload.downcast_ref::<&str>() {
                message
            } else if let Some(message) = payload.downcast_ref::<String>() {
                message.as_str()
            } else {
                "(a panic with no text)"
            };
            out.push_str("error panic: ");
            one_line(out, message);
            out.push('\n');
        }
    }
    output.write_all(out.as_bytes())
}

/// Adds `text` to `out` with one space for each newline and each tab.
fn one_line(out: &mut String, text: &str) {
    out.extend(text.chars().map(|c| match c {
        '\n' | '\t' => ' ',
        other => other,
    }));
}

/// Adds one value to `out`: `null`, `int <decimal>`, `real <text>` or `text <hex>`.
/// The text of a real is the `{:?}` form of the `f64`, the shortest decimal form that gives
/// back the same `f64`. The hex of a text is its UTF-8 bytes, two lower-case digits for each.
fn value_text(out: &mut String, value: &Value) {
    let _ = match value {
        Value::Null => {
            out.push_str("null");
            Ok(())
        }
        Value::Integer(integer) => write!(out, "int {integer}"),
        Value::Real(real) => write!(out, "real {real:?}"),
        Value::Text(text) => {
            out.push_str("text ");
            text.bytes().try_for_each(|byte| write!(out, "{byte:02x}"))
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The output of the protocol for `input`, on databases of the engine.
    fn engine(input: &str) -> String {
        let mut output = Vec::new();
        run(input.as_bytes(), &mut output, engine_database).expect("the run ends with no error");
        String::from_utf8(output).expect("the output is UTF-8")
    }

    /// The output of the protocol for `input`, where each statement gives `outcome(sql)`.
    fn fake(input: &str, outcome: fn(&str) -> Outcome) -> String {
        let mut output = Vec::new();
        run(input.as_bytes(), &mut output, || outcome).expect("the run ends with no error");
        String::from_utf8(output).expect("the output is UTF-8")
    }

    #[test]
    fn integers() {
        assert_eq!(engine("SELECT 7\n"), "ok 1\nint 7\nend\n");
        assert_eq!(engine("SELECT -5\n"), "ok 1\nint -5\nend\n");
        assert_eq!(
            engine("SELECT -9223372036854775807 - 1\n"),
            "ok 1\nint -9223372036854775808\nend\n"
        );
    }

    #[test]
    fn reals() {
        assert_eq!(
            engine("SELECT CAST(3 AS REAL) / 2\n"),
            "ok 1\nreal 1.5\nend\n"
        );
        assert_eq!(engine("SELECT CAST(2 AS REAL)\n"), "ok 1\nreal 2.0\nend\n");
        // `{:?}` writes this number with an exponent.
        assert_eq!(
            engine("SELECT CAST(10000000000 AS REAL) * 10000000000\n"),
            "ok 1\nreal 1e20\nend\n"
        );
    }

    #[test]
    fn real_forms_that_the_engine_does_not_give_today() {
        let rows = |_: &str| -> Outcome {
            Ok(vec![vec![
                Value::Real(-0.0),
                Value::Real(1e-7),
                Value::Real(0.1 + 0.2),
                Value::Real(f64::MAX),
            ]])
        };
        assert_eq!(
            fake("x\n", rows),
            "ok 1\nreal -0.0\treal 1e-7\treal 0.30000000000000004\treal 1.7976931348623157e308\nend\n"
        );
    }

    #[test]
    fn null_and_more_than_one_value_in_a_row() {
        assert_eq!(engine("SELECT NULL\n"), "ok 1\nnull\nend\n");
        assert_eq!(
            engine("SELECT 1, NULL, CAST(1 AS REAL)\n"),
            "ok 1\nint 1\tnull\treal 1.0\nend\n"
        );
    }

    #[test]
    fn texts() {
        // The engine has no text value today, so these rows do not come from it.
        let rows = |_: &str| -> Outcome {
            Ok(vec![
                vec![Value::Text(String::new())],
                vec![
                    Value::Text("a\té".to_string()),
                    Value::Text("hi".to_string()),
                ],
                vec![Value::Text("\n".to_string()), Value::Text(String::new())],
            ])
        };
        assert_eq!(
            fake("x\n", rows),
            "ok 3\ntext \ntext 6109c3a9\ttext 6869\ntext 0a\ttext \nend\n"
        );
    }

    #[test]
    fn rows_of_a_table_and_statements_with_no_row() {
        let input = "CREATE TABLE t(a INTEGER)\nINSERT INTO t VALUES(1),(-2),(NULL)\nSELECT a, a * 2 FROM t\nSELECT a FROM t WHERE a > 5\n";
        assert_eq!(
            engine(input),
            "ok 0\nok 0\nok 3\nint 1\tint 2\nint -2\tint -4\nnull\tnull\nok 0\nend\n"
        );
    }

    #[test]
    fn an_error_is_one_header_line_and_the_next_statement_runs() {
        assert_eq!(
            engine("SELECT 1 FROM t\nSELECT 2\n"),
            "error no such table: t\nok 1\nint 2\nend\n"
        );
    }

    #[test]
    fn an_error_text_has_no_newline_and_no_tab() {
        let error = |_: &str| -> Outcome { Err("a\nb\tc\n".to_string()) };
        assert_eq!(fake("x\n", error), "error a b c \nend\n");
    }

    #[test]
    fn a_statement_is_not_split_or_changed() {
        // `execute` gets the whole line, so a `;` is its error.
        let out = engine("SELECT 1; SELECT 2\n");
        assert!(out.starts_with("error "), "{out}");
        assert_eq!(out.lines().count(), 2, "{out}");
        let echo = |sql: &str| -> Outcome { Ok(vec![vec![Value::Text(sql.to_string())]]) };
        // The bytes of `" a;\tb "` with its spaces, its `;` and its tab.
        assert_eq!(fake(" a;\tb \n", echo), "ok 1\ntext 20613b096220\nend\n");
    }

    #[test]
    fn an_empty_line_starts_a_new_database() {
        let input = "CREATE TABLE t(a INTEGER)\nINSERT INTO t VALUES(4)\nSELECT a FROM t\n\nSELECT a FROM t\n";
        assert_eq!(
            engine(input),
            "ok 0\nok 0\nok 1\nint 4\nend\nerror no such table: t\nend\n"
        );
    }

    #[test]
    fn a_line_with_only_spaces_starts_a_new_database() {
        let input = "CREATE TABLE t(a INTEGER)\n   \nSELECT a FROM t\n";
        assert_eq!(engine(input), "ok 0\nend\nerror no such table: t\nend\n");
    }

    #[test]
    fn a_database_with_no_statement_writes_nothing() {
        assert_eq!(engine(""), "");
        assert_eq!(engine("\n\n  \n"), "");
        assert_eq!(
            engine("\n\nSELECT 1\n\n\n\nSELECT 2\n\n"),
            "ok 1\nint 1\nend\nok 1\nint 2\nend\n"
        );
    }

    #[test]
    fn the_last_line_needs_no_newline() {
        assert_eq!(engine("SELECT 1"), "ok 1\nint 1\nend\n");
    }

    #[test]
    fn the_example_of_the_readme() {
        let input = "CREATE TABLE t(a INTEGER)\nINSERT INTO t VALUES(1),(-2),(NULL)\nSELECT a, CAST(a AS REAL) / 2 FROM t\nSELECT b FROM t\n\nSELECT a FROM t\n";
        let output = "ok 0\nok 0\nok 3\nint 1\treal 0.5\nint -2\treal -1.0\nnull\tnull\nerror no such column: b\nend\nerror no such table: t\nend\n";
        assert_eq!(engine(input), output);
    }

    #[test]
    fn a_panic_is_an_error_and_the_rest_of_the_database_is_skipped() {
        let outcome = |sql: &str| -> Outcome {
            match sql {
                "boom" => panic!("index out\nof\trange"),
                "boom with a string" => panic!("no {}", "luck"),
                "boom with a number" => std::panic::panic_any(7_i32),
                _ => Ok(vec![vec![Value::Integer(1)]]),
            }
        };
        assert_eq!(
            fake("a\nboom\nb\nc\n\nd\n", outcome),
            "ok 1\nint 1\nerror panic: index out of range\nerror skipped after a panic\nerror skipped after a panic\nend\nok 1\nint 1\nend\n"
        );
        assert_eq!(
            fake("boom with a string\n", outcome),
            "error panic: no luck\nend\n"
        );
        assert_eq!(
            fake("boom with a number\na\n", outcome),
            "error panic: (a panic with no text)\nerror skipped after a panic\nend\n"
        );
    }

    #[test]
    fn each_new_database_has_the_row_combination_limit() {
        let values: Vec<String> = (0..100).map(|n| format!("({n})")).collect();
        let values = values.join(",");
        let mut input = String::new();
        for table in ["a", "b", "c", "d"] {
            input.push_str(&format!("CREATE TABLE {table}(x INTEGER)\n"));
            input.push_str(&format!("INSERT INTO {table} VALUES{values}\n"));
        }
        // 100 * 100 * 100 * 100 row combinations are above the limit of 50,000,000.
        input.push_str("SELECT 1 FROM a, b, c, d\n");
        let out = engine(&input);
        assert_eq!(
            out.lines().nth(8),
            Some(
                "error too many row combinations: this SELECT reads 100000000, the statements before it read 0, and the limit is 50000000"
            ),
            "{out}"
        );
    }

    #[test]
    fn each_new_database_has_the_result_row_limit() {
        let values: Vec<String> = (0..47).map(|n| format!("({n})")).collect();
        let values = values.join(",");
        let mut input = String::new();
        for table in ["a", "b", "c"] {
            input.push_str(&format!("CREATE TABLE {table}(x INTEGER)\n"));
            input.push_str(&format!("INSERT INTO {table} VALUES{values}\n"));
        }
        // 47 * 47 * 47 = 103,823 rows are above the limit of 100,000.
        input.push_str("SELECT 1 FROM a, b, c\n");
        // The limits are those of the second database too.
        let input = format!("{input}\n{input}");
        let out = engine(&input);
        let limit: Vec<&str> = out.lines().filter(|line| line.contains("100000")).collect();
        assert_eq!(
            limit, ["error the result has more than 100000 rows"; 2],
            "{out}"
        );
        assert_eq!(out.lines().count(), 16, "{out}");
    }

    #[test]
    fn input_that_is_not_utf8_stops_the_run_with_no_end_line() {
        let mut output = Vec::new();
        let result = run(
            &b"SELECT 1\nSELECT \xff\nSELECT 2\n"[..],
            &mut output,
            engine_database,
        );
        match result {
            Err(error @ RunError::NotUtf8(2)) => {
                assert_eq!(error.message(), "line 2 of the input is not UTF-8");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(output, b"ok 1\nint 1\n");
    }

    /// An input that gives one statement and then an error.
    struct Broken(bool);

    impl io::Read for Broken {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.0 {
                return Err(io::Error::other("the disk is gone"));
            }
            self.0 = true;
            let line = b"SELECT 1\n";
            buffer[..line.len()].copy_from_slice(line);
            Ok(line.len())
        }
    }

    #[test]
    fn input_that_cannot_be_read_stops_the_run() {
        let mut output = Vec::new();
        let result = run(
            io::BufReader::new(Broken(false)),
            &mut output,
            engine_database,
        );
        match result {
            Err(error @ RunError::Read(2, _)) => {
                assert_eq!(
                    error.message(),
                    "cannot read line 2 of the input: the disk is gone"
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(output, b"ok 1\nint 1\n");
    }

    /// An output that counts its flushes, and an input that records how many flushes it saw
    /// at each read. Both share one counter.
    struct Flushes<'a>(&'a std::cell::Cell<usize>, Vec<u8>);

    impl Write for Flushes<'_> {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.1.extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }

    struct LineByLine<'a> {
        lines: std::vec::IntoIter<&'static str>,
        flushes: &'a std::cell::Cell<usize>,
        seen: &'a std::cell::RefCell<Vec<usize>>,
    }

    impl io::Read for LineByLine<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.seen.borrow_mut().push(self.flushes.get());
            let Some(line) = self.lines.next() else {
                return Ok(0);
            };
            buffer[..line.len()].copy_from_slice(line.as_bytes());
            Ok(line.len())
        }
    }

    #[test]
    fn the_result_of_a_statement_is_written_before_the_next_line_is_read() {
        let flushes = std::cell::Cell::new(0);
        let seen = std::cell::RefCell::new(Vec::new());
        let input = LineByLine {
            lines: vec!["SELECT 1\n", "SELECT 2\n", "\n", "SELECT 3\n"].into_iter(),
            flushes: &flushes,
            seen: &seen,
        };
        let mut output = Flushes(&flushes, Vec::new());
        run(io::BufReader::new(input), &mut output, engine_database).expect("no error");
        assert_eq!(
            output.1,
            b"ok 1\nint 1\nok 1\nint 2\nend\nok 1\nint 3\nend\n"
        );
        // One flush for each line before the read of the next one, and the read at the end
        // of the input comes after the flush of the last statement.
        assert_eq!(*seen.borrow(), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn an_output_that_takes_no_text_stops_the_run() {
        struct Full;
        impl Write for Full {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::Error::other("the pipe is closed"))
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let result = run(&b"SELECT 1\n"[..], Full, engine_database);
        match result {
            Err(error @ RunError::Write(_)) => {
                assert_eq!(
                    error.message(),
                    "cannot write the output: the pipe is closed"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn exit_code_1_is_only_for_the_input() {
        let read = RunError::Read(1, io::Error::other("the disk is gone"));
        assert_eq!(read.exit_code(), 1);
        assert_eq!(RunError::NotUtf8(1).exit_code(), 1);
        // Not 0, not 1 of the input and not 2 of the usage line.
        let write = RunError::Write(io::Error::other("the pipe is closed"));
        assert_eq!(write.exit_code(), 3);
    }

    /// An output that keeps the size of each write.
    struct Sizes(Vec<usize>, Vec<u8>);

    impl Write for Sizes {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.0.push(buffer.len());
            self.1.extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn each_row_of_a_result_is_written_alone() {
        let rows = |_: &str| -> Outcome {
            Ok((0..1000)
                .map(|n| vec![Value::Integer(n), Value::Text("hi".to_string())])
                .collect())
        };
        let mut output = Sizes(Vec::new(), Vec::new());
        run(&b"x\n"[..], &mut output, || rows).expect("no error");
        let expected: String = (0..1000).map(|n| format!("int {n}\ttext 6869\n")).collect();
        assert_eq!(
            String::from_utf8(output.1).expect("the output is UTF-8"),
            format!("ok 1000\n{expected}end\n")
        );
        // The header, each row and `end` are separate writes. The longest is the line of
        // row 999, `int 999\ttext 6869\n`, with 18 bytes.
        assert_eq!(output.0.len(), 1002);
        assert_eq!(output.0.iter().max(), Some(&18));
    }

    #[test]
    fn an_output_that_fails_inside_the_rows_stops_the_run() {
        /// Takes the header line and no more.
        struct OneLine(usize);
        impl Write for OneLine {
            fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
                self.0 += 1;
                if self.0 > 1 {
                    return Err(io::Error::other("the pipe is closed"));
                }
                Ok(buffer.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let result = run(&b"SELECT 1\nSELECT 2\n"[..], OneLine(0), engine_database);
        assert!(matches!(result, Err(RunError::Write(_))), "{result:?}");
    }
}
