"""The test of build.sh. Run: python3 -m unittest discover -s site -p 'test_*.py'

It runs the real build.sh in a temporary folder, with sh.
It uses no network, no git program and no cargo: a small shell script is in the place of python3,
and one is in the place of cargo. So the test fixes what build.sh does with the exit status of make_journey.py.
"""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from make_journey import NO_MERGES

SITE = Path(__file__).parent
# The files that build.sh copies to dist/ and that are in the folder before the build.
INPUTS = ["index.html", "site.css", "site.js", "score-map.svg", "score.json", "challenges.json"]
WASM = "wasm/target/wasm32-unknown-unknown/release/lekha_wasm.wasm"

# In the place of python3: it writes journey.json when the status is 0, as make_journey.py does,
# and fullsuite.json when FAKE_SUITE_STATUS is 0, as make_fullsuite.py does.
FAKE_PYTHON3 = """#!/bin/sh
if [ "$1" = make_fullsuite.py ]; then
  [ "$FAKE_SUITE_STATUS" -ne 0 ] || echo suite > fullsuite.json
  exit "$FAKE_SUITE_STATUS"
fi
[ "$1" = make_journey.py ] || { echo "fake python3: not make_journey.py: $*" >&2; exit 99; }
[ "$FAKE_STATUS" -ne 0 ] || echo new > journey.json
exit "$FAKE_STATUS"
"""
# In the place of cargo: it writes the file that the real build writes.
FAKE_CARGO = f"""#!/bin/sh
mkdir -p "$(dirname {WASM})" && echo wasm > {WASM}
"""


def build(status, stale=False, suite_status=0):
    """Runs build.sh with a make_journey.py that ends with `status`, and a make_fullsuite.py that ends with `suite_status`.

    With `stale`, a journey.json and a fullsuite.json of an earlier build are in the folder.
    Returns the exit status of build.sh, its stderr, and the content of each file of dist/ by name.
    """
    with tempfile.TemporaryDirectory() as folder:
        site, programs = Path(folder) / "site", Path(folder) / "bin"
        site.mkdir()
        programs.mkdir()
        shutil.copy(SITE / "build.sh", site / "build.sh")
        for name in INPUTS:
            (site / name).write_text(name + "\n", encoding="utf-8")
        if stale:
            (site / "journey.json").write_text("stale\n", encoding="utf-8")
            (site / "fullsuite.json").write_text("stale\n", encoding="utf-8")
        for name, text in [("python3", FAKE_PYTHON3), ("cargo", FAKE_CARGO)]:
            (programs / name).write_text(text, encoding="utf-8")
            (programs / name).chmod(0o755)
        environment = dict(
            os.environ,
            PATH=f"{programs}{os.pathsep}{os.environ['PATH']}",
            FAKE_STATUS=str(status),
            FAKE_SUITE_STATUS=str(suite_status),
        )
        done = subprocess.run(["sh", str(site / "build.sh")], env=environment, capture_output=True, text=True)
        dist = site / "dist"
        files = {file.name: file.read_text(encoding="utf-8") for file in dist.iterdir()} if dist.is_dir() else {}
        return done.returncode, done.stderr, files


class BuildTest(unittest.TestCase):
    def test_build_sh_knows_the_status_of_no_merges(self):
        # build.sh has the number as text. It must be the number of make_journey.py.
        self.assertIn(f'[ "$status" -eq {NO_MERGES} ]', (SITE / "build.sh").read_text(encoding="utf-8"))

    def test_a_journey_goes_to_dist(self):
        status, stderr, files = build(0)
        self.assertEqual(status, 0, stderr)
        self.assertEqual(sorted(files), sorted(INPUTS + ["journey.json", "fullsuite.json", "lekha.wasm"]))
        self.assertEqual(files["journey.json"], "new\n")

    def test_the_score_of_the_whole_suite_goes_to_dist(self):
        status, stderr, files = build(0, stale=True)
        self.assertEqual(status, 0, stderr)
        self.assertEqual(files["fullsuite.json"], "suite\n")

    def test_an_error_of_make_fullsuite_stops_the_build(self):
        # The score line needs fullsuite.json, and one of an earlier build is not the score of this checkout.
        for stale in [False, True]:
            status, _, files = build(0, stale, suite_status=1)
            self.assertEqual(status, 1)
            self.assertEqual(files, {})

    def test_a_history_with_no_merge_does_not_stop_the_build(self):
        # A shallow clone of a commit that is not a merge of a pull request: the page still goes out.
        status, stderr, files = build(NO_MERGES)
        self.assertEqual(status, 0, stderr)
        self.assertEqual(sorted(files), sorted(INPUTS + ["fullsuite.json", "lekha.wasm"]))
        self.assertIn("no journey.json", stderr)

    def test_a_journey_of_an_earlier_build_does_not_go_to_dist(self):
        status, stderr, files = build(NO_MERGES, stale=True)
        self.assertEqual(status, 0, stderr)
        self.assertNotIn("journey.json", files)

    def test_each_other_error_of_make_journey_stops_the_build(self):
        for stale in [False, True]:
            status, _, files = build(1, stale)
            self.assertEqual(status, 1)
            self.assertEqual(files, {})


if __name__ == "__main__":
    unittest.main()
