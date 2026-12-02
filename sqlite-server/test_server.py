"""Tests of server.py. From the root of the repo:

    python3 -m unittest discover -s sqlite-server -p 'test_*.py'

The texts of SQLite in these tests are the answers of SQLite 3.46.1 (`yt sqlite`, 2 Dec 2026).
"""

import contextlib
import io
import os
import re
import socket
import sqlite3
import tempfile
import threading
import time
import unittest

import server

ORIGIN = "https://a.example"
FOREVER = "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT count(*) FROM c"


def read(data):
    return server.read_request(io.BytesIO(data).read)


def one_byte(data):
    """A reader that gives one byte per read, as a slow client does."""
    stream = io.BytesIO(data)
    return lambda _n: stream.read(1)


def status_of(data):
    try:
        read(data)
    except server.HttpError as error:
        return error.status
    return None


def request(method, path, body=b""):
    return server.Request(method, path, body)


def counted(n):
    """A SELECT with n rows."""
    return f"WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT {n}) SELECT x FROM c"


def engine_ms(headers):
    """The number of `Server-Timing: engine;dur=<n>` when it has exactly 3 decimals."""
    match = re.search(r"(?m)^Server-Timing: engine;dur=(\d+\.\d{3})\r?$", headers)
    return float(match.group(1)) if match else None


class RequestTests(unittest.TestCase):
    """The body rules of lekha-server (`server/src/lib.rs`, the tests of the same names)."""

    def test_good_requests(self):
        self.assertEqual(read(b"GET /health HTTP/1.1\r\nHost: a\r\n\r\n"), request("GET", "/health"))
        post = b"POST /query HTTP/1.1\r\nHost: a\r\ncontent-LENGTH:  8 \r\n\r\nSELECT 1"
        self.assertEqual(read(post), request("POST", "/query", b"SELECT 1"))
        self.assertEqual(server.read_request(one_byte(post)), request("POST", "/query", b"SELECT 1"))
        # Bytes after the body are not part of the request.
        self.assertEqual(
            read(b"POST /query HTTP/1.0\r\nContent-Length: 2\r\n\r\nabcd"),
            request("POST", "/query", b"ab"),
        )

    def test_post_without_content_length(self):
        self.assertEqual(status_of(b"POST /query HTTP/1.1\r\nHost: a\r\n\r\n"), 411)
        chunked = b"POST /query HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
        self.assertEqual(status_of(chunked), 411)

    def test_body_limit(self):
        def post(n):
            return f"POST /query HTTP/1.1\r\nContent-Length: {n}\r\n\r\n".encode() + b" " * n

        self.assertEqual(server.MAX_BODY, 2000)
        self.assertEqual(len(read(post(2000)).body), 2000)
        self.assertEqual(status_of(post(2001)), 413)
        huge = b"POST /query HTTP/1.1\r\nContent-Length: 99999999999999999999999\r\n\r\n"
        self.assertEqual(status_of(huge), 413)
        # More digits than int() of Python reads by default.
        many = b"POST /query HTTP/1.1\r\nContent-Length: " + b"9" * 5000 + b"\r\n\r\n"
        self.assertEqual(status_of(many), 413)
        zeros = b"POST /query HTTP/1.1\r\nContent-Length: " + b"0" * 5000 + b"2\r\n\r\nab"
        self.assertEqual(read(zeros), request("POST", "/query", b"ab"))

    def test_head_limit(self):
        def get(head_len):
            start = "GET / HTTP/1.1\r\nX: "
            fill = "a" * (head_len - len(start) - 4)
            return f"{start}{fill}\r\n\r\n".encode()

        self.assertEqual(read(get(server.MAX_HEAD)), request("GET", "/"))
        self.assertEqual(status_of(get(server.MAX_HEAD + 1)), 431)
        self.assertEqual(status_of(b"a" * 20_000), 431)

    def test_routes_and_methods(self):
        brew = read(b"BREW /query HTTP/1.1\r\n\r\n")
        self.assertEqual(brew, request("BREW", "/query"))
        response = server.respond(brew, "")
        self.assertEqual(response.status, 405)
        self.assertEqual(response.extra, "Allow: POST, OPTIONS\r\n")
        self.assertEqual(server.respond(request("POST", "/health"), "").status, 405)
        self.assertEqual(server.respond(request("POST", "/health"), "").extra, "Allow: GET\r\n")
        self.assertEqual(server.respond(request("BREW", "/nothing"), "").status, 404)
        self.assertEqual(server.respond(request("GET", "/"), "").status, 404)
        # The tunnel sends /sqlite/... with the path as it is.
        self.assertEqual(server.respond(request("GET", "/sqlite/health"), "").status, 200)
        answer = server.respond(request("POST", "/sqlite/query", b"SELECT 1"), "")
        self.assertEqual((answer.status, answer.body), (200, '{"ok":true,"rows":[["1"]]}'))

    def test_path_with_query_string(self):
        health = read(b"GET /health?a=1&b=/query HTTP/1.1\r\n\r\n")
        self.assertEqual(health, request("GET", "/health"))
        self.assertEqual(server.respond(health, "").status, 200)

    def test_invalid_utf8(self):
        post = read(b"POST /query HTTP/1.1\r\nContent-Length: 2\r\n\r\n\xff\xfe")
        self.assertEqual(server.respond(post, "").status, 400)
        self.assertEqual(status_of(b"GET / HTTP/1.1\r\nX: \xff\r\n\r\n"), 400)

    def test_malformed_requests(self):
        for data in [
            b"",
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
            b"GET / HTTP/1.1\r\nContent-Length: \xd9\xa1\r\n\r\na",
            b"POST /query HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\na",
            b"POST /query HTTP/1.1\r\nContent-Length: 5\r\n\r\nabc",
            b"GET / HTTP/1.1\r\nHost: a\r\n",
        ]:
            self.assertEqual(status_of(data), 400, data)


class AnswerTests(unittest.TestCase):
    """The JSON answer has the form of lekha-server."""

    def test_result_form(self):
        self.assertEqual(
            server.query_json("SELECT 7 / 2, 1 / 0, 'a\"b', NULL, -9223372036854775808"),
            '{"ok":true,"rows":[["3",null,"a\\"b",null,"-9223372036854775808"]]}',
        )
        self.assertEqual(server.query_json("SELECT 1 WHERE 0"), '{"ok":true,"rows":[]}')

    def test_text_escapes(self):
        self.assertEqual(
            server.query_json("SELECT 'a' || char(10) || 'b\\c' || char(1) || char(127) || 'é'"),
            '{"ok":true,"rows":[["a\\u000ab\\\\c\\u0001\x7fé"]]}',
        )

    def test_reals_have_the_text_of_cast(self):
        # `SELECT CAST(<expr> AS TEXT)` in SQLite 3.46.1 gives these texts.
        self.assertEqual(
            server.query_json(
                "SELECT CAST(1 AS REAL), CAST(7 AS REAL) / 2, 1e15, 1e999, -1e999, 0 * -1.0, 0.1"
            ),
            '{"ok":true,"rows":[["1.0","3.5","1.0e+15","Inf","-Inf","0.0","0.1"]]}',
        )

    def test_error_form(self):
        self.assertEqual(
            server.query_json("SELECT 1 FROM t"), '{"ok":false,"error":"no such table: t"}'
        )
        self.assertEqual(
            server.query_json("CREATE TABLE t(a INTEGER); SELECT b FROM t; SELECT 1"),
            '{"ok":false,"error":"statement 2: no such column: b"}',
        )

    def test_script_rules_of_lekha_server(self):
        script = (
            "CREATE TABLE t(a INTEGER, b INTEGER);\n"
            "INSERT INTO t VALUES(1, 10), (2, 20), (3, 30);\n"
            "SELECT a, b FROM t WHERE b > 10;"
        )
        self.assertEqual(server.query_json(script), '{"ok":true,"rows":[["2","20"],["3","30"]]}')
        # A last statement with no rows.
        self.assertEqual(
            server.query_json("SELECT 1; CREATE TABLE t(a INTEGER)"), '{"ok":true,"rows":[]}'
        )
        # Nothing is kept after a request.
        self.assertEqual(
            server.query_json("SELECT a FROM t"), '{"ok":false,"error":"no such table: t"}'
        )
        self.assertEqual(
            server.query_json(";"), '{"ok":false,"error":"the script has no statement"}'
        )
        self.assertEqual(
            server.query_json(" \n"), '{"ok":false,"error":"the script has no statement"}'
        )
        self.assertEqual(
            server.query_json("SELECT 1;; SELECT 2"),
            '{"ok":false,"error":"statement 2: the statement is empty"}',
        )
        self.assertEqual(
            server.query_json("SELECT 1\x00"),
            '{"ok":false,"error":"the script has a NUL character"}',
        )

    def test_semicolon_inside_a_statement(self):
        self.assertEqual(server.query_json("SELECT 'a;b'; "), '{"ok":true,"rows":[["a;b"]]}')
        self.assertEqual(server.query_json("SELECT 1 /* ; */"), '{"ok":true,"rows":[["1"]]}')
        trigger = (
            "CREATE TABLE t(a); CREATE TABLE u(b); "
            "CREATE TRIGGER r AFTER INSERT ON t BEGIN INSERT INTO u VALUES(new.a); END; "
            "INSERT INTO t VALUES(5); "
        )
        self.assertEqual(server.query_json(trigger + "SELECT b FROM u"), '{"ok":true,"rows":[["5"]]}')
        self.assertEqual(
            server.query_json(trigger + "SELECT c FROM u"),
            '{"ok":false,"error":"statement 5: no such column: c"}',
        )

    def test_values_without_a_text(self):
        self.assertEqual(
            server.query_json("SELECT x'00'"),
            '{"ok":false,"error":"this server cannot print a blob"}',
        )
        self.assertEqual(
            server.query_json("SELECT CAST(x'ff' AS TEXT)"),
            '{"ok":false,"error":"this server cannot print a text that is not UTF-8"}',
        )
        # Only the last statement is printed.
        self.assertEqual(server.query_json("SELECT x'00'; SELECT 1"), '{"ok":true,"rows":[["1"]]}')

    def test_split_script(self):
        self.assertEqual(server.split_script("SELECT 1; SELECT 2;"), ["SELECT 1", " SELECT 2"])
        self.assertEqual(server.split_script("SELECT ';' -- ;\n; x"), ["SELECT ';' -- ;\n", " x"])
        self.assertEqual(server.split_script(";;"), ["", ""])
        self.assertEqual(server.split_script("  "), [])


class LimitTests(unittest.TestCase):
    def test_database_has_the_limits(self):
        connection = server.new_database()
        try:
            for category, value in [
                (sqlite3.SQLITE_LIMIT_SQL_LENGTH, 4000),
                (sqlite3.SQLITE_LIMIT_EXPR_DEPTH, 100),
                (sqlite3.SQLITE_LIMIT_COLUMN, 100),
                (sqlite3.SQLITE_LIMIT_ATTACHED, 0),
                (sqlite3.SQLITE_LIMIT_LENGTH, 100_000),
            ]:
                self.assertEqual(connection.getlimit(category), value, category)
            self.assertEqual(connection.execute("PRAGMA max_page_count").fetchone(), (4096,))
            self.assertEqual(connection.execute("PRAGMA temp_store").fetchone(), (2,))
        finally:
            connection.close()

    def test_expression_depth(self):
        self.assertEqual(server.query_json("SELECT " + "~" * 10 + "1"), '{"ok":true,"rows":[["1"]]}')
        answer = server.query_json("SELECT " + "~" * 150 + "1")
        self.assertIn("Expression tree is too large (maximum depth 100)", answer)

    def test_columns(self):
        answer = server.query_json("SELECT " + ", ".join(["1"] * 100))
        self.assertEqual(answer, '{"ok":true,"rows":[[' + ",".join(['"1"'] * 100) + "]]}")
        answer = server.query_json("SELECT " + ", ".join(["1"] * 101))
        self.assertTrue(answer.startswith('{"ok":false,"error":"too many columns'), answer)

    def test_length_of_a_value(self):
        self.assertEqual(
            server.query_json("SELECT length(zeroblob(100000))"),
            '{"ok":true,"rows":[["100000"]]}',
        )
        self.assertEqual(
            server.query_json("SELECT length(zeroblob(100001))"),
            '{"ok":false,"error":"string or blob too big"}',
        )

    def test_size_of_the_result(self):
        # Without this limit, 1,000 rows of long texts take more than MemoryMax of the unit.
        self.assertEqual(server.MAX_RESULT_BYTES, 1_000_000)
        too_big = '{"ok":false,"error":"the result has more than 1000000 bytes"}'
        # Each row has 50,000 bytes: 50,000 ASCII characters. A text of 100,000 characters
        # does not fit SQLITE_LIMIT_LENGTH, because SQLite also counts its terminating zero.
        ascii_rows = "SELECT hex(zeroblob(25000)) FROM (" + counted(20) + ")"
        row = '["' + "0" * 50_000 + '"]'
        answer = server.query_json(ascii_rows)
        self.assertEqual(answer, '{"ok":true,"rows":[' + ",".join([row] * 20) + "]}")
        self.assertEqual(server.query_json(ascii_rows.replace("LIMIT 20", "LIMIT 21")), too_big)
        # The limit counts UTF-8 bytes, not characters: 25,000 times é is 50,000 bytes.
        utf8_rows = "SELECT replace(hex(zeroblob(12500)), '0', 'é') FROM (" + counted(20) + ")"
        self.assertTrue(server.query_json(utf8_rows).startswith('{"ok":true,"rows":[["éé'))
        self.assertEqual(server.query_json(utf8_rows.replace("LIMIT 20", "LIMIT 21")), too_big)
        # Blobs count, also when the answer would be an error for the blob later.
        blob_rows = "SELECT zeroblob(50000) FROM (" + counted(21) + ")"
        self.assertEqual(server.query_json(blob_rows), too_big)
        # A statement that is not the last one has the number of the statement.
        self.assertEqual(
            server.query_json(ascii_rows.replace("LIMIT 20", "LIMIT 21") + "; SELECT 1"),
            '{"ok":false,"error":"statement 1: the result has more than 1000000 bytes"}',
        )
        # 1,000 rows of 100 numbers fit.
        columns = ", ".join(["x"] * 100)
        answer = server.query_json(f"SELECT {columns} FROM (" + counted(1000) + ")")
        self.assertTrue(answer.startswith('{"ok":true,"rows":[['), answer[:80])

    def test_size_of_the_database(self):
        # 100,000 rows of 1,000 bytes do not fit in 4096 pages of 4096 bytes.
        answer = server.query_json(
            "CREATE TABLE t(a); WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c "
            "LIMIT 100000) INSERT INTO t SELECT zeroblob(1000) FROM c"
        )
        self.assertEqual(answer, '{"ok":false,"error":"statement 2: database or disk is full"}')

    def test_a_script_of_2000_bytes_runs(self):
        sql = "SELECT 1" + " " * 1992
        self.assertEqual(len(sql.encode()), server.MAX_BODY)
        self.assertEqual(server.query_json(sql), '{"ok":true,"rows":[["1"]]}')

    def test_answer_with_more_than_1000_rows_is_an_error(self):
        answer = server.query_json(counted(1000))
        expected = ",".join(f'["{n}"]' for n in range(1, 1001))
        self.assertEqual(answer, '{"ok":true,"rows":[' + expected + "]}")
        self.assertEqual(
            server.query_json(counted(1001)),
            '{"ok":false,"error":"the result has more than 1000 rows"}',
        )
        # Also for a statement that is not the last one.
        self.assertEqual(
            server.query_json(counted(1001) + "; SELECT 1"),
            '{"ok":false,"error":"statement 1: the result has more than 1000 rows"}',
        )

    def test_time_limit_stops_a_recursive_with(self):
        self.assertEqual(
            server.STOPPED, "the time limit stopped this statement after 50000000 steps of SQLite"
        )
        body, took = server.query_timed(FOREVER)
        self.assertEqual(body, server.error_json(server.STOPPED))
        self.assertGreater(took, 0)
        self.assertEqual(
            server.query_json("CREATE TABLE t(a); " + FOREVER + "; SELECT 1"),
            server.error_json("statement 2: " + server.STOPPED),
        )
        # A script below the limit runs.
        self.assertEqual(
            server.query_json(
                "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c LIMIT 100000) "
                "SELECT count(*) FROM c"
            ),
            '{"ok":true,"rows":[["100000"]]}',
        )

    def test_guard_counts_the_steps_of_the_script(self):
        guard = server.Guard()
        for _ in range(server.MAX_STEPS // server.STEP):
            self.assertEqual(guard.tick(), 0)
        self.assertFalse(guard.stopped)
        self.assertEqual(guard.tick(), 1)
        self.assertTrue(guard.stopped)

    def test_workers_and_queue(self):
        self.assertEqual((server.WORKERS, server.QUEUE), (4, 16))

        def workers():
            return sum(t.name.startswith(server.WORKER_NAME) for t in threading.enumerate())

        before = workers()
        start_server(self)
        # serve starts the workers in its own thread.
        deadline = time.monotonic() + 5
        while workers() - before < 4 and time.monotonic() < deadline:
            time.sleep(0.01)
        time.sleep(0.05)
        self.assertEqual(workers() - before, 4)


class RefusalTests(unittest.TestCase):
    def test_statements_with_a_file_are_refused_before_they_run(self):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "x.db")
            for sql, error in [
                (f"ATTACH '{path}' AS x", server.REFUSE_ATTACH),
                (f"attach database '{path}' as x", server.REFUSE_ATTACH),
                (f"EXPLAIN ATTACH '{path}' AS x", server.REFUSE_ATTACH),
                (f"VACUUM INTO '{path}'", server.REFUSE_VACUUM_INTO),
                (f"vacuum main into '{path}'", server.REFUSE_VACUUM_INTO),
                (f"/* x */ VACUUM -- y\n INTO '{path}'", server.REFUSE_VACUUM_INTO),
                (f"SELECT load_extension('{path}')", server.REFUSE_LOAD_EXTENSION),
                (f"SELECT 1 WHERE load_extension('{path}', 'x') IS NULL", server.REFUSE_LOAD_EXTENSION),
            ]:
                self.assertEqual(server.query_json(sql), server.error_json(error), sql)
                self.assertEqual(
                    server.query_json("SELECT 1; " + sql),
                    server.error_json("statement 2: " + error),
                    sql,
                )
                self.assertEqual(os.listdir(folder), [], sql)

    def test_the_authorizer_refuses_what_the_words_do_not_show(self):
        guard = server.Guard()
        self.assertEqual(
            guard.authorize(sqlite3.SQLITE_ATTACH, "x.db", None, None, None), sqlite3.SQLITE_DENY
        )
        self.assertEqual(guard.refused, server.REFUSE_ATTACH)
        self.assertEqual(
            guard.authorize(server.AUTH_FUNCTION, None, "LOAD_EXTENSION", None, None),
            sqlite3.SQLITE_DENY,
        )
        self.assertEqual(guard.refused, server.REFUSE_LOAD_EXTENSION)
        self.assertEqual(
            guard.authorize(server.AUTH_FUNCTION, None, "abs", None, None), sqlite3.SQLITE_OK
        )

    def test_pragmas_that_change_more_than_the_database_are_refused(self):
        for sql, name in [
            ("PRAGMA hard_heap_limit = 1", "hard_heap_limit"),
            ("PRAGMA soft_heap_limit = 1", "soft_heap_limit"),
            ("PRAGMA threads = 8", "threads"),
            ("PRAGMA temp_store_directory = '/tmp'", "temp_store_directory"),
            ("PRAGMA max_page_count = 1000000", "max_page_count"),
            ("PRAGMA Page_Size = 512", "page_size"),
            ("PRAGMA temp_store = FILE", "temp_store"),
            ("PRAGMA writable_schema = ON", "writable_schema"),
            ("PRAGMA mmap_size = 1000000", "mmap_size"),
            ("PRAGMA journal_mode = WAL", "journal_mode"),
            ("PRAGMA main.cache_size = 100000", "cache_size"),
        ]:
            self.assertEqual(
                server.query_json(sql),
                server.error_json(f"this server refuses PRAGMA {name}"),
                sql,
            )

    def test_pragmas_of_the_database_run(self):
        self.assertEqual(
            server.query_json("CREATE TABLE t(a INTEGER); PRAGMA table_info(t)"),
            '{"ok":true,"rows":[["0","a","INTEGER","0",null,"0"]]}',
        )
        self.assertEqual(
            server.query_json("PRAGMA foreign_keys = ON; PRAGMA foreign_keys"),
            '{"ok":true,"rows":[["1"]]}',
        )

    def test_the_same_words_elsewhere_run(self):
        for sql, rows in [
            (
                "CREATE TABLE t(attach INTEGER); INSERT INTO t VALUES(1); SELECT attach FROM t",
                '[["1"]]',
            ),
            ("SELECT 'ATTACH x', 'VACUUM INTO'", '[["ATTACH x","VACUUM INTO"]]'),
        ]:
            self.assertEqual(server.query_json(sql), '{"ok":true,"rows":' + rows + "}", sql)

    def test_plain_vacuum_is_refused(self):
        self.assertEqual(
            server.query_json("CREATE TABLE t(a); VACUUM"),
            server.error_json("statement 2: " + server.REFUSE_VACUUM),
        )

    def test_sql_words(self):
        self.assertEqual(
            server.sql_words("select 'a''b' \"INTO\" `x` [y] -- c\n /* d */ vacuum_x x1"),
            ["SELECT", "VACUUM_X", "X1"],
        )


class ResponseTests(unittest.TestCase):
    def test_health(self):
        response = server.respond(request("GET", "/health"), "").to_http("")
        body = f'{{"ok":true,"engine":"sqlite","version":"{sqlite3.sqlite_version}"}}'
        self.assertEqual(
            response,
            (
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n"
                f"Content-Length: {len(body)}\r\nConnection: close\r\n"
                "X-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n\r\n" + body
            ).encode(),
        )

    def test_query_header_and_cors(self):
        http = server.respond(request("POST", "/query", b"SELECT 1"), ORIGIN).to_http(ORIGIN)
        head, body = http.decode().split("\r\n\r\n")
        head, timing = head.split("\r\nServer-Timing: engine;dur=")
        self.assertEqual(
            head,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 26\r\n"
            "Connection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n"
            "Access-Control-Allow-Origin: https://a.example",
        )
        self.assertRegex(timing, r"^\d+\.\d{3}\r\nAccess-Control-Expose-Headers: Server-Timing$")
        self.assertEqual(body, '{"ok":true,"rows":[["1"]]}')

    def test_preflight(self):
        preflight = server.respond(request("OPTIONS", "/query"), ORIGIN).to_http(ORIGIN)
        self.assertEqual(
            preflight,
            b"HTTP/1.1 204 No Content\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n"
            b"Cache-Control: no-store\r\nAccess-Control-Allow-Origin: https://a.example\r\n"
            b"Access-Control-Allow-Methods: POST, OPTIONS\r\nAccess-Control-Allow-Headers: "
            b"content-type\r\nAccess-Control-Max-Age: 600\r\n\r\n",
        )

    def test_no_cors_without_an_origin(self):
        for req in [request("POST", "/query", b"SELECT 1"), request("OPTIONS", "/query")]:
            self.assertNotIn(b"Access-Control", server.respond(req, "").to_http(""))

    def test_timing_header_has_milliseconds_with_3_decimals(self):
        self.assertEqual(server.timing_headers(0.000412, ""), "Server-Timing: engine;dur=0.412\r\n")
        self.assertEqual(
            server.timing_headers(1.234567891, ORIGIN),
            "Server-Timing: engine;dur=1234.568\r\nAccess-Control-Expose-Headers: Server-Timing\r\n",
        )
        self.assertEqual(server.timing_headers(0, ""), "Server-Timing: engine;dur=0.000\r\n")

    def test_each_answer_of_sqlite_has_the_time(self):
        for sql in [b"SELECT 7 / 2", b"SELECT 1 FROM t", b"SELECT 1;; SELECT 2", FOREVER.encode()]:
            response = server.respond(request("POST", "/query", sql), "")
            self.assertEqual(response.status, 200, sql)
            self.assertIsNotNone(engine_ms(response.extra), response.extra)
            self.assertNotIn("Access-Control", response.extra)
        # No run of SQLite: no time.
        response = server.respond(request("POST", "/query", b"\xff"), ORIGIN)
        self.assertEqual((response.status, response.extra), (400, ""))
        self.assertNotIn("Server-Timing", server.respond(request("GET", "/health"), "").extra)


class RateLimitTests(unittest.TestCase):
    def test_30_requests_in_10_seconds(self):
        self.assertEqual((server.RATE_REQUESTS, server.RATE_WINDOW), (30, 10.0))
        limit = server.RateLimit()
        for n in range(30):
            self.assertTrue(limit.allow("192.0.2.1", 100.0 + n * 0.1), n)
        self.assertFalse(limit.allow("192.0.2.1", 109.9))
        # A refused request does not count, and another address has its own count.
        self.assertTrue(limit.allow("192.0.2.2", 109.9))
        # 10 seconds after the first request, one more is allowed.
        self.assertTrue(limit.allow("192.0.2.1", 110.0))
        self.assertFalse(limit.allow("192.0.2.1", 110.05))

    def test_quiet_addresses_are_forgotten(self):
        limit = server.RateLimit()
        for n in range(server.RATE_ADDRESSES + 1):
            limit.allow(f"a{n}", 0.0)
        limit.allow("new", 20.0)
        self.assertEqual(list(limit.times), ["new"])

    def test_the_31st_request_gets_429(self):
        port = start_server(self, ORIGIN)
        for n in range(30):
            self.assertTrue(http(port, b"GET /health HTTP/1.1\r\n\r\n").startswith("HTTP/1.1 200 OK"), n)
        answer = http(port, b"GET /health HTTP/1.1\r\n\r\n")
        self.assertTrue(answer.startswith("HTTP/1.1 429 Too Many Requests\r\n"), answer)
        self.assertIn("\r\nAccess-Control-Allow-Origin: https://a.example\r\n", answer)
        self.assertTrue(answer.endswith('\r\n\r\n{"ok":false,"error":"too many requests"}'), answer)


    def test_behind_the_tunnel_each_visitor_has_a_limit(self):
        def request(client):
            return server.Request("GET", "/health", b"", client)

        self.assertEqual(server.client_of(("127.0.0.1", 5), request("198.51.100.1")), "198.51.100.1")
        self.assertEqual(server.client_of(("::1", 5, 0, 0), request("198.51.100.1")), "198.51.100.1")
        self.assertEqual(server.client_of(("127.0.0.1", 5), request(None)), "127.0.0.1")
        # A request that does not come from the loopback address cannot choose its address.
        self.assertEqual(server.client_of(("192.0.2.9", 5), request("198.51.100.1")), "192.0.2.9")
        port = start_server(self, ORIGIN)
        for n in range(30):
            head = b"GET /health HTTP/1.1\r\nCF-Connecting-IP: 198.51.100.1\r\n\r\n"
            self.assertTrue(http(port, head).startswith("HTTP/1.1 200 OK"), n)
        self.assertTrue(http(port, head).startswith("HTTP/1.1 429 "))
        other = b"GET /health HTTP/1.1\r\nCF-Connecting-IP: 198.51.100.2\r\n\r\n"
        self.assertTrue(http(port, other).startswith("HTTP/1.1 200 OK"))


class LogTests(unittest.TestCase):
    def exchange(self, data):
        ours, theirs = socket.socketpair()
        with theirs:
            with ours:
                theirs.sendall(data)
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    config = server.Config(allow_origin="", timeout=5.0, log=True)
                    server.handle(ours, ("203.0.113.7", 50000), config, server.RateLimit())
            answer = b""
            while True:
                chunk = theirs.recv(65536)
                if not chunk:
                    break
                answer += chunk
        return answer.decode(), out.getvalue()

    def test_one_line_per_request_and_no_sql(self):
        sql = b"SELECT 'a secret text'"
        answer, log = self.exchange(
            b"POST /query HTTP/1.1\r\nContent-Length: %d\r\n\r\n%s" % (len(sql), sql)
        )
        self.assertTrue(answer.endswith('{"ok":true,"rows":[["a secret text"]]}'), answer)
        self.assertRegex(log, r"\APOST /query 200 in=22 ms=\d+\n\Z")
        self.assertNotIn("secret", log)

    def test_a_refused_request_has_dashes(self):
        answer, log = self.exchange(b"GET / HTTP/9\r\n\r\n")
        self.assertTrue(answer.startswith("HTTP/1.1 400 Bad Request\r\n"), answer)
        self.assertRegex(log, r"\A- - 400 in=0 ms=\d+\n\Z")


class LiveTests(unittest.TestCase):
    def test_query_over_tcp(self):
        port = start_server(self, ORIGIN)
        sql = b"CREATE TABLE t(a); INSERT INTO t VALUES(1), (2); SELECT sum(a) FROM t"
        answer = http(port, b"POST /query HTTP/1.1\r\nContent-Length: %d\r\n\r\n%s" % (len(sql), sql))
        head, body = answer.split("\r\n\r\n")
        self.assertTrue(head.startswith("HTTP/1.1 200 OK\r\n"), head)
        self.assertIn("\r\nAccess-Control-Allow-Origin: https://a.example", head)
        self.assertIn("\r\nAccess-Control-Expose-Headers: Server-Timing", head)
        self.assertIsNotNone(engine_ms(head), head)
        self.assertEqual(body, '{"ok":true,"rows":[["3"]]}')
        health = http(port, b"GET /sqlite/health HTTP/1.1\r\n\r\n")
        self.assertTrue(health.endswith('"engine":"sqlite","version":"%s"}' % sqlite3.sqlite_version))

    def test_too_large_body_gets_413(self):
        port = start_server(self)
        answer = http(port, b"POST /query HTTP/1.1\r\nContent-Length: 2001\r\n\r\n")
        self.assertTrue(answer.startswith("HTTP/1.1 413 Content Too Large\r\n"), answer)


def start_server(test, origin=""):
    """Starts a server on a free port of 127.0.0.1 and returns the port."""
    listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    listener.bind(("127.0.0.1", 0))
    listener.listen(16)
    test.addCleanup(listener.close)
    config = server.Config(allow_origin=origin, timeout=5.0, log=False)
    threading.Thread(target=server.serve, args=(listener, config), daemon=True).start()
    return listener.getsockname()[1]


def http(port, data):
    """Sends one request and returns the whole response as text."""
    with socket.create_connection(("127.0.0.1", port), timeout=10) as connection:
        connection.sendall(data)
        answer = b""
        while True:
            chunk = connection.recv(65536)
            if not chunk:
                break
            answer += chunk
    return answer.decode()


if __name__ == "__main__":
    unittest.main()
