# lekha-server

A small HTTP server for the lekha SQL engine.
A client sends a SQL script and gets the answer as JSON.
A script is one statement, or more statements with a `;` between them.
The engine has no files, and it keeps its tables in memory.
The server makes a new database for each request and runs the whole script on it.
The answer is the rows of the last statement.
Nothing is kept after a request: a table that a request makes is gone after the answer, and a request cannot read or change the data of another request.
So a script that reads a table makes that table first.

The crate uses the engine and the Rust standard library, and nothing else.
It forbids `unsafe` code.
It is not part of the engine crate: the root `Cargo.toml` and the root `Cargo.lock` do not know it.

## Build and run

From the root of the repo:

```
cargo build --release --locked --manifest-path server/Cargo.toml
```

The binary is `server/target/release/lekha-server`.

```
LEKHA_ADDR=127.0.0.1:8080 server/target/release/lekha-server
```

The server prints one line at the start, with the address and the version of the engine.
Then it prints one line per request: the method, the path, the status, the bytes of the body, and the milliseconds.
A request that the server refuses before it routes it has `- -` as the method and the path.
The log never has the SQL text.

`lekha-server.service` is a systemd unit for a Raspberry Pi.
It expects the binary at `/usr/local/bin/lekha-server`.
The unit is not tested.

`sqlite-server/` is the same HTTP interface with real SQLite behind it, for the comparison on the page of the Pi.
It runs next to this server on `127.0.0.1:8081`, and the tunnel sends each path that starts with `/sqlite/` to it.
`sqlite-server/README.md` has its limits and the install steps.

## Environment variables

| Name | Default | Meaning |
| --- | --- | --- |
| `LEKHA_ADDR` | `127.0.0.1:8080` | The IP address and the port to listen on. A host name is not accepted. |
| `LEKHA_ALLOW_ORIGIN` | empty | When set, each response has `Access-Control-Allow-Origin` with this exact value, and each answer of `POST /query` also has `Access-Control-Expose-Headers: Server-Timing`. When empty, no response has a CORS header. |
| `LEKHA_SITE_DIR` | empty | When set, the folder of the built site (`site/dist`). The server reads its files into memory at the start and serves the same page as the project page. When empty, the server serves its own small page. |

An address that does not parse stops the server with exit code 2.
An address that the server cannot listen on stops it with exit code 1.
A `LEKHA_SITE_DIR` with no `index.html` stops the server with exit code 2, and a folder that the server cannot read stops it with exit code 1.

## The site, with LEKHA_SITE_DIR

The server reads each file of the folder and its subfolders once, at the start: `.html`, `.css`, `.js`, `.json`, `.svg` and `.wasm`.
It does not follow a symbolic link, and it skips each other file.
`GET /` returns `index.html`, and `GET /<path>` returns the file at that path in the folder.
The server answers only the paths of the files that it read, so a request cannot reach another file.
A change to the folder needs a restart of the server.
These responses have `Cache-Control: no-cache` and this header:

```
Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'
```

The page compiles two WebAssembly modules, lekha and SQLite, so the policy has `'wasm-unsafe-eval'`.
On the host `lekha.bettersandeep.com`, the page sends "Run on the Raspberry Pi" to `/query` of the same server.
`/health` and `/query` do not change.

## Routes

`GET /` returns the home page, as `text/html; charset=utf-8`.
`GET /page.css` returns its style sheet, as `text/css; charset=utf-8`.
`GET /page.js` returns its script, as `text/javascript; charset=utf-8`.

```
curl -i http://127.0.0.1:8080/
```

These three responses have `Cache-Control: no-cache` and this header:

```
Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'
```

Each other response has `Cache-Control: no-store` and no such policy.
"The home page" below says what the page does.

`GET /health` returns `{"ok":true,"engine":"lekha","version":"0.0.0"}`.

```
curl http://127.0.0.1:8080/health
```

`POST /query` runs the body as a SQL script, on a new database.

```
curl --data-binary 'SELECT 7 / 2, 1 / 0' http://127.0.0.1:8080/query
```

The answer is `{"ok":true,"rows":[["3",null]]}`.
Each value is a JSON string or `null`.
An integer is its decimal text, and a text value of a table is that text.
When the engine returns an error, the status is still 200 and the body is `{"ok":false,"error":"..."}`.

Each answer of the engine, one that works and one that is an error, has the header `Server-Timing: engine;dur=<milliseconds with 3 decimals>`, for example `Server-Timing: engine;dur=0.412`.
It is the time of the engine from the start of the script to the end of its last statement.
It does not count the new database and its limits, the read of the request, the JSON of the answer or the write of the answer.
After a panic of the engine, it is the time from the start of the script to the panic.
The panic hook of `main.rs` notes the time first (`note_panic`), before it writes the place of the panic, so the time does not count the message, the unwind or the answer.
When `LEKHA_ALLOW_ORIGIN` is set, the answer also has `Access-Control-Expose-Headers: Server-Timing`, so a page of that origin can read the header.
A request that the engine does not run, such as a body that is not UTF-8, has no such header.
The body is the same with the header.

```
curl --data-binary 'CREATE TABLE t(a INTEGER, b INTEGER); INSERT INTO t VALUES(1, 10), (2, 20), (3, 30); SELECT a, b FROM t WHERE b > 10' http://127.0.0.1:8080/query
```

The answer is `{"ok":true,"rows":[["2","20"],["3","30"]]}`: the rows of the last statement.
The form of the JSON is the same for one statement and for more.

- The statements run in order. One `;` after the last statement is allowed.
- A body with no statement, and an empty statement between two `;`, are errors.
- The script stops at the first statement that is an error. When the script has more than one statement, the error text starts with the number of that statement, from 1: `statement 2: no such column: b`. With one statement, the error text has no such start, as before the server ran scripts.
- A statement that is not the last one runs, and its rows are not in the answer.
- A last statement that is not a `SELECT` gives `{"ok":true,"rows":[]}`: a `CREATE TABLE`, a `CREATE INDEX`, an `INSERT`, a `DELETE`, a `DROP TABLE` or a `DROP INDEX`.
- "Limits" below has the three limits of a script: row combinations, result rows and work.

A real number is the text that SQLite gives for `CAST(<real> AS TEXT)`: `1.0`, `3.5`, `0.333333333333333`, `9.22337203685478e+18`.
`SELECT CAST(7 AS REAL) / 2, AVG(1)` gives `{"ok":true,"rows":[["3.5","1.0"]]}`.
The function `lekha::real_text` of the engine makes this text.

`OPTIONS /query` is the CORS preflight, and returns 204.
When `LEKHA_ALLOW_ORIGIN` is set, the response has `Access-Control-Allow-Methods`, `Access-Control-Allow-Headers` and `Access-Control-Max-Age`.

```
curl -i -X OPTIONS http://127.0.0.1:8080/query
```

Each other path returns 404.
A known path with a wrong method returns 405 with an `Allow` header.
A query string is ignored: `/health?a=1` is `/health`.
The body of each error status is `{"ok":false,"error":"..."}` with the name of the status.

## The home page

The page is three files in `page/`: `index.html`, `page.css` and `page.js`.
The binary holds them with `include_str!`, so there is no build step and the server reads no file at run time.
The page loads nothing from another host.
The HTML has no inline script, no inline style and no `style` attribute.

- A visitor types a SQL script in the box, which has room for 6 lines. The button "Run on the Raspberry Pi" sends it with `POST` to `/query` of the same server, the Pi that serves the page. Ctrl + Enter and Cmd + Enter in the box do the same, and a line below the button says so.
- Each run is one request, so each run starts with a new database. The page says that each run starts with an empty database, so each example makes its own tables.
- The lead of the header says that a person can type SQL and get an answer with no install, that a Raspberry Pi 5 with 8 GB in my home serves the page and runs each script, that each answer shows how long the engine took, and that the engine gives the same answer as SQLite or says that it cannot answer, and never guesses. The line after it is the same as on the project page: AI coding agents wrote the code, with a link to the picture of the factory.
- On load, the box holds the first example that works, and the page runs it: `CREATE TABLE t(a INTEGER, b INTEGER); INSERT INTO t VALUES(1, 10), (1, 20), (2, 5); SELECT a, count(*), sum(b) FROM t GROUP BY a ORDER BY a DESC LIMIT 10`.
- A result starts with a line that says how many rows it has: "1 row", "2 rows", also "0 rows". Rows show as a table, and a result with no row has no table. An error is a box with a thick left border in the colour of an error, so it does not look like a result. This is the form of the project page.
- Below the answer, one line has the time of the engine from the header `Server-Timing` and the time of the whole request: "Answered by the Raspberry Pi. The engine took 0.412 ms. The whole request took 182.4 ms." Without the header, the line has only the time of the whole request. Each time has the digits of its clock: the time of the engine is the text of the header, with 3 decimals, and the whole request is a time of the browser, with 1 decimal. A time of the browser that reads `0.0` was under one step of its clock, so the line says "under 0.1 ms" for it, as on the project page. The whole time is never shown lower than the time of the engine. A space that does not break keeps each number with its unit.
- When the status is not 200, the body is not the JSON of `POST /query`, or no answer comes in 5 seconds, the page says that the server did not answer, with the status when there is one. For status 413 it also says that the SQL is longer than 2,000 bytes. The server refuses such a request from its headers and closes the connection, so the browser can see a failed request and no status. The page measures the SQL as UTF-8, and when it is longer than 2,000 bytes and no status came, it says so too. It still sends the request.
- The page has the list "Examples that work" and the list "Not built yet: these give a clear error, never a guess", the same names and texts as `site/index.html`. A test compares the two pages. Each example is a short name and its SQL on a button. The 10 examples that work show a table with `GROUP BY`, `ORDER BY` and `LIMIT` (the first one), `WHERE`, `ORDER BY` with `LIMIT`, `CROSS JOIN`, a subquery with `IN`, `CASE`, division by zero, integer division, a comparison with NULL, and `ROLLBACK` (the last one, which gives the count 1). A test checks the rows of each one against the answer of SQLite. The three examples that are not built yet are `SELECT 1 << 2`, a `JOIN` with `ON` and `SAVEPOINT s`. A click on an example puts it in the box and runs it.
- The page shows the `curl` command for `POST /query` with its own host, from `location.origin`. A long command wraps inside its box, with the padding on each side, so the box never scrolls sideways.
- The lead keeps "Pi 5", "8 GB" and its last two words together with a space that does not break. It has `text-wrap: wrap`, so each line takes the words that fit: with `text-wrap: pretty`, two of its lines ended about 25% short at 390 pixels. The line below "Run" has a gap of 8 pixels to the button. The two links of the header have a gap of 16 pixels between them, and when they wrap, a gap of 8 pixels, the gap of the other paragraphs of the header. Below 600 pixels the gaps, the lead and the line on the factory are smaller, as on the project page, so at 390 by 844 pixels the first screen holds the box and "Run".
- Text from the server goes into the page with `textContent`, never as HTML.
- The look is the look of the live page. `page/page.css` is a copy of the rules of `site/site.css` that the page needs, with the line with the count of rows, the box of an error and the rules for a small screen, and one new rule for the `curl` command. It does not have the rule of `site/site.css` for the name of an example, so on this page the name of an example is plain text above its button.

The page has no icon. The policy has `default-src 'none'`, so the browser loads no image.

## Limits

- One request per connection. Each response has `Connection: close`.
- 4 worker threads and a queue of 16 connections. When the queue is full, the answer is 503.
- 5 seconds to send the full request, and 5 seconds for each write. A request that is not complete in time gets 408.
- 8 KB for the request line and the headers. More gives 431.
- 2,000 bytes for the body, which is the whole script. More gives 413.
- `Content-Length` is necessary on `POST`. A request without it, or with `Transfer-Encoding`, gets 411.
- The body must be UTF-8. Other bytes give 400, and so does each malformed request.
- 100,000 row combinations for one request. A `SELECT` with `FROM` reads one row combination for each combination of one row of each of its tables, also when its `WHERE` keeps few of them: 3 tables of 10 rows each are 1,000. The limit is one budget for all `SELECT`s of the script, not one for each `SELECT`. The `SELECT` of an `INSERT ... SELECT` is one of them, for this limit and for the next one. A `SELECT` that takes the count above it is an error before it reads a row, and the script stops there: `too many row combinations: this SELECT reads 60000, the statements before it read 60000, and the limit is 100000`. The status is 200.
- 1,000 rows for an answer. A `SELECT` whose result has more rows is an error, `the result has more than 1000 rows`, and it stops at row 1,001. This holds for each `SELECT` of the script, also for one that is not the last statement, so the server never holds a larger result. The status is 200.
- 1,000,000 work units for one request: the work limit of the engine (`Database::set_work_limit`). It counts the rows that each statement reads, writes and sorts, each operator, comparison and function call, each key that a write changes and each entry of the undo log of a transaction. A script with a `WHERE` of 2,000 bytes on 100,000 row combinations, or with many `INSERT`s into a table with 30 unique indexes, is within the limits above and not within this one. The statement that takes the count above it is an error that changes nothing, and the script stops there: `statement 3: too much work: the statements of this database need more than the work limit of 1000000 units`. The work of a statement that is an error stays counted, and a `ROLLBACK` gives back no work. A `ROLLBACK` never fails on this limit. The status is 200. The section "The limits" of the `README.md` at the root has each kind of unit.
- The three limits are settings of the engine, and the server takes them from the constant `lekha::PUBLIC_LIMITS` of the engine, with `Database::set_limits`. The size of the body is `lekha::PUBLIC_SQL_BYTES`. The page of `site/` takes the same constants, so it gives the same answer for the same script. The tests `database_of_a_request_has_the_limits_of_the_engine` and `long_where_on_100000_row_combinations_ends_with_the_work_limit` of `src/lib.rs` check them.
- No time limit for one request. The engine limits the nesting and the size of an expression, and the work limit bounds the work of each statement: of a `SELECT`, of each write with its keys, and of each `CREATE INDEX`, `DROP INDEX` and `ROLLBACK`. The rows of a table are bound too: a script adds rows with the lists of its `INSERT`s, which fit in the 2,000 bytes, and with the `SELECT` of an `INSERT`, which the limits count. The engine reads the tokens of a statement one time and makes a tree for each expression. For each row combination it computes the value of each expression of the `SELECT` from its tree, and it does not read the tokens again.
- When the server refuses a request before it reads all of it, it closes the connection. A client that is still sending can see a reset connection and not the status.

## What it does not do

- No TLS. A tunnel or a proxy in front of the server does that.
- No authentication. Each client that can connect can run a script.
- No state between requests. No table and no row is kept after the answer.
- No rate limit. The proxy in front must do it. Four slow clients can hold the four workers for 5 seconds each.
- No keep-alive, no chunked body, no compression.

## Tests

```
docker run --rm --network none -v "$PWD":/src:ro yantra-rust:1.96.1 sh -c 'cp -r /src /tmp/w && cd /tmp/w/server && cargo fmt --check && cargo clippy --locked --offline --all-targets -- -D warnings && cargo test --locked --offline'
```

Run this from the root of the repo.
`yantra/README.md` says how to make the image `yantra-rust:1.96.1`.
The tests in `tests/http.rs` start the server on a free port of `127.0.0.1` and talk to it with a TCP stream.
`cargo test -- --nocapture` prints each request and its raw response.
The CI of the repo does not run these tests.
