"""The test of make_journey.py. Run: python3 -m unittest discover -s site -p 'test_*.py'

It uses no network and no git program: fake_git() gives text to journey().
"""

import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path

from make_journey import BASELINE, LOG_FORMAT, NO_MERGES, journey, main, passed, render

HEAD = "f" * 40


def fake_git(commits):
    """Returns a function in the place of make_journey.git.

    `commits` has the newest commit first. Each one is (sha, seconds, subject, body, baseline).
    The baseline is the text of tests/slt/baseline.txt at that commit, or None when the file is not there.
    """
    baselines = {sha: baseline for sha, _, _, _, baseline in commits}

    def git(*args):
        if args == ("rev-parse", "HEAD"):
            return HEAD + "\n"
        if args[0] == "log":
            assert "--first-parent" in args and f"--format={LOG_FORMAT}" in args, args
            return "".join(
                f"{sha}\x1f{seconds}\x1f{subject}\x1f{body}\x1e\n" for sha, seconds, subject, body, _ in commits
            )
        if args[0] == "ls-tree":
            assert "--full-tree" in args and args[-1] == BASELINE, args
            return "" if baselines[args[-3]] is None else BASELINE + "\n"
        if args[0] == "show":
            sha, path = args[1].split(":")
            assert path == BASELINE, args
            text = baselines[sha]
            if text is None:
                raise AssertionError(f"git show for {sha}, which has no baseline")
            return text
        raise AssertionError(f"a git command that the test does not know: {args}")

    return git


# The newest commit first, as git log gives them.
HISTORY = [
    # A commit that is not a merge of a pull request.
    ("e" * 40, 1700000400, "A direct commit with 9999 in its text", "", "a.test 9999\n"),
    # A baseline with two lines.
    ("d" * 40, 1700000300, "Merge pull request #12 from o/two-files", "Two test files\n", "a.test 5000\nb c.test 21\n"),
    # A merge that does not change the score.
    ("c" * 40, 1700000200, "Merge pull request #7 from o/rules", "The rules\n\nMore text.\n", "a.test 4577\n"),
    # A merge that changes the score.
    ("b" * 40, 1700000100, "Merge pull request #4 from o/first", "The first capability\n", "a.test 4577\n"),
    # A merge with no baseline.txt.
    ("a" * 40, 1700000000, "Merge pull request #3 from o/harness", "The harness\n", None),
    # The first commit: not a merge, and no baseline.txt.
    ("9" * 40, 1699999900, "Initial commit", "", None),
]


class MakeJourneyTest(unittest.TestCase):
    def test_one_entry_for_each_merge_of_a_pull_request(self):
        self.assertEqual(
            journey(fake_git(HISTORY)),
            {
                "generated_from_commit": HEAD,
                "merges": [
                    {
                        "pr": 3,
                        "title": "The harness",
                        "merged_at": "2023-11-14T22:13:20Z",
                        "passed": 0,
                        "files": 0,
                        "measure_changed": False,
                    },
                    {
                        "pr": 4,
                        "title": "The first capability",
                        "merged_at": "2023-11-14T22:15:00Z",
                        "passed": 4577,
                        "files": 1,
                        "measure_changed": True,
                    },
                    {
                        "pr": 7,
                        "title": "The rules",
                        "merged_at": "2023-11-14T22:16:40Z",
                        "passed": 4577,
                        "files": 1,
                        "measure_changed": False,
                    },
                    {
                        "pr": 12,
                        "title": "Two test files",
                        "merged_at": "2023-11-14T22:18:20Z",
                        "passed": 5021,
                        "files": 2,
                        "measure_changed": True,
                    },
                ],
            },
        )

    def measure(self, baselines):
        """Returns (passed, files, measure_changed) for each merge. `baselines` has the oldest merge first."""
        commits = [
            (f"{i:040x}", 1700000000 + i, f"Merge pull request #{i + 1} from o/b{i}", "T\n", baseline)
            for i, baseline in enumerate(baselines)
        ]
        merges = journey(fake_git(commits[::-1]))["merges"]
        self.assertEqual([merge["pr"] for merge in merges], list(range(1, len(baselines) + 1)))
        return [(merge["passed"], merge["files"], merge["measure_changed"]) for merge in merges]

    def test_a_merge_that_adds_a_line_with_a_count_above_0_changes_the_measure(self):
        # The count of a.test is the same, so the higher sum comes only from the new test file.
        self.assertEqual(
            self.measure(["a.test 10\n", "a.test 10\nb.test 7\n"]),
            [(10, 1, True), (17, 2, True)],
        )

    def test_a_merge_that_adds_a_line_with_the_count_0_changes_the_measure(self):
        self.assertEqual(
            self.measure(["a.test 10\n", "a.test 10\nb.test 0\n"]),
            [(10, 1, True), (10, 2, True)],
        )

    def test_a_merge_that_changes_a_count_only_does_not_change_the_measure(self):
        self.assertEqual(
            self.measure(["a.test 10\nb.test 0\n", "a.test 12\nb.test 5\n", "a.test 12\nb.test 5\n"]),
            [(10, 2, True), (17, 2, False), (17, 2, False)],
        )

    def test_a_history_with_no_baseline_file_yet_has_0_files(self):
        self.assertEqual(self.measure([None, None]), [(0, 0, False), (0, 0, False)])
        # An empty file has no line. The first line comes with the next merge.
        self.assertEqual(self.measure([None, "", "a.test 0\n"]), [(0, 0, False), (0, 0, False), (0, 1, True)])

    def test_a_merge_that_removes_a_line_changes_the_measure(self):
        self.assertEqual(
            self.measure(["a.test 10\nb.test 7\n", "a.test 10\n"]),
            [(17, 2, True), (10, 1, True)],
        )

    def test_the_same_history_gives_the_same_text(self):
        first = render(journey(fake_git(HISTORY)))
        self.assertEqual(render(journey(fake_git(HISTORY))), first)
        self.assertTrue(first.endswith("}\n"))
        self.assertEqual(json.loads(first)["merges"][1]["passed"], 4577)

    def test_a_short_history_gives_the_merges_that_it_has(self):
        # A shallow clone has only the newest commit.
        data = journey(fake_git(HISTORY[1:2]))
        self.assertEqual([merge["pr"] for merge in data["merges"]], [12])
        self.assertEqual(data["merges"][0]["passed"], 5021)
        # The first merge of the list: the measure changed, because it has more than 0 files.
        self.assertEqual((data["merges"][0]["files"], data["merges"][0]["measure_changed"]), (2, True))

    def test_a_merge_with_no_body_has_an_empty_title(self):
        data = journey(fake_git([("b" * 40, 1700000100, "Merge pull request #4 from o/first", "", None)]))
        self.assertEqual(data["merges"][0]["title"], "")

    def test_no_merge_of_a_pull_request_is_an_error(self):
        for commits in [[], [HISTORY[0], HISTORY[-1]]]:
            with self.assertRaisesRegex(ValueError, "no merge of a pull request"):
                journey(fake_git(commits))

    def test_only_a_subject_of_a_merge_counts(self):
        # The text is in the middle of the subject, or the number is not a number.
        for subject in ['Revert "Merge pull request #4 from o/first"', "Merge pull request #x from o/first"]:
            with self.assertRaises(ValueError, msg=subject):
                journey(fake_git([("b" * 40, 1700000100, subject, "A title\n", "a.test 1\n")]))

    def test_the_pass_count_is_the_sum_of_all_lines(self):
        self.assertEqual(passed(""), 0)
        self.assertEqual(passed("a.test 3\n"), 3)
        self.assertEqual(passed("a.test 3\ndir/b c.test 4\n"), 7)

    def test_fails_on_a_baseline_line_that_it_does_not_understand(self):
        for text in ["a.test\n", "a.test three\n", "a.test 3\n\n", " 3\n", "a.test -3\n"]:
            with self.assertRaises(ValueError, msg=repr(text)):
                passed(text)
        with self.assertRaisesRegex(ValueError, "commit " + "b" * 40):
            journey(fake_git([("b" * 40, 1700000100, "Merge pull request #4 from o/first", "T\n", "a.test x\n")]))


class MainTest(unittest.TestCase):
    """main() gives the exit status that build.sh reads."""

    def run_main(self, commits):
        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder) / "journey.json"
            with contextlib.redirect_stderr(io.StringIO()) as stderr:
                status = main(fake_git(commits), out)
            return status, stderr.getvalue(), out.read_text(encoding="utf-8") if out.exists() else None

    def test_writes_the_file_with_status_0(self):
        status, stderr, text = self.run_main(HISTORY)
        self.assertEqual((status, stderr), (0, ""))
        self.assertEqual(text, render(journey(fake_git(HISTORY))))

    def test_no_merge_of_a_pull_request_has_its_own_status_and_no_file(self):
        status, stderr, text = self.run_main([HISTORY[0]])
        self.assertEqual(status, NO_MERGES)
        self.assertNotIn(NO_MERGES, (0, 1))
        self.assertEqual(stderr, "make_journey.py: the first-parent history of HEAD has no merge of a pull request\n")
        self.assertIsNone(text)

    def test_each_other_error_has_status_1_and_no_file(self):
        bad = [("b" * 40, 1700000100, "Merge pull request #4 from o/first", "T\n", "a.test x\n")]
        status, stderr, text = self.run_main(bad)
        self.assertEqual(status, 1)
        self.assertIn("cannot understand the line", stderr)
        self.assertIsNone(text)


class BuildImageTest(unittest.TestCase):
    """build.sh runs make_journey.py, so the image of the documented build must have python3 and git."""

    def test_the_image_installs_what_build_sh_needs_for_the_journey(self):
        site = Path(__file__).parent
        build = (site / "build.sh").read_text(encoding="utf-8")
        self.assertIn("python3 make_journey.py", build)
        # The words of each RUN line that installs Debian packages.
        installed = set()
        for line in (site / "Dockerfile").read_text(encoding="utf-8").splitlines():
            if line.startswith("RUN ") and "apt-get install" in line:
                installed.update(line.split())
        for program in ["python3", "git"]:
            self.assertIn(program, installed, f"site/Dockerfile does not install {program}")


if __name__ == "__main__":
    unittest.main()
