//! Starts the server inside the test process and talks to it over loopback.
//! `cargo test -- --nocapture` prints each request and its raw response.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use lekha_server::{Config, SiteFile, load_site, serve};

const LONG: Duration = Duration::from_secs(5);
const SHORT: Duration = Duration::from_millis(300);
const HEALTH: &[u8] = b"GET /health HTTP/1.1\r\nHost: test\r\n\r\n";

fn start(allow_origin: &str, timeout: Duration) -> SocketAddr {
    start_with_site(allow_origin, timeout, Vec::new())
}

fn start_with_site(allow_origin: &str, timeout: Duration, site: Vec<SiteFile>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let config = Config {
        allow_origin: allow_origin.to_string(),
        timeout,
        log: false,
        site,
    };
    thread::spawn(move || serve(listener, config));
    addr
}

/// Sends the bytes and returns all that the server sends before it closes.
/// The read timeout makes a server that hangs fail the test.
fn send(addr: SocketAddr, request: &[u8]) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    // The server can close before it reads all of a request that it refuses.
    // Then the write or the read can fail, but the answer is in `answer`.
    let _ = stream.write_all(request);
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer).into_owned();
    println!("> {}\n< {answer}\n", request.escape_ascii());
    answer
}

fn post(addr: SocketAddr, sql: &str) -> String {
    let head = format!(
        "POST /query HTTP/1.1\r\nHost: test\r\nContent-Length: {}\r\n\r\n",
        sql.len()
    );
    send(addr, format!("{head}{sql}").as_bytes())
}

fn status(answer: &str) -> &str {
    answer.get(..12).unwrap_or(answer)
}

fn body(answer: &str) -> &str {
    answer.split_once("\r\n\r\n").map_or("", |(_, body)| body)
}

#[test]
fn health() {
    let answer = send(start("", LONG), HEALTH);
    assert_eq!(status(&answer), "HTTP/1.1 200");
    for header in [
        "Content-Type: application/json\r\n",
        "Connection: close\r\n",
        "X-Content-Type-Options: nosniff\r\n",
        "Cache-Control: no-store\r\n",
    ] {
        assert!(answer.contains(header), "{answer}");
    }
    let expected = format!(
        r#"{{"ok":true,"engine":"lekha","version":"{}"}}"#,
        lekha::VERSION
    );
    assert_eq!(body(&answer), expected);
    assert!(answer.contains(&format!("Content-Length: {}\r\n", expected.len())));
}

#[test]
fn query() {
    let addr = start("", LONG);
    let answer = post(addr, "SELECT 7 / 2, -7 / 2, 7 % -2");
    assert_eq!(status(&answer), "HTTP/1.1 200");
    assert_eq!(body(&answer), r#"{"ok":true,"rows":[["3","-3","1"]]}"#);
    assert_eq!(
        body(&post(addr, "SELECT 1 / 0")),
        r#"{"ok":true,"rows":[[null]]}"#
    );
    let answer = post(addr, "SELECT 1 FROM t");
    assert_eq!(status(&answer), "HTTP/1.1 200");
    assert!(
        body(&answer).starts_with(r#"{"ok":false,"error":""#),
        "{answer}"
    );
}

/// The number of the header `Server-Timing: engine;dur=<n>`, when it has 3 decimals.
fn engine_ms(answer: &str) -> Option<f64> {
    let head = answer.split_once("\r\n\r\n")?.0;
    let value = head
        .split("\r\n")
        .find_map(|line| line.strip_prefix("Server-Timing: engine;dur="))?;
    let (whole, decimals) = value.split_once('.')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || !digits(decimals) || decimals.len() != 3 {
        return None;
    }
    value.parse().ok()
}

/// An answer that works and an answer that is an error both have the time of the engine.
/// The body is the same as without the header.
#[test]
fn query_answers_have_the_time_of_the_engine() {
    let addr = start("", LONG);
    let answer = post(addr, "SELECT 7 / 2");
    assert!(engine_ms(&answer).is_some(), "{answer}");
    assert_eq!(body(&answer), r#"{"ok":true,"rows":[["3"]]}"#);
    let answer = post(addr, "SELECT 1 FROM t");
    assert!(engine_ms(&answer).is_some(), "{answer}");
    assert_eq!(body(&answer), r#"{"ok":false,"error":"no such table: t"}"#);
    // A request that the engine does not run has no time.
    assert!(engine_ms(&send(addr, HEALTH)).is_none());
    assert!(engine_ms(&post(addr, &" ".repeat(2001))).is_none());
}

/// A request is a script: its statements run on one new database, and the next request
/// starts with no table. The rows are the answer of SQLite 3.46.1 for the same statements.
#[test]
fn query_with_a_script() {
    let addr = start("", LONG);
    let script = "CREATE TABLE t(a INTEGER, b INTEGER);\n\
                  INSERT INTO t VALUES(1, 10), (2, 20), (3, 30);\n\
                  SELECT a, b FROM t WHERE b > 10;";
    let answer = post(addr, script);
    assert_eq!(status(&answer), "HTTP/1.1 200");
    assert_eq!(
        body(&answer),
        r#"{"ok":true,"rows":[["2","20"],["3","30"]]}"#
    );
    assert_eq!(
        body(&post(addr, "SELECT a FROM t")),
        r#"{"ok":false,"error":"no such table: t"}"#
    );
    // Two SELECTs of 60,000 row combinations each are above the limit of one request.
    let select = "SELECT 1 FROM d, d, d, d, s WHERE 0";
    let tables = "CREATE TABLE d(a INTEGER); CREATE TABLE s(a INTEGER); \
                  INSERT INTO d VALUES(0),(1),(2),(3),(4),(5),(6),(7),(8),(9); \
                  INSERT INTO s VALUES(0),(1),(2),(3),(4),(5)";
    assert_eq!(
        body(&post(addr, &format!("{tables}; {select}"))),
        r#"{"ok":true,"rows":[]}"#
    );
    let answer = post(addr, &format!("{tables}; {select}; {select}"));
    assert_eq!(status(&answer), "HTTP/1.1 200");
    assert_eq!(
        body(&answer),
        concat!(
            r#"{"ok":false,"error":"statement 6: too many row combinations: "#,
            r#"this SELECT reads 60000, the statements before it read 60000, "#,
            r#"and the limit is 100000"}"#
        )
    );
    // 10,000 rows are more than the 1,000 rows of an answer.
    assert_eq!(
        body(&post(addr, &format!("{tables}; SELECT 1 FROM d, d, d, d"))),
        r#"{"ok":false,"error":"statement 5: the result has more than 1000 rows"}"#
    );
    assert_eq!(status(&send(addr, HEALTH)), "HTTP/1.1 200");
}

#[test]
fn index_not_found_and_wrong_method() {
    let addr = start("", LONG);
    let answer = send(addr, b"GET / HTTP/1.1\r\nHost: test\r\n\r\n");
    assert_eq!(status(&answer), "HTTP/1.1 200");
    assert!(
        answer.contains("Content-Type: text/html; charset=utf-8\r\n"),
        "{answer}"
    );
    assert!(body(&answer).starts_with("<!doctype html>"), "{answer}");
    let answer = send(addr, b"GET /nothing HTTP/1.1\r\nHost: test\r\n\r\n");
    assert_eq!(status(&answer), "HTTP/1.1 404");
    let answer = send(addr, b"GET /query HTTP/1.1\r\nHost: test\r\n\r\n");
    assert_eq!(status(&answer), "HTTP/1.1 405");
    assert!(answer.contains("Allow: POST, OPTIONS\r\n"), "{answer}");
}

/// The home page and its two files, over a TCP stream.
#[test]
fn page_files() {
    let addr = start("", LONG);
    for (path, content_type) in [
        ("/", "text/html; charset=utf-8"),
        ("/page.css", "text/css; charset=utf-8"),
        ("/page.js", "text/javascript; charset=utf-8"),
    ] {
        let get = format!("GET {path} HTTP/1.1\r\nHost: test\r\n\r\n");
        let answer = send(addr, get.as_bytes());
        assert_eq!(status(&answer), "HTTP/1.1 200");
        for header in [
            format!("Content-Type: {content_type}\r\n"),
            format!("Content-Length: {}\r\n", body(&answer).len()),
            "X-Content-Type-Options: nosniff\r\n".to_string(),
            "Cache-Control: no-cache\r\n".to_string(),
            "Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n".to_string(),
        ] {
            assert!(answer.contains(&header), "{header} {answer}");
        }
        assert!(!body(&answer).is_empty(), "{answer}");
        let post = format!("POST {path} HTTP/1.1\r\nHost: test\r\nContent-Length: 0\r\n\r\n");
        let answer = send(addr, post.as_bytes());
        assert_eq!(status(&answer), "HTTP/1.1 405");
        assert!(answer.contains("Allow: GET\r\n"), "{answer}");
    }
}

/// With LEKHA_SITE_DIR, the server serves the built site from memory: each file of a known
/// type, with its type and the policy of the site. No other path, file or method gets a file.
#[test]
fn site_files() {
    let dir = std::env::temp_dir().join(format!("lekha-site-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("vendor/sql.js")).unwrap();
    std::fs::write(dir.join("index.html"), "<p>site</p>").unwrap();
    std::fs::write(dir.join("site.js"), "let a = 1;").unwrap();
    std::fs::write(
        dir.join("vendor/sql.js/sql-wasm.wasm"),
        b"\0asm\x01\0\0\0\xff",
    )
    .unwrap();
    std::fs::write(dir.join("vendor/sql.js/README.md"), "not served").unwrap();
    std::fs::write(dir.join("../lekha-secret.json"), "{}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", dir.join("link.json")).unwrap();
    let site = load_site(&dir).unwrap();
    let mut paths: Vec<&str> = site.iter().map(|file| file.path.as_str()).collect();
    paths.sort();
    assert_eq!(paths, ["/", "/site.js", "/vendor/sql.js/sql-wasm.wasm"]);
    let addr = start_with_site("", LONG, site);
    for (path, content_type, length) in [
        ("/", "text/html; charset=utf-8", 11),
        ("/site.js", "text/javascript; charset=utf-8", 10),
        ("/vendor/sql.js/sql-wasm.wasm", "application/wasm", 9),
    ] {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.set_read_timeout(Some(LONG)).unwrap();
        stream
            .write_all(format!("GET {path}?x=1 HTTP/1.1\r\nHost: test\r\n\r\n").as_bytes())
            .unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).unwrap();
        let head = String::from_utf8_lossy(&bytes[..bytes.len() - length]).to_string();
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
        for header in [
            format!("Content-Type: {content_type}\r\n"),
            format!("Content-Length: {length}\r\n"),
            "Cache-Control: no-cache\r\n".to_string(),
            "Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\r\n".to_string(),
        ] {
            assert!(head.contains(&header), "{header} {head}");
        }
    }
    for path in [
        "/index.html",
        "/vendor/sql.js/README.md",
        "/link.json",
        "/../lekha-secret.json",
        "/vendor/../site.js",
        "/vendor/sql.js",
    ] {
        let answer = send(
            addr,
            format!("GET {path} HTTP/1.1\r\nHost: test\r\n\r\n").as_bytes(),
        );
        assert_eq!(status(&answer), "HTTP/1.1 404", "{path} {answer}");
    }
    // The routes of the engine stay.
    assert!(post(addr, "SELECT 1").contains("\"rows\":[[\"1\"]]"));
    let answer = send(
        addr,
        b"POST / HTTP/1.1\r\nHost: test\r\nContent-Length: 0\r\n\r\n",
    );
    assert_eq!(status(&answer), "HTTP/1.1 405");
    let _ = std::fs::remove_file(dir.join("../lekha-secret.json"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn oversized_body_is_413() {
    let addr = start("", LONG);
    assert_eq!(status(&post(addr, &" ".repeat(2001))), "HTTP/1.1 413");
    assert_eq!(status(&send(addr, HEALTH)), "HTTP/1.1 200");
}

#[test]
fn garbage_is_400_and_the_server_still_answers() {
    let addr = start("", LONG);
    let answer = send(addr, b"\x00\xff\x16\x03\x01 garbage \r\n\r\n");
    assert_eq!(status(&answer), "HTTP/1.1 400");
    assert_eq!(status(&send(addr, HEALTH)), "HTTP/1.1 200");
}

#[test]
fn silent_client_is_dropped_by_the_timeout() {
    let addr = start("", SHORT);
    let begin = Instant::now();
    let answer = send(addr, b"");
    assert_eq!(status(&answer), "HTTP/1.1 408");
    assert!(begin.elapsed() >= SHORT - Duration::from_millis(50));
    assert_eq!(status(&send(addr, HEALTH)), "HTTP/1.1 200");
}

#[test]
fn slow_client_is_cut_at_the_deadline() {
    let addr = start("", SHORT);
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let begin = Instant::now();
    let mut answer = [0u8; 12];
    // One byte each 100 ms. Each read of the server gets a byte in time,
    // so only a deadline for the whole request stops this client.
    loop {
        let _ = stream.write_all(b"G");
        match stream.read(&mut answer) {
            Ok(0) => panic!("the server closed without an answer"),
            Ok(_) => break,
            Err(_) => assert!(begin.elapsed() < LONG, "the server did not cut the client"),
        }
    }
    assert_eq!(&answer, b"HTTP/1.1 408");
    assert_eq!(status(&send(addr, HEALTH)), "HTTP/1.1 200");
}

#[test]
fn cors_headers_only_when_configured() {
    let preflight = b"OPTIONS /query HTTP/1.1\r\nHost: test\r\nOrigin: https://a.example\r\n\r\n";
    let addr = start("https://a.example", LONG);
    let answer = send(addr, preflight);
    assert_eq!(status(&answer), "HTTP/1.1 204");
    for header in [
        "Access-Control-Allow-Origin: https://a.example\r\n",
        "Access-Control-Allow-Methods: POST, OPTIONS\r\n",
        "Access-Control-Allow-Headers: content-type\r\n",
        "Access-Control-Max-Age: 600\r\n",
    ] {
        assert!(answer.contains(header), "{answer}");
    }
    let allow = "Access-Control-Allow-Origin: https://a.example\r\n";
    let expose = "Access-Control-Expose-Headers: Server-Timing\r\n";
    // The answer of POST /query lets the project page read the time of the engine.
    for sql in ["SELECT 1", "SELECT 1 FROM t"] {
        let answer = post(addr, sql);
        assert!(answer.contains(allow), "{answer}");
        assert!(answer.contains(expose), "{answer}");
        assert!(engine_ms(&answer).is_some(), "{answer}");
    }
    assert!(send(addr, b"garbage\r\n\r\n").contains(allow));

    let addr = start("", LONG);
    let answer = send(addr, preflight);
    assert_eq!(status(&answer), "HTTP/1.1 204");
    assert!(!answer.contains("Access-Control"), "{answer}");
    let answer = post(addr, "SELECT 1");
    assert!(!answer.contains("Access-Control"), "{answer}");
    assert!(engine_ms(&answer).is_some(), "{answer}");
}

#[test]
fn thirty_parallel_requests_all_get_an_answer() {
    let addr = start("", LONG);
    let clients: Vec<_> = (0..30)
        .map(|_| thread::spawn(move || post(addr, "SELECT 1")))
        .collect();
    for client in clients {
        let answer = client.join().unwrap();
        let status = status(&answer);
        assert!(
            status == "HTTP/1.1 200" || status == "HTTP/1.1 503",
            "{answer}"
        );
    }
}

#[test]
fn full_queue_is_503() {
    let addr = start("", LONG);
    // Silent clients hold the 4 workers. The pause lets each worker take one.
    // More silent clients then fill the 16 places in the queue.
    let mut silent: Vec<TcpStream> = (0..4).map(|_| TcpStream::connect(addr).unwrap()).collect();
    thread::sleep(Duration::from_millis(300));
    silent.extend((0..20).map(|_| TcpStream::connect(addr).unwrap()));
    let answer = send(addr, HEALTH);
    assert_eq!(status(&answer), "HTTP/1.1 503");
    // The clients close, the workers see the end of each stream, and the queue empties.
    drop(silent);
    let begin = Instant::now();
    while status(&send(addr, HEALTH)) != "HTTP/1.1 200" {
        assert!(begin.elapsed() < LONG, "the server did not recover");
        thread::sleep(Duration::from_millis(20));
    }
}

/// The largest statements that fit in the body do not overflow the stack of a worker.
/// A stack overflow stops the whole process, so the test process would stop here.
#[test]
fn largest_statements_do_not_stop_the_server() {
    let addr = start("", LONG);
    let sum = format!("SELECT {}1", "1+".repeat(996));
    assert_eq!(sum.len(), 2000);
    assert_eq!(body(&post(addr, &sum)), r#"{"ok":true,"rows":[["997"]]}"#);
    for sql in [
        format!("SELECT {}1{}", "(".repeat(996), ")".repeat(996)),
        format!("SELECT {}1", "- ".repeat(996)),
        format!("SELECT {}1", "NOT ".repeat(498)),
        format!("SELECT {}1", "CASE WHEN ".repeat(199)),
        format!("SELECT {}1", "1,".repeat(996)),
    ] {
        let answer = post(addr, &sql);
        assert_eq!(status(&answer), "HTTP/1.1 200");
        assert!(body(&answer).starts_with(r#"{"ok":"#), "{answer}");
    }
    assert_eq!(status(&send(addr, HEALTH)), "HTTP/1.1 200");
}
