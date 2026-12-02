#!/usr/bin/env python3
"""sqlite-server: real SQLite behind the HTTP interface of lekha-server.

The Raspberry Pi runs it next to lekha-server, so a visitor sees the answer and the time of
real SQLite for the same script on the same hardware. `README.md` has the routes and the
limits. Python 3.11 or newer, and its standard library only.

Each request is hostile input. The log never has the SQL text.
"""

import os
import queue
import socket
import sqlite3
import sys
import threading
import time
from collections import deque

# The limits of the HTTP layer are the limits of lekha-server (server/src/lib.rs).
MAX_HEAD = 8 * 1024
MAX_BODY = 2000
WORKERS = 4
WORKER_NAME = "sqlite-server-worker-"
QUEUE = 16
TIMEOUT = 5.0

# The rows of one statement, as in lekha-server.
MAX_ROWS = 1000
# The size of the rows of one statement: the UTF-8 bytes of each text, the bytes of each
# blob, and 8 bytes for each other value. The rows are Python objects, outside the heap
# limit of SQLite, so without it 1,000 rows of long texts would take more than the memory
# of the service.
MAX_RESULT_BYTES = 1_000_000
# The time limit: the progress handler runs after each STEP instructions of the virtual
# machine of SQLite, and stops the statement that takes the script above MAX_STEPS.
STEP = 1000
MAX_STEPS = 50_000_000
# At most RATE_REQUESTS requests from one client address in RATE_WINDOW seconds.
RATE_REQUESTS = 30
RATE_WINDOW = 10.0
# Above this number of addresses, each new request first forgets the addresses that are
# quiet for RATE_WINDOW seconds.
RATE_ADDRESSES = 10_000
# The peer addresses of the tunnel.
LOOPBACK = frozenset({"127.0.0.1", "::1"})

# The limits of SQLite for each database (`sqlite3_limit`). Each one is far below the
# default of SQLite. SQL_LENGTH is twice the body, so the SQL that SQLite writes itself for
# a statement of the body fits, such as the SQL of ALTER TABLE. LENGTH bounds one row that
# Python reads before MAX_RESULT_BYTES can count it: 100 columns of 100,000 bytes.
LIMITS = (
    (sqlite3.SQLITE_LIMIT_SQL_LENGTH, 2 * MAX_BODY),
    (sqlite3.SQLITE_LIMIT_EXPR_DEPTH, 100),
    (sqlite3.SQLITE_LIMIT_COLUMN, 100),
    (sqlite3.SQLITE_LIMIT_ATTACHED, 0),
    (sqlite3.SQLITE_LIMIT_LENGTH, 100_000),
)
# The pages of one database: 4096 pages of 4096 bytes, 16 MB.
MAX_PAGES = 4096
# The memory of SQLite in the whole process, for the 4 workers together.
HEAP_LIMIT = 128 * 1024 * 1024

# The white space of SQL, as `is_blank` of the lexer of lekha.
SQL_SPACE = " \t\n\f\r"

# The pragmas that a script can run. Each one reads the schema of the database of the
# request or changes a setting of that database only. Each other pragma is refused: some
# change the process (hard_heap_limit, threads), a directory (temp_store_directory) or
# the limits of this server (max_page_count, page_size, temp_store).
PRAGMAS = frozenset(
    {
        "application_id",
        "collation_list",
        "defer_foreign_keys",
        "foreign_key_check",
        "foreign_key_list",
        "foreign_keys",
        "function_list",
        "index_info",
        "index_list",
        "index_xinfo",
        "integrity_check",
        "quick_check",
        "recursive_triggers",
        "reverse_unordered_selects",
        "table_info",
        "table_list",
        "table_xinfo",
        "user_version",
    }
)

REFUSE_ATTACH = "this server refuses ATTACH: it opens a file"
REFUSE_VACUUM_INTO = "this server refuses VACUUM INTO: it writes a file"
REFUSE_VACUUM = "this server refuses VACUUM: SQLite runs it with ATTACH"
REFUSE_LOAD_EXTENSION = "this server refuses load_extension: it reads a file"
STOPPED = f"the time limit stopped this statement after {MAX_STEPS} steps of SQLite"

REASONS = {
    200: "OK",
    204: "No Content",
    400: "Bad Request",
    404: "Not Found",
    405: "Method Not Allowed",
    408: "Request Timeout",
    411: "Length Required",
    413: "Content Too Large",
    429: "Too Many Requests",
    431: "Request Header Fields Too Large",
    503: "Service Unavailable",
}
PREFLIGHT = (
    "Access-Control-Allow-Methods: POST, OPTIONS\r\n"
    "Access-Control-Allow-Headers: content-type\r\n"
    "Access-Control-Max-Age: 600\r\n"
)
# lekha-server serves /query and /health. The tunnel of the Pi sends each path that starts
# with /sqlite/ to this server, with the path as it is, so this server has both names.
QUERY_PATHS = ("/query", "/sqlite/query")
HEALTH_PATHS = ("/health", "/sqlite/health")
HEALTH = '{"ok":true,"engine":"sqlite","version":' + f'"{sqlite3.sqlite_version}"' + "}"

# The action codes of the authorizer of SQLite (`sqlite3_set_authorizer`).
AUTH_ATTACH = sqlite3.SQLITE_ATTACH
AUTH_PRAGMA = sqlite3.SQLITE_PRAGMA
AUTH_FUNCTION = getattr(sqlite3, "SQLITE_FUNCTION", 31)


class Config:
    def __init__(self, allow_origin="", timeout=TIMEOUT, log=True):
        # The value of Access-Control-Allow-Origin. Empty: no CORS header.
        self.allow_origin = allow_origin
        # The time limit to read one request, and the limit of each write.
        self.timeout = timeout
        # Print one line per request to stdout.
        self.log = log


class HttpError(Exception):
    """A request that the server refuses. The argument is the HTTP status."""

    def __init__(self, status):
        super().__init__(status)
        self.status = status


class ScriptError(Exception):
    """An error answer of a script."""


class Request:
    def __init__(self, method, path, body, client=None):
        self.method = method
        # The path without the query string.
        self.path = path
        self.body = body
        # The value of the CF-Connecting-IP header, or None.
        self.client = client

    def __eq__(self, other):
        return (self.method, self.path, self.body) == (other.method, other.path, other.body)

    def __repr__(self):
        return f"Request({self.method!r}, {self.path!r}, {self.body!r})"


class Response:
    def __init__(self, status, body="", extra=""):
        self.status = status
        self.body = body
        # More header lines. Each one has its line end.
        self.extra = extra

    def to_http(self, allow_origin):
        """The bytes of the response, in the form of lekha-server."""
        body = self.body.encode("utf-8")
        out = f"HTTP/1.1 {self.status} {REASONS.get(self.status, 'Service Unavailable')}\r\n"
        # RFC 9110 section 8.6: a 204 response does not have Content-Length.
        if self.status != 204:
            out += f"Content-Type: application/json\r\nContent-Length: {len(body)}\r\n"
        out += "Connection: close\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\n"
        if allow_origin:
            out += f"Access-Control-Allow-Origin: {allow_origin}\r\n"
        out += self.extra + "\r\n"
        return out.encode("utf-8") + body


def error_response(status):
    return Response(status, error_json(REASONS.get(status, "Service Unavailable").lower()))


_ESCAPES = {code: f"\\u{code:04x}" for code in range(0x20)}
_ESCAPES[ord('"')] = '\\"'
_ESCAPES[ord("\\")] = "\\\\"


def json_string(text):
    """`text` as a JSON string, with the escapes of `json_string` of lekha-server."""
    return '"' + text.translate(_ESCAPES) + '"'


def error_json(message):
    return '{"ok":false,"error":' + json_string(message) + "}"


# --- The script ---


class _NotUtf8:
    """The value of a text of SQLite whose bytes are not UTF-8."""


NOT_UTF8 = _NotUtf8()


def decode_text(data):
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError:
        return NOT_UTF8


def split_script(sql):
    """The statements of a script, each without its `;`.

    A `;` ends a statement when the text up to it is complete for SQLite
    (`sqlite3_complete`), so a `;` in a string, a comment or the body of a trigger does not
    end it. The text after the last `;` is a statement when it is not blank.
    """
    statements = []
    start = 0
    for at, char in enumerate(sql):
        if char == ";" and sqlite3.complete_statement(sql[start : at + 1]):
            statements.append(sql[start:at])
            start = at + 1
    if sql[start:].strip(SQL_SPACE):
        statements.append(sql[start:])
    return statements


def _is_word_char(char):
    return not char.isascii() or char.isalnum() or char in "_$"


def sql_words(sql):
    """The words of `sql` outside its strings, quoted names and comments, in upper case."""
    words = []
    at, end = 0, len(sql)
    while at < end:
        char = sql[at]
        if sql.startswith("--", at):
            stop = sql.find("\n", at)
            at = end if stop < 0 else stop + 1
        elif sql.startswith("/*", at):
            stop = sql.find("*/", at + 2)
            at = end if stop < 0 else stop + 2
        elif char in "'\"`":
            # A doubled quote is one quote inside the text.
            stop = sql.find(char, at + 1)
            while stop >= 0 and sql.startswith(char, stop + 1):
                stop = sql.find(char, stop + 2)
            at = end if stop < 0 else stop + 1
        elif char == "[":
            stop = sql.find("]", at + 1)
            at = end if stop < 0 else stop + 1
        elif _is_word_char(char):
            stop = at
            while stop < end and _is_word_char(sql[stop]):
                stop += 1
            word = sql[at:stop]
            words.append(word.upper() if word.isascii() else word)
            at = stop
        else:
            at += 1
    return words


def refusal(statement):
    """The error text of a statement that this server does not run, or None.

    The authorizer of each database refuses ATTACH, load_extension and the pragmas too,
    also inside a trigger or a view. VACUUM INTO has no action of the authorizer, so only
    this check refuses it. A plain VACUUM attaches a database of its own (`sqlite3RunVacuum`
    in vacuum.c of SQLite), which SQLITE_LIMIT_ATTACHED 0 stops, so it is refused here too,
    with a text that says why.
    """
    words = sql_words(statement)
    while words and words[0] in ("EXPLAIN", "QUERY", "PLAN"):
        words = words[1:]
    if not words:
        return None
    if words[0] == "ATTACH":
        return REFUSE_ATTACH
    if words[0] == "VACUUM":
        return REFUSE_VACUUM_INTO if "INTO" in words else REFUSE_VACUUM
    return None


class Guard:
    """The progress handler and the authorizer of the database of one request."""

    def __init__(self):
        self.ticks = 0
        self.stopped = False
        # The error text of the last refusal of the authorizer.
        self.refused = None

    def tick(self):
        """Called after each STEP instructions. A true value stops the statement."""
        self.ticks += 1
        if self.ticks > MAX_STEPS // STEP:
            self.stopped = True
            return 1
        return 0

    def authorize(self, action, arg1, arg2, _database, _trigger):
        if action == AUTH_ATTACH:
            self.refused = REFUSE_ATTACH
            return sqlite3.SQLITE_DENY
        if action == AUTH_PRAGMA:
            name = (arg1 or "").lower()
            if name not in PRAGMAS:
                self.refused = f"this server refuses PRAGMA {name}"
                return sqlite3.SQLITE_DENY
        if action == AUTH_FUNCTION and (arg2 or "").lower() == "load_extension":
            self.refused = REFUSE_LOAD_EXTENSION
            return sqlite3.SQLITE_DENY
        return sqlite3.SQLITE_OK


def new_database():
    """A new database in memory with the limits of this server, and no guard yet."""
    connection = sqlite3.connect(":memory:", isolation_level=None)
    for category, value in LIMITS:
        connection.setlimit(category, value)
    connection.execute(f"PRAGMA max_page_count = {MAX_PAGES}").close()
    # Temporary tables and indexes stay in memory, not in files.
    connection.execute("PRAGMA temp_store = MEMORY").close()
    connection.text_factory = decode_text
    return connection


def value_size(value):
    """The size of one value for MAX_RESULT_BYTES."""
    if isinstance(value, str):
        return len(value) if value.isascii() else len(value.encode("utf-8"))
    if isinstance(value, bytes):
        return len(value)
    return 8


def run_statement(connection, guard, statement):
    """Runs one statement and returns its rows."""
    if not statement.strip(SQL_SPACE):
        raise ScriptError("the statement is empty")
    refused = refusal(statement)
    if refused:
        raise ScriptError(refused)
    guard.refused = None
    rows = []
    size = 0
    try:
        cursor = connection.execute(statement)
        try:
            for row in cursor:
                if len(rows) == MAX_ROWS:
                    raise ScriptError(f"the result has more than {MAX_ROWS} rows")
                size += sum(value_size(value) for value in row)
                if size > MAX_RESULT_BYTES:
                    raise ScriptError(f"the result has more than {MAX_RESULT_BYTES} bytes")
                rows.append(row)
        finally:
            cursor.close()
    except (sqlite3.Error, sqlite3.Warning, ValueError, MemoryError) as error:
        if guard.refused:
            raise ScriptError(guard.refused) from None
        if guard.stopped:
            raise ScriptError(STOPPED) from None
        # Python turns SQLITE_NOMEM, also from HEAP_LIMIT, into a MemoryError with no text.
        if isinstance(error, MemoryError):
            raise ScriptError("out of memory") from None
        raise ScriptError(str(error)) from None
    return rows


def run_script(connection, guard, sql):
    """The rules of a script of lekha-server: `execute_script` of the engine (ticket #79)."""
    # The sqlite3 module of Python does not pass a NUL character to SQLite.
    if "\x00" in sql:
        raise ScriptError("the script has a NUL character")
    statements = split_script(sql)
    if not any(statement.strip(SQL_SPACE) for statement in statements):
        raise ScriptError("the script has no statement")
    numbered = len(statements) > 1
    rows = []
    for number, statement in enumerate(statements, 1):
        try:
            rows = run_statement(connection, guard, statement)
        except ScriptError as error:
            if numbered:
                raise ScriptError(f"statement {number}: {error}") from None
            raise
    return rows


_local = threading.local()


def real_text(value, texts):
    """The text of SQLite for `CAST(<real> AS TEXT)`, from a database of this thread."""
    if value not in texts:
        if getattr(_local, "cast", None) is None:
            _local.cast = sqlite3.connect(":memory:")
        texts[value] = _local.cast.execute("SELECT CAST(? AS TEXT)", (value,)).fetchone()[0]
    return texts[value]


def result_json(rows):
    """The JSON body of the rows, in the form of lekha-server: each value is text or null."""
    out = ['{"ok":true,"rows":[']
    texts = {}
    for r, row in enumerate(rows):
        values = []
        for value in row:
            if value is None:
                values.append("null")
            elif value is NOT_UTF8:
                return error_json("this server cannot print a text that is not UTF-8")
            elif isinstance(value, int):
                values.append(f'"{value}"')
            elif isinstance(value, float):
                values.append(json_string(real_text(value, texts)))
            elif isinstance(value, str):
                values.append(json_string(value))
            else:
                return error_json("this server cannot print a blob")
        out.append(("," if r else "") + "[" + ",".join(values) + "]")
    out.append("]}")
    return "".join(out)


def query_timed(sql):
    """Runs the script on a new database. Returns the JSON body and the time of SQLite.

    The time runs from the start of the first statement to the end of the last one, with
    the read of its rows. It does not count the new database, its limits, the JSON or the
    write.
    """
    begin = time.perf_counter()
    try:
        connection = new_database()
        try:
            guard = Guard()
            connection.set_progress_handler(guard.tick, STEP)
            connection.set_authorizer(guard.authorize)
            begin = time.perf_counter()
            try:
                result = run_script(connection, guard, sql)
            except ScriptError as error:
                result = error
            took = time.perf_counter() - begin
        finally:
            connection.close()
    except Exception:  # noqa: BLE001 - each request gets an answer, and no text of it
        return error_json("the engine stopped on this input"), time.perf_counter() - begin
    if isinstance(result, ScriptError):
        return error_json(str(result)), took
    try:
        return result_json(result), took
    except Exception:  # noqa: BLE001 - the text of a real comes from SQLite, which can fail
        return error_json("the engine stopped on this input"), took


def query_json(sql):
    return query_timed(sql)[0]


def timing_headers(took, allow_origin):
    """`Server-Timing` with the time of SQLite in milliseconds with 3 decimals."""
    out = f"Server-Timing: engine;dur={took * 1000:.3f}\r\n"
    if allow_origin:
        out += "Access-Control-Expose-Headers: Server-Timing\r\n"
    return out


# --- HTTP, with the rules of lekha-server ---


def parse_head(head):
    """Returns the method, the path without the query string, the length of the body, and the
    value of the CF-Connecting-IP header (None when the head has no such header)."""
    try:
        text = head.decode("utf-8")
    except UnicodeDecodeError:
        raise HttpError(400) from None
    lines = text.split("\r\n")
    parts = lines[0].split(" ")
    if len(parts) != 3:
        raise HttpError(400)
    method, target, version = parts
    # The access log prints the method and the path, so they are plain ASCII.
    method_ok = 0 < len(method) <= 16 and all("A" <= c <= "Z" for c in method)
    target_ok = target.startswith("/") and all("!" <= c <= "~" for c in target)
    if not method_ok or not target_ok or version not in ("HTTP/1.1", "HTTP/1.0"):
        raise HttpError(400)
    path = target.split("?", 1)[0]
    length = None
    client = None
    for line in lines[1:]:
        name, colon, value = line.partition(":")
        if not colon:
            raise HttpError(400)
        name = name.lower() if name.isascii() else name
        if name == "transfer-encoding":
            raise HttpError(411)
        if name == "content-length":
            value = value.strip()
            digits = value != "" and all(c in "0123456789" for c in value)
            if length is not None or not digits:
                raise HttpError(400)
            # Digits that do not fit 9 places are a number that is too large.
            value = value.lstrip("0") or "0"
            if len(value) > 9 or int(value) > MAX_BODY:
                raise HttpError(413)
            length = int(value)
        if name == "cf-connecting-ip":
            client = value.strip()[:64] or None
    if length is None:
        if method == "POST":
            raise HttpError(411)
        length = 0
    return method, path, length, client


def _read_some(read, buf):
    try:
        chunk = read(1024)
    except OSError:
        raise HttpError(408) from None
    if not chunk:
        raise HttpError(400)
    buf.extend(chunk)


def read_request(read):
    """Reads one request with `read(n)`, which returns bytes. Raises HttpError."""
    buf = bytearray()
    while True:
        at = buf.find(b"\r\n\r\n", 0, MAX_HEAD)
        if at >= 0:
            break
        if len(buf) >= MAX_HEAD:
            raise HttpError(431)
        _read_some(read, buf)
    method, path, length, client = parse_head(bytes(buf[:at]))
    body = bytearray(buf[at + 4 :])
    while len(body) < length:
        _read_some(read, body)
    return Request(method, path, bytes(body[:length]), client)


def respond(request, allow_origin):
    if request.path in HEALTH_PATHS:
        allow = "GET"
    elif request.path in QUERY_PATHS:
        allow = "POST, OPTIONS"
    else:
        return error_response(404)
    if request.method == "GET" and request.path in HEALTH_PATHS:
        return Response(200, HEALTH)
    if request.method == "POST" and request.path in QUERY_PATHS:
        try:
            sql = request.body.decode("utf-8")
        except UnicodeDecodeError:
            return error_response(400)
        body, took = query_timed(sql)
        return Response(200, body, timing_headers(took, allow_origin))
    if request.method == "OPTIONS" and request.path in QUERY_PATHS:
        return Response(204, "", PREFLIGHT if allow_origin else "")
    response = error_response(405)
    response.extra = f"Allow: {allow}\r\n"
    return response


class RateLimit:
    """At most `requests` requests from one address in `window` seconds."""

    def __init__(self, requests=RATE_REQUESTS, window=RATE_WINDOW):
        self.requests = requests
        self.window = window
        self.times = {}
        self.lock = threading.Lock()

    def allow(self, address, now):
        """True when the request of `address` at `now` is within the limit. It counts it."""
        with self.lock:
            if len(self.times) > RATE_ADDRESSES:
                quiet = [a for a, t in self.times.items() if t[-1] <= now - self.window]
                for old in quiet:
                    del self.times[old]
            times = self.times.setdefault(address, deque())
            while times and times[0] <= now - self.window:
                times.popleft()
            if len(times) >= self.requests:
                return False
            times.append(now)
            return True


def finish(connection, config, start, line, response):
    """Writes the response and the access log line. The log never has the SQL text."""
    method, path, bytes_in = line
    try:
        connection.settimeout(config.timeout)
        connection.sendall(response.to_http(config.allow_origin))
    except OSError:
        pass
    if config.log:
        ms = int((time.monotonic() - start) * 1000)
        try:
            sys.stdout.write(f"{method} {path[:64]} {response.status} in={bytes_in} ms={ms}\n")
            sys.stdout.flush()
        except (OSError, ValueError):
            pass


def client_of(address, request):
    """The address that the rate limit counts.

    The Cloudflare tunnel connects from the loopback address and sends the address of the
    visitor in CF-Connecting-IP. A request from another address cannot set it.
    """
    peer = address[0] if isinstance(address, tuple) else address
    if request.client and peer in LOOPBACK:
        return request.client
    return peer


def handle(connection, address, config, limit):
    start = time.monotonic()
    end = start + config.timeout

    # One deadline for the whole request: a client that sends one byte every few seconds
    # does not hold a worker for longer.
    def read(n):
        left = end - time.monotonic()
        if left <= 0:
            raise TimeoutError
        connection.settimeout(left)
        return connection.recv(n)

    try:
        request = read_request(read)
    except HttpError as error:
        finish(connection, config, start, ("-", "-", 0), error_response(error.status))
        return
    line = (request.method, request.path, len(request.body))
    # The limit counts after the request is read, because the address of the visitor is in
    # the head. The server listens on the loopback address only, and Cloudflare sends each
    # request in full, so a slow request does not come through the tunnel.
    if not limit.allow(client_of(address, request), start):
        finish(connection, config, start, line, error_response(429))
        return
    finish(connection, config, start, line, respond(request, config.allow_origin))


def _work(jobs, config, limit):
    while True:
        connection, address = jobs.get()
        try:
            handle(connection, address, config, limit)
        except Exception as error:  # noqa: BLE001 - a worker does not stop
            try:
                sys.stderr.write(f"sqlite-server: {type(error).__name__} in a worker\n")
            except (OSError, ValueError):
                pass
        finally:
            connection.close()


def serve(listener, config):
    """Serves connections until the listener is closed.

    WORKERS threads take connections from a queue of QUEUE. When the queue is full, the
    answer is 503.
    """
    jobs = queue.Queue(QUEUE)
    limit = RateLimit()
    for n in range(WORKERS):
        worker = threading.Thread(
            target=_work, args=(jobs, config, limit), name=f"{WORKER_NAME}{n}", daemon=True
        )
        worker.start()
    while True:
        try:
            connection, address = listener.accept()
        except OSError:
            if listener.fileno() < 0:
                return
            # Do not spin when accept fails again and again.
            time.sleep(0.05)
            continue
        try:
            jobs.put_nowait((connection, address))
        except queue.Full:
            finish(connection, config, time.monotonic(), ("-", "-", 0), error_response(503))
            connection.close()


def parse_address(text):
    """(family, host, port) for `a.b.c.d:port` or `[v6]:port`, or None."""
    host, colon, port = text.rpartition(":")
    if not colon or not port.isascii() or not port.isdigit() or len(port) > 5:
        return None
    if not 0 < int(port) < 65536:
        return None
    family = socket.AF_INET
    if host.startswith("[") and host.endswith("]"):
        host, family = host[1:-1], socket.AF_INET6
    try:
        socket.inet_pton(family, host)
    except (OSError, ValueError):
        return None
    return family, host, int(port)


def main():
    text = os.environ.get("SQLITE_SERVER_ADDR", "127.0.0.1:8081")
    address = parse_address(text)
    if address is None:
        message = f"sqlite-server: SQLITE_SERVER_ADDR {text!r} is not an IP address and a port"
        print(message, file=sys.stderr)
        sys.exit(2)
    family, host, port = address
    try:
        listener = socket.socket(family, socket.SOCK_STREAM)
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        listener.bind((host, port))
        listener.listen(64)
    except OSError as error:
        print(f"sqlite-server: cannot listen on {text}: {error}", file=sys.stderr)
        sys.exit(1)
    heap = sqlite3.connect(":memory:")
    heap.execute(f"PRAGMA hard_heap_limit = {HEAP_LIMIT}").close()
    heap.close()
    print(f"sqlite-server: listening on {text}, engine sqlite {sqlite3.sqlite_version}", flush=True)
    serve(listener, Config(allow_origin=os.environ.get("LEKHA_ALLOW_ORIGIN", "")))


if __name__ == "__main__":
    main()
