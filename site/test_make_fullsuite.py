"""The test of make_fullsuite.py. Run: python3 -m unittest discover -s site -p 'test_*.py'"""

import re
import unittest
from pathlib import Path

from make_fullsuite import APPLICABLE, COUNTS, SUITE_FILES, render

ROOT = Path(__file__).parent.parent


class MakeFullsuiteTest(unittest.TestCase):
    def test_the_sum_of_the_counts(self):
        self.assertEqual(
            render("a.test 3\ndir/b.test 0\nc.test 10\n"),
            {"files": 3, "suite_files": SUITE_FILES, "passed": 13, "applicable": APPLICABLE},
        )

    def test_fails_on_a_line_that_it_does_not_understand(self):
        for text in ["", "a.test\n", "a.test 3 4\n", "a.test -1\n", "a.test x\n", "a.test ³\n", "a.test 1\na.test 2\n"]:
            with self.assertRaises(ValueError, msg=repr(text)):
                render(text)

    def test_fails_on_more_than_the_suite(self):
        with self.assertRaises(ValueError):
            render(f"a.test {APPLICABLE + 1}\n")
        with self.assertRaises(ValueError):
            render("".join(f"{i}.test 0\n" for i in range(SUITE_FILES + 1)))

    def test_the_file_of_the_repo(self):
        # The numbers of the page are the numbers of tests/slt/fullsuite.txt of this checkout.
        text = COUNTS.read_text(encoding="utf-8")
        score = render(text)
        self.assertEqual(score["files"], len(text.splitlines()))
        self.assertEqual(score["passed"], sum(int(line.split(" ")[1]) for line in text.splitlines()))

    def test_the_number_of_records_is_the_one_of_docs_completeness(self):
        # fullsuite.txt has no number of all records. The constant comes from the run of the whole suite, and
        # docs/completeness.md has the same number in its row "All 14 parts", with the number of files.
        completeness = (ROOT / "docs" / "completeness.md").read_text(encoding="utf-8")
        row = re.search(r"^\| \*\*All 14 parts\*\* \| (\d+) \| \d+ \| \*\*[\d,]+\*\* \| \*\*([\d,]+)\*\* \|", completeness, re.M)
        self.assertIsNotNone(row)
        self.assertEqual(int(row.group(2).replace(",", "")), APPLICABLE)
        self.assertEqual(int(row.group(1)), render(COUNTS.read_text(encoding="utf-8"))["files"])
        self.assertIn(f"SQLite's sqllogictest suite has {SUITE_FILES} test files", completeness)


if __name__ == "__main__":
    unittest.main()
