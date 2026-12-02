#!/bin/sh
# Builds the folder site/dist, which is ready to publish.
# Needs cargo with the target wasm32-unknown-unknown.
# Needs score-map.svg and score.json, which make_map.py writes. README.md has the commands.
# Needs python3 and git: make_journey.py reads the history of the checkout and writes journey.json.
# The image of site/Dockerfile has both.
set -eu
cd "$(dirname "$0")"
# A journey.json of an earlier build is not the history of this checkout.
rm -f journey.json
# make_journey.py ends with status 3 when the history has no merge of a pull request.
# A shallow clone of a commit that is not such a merge is that case. It does not stop the build:
# the page goes out with no journey.json, and its section says that the history did not load.
# Each other error of make_journey.py stops the build.
status=0
python3 make_journey.py || status=$?
if [ "$status" -eq 3 ]; then
  echo "build.sh: no journey.json. The page will say that the history did not load." >&2
elif [ "$status" -ne 0 ]; then
  exit "$status"
fi
# make_fullsuite.py reads tests/slt/fullsuite.txt and writes fullsuite.json, the score on SQLite's whole suite.
# Each error of it stops the build: the score line needs the file.
rm -f fullsuite.json
python3 make_fullsuite.py
cargo build --manifest-path wasm/Cargo.toml --release --locked --target wasm32-unknown-unknown
rm -rf dist
mkdir dist
cp index.html site.css site.js score-map.svg score.json fullsuite.json challenges.json dist/
if [ -f journey.json ]; then
  cp journey.json dist/
fi
cp wasm/target/wasm32-unknown-unknown/release/lekha_wasm.wasm dist/lekha.wasm
# Real SQLite for the comparison on the page: vendor/sql.js/README.md has the version and the sums.
if [ -d vendor/sql.js ]; then
  mkdir -p dist/vendor/sql.js
  cp vendor/sql.js/sql-wasm.js vendor/sql.js/sql-wasm.wasm dist/vendor/sql.js/
fi
