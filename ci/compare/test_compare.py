"""Tests for compare.py and gen.py, with fake_lekha.py in place of lekha and with the real sqlite3.

Run them in the image of the oracle, with no network:
docker run --rm --network none -v "$PWD":/src:ro python:3.13-slim python3 -m unittest discover -s /src/ci/compare -p 'test_*.py'
"""

import contextlib
import io
import os
import re
import subprocess
import sys
import tempfile
import unittest
import unittest.mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import compare  # noqa: E402
import gen  # noqa: E402
import gen_main  # noqa: E402

FAKE = os.path.join(HERE, "fake_lekha.py")
# The command that makes the lines of the baseline from a report. docs/compare.md has the same command.
BASELINE_SED = r"sed -n 's/^compare: \([a-z]*\) agree \([0-9]*\) wrong \([0-9]*\) .*/\1 \2 \3/p'"


def run_cases(*cases):
    """The classes of the statements of each case, with the fake lekha.
    A case is a list of statements, and a statement is a SQL text or (sql, ordered)."""
    named = []
    for number, statements in enumerate(cases):
        pairs = [statement if isinstance(statement, tuple) else (statement, False) for statement in statements]
        named.append(("g", str(number), pairs))
    classes = [[] for _ in cases]
    for _, name, _, _, kind, _, _ in compare.compare(FAKE, named):
        classes[int(name)].append(kind)
    return classes


def script_lekha(folder, body):
    """A fake lekha that is a shell script with this body. Returns its path."""
    path = os.path.join(folder, "lekha")
    with open(path, "w", encoding="utf-8") as file:
        file.write("#!/bin/sh\ncat >/dev/null\n" + body)
    os.chmod(path, 0o755)
    return path


def run_main(*args):
    """The exit code and the standard output of compare.py with these arguments."""
    output = io.StringIO()
    with contextlib.redirect_stdout(output):
        code = compare.main(["--lekha", FAKE, *args])
    return code, output.getvalue()


class ClassTest(unittest.TestCase):
    def test_same_and_both_error(self):
        case = ["CREATE TABLE t (a, b)", "INSERT INTO t VALUES (1, 'é'), (NULL, '')", "SELECT a, b FROM t", "SELECT nosuch()"]
        # A statement with no result columns is ok 0 on the lekha side.
        self.assertEqual(run_cases(case), [["same", "same", "same", "both-error"]])

    def test_lekha_error_skips_the_rest_of_the_case(self):
        self.assertEqual(run_cases(["SELECT 1 /* fake: error */", "SELECT 2"], ["SELECT 3"]), [["lekha-error", "skipped"], ["same"]])

    def test_wrong(self):
        rows_differ = "SELECT 1 UNION ALL SELECT 2 /* fake: drop */"
        sqlite_error = "SELECT nosuch() /* fake: ok0 */"
        self.assertEqual(run_cases([rows_differ, "SELECT 3"], [sqlite_error]), [["wrong", "skipped"], ["wrong"]])

    def test_an_int_is_never_a_real(self):
        self.assertEqual(run_cases(["SELECT 1 /* fake: real */"], ["SELECT 1.5, -0.0, 1e20 /* fake: real */"]), [["wrong"], ["same"]])

    def test_rows_are_a_multiset_unless_ordered(self):
        sql = "SELECT 1 UNION ALL SELECT 1 UNION ALL SELECT 2 /* fake: reverse */"
        self.assertEqual(run_cases([sql], [(sql, True)], [(sql.replace("reverse", "none"), True)]), [["same"], ["wrong"], ["same"]])

    def test_panic(self):
        cases = run_cases(["SELECT 1", "SELECT 2 /* fake: panic */", "SELECT 3"], ["SELECT 4"])
        self.assertEqual(cases, [["same", "crash", "skipped"], ["same"]])

    def test_skipped_after_a_panic_with_no_panic_is_a_crash(self):
        self.assertEqual(compare.read_answer(["error skipped after a panic"], 0), (("crash", "skipped after a panic"), 1))

    def test_a_crash_after_a_difference_is_skipped_and_counted(self):
        records = compare.compare(FAKE, [("g", "0", [("SELECT 1 /* fake: error */", False), ("SELECT 2 /* fake: panic */", False)])])
        self.assertEqual([record[4] for record in records], ["lekha-error", "skipped"])
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            compare.report(["g"], records)
        self.assertIn("compare info: 1 panics or broken answers of lekha come after a difference, so they are skipped", output.getvalue())

    def test_a_missing_end_is_a_crash(self):
        cases = run_cases(["SELECT 1", "SELECT 2 /* fake: noend */"], ["SELECT 3"])
        self.assertEqual(cases, [["same", "crash"], ["crash"]])

    def test_a_line_out_of_the_protocol_is_a_crash(self):
        cases = run_cases(["SELECT 1 /* fake: garbage */", "SELECT 2"], ["SELECT 3"])
        # The reading goes on after the end of the broken case.
        self.assertEqual(cases, [["crash", "skipped"], ["same"]])

    def test_no_output_within_the_time_limit_is_a_crash(self):
        with unittest.mock.patch.object(compare, "TIME_LIMIT", 1):
            records = compare.compare(FAKE, [("g", "0", [("SELECT 1", False), ("SELECT 2 /* fake: sleep */", False)])])
        self.assertEqual([record[4] for record in records], ["same", "crash"])
        self.assertEqual(records[1][6], ("crash", "no output within the time limit of 1 seconds"))

    def test_a_value_out_of_the_protocol_is_a_crash(self):
        # The forms of #134: null, int <decimal>, real <text of Rust's {:?}>, text <hex>, with one space after the kind.
        broken = ["text", "int", "real", "null ", " null", "NULL", "bool 1", "", "int  1", "int 1.5", "int 01", "int +1",
                  "real x", "real 1.5x", "real  1.5", "real 1_0", "real 1.", "text 4A", "text 4", "text ab "]
        for line in broken:
            answers, at = compare.read_case(["ok 1", line, "end"], 0, 1, "stop")
            self.assertEqual(answers[0][0], "crash", repr(line))
            self.assertEqual(at, 3)
        good = {"null": ("null", None), "text ": ("text", ""), "text c3a9": ("text", "c3a9"), "int -9223372036854775808": ("int", -9223372036854775808),
                "real 1e20": ("real", 1e20), "real -0.0": ("real", -0.0), "real 1.5e-7": ("real", 1.5e-7), "real -inf": ("real", float("-inf"))}
        for line, value in good.items():
            self.assertEqual(compare.read_value(line), value, line)

    def test_output_that_is_not_utf8_is_a_crash(self):
        with tempfile.TemporaryDirectory() as folder:
            lekha = script_lekha(folder, "printf 'error \\377\\nend\\n'\n")
            records = compare.compare(lekha, [("g", "0", [("SELECT nosuch()", False)])])
        self.assertEqual(records[0][4], "crash")
        self.assertIn("not UTF-8", records[0][6][1])

    def test_output_after_the_last_case_is_a_crash(self):
        records = compare.compare(FAKE, [("g", "0", [("SELECT 1", False)]), ("g", "1", [("SELECT 2 /* fake: extra */", False)])])
        self.assertEqual([record[4] for record in records], ["same", "crash"])
        self.assertEqual(records[1][6], ("crash", "more output after the last case: 'ok 0'"))


class CommandTest(unittest.TestCase):
    def test_another_sqlite_is_not_the_oracle(self):
        error = io.StringIO()
        with unittest.mock.patch.object(compare.sqlite3, "sqlite_version", "3.45.0"), contextlib.redirect_stderr(error):
            self.assertEqual(run_main("--group", "expr", "--cases", "1")[0], 3)
        self.assertIn("the oracle is SQLite 3.46.1, but this Python has SQLite 3.45.0", error.getvalue())

    def test_report(self):
        code, output = run_main("--group", "expr", "--group", "order", "--seed", "1", "--cases", "3")
        self.assertEqual(code, 0)
        lines = output.splitlines()
        # A case of expr has one statement, and a case of order has 10.
        self.assertRegex(lines[0], r"^compare: expr agree \d+ wrong 0 lekha-error \d+ crash 0 of 3$")
        self.assertRegex(lines[1], r"^compare: order agree \d+ wrong 0 lekha-error \d+ crash 0 of 30$")
        self.assertRegex(lines[2], r"^compare total: agree \d+ wrong 0 lekha-error \d+ crash 0 skipped \d+ of 33$")
        self.assertRegex(lines[3], r"^compare info: \d+ of \d+ both-error statements have the same error text on both sides$")

    def test_show(self):
        records = compare.compare(FAKE, [("g", "g seed 1 case 0", [("SELECT 1", False), ("SELECT 2, 'a' /* fake: real */", True)])])
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            compare.show(["g"], records, 5)
        self.assertEqual(output.getvalue().splitlines(), [
            "",
            "--- wrong: g seed 1 case 0, statement 2",
            "  SELECT 1",
            "> SELECT 2, 'a' /* fake: real */",
            "  (the rows are compared in order)",
            "  sqlite: ok 1 (2, 'a')",
            "  lekha:  ok 1 (2.0, 'a')",
            "  first difference: row 1: sqlite (2, 'a'), lekha (2.0, 'a')",
        ])

    def test_check(self):
        with tempfile.TemporaryDirectory() as folder:
            baseline = os.path.join(folder, "baseline.txt")
            script = os.path.join(HERE, "compare.py")
            command = f"{sys.executable} {script} --lekha {FAKE} --group expr --group order --seed 1 --cases 3 | {BASELINE_SED} > {baseline}"
            subprocess.run(["sh", "-c", command], check=True)
            with open(baseline, encoding="utf-8") as file:
                text = file.read()
            self.assertRegex(text, r"^expr \d+ 0\norder \d+ 0\n$")
            args = ["--group", "expr", "--group", "order", "--seed", "1", "--cases", "3", "--check", baseline]
            self.assertEqual(run_main(*args), (0, unittest.mock.ANY))

            agree = int(text.split()[1])
            with open(baseline, "w", encoding="utf-8") as file:
                file.write(text.replace(f"expr {agree} 0", f"expr {agree + 1} 1"))
            code, output = run_main(*args)
            self.assertEqual(code, 1)
            self.assertIn(f"compare: expr agree is {agree}, but the baseline has {agree + 1}. Write {agree}.", output)
            self.assertIn("compare: expr wrong is 0, but the baseline has 1. Write 0.", output)

            with open(baseline, "w", encoding="utf-8") as file:
                file.write(text.split("\n")[0] + "\n")
            code, output = run_main(*args)
            self.assertEqual(code, 1)
            self.assertIn("compare: this run has the group order, but the baseline does not. Write the line: order ", output)

            with open(baseline, "w", encoding="utf-8") as file:
                file.write(text + "select 1 0\n")
            code, output = run_main(*args)
            self.assertEqual(code, 1)
            self.assertIn("compare: the baseline has the group select, but this run does not", output)

    def test_show_names_the_first_row_that_differs(self):
        # The answers differ only after row 10, the cut of an answer.
        sql = "WITH RECURSIVE r(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM r WHERE n < 12) SELECT n FROM r /* fake: drop */"
        records = compare.compare(FAKE, [("g", "g seed 1 case 0", [(sql, False)])])
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            compare.show(["g"], records, 5)
        self.assertIn("  first difference: row 12 of the sorted rows: sqlite (12), lekha no row", output.getvalue().splitlines())

    def test_check_fails_on_a_crash(self):
        with tempfile.TemporaryDirectory() as folder:
            silent = script_lekha(folder, "")
            baseline = os.path.join(folder, "baseline.txt")
            with open(baseline, "w", encoding="utf-8") as file:
                file.write("select 0 0\n")
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                code = compare.main(["--lekha", silent, "--group", "select", "--seed", "1", "--cases", "2", "--check", baseline])
            self.assertEqual(code, 1)
            # The first statement of each case is a crash, and the rest of the case is skipped.
            self.assertIn("compare: select agree 0 wrong 0 lekha-error 0 crash 2 of 20", output.getvalue())
            self.assertIn("compare: select has 2 crash statements. A crash is never allowed.", output.getvalue())

    def test_ci_pins_the_sqlite_image_by_its_digest(self):
        with open(os.path.join(HERE, "..", "..", ".github", "workflows", "ci.yml"), encoding="utf-8") as file:
            runs = [line for line in file if "docker run" in line and "python:" in line]
        self.assertEqual(len(runs), 2)
        for line in runs:
            self.assertIn("python:3.13-slim@sha256:", line)

    def test_the_docs_have_the_baseline_command(self):
        with open(os.path.join(HERE, "..", "..", "docs", "compare.md"), encoding="utf-8") as file:
            self.assertIn(BASELINE_SED, file.read())


class GeneratorTest(unittest.TestCase):
    def test_the_same_text_each_time(self):
        code = "import gen\nfor g in gen.GROUPS:\n    for n in range(20):\n        print(gen.case(g, 7, n))\n"
        texts = []
        for hash_seed in ("1", "2"):
            env = dict(os.environ, PYTHONHASHSEED=hash_seed, PYTHONDONTWRITEBYTECODE="1")
            done = subprocess.run([sys.executable, "-c", code], cwd=HERE, env=env, capture_output=True, text=True, check=True)
            texts.append(done.stdout)
        here = "".join(f"{gen.case(g, 7, n)}\n" for g in gen.GROUPS for n in range(20))
        self.assertEqual(texts, [here, here])

    def test_the_gate_set(self):
        for group in gen.GROUPS:
            statements = []
            for seed in compare.SEEDS:
                for number in range(compare.SEED_STATEMENTS // gen.CASE_SIZES[group]):
                    statements += gen.case(group, seed, number)
            self.assertEqual(len(statements), 2000, group)
            for sql, ordered in statements:
                self.assertTrue(sql.strip() and "\n" not in sql, sql)
                if ordered:
                    self.assertIn(" ORDER BY ", sql)
                # No function whose result changes from run to run, and no date function with now.
                self.assertIsNone(re.search(r"(?i)random|changes|last_insert_rowid|\bnow\b", sql), sql)

    def test_no_query_has_two_right_answers(self):
        # With the rows of each scan in reverse order, SQLite still gives the same answers to the gate set.
        # So the generator marks no query as unordered when its order counts, and no LIMIT keeps rows by chance.
        with unittest.mock.patch.dict(os.environ, {"FAKE_LEKHA_REVERSE": "1"}):
            code, output = run_main("--show", "3")
        self.assertEqual(code, 0)
        self.assertRegex(output, r"compare total: agree \d+ wrong 0 lekha-error \d+ crash 0 ", output)

    def test_sums_have_one_right_answer(self):
        # sum, total and avg add values in the order of the rows. Their argument is a column, or a column with
        # +, - or * and a column or a small table literal, so no order of the rows makes it overflow.
        allowed = set(gen.TABLE_INTEGERS + gen.TABLE_REALS + ["+", "-", "*", "DISTINCT"])
        for seed in range(1, 21):
            for number in range(50):
                for sql, _ in gen.case("aggregate", seed, number):
                    for argument in re.findall(r"\b(?:sum|total|avg)\((.*?)\)", sql):
                        for word in argument.split():
                            self.assertTrue(word in allowed or re.fullmatch(r"(t\d|x\d)\.[a-d]", word), sql)

    def test_each_group_runs_on_sqlite(self):
        for group in gen.GROUPS:
            answers = []
            for number in range(1000 // gen.CASE_SIZES[group]):
                answers += compare.run_sqlite(gen.case(group, 1, number))
            ran = [kind for kind, _ in answers if kind == "ok"]
            with self.subTest(group=group):
                self.assertEqual(len(answers), 1000)
                self.assertGreaterEqual(len(ran), 800)


# A write to t1 of the group write.
WRITE_TO_T1 = re.compile(r"^(?:INSERT(?: OR [A-Z]+)? INTO|REPLACE INTO|UPDATE(?: OR [A-Z]+)?|DELETE FROM) t1\b")
# A column of a CREATE TABLE of the group write: the sections "CREATE TABLE" and "DEFAULT" of README.md.
WRITE_COLUMN = r"(?:id INTEGER PRIMARY KEY|[a-c] INTEGER(?: DEFAULT (?:-?[0-9]+|NULL))?)"


def write_cases():
    """The cases of the group write in the gate set."""
    for seed in compare.SEEDS:
        for number in range(compare.SEED_STATEMENTS // gen.CASE_SIZES["write"]):
            yield [sql for sql, _ in gen.case("write", seed, number)]


class OtherGroupsTest(unittest.TestCase):
    def test_the_other_groups_make_the_cases_of_main(self):
        # gen_main.py is gen.py of main before #254. Seeds 1 to 8 are the gate set and the long run of docs/compare.md.
        self.assertEqual(gen.GROUPS, gen_main.GROUPS)
        self.assertEqual(gen.CASE_SIZES, gen_main.CASE_SIZES)
        for group in gen.GROUPS:
            if group == "write":
                continue
            with self.subTest(group=group):
                for seed in range(1, 9):
                    for number in range(compare.SEED_STATEMENTS // gen.CASE_SIZES[group]):
                        self.assertEqual(gen.case(group, seed, number), gen_main.case(group, seed, number), (seed, number))


class WriteTest(unittest.TestCase):
    def test_the_write_tables_have_only_what_lekha_supports(self):
        for case in write_cases():
            self.assertRegex(case[0], rf"^CREATE TABLE t1 \({WRITE_COLUMN}(?:, {WRITE_COLUMN})*\)$")
            key = case[0].startswith("CREATE TABLE t1 (id INTEGER PRIMARY KEY, ")
            unique = ["id"]
            for sql in case[1:]:
                if sql.startswith("CREATE TABLE"):
                    self.assertEqual(sql, "CREATE TABLE t2 (id INTEGER PRIMARY KEY, a INTEGER, b INTEGER)")
                elif sql.startswith("CREATE"):
                    self.assertRegex(sql, r"^CREATE UNIQUE INDEX u1 ON t1 \((?:b|c|b, c)\)$")
                    unique += re.findall(r"[bc]", sql.split("(")[1])
                # An UPDATE sets no key and no column of the unique index. Each operand of an operator has parentheses,
                # so `SET <column> = ` and `, <column> = ` are only the assignments.
                if sql.startswith("UPDATE"):
                    targets = re.findall(r"(?:SET |, )([a-z]+) = ", sql)
                    self.assertTrue(targets, sql)
                    self.assertFalse(set(targets) & set(unique), sql)
                # No text, no real, no upsert and no RETURNING.
                self.assertIsNone(re.search(r"'|[0-9]\.[0-9]|ON CONFLICT|RETURNING|CHECK", sql), sql)
                # lekha needs the INTEGER PRIMARY KEY in the column list of an INSERT, and has no new key for NULL.
                insert = re.match(r"^(?:INSERT(?: OR [A-Z]+)?|REPLACE) INTO t1 (.*)$", sql)
                if key and insert:
                    self.assertRegex(insert[1], r"^(?:VALUES|\((?:[a-c], )*id[,)])", sql)

    def test_a_select_of_the_whole_table_follows_each_write(self):
        for case in write_cases():
            self.assertEqual(len(case), 10)
            for index, sql in enumerate(case):
                if WRITE_TO_T1.match(sql) or (sql == "ROLLBACK" and index < len(case) - 1):
                    self.assertEqual(case[index + 1], "SELECT * FROM t1", case)

    def test_the_write_cases_have_each_statement(self):
        text = "\n".join(sql for case in write_cases() for sql in case)
        wanted = [r"^UPDATE t1 SET ", r"^UPDATE OR (?:ROLLBACK|ABORT|IGNORE|REPLACE) t1 SET ", r"^UPDATE t1 SET .* FROM t2 WHERE ",
                  r"^DELETE FROM t1$", r"^DELETE FROM t1 WHERE ", r"^REPLACE INTO t1 ", r"^INSERT INTO t1 DEFAULT VALUES$",
                  r"^INSERT INTO t1 .* SELECT .* FROM t2.* ORDER BY t2\.id$", r"^BEGIN$", r"^COMMIT$", r"^ROLLBACK$",
                  r"^CREATE UNIQUE INDEX ", r"^CREATE TABLE t1 \(id INTEGER PRIMARY KEY, ", r" INTEGER DEFAULT "]
        wanted += [rf"^INSERT OR {word} INTO t1 " for word in gen.CONFLICTS]
        for pattern in wanted:
            self.assertRegex(text, re.compile(pattern, re.MULTILINE))
        # An UPDATE sets no unique column and has no OR FAIL: the order of its rows would decide the result.
        self.assertNotRegex(text, re.compile(r"^UPDATE OR FAIL", re.MULTILINE))


if __name__ == "__main__":
    unittest.main()
