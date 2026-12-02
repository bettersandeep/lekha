# sqlite-server

Real SQLite behind the HTTP interface of `lekha-server`.
The Raspberry Pi runs it next to `lekha-server`, so a visitor can run one script on lekha and on real SQLite, on the same hardware, and compare the two answers and the two times.
The goal of lekha is the speed of SQLite, so the page must show the real gap.

`server.py` is one file of Python 3.11 or newer, with its standard library only: `sqlite3`, `socket`, `threading`, `queue`.
It has no dependency, and no build step.
The SQLite is the one that the `sqlite3` module of that Python links. On Raspberry Pi OS 12 that is the SQLite of Debian, not the SQLite 3.46.1 of `ci/compare/`. `GET /health` names the version.

## Run

```
SQLITE_SERVER_ADDR=127.0.0.1:8081 python3 -I sqlite-server/server.py
```

The server prints one line at the start, with the address and the version of SQLite.
Then it prints one line per request, in the form of `lekha-server`: the method, the path, the status, the bytes of the body and the milliseconds, for example `POST /query 200 in=27 ms=3`.
A request that the server refuses before it routes it has `- -` as the method and the path.
The log never has the SQL text.

| Name | Default | Meaning |
| --- | --- | --- |
| `SQLITE_SERVER_ADDR` | `127.0.0.1:8081` | The IP address and the port: `a.b.c.d:port` or `[v6]:port`. A host name is not accepted. |
| `LEKHA_ALLOW_ORIGIN` | empty | The variable of `lekha-server`, with the same meaning. When set, each response has `Access-Control-Allow-Origin` with this exact value, and each answer of `POST /query` also has `Access-Control-Expose-Headers: Server-Timing`. When empty, no response has a CORS header. |

An address that does not parse stops the server with exit code 2, and an address that it cannot listen on with exit code 1.

## Routes

The routes, the body rules and the answers are those of `lekha-server` (`server/README.md`), without the home page.

- `POST /query` runs the body as a SQL script on a new SQLite database in memory, one statement at a time, and answers `{"ok":true,"rows":[...]}` with the rows of the last statement.
- `GET /health` answers `{"ok":true,"engine":"sqlite","version":"3.40.1"}`, with the version of the SQLite that runs.
- `OPTIONS /query` is the CORS preflight, and answers 204.
- `/sqlite/query` and `/sqlite/health` are the same routes. The tunnel of the Pi sends each path that starts with `/sqlite/` to this server and does not change the path.

```
curl -i --data-binary 'SELECT 7 / 2, 1 / 0, CAST(7 AS REAL) / 2' http://127.0.0.1:8081/query
```

The answer is `{"ok":true,"rows":[["3",null,"3.5"]]}`, with the header `Server-Timing: engine;dur=<milliseconds with 3 decimals>`.

- Each value is a JSON string or `null`, as in `lekha-server`. An integer is its decimal text. A real is the text of SQLite for `CAST(<real> AS TEXT)`, which this server asks of SQLite: `1.0`, `3.5`, `1.0e+15`, `Inf`.
- A blob, and a text whose bytes are not UTF-8, have no such text. The answer is then an error: `this server cannot print a blob`, `this server cannot print a text that is not UTF-8`.
- An error is `{"ok":false,"error":"<text>"}` with status 200. The text is the text of SQLite. When the script has more than one statement, it starts with the number of the statement: `statement 2: no such column: b`.
- The script rules are those of `lekha-server`, so the two servers number the statements of a script the same way. A body with no statement is `the script has no statement`. An empty statement between two `;` is `statement <n>: the statement is empty`. One `;` after the last statement is allowed. The script stops at the first statement that is an error.
- A `;` ends a statement only when the text up to it is a complete statement for SQLite (`sqlite3_complete`). So a `;` in a string, in a comment or in the body of a `CREATE TRIGGER` does not end it. `lekha-server` cuts at each `;`.
- `Server-Timing` is the time of SQLite from the start of the first statement to the end of the last one, with the read of its rows. It does not count the new database and its limits, the read of the request, the JSON or the write. A request that SQLite does not run, such as a body that is not UTF-8, has no such header.

## Limits

Each limit is at least as strict as the limit of `lekha-server`, so a stranger cannot use this server for more than the other one.

| Limit | Value | What it is for |
| --- | --- | --- |
| Body | 2,000 bytes. More gives 413. | The size of a script, as `lekha-server`. |
| Request line and headers | 8 KB. More gives 431. | As `lekha-server`. |
| Time to send the request | 5 seconds for the whole request, and 5 seconds for each write. Then 408. | A slow client cannot hold a worker. |
| `Content-Length` | Necessary on `POST`. Without it, or with `Transfer-Encoding`, 411. | As `lekha-server`. |
| Requests at a time | 4 workers and a queue of 16. A full queue gives 503. | At most 4 scripts run at a time. |
| Requests of one client address | 30 in 10 seconds. More gives 429. A refused request does not count. Behind the tunnel, the address is the one in `CF-Connecting-IP`. | One client cannot take each worker. |
| Rows | 1,000 for each statement. More is the error `the result has more than 1000 rows`. | The server never holds a larger result. As `lekha-server`. |
| Size of the result | 1,000,000 bytes for each statement: the UTF-8 bytes of each text, the bytes of each blob, and 8 bytes for each other value. More is the error `the result has more than 1000000 bytes`. | The rows are Python objects, outside the heap limit of SQLite. Without it, 1,000 rows of long texts take more than `MemoryMax=256M` and systemd kills the service. |
| Time | 50,000,000 steps of SQLite for the script. The statement that goes above is stopped, with the error `the time limit stopped this statement after 50000000 steps of SQLite`. | A script that runs for ever, such as a recursive `WITH` with no end, stops. A step is one instruction of the virtual machine of SQLite. The progress handler (`set_progress_handler`) counts them in groups of 1,000. A count does not change with the load of the Pi, and a wall clock would. |
| `SQLITE_LIMIT_SQL_LENGTH` | 4,000 bytes | Twice the body, so the SQL that SQLite writes itself for a statement of 2,000 bytes fits, such as the SQL of `ALTER TABLE`. The default is 1,000,000,000. |
| `SQLITE_LIMIT_EXPR_DEPTH` | 100 | The depth of an expression. The default is 1,000. |
| `SQLITE_LIMIT_COLUMN` | 100 | The columns of a table, an index, a result, a `GROUP BY` or an `ORDER BY`. The default is 2,000. |
| `SQLITE_LIMIT_ATTACHED` | 0 | No attached database. |
| `SQLITE_LIMIT_LENGTH` | 100,000 bytes | The size of one text, blob or row. One row of a result is at most 100 columns of 100,000 bytes, which Python reads before the size of the result counts it. The default is 1,000,000,000. |
| `PRAGMA max_page_count` | 4,096 pages of 4,096 bytes: 16 MB | The size of one database. More is the error `database or disk is full`. |
| `PRAGMA temp_store` | `MEMORY` | Temporary tables and indexes stay in memory. |
| `PRAGMA hard_heap_limit` | 128 MB | All the memory of SQLite in the process, for the 4 workers together. Above it, a statement is the error `out of memory`. |

These statements are refused before they run, with an error that names them:

- `ATTACH`: it opens a file. Error: `this server refuses ATTACH: it opens a file`.
- `VACUUM INTO`: it writes a file. Error: `this server refuses VACUUM INTO: it writes a file`.
- `VACUUM`: SQLite runs it with an `ATTACH` of its own, which the limit of 0 attached databases stops. Error: `this server refuses VACUUM: SQLite runs it with ATTACH`.
- `load_extension()`: it reads a file and runs its code. Error: `this server refuses load_extension: it reads a file`.
- Each `PRAGMA` that is not on the list below. Some change the process (`hard_heap_limit`, `soft_heap_limit`, `threads`), a directory (`temp_store_directory`) or the limits of this server (`max_page_count`, `page_size`, `temp_store`, `cache_size`, `mmap_size`). Error: `this server refuses PRAGMA <name>`.

The pragmas that run read the schema of the database of the request or change a setting of that database only: `application_id`, `collation_list`, `defer_foreign_keys`, `foreign_key_check`, `foreign_key_list`, `foreign_keys`, `function_list`, `index_info`, `index_list`, `index_xinfo`, `integrity_check`, `quick_check`, `recursive_triggers`, `reverse_unordered_selects`, `table_info`, `table_list`, `table_xinfo`, `user_version`.

Two checks refuse them.
The words of each statement, outside its strings and comments, refuse `ATTACH` and `VACUUM`: SQLite has no action of the authorizer for `VACUUM INTO`.
The authorizer of SQLite (`set_authorizer`) refuses `ATTACH`, `load_extension` and each pragma that is not on the list, also inside a trigger or a view.
Both act before the statement runs.

Limits of this server that `lekha-server` does not have, and back:

- `lekha-server` has a limit of 100,000 row combinations and a work limit of 1,000,000 units. SQLite has neither. Its limit is the 50,000,000 steps.
- Behind the tunnel, each request comes from `127.0.0.1`. For a request from the loopback address, the limit counts the address in the `CF-Connecting-IP` header, which Cloudflare sets to the address of the visitor. A request from another address cannot choose the address that counts.
- A large sort of SQLite can write a temporary file. With the unit below, that file is in the private `/tmp` of the service.

## Install on the Pi

The Pi runs Raspberry Pi OS 12, with `python3` in `/usr/bin`. From the root of the repo:

```
python3 -c 'import sys, sqlite3; print(sys.version, sqlite3.sqlite_version)'
sudo install -D -m 644 sqlite-server/server.py /usr/local/lib/sqlite-server/server.py
sudo install -m 644 sqlite-server/sqlite-server.service /etc/systemd/system/sqlite-server.service
sudo systemctl daemon-reload
sudo systemctl enable --now sqlite-server
curl http://127.0.0.1:8081/health
journalctl -u sqlite-server -f
```

The first line must print Python 3.11 or newer: `Connection.setlimit` came in 3.11.
To set the CORS origin, uncomment the line `LEKHA_ALLOW_ORIGIN` of the unit, with the value of `lekha-server`, and run `sudo systemctl daemon-reload` and `sudo systemctl restart sqlite-server`.

The unit `sqlite-server.service` runs `/usr/bin/python3 -I /usr/local/lib/sqlite-server/server.py` on `127.0.0.1:8081`, with `Restart=always` and this sandbox:

- `DynamicUser=yes`: a new user with no files for each start.
- `ProtectSystem=strict`, `ProtectHome=yes`, `PrivateTmp=yes`: the file system is read-only, `/home` is not there, and `/tmp` is private.
- `NoNewPrivileges=yes`, `CapabilityBoundingSet=` (empty), `PrivateDevices=yes`, `ProtectKernelTunables=yes`, `ProtectControlGroups=yes`, `RestrictNamespaces=yes`, `LockPersonality=yes`, `MemoryDenyWriteExecute=yes`, `SystemCallArchitectures=native`: the lines of `server/lekha-server.service`.
- `RestrictAddressFamilies=AF_INET AF_INET6`: IP sockets only.
- `MemoryMax=256M`, `CPUQuota=100%` (one core), `TasksMax=16`.

The unit is not tested.

### The route of the tunnel

The tunnel that serves `https://lekha.bettersandeep.com/` sends `/query` to `lekha-server` on `127.0.0.1:8080`.
It must send each path that starts with `/sqlite/` to this server, before that rule.
For a Cloudflare Tunnel, the `ingress` of `/etc/cloudflared/config.yml` is:

```
ingress:
  - hostname: lekha.bettersandeep.com
    path: ^/sqlite/
    service: http://127.0.0.1:8081
  - hostname: lekha.bettersandeep.com
    service: http://127.0.0.1:8080
  - service: http_status:404
```

```
sudo cloudflared tunnel ingress validate
sudo cloudflared tunnel ingress rule https://lekha.bettersandeep.com/sqlite/query
sudo systemctl restart cloudflared
curl --data-binary 'SELECT 1' https://lekha.bettersandeep.com/sqlite/query
```

The second command must name `http://127.0.0.1:8081`.
The tunnel does not change the path, so this server answers `/sqlite/query` and `/sqlite/health`.
This repo does not say which tunnel the Pi runs. For another tunnel or a proxy, the rule is the same: the prefix `/sqlite/` goes to `127.0.0.1:8081`.

## Tests

```
python3 -m unittest discover -s sqlite-server -p 'test_*.py'
```

Run this from the root of the repo. CI runs it (`.github/workflows/ci.yml`).
`test_server.py` checks each limit, each refused statement, the answer for a result and for an error, the header `Server-Timing`, the CORS answer, the rate limit, the log line, and a recursive `WITH` with no end that the time limit stops.
Some tests start the server on a free port of `127.0.0.1` and talk to it with a TCP stream.
