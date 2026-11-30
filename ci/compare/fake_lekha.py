#!/usr/bin/env python3
"""A fake `lekha run` for test_compare.py. It speaks the protocol of the section "The command line" of README.md.

It answers each statement with its own SQLite, so its answers are the same as the answers of SQLite.
A comment in a statement asks for another answer: /* fake: error */, /* fake: ok0 */, /* fake: drop */,
/* fake: real */, /* fake: reverse */, /* fake: panic */, /* fake: garbage */, /* fake: noend */ and
/* fake: sleep */. /* fake: extra */ writes one more line after the last `end`.
A blob is an error, because lekha has no blob.
"""

import os
import re
import sqlite3
import sys
import time


def value_text(value):
    if value is None:
        return "null"
    if isinstance(value, int):
        return f"int {value}"
    if isinstance(value, float):
        # Rust's {:?} writes 1e20 and 1e-7 where Python writes 1e+20 and 1e-07.
        return "real " + re.sub(r"e\+?(-?)0*([0-9])", r"e\1\2", repr(value))
    if isinstance(value, bytes):
        raise ValueError("lekha has no blob")
    return f"text {value}"


def answer(db, sql):
    """The lines of the answer to one statement."""
    mode = re.search(r"/\* fake: (\w+) \*/", sql)
    mode = mode[1] if mode else ""
    if mode == "error":
        return ["error fake error"]
    if mode == "ok0":
        return ["ok 0"]
    if mode == "garbage":
        return ["garbage"]
    if mode == "sleep":
        time.sleep(30)
    try:
        rows = db.execute(sql).fetchall()
        lines = ["\t".join(value_text(value) for value in row) for row in rows]
    except Exception as error:
        return ["error " + str(error).replace("\n", " ").replace("\t", " ")]
    if mode == "drop":
        lines = lines[:-1]
    if mode == "real":
        lines = [re.sub(r"\bint (-?[0-9]+)", r"real \1.0", line) for line in lines]
    if mode == "reverse":
        lines.reverse()
    return [f"ok {len(lines)}"] + lines


def main():
    if sys.argv[1:] != ["run"]:
        print("usage: lekha run", file=sys.stderr)
        sys.exit(2)
    db = None
    panicked = False
    extra = False
    for line in sys.stdin:
        sql = line.rstrip("\n")
        if not sql.strip():
            if db is not None:
                print("end", flush=True)
                db = None
            continue
        if db is None:
            db = sqlite3.connect(":memory:", isolation_level=None)
            db.text_factory = bytes.hex
            # With FAKE_LEKHA_REVERSE=1, a SELECT with no ORDER BY gives its rows in another order, as an engine may.
            if os.environ.get("FAKE_LEKHA_REVERSE") == "1":
                db.execute("PRAGMA reverse_unordered_selects = ON")
            panicked = False
        if panicked:
            print("error skipped after a panic", flush=True)
        elif "/* fake: panic */" in sql:
            print("error panic: fake panic", flush=True)
            panicked = True
        else:
            print("\n".join(answer(db, sql)), flush=True)
            if "/* fake: noend */" in sql:
                return
            extra = extra or "/* fake: extra */" in sql
    if db is not None:
        print("end", flush=True)
    if extra:
        print("ok 0", flush=True)


if __name__ == "__main__":
    main()
