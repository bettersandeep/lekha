"""Runs generated SQL on lekha and on real SQLite, and counts each difference. Python standard library only.

python3 ci/compare/compare.py --lekha <binary> [--group <name>]... [--seed <n>] [--cases <n>] [--show <n>] [--check <baseline file>]

The oracle is the sqlite3 module of Python in the image python:3.13-slim: SQLite 3.46.1.
lekha runs as `<binary> run`, with the protocol of the section "The command line" of README.md.
docs/compare.md has the classes, the gate set and how to read the report.
The code runs from the folder of this file, and gen.py comes from the same folder: the caller picks
that folder. CI runs the copy of the pull request, and the runner runs the copy of origin/main.
Exit codes: 0, 1 when --check fails, 2 for wrong arguments, 3 when the SQLite is not the oracle.
"""

import argparse
import collections
import re
import sqlite3
import subprocess
import sys

import gen

# The oracle. It changes only in a pull request that changes this line and tests/compare/baseline.txt together.
ORACLE = "3.46.1"
# The gate set: seeds 1 to 4, and the cases that give 500 statements for each seed, so 2,000 statements
# for each group: 50 cases of 10 statements, or 500 cases of 1 statement in the group expr.
SEEDS = (1, 2, 3, 4)
SEED_STATEMENTS = 500
# The time limit for the whole run of lekha, in seconds.
TIME_LIMIT = 120
AGREE = ("same", "both-error")


def main(argv):
    parser = argparse.ArgumentParser(prog="compare.py", description="Compares lekha with SQLite on generated SQL.")
    parser.add_argument("--lekha", required=True, help="the lekha binary")
    parser.add_argument("--group", action="append", choices=gen.GROUPS, help="a group to run; without it, each group")
    parser.add_argument("--seed", type=int, help="one seed; without it, the seeds of the gate set")
    parser.add_argument("--cases", type=int, help="the number of cases of each group and seed; without it, the cases of the gate set")
    parser.add_argument("--show", type=int, default=0, help="the number of statements to show for each group and class")
    parser.add_argument("--check", help="the baseline file to check the numbers against")
    args = parser.parse_args(argv)
    if sqlite3.sqlite_version != ORACLE:
        print(f"compare: the oracle is SQLite {ORACLE}, but this Python has SQLite {sqlite3.sqlite_version}", file=sys.stderr)
        return 3
    groups = args.group or list(gen.GROUPS)
    seeds = SEEDS if args.seed is None else (args.seed,)
    cases = []
    for group in groups:
        count = args.cases
        if count is None:
            count = SEED_STATEMENTS // gen.CASE_SIZES[group]
        for seed in seeds:
            for number in range(count):
                cases.append((group, f"{group} seed {seed} case {number}", gen.case(group, seed, number)))
    records = compare(args.lekha, cases)
    counts = report(groups, records)
    show(groups, records, args.show)
    if args.check:
        return check(counts, args.check)
    return 0


def compare(binary, cases):
    """Runs the cases on both sides. cases is a list of (group, name, statements).
    Returns one record for each statement: (group, name, statements, index, class, SQLite answer, lekha answer)."""
    lekha_answers = run_lekha(binary, [statements for _, _, statements in cases])
    records = []
    for (group, name, statements), mine in zip(cases, lekha_answers):
        theirs = run_sqlite(statements)
        for index, kind in enumerate(classify_case(statements, theirs, mine)):
            records.append((group, name, statements, index, kind, theirs[index], mine[index]))
    return records


def run_lekha(binary, cases):
    """The answers of lekha to the statements of each case. All cases go to one `lekha run` process."""
    text = "\n\n".join("\n".join(sql for sql, _ in statements) for statements in cases) + "\n"
    end_note = "the output stops before the end of the case"
    try:
        done = subprocess.run([binary, "run"], input=text.encode(), capture_output=True, timeout=TIME_LIMIT)
        output = done.stdout
    except subprocess.TimeoutExpired as error:
        output = error.stdout or b""
        end_note = f"no output within the time limit of {TIME_LIMIT} seconds"
    raw_lines = output.split(b"\n")
    if raw_lines[-1] == b"":
        raw_lines.pop()
    lines = []
    for raw in raw_lines:
        try:
            lines.append(raw.decode("utf-8"))
        except UnicodeDecodeError:
            # A line that is not UTF-8 gets a text that no form of the protocol accepts, so its statement is a crash.
            lines.append(f"\0the line is not UTF-8: {raw!r}")
    answers = []
    at = 0
    for statements in cases:
        case_answers, at = read_case(lines, at, len(statements), end_note)
        answers.append(case_answers)
    # A line after the last `end` breaks the protocol too. The last statement of the last case gets the crash.
    if at < len(lines) and answers:
        answers[-1][-1] = ("crash", f"more output after the last case: {lines[at]!r}")
    return answers


def read_case(lines, at, count, end_note):
    """The answers to the count statements of one case, from line at, and the line after the case.
    When the output breaks the protocol, the statement there gets the answer ("crash", <reason>), the
    statements after it get the same answer, and the reading goes on after the next line `end`."""
    answers = []
    try:
        while len(answers) < count:
            answer, at = read_answer(lines, at)
            answers.append(answer)
        if lines[at] != "end":
            raise ValueError(f"no end for the case, but the line {lines[at]!r}")
        return answers, at + 1
    except IndexError:
        reason = end_note
    except ValueError as error:
        reason = str(error)
    # A case with an answer for each statement and no end: the last statement gets the crash.
    if len(answers) == count:
        answers.pop()
    while len(answers) < count:
        answers.append(("crash", reason))
    while at < len(lines) and lines[at] != "end":
        at += 1
    return answers, at + 1


def read_answer(lines, at):
    """One answer of lekha from line at, and the line after it: ("ok", rows), ("error", text) or ("crash", text).
    A line that breaks the protocol is a ValueError, and the end of the output is an IndexError."""
    header = lines[at]
    if header.startswith("error "):
        text = header[len("error "):]
        if text.startswith("panic: ") or text == "skipped after a panic":
            return ("crash", text), at + 1
        return ("error", text), at + 1
    match = re.fullmatch(r"ok (0|[1-9][0-9]*)", header)
    if not match:
        raise ValueError(f"not a header: {header!r}")
    rows = []
    for row_at in range(at + 1, at + 1 + int(match[1])):
        rows.append(tuple(read_value(value) for value in lines[row_at].split("\t")))
    return ("ok", rows), at + 1 + len(rows)


def read_value(text):
    """One value of a row of lekha, as (kind, value). A text stays the hex of its UTF-8 bytes.
    Each form is exact: a kind, one space and the data, as #134 writes it. A real is the text of Rust's {:?}."""
    if text == "null":
        return ("null", None)
    match = re.fullmatch(r"int (-?(?:0|[1-9][0-9]*))", text)
    if match:
        return ("int", int(match[1]))
    match = re.fullmatch(r"real (-?(?:inf|NaN|[0-9]+(?:\.[0-9]+)?(?:e-?[0-9]+)?))", text)
    if match:
        return ("real", float(match[1]))
    match = re.fullmatch(r"text ((?:[0-9a-f]{2})*)", text)
    if match:
        return ("text", match[1])
    raise ValueError(f"not a value: {text!r}")


def run_sqlite(statements):
    """The answers of SQLite to the statements of one case, on a new in-memory database."""
    db = sqlite3.connect(":memory:", isolation_level=None)
    # A text comes as the hex of its UTF-8 bytes, the form of lekha, and a blob comes as bytes.
    # So a text that is not UTF-8 is no error here.
    db.text_factory = bytes.hex
    answers = []
    for sql, _ in statements:
        try:
            rows = db.execute(sql).fetchall()
        except Exception as error:  # also the ValueError and the OverflowError of the module
            answers.append(("error", one_line(str(error))))
            continue
        answers.append(("ok", [tuple(sqlite_value(value) for value in row) for row in rows]))
    db.close()
    return answers


def sqlite_value(value):
    if value is None:
        return ("null", None)
    if isinstance(value, int):
        return ("int", value)
    if isinstance(value, float):
        return ("real", value)
    if isinstance(value, bytes):
        return ("blob", value.hex())
    return ("text", value)


def one_line(text):
    """An error text as lekha writes it: each newline and tab is one space."""
    return text.replace("\n", " ").replace("\t", " ")


def classify_case(statements, sqlite_answers, lekha_answers):
    """The class of each statement of one case.
    After the first statement that is not same and not both-error, the two databases can hold
    other rows, so each later statement is skipped, also a panic or a broken answer.
    report() counts those on their own line."""
    classes = []
    differed = False
    for (_, ordered), theirs, mine in zip(statements, sqlite_answers, lekha_answers):
        if differed:
            kind = "skipped"
        elif mine[0] == "crash":
            kind = "crash"
        else:
            kind = classify(theirs, mine, ordered)
        if kind not in AGREE:
            differed = True
        classes.append(kind)
    return classes


def classify(theirs, mine, ordered):
    """The class of one statement from the SQLite answer and the lekha answer, which is not a crash."""
    if theirs[0] == "error" and mine[0] == "error":
        return "both-error"
    if mine[0] == "error":
        return "lekha-error"
    if theirs[0] == "error":
        return "wrong"
    # An int is never the same as a real: the kind is part of each value.
    # Python compares the floats, so float() of the text of lekha must give the float of SQLite.
    if ordered:
        same = theirs[1] == mine[1]
    else:
        same = collections.Counter(theirs[1]) == collections.Counter(mine[1])
    return "same" if same else "wrong"


def report(groups, records):
    """Prints the report, and returns the count of each class for each group."""
    counts = {}
    for group in groups:
        counts[group] = collections.Counter(kind for record_group, _, _, _, kind, _, _ in records if record_group == group)
    for group in groups:
        count = counts[group]
        agree = count["same"] + count["both-error"]
        print(f"compare: {group} agree {agree} wrong {count['wrong']} lekha-error {count['lekha-error']} "
              f"crash {count['crash']} of {sum(count.values())}")
    total = sum(counts.values(), collections.Counter())
    print(f"compare total: agree {total['same'] + total['both-error']} wrong {total['wrong']} "
          f"lekha-error {total['lekha-error']} crash {total['crash']} skipped {total['skipped']} of {sum(total.values())}")
    same_text = 0
    for _, _, _, _, kind, theirs, mine in records:
        if kind == "both-error" and theirs[1] == mine[1]:
            same_text += 1
    print(f"compare info: {same_text} of {total['both-error']} both-error statements have the same error text on both sides")
    # The first crash answer of each case, when it is skipped. The answers after it in its case come from the same crash.
    late = 0
    seen = set()
    for _, name, _, _, kind, _, mine in records:
        if mine[0] == "crash" and name not in seen:
            seen.add(name)
            if kind == "skipped":
                late += 1
    print(f"compare info: {late} panics or broken answers of lekha come after a difference, so they are skipped")
    return counts


def show(groups, records, limit):
    """Prints the first limit statements of the classes wrong and crash of each group, then of lekha-error."""
    for wanted in (("wrong", "crash"), ("lekha-error",)):
        for group in groups:
            picked = [record for record in records if record[0] == group and record[4] in wanted]
            for _, name, statements, index, kind, theirs, mine in picked[:limit]:
                print()
                print(f"--- {kind}: {name}, statement {index + 1}")
                for number, (sql, ordered) in enumerate(statements[: index + 1]):
                    mark = ">" if number == index else " "
                    print(f"{mark} {sql}")
                if statements[index][1]:
                    print("  (the rows are compared in order)")
                print(f"  sqlite: {answer_text(theirs)}")
                print(f"  lekha:  {answer_text(mine)}")
                if kind == "wrong" and theirs[0] == "ok" and mine[0] == "ok":
                    print(difference_text(theirs[1], mine[1], statements[index][1]))


def difference_text(theirs, mine, ordered):
    """The first row that differs, with its number from 1. The rows of a multiset are sorted first."""
    where = ""
    if not ordered:
        # A value is (kind, value), so two values of one kind compare by value, and of two kinds by kind.
        theirs = sorted(theirs)
        mine = sorted(mine)
        where = " of the sorted rows"
    index = 0
    while index < len(theirs) and index < len(mine) and theirs[index] == mine[index]:
        index += 1
    sqlite_row = row_text(theirs[index]) if index < len(theirs) else "no row"
    lekha_row = row_text(mine[index]) if index < len(mine) else "no row"
    return f"  first difference: row {index + 1}{where}: sqlite {sqlite_row}, lekha {lekha_row}"


def answer_text(answer):
    """One answer in short: the first 10 rows."""
    if answer[0] != "ok":
        return f"{answer[0]} {answer[1]}"
    rows = [row_text(row) for row in answer[1][:10]]
    if len(answer[1]) > 10:
        rows.append("...")
    return " ".join([f"ok {len(answer[1])}"] + rows)


def row_text(row):
    """One row in short, with a quote around each text and a decimal point in each real."""
    values = []
    for kind, value in row:
        if kind == "null":
            values.append("NULL")
        elif kind == "text":
            values.append(repr(bytes.fromhex(value).decode("utf-8", "replace")))
        elif kind == "blob":
            values.append(f"x'{value}'")
        else:
            values.append(repr(value))
    return "(" + ", ".join(values) + ")"


def check(counts, path):
    """Checks the counts against the baseline file. Returns the exit code: 0, or 1 with a message for each difference."""
    baseline = {}
    with open(path, encoding="utf-8") as lines:
        for line in lines:
            if line.strip():
                group, agree, wrong = line.split()
                baseline[group] = (int(agree), int(wrong))
    failed = False
    for group in baseline:
        if group not in counts:
            print(f"compare: the baseline has the group {group}, but this run does not")
            failed = True
    for group, count in counts.items():
        agree = count["same"] + count["both-error"]
        if group not in baseline:
            print(f"compare: this run has the group {group}, but the baseline does not. Write the line: {group} {agree} {count['wrong']}")
            failed = True
            continue
        if agree != baseline[group][0]:
            print(f"compare: {group} agree is {agree}, but the baseline has {baseline[group][0]}. Write {agree}.")
            failed = True
        if count["wrong"] != baseline[group][1]:
            print(f"compare: {group} wrong is {count['wrong']}, but the baseline has {baseline[group][1]}. Write {count['wrong']}.")
            failed = True
        if count["crash"]:
            print(f"compare: {group} has {count['crash']} crash statements. A crash is never allowed.")
            failed = True
    if failed:
        return 1
    print("compare: the numbers are equal to the baseline")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
