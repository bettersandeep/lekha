"""Tests for ci/guard.py, check 4 of ci/guard.sh, and the checks of the runner that use it (ticket #217).

They are in yantra/ so that `yt check`, the runner and CI run them with the tests of the runner.
The tests of guard.sh need git, sha256sum and cmp: they are skipped, with a line `skipped: <test>: <reason>`,
where one of them is missing, for example in the Python container of the build checks. CI runs them.

Run: python3 -m unittest discover -s yantra -p 'test_*.py'
"""
import contextlib
import importlib.util
import io
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import runner  # noqa: E402
import test_runner  # noqa: E402  (only its helpers: a module object is not a test case)

spec = importlib.util.spec_from_file_location("guard_under_test", os.path.join(ROOT, "ci", "guard.py"))
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)

TOOLS = ("git", "sha256sum", "cmp", "python3")
MISSING = [tool for tool in TOOLS if shutil.which(tool) is None]
NO_TOOLS = "this test needs %s, and %s is not here. The Python container of the build checks has no git. CI runs this test." % (
    ", ".join(TOOLS),
    ", ".join(MISSING) or "each one",
)


def needs_tools(test):
    if not MISSING:
        return test

    def skipped(self):
        print("\nskipped: %s: %s" % (self.id(), NO_TOOLS), file=sys.stderr)
        self.skipTest(NO_TOOLS)

    skipped.__name__ = test.__name__
    return skipped


def reader(base, head):
    """read(side, path) for guard.changed_tests, from two dicts path -> text."""
    return lambda side, path: (base if side == "base" else head).get(path)


# ---- The counts. ----

SLT = guard.COUNT_FILES[1][1]
COMPARE = guard.COUNT_FILES[2][1]


class CountTest(unittest.TestCase):
    def test_a_lower_count_of_passed_records_fails_with_the_file_the_line_and_both_numbers(self):
        problems = guard.check_counts("tests/slt/fullsuite.txt", SLT, "a.test 5\nb.test 2\n", "a.test 5\nb.test 1\n")
        wanted = "guard: tests/slt/fullsuite.txt, line 2 `b.test`: passed is 1 in the head and 2 on the base branch. It must not be lower."
        self.assertEqual(problems, [wanted])

    def test_a_higher_wrong_count_fails(self):
        problems = guard.check_counts("tests/compare/baseline.txt", COMPARE, "expr 285 0\nselect 448 0\n", "expr 290 0\nselect 448 1\n")
        wanted = "guard: tests/compare/baseline.txt, line 2 `select`: wrong is 1 in the head and 0 on the base branch. It must not be higher."
        self.assertEqual(problems, [wanted])

    def test_a_lower_agree_count_fails(self):
        problems = guard.check_counts("tests/compare/baseline.txt", COMPARE, "expr 285 0\n", "expr 284 0\n")
        self.assertEqual(len(problems), 1)
        self.assertIn("agree is 284 in the head and 285 on the base branch", problems[0])

    def test_a_line_or_a_file_of_the_base_that_is_missing_in_the_head_fails(self):
        problems = guard.check_counts("tests/slt/baseline.txt", SLT, "a.test 5\nb.test 2\n", "a.test 5\n")
        self.assertEqual(problems, ["guard: tests/slt/baseline.txt: the line `b.test` (line 2 of the base branch) is missing in the head"])
        problems = guard.check_counts("tests/compare/baseline.txt", COMPARE, "expr 285 0\n", None)
        self.assertEqual(problems, ["guard: tests/compare/baseline.txt is on the base branch and missing in the head"])

    def test_a_line_that_cannot_be_read_fails(self):
        for head in ("a.test five\n", "a.test 5 6\n", "a.test 5\na.test 6\n", "a.test -1\n"):
            problems = guard.check_counts("tests/slt/baseline.txt", SLT, "a.test 5\n", head)
            self.assertEqual(len(problems), 1, head)
            self.assertTrue(problems[0].startswith("guard: the head: tests/slt/baseline.txt, line "), problems[0])

    def test_equal_or_better_counts_and_new_lines_pass(self):
        self.assertEqual(guard.check_counts("tests/slt/fullsuite.txt", SLT, "a.test 5\n", "a.test 5\nnew.test 0\n"), [])
        self.assertEqual(guard.check_counts("tests/slt/fullsuite.txt", SLT, "a.test 5\n", "a.test 9\n"), [])
        self.assertEqual(guard.check_counts("tests/compare/baseline.txt", COMPARE, "expr 285 2\n", "expr 300 1\n"), [])
        self.assertEqual(guard.check_counts("tests/compare/baseline.txt", COMPARE, None, "expr 1 0\n"), [])  # no base: nothing to compare

    def test_the_files_of_the_repo_can_be_read(self):
        for path, columns in guard.COUNT_FILES:
            with open(os.path.join(ROOT, path), encoding="utf-8") as f:
                text = f.read()
            self.assertTrue(guard.parse_counts(path, text, columns), path)
            self.assertEqual(guard.check_counts(path, columns, text, text), [], path)


# ---- The ticket and the body of the pull request. ----


class TicketLineTest(unittest.TestCase):
    def test_the_form_of_the_line(self):
        self.assertEqual(guard.may_change("Tests that may change: `a`, `T.test_b`, `yantra/test_runner.py`.\n"), (["a", "T.test_b", "yantra/test_runner.py"], []))
        self.assertEqual(guard.may_change("Scope: `src/`.\n"), ([], []))  # the line is optional
        self.assertEqual(guard.may_change(None), ([], []))
        for bad in ("Tests that may change: a, b", "Tests that may change:", "Tests that may change: `a` and `b`", "Tests that may change: `a b`"):
            names, errors = guard.may_change(bad + "\n")
            self.assertEqual((names, len(errors)), ([], 1), bad)
        names, errors = guard.may_change("Tests that may change: `a`\nTests that may change: `b`\n")
        self.assertEqual((names, len(errors)), ([], 1))
        # In a code block the line does not count.
        self.assertEqual(guard.may_change("```\nTests that may change: `a`\n```\n"), ([], []))

    def test_closes(self):
        self.assertEqual(guard.closes("Closes #217\n\nTicket: u"), [217])
        self.assertEqual(guard.closes("closes #3. Also Closes #4"), [3, 4])
        self.assertEqual(guard.closes("Text `Closes #9` and encloses #8"), [])
        # A report in a fence of four backticks has fences of three inside. Its `Closes #9` is still in the block.
        body = "Closes #1\n\n````text\nreport\n```\ncode\n```\nCloses #9\n````\n"
        self.assertEqual(guard.closes(body), [1])


# ---- Test code. ----

PY = """import unittest

LIMIT = 3


def helper(x):
    return x + 1


class ParseTest(unittest.TestCase):
    \"\"\"The parser.\"\"\"

    def test_one(self):
        self.assertEqual(helper(1), 2)
        self.assertEqual(helper(2), 3)

    def test_two(self):
        self.assertTrue(LIMIT)
"""

RS = """use super::*;

fn helper() -> u8 {
    1
}

#[test]
fn adds() {
    assert_eq!(helper(), 1);
}

/// Braces in text, comments and literals do not count.
#[test]
fn braces_in_text() {
    let s = "}{";
    let r = r#"a "}" b"#;
    let c = '{';
    let b = b'}';
    let e = '\\'';
    /* a /* nested */ } comment */
    assert_eq!(s.len(), 2);
}
"""

SRC = """pub fn run() -> u8 {
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Row<'a>(&'a str);

    impl<'a> Row<'a> {
        fn get(&self) -> &'a str {
            self.0
        }
    }

    #[test]
    fn runs() {
        assert_eq!(run(), 2);
    }
}
"""


def py(base, head, path="yantra/test_x.py"):
    return guard.changed_tests(path, reader({path: base}, {path: head} if head is not None else {}))


class PythonTestCodeTest(unittest.TestCase):
    def test_a_changed_test_is_named_and_a_named_one_passes(self):
        head = PY.replace("        self.assertEqual(helper(2), 3)\n", "")  # an assertion is removed, as in #197
        changes = py(PY, head)
        self.assertEqual(changes, [("yantra/test_x.py", "ParseTest.test_one", "changed")])
        self.assertEqual(guard.unnamed(changes, []), changes)
        self.assertEqual(guard.unnamed(changes, ["ParseTest.test_one"]), [])
        self.assertEqual(guard.unnamed(changes, ["test_one"]), [])  # the last part of the name
        self.assertEqual(guard.unnamed(changes, ["test_two"]), changes)

    def test_a_changed_helper_is_a_change(self):
        self.assertEqual(py(PY, PY.replace("x + 1", "x + 2")), [("yantra/test_x.py", "helper", "changed")])

    def test_a_removed_test_is_a_change(self):
        head = PY.replace("    def test_two(self):\n        self.assertTrue(LIMIT)\n", "")
        self.assertEqual(py(PY, head), [("yantra/test_x.py", "ParseTest.test_two", "gone")])

    def test_a_new_skip_decorator_changes_the_test(self):
        head = PY.replace("    def test_two", "    @unittest.skip('later')\n    def test_two")
        self.assertEqual(py(PY, head), [("yantra/test_x.py", "ParseTest.test_two", "changed")])

    def test_a_line_outside_a_function_is_named_by_the_path(self):
        changes = py(PY, PY.replace("LIMIT = 3", "LIMIT = 0"))
        self.assertEqual(changes, [("yantra/test_x.py", None, "outside")])
        self.assertEqual(guard.unnamed(changes, ["LIMIT"]), changes)
        self.assertEqual(guard.unnamed(changes, ["yantra/test_x.py"]), [])
        # A decorator on an existing class is such a line too.
        self.assertEqual(py(PY, PY.replace("class ParseTest", "@unittest.skip('x')\nclass ParseTest")), [("yantra/test_x.py", None, "outside")])

    def test_a_later_function_with_the_same_name_replaces_the_test(self):
        """Review finding 2: the test keeps its text, and a new `def` of the same name below it replaces it."""
        head = PY + "\n    def test_one(self):\n        pass\n"
        changes = py(PY, head)
        self.assertEqual(changes, [("yantra/test_x.py", "ParseTest.test_one", "shadowed")])
        self.assertEqual(guard.unnamed(changes, ["test_one"]), [])
        self.assertIn("replaces it at run time", guard.listing(changes))
        # The same for a helper of the module.
        self.assertEqual(py(PY, PY + "\n\ndef helper(x):\n    return 0\n"), [("yantra/test_x.py", "helper", "shadowed")])
        # A new `def` above it: the first one has the new text, so the test is changed, and named once.
        above = PY.replace("    def test_one(self):", "    def test_one(self):\n        pass\n\n    def test_one(self):", 1)
        self.assertEqual(py(PY, above), [("yantra/test_x.py", "ParseTest.test_one", "changed")])
        # A base that has the name two times already, unchanged in the head: no change.
        twice = PY + "\n    def test_one(self):\n        pass\n"
        self.assertEqual(py(twice, twice), [])

    def test_new_tests_and_blank_lines_need_no_name(self):
        new_test = PY + "\n    def test_three(self):\n        pass\n"
        new_class = PY + "\n\nclass NewTest(unittest.TestCase):\n    LEVEL = 2\n\n    def test_new(self):\n        pass\n"
        for head in (new_test, new_class, PY.replace("\n\n\n", "\n\n\n\n"), PY):
            self.assertEqual(py(PY, head), [], head)

    def test_a_removed_file_names_each_function_and_the_path(self):
        changes = py(PY, None)
        self.assertEqual([name for _, name, _ in changes], ["ParseTest.test_one", "ParseTest.test_two", "helper", None])
        self.assertEqual({what for _, _, what in changes}, {"gone", "outside"})

    def test_a_new_file_and_a_file_that_is_no_test_code_need_no_name(self):
        self.assertEqual(guard.changed_tests("yantra/test_new.py", reader({}, {"yantra/test_new.py": PY})), [])
        self.assertEqual(guard.changed_tests("yantra/runner.py", reader({"yantra/runner.py": "a = 1\n"}, {"yantra/runner.py": "a = 2\n"})), [])

    def test_python_that_cannot_be_read_is_an_error(self):
        with self.assertRaises(ValueError) as stop:
            py(PY, "def broken(:\n")
        self.assertIn("yantra/test_x.py: the file is not Python", str(stop.exception))


def rs(base, head, path="src/select/x/tests.rs", more=None):
    files = dict(more or {})
    return guard.changed_tests(path, reader(dict(files, **{path: base}), dict(files, **{path: head}) if head is not None else files))


class RustTestCodeTest(unittest.TestCase):
    def test_the_items_of_a_test_file(self):
        units = guard.rust_units(RS)
        self.assertEqual([(names, first, last) for names, first, last in units["functions"]], [(("helper",), 3, 5), (("adds",), 7, 10), (("braces_in_text",), 13, 22)])
        functions, outside, _ = guard.test_code("rust", True, RS)
        self.assertTrue(functions["braces_in_text"].startswith("/// Braces in text"))  # the doc comment belongs to it
        self.assertEqual(outside, [("", "use super::*;")])

    def test_a_changed_test_an_ignore_a_helper_and_a_removed_test_are_changes(self):
        path = "src/select/x/tests.rs"
        self.assertEqual(rs(RS, RS.replace("helper(), 1", "helper(), helper()")), [(path, "adds", "changed")])
        self.assertEqual(rs(RS, RS.replace("#[test]\nfn adds", "#[test]\n#[ignore]\nfn adds")), [(path, "adds", "changed")])
        self.assertEqual(rs(RS, RS.replace("    1\n}", "    2\n}")), [(path, "helper", "changed")])
        head = RS[: RS.index("/// Braces")]
        self.assertEqual(rs(RS, head), [(path, "braces_in_text", "gone")])

    def test_a_new_test_needs_no_name(self):
        self.assertEqual(rs(RS, RS + "\n#[test]\nfn new_one() {\n    assert!(true);\n}\n"), [])

    def test_each_file_under_a_tests_folder_is_test_code(self):
        self.assertEqual(rs(RS, RS.replace("helper(), 1", "2, 2"), path="server/tests/http.rs"), [("server/tests/http.rs", "adds", "changed")])

    def test_only_the_cfg_test_module_of_a_source_file_is_test_code(self):
        path = "src/a.rs"
        self.assertEqual(rs(SRC, SRC.replace("    2\n}", "    3\n}", 1), path=path), [])  # the engine is not test code
        self.assertEqual(rs(SRC, SRC.replace("assert_eq!(run(), 2)", "assert!(true)"), path=path), [(path, "tests::runs", "changed")])
        self.assertEqual(rs(SRC, SRC.replace("self.0", "\"\""), path=path), [(path, "tests::Row::get", "changed")])
        self.assertEqual(rs(SRC, SRC.replace("use super::*;", "use super::run;"), path=path), [(path, None, "outside")])
        # A new #[cfg(test)] module in a source file is new code.
        plain = SRC[: SRC.index("#[cfg(test)]")]
        self.assertEqual(rs(plain, SRC, path=path), [])
        self.assertEqual([name for _, name, _ in rs(SRC, plain, path=path)], ["tests::Row::get", "tests::runs", None])

    def test_a_file_that_its_parent_declares_with_cfg_test_is_test_code(self):
        child = "src/sel/insert_tests.rs"
        body = "use super::*;\n\n#[test]\nfn inserts() {\n    assert!(true);\n}\n"
        head = body.replace("assert!(true)", "assert!(false)")
        parent = {"src/sel.rs": "mod plain;\n#[cfg(test)]\nmod insert_tests;\n"}
        self.assertEqual(rs(body, head, path=child, more=parent), [(child, "inserts", "changed")])
        self.assertEqual(rs(body, head, path=child, more={"src/sel.rs": "mod insert_tests;\n"}), [])  # no cfg(test): not test code
        self.assertEqual(guard.parent_files("src/sel/insert_tests.rs"), ("insert_tests", ["src/sel.rs", "src/sel/mod.rs", "src/sel/lib.rs", "src/sel/main.rs"]))
        self.assertEqual(guard.parent_files("src/lib.rs"), None)

    def test_a_removed_or_changed_cfg_test_mod_declaration_is_a_change(self):
        """Without the declaration the tests of its file stop running, and that file itself shows no change."""
        path = "src/sel.rs"
        parent = "pub fn run() {}\n\nmod plain;\n#[cfg(test)]\nmod insert_tests;\n"
        expected = [(path, None, "module")]
        heads = (
            parent.replace("#[cfg(test)]\nmod insert_tests;\n", ""),  # removed
            parent.replace("#[cfg(test)]", "#[cfg(any())]"),  # never compiled
            parent.replace("#[cfg(test)]\n", '#[cfg(test)]\n#[path = "empty.rs"]\n'),  # another file
        )
        for head in heads:
            self.assertEqual(rs(parent, head, path=path), expected, head)
        self.assertEqual(rs(parent, None, path=path), expected)  # the parent file is gone
        self.assertEqual(guard.unnamed(expected, [path]), [])  # the path of the file names it
        self.assertEqual(guard.unnamed(expected, ["insert_tests"]), expected)
        self.assertIn("`src/sel.rs`: a `#[cfg(test)] mod <name>;` of the base is gone", guard.listing(expected))
        # The real case: a declaration of src/select/tables.rs.
        tables = os.path.join(ROOT, "src", "select", "tables.rs")
        with open(tables, encoding="utf-8") as f:
            text = f.read()
        found = [(begin, last) for names, begin, last in guard.rust_units(text)["test_mod_lines"] if names == ("insert_tests",)]
        self.assertEqual(len(found), 1)
        begin, last = found[0]
        lines = text.split("\n")
        head = "\n".join(lines[: begin - 1] + lines[last:])
        self.assertEqual(rs(text, head, path="src/select/tables.rs"), [("src/select/tables.rs", None, "module")])

    def test_a_new_cfg_test_mod_declaration_and_other_lines_need_no_name(self):
        path = "src/sel.rs"
        parent = "pub fn run() {}\n\nmod plain;\n#[cfg(test)]\nmod insert_tests;\n"
        heads = (
            parent + "#[cfg(test)]\nmod more_tests;\n",  # new code
            parent.replace("pub fn run() {}", "pub fn run() {\n}"),  # the engine
            parent.replace("mod plain;\n", ""),  # a module that is not test code
            parent.replace("\n\n", "\n\n\n"),  # a blank line
        )
        for head in heads:
            self.assertEqual(rs(parent, head, path=path), [], head)

    def test_braces_that_do_not_match_are_an_error(self):
        with self.assertRaises(ValueError):
            rs(RS, RS + "\nfn open() {\n")

    def test_each_rust_and_python_test_file_of_the_repo_can_be_read(self):
        """A file that the guard cannot read stops each pull request that changes it. So each file of today is read."""
        count = 0
        for top, folders, names in os.walk(ROOT):
            folders[:] = [name for name in folders if name not in (".git", "target", ".yt", "node_modules")]
            for name in names:
                path = os.path.join(top, name)
                if name.endswith(".rs") or (name.startswith("test_") and name.endswith(".py")):
                    with open(path, encoding="utf-8") as f:
                        text = f.read()
                    kind = guard.language(os.path.relpath(path, ROOT).replace(os.sep, "/"))
                    guard.test_code(kind, True, text)
                    count += 1
        self.assertGreater(count, 20)
        with open(os.path.join(ROOT, "src", "select", "tables.rs"), encoding="utf-8") as f:
            self.assertEqual(guard.rust_units(f.read())["test_mods"], {"insert_tests", "tests", "typed_tests"})


class PullRequestTest(unittest.TestCase):
    CHANGES = [("yantra/test_x.py", "ParseTest.test_one", "changed")]

    def check(self, body, ticket):
        asked = []

        def read_ticket(number):
            asked.append(number)
            if isinstance(ticket, Exception):
                raise ticket
            return ticket

        return guard.check_tests(self.CHANGES, body, read_ticket), asked

    def test_a_named_change_passes(self):
        self.assertEqual(self.check("Closes #5", "Scope: `yantra/`\nTests that may change: `test_one`\n"), ([], [5]))

    def test_a_change_that_the_ticket_does_not_name_fails(self):
        problems, asked = self.check("Closes #5", "Scope: `yantra/`\n")
        self.assertEqual(len(problems), 1)
        self.assertIn("ticket #5 does not name on its line `Tests that may change:`", problems[0])
        self.assertIn("- `ParseTest.test_one` in yantra/test_x.py: its text changed", problems[0])

    def test_a_pull_request_with_no_ticket_fails(self):
        for body in ("", "Fixes #5", "```\nCloses #5\n```\n"):
            problems, asked = self.check(body, "Tests that may change: `test_one`\n")
            self.assertEqual((len(problems), asked), (1, []), body)
            self.assertIn("its body has no `Closes #<n>`", problems[0])
        problems, asked = self.check("Closes #5\nCloses #6", "")
        self.assertIn("closes more than one ticket: #5, #6", problems[0])

    def test_a_ticket_that_cannot_be_read_or_has_a_bad_line_fails(self):
        problems, _ = self.check("Closes #5", RuntimeError("gh api could not read ticket #5"))
        self.assertEqual(problems, ["guard: gh api could not read ticket #5"])
        problems, _ = self.check("Closes #5", "Tests that may change: test_one\n")
        self.assertTrue(problems[0].startswith("guard: ticket #5: the line `Tests that may change:` is not"))

    def test_no_change_of_test_code_reads_no_ticket(self):
        self.assertEqual(guard.check_tests([], "", lambda number: self.fail("read")), [])

    def test_the_guard_step_of_ci_yml_gets_no_token(self):
        """Review finding 1: ci.yml runs the guard.sh of the pull request, so that step gets no token and reads no ticket."""
        with open(os.path.join(ROOT, ".github", "workflows", "ci.yml"), encoding="utf-8") as f:
            ci = f.read()
        for word in ("github.token", "secrets.", "GH_TOKEN", "issues:"):
            self.assertNotIn(word, ci)
        self.assertIn('GUARD_SKIP_TICKET: "1"', ci)
        # The guard that counts reads the ticket: guard.yml and the runner never skip it.
        with open(os.path.join(ROOT, ".github", "workflows", "guard.yml"), encoding="utf-8") as f:
            self.assertNotIn(guard.SKIP_TICKET, f.read())
        self.assertNotIn(guard.SKIP_TICKET, runner.GUARD_SCRIPT)
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            self.assertEqual(guard.check_tests(self.CHANGES, "Closes #5", None), [])
        self.assertIn("- `ParseTest.test_one` in yantra/test_x.py: its text changed", printed.getvalue())


class TicketAuthorTest(unittest.TestCase):
    """Review finding 3: only a ticket of a person with access to the repo can name tests that may change."""

    def read(self, association):
        issue = {"number": 5, "body": "Tests that may change: `test_one`\n", "user": {"login": "someone"}}
        if association is not None:
            issue["author_association"] = association
        done = subprocess.CompletedProcess([], 0, json.dumps(issue).encode(), b"")
        env = {"GITHUB_REPOSITORY": "owner/repo"}
        with mock.patch.dict(os.environ, env), mock.patch.object(guard.subprocess, "run", return_value=done) as run:
            os.environ.pop("GUARD_TICKET_FILE", None)
            body = guard.ticket_body(5)
        self.assertEqual(run.call_args[0][0], ["gh", "api", "repos/owner/repo/issues/5"])
        return body

    def test_a_ticket_of_a_stranger_does_not_count(self):
        for association in ("NONE", "CONTRIBUTOR", "FIRST_TIME_CONTRIBUTOR", None):
            with self.assertRaises(RuntimeError) as stop:
                self.read(association)
            self.assertIn("ticket #5 is by someone (author_association %s)" % association, str(stop.exception))
        # check_tests turns it into a problem of the guard.
        problems = guard.check_tests(PullRequestTest.CHANGES, "Closes #5", lambda number: self.read("NONE"))
        self.assertEqual(len(problems), 1)
        self.assertIn("Only a ticket of the owner, a member or a collaborator", problems[0])

    def test_a_ticket_of_the_owner_a_member_or_a_collaborator_counts(self):
        for association in ("OWNER", "MEMBER", "COLLABORATOR"):
            self.assertEqual(self.read(association), "Tests that may change: `test_one`\n")


# ---- ci/guard.sh in a pull request, with real git. ----


class GuardScriptTest(unittest.TestCase):
    ENV = {"GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null"}

    def git(self, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.com"] + list(args), cwd=self.repo, check=True, capture_output=True, env=dict(os.environ, **self.ENV))

    def write(self, files):
        for path, text in files.items():
            target = os.path.join(self.repo, path)
            if text is None:
                os.remove(target)
                continue
            os.makedirs(os.path.dirname(target), exist_ok=True)
            with open(target, "w", encoding="utf-8") as f:
                f.write(text)

    def guard(self, base, head, body="Closes #5", ticket="Scope: `yantra/`\n", later=None):
        """A repo with origin/main = base and a branch with head on it. Run ci/guard.sh as a pull request runs it.

        base, head: path -> text, or None to remove the file. later: files of a commit on main after the branch, which
        origin/main then points to. Return (exit code, stdout + stderr).
        """
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = os.path.join(tmp.name, "repo")
        os.makedirs(self.repo)
        with open(os.path.join(ROOT, "ci", "guard.sh"), encoding="utf-8") as f:
            script = f.read()
        with open(os.path.join(ROOT, "ci", "guard.py"), encoding="utf-8") as f:
            module = f.read()
        test = "statement ok\nSELECT 1\n"
        digest = __import__("hashlib").sha256(test.encode()).hexdigest()
        start = {
            "ci/guard.sh": script,
            "ci/guard.py": module,
            "tests/slt/a.test": test,
            "tests/slt/SHA256SUMS": "%s  a.test\n" % digest,
            "Cargo.lock": '[[package]]\nname = "lekha"\n',
            "tests/slt/fullsuite.txt": "a.test 5\nb.test 2\n",
        }
        start.update(base)
        self.git("init", "-q", "-b", "main")
        self.write({path: text for path, text in start.items() if text is not None})
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "base")
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        self.git("checkout", "-q", "-b", "work")
        self.write(head)
        self.git("add", "-A")
        self.git("commit", "-q", "--allow-empty", "-m", "head")
        if later:
            self.git("checkout", "-q", "main")
            self.write(later)
            self.git("add", "-A")
            self.git("commit", "-q", "-m", "later")
            self.git("update-ref", "refs/remotes/origin/main", "HEAD")
            self.git("checkout", "-q", "work")
        event, ticket_file = os.path.join(tmp.name, "event.json"), os.path.join(tmp.name, "ticket.json")
        with open(event, "w", encoding="utf-8") as f:
            json.dump({"pull_request": {"body": body}}, f)
        number = (guard.closes(body) or [0])[0]
        with open(ticket_file, "w", encoding="utf-8") as f:
            json.dump({"number": number, "body": ticket}, f)
        env = dict(os.environ, GITHUB_EVENT_NAME="pull_request", GITHUB_BASE_REF="main", GITHUB_EVENT_PATH=event, GUARD_TICKET_FILE=ticket_file, **self.ENV)
        env.pop(guard.SKIP_TICKET, None)
        env.update(getattr(self, "extra_env", {}))
        done =subprocess.run(["sh", "ci/guard.sh"], cwd=self.repo, capture_output=True, encoding="utf-8", env=env)
        return done.returncode, done.stdout + done.stderr

    @needs_tools
    def test_a_lower_count_fails_the_guard(self):
        code, out = self.guard({}, {"tests/slt/fullsuite.txt": "a.test 4\nb.test 2\n"})
        self.assertEqual(code, 1, out)
        self.assertIn("guard: tests/slt/fullsuite.txt, line 1 `a.test`: passed is 4 in the head and 5 on the base branch", out)
        code, out = self.guard({}, {"tests/slt/fullsuite.txt": "a.test 6\nb.test 2\n"})
        self.assertEqual((code, out.strip().splitlines()[-1]), (0, "guard: ok"), out)

    @needs_tools
    def test_the_counts_are_compared_with_the_merge_base(self):
        """Review finding 7: a count that main raised after the fork is no change of the pull request."""
        raised = {"tests/slt/fullsuite.txt": "a.test 9\nb.test 2\n"}
        code, out = self.guard({}, {"yantra/notes.txt": "x\n"}, later=raised)
        self.assertEqual((code, out.strip().splitlines()[-1]), (0, "guard: ok"), out)
        # A count that the pull request lowers below the merge base still fails.
        code, out = self.guard({}, {"tests/slt/fullsuite.txt": "a.test 4\nb.test 2\n"}, later=raised)
        self.assertEqual(code, 1, out)
        self.assertIn("guard: tests/slt/fullsuite.txt, line 1 `a.test`: passed is 4 in the head and 5 on the base branch", out)

    @needs_tools
    def test_the_fast_signal_reads_no_ticket(self):
        """Review finding 1: with GUARD_SKIP_TICKET=1 (ci.yml only) the guard lists the changes and reads no ticket."""
        base = {"yantra/test_x.py": PY}
        head = {"yantra/test_x.py": PY.replace("x + 1", "x + 2")}
        self.extra_env = {guard.SKIP_TICKET: "1", "GUARD_TICKET_FILE": "/nonexistent/ticket.json"}
        code, out = self.guard(base, head)
        self.assertEqual((code, out.strip().splitlines()[-1]), (0, "guard: ok"), out)
        self.assertIn("The guard of guard.yml checks these changes against ticket #5", out)
        # The rule "no `Closes #<n>`" still holds there.
        code, out = self.guard(base, head, body="No ticket here.")
        self.assertEqual(code, 1, out)
        self.assertIn("its body has no `Closes #<n>`", out)

    @needs_tools
    def test_a_higher_wrong_count_fails_the_guard(self):
        code, out = self.guard({"tests/compare/baseline.txt": "expr 285 0\n"}, {"tests/compare/baseline.txt": "expr 285 1\n"})
        self.assertEqual(code, 1, out)
        self.assertIn("wrong is 1 in the head and 0 on the base branch", out)

    @needs_tools
    def test_a_changed_test_must_be_named_by_the_ticket(self):
        base = {"yantra/test_x.py": PY}
        head = {"yantra/test_x.py": PY.replace("        self.assertEqual(helper(2), 3)\n", "")}
        code, out = self.guard(base, head)
        self.assertEqual(code, 1, out)
        self.assertIn("- `ParseTest.test_one` in yantra/test_x.py: its text changed", out)
        code, out = self.guard(base, head, ticket="Scope: `yantra/`\nTests that may change: `ParseTest.test_one`\n")
        self.assertEqual((code, out.strip().splitlines()[-1]), (0, "guard: ok"), out)
        code, out = self.guard(base, head, body="No ticket here.")
        self.assertEqual(code, 1, out)
        self.assertIn("its body has no `Closes #<n>`", out)

    @needs_tools
    def test_the_guard_of_the_base_branch_needs_its_guard_py(self):
        # The base has no ci/guard.py and its guard.sh is the guard that runs: fail.
        code, out = self.guard({"ci/guard.py": None}, {})
        self.assertEqual(code, 1, out)
        self.assertIn("the base branch has no ci/guard.py, and its ci/guard.sh is this script", out)
        # The base has an older guard.sh, and the pull request adds ci/guard.py and the new guard.sh.
        # The guard that runs is the one of the pull request: the fast signal of ci.yml. It skips check 4.
        with open(os.path.join(ROOT, "ci", "guard.sh"), encoding="utf-8") as f:
            script = f.read()
        with open(os.path.join(ROOT, "ci", "guard.py"), encoding="utf-8") as f:
            module = f.read()
        old = {"ci/guard.py": None, "ci/guard.sh": "#!/bin/sh\necho old\n"}
        code, out = self.guard(old, {"ci/guard.sh": script, "ci/guard.py": module})
        self.assertEqual(code, 0, out)
        self.assertIn("check 4 is skipped", out)

    @needs_tools
    def test_the_guard_runs_guard_py_of_the_base_branch(self):
        """A pull request that makes ci/guard.py pass each time is still judged by the file of the base."""
        weak = "import sys\nsys.exit(0)\n"
        code, out = self.guard({}, {"ci/guard.py": weak, "tests/slt/fullsuite.txt": "a.test 1\nb.test 2\n"})
        self.assertEqual(code, 1, out)
        self.assertIn("passed is 1 in the head and 5 on the base branch", out)


# ---- The runner. ----


class RunnerTicketTest(unittest.TestCase):
    def test_check_ticket_checks_the_form_of_the_line(self):
        good = test_runner.GOOD_BODY + "\nTests that may change: `test_good_body`, `yantra/test_runner.py`\n"
        self.assertEqual(runner.validate_ticket(test_runner.issue(body=good))[0], [])
        bad = test_runner.GOOD_BODY + "\nTests that may change: test_good_body\n"
        errors = runner.validate_ticket(test_runner.issue(body=bad))[0]
        self.assertEqual(len(errors), 1)
        self.assertIn("`Tests that may change:` is not a list of test names", errors[0])
        self.addCleanup(setattr, runner, "read_issue", runner.read_issue)
        runner.read_issue = lambda number: test_runner.issue(body=good)
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            self.assertEqual(runner.cmd_check_ticket(13), 0)
        self.assertEqual(json.loads(printed.getvalue())["tests_that_may_change"], ["test_good_body", "yantra/test_runner.py"])


def new_run(body):
    state = tempfile.TemporaryDirectory()
    runner_state = runner.STATE
    runner.STATE = state.name
    try:
        run = runner.Run(test_runner.issue(body=body))
    finally:
        runner.STATE = runner_state
    return run, state


class CommitCheckTest(unittest.TestCase):
    """Run.check_tests before each commit, with git replaced."""

    def run_for(self, body, changed, base, head):
        run, state = new_run(body)
        self.addCleanup(state.cleanup)
        files = {"origin/main": base, "tree-1": head}
        self.calls = []

        def git(*args):
            self.calls.append(args)
            if "diff" in args:
                return 0, "".join(path + "\0" for path in changed), ""
            if args[0] in ("cat-file", "show"):
                rev, path = args[-1].split(":", 1)
                text = files[rev].get(path)
                if args[0] == "cat-file":
                    return (0 if text is not None else 128), "", ""
                return 0, text, ""
            raise AssertionError(args)

        run.git = git
        return run

    def test_a_changed_test_that_the_ticket_does_not_name_stops_the_run(self):
        path = "yantra/test_x.py"
        head = PY.replace("x + 1", "x + 2")
        run = self.run_for(test_runner.GOOD_BODY, [path, "yantra/runner.py"], {path: PY}, {path: head})
        with self.assertRaises(runner.NeedsHuman) as stop:
            run.check_tests("tree-1")
        self.assertIn("does not name on its line `Tests that may change:`", str(stop.exception))
        self.assertIn("- `helper` in yantra/test_x.py: its text changed", str(stop.exception))
        # The ticket names it: no stop.
        run = self.run_for(test_runner.GOOD_BODY + "Tests that may change: `helper`\n", [path], {path: PY}, {path: head})
        run.check_tests("tree-1")

    def test_a_change_of_no_test_code_reads_no_file(self):
        run = self.run_for(test_runner.GOOD_BODY, ["src/select.rs.txt", "README.md"], {}, {})
        run.check_tests("tree-1")
        self.assertEqual([args[0] for args in self.calls], ["-c"])  # only the diff

    def test_the_commit_does_not_happen_after_a_stop(self):
        run, state = new_run(test_runner.GOOD_BODY)
        self.addCleanup(state.cleanup)
        calls = []

        def git(*args):
            calls.append(args[0])
            return 0, {"rev-parse": "old\n"}.get(args[0], ""), ""

        run.git = git

        def stop(tree):
            raise runner.NeedsHuman("stop")

        run.check_tests = stop
        with self.assertRaises(runner.NeedsHuman):
            run.commit("tree-1")
        self.assertNotIn("commit-tree", calls)

    @test_runner.needs_git
    def test_a_removed_test_stops_the_commit_with_real_git(self):
        run, state = new_run(test_runner.GOOD_BODY)
        self.addCleanup(state.cleanup)
        run.author = ["-c", "user.name=t", "-c", "user.email=t@example.com"]
        os.makedirs(os.path.join(run.clone, "yantra"))
        path = os.path.join(run.clone, "yantra", "test_x.py")
        with open(path, "w", encoding="utf-8") as f:
            f.write(PY)
        run.must_git("init", "-q", "-b", "main")
        run.must_git("add", "-A")
        run.must_git("commit", "-q", "-m", "base")
        run.must_git("update-ref", "refs/remotes/origin/main", "HEAD")
        with open(path, "w", encoding="utf-8") as f:
            f.write(PY.replace("    def test_two(self):\n        self.assertTrue(LIMIT)\n", ""))
        tree = run.snapshot()
        with self.assertRaises(runner.NeedsHuman) as stop:
            run.commit(tree)
        self.assertIn("- `ParseTest.test_two` in yantra/test_x.py: it is gone", str(stop.exception))
        self.assertEqual(run.commits, 0)
        run.issue["body"] += "Tests that may change: `ParseTest.test_two`\n"
        self.assertTrue(run.commit(tree))


FAILED_OUTPUT = """test_good_body (test_runner.TicketTest.test_good_body) ... FAIL
test_scope (test_runner.ScopeTest.test_scope) ... ok

======================================================================
FAIL: test_good_body (test_runner.TicketTest.test_good_body)
----------------------------------------------------------------------
Traceback (most recent call last):
AssertionError: 1 != 2

----------------------------------------------------------------------
Ran 2 tests in 0.010s

FAILED (failures=1)
"""


class MainTestsTest(unittest.TestCase):
    """Run.main_tests: the tests of yantra/ of origin/main on the yantra/ of the candidate. git and docker are stand-ins."""

    LISTING = "yantra/README.md\nyantra/runner.py\nyantra/test_runner.py\nyantra/testdata/a.json\n"

    def run_for(self, body, code, out, listing=LISTING):
        run, state = new_run(body)
        self.addCleanup(state.cleanup)
        self.calls = []

        def git(*args):
            if args[0] == "ls-tree":
                self.assertEqual(args[-2:], ("origin/main", "yantra/"))
                return 0, listing, ""
            if args[0] == "show":
                return 0, "main: %s\n" % args[1], ""
            raise AssertionError(args)

        def sh(cmd, cwd=None, timeout=300, env=None):
            self.calls.append((cmd, timeout))
            return code, out, "err\n"

        run.git, run.sh = git, sh
        return run

    def test_the_tests_and_testdata_of_origin_main_run_on_the_candidate(self):
        run = self.run_for(test_runner.GOOD_BODY, 0, "OK\n")
        self.assertIsNone(run.main_tests())
        folder = os.path.join(run.dir, "main-tests")
        self.assertEqual(sorted(os.listdir(folder)), ["test_runner.py", "testdata"])
        with open(os.path.join(folder, "test_runner.py"), encoding="utf-8") as f:
            self.assertEqual(f.read(), "main: origin/main:yantra/test_runner.py\n")
        box = ["docker", "run", "--rm", "--network", "none", "--pull", "never", "-v", run.clone + ":/src:ro", "-v", folder + ":/main:ro"]
        self.assertEqual(self.calls, [(box + [runner.PYTHON_IMAGE, "sh", "-c", runner.MAIN_TESTS_SCRIPT], runner.CHECK_LIMIT_S)])
        self.assertIn("cp -R /main/. yantra/", runner.MAIN_TESTS_SCRIPT)
        self.assertFalse(folder.startswith(run.clone + os.sep))  # the agent cannot write there

    def test_the_tests_of_a_package_below_yantra_come_from_origin_main_too(self):
        """Review finding 6: a test file in a folder below yantra/, its testdata/, and the __init__.py of its folders."""
        listing = self.LISTING + "yantra/pkg/__init__.py\nyantra/pkg/code.py\nyantra/pkg/sub/__init__.py\nyantra/pkg/sub/test_deep.py\nyantra/pkg/testdata/b.json\nyantra/other/__init__.py\n"
        run = self.run_for(test_runner.GOOD_BODY, 0, "OK\n", listing)
        self.assertIsNone(run.main_tests())
        folder = os.path.join(run.dir, "main-tests")
        found = sorted(os.path.relpath(os.path.join(top, name), folder) for top, _, names in os.walk(folder) for name in names)
        wanted = ["pkg/__init__.py", "pkg/sub/__init__.py", "pkg/sub/test_deep.py", "pkg/testdata/b.json", "test_runner.py", "testdata/a.json"]
        self.assertEqual(found, [path.replace("/", os.sep) for path in wanted])

    @unittest.skipIf(shutil.which("find") is None, "this test needs find")
    def test_the_script_puts_the_files_of_origin_main_in_place_of_those_of_the_candidate(self):
        """Review finding 6: the script, run by sh, removes the test files and testdata/ of the candidate at each depth."""
        self.assertTrue(runner.MAIN_TESTS_SCRIPT.startswith(runner.COPY))
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        work, main = os.path.join(tmp.name, "w"), os.path.join(tmp.name, "main")
        files = {
            os.path.join(work, "yantra", "runner.py"): "candidate",
            os.path.join(work, "yantra", "test_runner.py"): "weakened",
            os.path.join(work, "yantra", "test_new.py"): "new of the candidate",
            os.path.join(work, "yantra", "testdata", "x.json"): "candidate",
            os.path.join(work, "yantra", "pkg", "__init__.py"): "candidate",
            os.path.join(work, "yantra", "pkg", "test_deep.py"): "weakened",
            os.path.join(work, "yantra", "pkg", "testdata", "y.json"): "candidate",
            os.path.join(main, "test_runner.py"): "main",
            os.path.join(main, "pkg", "__init__.py"): "main",
            os.path.join(main, "pkg", "test_deep.py"): "main",
        }
        for path, text in files.items():
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as f:
                f.write(text)
        script = runner.MAIN_TESTS_SCRIPT[len(runner.COPY) :].replace("/main/.", main + "/.")
        script = script.replace("python3 -m unittest discover -s yantra -p 'test_*.py' -v", "true")
        subprocess.run(["sh", "-c", script], cwd=work, check=True, capture_output=True)
        found = {}
        for top, _, names in os.walk(os.path.join(work, "yantra")):
            for name in names:
                with open(os.path.join(top, name), encoding="utf-8") as f:
                    found[os.path.relpath(os.path.join(top, name), work).replace(os.sep, "/")] = f.read()
        wanted = {"yantra/runner.py": "candidate", "yantra/test_runner.py": "main", "yantra/pkg/__init__.py": "main", "yantra/pkg/test_deep.py": "main"}
        self.assertEqual(found, wanted)

    def test_a_runner_ticket_that_weakens_a_test_of_yantra_stops(self):
        run = self.run_for(test_runner.GOOD_BODY, 1, FAILED_OUTPUT)
        with self.assertRaises(runner.NeedsHuman) as stop:
            run.main_tests()
        self.assertIn("tests of origin/main fail on the yantra/ of the work", str(stop.exception))
        self.assertIn("- `TicketTest.test_good_body` in yantra/test_runner.py: it fails on the code of the candidate", str(stop.exception))

    def test_a_failing_test_that_the_ticket_names_passes(self):
        run = self.run_for(test_runner.GOOD_BODY + "Tests that may change: `TicketTest.test_good_body`\n", 1, FAILED_OUTPUT)
        self.assertIsNone(run.main_tests())

    def test_a_module_that_does_not_import_needs_its_path(self):
        out = "ERROR: test_runner (unittest.loader._FailedTest.test_runner)\nFAILED (errors=1)\n"
        self.assertEqual(runner.unittest_failures(out), [("yantra/test_runner.py", None)])
        run = self.run_for(test_runner.GOOD_BODY, 1, out)
        with self.assertRaises(runner.NeedsHuman):
            run.main_tests()
        run = self.run_for(test_runner.GOOD_BODY + "Tests that may change: `yantra/test_runner.py`\n", 1, out)
        self.assertIsNone(run.main_tests())

    def test_a_test_in_a_package_gets_its_class_and_test_name(self):
        """Review finding 4: an identifier with more than three parts names a test of a file in a package."""
        out = (
            "FAIL: test_x (pkg.test_example.Case.test_x)\n"
            "ERROR: setUpClass (pkg.test_other.Slow)\n"
            "ERROR: setUpModule (pkg.test_mod)\n"
            "ERROR: pkg.test_broken (unittest.loader._FailedTest.pkg.test_broken)\n"
            "ERROR: setUpClass (test_runner.Slow)\n"
        )
        wanted = [
            ("yantra/pkg/test_broken.py", None),
            ("yantra/pkg/test_example.py", "Case.test_x"),
            ("yantra/pkg/test_mod.py", None),
            ("yantra/pkg/test_other.py", None),
            ("yantra/test_runner.py", None),
        ]
        self.assertEqual(runner.unittest_failures(out), wanted)
        run = self.run_for(test_runner.GOOD_BODY + "Tests that may change: `Case.test_x`\n", 1, "FAIL: test_x (pkg.test_example.Case.test_x)\n")
        self.assertIsNone(run.main_tests())

    def test_an_output_that_names_no_test_needs_a_human(self):
        for code, out in ((1, "no summary\n"), (64, FAILED_OUTPUT), (124, "")):
            run = self.run_for(test_runner.GOOD_BODY + "Tests that may change: `test_good_body`\n", code, out)
            with self.assertRaises(runner.NeedsHuman) as stop:
                run.main_tests()
            self.assertIn("the runner cannot tell which tests failed", str(stop.exception))
        run = self.run_for(test_runner.GOOD_BODY, 125, "")
        with self.assertRaises(runner.NeedsHuman) as stop:
            run.main_tests()
        self.assertIn("Docker could not start the check `tests of yantra/ of origin/main`", str(stop.exception))

    def test_the_names_come_from_the_real_output_of_unittest(self):
        class Case(unittest.TestCase):
            def test_fails(self):
                self.fail("on purpose")

            def test_passes(self):
                pass

        Case.__module__, Case.__qualname__ = "test_runner", "Case"
        stream = io.StringIO()
        unittest.TextTestRunner(stream=stream, verbosity=2).run(unittest.defaultTestLoader.loadTestsFromTestCase(Case))
        self.assertEqual(runner.unittest_failures(stream.getvalue()), [("yantra/test_runner.py", "Case.test_fails")])


class ChecksWiringTest(unittest.TestCase):
    """Run.checks gives the guard its inputs, and runs main_tests only for a change to yantra/."""

    def checks(self, changed, guard_code=0):
        run, state = new_run(test_runner.GOOD_BODY)
        self.addCleanup(state.cleanup)
        self.calls, self.main = [], []
        run.git = lambda *args: (0, changed, "")

        def sh(cmd, cwd=None, timeout=300, env=None):
            self.calls.append(cmd)
            if runner.GUARD_IMAGE in cmd:
                return guard_code, "", "guard said no\n"
            return 1, "", ""  # each build check fails: the run stops after them

        run.sh = sh
        run.main_tests = lambda: self.main.append(True)
        return run.checks(["src/", "yantra/"]), run

    def test_the_guard_gets_the_body_and_the_ticket(self):
        failed, run = self.checks("src/select.rs\n", guard_code=1)
        self.assertEqual(failed, ("guard", "guard said no\n"))
        folder = os.path.join(run.dir, "guard-input")
        self.assertIn(folder + ":/guard-input:ro", self.calls[0])
        self.assertIn("GITHUB_EVENT_PATH=/guard-input/event.json GUARD_TICKET_FILE=/guard-input/ticket.json", runner.GUARD_SCRIPT)
        with open(os.path.join(folder, "event.json"), encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"pull_request": {"body": "Closes #13"}})
        with open(os.path.join(folder, "ticket.json"), encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"number": 13, "body": test_runner.GOOD_BODY})

    def test_main_tests_run_only_for_a_change_to_yantra_after_the_build_checks(self):
        failed, run = self.checks("src/select.rs\n")
        self.assertEqual(self.main, [])
        self.assertTrue(failed[0].startswith("build of the engine crate"))
        # The build checks pass: a change to yantra/ runs main_tests before the score.
        run, state = new_run(test_runner.GOOD_BODY)
        self.addCleanup(state.cleanup)
        run.git = lambda *args: (0, "yantra/runner.py\n", "")
        run.sh = lambda cmd, cwd=None, timeout=300, env=None: (0, test_runner.ChecksTest.RUST_OUT, "")

        def stop():
            raise runner.NeedsHuman("main tests ran")

        run.main_tests = stop
        with self.assertRaises(runner.NeedsHuman) as raised:
            run.checks(["yantra/"])
        self.assertEqual(str(raised.exception), "main tests ran")


class GuardImageTest(unittest.TestCase):
    """Check 4 of ci/guard.sh needs python3 in GUARD_IMAGE. The preconditions ask the image before a run starts."""

    def preconditions(self, probe_code=0, missing=()):
        calls = []

        def sh(cmd, cwd=None, timeout=300, env=None):
            calls.append(cmd)
            if cmd[:3] == ["docker", "image", "inspect"]:
                return (1 if cmd[3] in missing else 0), "", ""
            return (probe_code if cmd[-1] == runner.GUARD_TOOLS else 0), "", ""

        with mock.patch.object(runner, "sh", sh), mock.patch.object(runner, "state_problem", lambda: None), mock.patch(
            "shutil.which", lambda name: "/bin/" + name
        ):
            return runner.preconditions(), calls

    def test_a_guard_image_without_python3_stops_the_run(self):
        problems, calls = self.preconditions(probe_code=1)
        self.assertEqual(len(problems), 1)
        self.assertIn("`%s` has no git, sha256sum or python3" % runner.GUARD_IMAGE, problems[0])
        self.assertIn(runner.DOCKER + [runner.GUARD_IMAGE, "sh", "-c", runner.GUARD_TOOLS], calls)
        for tool in ("git", "sha256sum", "python3"):
            self.assertIn("command -v %s" % tool, runner.GUARD_TOOLS)
        with open(os.path.join(ROOT, "ci", "guard.sh"), encoding="utf-8") as f:
            self.assertIn("python3 -I", f.read())  # the tool that the probe asks for is the one that the guard calls

    def test_a_guard_image_with_its_tools_passes(self):
        self.assertEqual(self.preconditions()[0], [])

    def test_a_missing_guard_image_is_named_once_and_not_probed(self):
        problems, calls = self.preconditions(missing=(runner.GUARD_IMAGE,))
        self.assertEqual(problems, ["the Docker image `%s` is not on this machine. See \"Images\" in yantra/README.md" % runner.GUARD_IMAGE])
        self.assertFalse([cmd for cmd in calls if cmd[-1] == runner.GUARD_TOOLS])


if __name__ == "__main__":
    unittest.main()
