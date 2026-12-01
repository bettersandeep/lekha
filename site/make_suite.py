"""Writes suite.json: the score of lekha on SQLite's whole sqllogictest suite, for the score line of the page.

Usage: python3 site/make_suite.py

Reads tests/slt/fullsuite.txt of the checkout that holds this script.
It has one line <file> <passed> for each file of the whole suite that the harness runs.
"passed" is the sum of the counts, and "files" is the number of lines.
That file has no count of all records, so "applicable" is the constant APPLICABLE.
Writes suite.json next to this script.
Python 3, standard library only.
"""

import json
import sys
from pathlib import Path

FULLSUITE = Path(__file__).parent.parent / "tests" / "slt" / "fullsuite.txt"
# The records of the files of tests/slt/FULLSUITE.SHA256 that apply to SQLite: the <applicable> of the line
# `slt total: <passed>/<applicable>` of the harness on the whole suite, and the row "All 14 parts" of
# docs/completeness.md. The files are fixed by their checksums and the harness is tests/slt.rs,
# so the number changes only with a change of the measure.
APPLICABLE = 5_899_831


def suite(text):
    """Returns the content of suite.json for the text of tests/slt/fullsuite.txt."""
    passed = files = 0
    for line in text.splitlines():
        file, space, count = line.rpartition(" ")
        if not space or not file or not (count.isascii() and count.isdigit()):
            raise ValueError(f"cannot understand the line {line!r} of tests/slt/fullsuite.txt")
        passed += int(count)
        files += 1
    if files == 0:
        raise ValueError("tests/slt/fullsuite.txt has no line")
    if passed > APPLICABLE:
        raise ValueError(f"{passed} records pass, more than the {APPLICABLE} records of the suite")
    return {"passed": passed, "applicable": APPLICABLE, "files": files}


if __name__ == "__main__":
    try:
        content = suite(FULLSUITE.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        print(f"make_suite.py: {error}", file=sys.stderr)
        sys.exit(1)
    (Path(__file__).parent / "suite.json").write_text(json.dumps(content) + "\n", encoding="utf-8")
