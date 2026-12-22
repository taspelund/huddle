# huddle

A SystemVerilog, Verilog and VHDL formatter written from scratch in Rust,
built on the "pretty expressive" printer of Porncharoenwase, Pombrio and
Torlak ([paper](https://arxiv.org/abs/2310.01530)), the approach
[apfmt](https://spirali.github.io/blog/apfmt/) uses for Rust.

Instead of deciding line breaks greedily from left to right, huddle
describes every layout it considers as a small Doc DAG and lets a resolver
pick the cheapest one: no overflow first, then the fewest lines, then style
preferences. Each output is checked to contain exactly the tokens and
comments of the input; if it does not, the file is left alone.

The crate is `huddle-fmt`, and it installs the `huddle` command.

```
cargo install huddle-fmt    # or `cargo install --path .` from a checkout
huddle rtl/ tb/             # format in place (honors .gitignore and `exclude`)
huddle --check .            # show diffs of unformatted files, exit 1 if any
huddle --check -l .         # list unformatted files instead
huddle < in.sv > out.sv     # stdin to stdout
huddle --stdin-filepath rtl/top.sv < rtl/top.sv   # config and language from the path
```

## Configuration

huddle reads the nearest `huddle.toml` or `.huddle.toml` above each file.
Omitted keys take these defaults; unknown keys are errors.
`huddle --print-config [path]` shows the effective config.

```toml
max_width = 100                  # lines longer than this count as overflow
indent_width = 2                 # continuation lines get two levels
blank_lines_upper_bound = 1
port_list = "vertical"           # module/entity ports: "vertical" or "auto"
instance_connections = "vertical"  # instance/port map connections: "vertical" or "auto"
align = true                     # ports, declarations, connections, case items, assignment runs
align_trailing_comments = true
trailing_comment_spaces = 2
spaces_in_index_arithmetic = false # [W-1:0] rather than [W - 1:0]
v_files = "verilog-2005"         # keywords for .v/.vh: "verilog-2005" or "systemverilog"
exclude = ["vendor/**"]          # globs relative to this file, skipped by directory walks

[vhdl]
keyword_case = "preserve"        # "preserve", "lower" or "upper"
```

### Helix

```toml
[[language]]
name = "verilog"
formatter = { command = "huddle", args = ["--stdin-filepath", "%{buffer_name}"] }
auto-format = true
```

The same entry works for `systemverilog` and `vhdl`.

## How it works

1. **Lex.** A lossless lexer attaches comments, compiler directives and
   attributes to tokens as trivia, so the parser never sees them.
2. **Build the Doc.** A recursive-descent parser turns each construct into
   Doc nodes that list its possible layouts. It decides nothing about line
   breaks unless a style rule demands one.
3. **Resolve.** For each Doc node and start position the resolver keeps only
   the Pareto frontier of layouts over (cost, end column of the last line).
   Cost is (forced breaks, overflow, line cost): forced breaks counts the
   line breaks that line comments and multi-line text force inside a `Flat`
   node, overflow counts the columns past the page width plus 20 for each
   overflowing line, and line cost counts lines plus penalties in half
   lines.
4. **Align trailing comments**, after the layout is fixed.
5. **Check** that re-lexing the output gives the input's tokens and comments.

The Doc language has the paper's text, line break, concatenation, choice,
nesting and alignment, plus apfmt's extensions: `Flat` (a constraint, not a
filter), `Cost`, `KeepTogether` (charges for breaking inside an operand, so
outer structures break first), `IgnoreOverflow` (for trailing comments),
and a lazy `EndLine` after line comments, so that a comment at the end of a
one-line statement does not force the statement apart.

Columns are aligned while the Doc is built: the cells of neighboring rows
(ports, declarations, named connections, case items, runs of assignments)
are padded to common widths. Each padded row is a choice between the
padded row and the plain one, so a row drops its padding when the padding
would make it overflow.

Constructs the parser does not support are copied as written with only
their indentation changed, and reported:

```
warning: rtl/top.sv: line 120: kept as written (unsupported syntax, stopped at `property` on line 121)
```

So are constructs that hold only part of an `` `ifdef `` group, such as an
`if` whose body is one statement in each branch. Formatting them as one
stream would show the branches as if they ran one after another.

`--strict` turns these warnings into errors.

## Status

Experimental. Tested on 817 SystemVerilog/Verilog files (Ibex, picorv32,
verilog-axi) and 352 VHDL files (neorv32, Open Logic) under seven configs: no
file changes its tokens, and formatting the output again changes nothing.
`scripts/corpus.sh` runs this check.

Known limitations:

- Preprocessor directives are trivia. Code in every `` `ifdef `` branch is
  parsed as if it were one stream, and a construct that only makes sense
  per branch is kept as written, up to its `` `endif ``.
- Macros used in place of syntax, such as `` `uvm_info(...) `` without a
  semicolon, are supported only where they look like calls or expressions.
- SystemVerilog assertions, covergroups, constraints, clocking blocks and
  specify blocks fall back. VHDL `block` statements, PSL and VHDL-2019
  features fall back.

## Tests

`cargo test` runs three suites:

- `tests/cases.rs`: golden cases. Each `NAME.ext`, with an optional
  `NAME.toml`, must format to `NAME.expected.ext`, and that output must not
  change when formatted again. Its warnings must match `NAME.ext.warnings`,
  or there must be none if that file is missing, so a construct that starts
  falling back fails a test. Cases are named by area: `sv_*`, `v2005_*` and
  `vhdl_*` for language features, `ws_*` for white space, `width_*` for
  line breaking, `align_*` for alignment, and `fallback_*` for code kept as
  written. `BLESS=1 cargo test --test cases` rewrites the expected files.
- `tests/invariants.rs`: rules that hold for any input, checked on every
  case under thirteen configs. Only white space changes (VHDL keyword case
  aside), a second pass changes nothing, no line ends in white space, the
  file ends in one newline, blank lines stay within the bound, keyword
  case follows the config, and CRLF input gives the same output with CRLF.
  The output depends on neither the input's spacing nor an earlier
  config. Damaged inputs never cause an internal error. Generated modules
  and architectures, built only from short names and comments, must fit
  widths 40, 60 and 100; `HUDDLE_SEED=N` tries 200 new seeds starting at
  N. `cargo test --release --test invariants -- --ignored` checks every
  property on the corpus below as well, which takes about a minute and a
  half.
- `tests/cli.rs`: the command line, from config discovery, `exclude` and
  `.gitignore` to stdin, `--check`, `--strict`, exit codes, encodings,
  symlinks and permissions.

`cargo bench` times generated inputs at three sizes each and reports how
time grows with size (it should be close to linear). If the corpus below is
cloned, it also times each project and counts files with code kept as
written and lines whose code runs past the width. `cargo bench --
--save-baseline NAME` saves the results, and `cargo bench -- --baseline
NAME --check` fails if anything got more than 25% slower, grows faster
than linearly, or formats less of the corpus than before.

`cargo bench -- compete` times huddle next to Verible
(`verible-verilog-format`), `slang-format` and VSG (`vsg`) on the corpus,
running each tool once per file as an editor would. Tools missing from
`PATH` are skipped. Times count only the files both tools format. Files
another tool cannot parse are counted and timed apart, because Verible and
slang-format return them unchanged with exit status 0. This group takes
several minutes, mostly in VSG. It doesn't run by default and isn't saved
in baselines.

`scripts/check.sh` runs everything: tests, clippy with warnings as errors,
`corpus.sh`, the invariants on the corpus, `fuzz.py`, and the benchmarks
against a saved baseline. It takes a few minutes; `--quick` runs only the
tests and clippy.

The justfile wraps all of these; run `just` to list its recipes, such as
`just check`, `just quick`, `just fuzz` and `just compete`.

`scripts/corpus.sh` clones the projects above at fixed commits (once, into
`~/.cache/huddle-corpus`), formats them under several configs, and fails if
any file's code would change or a second pass changes it. It takes about
half a minute after the first clone.

`scripts/fuzz.py [--seed N]` then adds comments, line breaks, blank lines and
tabs at random places in each of those files and runs the same check at
widths 20, 40 and 100. It takes about a minute, and saves the input of each
failure so it can be reduced to a test case.

## License

BSD 3-Clause; see [LICENSE](LICENSE).
