"""A test of texts in site.js, index.html and site.css. Run: python3 -m unittest discover -s site -p 'test_*.py'

No check runs site.js or opens the page, so this test reads the files as text.
It fixes that a text is in the code. It does not fix what the page draws.
"""

import unittest
from pathlib import Path

SITE_JS = (Path(__file__).parent / "site.js").read_text(encoding="utf-8")
INDEX_HTML = (Path(__file__).parent / "index.html").read_text(encoding="utf-8")
SITE_CSS = (Path(__file__).parent / "site.css").read_text(encoding="utf-8")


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


class PartialFieldsTest(unittest.TestCase):
    def test_the_check_of_the_file_does_not_need_the_two_fields_of_the_measure(self):
        # A journey.json with only one of `files` and `measure_changed` still gives the chart.
        # So isJourney reads neither field: its only code lines with them are comments.
        code = [line for line in function("isJourney").splitlines() if not line.strip().startswith("//")]
        self.assertNotIn("merge.files", "\n".join(code))
        self.assertNotIn("merge.measure_changed", "\n".join(code))
        self.assertIn("isCount(merge.passed)", "\n".join(code))

    def test_a_square_without_a_count_of_files_does_not_compare_the_files(self):
        # `files` can be missing for the merge or for the one before. Then the text is "added".
        self.assertIn("isCount(merge.files) && isCount(merges[i - 1].files)", function("measures"))
        self.assertIn("merge.measure_changed !== true", function("measures"))


class PageOrderTest(unittest.TestCase):
    def test_try_it_is_directly_after_the_header_and_before_the_score_map(self):
        # The order in the file is the order for a screen reader and for the keyboard.
        self.assertIn('</header>\n<section class="play" aria-labelledby="try">\n<h2 id="try">Try it</h2>', INDEX_HTML)
        try_it = INDEX_HTML.index('<h2 id="try">Try it</h2>')
        score_map = INDEX_HTML.index('<img src="score-map.svg"')
        history = INDEX_HTML.index('<h2 id="journey">How the score grew</h2>')
        self.assertLess(try_it, score_map)
        self.assertLess(score_map, history)

    def test_the_score_map_keeps_its_text_alternative_and_its_caption(self):
        figure = INDEX_HTML[INDEX_HTML.index("<figure>") : INDEX_HTML.index("</figure>")]
        self.assertIn('<img src="score-map.svg" alt="The score map: ', figure)
        self.assertIn("<figcaption>One square for each record of SQLite's test file", figure)

    def test_the_header_says_how_lekha_is_built_after_the_lead(self):
        lead = INDEX_HTML.index('<p class="lead">')
        after_lead = INDEX_HTML.index("</p>\n", lead) + len("</p>\n")
        paragraph = (
            '<p>Built by a <a href="https://github.com/bettersandeep/lekha/blob/main/docs/factory.png">'
            "software factory</a> named yantra: a label on a ticket starts one coding agent, "
            "Qodo reviews the work before the commit, a runner checks the score and "
            '<a href="https://github.com/bettersandeep/lekha/pulls?q=is%3Apr">opens the pull request</a>, '
            "and a person merges.</p>\n"
        )
        self.assertTrue(INDEX_HTML.startswith(paragraph, after_lead))
        self.assertLess(after_lead, INDEX_HTML.index("</header>"))

    def test_below_1100_pixels_the_score_map_is_240_pixels_high_at_most(self):
        # The rule is in the query that is the opposite of the query for two columns.
        self.assertIn("@media (min-width: 1100px) {\n  main {\n    grid-template-columns: minmax(0, 1fr) auto;", SITE_CSS)
        self.assertIn(
            "@media not all and (min-width: 1100px) {\n"
            "  main > figure img {\n"
            "    width: auto;\n"
            "    max-width: 100%;\n"
            "    max-height: 240px;\n"
            "  }\n"
            "}\n",
            SITE_CSS,
        )


if __name__ == "__main__":
    unittest.main()
