//! Runs the sqllogictest files under `tests/slt/` against the engine.
//!
//! Prints one line for each file: `slt: <file> <passed>/<applicable>`.
//! `tests/slt/baseline.txt` holds the exact pass count of each file.
//! Set `SLT_FAILURES=<n>` to print the first n records that fail in each file.
//! Set `SLT_MAP=<path>` to write one line for each applicable record to that file:
//! `<file>\t<line>\tP` for a record that passes, and `F` for one that fails.
//! Set `SLT_DIR=<folder>` to run the files of that folder instead, such as the whole suite,
//! and compare with the file that `SLT_BASELINE` names. In this mode a file that does not
//! parse prints `slt-unparsed: <file>: <error>`, counts as 0 passed, and the run goes on.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::{env, fs};

use lekha::{Database, Value};

/// The database name that `skipif` and `onlyif` lines are compared with.
const IDENTITY: &str = "sqlite";

type Rows = Vec<Vec<Value>>;

/// The type of one result column.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Type {
    Integer,
    Real,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sort {
    None,
    Row,
    Value,
}

/// The expected result of a query record.
#[derive(Debug, PartialEq)]
enum Expected {
    /// One string for each value.
    Values(Vec<String>),
    /// `<count> values hashing to <md5>`: the file gives only the number of values and their md5.
    Hash { count: usize, md5: String },
}

#[derive(Debug, PartialEq)]
enum Kind {
    /// `ok` is true for `statement ok` and false for `statement error`.
    Statement { ok: bool },
    Query {
        types: Vec<Type>,
        sort: Sort,
        expected: Expected,
    },
}

#[derive(Debug, PartialEq)]
struct Record {
    /// The line number of the record header.
    line: usize,
    sql: String,
    kind: Kind,
}

/// Reads `<N> values hashing to <md5>`. Returns `None` for each line that is not of this form.
/// The md5 is 32 hex characters in lower case, as `md5` writes it.
/// A line of this form with another hash or with no count is an error: such a record can never pass.
fn parse_hash(line: &str) -> Result<Option<Expected>, String> {
    match line.split(' ').collect::<Vec<_>>()[..] {
        [count, "values", "hashing", "to", hash] => {
            let lower_hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
            match count.parse() {
                Ok(count) if hash.len() == 32 && hash.bytes().all(lower_hex) => {
                    Ok(Some(Expected::Hash {
                        count,
                        md5: hash.to_string(),
                    }))
                }
                _ => Err(format!("not a count and an md5 in lower case: {line}")),
            }
        }
        _ => Ok(None),
    }
}

/// The shift of each step, by round. RFC 1321, section 3.4 and appendix A.3 (`S11` to `S44`).
const MD5_SHIFTS: [[u32; 4]; 4] = [
    [7, 12, 17, 22],
    [5, 9, 14, 20],
    [4, 11, 16, 23],
    [6, 10, 15, 21],
];

/// The table `T[1..64]` of RFC 1321, section 3.4: `T[i]` is the integer part of
/// `4294967296 * abs(sin(i))`, with `i` in radians. The values are those of appendix A.3.
const MD5_T: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

/// The md5 digest of `input` as 32 hex characters in lower case. Written from RFC 1321.
fn md5(input: &[u8]) -> String {
    // Section 3.1: one bit 1, then bits 0 until the length is 56 bytes modulo 64.
    let mut message = input.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    // Section 3.2: the length in bits before the padding, as 64 bits, low-order byte first.
    message.extend_from_slice(&(input.len() as u64).wrapping_mul(8).to_le_bytes());
    // Section 3.3: the start values of A, B, C and D.
    let mut state: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    // Section 3.4: each block of 16 words, low-order byte first, goes through 4 rounds of 16 steps.
    for block in message.chunks_exact(64) {
        let mut x = [0u32; 16];
        for (word, bytes) in x.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        let [mut a, mut b, mut c, mut d] = state;
        for step in 0..64 {
            // The functions F, G, H and I, and the word of the block that each step uses.
            let (f, k) = match step / 16 {
                0 => ((b & c) | (!b & d), step),
                1 => ((b & d) | (c & !d), (5 * step + 1) % 16),
                2 => (b ^ c ^ d, (3 * step + 5) % 16),
                _ => (c ^ (b | !d), (7 * step) % 16),
            };
            // a = b + ((a + f + X[k] + T[i]) <<< s), and then the four registers rotate.
            let sum = a
                .wrapping_add(f)
                .wrapping_add(x[k])
                .wrapping_add(MD5_T[step]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(sum.rotate_left(MD5_SHIFTS[step / 16][step % 4]));
        }
        for (word, add) in state.iter_mut().zip([a, b, c, d]) {
            *word = word.wrapping_add(add);
        }
    }
    // Section 3.5: the output is A, B, C, D, each with the low-order byte first.
    state
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The md5 that a test file gives for a list of values: the md5 of the text of each value
/// with one `\n` after it. `FORMAT.wiki` says only "an MD5 hash of all values". The newline
/// is measured: issue #73 computed this for the 1,365 hash records of
/// `random/select/slt_good_0.test` with SQLite 3.49.1, and each hash was equal.
fn hash_values(values: &[String]) -> String {
    let mut text = String::new();
    for value in values {
        text.push_str(value);
        text.push('\n');
    }
    md5(text.as_bytes())
}

/// Parses a test file and returns the records that apply to us.
/// Each record is parsed, also a record that a condition skips.
/// Returns an error for input that it does not understand.
fn parse(text: &str) -> Result<Vec<Record>, String> {
    let mut records = Vec::new();
    // Comment lines are removed before the records are read, as the format document says.
    // A comment line is not a blank line, so it does not end a record.
    // Known limit: an expected value that starts with `#` is removed too.
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l))
        .filter(|(_, l)| !l.starts_with('#'))
        .peekable();
    loop {
        // Blank lines and conditions come before the record header.
        let mut conditioned = false;
        let mut skip = false;
        let (line, header) = loop {
            let Some((line, text)) = lines.next() else {
                if conditioned {
                    return Err("end of file after a condition".to_string());
                }
                return Ok(records);
            };
            let words: Vec<&str> = text.split_whitespace().collect();
            match words[..] {
                [] if conditioned => {
                    return Err(format!("line {line}: blank line after a condition"));
                }
                [] => {}
                ["skipif", db, ..] => {
                    skip |= db == IDENTITY;
                    conditioned = true;
                }
                ["onlyif", db, ..] => {
                    skip |= db != IDENTITY;
                    conditioned = true;
                }
                _ => break (line, words),
            }
        };
        // The record continues to the next blank line.
        let mut body = Vec::new();
        while let Some((_, text)) = lines.next_if(|(_, text)| !text.trim().is_empty()) {
            body.push(text);
        }
        let (sql, kind) = match header[..] {
            ["hash-threshold", n] if body.is_empty() && n.parse::<u64>().is_ok() => continue,
            ["halt"] if body.is_empty() && skip => continue,
            ["halt"] if body.is_empty() => return Ok(records),
            ["statement", "ok"] => (&body[..], Kind::Statement { ok: true }),
            ["statement", "error"] => (&body[..], Kind::Statement { ok: false }),
            ["query", types, ref rest @ ..] if rest.len() <= 2 => {
                let types = types
                    .chars()
                    .map(|c| match c {
                        'I' => Ok(Type::Integer),
                        'R' => Ok(Type::Real),
                        'T' => Ok(Type::Text),
                        _ => Err(format!("line {line}: unknown column type {c}")),
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                // The word after the sort mode is a label. It has no effect here.
                let sort = match rest.first().copied() {
                    None | Some("nosort") => Sort::None,
                    Some("rowsort") => Sort::Row,
                    Some("valuesort") => Sort::Value,
                    Some(other) => return Err(format!("line {line}: unknown sort mode {other}")),
                };
                // Without a `----` line the whole body is SQL and the expected result is empty.
                let split = body.iter().position(|l| *l == "----").unwrap_or(body.len());
                let values = body.get(split + 1..).unwrap_or_default();
                let hash = match values {
                    [one] => parse_hash(one).map_err(|e| format!("line {line}: {e}"))?,
                    _ => None,
                };
                let expected = if let Some(hash) = hash {
                    hash
                } else if values.len() % types.len() != 0 {
                    return Err(format!(
                        "line {line}: {} expected values do not fill rows of {} columns",
                        values.len(),
                        types.len()
                    ));
                } else {
                    Expected::Values(values.iter().map(|v| v.to_string()).collect())
                };
                let kind = Kind::Query {
                    types,
                    sort,
                    expected,
                };
                (&body[..split], kind)
            }
            _ => {
                return Err(format!(
                    "line {line}: cannot understand this record: {}",
                    header.join(" ")
                ));
            }
        };
        if sql.is_empty() {
            return Err(format!("line {line}: record without SQL"));
        }
        if !skip {
            records.push(Record {
                line,
                sql: sql.join("\n"),
                kind,
            });
        }
    }
}

/// Renders a value the way the test files write it.
/// Returns `None` when the value does not fit the column type.
fn render(value: &Value, ty: Type) -> Option<String> {
    const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;
    match (ty, value) {
        (_, Value::Null) => Some("NULL".to_string()),
        (Type::Integer | Type::Text, Value::Integer(i)) => Some(i.to_string()),
        // Truncate toward zero. A real outside the i64 range has no rendering.
        (Type::Integer, Value::Real(r)) => {
            (r.trunc() >= -TWO_POW_63 && r.trunc() < TWO_POW_63).then(|| (*r as i64).to_string())
        }
        (Type::Real, Value::Integer(i)) => Some(format!("{:.3}", *i as f64)),
        (Type::Real, Value::Real(r)) => Some(format!("{r:.3}")),
        (Type::Text, Value::Text(s)) if s.is_empty() => Some("(empty)".to_string()),
        // A byte outside printable ASCII becomes `@`, as in the C program with `isprint`.
        // The C program works on bytes, so a non-ASCII char gives one `@` for each UTF-8 byte.
        (Type::Text, Value::Text(s)) => Some(
            s.bytes()
                .map(|b| {
                    if (0x20..=0x7e).contains(&b) {
                        b as char
                    } else {
                        '@'
                    }
                })
                .collect(),
        ),
        (Type::Integer | Type::Real, Value::Text(_)) | (Type::Text, Value::Real(_)) => None,
    }
}

/// Compares result rows with the expected result.
/// The error says what the engine returned.
/// For a hash it has the count and the md5 that the harness computed from the rows.
fn compare(rows: &Rows, types: &[Type], sort: Sort, expected: &Expected) -> Result<(), String> {
    let mut rendered = Vec::new();
    for row in rows {
        if row.len() != types.len() {
            return Err(format!(
                "a row of {} values for {} columns",
                row.len(),
                types.len()
            ));
        }
        let mut cells = Vec::new();
        for (value, ty) in row.iter().zip(types) {
            let Some(cell) = render(value, *ty) else {
                return Err(format!("{value:?} in a column of type {ty:?}"));
            };
            cells.push(cell);
        }
        rendered.push(cells);
    }
    if sort == Sort::Row {
        rendered.sort();
    }
    let mut got = rendered.concat();
    if sort == Sort::Value {
        got.sort();
    }
    // The sort mode is applied before the values are compared or hashed.
    match expected {
        Expected::Values(values) if got == *values => Ok(()),
        Expected::Values(_) => Err(got.join(", ")),
        Expected::Hash { count, md5 } => {
            let hash = hash_values(&got);
            if got.len() == *count && hash == *md5 {
                Ok(())
            } else {
                Err(format!("{} values hashing to {hash}", got.len()))
            }
        }
    }
}

thread_local! {
    /// True while this thread is inside an engine call.
    static IN_ENGINE: Cell<bool> = const { Cell::new(false) };
}

/// Stops the default panic print for panics inside an engine call.
/// Other panics, such as a failed assert, print as usual.
fn quiet_engine_panics() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !IN_ENGINE.get() {
                default(info);
            }
        }));
    });
}

/// Runs one record. `Ok` is a pass. `Err` says what the engine did.
fn run(
    record: &Record,
    execute: &mut dyn FnMut(&str) -> Result<Rows, String>,
) -> Result<(), String> {
    quiet_engine_panics();
    IN_ENGINE.set(true);
    let result = panic::catch_unwind(AssertUnwindSafe(|| execute(&record.sql)));
    IN_ENGINE.set(false);
    // A panic fails each kind of record, also `statement error`.
    let result = result.map_err(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("no message");
        format!("panic: {message}")
    })?;
    match (&record.kind, result) {
        (Kind::Statement { ok: true }, Ok(_)) | (Kind::Statement { ok: false }, Err(_)) => Ok(()),
        (Kind::Statement { ok: false }, Ok(_)) => Err("no error".to_string()),
        (
            Kind::Query {
                types,
                sort,
                expected,
            },
            Ok(rows),
        ) => compare(&rows, types, *sort, expected),
        (_, Err(error)) => Err(format!("error: {error}")),
    }
}

/// Checks the measured pass counts against the text of the baseline file `name`.
/// Returns one message for each problem.
fn check_baseline(measured: &BTreeMap<String, usize>, baseline: &str, name: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    for line in baseline.lines() {
        let entry = line
            .rsplit_once(' ')
            .and_then(|(file, passed)| Some((file, passed.parse::<usize>().ok()?)));
        match entry {
            None => errors.push(format!("baseline: cannot understand the line: {line}")),
            Some((file, _)) if !seen.insert(file) => {
                errors.push(format!("baseline: more than one line for {file}"));
            }
            Some((file, want)) => match measured.get(file) {
                None => errors.push(format!("baseline: {file} is not a test file")),
                Some(got) if *got != want => errors.push(format!(
                    "{file}: {got} records pass, but the baseline says {want}. \
                     Set the number in {name} to exactly {got}."
                )),
                Some(_) => {}
            },
        }
    }
    for file in measured.keys() {
        if !seen.contains(file.as_str()) {
            errors.push(format!("baseline: no line for {file}"));
        }
    }
    errors
}

/// One line of the `SLT_MAP` file. `line` is the line number of the record header.
fn map_line(file: &str, line: usize, passed: bool) -> String {
    let mark = if passed { 'P' } else { 'F' };
    format!("{file}\t{line}\t{mark}\n")
}

/// Collects the `*.test` files under `dir`, with paths relative to the first `dir`.
fn find_tests(dir: &Path, prefix: &str, files: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if entry.path().is_dir() {
            find_tests(&entry.path(), &format!("{prefix}{name}/"), files);
        } else if name.ends_with(".test") {
            files.push(format!("{prefix}{name}"));
        }
    }
}

#[test]
fn slt() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let suite = env::var_os("SLT_DIR");
    // A relative SLT_BASELINE is a path in the crate, such as `tests/slt/fullsuite.txt`.
    let (root, baseline_name) = match &suite {
        Some(dir) => (
            PathBuf::from(dir),
            env::var("SLT_BASELINE").expect("SLT_DIR needs SLT_BASELINE"),
        ),
        None => (
            crate_dir.join("tests/slt"),
            "tests/slt/baseline.txt".to_string(),
        ),
    };
    let show: usize = match env::var("SLT_FAILURES") {
        Ok(n) => n.parse().expect("SLT_FAILURES must be a number"),
        Err(env::VarError::NotPresent) => 0,
        Err(error) => panic!("SLT_FAILURES: {error}"),
    };
    let mut files = Vec::new();
    find_tests(&root, "", &mut files);
    files.sort();
    assert!(!files.is_empty(), "no test files under {}", root.display());

    let mut measured = BTreeMap::new();
    let mut map = String::new();
    let (mut total, mut total_applicable) = (0, 0);
    for file in files {
        let text = fs::read_to_string(root.join(&file)).unwrap();
        let records = match parse(&text) {
            Ok(records) => records,
            Err(error) if suite.is_some() => {
                println!("slt-unparsed: {file}: {error}");
                measured.insert(file, 0);
                continue;
            }
            Err(error) => panic!("{file}: {error}"),
        };
        let mut db = Database::new();
        // One query of `select5.test` reads 10 to the power 64 row combinations (#125).
        // The limit makes that query an error, so that the run of each file ends.
        db.set_row_combination_limit(2_000_000_000);
        let mut passed = 0;
        let mut shown = 0;
        for record in &records {
            let result = run(record, &mut |sql| {
                db.execute(sql).map_err(|e| e.to_string())
            });
            map.push_str(&map_line(&file, record.line, result.is_ok()));
            match result {
                Ok(()) => passed += 1,
                Err(got) if shown < show => {
                    shown += 1;
                    let expected = match &record.kind {
                        Kind::Statement { ok: true } => "ok".to_string(),
                        Kind::Statement { ok: false } => "an error".to_string(),
                        Kind::Query {
                            expected: Expected::Hash { count, md5 },
                            ..
                        } => format!("{count} values hashing to {md5}"),
                        Kind::Query {
                            expected: Expected::Values(values),
                            ..
                        } => values.join(", "),
                    };
                    println!(
                        "FAIL {file}:{}\n  sql: {}\n  expected: {expected}\n  got: {got}",
                        record.line, record.sql
                    );
                }
                Err(_) => {}
            }
        }
        println!("slt: {file} {passed}/{}", records.len());
        total += passed;
        total_applicable += records.len();
        measured.insert(file, passed);
    }
    println!("slt total: {total}/{total_applicable}");
    if let Some(path) = env::var_os("SLT_MAP") {
        fs::write(path, map).unwrap();
    }

    let baseline = fs::read_to_string(crate_dir.join(&baseline_name)).unwrap();
    let errors = check_baseline(&measured, &baseline, &baseline_name);
    assert!(errors.is_empty(), "\n{}", errors.join("\n"));
}

fn query(types: Vec<Type>, sort: Sort, expected: &[&str]) -> Kind {
    Kind::Query {
        types,
        sort,
        expected: Expected::Values(expected.iter().map(|v| v.to_string()).collect()),
    }
}

#[test]
fn md5_gives_the_digests_of_rfc_1321() {
    // The test suite of RFC 1321, appendix A.5.
    let suite = [
        ("", "d41d8cd98f00b204e9800998ecf8427e"),
        ("a", "0cc175b9c0f1b6a831c399e269772661"),
        ("abc", "900150983cd24fb0d6963f7d28e17f72"),
        ("message digest", "f96b697d7cb7938d525a2f31aaf161d0"),
        (
            "abcdefghijklmnopqrstuvwxyz",
            "c3fcd3d76192e4007dfb496cca67e13b",
        ),
        (
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789",
            "d174ab98d277d9f5a5611c2c9f419d9f",
        ),
        (
            "12345678901234567890123456789012345678901234567890123456789012345678901234567890",
            "57edf4a22be3c955ac49da2e2107b67a",
        ),
    ];
    for (input, want) in suite {
        assert_eq!(md5(input.as_bytes()), want, "{input:?}");
    }
    // The edges of the padding: the letter `a` repeated.
    // Issue #73 measured these digests with Python's `hashlib`.
    let edges = [
        (55, "ef1772b6dff9a122358552954ad0df65"),
        (56, "3b0c8ac703f828b04c6c197006d17218"),
        (63, "b06521f39153d618550606be297466d5"),
        (64, "014842d480b571495a4a0363793f7367"),
        (65, "c743a45e0d2e6a95cb859adae0248435"),
    ];
    for (length, want) in edges {
        assert_eq!(md5("a".repeat(length).as_bytes()), want, "{length} bytes");
    }
    // `SELECT DISTINCT * FROM tab1 AS cor0` with `query III rowsort` in
    // `random/select/slt_good_0.test`: the nine values in order after the sort.
    let values = ["3", "26", "54", "64", "10", "57", "80", "13", "96"].map(String::from);
    assert_eq!(hash_values(&values), "8d6692e6d41505c3ad42d919bd9ecd0d");
}

#[test]
fn hash_is_taken_after_the_sort_mode() {
    let int = Value::Integer;
    let sorted = vec![
        vec![int(3), int(26), int(54)],
        vec![int(64), int(10), int(57)],
        vec![int(80), int(13), int(96)],
    ];
    let other_order = vec![sorted[2].clone(), sorted[0].clone(), sorted[1].clone()];
    let types = [Type::Integer; 3];
    let hash = |count| Expected::Hash {
        count,
        md5: "8d6692e6d41505c3ad42d919bd9ecd0d".to_string(),
    };
    // With `rowsort` the order of the rows from the engine has no effect on the hash.
    assert_eq!(compare(&sorted, &types, Sort::Row, &hash(9)), Ok(()));
    assert_eq!(compare(&other_order, &types, Sort::Row, &hash(9)), Ok(()));
    // Without a sort the same rows in a different order give a different hash.
    assert_eq!(compare(&sorted, &types, Sort::None, &hash(9)), Ok(()));
    let unsorted = compare(&other_order, &types, Sort::None, &hash(9)).unwrap_err();
    assert!(unsorted.starts_with("9 values hashing to ") && unsorted.len() == 52);
    assert!(!unsorted.ends_with("8d6692e6d41505c3ad42d919bd9ecd0d"));
    // `valuesort` sorts the values one by one, so the hash is a different one.
    assert!(compare(&sorted, &types, Sort::Value, &hash(9)).is_err());
    // The same md5 with a different count fails. The message has the computed count and hash.
    assert_eq!(
        compare(&sorted, &types, Sort::Row, &hash(8)),
        Err("9 values hashing to 8d6692e6d41505c3ad42d919bd9ecd0d".to_string())
    );
    // A different md5 with the same count fails.
    let wrong = Expected::Hash {
        count: 9,
        md5: "00000000000000000000000000000000".to_string(),
    };
    assert_eq!(
        compare(&sorted, &types, Sort::Row, &wrong),
        Err("9 values hashing to 8d6692e6d41505c3ad42d919bd9ecd0d".to_string())
    );
}

#[test]
fn parse_reads_records_and_conditions() {
    let text = "hash-threshold 8\r\n\r\n# a comment\r\nstatement ok\r\nCREATE TABLE t(a)\r\n\r\n\
                onlyif mysql # not for us\r\nquery I\r\nSELECT 1 DIV 1\r\n----\r\n1\r\n\r\n\
                skipif sqlite\r\nstatement error\r\nSELECT 2\r\n\r\n\
                skipif mysql\r\nonlyif sqlite\r\nquery IT rowsort label-1\r\nSELECT a, b\r\n  FROM t\r\n----\r\n1\r\nx\r\n\r\n\
                query I valuesort\r\nSELECT 3\r\n----\r\n\r\n\
                onlyif mssql\r\nhalt\r\n\r\n\
                query R nosort\r\nSELECT 4\r\n----\r\n30 values hashing to 0123456789abcdef0123456789abcdef\r\n\r\n\
                halt\r\n\r\nthis line is after halt\r\n";
    let record = |line, sql: &str, kind| Record {
        line,
        sql: sql.to_string(),
        kind,
    };
    let want = vec![
        record(4, "CREATE TABLE t(a)", Kind::Statement { ok: true }),
        record(
            19,
            "SELECT a, b\n  FROM t",
            query(vec![Type::Integer, Type::Text], Sort::Row, &["1", "x"]),
        ),
        record(26, "SELECT 3", query(vec![Type::Integer], Sort::Value, &[])),
        record(
            33,
            "SELECT 4",
            Kind::Query {
                types: vec![Type::Real],
                sort: Sort::None,
                expected: Expected::Hash {
                    count: 30,
                    md5: "0123456789abcdef0123456789abcdef".to_string(),
                },
            },
        ),
    ];
    assert_eq!(parse(text), Ok(want));
}

#[test]
fn parse_fails_closed() {
    for text in [
        "select 1\n",
        "statement maybe\nSELECT 1\n",
        "statement ok\n",
        "statement ok now\nSELECT 1\n",
        "query\nSELECT 1\n----\n1\n",
        "query X\nSELECT 1\n----\n1\n",
        "query I colsort\nSELECT 1\n----\n1\n",
        "query I rowsort label-1 more\nSELECT 1\n----\n1\n",
        "query I\n----\n1\n",
        "query II\nSELECT 1, 2\n----\n1\n2\n3\n",
        "hash-threshold\n",
        "hash-threshold many\n",
        "halt now\n",
        "skipif\nstatement ok\nSELECT 1\n",
        "onlyif sqlite\n",
        "onlyif sqlite\n\nstatement ok\nSELECT 1\n",
        "onlyif mysql\nfrobnicate\n",
        // A hash line that could never pass: upper case, a short hash, no count.
        "query I\nSELECT 1\n----\n30 values hashing to 0123456789abcdef0123456789ABCDEF\n",
        "query I\nSELECT 1\n----\n30 values hashing to 0123456789abcdef\n",
        "query I\nSELECT 1\n----\nmany values hashing to 0123456789abcdef0123456789abcdef\n",
    ] {
        assert!(parse(text).is_err(), "parsed: {text:?}");
    }
}

#[test]
fn render_follows_the_column_type() {
    let text = |s: &str| Value::Text(s.to_string());
    let cases = [
        (Type::Integer, Value::Null, Some("NULL")),
        (Type::Integer, Value::Integer(-7), Some("-7")),
        (Type::Integer, Value::Real(-2.9), Some("-2")),
        (Type::Integer, Value::Real(1e19), None),
        (Type::Integer, Value::Real(f64::NAN), None),
        (Type::Integer, text("7"), None),
        (Type::Real, Value::Null, Some("NULL")),
        (Type::Real, Value::Integer(2), Some("2.000")),
        (Type::Real, Value::Real(-0.12345), Some("-0.123")),
        (Type::Real, text("1.5"), None),
        (Type::Text, Value::Null, Some("NULL")),
        (Type::Text, text("abc"), Some("abc")),
        (Type::Text, text(""), Some("(empty)")),
        (Type::Text, Value::Integer(5), Some("5")),
        (Type::Text, Value::Real(1.5), None),
    ];
    for (ty, value, want) in cases {
        assert_eq!(render(&value, ty).as_deref(), want, "{value:?} as {ty:?}");
    }
}

#[test]
fn compare_applies_the_sort_mode() {
    let int = Value::Integer;
    let rows = vec![vec![int(2), int(10)], vec![int(10), int(1)]];
    let types = [Type::Integer, Type::Integer];
    let values =
        |expected: &[&str]| Expected::Values(expected.iter().map(|v| v.to_string()).collect());
    let check = |sort, expected: &[&str]| compare(&rows, &types, sort, &values(expected));
    assert_eq!(check(Sort::None, &["2", "10", "10", "1"]), Ok(()));
    // Rows and values sort as strings: "10" is before "2".
    assert_eq!(check(Sort::Row, &["10", "1", "2", "10"]), Ok(()));
    assert_eq!(check(Sort::Value, &["1", "10", "10", "2"]), Ok(()));
    assert_eq!(
        check(Sort::None, &["10", "1", "2", "10"]),
        Err("2, 10, 10, 1".to_string())
    );
    assert!(check(Sort::None, &["2", "10"]).is_err());
    // A row that is too wide or too narrow fails.
    assert!(compare(&rows, &[Type::Integer], Sort::None, &values(&[])).is_err());
    // A value that does not fit the column type fails.
    let text = vec![vec![Value::Text("1".to_string())]];
    assert!(compare(&text, &[Type::Integer], Sort::None, &values(&["1"])).is_err());
}

#[test]
fn run_decides_pass_or_fail() {
    let record = |kind| Record {
        line: 1,
        sql: "SELECT 1".to_string(),
        kind,
    };
    let mut one = |_: &str| Ok(vec![vec![Value::Integer(1)]]);
    let mut error = |_: &str| Err("no".to_string());
    let mut panics = |_: &str| -> Result<Rows, String> { panic!("boom") };
    let hash = |count, md5: &str| Kind::Query {
        types: vec![Type::Integer],
        sort: Sort::None,
        expected: Expected::Hash {
            count,
            md5: md5.to_string(),
        },
    };
    let md5_of_one = hash_values(&["1".to_string()]);

    let statement_ok = record(Kind::Statement { ok: true });
    assert_eq!(run(&statement_ok, &mut one), Ok(()));
    assert_eq!(run(&statement_ok, &mut error), Err("error: no".to_string()));
    assert_eq!(
        run(&statement_ok, &mut panics),
        Err("panic: boom".to_string())
    );

    let statement_error = record(Kind::Statement { ok: false });
    assert_eq!(run(&statement_error, &mut error), Ok(()));
    assert_eq!(run(&statement_error, &mut one), Err("no error".to_string()));
    assert!(run(&statement_error, &mut panics).is_err());

    let query_one = record(query(vec![Type::Integer], Sort::None, &["1"]));
    assert_eq!(run(&query_one, &mut one), Ok(()));
    assert!(run(&query_one, &mut error).is_err());
    assert!(run(&query_one, &mut panics).is_err());
    let query_two = record(query(vec![Type::Integer], Sort::None, &["2"]));
    assert_eq!(run(&query_two, &mut one), Err("1".to_string()));
    // A hash record passes only with the same count and the same md5.
    let query_hash = record(hash(1, &md5_of_one));
    assert_eq!(run(&query_hash, &mut one), Ok(()));
    assert_eq!(run(&query_hash, &mut error), Err("error: no".to_string()));
    assert!(run(&query_hash, &mut panics).is_err());
    let message = format!("1 values hashing to {md5_of_one}");
    assert_eq!(
        run(&record(hash(2, &md5_of_one)), &mut one),
        Err(message.clone())
    );
    let other_md5 = "0123456789abcdef0123456789abcdef";
    assert_eq!(run(&record(hash(1, other_md5)), &mut one), Err(message));
}

#[test]
fn map_line_has_the_file_the_line_and_the_mark() {
    assert_eq!(map_line("dir/a.test", 7, true), "dir/a.test\t7\tP\n");
    assert_eq!(map_line("dir/a.test", 12, false), "dir/a.test\t12\tF\n");
}

#[test]
fn baseline_must_match_exactly() {
    let measured = BTreeMap::from([("a.test".to_string(), 3), ("dir/b c.test".to_string(), 0)]);
    let problems = |baseline| check_baseline(&measured, baseline, "b.txt").len();
    assert_eq!(problems("a.test 3\ndir/b c.test 0\n"), 0);
    // A lower or higher number, a file with no line, a line with no file,
    // a line that does not parse and a file with two lines are all errors.
    assert_eq!(problems("a.test 2\ndir/b c.test 0\n"), 1);
    assert_eq!(problems("a.test 4\ndir/b c.test 0\n"), 1);
    assert_eq!(problems("a.test 3\n"), 1);
    assert_eq!(problems("a.test 3\ndir/b c.test 0\ngone.test 0\n"), 1);
    assert_eq!(problems("a.test 3\ndir/b c.test 0\n\n"), 1);
    assert_eq!(problems("a.test three\ndir/b c.test 0\n"), 2);
    assert_eq!(problems("a.test 3\na.test 3\ndir/b c.test 0\n"), 1);
    let message = &check_baseline(&measured, "a.test 2\ndir/b c.test 0\n", "b.txt")[0];
    assert!(message.contains("3 records pass") && message.contains("in b.txt to exactly 3"));
}

#[test]
fn query_without_results_expects_an_empty_set() {
    let empty = |sql: &str| Record {
        line: 1,
        sql: sql.to_string(),
        kind: query(vec![Type::Integer], Sort::None, &[]),
    };
    // No `----` line: the whole body is SQL.
    assert_eq!(
        parse("query I\nSELECT 1\n  WHERE 0\n"),
        Ok(vec![empty("SELECT 1\n  WHERE 0")])
    );
    // A `----` line with no values after it.
    assert_eq!(
        parse("query I\nSELECT 1\n----\n"),
        Ok(vec![empty("SELECT 1")])
    );
    let mut no_rows = |_: &str| Ok(vec![]);
    let mut one_row = |_: &str| Ok(vec![vec![Value::Integer(1)]]);
    assert_eq!(run(&empty("SELECT 1"), &mut no_rows), Ok(()));
    assert!(run(&empty("SELECT 1"), &mut one_row).is_err());
}

#[test]
fn comment_lines_are_removed_before_parsing() {
    // Comments before the header, in the SQL and in the results.
    let text =
        "# c\nskipif mysql\n# c\nquery I\n# c\nSELECT 1\n# c\n  + 1\n# c\n----\n# c\n2\n# c\n";
    let want = Record {
        line: 4,
        sql: "SELECT 1\n  + 1".to_string(),
        kind: query(vec![Type::Integer], Sort::None, &["2"]),
    };
    assert_eq!(parse(text), Ok(vec![want]));
    // A comment line is not a blank line: it does not end a record.
    let text = "statement ok\nSELECT 1\n# c\nSELECT 2\n\n# c\n# c\n\nstatement ok\nSELECT 3\n";
    let statement = |line, sql: &str| Record {
        line,
        sql: sql.to_string(),
        kind: Kind::Statement { ok: true },
    };
    assert_eq!(
        parse(text),
        Ok(vec![
            statement(1, "SELECT 1\nSELECT 2"),
            statement(9, "SELECT 3")
        ])
    );
}

#[test]
fn unprintable_text_renders_as_at() {
    let render_text = |s: &str| render(&Value::Text(s.to_string()), Type::Text);
    assert_eq!(render_text(" a b~"), Some(" a b~".to_string()));
    assert_eq!(render_text("a\tb\r\n\u{7f}"), Some("a@b@@@".to_string()));
    // One `@` for each UTF-8 byte: U+00E9 has two bytes.
    assert_eq!(render_text("caf\u{e9}"), Some("caf@@".to_string()));
}
