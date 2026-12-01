"""Writes fullsuite.json: the score of lekha on SQLite's whole sqllogictest suite, for the score line of the page.

Usage: python3 site/make_fullsuite.py

Reads tests/slt/fullsuite.txt of this checkout: one line `<file> <passed>` for each file of the suite that runs.
The runner checks each count of that file against a run of the harness on each ticket.
Writes fullsuite.json next to this script. Each error ends with status 1 and writes no file.
Python 3, standard library only. No network and no git.
"""

import json
import sys
from pathlib import Path

SITE = Path(__file__).parent
COUNTS = SITE.parent / "tests" / "slt" / "fullsuite.txt"
# The records of the files of tests/slt/FULLSUITE.SHA256 that apply to SQLite: `<applicable>` of the line
# `slt total: <passed>/<applicable>` of `yt fullsuite` (1 Dec 2026), and the column "Of" of docs/completeness.md.
# fullsuite.txt has no such number. It depends on the files and the parser of the harness, not on the engine.
APPLICABLE = 5_899_831
# The files of SQLite's whole sqllogictest suite. docs/completeness.md says why 4 of them do not run.
SUITE_FILES = 622


def render(text):
    """Returns the score for the text of fullsuite.txt."""
    files = {}
    for line in text.splitlines():
        parts = line.split(" ")
        if len(parts) != 2 or not (parts[1].isascii() and parts[1].isdigit()) or parts[0] in files:
            raise ValueError(f"the line of fullsuite.txt is not `<file> <passed>`: {line!r}")
        files[parts[0]] = int(parts[1])
    if not files:
        raise ValueError("fullsuite.txt is empty")
    passed = sum(files.values())
    if len(files) > SUITE_FILES or passed > APPLICABLE:
        raise ValueError(f"fullsuite.txt has {len(files)} files and {passed} records that pass: more than the suite")
    return {"files": len(files), "suite_files": SUITE_FILES, "passed": passed, "applicable": APPLICABLE}


def main():
    try:
        score = render(COUNTS.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        print(f"make_fullsuite.py: {error}", file=sys.stderr)
        return 1
    (SITE / "fullsuite.json").write_text(json.dumps(score) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
