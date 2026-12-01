"""The test of make_suite.py. Run: python3 -m unittest discover -s site -p 'test_*.py'"""

import unittest
from pathlib import Path

from make_suite import APPLICABLE, FULLSUITE, suite

ROOT = Path(__file__).parent.parent


class MakeSuiteTest(unittest.TestCase):
    def test_the_sum_and_the_number_of_files(self):
        self.assertEqual(
            suite("a.test 3\ndir/b c.test 0\nd.test 10\n"), {"passed": 13, "applicable": APPLICABLE, "files": 3}
        )

    def test_the_file_of_the_repo_has_618_files_and_no_more_records_than_the_suite(self):
        content = suite(FULLSUITE.read_text(encoding="utf-8"))
        self.assertEqual(content["files"], 618)
        self.assertLessEqual(content["passed"], APPLICABLE)

    def test_the_count_of_all_records_is_the_one_of_docs_completeness(self):
        # The row "All 14 parts" of docs/completeness.md has the count of all records in bold.
        row = next(
            line for line in (ROOT / "docs" / "completeness.md").read_text(encoding="utf-8").splitlines()
            if line.startswith("| **All 14 parts** |")
        )
        self.assertIn(f"| **{APPLICABLE:,}** |", row)

    def test_fails_on_a_line_that_it_does_not_understand(self):
        for text in ["", "a.test\n", "a.test x\n", "a.test -1\n", " 3\n", "a.test 3\n\n", f"a.test {APPLICABLE + 1}\n"]:
            with self.assertRaises(ValueError, msg=repr(text)):
                suite(text)


if __name__ == "__main__":
    unittest.main()
