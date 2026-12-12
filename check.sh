#!/bin/sh
# Everything a change must pass.
set -e
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
