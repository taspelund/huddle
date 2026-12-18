#!/usr/bin/env bash
# Runs every check on the current code, stopping at the first that fails:
#
#   1. cargo test, in release mode
#   2. cargo clippy, with warnings as errors
#   3. scripts/corpus.sh, which clones the corpus the first time
#   4. every invariant on the corpus
#   5. scripts/fuzz.py
#   6. the benchmarks, compared with the baseline "check"
#
# The first run saves the baseline; later runs fail if anything is more
# than 25% slower than it, or if the corpus has more files kept as written
# or more overlong lines. After a deliberate change, save a new baseline
# with `cargo bench -- --save-baseline check`.
#
# Usage: scripts/check.sh [--quick]
#   --quick  runs only steps 1 and 2 (about half a minute).

set -euo pipefail
cd "$(dirname "$0")/.."

step() {
    printf '\n== %s\n' "$*"
}

step "tests"
cargo test --release -q

step "clippy"
cargo clippy --release --all-targets -q -- -D warnings

if [ "${1:-}" = "--quick" ]; then
    exit 0
fi

step "corpus"
scripts/corpus.sh

step "invariants on the corpus"
cargo test --release -q --test invariants -- --ignored

step "fuzz"
scripts/fuzz.py

step "benchmarks"
if [ -f target/hdlfmt-bench/check.toml ]; then
    cargo bench -q --bench format -- --baseline check --check
else
    cargo bench -q --bench format -- --save-baseline check
fi
