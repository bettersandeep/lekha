"""A test of texts in site.js. Run: python3 -m unittest discover -s site -p 'test_*.py'

No check runs site.js, so this test reads the file as text.
It fixes that a text is in the code. It does not fix what the page draws.
"""

import unittest
from pathlib import Path

SITE_JS = (Path(__file__).parent / "site.js").read_text(encoding="utf-8")


def function(name):
    """Returns the text of one function of site.js, from its first line to the first line of the next function."""
    start = SITE_JS.index(f"  function {name}(")
    end = SITE_JS.find("\n  function ", start + 1)
    return SITE_JS[start:] if end == -1 else SITE_JS[start:end]


class SquareTextTest(unittest.TestCase):
    def test_the_marks_and_the_list_name_a_merge_that_took_a_test_file_out(self):
        self.assertIn('"took a test file out of the measure"', function("measures"))
        self.assertIn('"added a test file to the measure"', function("measures"))

    def test_the_text_below_the_chart_names_a_square_that_took_a_test_file_out(self):
        # measure_changed is also true for a merge with fewer files than the merge before.
        # The square of such a merge must not have only the text "added a test file".
        caption = function("chartFigure")
        self.assertIn('measures(merges).some((text) => text.startsWith("took"))', caption)
        self.assertIn("it took a test file out, so fewer records are counted", caption)
        # The text of the ticket stays for a list where each square added a test file.
        self.assertIn(
            "A full square is a merge that added a test file to the measure, so more records are counted.", caption
        )


if __name__ == "__main__":
    unittest.main()
