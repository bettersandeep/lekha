"""A test of texts in site.js, index.html and site.css. Run: python3 -m unittest discover -s site -p 'test_*.py'

No check runs site.js or opens the page, so this test reads the files as text.
It fixes that a text is in the code. It does not fix what the page draws.
"""

import math
import re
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
        self.assertIn(
            '<figcaption><span id="map-files">One square for each record of the test files of this repo, in file order.</span>',
            figure,
        )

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
            "The engine runs in two places: in your browser, and on a Raspberry Pi&nbsp;5 with 8&nbsp;GB "
            "in my home. "
            "Each answer shows how long the engine took. "
            "lekha gives the same answer as SQLite, and when it cannot answer, it says so and never&nbsp;guesses.</p>\n"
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
        """The text of the score line in site.js: the parts of its append, from the whole suite to the record."""
        start = SITE_JS.index("`SQLite's whole test suite: ")
        end = SITE_JS.index("\n      );", start)
        return SITE_JS[start:end]

    def test_the_score_line_leads_with_the_whole_suite(self):
        line = self.score_line()
        self.assertTrue(
            line.startswith(
                "`SQLite's whole test suite: ${count(suite.passed)} of ${count(suite.applicable)}\\u00a0records "
                "give SQLite's answer, ` +\n"
                "          `${percent(suite, 2)}%, in ${count(suite.files)} of its ${count(suite.suite_files)}\\u00a0files, `,"
            ),
            line,
        )
        self.assertIn(
            "`. The test files of this repo: ${count(score.passed)} of ${count(score.applicable)}\\u00a0records, "
            "${percent(score, 1)}%, `,",
            line,
        )
        self.assertLess(line.index("suite.passed"), line.index("score.passed"))
        self.assertIn('["fullsuite.json", "score.json"].map(', SITE_JS)
        self.assertIn("const percent = (part, digits) => ((100 * part.passed) / part.applicable).toFixed(digits);", SITE_JS)
        self.assertNotIn("Score: ", SITE_JS)

    def test_the_score_of_the_repo_files_has_1_decimal_and_the_whole_suite_2(self):
        # 94.4%, as before #222. The whole suite keeps the 2 decimals of #222: 98.31%.
        line = self.score_line()
        self.assertEqual(line.count("${percent(score, 1)}%"), 1)
        self.assertEqual(line.count("${percent(suite, 2)}%"), 1)
        self.assertEqual(line.count("percent("), 2)

    def test_each_score_links_to_where_its_numbers_come_from(self):
        line = self.score_line()
        # The whole suite: the history of tests/slt/fullsuite.txt up to the commit of the build. The runner wrote it.
        whole = 'link(`commits/${commit}/tests/slt/fullsuite.txt`, "measured by the runner"),'
        # The test files of this repo: the build of the page ran them at its commit.
        repo = "link(`commit/${commit}`, `measured at the build of ${score.generated_from_commit.slice(0, 7)}`),"
        self.assertIn(whole, line)
        self.assertIn(repo, line)
        self.assertLess(line.index("suite.suite_files"), line.index(whole))
        self.assertLess(line.index(whole), line.index("score.passed"))
        self.assertLess(line.index("${percent(score, 1)}%"), line.index(repo))
        self.assertLess(line.index(repo), line.index('". A record is a query'))
        self.assertIn("const commit = encodeURIComponent(score.generated_from_commit);", SITE_JS)
        self.assertEqual(line.count("link("), 2)
        self.assertIn("a.href = `https://github.com/bettersandeep/lekha/${path}`;", SITE_JS)

    def test_the_score_line_keeps_one_text_size(self):
        # No <small> and no rule of a smaller text inside the line.
        self.assertNotIn('createElement("small")', SITE_JS)
        self.assertNotIn(".commit", SITE_CSS)
        self.assertNotIn("<small", INDEX_HTML)

    def test_the_score_line_calls_them_records_and_says_what_a_record_is(self):
        # The count has each record of the harness: a query, and also a `statement ok` or a
        # `statement error`. So the line does not call them test queries or SQL statements.
        line = self.score_line()
        self.assertEqual(line.count("\\u00a0records"), 2)
        self.assertIn('". A record is a query with its expected rows, or a statement that must work or must\\u00a0fail.",', line)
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
            '<p class="buttons"><button id="run" type="button" title="Ctrl or Cmd + Enter also runs" '
            'aria-keyshortcuts="Control+Enter Meta+Enter">Run in your browser</button> '
            '<button id="pi" type="button">Run on the Raspberry Pi</button></p>\n'
        )
        after = INDEX_HTML[INDEX_HTML.index(buttons) + len(buttons) :]
        self.assertTrue(
            after.startswith(
                '<p class="hint">Both compare with real SQLite.</p>\n<h3 id="result-title">Result</h3>\n'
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
        buttons = INDEX_HTML.index('<button id="pi" type="button">Run on the Raspberry Pi</button></p>\n')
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

    def test_ask_the_pi_is_next_to_run_with_the_same_style_and_a_set_gap(self):
        self.assertIn(
            'aria-keyshortcuts="Control+Enter Meta+Enter">Run in your browser</button> <button id="pi" type="button">Run on the Raspberry Pi</button>',
            INDEX_HTML,
        )
        # One rule for both: the same fill, border, size and weight.
        rule = SITE_CSS[SITE_CSS.index("#run,\n#pi {") :]
        rule = rule[: rule.index("}")]
        for part in [
            "padding: 6px 20px;",
            "border-color: var(--link);",
            "background: var(--link);",
            "color: var(--back);",
            "font-family: inherit;",
            "font-weight: 600;",
        ]:
            self.assertIn(part, rule)
        # No other rule names one of the two buttons.
        self.assertEqual(SITE_CSS.count("#run"), 1)
        self.assertEqual(SITE_CSS.count("#pi"), 1)
        # The gap is set by the rule of the paragraph, not by the space between the two buttons.
        self.assertIn('<p class="buttons"><button id="run"', INDEX_HTML)
        self.assertIn(".buttons {\n  display: flex;\n  flex-wrap: wrap;\n  gap: 12px;\n}", SITE_CSS)

    def test_the_page_runs_the_sql_of_the_box_on_load(self):
        self.assertIn("for (const query of queries.length ? queries : [sql.value]) {", SITE_JS)


class TimeTest(unittest.TestCase):
    def test_the_answer_of_the_pi_has_the_time_of_the_engine_and_of_the_request(self):
        # "Answered by the Raspberry Pi. The engine took 0.412 ms. The whole request took 182.4 ms."
        # A space that does not break is between each number and "ms".
        self.assertIn(
            "function timeNote(who, engine, whole, ms) {\n"
            '  const took = engine === null ? "" : ` The engine took ${engine}\\u00a0ms.`;\n'
            "  return `Answered by ${who}.${took} The whole ${whole} took ${wholeTime(ms, engine)}\\u00a0ms.`;\n"
            "}\n",
            SITE_JS,
        )
        self.assertNotIn(" ms.", SITE_JS)
        self.assertIn('show(reply.answer, timeNote("the Raspberry Pi", reply.engine, "request", reply.ms));', SITE_JS)
        self.assertIn('return { answer, ms, engine: engineTime(response.headers.get("Server-Timing")) };', SITE_JS)
        self.assertNotIn("This answer came from", SITE_JS)

    def test_the_time_of_the_engine_comes_from_the_header_server_timing(self):
        # The server sends `Server-Timing: engine;dur=<milliseconds with 3 decimals>`. Without it, engineTime gives null,
        # and the line has only the time of the whole request.
        self.assertIn(r'const match = /(?:^|,)\s*engine;dur=(\d+\.\d{3})\s*(?:,|$)/.exec(header ?? "");', SITE_JS)
        self.assertIn("return match === null ? null : match[1];", SITE_JS)

    def test_a_run_in_the_browser_has_the_time_of_the_engine_in_the_same_form(self):
        self.assertIn('const engine = typeof answer.engineMs === "number" ? answer.engineMs.toFixed(1) : null;', SITE_JS)
        self.assertIn('show(answer, timeNote("your browser", engine, "run", ms));', SITE_JS)

    def call(self):
        """The text of the function call of site.js: one run of the script in the module."""
        start = SITE_JS.index("function call(bytes) {")
        return SITE_JS[start : SITE_JS.index("\n}\n", start)]

    def test_the_time_of_the_module_counts_only_the_statements(self):
        # The clock reads are right before and after `run`, which runs only the statements (wasm/src/lib.rs).
        # `load` (the copy and the new database) is before them, and `take_answer` (the JSON) and the parse after them.
        body = self.call()
        self.assertIn(
            "  if (ready === 1) {\n"
            "    const start = performance.now();\n"
            "    run();\n"
            "    engineMs = performance.now() - start;\n"
            "  }\n",
            body,
        )
        self.assertEqual(body.count("performance.now()"), 2)
        timed = body[body.index("const start = performance.now();") : body.index("engineMs = performance.now() - start;")]
        self.assertEqual(timed, "const start = performance.now();\n    run();\n    ")
        self.assertLess(body.index("const ready = load(input, bytes.length);"), body.index("const start"))
        self.assertLess(body.index("engineMs = performance.now() - start;"), body.index("const packed = takeAnswer();"))
        self.assertLess(body.index("const packed = takeAnswer();"), body.index("JSON.parse(json)"))
        self.assertIn("const { memory, alloc, dealloc, load, run, take_answer: takeAnswer } = engine;", body)
        self.assertIn("return engineMs === undefined ? answer : { ...answer, engineMs };", body)

    def test_a_new_instance_of_the_module_is_warmed_with_no_time(self):
        # The first call of a new instance is slow. The page runs the script once on it and shows neither its
        # answer nor its time: the answer and the time come from the second call.
        start = SITE_JS.index("async function execute(text) {")
        body = SITE_JS[start : SITE_JS.index("\n}\n", start)]
        self.assertIn(
            "    if (engine === null) {\n"
            "      engine = (await WebAssembly.instantiate(await compiled)).exports;\n"
            "      fresh = true;\n"
            "    }\n",
            body,
        )
        self.assertIn("    if (fresh) call(bytes); // The warm-up. Its answer and its time are not shown.\n    return call(bytes);\n", body)
        self.assertEqual(body.count("call(bytes)"), 2)
        # A trap gives a new instance, and the next run warms that one too.
        self.assertIn("engine = null;", body)

    def test_each_time_has_the_digits_of_its_clock(self):
        # A time of the browser has 1 decimal: the clock moves in steps of 0.1 ms. The time of the Pi is the text
        # of Server-Timing, with its 3 decimals. No time is rounded to whole ms.
        self.assertIn(
            "function wholeTime(ms, engine) {\n"
            "  const tenths = engine === null ? 0 : Math.ceil(Math.round(Number(engine) * 1000) / 100);\n"
            "  return Math.max(ms, tenths / 10).toFixed(1);\n"
            "}\n",
            SITE_JS,
        )
        self.assertEqual(SITE_JS.count("toFixed(1)"), 2)
        self.assertNotIn("toFixed(3)", SITE_JS)
        self.assertNotIn("Math.round(performance.now()", SITE_JS)
        self.assertEqual(SITE_JS.count("const ms = performance.now() - start;"), 2)

    def test_the_whole_time_is_never_lower_than_the_engine_time(self):
        # The rule of wholeTime in Python, on the cases at the edge of a step of 0.1 ms.
        def whole_time(ms, engine):
            tenths = 0 if engine is None else math.ceil(round(float(engine) * 1000) / 100)
            return f"{max(ms, tenths / 10):.1f}"

        for ms, engine, shown in [
            (0.04, "0.200", "0.2"),
            (1.04, "1.030", "1.1"),
            (1.04, "1.000", "1.0"),
            (182.44, "0.412", "182.4"),
            (0.3, None, "0.3"),
            (0.2, "0.2", "0.2"),
        ]:
            self.assertEqual(whole_time(ms, engine), shown, (ms, engine))
            if engine is not None:
                self.assertGreaterEqual(float(shown), float(engine))


class SmallScreenTest(unittest.TestCase):
    """The texts and rules for 390 pixels. These are estimates from the text. A person checks the page in a browser."""

    def test_no_number_is_on_a_line_without_its_unit(self):
        # The lead: a space that does not break in "Pi 5" and "8 GB", and in the last two words.
        lead = between(INDEX_HTML, '<p class="lead">', "</p>")[0]
        self.assertIn("Raspberry Pi&nbsp;5 with 8&nbsp;GB", lead)
        self.assertTrue(lead.endswith("never&nbsp;guesses."), lead)
        # A number and a word after it with a plain space: none in the visible text of the page.
        text = re.sub(r"<[^>]*>", " ", INDEX_HTML[INDEX_HTML.index("<body>") :])
        for match in re.finditer(r"\d (GB|ms|bytes|seconds|records|files|test files)\b", text):
            self.fail(f"a number and its unit with a plain space: {match.group(0)!r}")
        # site.js: each time, size and count with its unit.
        for part in ["\\u00a0bytes.`", "\\u00a0seconds`", "\\u00a0records", "\\u00a0files, `", "\\u00a0test file"]:
            self.assertIn(part, SITE_JS)
        self.assertIsNone(re.search(r"\} (ms|bytes|seconds|records|files)\b", SITE_JS))

    def test_the_lead_and_the_score_line_keep_a_last_line_of_two_words(self):
        rule = SITE_CSS[SITE_CSS.index("header p {") :]
        self.assertIn("text-wrap: pretty;", rule[: rule.index("}")])
        self.assertIn("or must\\u00a0fail.", SITE_JS)

    def test_the_first_screen_at_390_pixels_holds_the_lead_the_box_and_the_buttons(self):
        # Below 600 pixels the line on the factory and the score line have one smaller size, and the gaps are smaller.
        small = SITE_CSS[SITE_CSS.index("@media (max-width: 599px) {") :]
        for part in ["gap: 16px;", "padding-top: 16px;", ".lead {\n    font-size: 1rem;", ".made,\n  #score {\n    font-size: 0.875rem;"]:
            self.assertIn(part, small)
        # The header has, in order: the name, the lead, the line on the factory, the score line and the links.
        header = INDEX_HTML[INDEX_HTML.index("<header>") : INDEX_HTML.index("</header>")]
        order = ["<h1>", '<p class="lead">', '<p class="made">', '<p id="score">', '<p class="links">']
        self.assertEqual([header.index(part) for part in order], sorted(header.index(part) for part in order))

    def test_the_two_links_of_the_header_have_a_gap(self):
        self.assertIn(".links {\n  display: flex;\n  flex-wrap: wrap;\n  gap: 4px 16px;\n}", SITE_CSS)
        self.assertNotIn(".links a", SITE_CSS)


class ChartTest(unittest.TestCase):
    def test_each_merge_has_6_pixels_at_least_and_the_box_scrolls(self):
        body = function("chart")
        self.assertIn("const MIN_STEP = 6;", SITE_JS)
        self.assertIn("const step = Math.max(MIN_STEP, (space - gutter - left - right) / merges.length);", body)
        self.assertIn("const width = Math.ceil(left + right + step * merges.length);", body)
        figure = function("chartFigure")
        self.assertIn('const holder = html("div", undefined, "scroll");', figure)
        self.assertIn("holder.tabIndex = 0;", figure)
        # The chart keeps its width: no rule makes it narrower than the width that site.js gives it.
        rule = SITE_CSS[SITE_CSS.index(".chart svg {") :]
        self.assertNotIn("max-width", rule[: rule.index("}")])

    def test_two_marks_next_to_each_other_do_not_touch(self):
        # Each mark is at most `half` from the middle of its merge, and half is at most (step - 2) / 2.
        body = function("chart")
        self.assertIn("const half = Math.min(6, (step - 2) / 2);", body)
        self.assertIn("const s = fixed(Math.min(5, half));", body)
        self.assertIn("const d = fixed(half);", body)
        self.assertIn("r: fixed(Math.min(2.5, half))", body)
        self.assertNotIn("m0 -6l6 6", body)
        self.assertNotIn("m-5 -5h10", body)
        for step in [6, 7.3, 14, 40]:
            half = min(6, (step - 2) / 2)
            self.assertGreaterEqual(step - 2 * half, 2, step)

    def test_the_labels_of_the_axis_do_not_touch_the_first_mark(self):
        # A label ends 10 pixels left of the line: 6 in its column and 4 in the chart. The first mark starts right of it.
        body = function("chart")
        self.assertIn("const left = 4;", body)
        self.assertIn('svg("text", { x: gutter - 6, y: y(passed), dy: "0.35em", "text-anchor": "end" }, count(passed))', body)

    def test_the_labels_of_the_axis_stay_in_view_when_the_chart_scrolls(self):
        # The box opens scrolled to the newest merge. Labels inside the chart then were out of view.
        body = function("chart")
        self.assertIn("const gutter = 8 * count(most).length + 10;", body)
        self.assertIn("return [labels, root];", body)
        self.assertIn(".chart .labels {\n  position: sticky;\n  left: 0;\n  background: var(--box);\n}", SITE_CSS)
        self.assertIn(".chart .scroll {\n  display: flex;", SITE_CSS)
        self.assertIn(".chart svg {\n  display: block;\n  flex: none;\n}", SITE_CSS)


class MapCaptionTest(unittest.TestCase):
    def test_the_caption_says_records_and_gives_the_number_of_files(self):
        self.assertIn('document.getElementById("map-files").textContent =', SITE_JS)
        self.assertIn("`One square for each record of the ${files} of this repo, in file order.`", SITE_JS)
        self.assertIn('const files = score.files === 1 ? "1\\u00a0test file" : `${count(score.files)}\\u00a0test files`;', SITE_JS)
        self.assertNotIn("SQLite's test file", INDEX_HTML)


def top_function(name):
    """Returns the text of one function at the top level of site.js, from its first line to its closing brace."""
    start = SITE_JS.index(f"\nfunction {name}(") + 1
    return SITE_JS[start : SITE_JS.index("\n}\n", start) + 3]


def css_rule(selector, after=0):
    """The text of the first rule of site.css with this selector, from `after` on, and the check that it is not in
    a media query."""
    start = SITE_CSS.index(f"\n{selector} {{\n", after) + 1
    before = SITE_CSS[:start]
    assert before.count("{") == before.count("}"), selector
    return SITE_CSS[start : SITE_CSS.index("}", start) + 1]


class UnderOneStepTest(unittest.TestCase):
    """A time of the browser under one step of its clock (0.1 ms) shows as "under 0.1 ms"."""

    def under_step(self, note):
        """underStep of site.js, run in Python: its pattern and its replacement, read from the file."""
        match = re.fullmatch(
            r'function underStep\(note\) \{\n  return note\.replace\(/(.+)/g, "\$1under 0\.1"\);\n\}\n',
            top_function("underStep"),
        )
        self.assertIsNotNone(match, top_function("underStep"))
        return re.sub(match.group(1), lambda found: f"{found.group(1)}under 0.1", note)

    def test_a_time_of_the_browser_that_reads_0_0_shows_as_under_0_1_ms(self):
        nbsp = " "
        for note, shown in [
            (
                f"Answered by your browser. The engine took 0.0{nbsp}ms. The whole run took 0.3{nbsp}ms.",
                f"Answered by your browser. The engine took under 0.1{nbsp}ms. The whole run took 0.3{nbsp}ms.",
            ),
            (
                f"Answered by your browser. The engine took 0.0{nbsp}ms. The whole run took 0.0{nbsp}ms.",
                f"Answered by your browser. The engine took under 0.1{nbsp}ms. The whole run took under 0.1{nbsp}ms.",
            ),
            # The time of the Pi has 3 decimals and keeps them. The whole request is a time of the browser.
            (
                f"Answered by the Raspberry Pi. The engine took 0.000{nbsp}ms. The whole request took 0.0{nbsp}ms.",
                f"Answered by the Raspberry Pi. The engine took 0.000{nbsp}ms. The whole request took under 0.1{nbsp}ms.",
            ),
        ]:
            self.assertEqual(self.under_step(note), shown)
            self.assertIn(f"under 0.1{nbsp}ms.", self.under_step(note))

    def test_other_times_keep_their_digits(self):
        nbsp = " "
        for note in [
            f"Answered by your browser. The engine took 0.1{nbsp}ms. The whole run took 0.4{nbsp}ms.",
            f"Answered by your browser. The engine took 10.0{nbsp}ms. The whole run took 100.0{nbsp}ms.",
            f"Answered by the Raspberry Pi. The engine took 0.412{nbsp}ms. The whole request took 182.4{nbsp}ms.",
            f"Answered by the Raspberry Pi. The engine took 0.040{nbsp}ms. The whole request took 20.0{nbsp}ms.",
            f"Answered by the Raspberry Pi. The whole request took 1.0{nbsp}ms.",
        ]:
            self.assertEqual(self.under_step(note), note)

    def test_the_line_below_each_answer_goes_through_under_step(self):
        # show() writes the note of both "Run in your browser" and "Run on the Raspberry Pi".
        self.assertIn("    source.textContent = underStep(note);\n", SITE_JS)
        self.assertEqual(SITE_JS.count("underStep("), 2)
        self.assertEqual(SITE_JS.count("textContent = note"), 0)


class ChartOpensAtTheNewestMergeTest(unittest.TestCase):
    def test_the_box_scrolls_to_its_end_each_time_that_the_chart_is_drawn(self):
        figure = function("chartFigure")
        self.assertIn(
            "      if (space !== drawn) {\n"
            "        drawn = space;\n"
            "        holder.replaceChildren(...chart(merges, space));\n"
            "        // The newest merge is on the right, so the box opens at its end.\n"
            "        holder.scrollLeft = holder.scrollWidth;\n"
            "      }\n",
            figure,
        )
        # The page draws the chart on load, after the chart is in the page, so the box has its width.
        loaded = SITE_JS[SITE_JS.index('Promise.all([load("journey.json"), load("challenges.json")])') :]
        self.assertLess(loaded.index("body.replaceChildren(\n        figure,"), loaded.index("      draw();\n"))

    def test_a_visible_line_says_that_the_chart_scrolls_sideways(self):
        figure = function("chartFigure")
        self.assertIn(
            '"Scroll the chart sideways: it opens at the newest merge, and the older merges are on its left.",', figure
        )
        self.assertIn("sideways.hidden = holder.scrollWidth <= holder.clientWidth;", figure)
        # The line is under the box and above the text of the chart.
        self.assertIn("figure.append(holder, sideways, caption);", figure)
        self.assertIn("margin-top: 8px;", css_rule(".chart > .hint"))

    def test_the_border_is_on_the_box_so_the_box_has_its_whole_border(self):
        self.assertNotIn("border", css_rule(".chart svg"))
        box = css_rule(".chart .scroll")
        for part in ["border: 1px solid var(--line);", "border-radius: 8px;", "background: var(--box);"]:
            self.assertIn(part, box)


class LargeDiamondTest(unittest.TestCase):
    def test_a_diamond_is_12_pixels_high_at_each_step(self):
        body = function("chart")
        self.assertIn("const DIAMOND_HALF_HEIGHT = 6;", SITE_JS)
        self.assertIn("const h = fixed(DIAMOND_HALF_HEIGHT);", body)
        self.assertIn("m0 -${h}l${d} ${h}l-${d} ${h}l-${d} -${h}z", body)

    def test_the_diamond_is_larger_than_a_circle_and_keeps_the_gap_at_each_step(self):
        # The circle has the default line of 1 pixel: no rule of site.css sets its width.
        self.assertNotIn("stroke-width", css_rule(".chart .flat"))
        for step in [6, 7.3, 9, 14, 40, 582]:
            half = min(6, (step - 2) / 2)
            circle = 2 * min(2.5, half) + 1
            diamond_high = 2 * 6
            self.assertGreaterEqual(diamond_high, 2 * circle, step)
            self.assertGreaterEqual(step - 2 * half, 2, step)

    def test_the_text_under_the_chart_calls_the_diamond_large_and_the_circle_small(self):
        self.assertIn(
            '"◆ A large full diamond is a merge that raised the score. ○ A small open circle is a merge that did not. " +',
            function("chartFigure"),
        )


class GapTest(unittest.TestCase):
    def test_the_hint_line_has_a_gap_of_8_pixels_below_the_buttons(self):
        self.assertIn('<p class="buttons">', INDEX_HTML)
        buttons = INDEX_HTML.index('<p class="buttons">')
        self.assertTrue(INDEX_HTML[INDEX_HTML.index("</p>\n", buttons) + 5 :].startswith('<p class="hint">'))
        self.assertEqual(css_rule(".buttons + .hint"), ".buttons + .hint {\n  margin-top: 8px;\n}")

    def test_the_links_of_the_header_have_the_gap_of_its_paragraphs_when_they_wrap(self):
        self.assertIn("margin-top: 8px;", css_rule("header p"))
        first = SITE_CSS.index("\n.links {\n")
        self.assertEqual(css_rule(".links", first + 1), ".links {\n  row-gap: 8px;\n}")

    def test_the_lead_wraps_each_line_as_far_as_it_fits(self):
        self.assertIn("text-wrap: wrap;", css_rule(".lead"))


class PiRunTest(unittest.TestCase):
    def test_a_run_on_the_pi_hides_the_comparison_of_a_browser_run(self):
        start = SITE_JS.index("async function ask(")
        ask = SITE_JS[start:SITE_JS.index("\n}\n", start)]
        self.assertIn('document.getElementById("compare").hidden = true;', ask)
        # It hides the panel before it waits for the Pi, so an old comparison never stays next to a new answer.
        self.assertLess(ask.index('getElementById("compare").hidden = true'), ask.index("await askPi("))

    def test_a_run_on_the_pi_compares_with_sqlite_on_the_pi(self):
        self.assertIn('const PI_SQLITE_URL = ON_PI ? "/sqlite/query" : `https://${PI_HOST}/sqlite/query`;', SITE_JS)
        start = SITE_JS.index("async function ask(")
        ask = SITE_JS[start:SITE_JS.index("\n}\n", start)]
        self.assertIn("askPi(PI_SQLITE_URL, sql.value)", ask)
        self.assertIn("comparePi(sql.value, reply, sqliteReply);", ask)
        start = SITE_JS.index("function comparePi(")
        pi = SITE_JS[start:SITE_JS.index("\n}\n", start)]
        # When SQLite on the Pi does not answer, the answer of lekha stays and the line says why.
        self.assertIn("SQLite on the Raspberry Pi did not answer: ${sqliteReply.reason}.", pi)
        # The Pi times are the text of Server-Timing, with its 3 decimals.
        self.assertIn("aText: `${reply.engine}\u00a0ms`, bText: `${sqliteReply.engine}\u00a0ms`", pi)
        # Python in front of SQLite adds a fixed time, so a short script gets no speed comparison.
        self.assertIn("const PI_MIN_MS = 5;", SITE_JS)
        self.assertIn("Math.max(a, b) < PI_MIN_MS", pi)
        # No speed comparison when SQLite gives an error.
        self.assertIn("const timed = a !== null && b !== null && sqliteReply.answer.ok;", pi)
        # The answer of lekha shows before the page waits for SQLite.
        self.assertLess(ask.index("show(reply.answer"), ask.index("await sqliteAsked"))


if __name__ == "__main__":
    unittest.main()
