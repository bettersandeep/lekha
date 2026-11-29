#!/bin/sh
# Builds the folder site/dist, which is ready to publish.
# Needs cargo with the target wasm32-unknown-unknown.
# Needs score-map.svg and score.json, which make_map.py writes. README.md has the commands.
# Needs python3 and git: make_journey.py reads the history of the checkout and writes journey.json.
# The image of site/Dockerfile has both.
set -eu
cd "$(dirname "$0")"
python3 make_journey.py
cargo build --manifest-path wasm/Cargo.toml --release --locked --target wasm32-unknown-unknown
rm -rf dist
mkdir dist
cp index.html site.css site.js score-map.svg score.json journey.json challenges.json dist/
cp wasm/target/wasm32-unknown-unknown/release/lekha_wasm.wasm dist/lekha.wasm
