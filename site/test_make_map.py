"""The test of make_map.py. Run: python3 -m unittest discover -s site -p 'test_*.py'"""

import unittest

from make_map import COLUMNS, render


class MakeMapTest(unittest.TestCase):
    def test_one_square_for_each_record(self):
        marks = ["P"] * COLUMNS + ["F", "P", "F"]
        text = "".join(f"a.test\t{i}\t{mark}\n" for i, mark in enumerate(marks))
        svg, score = render(text + "b.test\t1\tP\n", "abc")
        self.assertEqual(
            score,
            {
                "file": "a.test, b.test",
                "files": 2,
                "passed": COLUMNS + 2,
                "applicable": COLUMNS + 4,
                "generated_from_commit": "abc",
            },
        )
        self.assertIn(f"lekha: {COLUMNS + 2} of {COLUMNS + 4} records pass, in 2 test files", svg)
        # The first row is full. The second row has 4 squares, and squares 0 and 2 of it fail.
        self.assertIn('d="M0 0h630v5H0zM0 5h20v5h-20z"', svg)
        self.assertIn('d="M0 5h5v5h-5zM10 5h5v5h-5z"', svg)
        self.assertEqual(render(text + "b.test\t1\tP\n", "abc")[0], svg)

    def test_the_title_of_the_map_says_records_and_gives_the_number_of_files(self):
        svg, score = render("a.test\t1\tP\na.test\t2\tF\n", "abc")
        self.assertEqual(score["files"], 1)
        self.assertIn("<title>lekha: 1 of 2 records pass, in 1 test file</title>", svg)
        self.assertNotIn("quer", svg)
        # The title ends left of the legend, with 47 files. An estimate: 0.6em for each character of the 14px text.
        many = "".join(f"t{i}.test\t1\tP\n" for i in range(47)) * 200
        title = render(many, "abc")[0].split("<title>", 1)[1].split("</title>", 1)[0]
        self.assertEqual(title, "lekha: 9,400 of 9,400 records pass, in 47 test files")
        self.assertLessEqual(10 + 0.6 * 14 * len(title), COLUMNS * 5 + 20 - 10 - 112)

    def test_fails_on_a_line_that_it_does_not_understand(self):
        for text in ["", "a.test\t1\n", "a.test\t1\tX\n", "a.test\t1\tP\textra\n"]:
            with self.assertRaises((ValueError, KeyError), msg=repr(text)):
                render(text, "abc")


if __name__ == "__main__":
    unittest.main()
