//! lekha-server: a small HTTP server for the lekha SQL engine.
//!
//! Each request is hostile input.
//! The code does not index into request data and does not unwrap it.

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use lekha::Value;

/// The request line and the headers, with the empty line that ends them.
pub const MAX_HEAD: usize = 8 * 1024;
/// The SQL text. The engine has the number for this server and the page of `site/`.
pub const MAX_BODY: usize = lekha::PUBLIC_SQL_BYTES;
const WORKERS: usize = 4;
const QUEUE: usize = 16;

// The home page: three files that the binary holds. No file is read at run time.
const PAGE_HTML: &str = include_str!("../page/index.html");
const PAGE_CSS: &str = include_str!("../page/page.css");
const PAGE_JS: &str = include_str!("../page/page.js");
/// The policy of the three responses of the page.
/// The page loads its style sheet and its script from this server, and talks to this server only.
const PAGE_POLICY: &str = "Content-Security-Policy: default-src 'none'; script-src 'self'; \
style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
frame-ancestors 'none'\r\n";
/// The policy of the files of the built site, when `LEKHA_SITE_DIR` is set.
/// The page compiles two WebAssembly modules, lekha and SQLite, so it needs 'wasm-unsafe-eval'.
/// It still loads code only from this server, and talks to this server only.
const SITE_POLICY: &str = "Content-Security-Policy: default-src 'none'; \
script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; \
connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n";
const PREFLIGHT: &str = "Access-Control-Allow-Methods: POST, OPTIONS\r\n\
Access-Control-Allow-Headers: content-type\r\n\
Access-Control-Max-Age: 600\r\n";

pub struct Config {
    /// The value of `Access-Control-Allow-Origin`. Empty: no CORS header.
    pub allow_origin: String,
    /// The time limit to read one request, and the limit of each write.
    pub timeout: Duration,
    /// Print one line per request to stdout.
    pub log: bool,
    /// The files of the built site, from `load_site`. Empty: the server serves its own small page.
    pub site: Vec<SiteFile>,
}

/// One file of the built site, with its whole HTTP response ready.
pub struct SiteFile {
    /// `/` for `index.html`, else `/` and the path of the file in the folder.
    pub path: String,
    pub http: Vec<u8>,
}

/// The type of a file of the site, by its extension. `None`: the server does not serve it.
fn site_type(name: &Path) -> Option<&'static str> {
    Some(match name.extension()?.to_str()? {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "wasm" => "application/wasm",
        _ => return None,
    })
}

/// Reads the built site (`site/dist`) into memory, once, at the start.
/// The server answers only the paths of these files, so a request cannot reach another file.
/// A symbolic link and a file of another type are not served.
pub fn load_site(dir: &Path) -> io::Result<Vec<SiteFile>> {
    let mut files = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(dir.join(&folder))? {
            let entry = entry?;
            let name = folder.join(entry.file_name());
            // file_type does not follow a symbolic link.
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(name);
                continue;
            }
            let (true, Some(content_type), Some(text)) =
                (kind.is_file(), site_type(&name), name.to_str())
            else {
                continue;
            };
            let bytes = fs::read(dir.join(&name))?;
            let mut http = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
                 Connection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-cache\r\n\
                 {SITE_POLICY}\r\n",
                bytes.len()
            )
            .into_bytes();
            http.extend_from_slice(&bytes);
            let path = if text == "index.html" {
                "/".to_string()
            } else {
                format!("/{text}")
            };
            files.push(SiteFile { path, http });
        }
    }
    Ok(files)
}

#[derive(Debug, PartialEq)]
pub struct Request {
    pub method: String,
    /// The path without the query string.
    pub path: String,
    pub body: Vec<u8>,
}

#[derive(Debug, PartialEq)]
pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    /// The value of `Cache-Control`.
    pub cache: &'static str,
    /// More header lines. Each one has its line end.
    pub extra: String,
    pub body: String,
}

impl Response {
    fn json(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: "application/json",
            cache: "no-store",
            extra: String::new(),
            body,
        }
    }

    /// One of the three files of the home page.
    /// `no-cache`: the browser can keep the file, but asks the server before each use.
    fn page(content_type: &'static str, body: &str) -> Self {
        Self {
            status: 200,
            content_type,
            cache: "no-cache",
            extra: PAGE_POLICY.to_string(),
            body: body.to_string(),
        }
    }

    fn error(status: u16) -> Self {
        Self::json(status, error_json(&reason(status).to_lowercase()))
    }

    /// The bytes of the response. `allow_origin` is empty when CORS is off.
    pub fn to_http(&self, allow_origin: &str) -> String {
        let mut out = format!("HTTP/1.1 {} {}\r\n", self.status, reason(self.status));
        // RFC 9110 section 8.6: a 204 response does not have Content-Length.
        if self.status != 204 {
            let _ = write!(
                out,
                "Content-Type: {}\r\nContent-Length: {}\r\n",
                self.content_type,
                self.body.len()
            );
        }
        let _ = write!(
            out,
            "Connection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: {}\r\n",
            self.cache
        );
        if !allow_origin.is_empty() {
            let _ = write!(out, "Access-Control-Allow-Origin: {allow_origin}\r\n");
        }
        out.push_str(&self.extra);
        out.push_str("\r\n");
        out.push_str(&self.body);
        out
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        411 => "Length Required",
        413 => "Content Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Service Unavailable",
    }
}

/// Appends `text` as a JSON string.
pub fn json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn error_json(message: &str) -> String {
    let mut out = String::from(r#"{"ok":false,"error":"#);
    json_string(&mut out, message);
    out.push('}');
    out
}

type Rows = Vec<Vec<Value>>;

/// Runs the SQL as a script on a new database and returns the JSON body of the answer.
/// The answer has the rows of the last statement. Nothing is kept after the request.
pub fn query_json(sql: &str) -> String {
    query_timed(sql).0
}

/// `query_json`, with the time of the engine: from the start of the script to the end of its
/// last statement. It does not count the new database, its limits, the read of the request,
/// the JSON or the write.
/// After a panic it is the time from the start of the script to the panic (see `note_panic`).
pub fn query_timed(sql: &str) -> (String, Duration) {
    // There is no time limit. The engine limits the nesting and the size of an expression,
    // and the limits of `new_database` bound the work and the memory of a script of MAX_BODY
    // bytes. The row combinations and the work are each one budget for the whole script.
    engine_timed(new_database, |database| database.execute_script(sql))
}

/// The database of one request: a new one, with the limits of the engine for the SQL of a
/// stranger, `lekha::PUBLIC_LIMITS`. The page of `site/` has the same limits.
fn new_database() -> lekha::Database {
    let mut database = lekha::Database::new();
    database.set_limits(lekha::PUBLIC_LIMITS);
    database
}

thread_local! {
    /// The time of the newest panic of this thread, from `note_panic`.
    static PANIC_AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Notes the time of a panic of this thread. The panic hook of `main.rs` calls it first,
/// before it writes the message, so the time of the engine after a panic stops at the panic.
/// Without such a hook, the time of a panic runs to the end of the unwind.
pub fn note_panic() {
    PANIC_AT.with(|at| at.set(Some(Instant::now())));
}

/// Makes the database with `setup`, and times `script` on it. Each panic is caught.
/// The time of a script that panics ends at the time of `note_panic`.
fn engine_timed<D>(
    setup: impl FnOnce() -> D,
    script: impl FnOnce(&mut D) -> Result<Rows, lekha::Error>,
) -> (String, Duration) {
    let start = Cell::new(None);
    PANIC_AT.with(|at| at.set(None));
    // The closure holds a `Cell`, so the compiler cannot prove that it is unwind safe. After a
    // panic, only `start` is read, and the database of the closure is dropped.
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut database = setup();
        let begin = Instant::now();
        start.set(Some(begin));
        let rows = script(&mut database);
        (rows, begin.elapsed())
    }));
    match result {
        Ok((rows, took)) => (result_json(Ok(rows)), took),
        Err(panic) => {
            let end = PANIC_AT.with(Cell::take).unwrap_or_else(Instant::now);
            (result_json(Err(panic)), panic_time(start.get(), end))
        }
    }
}

/// The time of a script that panicked: from its start to `end`. Zero when the panic came
/// before the script started.
fn panic_time(start: Option<Instant>, end: Instant) -> Duration {
    start.map_or(Duration::ZERO, |start| end.saturating_duration_since(start))
}

/// The header `Server-Timing` with the time of the engine, in milliseconds with 3 decimals.
/// With CORS on, `Access-Control-Expose-Headers` lets a page of another origin read it.
pub fn timing_headers(took: Duration, allow_origin: &str) -> String {
    let mut out = format!(
        "Server-Timing: engine;dur={:.3}\r\n",
        took.as_secs_f64() * 1000.0
    );
    if !allow_origin.is_empty() {
        out.push_str("Access-Control-Expose-Headers: Server-Timing\r\n");
    }
    out
}

/// The JSON body for a result of the engine. The outer error is a panic.
pub fn result_json(result: thread::Result<Result<Rows, lekha::Error>>) -> String {
    let rows = match result {
        Ok(Ok(rows)) => rows,
        Ok(Err(error)) => return error_json(&error.to_string()),
        Err(_) => return error_json("the engine stopped on this input"),
    };
    let mut out = String::from(r#"{"ok":true,"rows":["#);
    for (r, row) in rows.iter().enumerate() {
        if r > 0 {
            out.push(',');
        }
        out.push('[');
        for (c, value) in row.iter().enumerate() {
            if c > 0 {
                out.push(',');
            }
            match value {
                Value::Null => out.push_str("null"),
                Value::Integer(n) => {
                    let _ = write!(out, "\"{n}\"");
                }
                Value::Text(text) => json_string(&mut out, text),
                // The text of SQLite for `CAST ( <real> AS TEXT )`, from the engine.
                // A value that is not a finite number has no such text. Do not guess one.
                Value::Real(real) => match lekha::real_text(*real) {
                    Some(text) => json_string(&mut out, &text),
                    None => {
                        return error_json("this server cannot print a number that is not finite");
                    }
                },
            }
        }
        out.push(']');
    }
    out.push_str("]}");
    out
}

/// Parses the request line and the headers.
/// Returns the method, the path without the query string, and the length of the body.
/// The error is the HTTP status of the answer.
pub fn parse_head(head: &[u8]) -> Result<(String, String, usize), u16> {
    let head = std::str::from_utf8(head).map_err(|_| 400u16)?;
    let mut lines = head.split("\r\n");
    let mut parts = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(400);
    };
    // The access log prints the method and the path, so they are plain ASCII.
    let method_ok =
        !method.is_empty() && method.len() <= 16 && method.bytes().all(|b| b.is_ascii_uppercase());
    let target_ok = target.starts_with('/') && target.bytes().all(|b| b.is_ascii_graphic());
    if !method_ok || !target_ok || !matches!(version, "HTTP/1.1" | "HTTP/1.0") {
        return Err(400);
    }
    let path = target.split('?').next().unwrap_or(target);
    let mut length = None;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(400u16)?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(411);
        }
        if name.eq_ignore_ascii_case("content-length") {
            let value = value.trim();
            let digits = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
            if length.is_some() || !digits {
                return Err(400);
            }
            // Digits that do not parse are a number that is too large.
            let n: usize = value.parse().map_err(|_| 413u16)?;
            if n > MAX_BODY {
                return Err(413);
            }
            length = Some(n);
        }
    }
    match length {
        Some(n) => Ok((method.to_string(), path.to_string(), n)),
        None if method == "POST" => Err(411),
        None => Ok((method.to_string(), path.to_string(), 0)),
    }
}

/// Appends the next bytes of the stream to `buf`.
/// The end of the stream is a malformed request. An error is a timeout.
fn read_some(reader: &mut impl Read, buf: &mut Vec<u8>) -> Result<(), u16> {
    let mut chunk = [0u8; 1024];
    match reader.read(&mut chunk) {
        Ok(0) => Err(400),
        Ok(n) => {
            buf.extend_from_slice(chunk.get(..n).unwrap_or(&chunk));
            Ok(())
        }
        Err(_) => Err(408),
    }
}

/// Reads one request. The error is the HTTP status of the answer.
pub fn read_request(reader: &mut impl Read) -> Result<Request, u16> {
    let mut buf = Vec::new();
    let head_end = loop {
        let seen = buf.get(..MAX_HEAD).unwrap_or(&buf);
        if let Some(at) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if buf.len() >= MAX_HEAD {
            return Err(431);
        }
        read_some(reader, &mut buf)?;
    };
    let (method, path, length) = parse_head(buf.get(..head_end).ok_or(400u16)?)?;
    let mut body = buf.get(head_end + 4..).ok_or(400u16)?.to_vec();
    while body.len() < length {
        read_some(reader, &mut body)?;
    }
    body.truncate(length);
    Ok(Request { method, path, body })
}

/// The answer to one request. `allow_origin` is empty when CORS is off.
pub fn respond(request: &Request, allow_origin: &str) -> Response {
    let allow = match request.path.as_str() {
        "/" | "/page.css" | "/page.js" | "/health" => "GET",
        "/query" => "POST, OPTIONS",
        _ => return Response::error(404),
    };
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/") => Response::page("text/html; charset=utf-8", PAGE_HTML),
        ("GET", "/page.css") => Response::page("text/css; charset=utf-8", PAGE_CSS),
        ("GET", "/page.js") => Response::page("text/javascript; charset=utf-8", PAGE_JS),
        ("GET", "/health") => Response::json(
            200,
            format!(
                r#"{{"ok":true,"engine":"lekha","version":"{}"}}"#,
                lekha::VERSION
            ),
        ),
        ("POST", "/query") => match std::str::from_utf8(&request.body) {
            Ok(sql) => {
                let (body, took) = query_timed(sql);
                let mut response = Response::json(200, body);
                response.extra = timing_headers(took, allow_origin);
                response
            }
            Err(_) => Response::error(400),
        },
        ("OPTIONS", "/query") => {
            let mut response = Response::json(204, String::new());
            if !allow_origin.is_empty() {
                response.extra = PREFLIGHT.to_string();
            }
            response
        }
        _ => {
            let mut response = Response::error(405);
            response.extra = format!("Allow: {allow}\r\n");
            response
        }
    }
}

/// Gives the read of one request one deadline.
/// A timeout for each read is not sufficient: a client that sends one byte
/// every few seconds would hold a worker for hours.
struct Deadline<'a> {
    stream: &'a TcpStream,
    end: Instant,
}

impl Read for Deadline<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

/// Writes the response and the access log line. The log never has the SQL text.
fn finish(
    mut stream: &TcpStream,
    config: &Config,
    start: Instant,
    (method, path, bytes_in): (&str, &str, usize),
    (status, http): (u16, &[u8]),
) {
    let _ = stream.set_write_timeout(Some(config.timeout));
    let _ = stream.write_all(http);
    if config.log {
        // println! panics when stdout is closed. A worker must not stop for that.
        let _ = writeln!(
            io::stdout(),
            "{method} {} {} in={bytes_in} ms={}",
            path.get(..64).unwrap_or(path),
            status,
            start.elapsed().as_millis()
        );
    }
}

fn handle(stream: &TcpStream, config: &Config) {
    let start = Instant::now();
    let mut reader = Deadline {
        stream,
        end: start + config.timeout,
    };
    match read_request(&mut reader) {
        Ok(request) => {
            let seen = (
                request.method.as_str(),
                request.path.as_str(),
                request.body.len(),
            );
            let file = config
                .site
                .iter()
                .find(|file| request.method == "GET" && file.path == request.path);
            match file {
                Some(file) => finish(stream, config, start, seen, (200, &file.http)),
                None => {
                    let response = respond(&request, &config.allow_origin);
                    let http = response.to_http(&config.allow_origin);
                    finish(
                        stream,
                        config,
                        start,
                        seen,
                        (response.status, http.as_bytes()),
                    );
                }
            }
        }
        Err(status) => {
            let http = Response::error(status).to_http(&config.allow_origin);
            finish(
                stream,
                config,
                start,
                ("-", "-", 0),
                (status, http.as_bytes()),
            );
        }
    }
}

/// Serves connections until the process stops.
/// A fixed pool of workers takes connections from a bounded queue.
pub fn serve(listener: TcpListener, config: Config) {
    let config = Arc::new(config);
    let (queue, jobs) = sync_channel::<TcpStream>(QUEUE);
    let jobs = Arc::new(Mutex::new(jobs));
    for _ in 0..WORKERS {
        let (jobs, config) = (Arc::clone(&jobs), Arc::clone(&config));
        thread::spawn(move || {
            loop {
                // This statement ends before the work starts, so the lock is free again.
                let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
                match job {
                    Ok(stream) => handle(&stream, &config),
                    Err(_) => return,
                }
            }
        });
    }
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            // Do not spin when accept fails again and again.
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if let Err(TrySendError::Full(stream)) = queue.try_send(stream) {
            // The answer is small, so this write does not block the accept loop.
            let http = Response::error(503).to_http(&config.allow_origin);
            finish(
                &stream,
                &config,
                Instant::now(),
                ("-", "-", 0),
                (503, http.as_bytes()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8]) -> Result<Request, u16> {
        read_request(&mut &bytes[..])
    }

    fn request(method: &str, path: &str, body: &[u8]) -> Request {
        Request {
            method: method.to_string(),
            path: path.to_string(),
            body: body.to_vec(),
        }
    }

    /// Gives one byte per read, as a slow client does.
    struct OneByte<'a>(&'a [u8]);

    impl Read for OneByte<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.0.len().min(1);
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    #[test]
    fn good_requests() {
        assert_eq!(
            read(b"GET /health HTTP/1.1\r\nHost: a\r\n\r\n"),
            Ok(request("GET", "/health", b""))
        );
        let post = b"POST /query HTTP/1.1\r\nHost: a\r\ncontent-LENGTH:  8 \r\n\r\nSELECT 1";
        assert_eq!(read(post), Ok(request("POST", "/query", b"SELECT 1")));
        assert_eq!(
            read_request(&mut OneByte(post)),
            Ok(request("POST", "/query", b"SELECT 1"))
        );
        // Bytes after the body are not part of the request.
        assert_eq!(
            read(b"POST /query HTTP/1.0\r\nContent-Length: 2\r\n\r\nabcd"),
            Ok(request("POST", "/query", b"ab"))
        );
    }

    #[test]
    fn post_without_content_length() {
        assert_eq!(read(b"POST /query HTTP/1.1\r\nHost: a\r\n\r\n"), Err(411));
        let chunked = b"POST /query HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n";
        assert_eq!(read(chunked), Err(411));
    }

    #[test]
    fn body_limit() {
        let post = |n: usize| {
            let mut bytes = format!("POST /query HTTP/1.1\r\nContent-Length: {n}\r\n\r\n");
            bytes.push_str(&" ".repeat(n));
            read(bytes.as_bytes())
        };
        assert_eq!(post(MAX_BODY).map(|r| r.body.len()), Ok(MAX_BODY));
        assert_eq!(post(MAX_BODY + 1), Err(413));
        let huge = b"POST /query HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n";
        assert_eq!(read(huge), Err(413));
    }

    #[test]
    fn head_limit() {
        let get = |head_len: usize| {
            let start = "GET / HTTP/1.1\r\nX: ";
            let fill = "a".repeat(head_len - start.len() - 4);
            read(format!("{start}{fill}\r\n\r\n").as_bytes())
        };
        assert_eq!(get(MAX_HEAD), Ok(request("GET", "/", b"")));
        assert_eq!(get(MAX_HEAD + 1), Err(431));
        assert_eq!(read(&[b'a'; 20_000]), Err(431));
    }

    #[test]
    fn unknown_method() {
        let brew = read(b"BREW /query HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(brew, request("BREW", "/query", b""));
        let response = respond(&brew, "");
        assert_eq!(response.status, 405);
        assert_eq!(response.extra, "Allow: POST, OPTIONS\r\n");
        assert_eq!(respond(&request("POST", "/health", b""), "").status, 405);
        assert_eq!(respond(&request("BREW", "/nothing", b""), "").status, 404);
    }

    #[test]
    fn path_with_query_string() {
        let health = read(b"GET /health?a=1&b=/query HTTP/1.1\r\n\r\n").unwrap();
        assert_eq!(health, request("GET", "/health", b""));
        assert_eq!(respond(&health, "").status, 200);
    }

    #[test]
    fn invalid_utf8() {
        let post = read(b"POST /query HTTP/1.1\r\nContent-Length: 2\r\n\r\n\xff\xfe").unwrap();
        assert_eq!(respond(&post, "").status, 400);
        assert_eq!(read(b"GET / HTTP/1.1\r\nX: \xff\r\n\r\n"), Err(400));
    }

    #[test]
    fn malformed_requests() {
        for bytes in [
            &b""[..],
            b"\r\n\r\n",
            b"GET /\r\n\r\n",
            b"GET / HTTP/1.1 x\r\n\r\n",
            b"GET / HTTP/2\r\n\r\n",
            b"get / HTTP/1.1\r\n\r\n",
            b"GET health HTTP/1.1\r\n\r\n",
            b"GET /\x1b[31m HTTP/1.1\r\n\r\n",
            b"GET / HTTP/1.1\r\nno colon\r\n\r\n",
            b"GET / HTTP/1.1\r\nContent-Length: -1\r\n\r\n",
            b"GET / HTTP/1.1\r\nContent-Length: +1\r\n\r\na",
            b"GET / HTTP/1.1\r\nContent-Length:\r\n\r\n",
            b"POST /query HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\na",
            b"POST /query HTTP/1.1\r\nContent-Length: 5\r\n\r\nabc",
            b"GET / HTTP/1.1\r\nHost: a\r\n",
        ] {
            assert_eq!(read(bytes), Err(400), "{}", bytes.escape_ascii());
        }
    }

    #[test]
    fn json_escapes() {
        let mut out = String::new();
        json_string(&mut out, "a\"b\\c\nd\u{1}e\u{7f}\u{e9}");
        assert_eq!(out, "\"a\\\"b\\\\c\\u000ad\\u0001e\u{7f}\u{e9}\"");
    }

    #[test]
    fn query_results() {
        assert_eq!(
            query_json("SELECT 7 / 2, 1 / 0"),
            r#"{"ok":true,"rows":[["3",null]]}"#
        );
        assert_eq!(
            query_json("SELECT 1 FROM t"),
            r#"{"ok":false,"error":"no such table: t"}"#
        );
        let rows = vec![
            vec![Value::Text("a\"b".to_string()), Value::Null],
            vec![Value::Integer(i64::MIN)],
        ];
        assert_eq!(
            result_json(Ok(Ok(rows))),
            r#"{"ok":true,"rows":[["a\"b",null],["-9223372036854775808"]]}"#
        );
        assert_eq!(
            result_json(Ok(Ok(vec![vec![Value::Integer(1), Value::Real(1.5)]]))),
            r#"{"ok":true,"rows":[["1","1.5"]]}"#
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
    fn script_with_a_table() {
        let script = "CREATE TABLE t(a INTEGER, b INTEGER);\n\
                      INSERT INTO t VALUES(1, 10), (2, 20), (3, 30);\n\
                      SELECT a, b FROM t WHERE b > 10;";
        assert_eq!(
            query_json(script),
            r#"{"ok":true,"rows":[["2","20"],["3","30"]]}"#
        );
        // A statement with no rows as the last one.
        assert_eq!(
            query_json("SELECT 1; CREATE TABLE t(a INTEGER)"),
            r#"{"ok":true,"rows":[]}"#
        );
        // Nothing is kept after a request: the table of the script above is gone.
        assert_eq!(
            query_json("SELECT a FROM t"),
            r#"{"ok":false,"error":"no such table: t"}"#
        );
        // The error names the statement when the script has more than one.
        assert_eq!(
            query_json("CREATE TABLE t(a INTEGER); SELECT b FROM t; SELECT 1"),
            r#"{"ok":false,"error":"statement 2: no such column: b"}"#
        );
        assert_eq!(
            query_json(";"),
            r#"{"ok":false,"error":"the script has no statement"}"#
        );
        assert_eq!(
            query_json("SELECT 1;; SELECT 2"),
            r#"{"ok":false,"error":"statement 2: the statement is empty"}"#
        );
    }

    /// One request has one budget of row combinations for all its `SELECT`s.
    #[test]
    fn two_selects_of_60000_row_combinations_in_one_request_are_an_error() {
        // 10 * 10 * 10 * 10 * 6 row combinations, and no row in the result.
        let select = "SELECT 1 FROM d, d, d, d, s WHERE 0";
        let tables = format!("{}{}", table("d", 10), table("s", 6));
        assert_eq!(
            query_json(&format!("{tables}{select}; SELECT 5")),
            r#"{"ok":true,"rows":[["5"]]}"#
        );
        assert_eq!(
            query_json(&format!("{tables}{select}; {select}; SELECT 5")),
            concat!(
                r#"{"ok":false,"error":"statement 6: too many row combinations: "#,
                r#"this SELECT reads 60000, the statements before it read 60000, "#,
                r#"and the limit is 100000"}"#
            )
        );
        // The limit is 100,000: that many work in one SELECT and in two, and one more
        // row combination is an error.
        let half = "SELECT 1 FROM d, d, d, d, e WHERE 0";
        let tables = format!("{}{}", table("d", 10), table("e", 5));
        for selects in [
            "SELECT 1 FROM d, d, d, d, d WHERE 0".to_string(),
            format!("{half}; {half}"),
        ] {
            assert_eq!(
                query_json(&format!("{tables}{selects}")),
                r#"{"ok":true,"rows":[]}"#,
                "{selects}"
            );
        }
        let answer = query_json(&format!(
            "{tables}{half}; {half}; SELECT a FROM e WHERE a = 0"
        ));
        assert_eq!(
            answer,
            concat!(
                r#"{"ok":false,"error":"statement 7: too many row combinations: "#,
                r#"this SELECT reads 5, the statements before it read 100000, "#,
                r#"and the limit is 100000"}"#
            )
        );
        // A request that is too large for the budget ends at once: 10 to the power 30.
        let from = vec!["d"; 30].join(", ");
        let answer = query_json(&format!("{}SELECT 1 FROM {from}", table("d", 10)));
        assert!(answer.ends_with(r#"and the limit is 100000"}"#), "{answer}");
    }

    #[test]
    fn answer_with_more_than_1000_rows_is_an_error() {
        // 10 * 10 * 10 rows are an answer.
        let answer = query_json(&format!("{}SELECT 1 FROM d, d, d", table("d", 10)));
        assert_eq!(
            answer,
            format!(
                r#"{{"ok":true,"rows":[{}]}}"#,
                vec![r#"["1"]"#; 1000].join(",")
            )
        );
        // 7 * 11 * 13 rows are 1,001 rows.
        let tables = format!("{}{}{}", table("p", 7), table("q", 11), table("r", 13));
        assert_eq!(
            query_json(&format!("{tables}SELECT 1 FROM p, q, r")),
            r#"{"ok":false,"error":"statement 7: the result has more than 1000 rows"}"#
        );
        // A WHERE that removes one of them gives an answer again.
        let answer = query_json(&format!(
            "{tables}SELECT 1 FROM p, q, r WHERE p.a + q.a + r.a > 0"
        ));
        assert_eq!(answer.matches(r#"["1"]"#).count(), 1000, "{answer}");
        // The limit holds for a SELECT that is not the last statement too.
        assert_eq!(
            query_json(&format!("{tables}SELECT 1 FROM p, q, r; SELECT 1")),
            r#"{"ok":false,"error":"statement 7: the result has more than 1000 rows"}"#
        );
    }

    // Each text is the answer of SQLite 3.46.1 for `SELECT CAST(<expr> AS TEXT)`.
    #[test]
    fn real_values_have_the_text_of_sqlite() {
        assert_eq!(
            query_json(
                "SELECT CAST(1 AS REAL), CAST(7 AS REAL) / 2, - CAST(7 AS REAL) / 2, AVG(3), \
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
        // A real divided by zero is NULL in SQLite, and the real literal `1.` is not built.
        assert_eq!(
            query_json("SELECT CAST(1 AS REAL) / 0"),
            r#"{"ok":true,"rows":[[null]]}"#
        );
        assert_eq!(
            query_json("SELECT 1."),
            r#"{"ok":false,"error":"unsupported character at byte 8"}"#
        );
        // The engine returns no value that is not finite. The server has no text for one.
        for real in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            assert_eq!(
                result_json(Ok(Ok(vec![vec![Value::Real(real)]]))),
                r#"{"ok":false,"error":"this server cannot print a number that is not finite"}"#
            );
        }
        let seventeen = ["CAST(9223372036854775807 AS REAL)"; 17].join(" * ");
        assert_eq!(
            query_json(&format!("SELECT {seventeen}")),
            r#"{"ok":false,"error":"the result is not a finite number"}"#
        );
    }

    #[test]
    fn engine_panic_is_an_error_answer() {
        assert_eq!(
            result_json(catch_unwind(|| panic!("a test panic"))),
            r#"{"ok":false,"error":"the engine stopped on this input"}"#
        );
    }

    #[test]
    fn response_headers() {
        let ok = respond(&request("GET", "/health", b""), "").to_http("");
        let body = format!(
            r#"{{"ok":true,"engine":"lekha","version":"{}"}}"#,
            lekha::VERSION
        );
        assert_eq!(
            ok,
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n\r\n{body}",
                body.len()
            )
        );
        let post = respond(&request("POST", "/query", b"SELECT 1"), "https://a.example")
            .to_http("https://a.example");
        let (head, body) = post.split_once("\r\n\r\n").unwrap();
        let (head, timing) = head.split_once("\r\nServer-Timing: engine;dur=").unwrap();
        assert_eq!(
            head,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 26\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: https://a.example"
        );
        assert!(timing.ends_with("\r\nAccess-Control-Expose-Headers: Server-Timing"));
        assert_eq!(body, r#"{"ok":true,"rows":[["1"]]}"#);
        let preflight = respond(&request("OPTIONS", "/query", b""), "https://a.example")
            .to_http("https://a.example");
        assert_eq!(
            preflight,
            "HTTP/1.1 204 No Content\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: https://a.example\r\nAccess-Control-Allow-Methods: POST, OPTIONS\r\nAccess-Control-Allow-Headers: content-type\r\nAccess-Control-Max-Age: 600\r\n\r\n"
        );
    }

    /// The number of `Server-Timing: engine;dur=<n>` in the header lines, or None when the
    /// line is not there or the number has not exactly 3 decimals.
    fn engine_ms(headers: &str) -> Option<f64> {
        let line = headers
            .split("\r\n")
            .find_map(|line| line.strip_prefix("Server-Timing: engine;dur="))?;
        let (whole, decimals) = line.split_once('.')?;
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || !digits(decimals) || decimals.len() != 3 {
            return None;
        }
        line.parse().ok()
    }

    #[test]
    fn timing_header_has_milliseconds_with_3_decimals() {
        assert_eq!(
            timing_headers(Duration::from_micros(412), ""),
            "Server-Timing: engine;dur=0.412\r\n"
        );
        assert_eq!(
            timing_headers(Duration::from_nanos(1_234_567_891), "https://a.example"),
            "Server-Timing: engine;dur=1234.568\r\n\
             Access-Control-Expose-Headers: Server-Timing\r\n"
        );
        assert_eq!(
            timing_headers(Duration::ZERO, ""),
            "Server-Timing: engine;dur=0.000\r\n"
        );
    }

    /// An answer that works and an answer with an error both have the time of the engine.
    /// The body is the body of `query_json`.
    #[test]
    fn query_answers_have_the_time_of_the_engine() {
        for sql in ["SELECT 7 / 2", "SELECT 1 FROM t", "SELECT 1;; SELECT 2"] {
            let response = respond(&request("POST", "/query", sql.as_bytes()), "");
            assert_eq!(response.status, 200, "{sql}");
            assert_eq!(response.body, query_json(sql), "{sql}");
            assert!(engine_ms(&response.extra).is_some(), "{}", response.extra);
            assert!(!response.extra.contains("Access-Control"), "{sql}");
            let http = response.to_http("");
            assert!(engine_ms(http.split("\r\n\r\n").next().unwrap()).is_some());
        }
        let response = respond(&request("POST", "/query", b"SELECT 1"), "https://a.example");
        assert!(engine_ms(&response.extra).is_some(), "{}", response.extra);
        assert!(
            response
                .extra
                .ends_with("Access-Control-Expose-Headers: Server-Timing\r\n")
        );
        // No engine run: no time.
        let response = respond(&request("POST", "/query", b"\xff"), "https://a.example");
        assert_eq!((response.status, response.extra.as_str()), (400, ""));
        let health = respond(&request("GET", "/health", b""), "");
        assert!(!health.extra.contains("Server-Timing"));
    }

    /// The time counts the script: a script with 100,000 row combinations takes longer than
    /// `SELECT 1`.
    #[test]
    fn engine_time_counts_the_script() {
        let (_, short) = query_timed("SELECT 1");
        let heavy = format!(
            "{}SELECT 1 FROM d, d, d, d, d WHERE changes() < 0",
            table("d", 10)
        );
        let (body, long) = query_timed(&heavy);
        assert_eq!(body, r#"{"ok":true,"rows":[]}"#);
        assert!(long > short, "{long:?} {short:?}");
    }

    thread_local! {
        /// When true, the hook of the tests waits before it writes the message of a panic.
        static SLOW_MESSAGE: Cell<bool> = const { Cell::new(false) };
    }

    /// The step of `PAUSE` that a test puts in each part that the time must not count.
    const PAUSE: Duration = Duration::from_millis(100);

    /// The first step of the panic hook of `main.rs`: `note_panic`. Then the hook of the test
    /// harness writes the message, after a wait of `PAUSE` on a thread with `SLOW_MESSAGE`.
    fn hook_that_notes_the_panic() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let message = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                note_panic();
                if SLOW_MESSAGE.get() {
                    thread::sleep(PAUSE);
                }
                message(info);
            }));
        });
    }

    /// The time of the engine does not count the new database and its limits: a setup of
    /// `PAUSE` is not in it.
    #[test]
    fn engine_time_does_not_count_the_database() {
        let (body, took) = engine_timed(|| thread::sleep(PAUSE), |_| Ok(vec![]));
        assert_eq!(body, r#"{"ok":true,"rows":[]}"#);
        assert!(took < PAUSE, "{took:?}");
    }

    /// After a panic, the time runs from the start of the script to the panic. The setup
    /// before it and the message of the panic after it each take `PAUSE`, and the time has
    /// neither.
    #[test]
    fn engine_time_of_a_panic_stops_at_the_panic() {
        hook_that_notes_the_panic();
        SLOW_MESSAGE.set(true);
        let (body, took) = engine_timed(
            || thread::sleep(PAUSE),
            |_| -> Result<Rows, lekha::Error> {
                thread::sleep(PAUSE);
                panic!("a test panic");
            },
        );
        SLOW_MESSAGE.set(false);
        assert_eq!(
            body,
            r#"{"ok":false,"error":"the engine stopped on this input"}"#
        );
        assert!(took >= PAUSE, "{took:?}");
        assert!(took < PAUSE * 2, "{took:?}");
    }

    /// The time of a panic is from the start of the script to the panic, and zero when the
    /// script did not start.
    #[test]
    fn panic_time_is_from_the_start_of_the_script() {
        let start = Instant::now();
        let end = start + Duration::from_micros(250);
        assert_eq!(panic_time(Some(start), end), Duration::from_micros(250));
        assert_eq!(panic_time(None, end), Duration::ZERO);
        assert_eq!(panic_time(Some(end), start), Duration::ZERO);
    }

    const PAGE_ROUTES: [(&str, &str, &str); 3] = [
        ("/", "text/html; charset=utf-8", PAGE_HTML),
        ("/page.css", "text/css; charset=utf-8", PAGE_CSS),
        ("/page.js", "text/javascript; charset=utf-8", PAGE_JS),
    ];

    #[test]
    fn page_routes() {
        for (path, content_type, body) in PAGE_ROUTES {
            let response = respond(&request("GET", path, b""), "");
            assert_eq!(response.status, 200, "{path}");
            assert_eq!(response.content_type, content_type, "{path}");
            assert_eq!(response.body, body, "{path}");
            assert!(!body.is_empty(), "{path}");
            assert_eq!(
                response.to_http(""),
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-cache\r\nContent-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\r\n{body}",
                    body.len()
                ),
                "{path}"
            );
        }
    }

    #[test]
    fn page_routes_with_a_wrong_method() {
        for (path, _, _) in PAGE_ROUTES {
            for method in ["POST", "HEAD", "OPTIONS", "BREW"] {
                let response = respond(&request(method, path, b""), "");
                assert_eq!(response.status, 405, "{method} {path}");
                assert_eq!(response.content_type, "application/json", "{method} {path}");
                assert_eq!(response.cache, "no-store", "{method} {path}");
                assert_eq!(response.extra, "Allow: GET\r\n", "{method} {path}");
            }
        }
    }

    /// The parts of `text` that are between `start` and the next `end`.
    fn between<'a>(text: &'a str, start: &str, end: &str) -> Vec<&'a str> {
        text.split(start)
            .skip(1)
            .map(|rest| rest.split(end).next().unwrap_or(rest))
            .collect()
    }

    #[test]
    fn page_loads_only_the_two_files_of_this_server() {
        let html = PAGE_HTML.to_ascii_lowercase();
        // One script and one style sheet, both by a path of this server.
        assert_eq!(
            between(&html, "<script", "</script>"),
            [" src=\"/page.js\">"]
        );
        assert_eq!(
            between(&html, "<link", ">"),
            [" rel=\"stylesheet\" href=\"/page.css\""]
        );
        assert_eq!(between(&html, "src=", ">"), ["\"/page.js\""]);
        // No inline style, no `style` attribute and no event attribute.
        for part in ["<style", "style=", "<img", "<iframe", "<object", "<form"] {
            assert!(!html.contains(part), "{part}");
        }
        for word in html.split_whitespace() {
            assert!(!(word.starts_with("on") && word.contains('=')), "{word}");
        }
        // The only addresses of another host are the three links: the factory, the project
        // page and the source.
        assert_eq!(
            between(&html, "href=\"", "\""),
            [
                "/page.css",
                "https://github.com/bettersandeep/lekha/blob/main/docs/factory.png",
                "https://bettersandeep.github.io/lekha/",
                "https://github.com/bettersandeep/lekha"
            ]
        );
        // The style sheet and the script name no other file and no other host.
        assert!(!PAGE_CSS.contains("url(") && !PAGE_CSS.contains("@import"));
        assert!(!PAGE_JS.contains("://") && !PAGE_JS.contains("import"));
        assert_eq!(between(PAGE_JS, "fetch(", ","), ["\"/query\""]);
    }

    #[test]
    fn page_content() {
        // The box, its label, the button and the result area.
        for part in [
            "<label for=\"sql\">",
            // The box holds a script, and has room for 6 lines.
            "<textarea id=\"sql\" rows=\"6\" ",
            // On load, the box holds the example with a table, `GROUP BY`, `ORDER BY` and `LIMIT`.
            ">CREATE TABLE t(a INTEGER, b INTEGER); INSERT INTO t VALUES(1, 10), (1, 20), \
             (2, 5); SELECT a, count(*), sum(b) FROM t GROUP BY a ORDER BY a DESC LIMIT 10\
             </textarea>",
            // The hint is one line below the button, as on the project page.
            "<p><button id=\"run\" type=\"button\">Run on the Raspberry Pi</button></p>\n\
             <p class=\"hint\">Ctrl or Cmd + Enter also runs. The button sends the script to the \
             Raspberry Pi that serves this page, which runs the engine.</p>\n<h3 id=\"result-title\">",
            // Each run is one request, so the page says that each run starts with a new database.
            "<p class=\"hint\">Each run starts with an empty database, so each example makes its \
             own tables.</p>",
            "<div id=\"result\"",
            "<pre id=\"curl\">curl --data-binary ",
        ] {
            assert!(PAGE_HTML.contains(part), "{part}");
        }
        // A result has a line with the row count, also "0 rows", as on the project page. An
        // error has the class `error`, and the style sheet draws it as a box with a thick left
        // border, so it does not look like a result.
        for part in [
            "return n === 1 ? \"1 row\" : `${n.toLocaleString(\"en-US\")} rows`;",
            "parts.push(paragraph(\"count\", rowCount(answer.rows.length)));",
            "if (answer.rows.length > 0) {",
            "parts.push(paragraph(\"error\", `Error: ${answer.error}`));",
        ] {
            assert!(PAGE_JS.contains(part), "{part}");
        }
        let error = between(PAGE_CSS, "\n.error {", "}");
        assert_eq!(error.len(), 1);
        for part in ["border-left-width: 4px;", "color: var(--error);"] {
            assert!(error[0].contains(part), "{part}");
        }
        assert!(PAGE_CSS.contains("\n.count {\n  margin-bottom: 4px;\n}"));
        // After "Run": the time of the engine from the header, and the time of the whole
        // request. Without the header, only the time of the whole request.
        for part in [
            "const match = /(?:^|,)\\s*engine;dur=(\\d+\\.\\d{3})\\s*(?:,|$)/.exec(header ?? \"\");",
            "return { answer, ms, engine: engineTime(response.headers.get(\"Server-Timing\")) };",
            "const took = engine === null ? \"\" : ` The engine took ${engine}\\u00a0ms.`;",
            "return `Answered by the Raspberry Pi.${took} The whole request took ${wholeTime(ms, engine)}\\u00a0ms.`;",
            "parts.push(paragraph(\"hint source\", timeNote(engine, ms)));",
            "show(reply.answer, reply.ms, reply.engine);",
        ] {
            assert!(PAGE_JS.contains(part), "{part}");
        }
        // Text from the server goes into the page as text.
        for part in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "document.write",
        ] {
            assert!(!PAGE_JS.contains(part), "{part}");
        }
    }

    /// Each time has the digits of its clock: the time of the engine is the text of the header,
    /// with 3 decimals, and the whole request is a time of the browser, with 1 decimal. The
    /// whole time is never shown lower than the time of the engine.
    #[test]
    fn page_shows_each_time_with_the_digits_of_its_clock() {
        for part in [
            "const ms = performance.now() - start;",
            "function wholeTime(ms, engine) {\n  \
             const tenths = engine === null ? 0 : Math.ceil(Math.round(Number(engine) * 1000) / 100);\n  \
             return Math.max(ms, tenths / 10).toFixed(1);\n}",
        ] {
            assert!(PAGE_JS.contains(part), "{part}");
        }
        assert!(!PAGE_JS.contains("Math.round(performance.now()"));
        assert!(!PAGE_JS.contains("toFixed(3)"));
        // The whole time and its unit are never on two lines, and nor is the time of the
        // engine or the limit of the size.
        assert_eq!(PAGE_JS.matches("\\u00a0ms.`").count(), 2);
        assert!(PAGE_JS.contains("\\u00a0bytes`"));
        assert!(PAGE_JS.contains("\\u00a0seconds`"));
        assert!(!PAGE_JS.contains(" ms."));
    }

    /// At 390 pixels the curl command wraps inside its box, with the padding on each side, the
    /// two links have a gap, and the first screen holds the box and the button.
    #[test]
    fn page_fits_a_small_screen() {
        // The rule of the curl command. Two lists of selectors before it also end with `pre`.
        let pre = between(PAGE_CSS, "so the box does not scroll. */\npre {", "}");
        assert_eq!(pre.len(), 1);
        for part in [
            "padding: 8px 12px;",
            "white-space: pre-wrap;",
            "overflow-wrap: anywhere;",
        ] {
            assert!(pre[0].contains(part), "{part}");
        }
        assert!(!pre[0].contains("overflow-x"));
        let links = "\n.links {\n  display: flex;\n  flex-wrap: wrap;\n  gap: 4px 16px;\n}";
        assert!(PAGE_CSS.contains(links));
        assert!(!PAGE_CSS.contains(".links a"));
        let at = PAGE_CSS.find("@media (max-width: 599px) {").unwrap();
        let small = &PAGE_CSS[at..];
        for part in [
            "padding-top: 16px;",
            ".lead {\n    font-size: 1rem;",
            ".made {\n    font-size: 0.875rem;",
        ] {
            assert!(small.contains(part), "{part}");
        }
    }

    /// The server refuses a long body from the headers and closes the connection, so the
    /// browser can see a failed request and not the status 413. The page measures the SQL
    /// with the limit of this server, and names the limit when no status came.
    /// No JavaScript runs in these tests: this reads the text of the script.
    #[test]
    fn page_names_the_size_limit_when_no_status_came() {
        assert!(PAGE_JS.contains(&format!("const MAX_BODY = {MAX_BODY};")));
        assert!(
            PAGE_JS.contains("const tooLong = new TextEncoder().encode(text).length > MAX_BODY;")
        );
        let (_, after) = PAGE_JS.split_once("} catch (error) {").unwrap();
        let (no_status, _) = after.split_once("} finally {").unwrap();
        assert!(no_status.contains("tooLong ? `${reason}. ${TOO_LONG}` : reason"));
        // The text for the status 413 and the text for no status are one text.
        assert!(PAGE_JS.contains("`the status was 413. ${TOO_LONG}`"));
        assert_eq!(PAGE_JS.matches("is longer than").count(), 1);
    }

    /// The heading of the list of examples that are not built yet.
    const NOT_BUILT: &str = "<h3>Not built yet: these give a clear error, never a guess</h3>";

    /// The two lists of examples of a page: the list "Examples that work" and the list that
    /// is not built yet. Each one runs to the end of its `<ul>`.
    fn lists(html: &str) -> (&str, &str) {
        let (_, after) = html.split_once("<h3>Examples that work</h3>").unwrap();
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

    /// The examples that work, each with its name and the answer of SQLite 3.46.1 for its
    /// statements, one by one in a new database (`yt sqlite`, 1 Dec 2026).
    const PAGE_EXAMPLES: [(&str, &str, &str); 10] = [
        (
            "Group, count and sort",
            "CREATE TABLE t(a INTEGER, b INTEGER); INSERT INTO t VALUES(1, 10), (1, 20), (2, 5); \
             SELECT a, count(*), sum(b) FROM t GROUP BY a ORDER BY a DESC LIMIT 10",
            r#"[["2","1","5"],["1","2","30"]]"#,
        ),
        (
            "Make a table and filter it with WHERE",
            "CREATE TABLE t(a INTEGER, b INTEGER); INSERT INTO t VALUES(1, 10), (2, 20), (3, 30); \
             SELECT a, b FROM t WHERE b > 10",
            r#"[["2","20"],["3","30"]]"#,
        ),
        (
            "Sort and keep the first rows",
            "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(3), (1), (4), (2); \
             SELECT a FROM t ORDER BY a DESC LIMIT 2",
            r#"[["4"],["3"]]"#,
        ),
        (
            "Join two tables",
            "CREATE TABLE t(a INTEGER); CREATE TABLE u(a INTEGER, b INTEGER); \
             INSERT INTO t VALUES(1), (2); INSERT INTO u VALUES(1, 10), (2, 20), (2, 30); \
             SELECT t.a, u.b FROM t CROSS JOIN u WHERE t.a = u.a ORDER BY u.b",
            r#"[["1","10"],["2","20"],["2","30"]]"#,
        ),
        (
            "Find rows with a subquery",
            "CREATE TABLE t(a INTEGER); CREATE TABLE u(a INTEGER); \
             INSERT INTO t VALUES(1), (2), (3); INSERT INTO u VALUES(2), (3), (4); \
             SELECT a FROM t WHERE a IN (SELECT a FROM u) ORDER BY a",
            r#"[["2"],["3"]]"#,
        ),
        (
            "Choose a value with CASE",
            "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(5), (50), (500); \
             SELECT a, CASE WHEN a < 10 THEN 1 WHEN a < 100 THEN 2 ELSE 3 END FROM t",
            r#"[["5","1"],["50","2"],["500","3"]]"#,
        ),
        (
            "Division by zero gives NULL, as in SQLite",
            "SELECT 1 / 0, 5 % 0",
            "[[null,null]]",
        ),
        (
            "Integer division drops the fraction, as in SQLite",
            "SELECT 7 / 2, -7 / 2, 7 % -2",
            r#"[["3","-3","1"]]"#,
        ),
        (
            "A comparison with NULL gives NULL",
            "SELECT 1 = NULL, NULL IS NULL, 2 <> 3",
            r#"[[null,"1","1"]]"#,
        ),
        (
            "Undo with ROLLBACK",
            "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); BEGIN; \
             INSERT INTO t VALUES(2), (3); ROLLBACK; SELECT count(*) FROM t",
            r#"[["1"]]"#,
        ),
    ];

    /// Each example that the page says works gives the rows of SQLite, and each other one an
    /// error.
    #[test]
    fn page_examples() {
        let (works, not_built) = lists(PAGE_HTML);
        let expected: Vec<(String, String)> = PAGE_EXAMPLES
            .iter()
            .map(|(name, sql, _)| (name.to_string(), sql.to_string()))
            .collect();
        assert_eq!(examples(works), expected);
        for (_, sql, rows) in PAGE_EXAMPLES {
            assert_eq!(
                query_json(sql),
                format!(r#"{{"ok":true,"rows":{rows}}}"#),
                "{sql}"
            );
        }
        // On load, the box holds the first example that works.
        assert_eq!(
            between(PAGE_HTML, "autocomplete=\"off\">", "</textarea>"),
            [between(works, "<button type=\"button\">", "</button>")[0]]
        );
        // SQLite 3.46.1 gives 4 for the first one, the row 1, 1 for the second one, and no row
        // and no error for the third one.
        assert_eq!(
            examples(not_built),
            [
                ("The operator <<", "SELECT 1 << 2"),
                (
                    "A join with ON",
                    "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); \
                     SELECT * FROM t JOIN t AS u ON t.a = u.a"
                ),
                ("A savepoint", "SAVEPOINT s")
            ]
            .map(|(name, sql)| (name.to_string(), sql.to_string()))
        );
        for (_, sql) in examples(not_built) {
            assert!(query_json(&sql).starts_with(r#"{"ok":false"#), "{sql}");
        }
        assert_eq!(
            query_json(&examples(not_built)[1].1),
            r#"{"ok":false,"error":"statement 3: unsupported syntax at Word(\"JOIN\")"}"#
        );
    }

    /// The examples that left the page when the list became 10 examples. Each one keeps a
    /// test here, with the answer of SQLite 3.46.1 (`yt sqlite`, 1 Dec 2026).
    #[test]
    fn examples_that_left_the_page_keep_their_answers() {
        for (sql, rows) in [
            ("SELECT NOT 0, NULL AND 0, NULL OR 1", r#"[["1","0","1"]]"#),
            (
                "SELECT 5 BETWEEN 1 AND 10, 3 IN (1, 2, 3), 4 NOT IN (1, NULL)",
                r#"[["1","1",null]]"#,
            ),
            ("SELECT CASE WHEN 1 < 2 THEN 10 ELSE 20 END", r#"[["10"]]"#),
            ("SELECT COALESCE(NULL, 5), NULLIF(3, 3)", r#"[["5",null]]"#),
            (
                "SELECT COUNT(*), COUNT(NULL), MAX(42)",
                r#"[["1","0","42"]]"#,
            ),
            ("SELECT CAST(2 + 3 * 4 AS INTEGER) AS answer", r#"[["14"]]"#),
            (
                "SELECT AVG(7), CAST(7 AS REAL) / 2, CAST(1 AS REAL) / 3",
                r#"[["7.0","3.5","0.333333333333333"]]"#,
            ),
            ("SELECT abs(-5)", r#"[["5"]]"#),
            (
                "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(2), (1); \
                 SELECT a FROM t ORDER BY 1",
                r#"[["1"],["2"]]"#,
            ),
            (
                "CREATE TABLE t(a INTEGER); CREATE TABLE u(b INTEGER); \
                 INSERT INTO t VALUES(1), (2); INSERT INTO u VALUES(10), (20); \
                 SELECT a, b FROM t CROSS JOIN u",
                r#"[["1","10"],["1","20"],["2","10"],["2","20"]]"#,
            ),
        ] {
            assert_eq!(
                query_json(sql),
                format!(r#"{{"ok":true,"rows":{rows}}}"#),
                "{sql}"
            );
            assert!(!PAGE_HTML.contains(&sql.replace('<', "&lt;")), "{sql}");
        }
    }

    /// The project page and this page have the same line about the factory and the same two
    /// lists of examples. Each lead names the Raspberry Pi.
    #[test]
    fn page_examples_are_those_of_the_project_page() {
        let site = include_str!("../../site/index.html");
        let (works, not_built) = lists(site);
        assert_eq!(lists(PAGE_HTML), (works, not_built));
        assert!(examples(works).len() <= 10);
        assert!(examples(not_built).len() >= 2);
        let made = |html: &str| between(html, "<p class=\"made\">", "</p>")[0].to_string();
        assert_eq!(made(PAGE_HTML), made(site));
        // The lead of this page: what a person can do, where the engine runs, the time, and
        // the rule.
        // A space that does not break keeps each number with its unit, and the last two words
        // on one line.
        assert_eq!(
            between(PAGE_HTML, "<p class=\"lead\">", "</p>")[0],
            "Type SQL and get an answer, with no install. A Raspberry Pi&nbsp;5 with 8&nbsp;GB in \
             the project owner's home serves this page and runs each script, and each answer \
             shows how long the engine took. lekha gives the same answer as SQLite, and when it \
             cannot answer, it says so and never&nbsp;guesses."
        );
        // The lead of the project page names both places where the engine runs.
        assert_eq!(
            between(site, "<p class=\"lead\">", "</p>")[0],
            "Type SQL and get an answer, with no install. The engine runs in two places: in your \
             browser for \"Run\", and on a Raspberry Pi&nbsp;5 with 8&nbsp;GB in the project \
             owner's home, which serves each \"Ask the Pi\". Each answer shows how long the \
             engine took. lekha gives the same answer as SQLite, and when it cannot answer, it \
             says so and never&nbsp;guesses."
        );
        // Each name is there one time.
        let mut names: Vec<String> = examples(works)
            .into_iter()
            .chain(examples(not_built))
            .map(|(name, _)| name)
            .collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    /// The example of the page with a transaction. SQLite 3.46.1 gives the count 1: the
    /// `ROLLBACK` undoes the two rows of the transaction. The section `mod transaction` of
    /// `docs/sqlite-measurements.md` has the measurement.
    #[test]
    fn page_example_with_a_transaction() {
        let (works, _) = lists(PAGE_HTML);
        let sql = "CREATE TABLE t(a INTEGER); INSERT INTO t VALUES(1); BEGIN; \
                   INSERT INTO t VALUES(2), (3); ROLLBACK; SELECT count(*) FROM t";
        let examples = examples(works);
        assert_eq!(
            examples.last(),
            Some(&("Undo with ROLLBACK".to_string(), sql.to_string()))
        );
        assert_eq!(query_json(sql), r#"{"ok":true,"rows":[["1"]]}"#);
        assert_eq!(
            query_json("SAVEPOINT s"),
            r#"{"ok":false,"error":"unsupported syntax at Word(\"SAVEPOINT\")"}"#
        );
    }

    /// The text of the function `underStep` of a script, from its first line to its last.
    fn under_step(js: &str) -> &str {
        let start = js.find("\nfunction underStep(note) {\n").unwrap() + 1;
        let end = start + js[start..].find("\n}\n").unwrap() + 2;
        &js[start..end]
    }

    /// A time of the browser that reads 0.0 was under one step of its clock (0.1 ms), and the
    /// line of the times says "under 0.1 ms" for it. The function is the one of the project
    /// page: a Python test of `site/` runs its pattern on the cases. No JavaScript runs here.
    #[test]
    fn page_shows_a_time_under_one_step_as_under_0_1_ms() {
        let site = include_str!("../../site/site.js");
        assert_eq!(
            under_step(PAGE_JS),
            "function underStep(note) {\n  \
             return note.replace(/(^|[^\\d.])0\\.0(?=\\xa0ms)/g, \"$1under 0.1\");\n}"
        );
        assert_eq!(under_step(PAGE_JS), under_step(site));
        // The line of the times goes through it after each answer.
        assert!(PAGE_JS.contains(
            "  parts.push(paragraph(\"hint source\", timeNote(engine, ms)));\n  \
             // The line of the times is the last part.\n  \
             const note = parts[parts.length - 1];\n  \
             note.textContent = underStep(note.textContent);\n  \
             result.replaceChildren(...parts);\n"
        ));
        assert_eq!(PAGE_JS.matches("underStep(").count(), 2);
    }

    /// The line below "Run" has a gap of 8 pixels to the button. When the links of the header
    /// wrap, their lines have the gap of the other paragraphs of the header, 8 pixels. The lead
    /// wraps each line as far as it fits. Each rule is for each width, not only a small screen.
    #[test]
    fn page_gaps_and_the_wrap_of_the_lead() {
        let at = |text: &str| {
            PAGE_CSS
                .find(text)
                .unwrap_or_else(|| panic!("not in page.css: {text}"))
        };
        let small = at("@media (max-width: 599px) {");
        // The paragraph right after the box holds "Run", and the hint is right after it.
        assert!(PAGE_HTML.contains(
            "</textarea>\n<p><button id=\"run\" type=\"button\">Run on the Raspberry Pi</button></p>\n<p class=\"hint\">"
        ));
        assert!(at("\n#sql + p + .hint {\n  margin-top: 8px;\n}\n") < small);
        assert!(at("\nheader p {\n  margin-top: 8px;\n") < small);
        let links = at("\n.links {\n  display: flex;\n  flex-wrap: wrap;\n  gap: 4px 16px;\n}\n");
        let row_gap = at("\n.links {\n  row-gap: 8px;\n}\n");
        assert!(links < row_gap && row_gap < small);
        assert!(at("\n.lead {\n  font-size: 1.125rem;\n  text-wrap: wrap;\n}\n") < small);
    }

    // Ticket #218: the server takes each of its limits from the engine, as the page of `site/`
    // does, so the two cannot differ.
    #[test]
    fn database_of_a_request_has_the_limits_of_the_engine() {
        assert_eq!(new_database().limits(), lekha::PUBLIC_LIMITS);
        assert_eq!(MAX_BODY, lekha::PUBLIC_SQL_BYTES);
        let limits = lekha::PUBLIC_LIMITS;
        assert!(limits.row_combinations.is_some() && limits.result_rows.is_some());
        assert!(limits.work.is_some());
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
            "+d.a".repeat((MAX_BODY - start.len() - 4) / 4)
        );
        assert!(
            sql.len() <= MAX_BODY && sql.len() > MAX_BODY - 8,
            "{}",
            sql.len()
        );
        let answer = query_json(&sql);
        assert!(
            answer.starts_with(r#"{"ok":false,"error":"statement 3: too much work: "#),
            "{answer}"
        );
        let limit = lekha::PUBLIC_LIMITS.work.unwrap_or_default();
        assert!(answer.ends_with(&format!("{limit} units\"}}")), "{answer}");
    }
}
