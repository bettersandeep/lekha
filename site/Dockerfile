# The image for the site build: the image of the build checks, plus the wasm target, git and python3.
# build.sh runs make_journey.py, which needs python3 and git. The base image (rust:1.96.1-slim) has neither.
# Build it one time, with a network. It downloads the Rust standard library for wasm32-unknown-unknown
# and the two Debian packages:
#   docker build -t lekha-wasm:1.96.1 - < site/Dockerfile
FROM yantra-rust:1.96.1
RUN rustup target add wasm32-unknown-unknown
RUN apt-get update && apt-get install -y --no-install-recommends git python3 && rm -rf /var/lib/apt/lists/*
