#!/usr/bin/env bash
# Formats real-world HDL projects under several configs and checks that
# huddle neither changes their code nor needs a second pass.
#
# The projects are cloned once, at fixed commits, into $HUDDLE_CORPUS
# (default ~/.cache/huddle-corpus). For each config, a fresh copy of every
# project is formatted in place, then checked with --check.
#
# A file counts as a failure if huddle reports an internal error for it
# (the output would have changed its code, or huddle panicked), or if
# formatting it a second time changes it. Files that do not lex are
# listed but are not failures; the corpus has a few.
#
# Usage: scripts/corpus.sh
# Exits with 1 if any config has a failure.

set -euo pipefail

cd "$(dirname "$0")/.."
corpus=${HUDDLE_CORPUS:-$HOME/.cache/huddle-corpus}

projects=(
    "ibex https://github.com/lowRISC/ibex 71e3fedfa3b7d244e871606832eeddeb0f243551"
    "picorv32 https://github.com/YosysHQ/picorv32 ef203c2b0a3fb793280f5114941416c425c5b461"
    "verilog-axi https://github.com/alexforencich/verilog-axi 516bd5dadc3365b7f9e225d2af8fe0b8d804fe53"
    "neorv32 https://github.com/stnolting/neorv32 f79c0b668b6a6fb737e34e0da23851ddf12118a2"
    "open-logic https://github.com/open-logic/open-logic 5136eedce163fb23fecb647d7a00fc6861e4d6d0"
)

# Each config is a name and the contents of its huddle.toml.
configs=(
    "default|"
    "no-blank-lines|blank_lines_upper_bound = 0"
    "two-blank-lines|blank_lines_upper_bound = 2"
    "no-align|align = false
align_trailing_comments = false"
    "narrow|max_width = 40"
    "auto-lists|port_list = \"auto\"
instance_connections = \"auto\"
max_width = 80"
    "misc|indent_width = 4
trailing_comment_spaces = 1
spaces_in_index_arithmetic = true
v_files = \"systemverilog\"
[vhdl]
keyword_case = \"upper\""
)

mkdir -p "$corpus"
for p in "${projects[@]}"; do
    read -r name url rev <<<"$p"
    if [ ! -d "$corpus/$name" ]; then
        echo "cloning $name at $rev"
        git init -q "$corpus/$name"
        git -C "$corpus/$name" fetch -q --depth 1 "$url" "$rev"
        git -C "$corpus/$name" checkout -q FETCH_HEAD
    fi
done

cargo build --release -q
bin=$PWD/target/release/huddle
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
for c in "${configs[@]}"; do
    cname=${c%%|*}
    printf '%s\n' "${c#*|}" >"$work/huddle.toml"
    rm -rf "$work/src"
    mkdir "$work/src"
    for p in "${projects[@]}"; do
        read -r name _ _ <<<"$p"
        rsync -a --exclude .git "$corpus/$name/" "$work/src/$name/"
    done
    files=$(find "$work/src" \( -name '*.v' -o -name '*.vh' -o -name '*.sv' -o -name '*.svh' \
        -o -name '*.vhd' -o -name '*.vhdl' \) | wc -l | tr -d ' ')

    "$bin" -q --config "$work/huddle.toml" "$work/src" 2>"$work/first.err" || true
    "$bin" -q --check -l --config "$work/huddle.toml" "$work/src" >"$work/second.out" 2>/dev/null || true

    internal=$(grep -c 'internal error' "$work/first.err" || true)
    unlexed=$(grep -v 'internal error' "$work/first.err" | grep -c '^error' || true)
    unstable=$(grep -c . "$work/second.out" || true)
    echo "$cname: files=$files internal_errors=$internal unstable=$unstable did_not_lex=$unlexed"
    grep -v 'internal error' "$work/first.err" | grep '^error' | sed -e 's|^error: ||' -e "s|$work/src/|  did not lex: |" || true
    grep 'internal error' "$work/first.err" | sed -e 's|^error: ||' -e "s|$work/src/|  FAIL: |" || true
    sed "s|$work/src/|  FAIL unstable: |" "$work/second.out"
    if [ "$internal" -gt 0 ] || [ "$unstable" -gt 0 ]; then
        failed=1
    fi
done
exit $failed
