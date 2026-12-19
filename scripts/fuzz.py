#!/usr/bin/env python3
"""Mutates real-world HDL files and checks that huddle neither changes their
code nor needs a second pass.

Each corpus file gets one mutation of each kind, at random places outside
strings, comments, directives and line continuations:

  comments    line and block comments at the end of lines and between tokens
  layout      lines joined, lines split between tokens, blank lines, tabs
  breaks      block comments just before or just after a line break

A file counts as a failure if huddle reports an internal error for it (the
output would have changed its code, or huddle panicked), or if formatting
the output again changes it. The mutated input of each failure is saved,
so it can be reduced and turned into a test case.

The corpus is the one scripts/corpus.sh clones; run that first.

Usage: scripts/fuzz.py [--seed N] [--width W]... [--out DIR]
Exits with 1 if there is any failure.
"""

import argparse
import concurrent.futures
import os
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CORPUS = Path(os.environ.get("HUDDLE_CORPUS", Path.home() / ".cache/huddle-corpus"))
EXTENSIONS = {".v", ".vh", ".sv", ".svh", ".vhd", ".vhdl"}
# Mutations per file and kind.
MUTATIONS = 8


def mutable_lines(lines):
    """Indexes of lines that hold only code: no string, comment, directive or
    line continuation, and not inside a block comment."""
    out = []
    in_block = False
    for i, line in enumerate(lines):
        if in_block or any(m in line for m in ('"', "//", "--", "/*", "*/", "`", "\\")):
            # Track block comments through the lines that are left alone.
            for m in re.finditer(r"/\*|\*/", line):
                in_block = m.group() == "/*"
            continue
        if line.strip():
            out.append(i)
    return out


def gaps(line):
    """Offsets of single spaces between two non-space characters."""
    return [m.start() for m in re.finditer(r"(?<=\S) (?=\S)", line)]


def mutate_comments(line, rng, vhdl):
    lc = "--" if vhdl else "//"
    r = rng.random()
    if r < 0.4:
        return line + f" {lc} fz"
    sp = gaps(line)
    if not sp:
        return line
    k = rng.choice(sp)
    if r < 0.7:
        return line[:k] + " /* fz */" + line[k:]
    return line[:k] + f" {lc} fz\n" + line[k + 1 :]


def mutate_layout(line, next_line, rng):
    """Returns the replacement for `line` and whether it absorbed `next_line`."""
    r = rng.random()
    if r < 0.35 and next_line is not None:
        return line.rstrip() + " " + next_line.lstrip(), True
    if r < 0.7:
        sp = gaps(line)
        if sp:
            k = rng.choice(sp)
            return line[:k] + "\n" + line[k + 1 :], False
        return line, False
    if r < 0.85:
        return line + "\n\n\n", False
    return line.replace(" ", "\t", 1), False


def mutate_breaks(line, rng):
    sp = gaps(line)
    if not sp:
        return line
    k = rng.choice(sp)
    r = rng.random()
    if r < 0.4:
        return line[:k] + "\n/* fz */ " + line[k + 1 :]
    if r < 0.8:
        return line[:k] + " /* fz */\n" + line[k + 1 :]
    return line[:k] + " /* fz */ " + line[k + 1 :]


def mutate(src, kind, rng, vhdl):
    lines = src.split("\n")
    candidates = mutable_lines(lines)
    if not candidates:
        return src
    chosen = sorted(set(rng.choice(candidates) for _ in range(MUTATIONS)), reverse=True)
    for i in chosen:
        if kind == "comments":
            lines[i] = mutate_comments(lines[i], rng, vhdl)
        elif kind == "layout":
            # Join only with a following line that is itself plain code.
            nxt = lines[i + 1] if i + 1 in candidates else None
            lines[i], joined = mutate_layout(lines[i], nxt, rng)
            if joined:
                del lines[i + 1]
        else:
            lines[i] = mutate_breaks(lines[i], rng)
    return "\n".join(lines)


def run(binary, config, path, text):
    p = subprocess.run(
        [binary, "-q", "--config", config, "--stdin-filepath", str(path)],
        input=text,
        capture_output=True,
    )
    return p.returncode, p.stdout, p.stderr.decode(errors="replace")


def check(binary, config, path, text):
    """Returns None if huddle handles `text` correctly, or why not."""
    code, out, err = run(binary, config, path, text)
    if code != 0:
        if "internal error" in err or "panicked" in err or code not in (1, 2):
            return "internal error: " + err.strip().splitlines()[-1]
        # The mutation made input huddle cannot read, such as a stray
        # character in a file that does not lex to begin with.
        return None
    code, again, err = run(binary, config, path, out)
    if code != 0:
        return "output fails to format: " + err.strip().splitlines()[-1]
    if again != out:
        return "second pass changes the output"
    return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--width", type=int, action="append", help="max_width to test (repeatable; default 20, 40, 100)")
    ap.add_argument("--out", type=Path, default=Path(tempfile.gettempdir()) / "huddle-fuzz")
    args = ap.parse_args()
    widths = args.width or [20, 40, 100]

    files = sorted(p for p in CORPUS.rglob("*") if p.suffix in EXTENSIONS and ".git" not in p.parts)
    if not files:
        sys.exit(f"no corpus in {CORPUS}; run scripts/corpus.sh first")
    subprocess.run(["cargo", "build", "--release", "-q"], cwd=ROOT, check=True)
    binary = str(ROOT / "target/release/huddle")
    args.out.mkdir(parents=True, exist_ok=True)

    jobs = []
    for width in widths:
        config = args.out / f"width{width}.toml"
        config.write_text(f"max_width = {width}\n")
        for kind in ("comments", "layout", "breaks"):
            for n, path in enumerate(files):
                # A seed per job, so results do not depend on scheduling.
                rng = random.Random(f"{args.seed}:{width}:{kind}:{n}")
                src = path.read_text(encoding="latin-1")
                text = mutate(src, kind, rng, path.suffix in (".vhd", ".vhdl")).encode("latin-1")
                jobs.append((width, kind, path, config, text))

    failures = 0
    with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool:
        results = pool.map(lambda j: check(binary, str(j[3]), j[2], j[4]), jobs)
        for (width, kind, path, _, text), why in zip(jobs, results):
            if why is None:
                continue
            failures += 1
            saved = args.out / f"{kind}-w{width}-{path.name}"
            saved.write_bytes(text)
            print(f"{path.relative_to(CORPUS)} ({kind}, width {width}): {why}\n  input saved to {saved}")
    print(f"seed {args.seed}: {len(jobs)} mutated files, {failures} failures")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
