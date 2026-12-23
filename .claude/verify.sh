#!/bin/sh
# Fast, offline check for the whole project.
set -e
cd "$(dirname "$0")/.."
cargo fmt --check
cargo clippy --offline --quiet --all-targets -- -D warnings
cargo test --offline --quiet
