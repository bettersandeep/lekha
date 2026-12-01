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

    def test_the_score_map_is_in_a_box_of_360_pixels_at_most_that_scrolls(self):
        figure = INDEX_HTML[INDEX_HTML.index("<figure>") : INDEX_HTML.index("</figure>")]
        # The box holds the map, and the keyboard can reach it to scroll.
        self.assertIn('<div class="map" tabindex="0" role="region" aria-label="', figure)
        self.assertLess(figure.index('<div class="map"'), figure.index('<img src="score-map.svg"'))
        self.assertLess(figure.index('<img src="score-map.svg"'), figure.index("</div>"))
        # One rule for each width: it is not inside a media query.
        rule = ".map {\n  max-height: 360px;\n  overflow-y: auto;\n"
        self.assertIn(rule, SITE_CSS)
        before = SITE_CSS[: SITE_CSS.index(rule)]
        self.assertEqual(before.count("{"), before.count("}"))
        # No other rule limits the height of the map.
        self.assertEqual(SITE_CSS.count("max-height"), 1)

    def test_the_lead_names_both_places_of_the_engine_and_a_line_names_the_factory(self):
        self.assertIn(
            '<p class="lead">Type SQL and get an answer, with no install. '
            'The engine runs in two places: in your browser for "Run", and on a Raspberry Pi 5 with 8 GB '
            "in the project owner's home, which serves each \"Ask the Pi\". "
            "Each answer shows how long the engine took. "
            "lekha gives the same answer as SQLite, and when it cannot answer, it says so and never guesses.</p>\n"
            '<p class="made">AI coding agents wrote the code, in a '
            '<a href="https://github.com/bettersandeep/lekha/blob/main/docs/factory.png">software factory</a> '
            "named yantra.</p>\n",
            INDEX_HTML,
        )
        self.assertLess(INDEX_HTML.index('<p class="made">'), INDEX_HTML.index("</header>"))


def between(text, start, end):
    """The parts of text that are between start and the next end."""
    return [part.split(end, 1)[0] for part in text.split(start)[1:]]


class FirstScreenTest(unittest.TestCase):
    def score_line(self):
        """The text of the score line in site.js, from its first number to the note on the whole suite."""
        start = SITE_JS.index("`${count(suite.passed)} of ${count(suite.applicable)}")
        return SITE_JS[start : SITE_JS.index("source,", start)]

    def test_the_score_line_leads_with_the_whole_suite_and_keeps_the_commit_in_smaller_text(self):
        line = self.score_line()
        self.assertTrue(
            line.startswith(
                "`${count(suite.passed)} of ${count(suite.applicable)} records of SQLite's whole test suite "
                "give SQLite's answer: ${percent(suite)}%, `"
            ),
            line,
        )
        self.assertIn("`in ${count(suite.files)} of its ${count(suite.suite_files)} files. `", line)
        self.assertIn(
            "`In the test files of this repo: ${count(score.passed)} of ${count(score.applicable)} records, "
            "${percent(score)}%`",
            line,
        )
        self.assertLess(line.index("suite.passed"), line.index("score.passed"))
        self.assertIn('["fullsuite.json", "score.json"].map(', SITE_JS)
        self.assertIn("const percent = (part) => ((100 * part.passed) / part.applicable).toFixed(2);", SITE_JS)
        self.assertIn('note.className = "commit";', SITE_JS)
        self.assertIn('document.createElement("small")', SITE_JS)
        self.assertNotIn("Score: ", SITE_JS)

    def test_the_commit_follows_only_the_score_of_the_repo_files(self):
        # The deployment runs the repo's test files at its commit. The counts of the whole suite are the
        # checked-in tests/slt/fullsuite.txt, so the commit does not stand after both scores, and the note on
        # the whole suite names that file.
        line = self.score_line()
        self.assertNotIn("Measured at commit", SITE_JS)
        self.assertIn('small(" (measured at commit ", link(`commit/${commit}`, score.generated_from_commit.slice(0, 7)), ")")', SITE_JS)
        repo_score = line.index("In the test files of this repo: ")
        self.assertLess(repo_score, line.index("measured,"))
        self.assertLess(line.index("measured,"), line.index('". A record is a query'))
        self.assertNotIn("measured,", line[:repo_score])
        self.assertIn('"The counts of the whole suite are the ones of ",', SITE_JS)
        self.assertIn('link(`blob/${commit}/tests/slt/fullsuite.txt`, "tests/slt/fullsuite.txt"),', SITE_JS)
        end = SITE_JS.index("source,", SITE_JS.index("In the test files of this repo: ")) + len("source,")
        self.assertTrue(SITE_JS[end:].lstrip().startswith(");"), SITE_JS[end : end + 40])

    def test_the_score_line_calls_them_records_and_says_what_a_record_is(self):
        # The count has each record of the harness: a query, and also a `statement ok` or a
        # `statement error`. So the line does not call them test queries or SQL statements.
        line = self.score_line()
        self.assertEqual(line.count(" records"), 2)
        self.assertIn('". A record is a query with its expected rows, or a statement that must work or must fail. "', line)
        self.assertNotIn("test quer", line)
        self.assertNotIn("SQL statements", line)

    def test_the_build_copies_the_score_of_the_whole_suite(self):
        build = (Path(__file__).parent / "build.sh").read_text(encoding="utf-8")
        self.assertIn("python3 make_fullsuite.py\n", build)
        self.assertIn(" score.json fullsuite.json ", build)

    def test_a_result_says_how_many_rows_it_has(self):
        self.assertIn('return n === 1 ? "1 row" : `${n.toLocaleString("en-US")} rows`;', SITE_JS)
        self.assertIn("rows.textContent = rowCount(answer.rows.length);", SITE_JS)

    def test_an_error_has_a_style_of_its_own(self):
        rule = SITE_CSS[SITE_CSS.index(".error {") :]
        rule = rule[: rule.index("}")]
        self.assertIn("border-left-width: 4px;", rule)
        self.assertIn("color: var(--error);", rule)

    def test_the_hint_under_the_buttons_is_one_paragraph_and_names_the_pi(self):
        buttons = (
            '<p><button id="run" type="button" title="Ctrl or Cmd + Enter also runs" '
            'aria-keyshortcuts="Control+Enter Meta+Enter">Run</button> '
            '<button id="pi" type="button">Ask the Pi</button></p>\n'
        )
        after = INDEX_HTML[INDEX_HTML.index(buttons) + len(buttons) :]
        self.assertTrue(
            after.startswith(
                '<p class="hint">"Ask the Pi" runs it on a Raspberry Pi.</p>\n<h3 id="result-title">Result</h3>\n'
            )
        )

    def test_the_hint_under_the_buttons_fits_one_line_at_390_pixels(self):
        # At 390px the text is 358px wide: main has 16px of padding on each side.
        # The hint is 14px (0.875rem). A character of system-ui is about 0.5em wide, and 0.6em
        # leaves room for a wider font: 40 characters are 336px at most.
        # This is an estimate from the text. A person checks the page in a browser at 390px.
        self.assertIn("  padding: 24px 16px 48px;\n", SITE_CSS)
        rule = SITE_CSS[SITE_CSS.index("figcaption,\n.hint,") :]
        self.assertIn("font-size: 0.875rem;", rule[: rule.index("}")])
        buttons = INDEX_HTML.index('<button id="pi" type="button">Ask the Pi</button></p>\n')
        hint = between(INDEX_HTML[buttons:], '<p class="hint">', "</p>")[0]
        self.assertLessEqual(len(hint), 40, hint)

    def test_each_example_has_a_name_and_the_list_that_works_has_10_at_most(self):
        works = INDEX_HTML[INDEX_HTML.index("<h3>Examples that work</h3>") :]
        works, not_built = works.split("<h3>Not built yet: these give a clear error, never a guess</h3>", 1)
        not_built = not_built[: not_built.index("</ul>")]
        for part, least, most in [(works, 1, 10), (not_built, 2, None)]:
            items = between(part, "<li>", "</li>")
            self.assertGreaterEqual(len(items), least)
            if most is not None:
                self.assertLessEqual(len(items), most)
            for item in items:
                self.assertRegex(item, r'^<span class="name">[^<>]+</span><button type="button">[^<>]+</button>$')

    def test_ask_the_pi_is_next_to_run_with_the_same_weight(self):
        self.assertIn(
            'aria-keyshortcuts="Control+Enter Meta+Enter">Run</button> <button id="pi" type="button">Ask the Pi</button>',
            INDEX_HTML,
        )
        for button in ["#run", "#pi"]:
            rule = SITE_CSS[SITE_CSS.index(f"{button} {{") :]
            rule = rule[: rule.index("}")]
            self.assertIn("padding: 6px 20px;", rule, button)
            self.assertIn("font-weight: 600;", rule, button)

    def test_the_page_runs_the_sql_of_the_box_on_load(self):
        self.assertIn("for (const query of queries.length ? queries : [sql.value]) {", SITE_JS)


class TimeTest(unittest.TestCase):
    def test_the_answer_of_the_pi_has_the_time_of_the_engine_and_of_the_request(self):
        # "Answered by the Raspberry Pi. The engine took 0.412 ms. The whole request took 182 ms."
        self.assertIn(
            "function timeNote(who, engine, whole, ms) {\n"
            '  const took = engine === null ? "" : ` The engine took ${engine} ms.`;\n'
            "  return `Answered by ${who}.${took} The whole ${whole} took ${ms} ms.`;\n"
            "}\n",
            SITE_JS,
        )
        self.assertIn('show(reply.answer, timeNote("the Raspberry Pi", reply.engine, "request", reply.ms));', SITE_JS)
        self.assertIn('return { answer, ms, engine: engineTime(response.headers.get("Server-Timing")) };', SITE_JS)
        self.assertNotIn("This answer came from", SITE_JS)

    def test_the_time_of_the_engine_comes_from_the_header_server_timing(self):
        # The server sends `Server-Timing: engine;dur=<milliseconds with 3 decimals>`. Without it, engineTime gives null,
        # and the line has only the time of the whole request.
        self.assertIn(r'const match = /(?:^|,)\s*engine;dur=(\d+\.\d{3})\s*(?:,|$)/.exec(header ?? "");', SITE_JS)
        self.assertIn("return match === null ? null : match[1];", SITE_JS)

    def test_a_run_in_the_browser_has_the_time_of_the_engine_in_the_same_form(self):
        self.assertIn("const packed = run(input, bytes.length);\n    const engineMs = performance.now() - start;", SITE_JS)
        self.assertIn("return { ...JSON.parse(json), engineMs };", SITE_JS)
        self.assertIn('const engine = typeof answer.engineMs === "number" ? answer.engineMs.toFixed(3) : null;', SITE_JS)
        self.assertIn('show(answer, timeNote("your browser", engine, "run", ms));', SITE_JS)


if __name__ == "__main__":
    unittest.main()
