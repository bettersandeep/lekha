"""Writes journey.json: the pass count after each merge of a pull request.

Usage: python3 site/make_journey.py

Reads the history of the checkout that holds this script, with git.
It follows the first-parent line of HEAD.
A merge of a pull request is a commit with the subject "Merge pull request #<n> from <branch>".
The first line of its body is the title of the pull request.
The pass count is the sum of the counts of all lines of tests/slt/baseline.txt at that commit.
"files" is the number of lines of that file, one line for each test file of the measure.
"measure_changed" is true when "files" is not the same as for the merge before it.
Writes journey.json next to this script.
Python 3, standard library only.
"""

import json
import re
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

BASELINE = "tests/slt/baseline.txt"
MERGE = re.compile(r"Merge pull request #([0-9]+) from ")
# The fields of one commit in the output of git log, and the end of one commit.
FIELD, RECORD = "\x1f", "\x1e"
LOG_FORMAT = "%H%x1f%ct%x1f%s%x1f%b%x1e"
# The exit status when the history has no merge of a pull request. build.sh knows this number.
NO_MERGES = 3


class NoMerges(ValueError):
    """The first-parent history of HEAD has no merge of a pull request."""


def git(*args):
    """Runs git in the checkout of this script and returns its output.

    This is the only place that calls git. The test gives journey() a different function.
    """
    done = subprocess.run(["git", *args], cwd=Path(__file__).parent, capture_output=True, check=True)
    return done.stdout.decode("utf-8", errors="replace")


def passed(text):
    """Returns the sum of the counts of the text of a baseline file.

    Each line is <file>, a space and <count>, as check_baseline in tests/slt.rs reads it.
    """
    total = 0
    for line in text.splitlines():
        file, space, count = line.rpartition(" ")
        if not space or not file or not (count.isascii() and count.isdigit()):
            raise ValueError(f"cannot understand the line {line!r} of {BASELINE}")
        total += int(count)
    return total


def journey(git):
    """Returns the content of journey.json. `git` takes the arguments of git and returns its output."""
    commit = git("rev-parse", "HEAD").strip()
    log = git("log", "--first-parent", "--no-show-signature", "--encoding=UTF-8", f"--format={LOG_FORMAT}", "HEAD")
    merges = []
    for record in log.split(RECORD):
        record = record.lstrip("\n")
        if not record:
            continue
        sha, seconds, subject, body = record.split(FIELD, 3)
        match = MERGE.match(subject)
        if not match:
            continue
        # ls-tree prints nothing when the commit does not have the file.
        # That is a pass count of 0, and 0 test files.
        count = 0
        files = 0
        if git("ls-tree", "--full-tree", "--name-only", sha, "--", BASELINE).strip():
            text = git("show", f"{sha}:{BASELINE}")
            try:
                count = passed(text)
            except ValueError as error:
                raise ValueError(f"commit {sha}: {error}") from None
            # passed() took each line as the line of one test file.
            files = len(text.splitlines())
        title = body.strip().split("\n", 1)[0].strip()
        merged_at = datetime.fromtimestamp(int(seconds), timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        entry = {"pr": int(match[1]), "title": title, "merged_at": merged_at, "passed": count, "files": files}
        merges.append(entry)
    if not merges:
        raise NoMerges("the first-parent history of HEAD has no merge of a pull request")
    merges.reverse()  # git log gives the newest commit first.
    # The measure changed when the number of test files is not the number of the merge before.
    # A higher sum of such a merge is not a gain of the engine: more records are counted.
    # Before the first merge of the list, the number is 0.
    before = 0
    for merge in merges:
        merge["measure_changed"] = merge["files"] != before
        before = merge["files"]
    return {"generated_from_commit": commit, "merges": merges}


def render(data):
    """Returns the text of journey.json."""
    return json.dumps(data, indent=1) + "\n"


def main(git, out):
    """Writes the file `out` and returns the exit status. An error goes to stderr as one line.

    The status is NO_MERGES when the history has no merge of a pull request, and 1 for each other error.
    build.sh reads the status: with NO_MERGES it builds the page with no journey.json.
    """
    try:
        text = render(journey(git))
    except NoMerges as error:
        print(f"make_journey.py: {error}", file=sys.stderr)
        return NO_MERGES
    except ValueError as error:
        print(f"make_journey.py: {error}", file=sys.stderr)
        return 1
    except OSError as error:
        print(f"make_journey.py: cannot run git: {error}", file=sys.stderr)
        return 1
    except subprocess.CalledProcessError as error:
        reason = error.stderr.decode("utf-8", errors="replace").strip()
        print(f"make_journey.py: git {error.cmd[1]} failed: {reason}", file=sys.stderr)
        return 1
    out.write_text(text, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(git, Path(__file__).parent / "journey.json"))
