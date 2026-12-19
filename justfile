# Run `just` to list the recipes.

[private]
default:
    @just --list

# Run every check: tests, clippy, corpus, corpus invariants, fuzz and benchmarks
check:
    scripts/check.sh

# Run only the tests and clippy
quick:
    scripts/check.sh --quick

# Run the tests, in release mode as check.sh does
test *args:
    cargo test --release {{args}}

# Format the real-world corpus under several configs (clones it the first time)
corpus:
    scripts/corpus.sh

# Check every invariant on the corpus
invariants:
    cargo test --release --test invariants -- --ignored

# Fuzz with mutated corpus files, e.g. `just fuzz --seed 7 --width 40`
fuzz *args:
    scripts/fuzz.py {{args}}

# Run the benchmarks; pass a filter, --baseline NAME --check or --save-baseline NAME
bench *args:
    cargo bench --bench format -- {{args}}

# Compare huddle with Verible, slang-format and VSG, e.g. `just compete compete/ibex`
compete filter="compete":
    cargo bench --bench format -- {{filter}}
