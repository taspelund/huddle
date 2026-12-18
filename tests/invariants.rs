//! Properties that every formatted file has, whatever its contents.
//!
//! Each input in `tests/cases` is formatted under every config in
//! `configs()`, and each property in `properties!` is a test that checks
//! all of those outputs. The golden tests in `cases.rs` check what the
//! output looks like; these tests check rules that hold for any input,
//! such as "formatting twice changes nothing" and "only white space
//! changes".
//!
//! `corpus_has_every_property` checks the same properties on the projects
//! `scripts/corpus.sh` clones. It takes a minute or so, so it only runs
//! when asked for: `cargo test --release --test invariants -- --ignored`.
//!
//! The last few tests check generated and damaged inputs. The generators
//! use seeds 0 to 199; `HDLFMT_SEED=N` starts them at N instead, to try
//! inputs no earlier run has seen.

use hdlfmt::config::{Config, KeywordCase, ListStyle, VFiles, VhdlConfig};
use hdlfmt::{Error, Formatted, Lang, format};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

struct Case {
    name: String,
    lang: Lang,
    src: String,
}

/// One input formatted under one config.
struct Run {
    case: &'static Case,
    config_name: &'static str,
    config: Config,
    out: Formatted,
}

type Property = fn(&Run) -> Result<(), String>;

/// Declares each property as a test over the cases, and lists them all
/// for the corpus test, so that a new property is checked on both.
macro_rules! properties {
    ($($property:ident),* $(,)?) => {
        const PROPERTIES: &[(&str, Property)] = &[$((stringify!($property), $property)),*];
        mod on_cases {
            $(
                #[test]
                fn $property() {
                    super::check_runs(super::case_runs(), super::$property);
                }
            )*
        }
    };
}

properties!(
    formatting_the_output_again_changes_nothing,
    only_white_space_changes,
    no_line_ends_in_white_space,
    output_ends_with_exactly_one_newline,
    blank_lines_never_exceed_the_configured_bound,
    indentation_uses_no_tabs_unless_the_input_did,
    vhdl_keywords_follow_keyword_case,
    crlf_input_gives_the_same_output_with_crlf,
    output_does_not_depend_on_the_spacing_of_the_input,
    output_does_not_depend_on_an_earlier_config,
);

fn read_case(path: &Path, name: String) -> Option<Case> {
    let lang = Lang::from_path(path)?;
    let bytes = std::fs::read(path).unwrap();
    // Latin-1 files are read the way the command line reads them.
    let src = String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().into_iter().map(char::from).collect());
    Some(Case { name, lang, src })
}

fn cases() -> &'static [Case] {
    static CASES: OnceLock<Vec<Case>> = OnceLock::new();
    CASES.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
        let mut cases = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            if name.contains(".expected.") {
                continue;
            }
            cases.extend(read_case(&path, name));
        }
        cases.sort_by(|a, b| a.name.cmp(&b.name));
        assert!(!cases.is_empty(), "no inputs found in {}", dir.display());
        cases
    })
}

/// Every HDL file of the projects `scripts/corpus.sh` clones, named by
/// its path in the corpus.
fn corpus_cases() -> &'static [Case] {
    static CASES: OnceLock<Vec<Case>> = OnceLock::new();
    CASES.get_or_init(|| {
        let root = match std::env::var_os("HDLFMT_CORPUS") {
            Some(p) => PathBuf::from(p),
            None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache/hdlfmt-corpus"),
        };
        assert!(root.is_dir(), "{} not found; run scripts/corpus.sh to clone the corpus", root.display());
        let mut dirs = vec![root.clone()];
        let mut cases = Vec::new();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.file_name().is_some_and(|n| n == ".git") {
                    continue;
                }
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let name = path.strip_prefix(&root).unwrap().display().to_string();
                cases.extend(read_case(&path, name));
            }
        }
        cases.sort_by(|a, b| a.name.cmp(&b.name));
        cases
    })
}

/// The configs every input is formatted under: the defaults, the
/// narrowest width the config file allows, and each option set away from
/// its default.
fn configs() -> Vec<(&'static str, Config)> {
    let d = Config::default;
    vec![
        ("default", d()),
        ("width-20", Config { max_width: 20, ..d() }),
        ("width-40", Config { max_width: 40, ..d() }),
        ("width-200", Config { max_width: 200, ..d() }),
        ("indent-4", Config { indent_width: 4, ..d() }),
        ("indent-3", Config { indent_width: 3, ..d() }),
        ("blank-0", Config { blank_lines_upper_bound: 0, ..d() }),
        ("blank-2", Config { blank_lines_upper_bound: 2, ..d() }),
        (
            "auto-lists",
            Config { port_list: ListStyle::Auto, instance_connections: ListStyle::Auto, max_width: 80, ..d() },
        ),
        ("no-align", Config { align: false, align_trailing_comments: false, ..d() }),
        (
            "misc",
            Config {
                trailing_comment_spaces: 1,
                spaces_in_index_arithmetic: true,
                v_files: VFiles::Systemverilog,
                ..d()
            },
        ),
        ("vhdl-upper", Config { vhdl: VhdlConfig { keyword_case: KeywordCase::Upper }, ..d() }),
        ("vhdl-lower", Config { vhdl: VhdlConfig { keyword_case: KeywordCase::Lower }, ..d() }),
    ]
}

/// Formats every case under each config. A lex error skips the case when
/// `lex_errors_allowed` (the corpus has a few files that do not lex);
/// any other error fails the test.
fn format_all(cases: &'static [Case], configs: Vec<(&'static str, Config)>, lex_errors_allowed: bool) -> Vec<Run> {
    let results: Vec<Result<Option<Run>, String>> = cases
        .par_iter()
        .flat_map_iter(|case| configs.iter().map(move |(name, config)| (case, *name, config.clone())))
        .map(|(case, config_name, config)| match format(&case.src, case.lang, &config) {
            Ok(out) => Ok(Some(Run { case, config_name, config, out })),
            Err(Error::Lex { .. }) if lex_errors_allowed => Ok(None),
            Err(e) => Err(format!("{} [{config_name}]: {e}", case.name)),
        })
        .collect();
    let failures: Vec<&String> = results.iter().filter_map(|r| r.as_ref().err()).collect();
    assert!(failures.is_empty(), "formatting failed:\n{}", failures.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
    results.into_iter().filter_map(|r| r.unwrap()).collect()
}

fn case_runs() -> &'static [Run] {
    static RUNS: OnceLock<Vec<Run>> = OnceLock::new();
    RUNS.get_or_init(|| format_all(cases(), configs(), false))
}

/// Checks `property` on every run and reports every run it fails on.
fn check_runs(runs: &[Run], property: Property) {
    let failures: Vec<String> = runs
        .par_iter()
        .filter_map(|run| property(run).err().map(|e| format!("{} [{}]: {e}", run.case.name, run.config_name)))
        .collect();
    let shown: Vec<&str> = failures.iter().take(20).map(|s| s.as_str()).collect();
    assert!(failures.is_empty(), "{} failures, first {}:\n{}", failures.len(), shown.len(), shown.join("\n"));
}

#[test]
fn every_case_formats_under_every_config() {
    assert!(!case_runs().is_empty());
}

#[test]
#[ignore = "needs the corpus; run with --ignored"]
fn corpus_has_every_property() {
    let configs = configs()
        .into_iter()
        .filter(|(name, _)| ["default", "width-40", "no-align", "vhdl-upper"].contains(name))
        .collect();
    let runs = format_all(corpus_cases(), configs, true);
    let mut failed = Vec::new();
    for (name, property) in PROPERTIES {
        if let Err(panic) = std::panic::catch_unwind(|| check_runs(&runs, *property)) {
            let msg = panic.downcast_ref::<String>().cloned().unwrap_or_default();
            failed.push(format!("{name}: {msg}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// The text with all white space removed. Formatting changes only white
/// space, so this is the same before and after.
fn non_space(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn line_number(text: &str, line: &str) -> usize {
    text.lines().position(|l| std::ptr::eq(l, line)).map_or(0, |i| i + 1)
}

fn formatting_the_output_again_changes_nothing(run: &Run) -> Result<(), String> {
    let again = format(&run.out.text, run.case.lang, &run.config).map_err(|e| e.to_string())?;
    if again.text == run.out.text {
        return Ok(());
    }
    let first = run.out.text.lines().zip(again.text.lines()).position(|(a, b)| a != b);
    let line = first.unwrap_or_else(|| run.out.text.lines().count().min(again.text.lines().count()));
    Err(format!(
        "second pass differs at output line {}:\n  first:  {:?}\n  second: {:?}",
        line + 1,
        run.out.text.lines().nth(line).unwrap_or("<end>"),
        again.text.lines().nth(line).unwrap_or("<end>"),
    ))
}

fn only_white_space_changes(run: &Run) -> Result<(), String> {
    // VHDL keywords may change case; nothing else may.
    let fold = run.case.lang == Lang::Vhdl && run.config.vhdl.keyword_case != KeywordCase::Preserve;
    let (mut before, mut after) = (non_space(&run.case.src), non_space(&run.out.text));
    if fold {
        before = before.to_ascii_lowercase();
        after = after.to_ascii_lowercase();
    }
    if before == after {
        return Ok(());
    }
    let at = before.chars().zip(after.chars()).take_while(|(a, b)| a == b).count();
    let context = |s: &str| s.chars().skip(at.saturating_sub(20)).take(40).collect::<String>();
    Err(format!("text changed near {:?} -> {:?}", context(&before), context(&after)))
}

fn no_line_ends_in_white_space(run: &Run) -> Result<(), String> {
    // Code kept as written keeps its lines, so a line may end in white
    // space only if it was copied from the input that way.
    let copied = |line: &str| {
        !run.out.warnings.is_empty() && run.case.src.lines().any(|l| l.trim_start() == line.trim_start())
    };
    match run.out.text.lines().find(|l| l.ends_with([' ', '\t']) && !copied(l)) {
        Some(line) => Err(format!("line {} ends in white space: {line:?}", line_number(&run.out.text, line))),
        None => Ok(()),
    }
}

fn output_ends_with_exactly_one_newline(run: &Run) -> Result<(), String> {
    let text = &run.out.text;
    if non_space(&run.case.src).is_empty() {
        return if text.is_empty() { Ok(()) } else { Err(format!("blank input gave {text:?}")) };
    }
    if !text.ends_with('\n') {
        return Err("no newline at the end".into());
    }
    if text.ends_with("\n\n") {
        return Err("blank lines at the end".into());
    }
    if text.starts_with('\n') {
        return Err("blank lines at the start".into());
    }
    Ok(())
}

/// Each run of blank lines in `text`: how many lines it has, and the
/// first line after it without its indentation. A blank line after a line
/// that ends in `\` belongs to a directive, such as a `define body, and is
/// not counted.
fn blank_runs(text: &str) -> Vec<(usize, &str)> {
    let mut runs = Vec::new();
    let mut blank = 0;
    let mut continued = false;
    for line in text.lines() {
        let in_directive = std::mem::replace(&mut continued, line.trim_end().ends_with('\\'));
        if line.trim().is_empty() && !in_directive {
            blank += 1;
        } else {
            if blank > 0 {
                runs.push((blank, line.trim_start()));
            }
            blank = 0;
        }
    }
    runs
}

fn blank_lines_never_exceed_the_configured_bound(run: &Run) -> Result<(), String> {
    // Code kept as written keeps its blank lines, so a longer run is
    // allowed only if the input has the same run before the same line.
    let input_runs = blank_runs(&run.case.src);
    let bound = run.config.blank_lines_upper_bound;
    for (blank, next) in blank_runs(&run.out.text) {
        let copied = !run.out.warnings.is_empty() && input_runs.contains(&(blank, next));
        if blank > bound && !copied {
            return Err(format!("{blank} blank lines in a row before {next:?}"));
        }
    }
    Ok(())
}

fn indentation_uses_no_tabs_unless_the_input_did(run: &Run) -> Result<(), String> {
    if run.case.src.contains('\t') {
        return Ok(());
    }
    match run.out.text.lines().find(|l| l.contains('\t')) {
        Some(line) => Err(format!("tab on line {}: {line:?}", line_number(&run.out.text, line))),
        None => Ok(()),
    }
}

fn vhdl_keywords_follow_keyword_case(run: &Run) -> Result<(), String> {
    // Code kept as written keeps its case.
    if run.case.lang != Lang::Vhdl || !run.out.warnings.is_empty() {
        return Ok(());
    }
    let tokens = hdlfmt::lexer::lex_vhdl(&run.out.text).map_err(|e| e.msg)?;
    let source_tokens = hdlfmt::lexer::lex_vhdl(&run.case.src).map_err(|e| e.msg)?;
    for (t, s) in tokens.iter().zip(&source_tokens) {
        let expected = match (t.kind, run.config.vhdl.keyword_case) {
            (hdlfmt::token::Kind::Keyword, KeywordCase::Upper) => s.text.to_ascii_uppercase(),
            (hdlfmt::token::Kind::Keyword, KeywordCase::Lower) => s.text.to_ascii_lowercase(),
            _ => s.text.clone(),
        };
        if t.text != expected {
            return Err(format!("{:?} became {:?}, expected {expected:?}", s.text, t.text));
        }
    }
    Ok(())
}

fn crlf_input_gives_the_same_output_with_crlf(run: &Run) -> Result<(), String> {
    if run.config_name != "default" || run.case.src.contains('\r') {
        return Ok(());
    }
    let crlf = run.case.src.replace('\n', "\r\n");
    let out = format(&crlf, run.case.lang, &run.config).map_err(|e| e.to_string())?;
    if out.text == run.out.text.replace('\n', "\r\n") {
        Ok(())
    } else {
        Err("output for CRLF input differs from the LF output".into())
    }
}

/// The tokens of each macro call: the macro, and its arguments up to the
/// closing `)` if it has any.
fn macro_calls(tokens: &[hdlfmt::token::Token]) -> Vec<&[hdlfmt::token::Token]> {
    let mut calls = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if t.kind != hdlfmt::token::Kind::Macro {
            continue;
        }
        let mut end = i;
        if tokens.get(i + 1).is_some_and(|open| open.text == "(") {
            let mut depth = 0;
            for (j, later) in tokens.iter().enumerate().skip(i + 1) {
                match later.text.as_str() {
                    "(" | "[" | "{" => depth += 1,
                    ")" | "]" | "}" => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    end = j;
                    break;
                }
            }
        }
        calls.push(&tokens[i..=end]);
    }
    calls
}

/// Rewrites the white space between tokens that holds no comment,
/// directive or attribute: runs of spaces become other runs of spaces or
/// tabs, line breaks become spaces and spaces become line breaks. Blank
/// lines stay, and the lines a macro call spans keep their line breaks,
/// since a macro call without a semicolon ends at the end of its line.
fn respace(src: &str, lang: Lang, rng: &mut Rng) -> String {
    let tokens = match lang {
        Lang::Vhdl => hdlfmt::lexer::lex_vhdl(src),
        _ => hdlfmt::lexer::lex(src, true),
    }
    .unwrap();
    let line_starts: Vec<usize> = std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_of = |offset: usize| line_starts.partition_point(|&start| start <= offset);
    let mut macro_lines = std::collections::HashSet::new();
    for call in macro_calls(&tokens) {
        macro_lines.extend(line_of(call[0].start)..=line_of(call[call.len() - 1].start));
    }
    let mut out = String::new();
    let mut pos = 0;
    for pair in tokens.windows(2) {
        let (prev, next) = (&pair[0], &pair[1]);
        let gap = &src[prev.end..next.start];
        out.push_str(&src[pos..prev.end]);
        pos = next.start;
        let near_macro = macro_lines.contains(&line_of(prev.end)) || macro_lines.contains(&line_of(next.start));
        let newlines = gap.matches('\n').count();
        let replacement = if gap.is_empty() || !gap.trim().is_empty() || newlines > 1 || (near_macro && newlines > 0) {
            gap.to_string()
        } else if near_macro {
            [" ", "   ", "\t"][rng.below(3)].to_string()
        } else if newlines == 1 {
            [" ", "\n", "\n\t  "][rng.below(3)].to_string()
        } else {
            [" ", "   ", "\t", "\n", "\n    "][rng.below(5)].to_string()
        };
        out.push_str(&replacement);
    }
    out.push_str(&src[pos..]);
    out
}

fn output_does_not_depend_on_the_spacing_of_the_input(run: &Run) -> Result<(), String> {
    // Code kept as written keeps its spacing.
    if !run.out.warnings.is_empty() || !["default", "width-40"].contains(&run.config_name) {
        return Ok(());
    }
    let mut rng = Rng::new(&run.case.name);
    for _ in 0..3 {
        let respaced = respace(&run.case.src, run.case.lang, &mut rng);
        let out = format(&respaced, run.case.lang, &run.config).map_err(|e| e.to_string())?;
        if out.text != run.out.text {
            return Err(format!(
                "respaced input formats differently.\n--- respaced input:\n{respaced}\n--- its output:\n{}\n--- expected:\n{}",
                out.text, run.out.text
            ));
        }
    }
    Ok(())
}

/// For each block comment, in order, whether it starts its own line and
/// whether code follows it on its line.
fn block_comment_breaks(src: &str, lang: Lang) -> Vec<(bool, bool)> {
    let tokens = match lang {
        Lang::Vhdl => hdlfmt::lexer::lex_vhdl(src),
        _ => hdlfmt::lexer::lex(src, true),
    }
    .unwrap_or_default();
    tokens
        .iter()
        .flat_map(|t| t.leading.iter().chain(&t.trailing))
        .filter(|c| c.lines[0].1.starts_with("/*"))
        .map(|c| (c.own_line, c.newline_after))
        .collect()
}

fn output_does_not_depend_on_an_earlier_config(run: &Run) -> Result<(), String> {
    // Reformatting with a new config gives what the new config gives on
    // the original, except where the earlier output holds information the
    // new config cannot undo:
    //
    // - Blank lines removed under a lower bound cannot come back under a
    //   higher one.
    // - Keyword case changed by `upper` or `lower` stays under `preserve`.
    // - Some layouts follow the source's line breaks: a block comment stays
    //   where it is relative to line breaks, and statements or constraints
    //   in a macro argument stay on one line only if they were. Once the
    //   earlier config moves a block comment onto or off its own line, the
    //   new config keeps it there, whichever width is wider. A narrower
    //   width can also break a macro argument's line, and a wider width
    //   then keeps the break.
    if !run.out.warnings.is_empty() {
        return Ok(());
    }
    let block_comment_moved = block_comment_breaks(&run.case.src, run.case.lang)
        != block_comment_breaks(&run.out.text, run.case.lang);
    let macro_statements = {
        let tokens = hdlfmt::lexer::lex(&run.case.src, true).unwrap_or_default();
        macro_calls(&tokens).iter().any(|call| call.iter().any(|t| t.text == ";"))
    };
    for (name, config) in configs() {
        if config.blank_lines_upper_bound > run.config.blank_lines_upper_bound {
            continue;
        }
        if run.case.lang == Lang::Vhdl
            && config.vhdl.keyword_case == KeywordCase::Preserve
            && run.config.vhdl.keyword_case != KeywordCase::Preserve
        {
            continue;
        }
        if block_comment_moved || (macro_statements && config.max_width > run.config.max_width) {
            continue;
        }
        let direct = format(&run.case.src, run.case.lang, &config).map_err(|e| e.to_string())?;
        // Under the new config the original may be kept as written, as
        // when `v_files` makes `logic` a keyword in a Verilog-2005 file.
        if !direct.warnings.is_empty() {
            continue;
        }
        let via = format(&run.out.text, run.case.lang, &config).map_err(|e| e.to_string())?;
        if direct.text != via.text {
            return Err(format!(
                "formatting with [{name}] afterwards differs from [{name}] alone.\n--- via:\n{}\n--- direct:\n{}",
                via.text, direct.text
            ));
        }
    }
    Ok(())
}

/// A small deterministic random number generator (xorshift64*), so that
/// the generated inputs are the same on every run.
struct Rng(u64);

impl Rng {
    fn new(seed: &str) -> Rng {
        // FNV-1a, so that each seed string gives its own sequence.
        let mut h: u64 = 0xcbf29ce484222325;
        for b in seed.bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
        Rng(h | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545f4914f6cdd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// Damaging an input in small ways, as an editor does halfway through an
/// edit, may give a lex error, but never an internal error or a panic.
#[test]
fn damaged_inputs_never_cause_internal_errors() {
    const TOKENS: &[&str] = &[
        "(", ")", "[", "]", "{", "}", ";", ",", "begin", "end", "module", "endmodule", "if", "else", "case",
        "endcase", "is", "process", "generate", "=>", "<=", "=", "?", ":", "`ifdef X", "`endif", "// c", "/* c */",
        "-- c", "\n", "#", "@", "'", "\"s\"", "(*", "*)", "\\esc ",
    ];
    let mut failures = Vec::new();
    for case in cases() {
        let mut rng = Rng::new(&case.name);
        for _ in 0..40 {
            let mut src = case.src.clone();
            let at = |rng: &mut Rng, s: &str| {
                let mut i = rng.below(s.len() + 1);
                while !s.is_char_boundary(i) {
                    i -= 1;
                }
                i
            };
            match rng.below(4) {
                0 => {
                    let i = at(&mut rng, &src);
                    src.insert_str(i, rng.pick(TOKENS));
                }
                1 => {
                    let i = at(&mut rng, &src);
                    let j = at(&mut rng, &src[i..]) / 4 + i;
                    let j = (j..=src.len()).find(|&j| src.is_char_boundary(j)).unwrap();
                    src.replace_range(i..j, "");
                }
                2 => {
                    let lines: Vec<&str> = src.lines().collect();
                    if !lines.is_empty() {
                        let k = rng.below(lines.len());
                        let mut v: Vec<&str> = lines.clone();
                        v.insert(k, lines[k]);
                        src = v.join("\n");
                    }
                }
                _ => {
                    let mut lines: Vec<&str> = src.lines().collect();
                    if lines.len() > 1 {
                        let (a, b) = (rng.below(lines.len()), rng.below(lines.len()));
                        lines.swap(a, b);
                        src = lines.join("\n");
                    }
                }
            }
            for config in [Config::default(), Config { max_width: 20, ..Config::default() }] {
                if let Err(e @ (Error::Changed { .. } | Error::Panic { .. })) = format(&src, case.lang, &config) {
                    failures.push(format!("{} damaged [width {}]: {e}\n--- input:\n{src}", case.name, config.max_width));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures.join("\n\n"));
}

/// Builds random SystemVerilog modules out of short names, so that every
/// line can be broken to fit the widths used below.
struct SvGen<'a> {
    rng: &'a mut Rng,
}

impl SvGen<'_> {
    const NAMES: &'static [&'static str] =
        &["a", "b", "cnt", "data", "valid", "ready", "x_q", "y_d", "addr", "mask", "state", "sel"];

    /// A trailing line comment, a quarter of the time.
    fn trailing_comment(&mut self) -> &'static str {
        if self.rng.below(4) == 0 { " // why" } else { "" }
    }

    fn atom(&mut self) -> String {
        if self.rng.below(30) == 0 {
            return format!("/* b */ {}", self.rng.pick(Self::NAMES));
        }
        match self.rng.below(6) {
            0 => self.rng.pick(&["1'b0", "8'hff", "'0", "4", "WIDTH"]).to_string(),
            _ => self.rng.pick(Self::NAMES).to_string(),
        }
    }

    fn expr(&mut self, depth: u32) -> String {
        if depth == 0 || self.rng.below(4) == 0 {
            return self.atom();
        }
        let d = depth - 1;
        match self.rng.below(9) {
            0 => {
                // `&&a` would lex as a binary operator, so an operand that
                // starts with an operator gets parentheses.
                let op = self.rng.pick(&["~", "!", "-", "&", "|"]);
                let operand = self.expr(d);
                if operand.starts_with(|c: char| c.is_alphanumeric() || c == '(' || c == '$') {
                    format!("{op}{operand}")
                } else {
                    format!("{op}({operand})")
                }
            }
            1 => format!("({})", self.expr(d)),
            2 => format!("{} ? {} : {}", self.expr(d), self.expr(d), self.expr(d)),
            3 => {
                let n = 1 + self.rng.below(4);
                let items: Vec<String> = (0..n).map(|_| self.expr(d)).collect();
                format!("{{{}}}", items.join(", "))
            }
            4 => {
                let n = self.rng.below(4);
                let items: Vec<String> = (0..n).map(|_| self.expr(d)).collect();
                format!("{}({})", self.rng.pick(&["f", "calc", "$clog2", "pkg::g"]), items.join(", "))
            }
            5 => format!("{}[{}]", self.rng.pick(Self::NAMES), self.expr(d)),
            _ => {
                let op = self.rng.pick(&["+", "-", "*", "&", "|", "^", "&&", "||", "==", "!=", "<", ">=", "<<"]);
                format!("{} {op} {}", self.expr(d), self.expr(d))
            }
        }
    }

    fn stmt(&mut self, depth: u32, indent: usize, out: &mut String) {
        let pad = " ".repeat(indent);
        match if depth == 0 { 0 } else { self.rng.below(4) } {
            0 => {
                if self.rng.below(4) == 0 {
                    out.push_str(&format!("{pad}// note\n"));
                }
                let op = self.rng.pick(&["=", "<="]);
                let comment = self.trailing_comment();
                out.push_str(&format!("{pad}{} {op} {};{comment}\n", self.rng.pick(Self::NAMES), self.expr(4)));
            }
            1 => {
                out.push_str(&format!("{pad}if ({}) begin\n", self.expr(3)));
                self.stmt(depth - 1, indent + 2, out);
                out.push_str(&format!("{pad}end else\n"));
                self.stmt(depth - 1, indent + 2, out);
            }
            2 => {
                out.push_str(&format!("{pad}case ({})\n", self.expr(2)));
                for _ in 0..1 + self.rng.below(3) {
                    out.push_str(&format!("{pad}  {}: ", self.atom()));
                    self.stmt(0, 0, out);
                }
                out.push_str(&format!("{pad}  default: "));
                self.stmt(0, 0, out);
                out.push_str(&format!("{pad}endcase\n"));
            }
            _ => {
                out.push_str(&format!("{pad}begin\n"));
                for _ in 0..1 + self.rng.below(3) {
                    self.stmt(depth - 1, indent + 2, out);
                }
                out.push_str(&format!("{pad}end\n"));
            }
        }
    }

    /// A comma-separated list of 1 to `max` items made by `item`.
    fn list(&mut self, max: usize, mut item: impl FnMut(&mut Self, usize) -> String) -> String {
        let n = 1 + self.rng.below(max);
        (0..n).map(|i| item(self, i)).collect::<Vec<_>>().join(", ")
    }

    fn module(&mut self) -> String {
        let params = if self.rng.below(2) == 0 {
            let list = self.list(4, |g, i| format!("parameter int P{i} = {}", g.atom()));
            format!("#({list}) ")
        } else {
            String::new()
        };
        let ports = self.list(8, |g, i| {
            let dir = g.rng.pick(&["input", "output", "inout"]);
            let dims = g.rng.pick(&["", " [7:0]", " [WIDTH-1:0]", " [3:0][7:0]"]);
            format!("{dir} logic{dims} p{i}_{}", g.rng.pick(Self::NAMES))
        });
        let mut out = format!("module gen {params}(input logic clk, {ports});\n");
        let names: Vec<String> = (0..1 + self.rng.below(12)).map(|i| format!("{}_{i}", self.rng.pick(Self::NAMES))).collect();
        out.push_str(&format!("  logic [7:0] {};\n", names.join(", ")));
        for _ in 0..3 {
            out.push_str(&format!("  assign {} = {};\n", self.rng.pick(Self::NAMES), self.expr(5)));
        }
        let connections = self.list(8, |g, i| format!(".c{i}_{}({})", g.rng.pick(Self::NAMES), g.expr(2)));
        let overrides = match self.rng.below(3) {
            0 => String::new(),
            1 => format!("#({}) ", self.list(3, |g, i| format!(".P{i}({})", g.atom()))),
            _ => format!("#({}) ", self.list(3, |g, _| g.atom())),
        };
        out.push_str(&format!("  sub {overrides}u_sub ({connections});\n"));
        let positional = self.list(6, |g, _| g.expr(1));
        out.push_str(&format!("  sub u_pos ({positional});\n"));
        let args = self.list(4, |g, i| format!("input logic [7:0] {}_{i}", g.rng.pick(Self::NAMES)));
        out.push_str(&format!("  function automatic logic [7:0] f{}({args});\n", self.rng.below(10)));
        self.stmt(1, 4, &mut out);
        out.push_str(&format!("    return {};\n  endfunction\n", self.expr(3)));
        out.push_str("  for (genvar i = 0; i < WIDTH; i++) begin : g_loop\n");
        out.push_str(&format!("    assign {}[i] = {};\n", self.rng.pick(Self::NAMES), self.expr(3)));
        out.push_str("  end\n");
        out.push_str(&format!(
            "  always_ff @(posedge clk) if ({}) {} <= {}; else {} <= {};\n",
            self.expr(2),
            self.rng.pick(Self::NAMES),
            self.expr(3),
            self.rng.pick(Self::NAMES),
            self.expr(3)
        ));
        let events: Vec<String> = (0..1 + self.rng.below(6))
            .map(|_| format!("{} {}", self.rng.pick(&["posedge", "negedge"]), self.rng.pick(Self::NAMES)))
            .collect();
        out.push_str(&format!("  always @({}) y <= a;\n", events.join(" or ")));
        let imports: Vec<String> = (0..1 + self.rng.below(5)).map(|i| format!("pkg{i}::{}", self.rng.pick(Self::NAMES))).collect();
        out.push_str(&format!("  import {};\n", imports.join(", ")));
        let points: Vec<String> = (0..2 + self.rng.below(5)).map(|i| format!("cp_{i}")).collect();
        out.push_str(&format!("  covergroup cg @(posedge clk);\n    cr: cross {};\n  endgroup\n", points.join(", ")));
        out.push_str("  always_comb begin\n");
        for _ in 0..3 {
            self.stmt(2, 4, &mut out);
        }
        out.push_str("  end\nendmodule\n");
        out
    }
}

/// Builds random VHDL architectures out of short names.
struct VhdlGen<'a> {
    rng: &'a mut Rng,
}

impl VhdlGen<'_> {
    const NAMES: &'static [&'static str] = &["a", "b", "cnt", "data", "valid", "rdy", "x_q", "addr", "mask", "sel"];

    fn expr(&mut self, depth: u32) -> String {
        if depth == 0 || self.rng.below(4) == 0 {
            return match self.rng.below(6) {
                0 => self.rng.pick(&["'0'", "\"01\"", "x\"ff\"", "4", "(others => '0')"]).to_string(),
                _ => self.rng.pick(Self::NAMES).to_string(),
            };
        }
        let d = depth - 1;
        match self.rng.below(6) {
            0 => format!("not {}", self.expr(d)),
            1 => format!("({})", self.expr(d)),
            2 => {
                let n = 1 + self.rng.below(3);
                let items: Vec<String> = (0..n).map(|_| self.expr(d)).collect();
                format!("{}({})", self.rng.pick(&["f", "resize", "to_unsigned"]), items.join(", "))
            }
            _ => {
                let op = self.rng.pick(&["and", "or", "xor", "+", "-", "&", "=", "/="]);
                format!("{} {op} {}", self.expr(d), self.expr(d))
            }
        }
    }

    /// A list of 1 to `max` items made by `item`, joined by `sep`.
    fn list(&mut self, max: usize, sep: &str, mut item: impl FnMut(&mut Self, usize) -> String) -> String {
        let n = 1 + self.rng.below(max);
        (0..n).map(|i| item(self, i)).collect::<Vec<_>>().join(sep)
    }

    fn architecture(&mut self) -> String {
        let generics = self.list(3, "; ", |_, i| format!("G{i} : natural := {i}"));
        let ports = self.list(8, "; ", |g, i| {
            let mode = g.rng.pick(&["in", "out", "inout"]);
            let ty = g.rng.pick(&["std_logic", "std_logic_vector(7 downto 0)", "unsigned(G0 - 1 downto 0)"]);
            format!("p{i}_{} : {mode} {ty}", g.rng.pick(Self::NAMES))
        });
        let mut out = format!("entity e is\n  generic ({generics});\n  port ({ports});\nend entity;\n");
        let names: Vec<String> = (0..1 + self.rng.below(12)).map(|i| format!("{}_{i}", self.rng.pick(Self::NAMES))).collect();
        out.push_str(&format!("architecture gen of e is\n  signal {} : std_logic;\n", names.join(", ")));
        let args = self.list(3, "; ", |g, i| format!("{}_{i} : std_logic_vector", g.rng.pick(Self::NAMES)));
        out.push_str(&format!(
            "  function f_{}({args}) return std_logic is\n  begin\n    return {};\n  end function;\nbegin\n",
            self.rng.pick(Self::NAMES),
            self.expr(3)
        ));
        let generic_map = self.list(3, ", ", |g, i| format!("G{i} => {}", g.expr(1)));
        let port_map = self.list(8, ", ", |g, i| format!("c{i}_{} => {}", g.rng.pick(Self::NAMES), g.expr(2)));
        out.push_str(&format!("  u_map : entity work.sub generic map ({generic_map}) port map ({port_map});\n"));
        out.push_str(&format!(
            "  g_loop : for i in 0 to G0 generate\n    {}(i) <= {};\n  end generate;\n",
            self.rng.pick(Self::NAMES),
            self.expr(3)
        ));
        for _ in 0..3 {
            if self.rng.below(4) == 0 {
                out.push_str("  -- note\n");
            }
            let comment = if self.rng.below(4) == 0 { " -- why" } else { "" };
            out.push_str(&format!("  {} <= {};{comment}\n", self.rng.pick(Self::NAMES), self.expr(5)));
        }
        out.push_str(&format!(
            "  {} <= {} when {} else {};\n",
            self.rng.pick(Self::NAMES),
            self.expr(3),
            self.expr(3),
            self.expr(3)
        ));
        out.push_str(&format!("  u : entity work.sub port map (a => {}, b => {});\n", self.expr(2), self.expr(2)));
        out.push_str("  process (all)\n  begin\n");
        out.push_str(&format!("    if {} then\n      {} <= {};\n", self.expr(3), self.rng.pick(Self::NAMES), self.expr(4)));
        out.push_str(&format!("    elsif {} then\n      {} <= {};\n", self.expr(3), self.rng.pick(Self::NAMES), self.expr(4)));
        out.push_str(&format!("    end if;\n    case {} is\n", self.rng.pick(Self::NAMES)));
        for choice in ["\"00\"", "\"01\" | \"10\""] {
            out.push_str(&format!("      when {choice} => {} <= {};\n", self.rng.pick(Self::NAMES), self.expr(3)));
        }
        out.push_str("      when others => null;\n    end case;\n  end process;\n");
        let waits: Vec<&str> = (0..1 + self.rng.below(6)).map(|_| self.rng.pick(Self::NAMES)).collect();
        out.push_str(&format!("  process\n  begin\n    wait on {};\n  end process;\n", waits.join(", ")));
        out.push_str("end architecture;\n");
        out
    }
}

/// Checks the generated input: it formats with no warning, the output
/// fits the width, only white space changed, and a second pass changes
/// nothing.
fn check_generated(src: &str, lang: Lang, config: &Config) -> Result<(), String> {
    let width = config.max_width;
    let out = format(src, lang, config).map_err(|e| e.to_string())?;
    if !out.warnings.is_empty() {
        return Err(format!("warnings: {:?}", out.warnings));
    }
    // A trailing line comment may run past the width; the code before it
    // may not.
    if let Some(line) = out.text.lines().find(|l| code_part(l, lang).chars().count() > width) {
        return Err(format!("line longer than {width}: {line:?}\n--- output:\n{}", out.text));
    }
    if non_space(src) != non_space(&out.text) {
        return Err("text other than white space changed".into());
    }
    let again = format(&out.text, lang, config).map_err(|e| e.to_string())?;
    if again.text != out.text {
        return Err(format!("second pass differs.\n--- first:\n{}\n--- second:\n{}", out.text, again.text));
    }
    Ok(())
}

/// The line without its trailing line comment.
fn code_part(line: &str, lang: Lang) -> &str {
    let marker = if lang == Lang::Vhdl { "--" } else { "//" };
    let mut in_string = false;
    for (i, c) in line.char_indices() {
        if c == '"' {
            in_string = !in_string;
        } else if !in_string && line[i..].starts_with(marker) {
            return line[..i].trim_end();
        }
    }
    line
}

fn check_generator(count: usize, generate: impl Fn(&mut Rng) -> (String, Lang) + Sync) {
    let first: usize = match std::env::var("HDLFMT_SEED") {
        Ok(seed) => seed.parse().expect("HDLFMT_SEED must be a number"),
        Err(_) => 0,
    };
    // Three widths with the default options, and each other layout
    // option at width 60. (Indent 4 at width 40 leaves too little room
    // for continuation lines to say anything about the other options.)
    let d = Config::default;
    let configs = [
        ("width-40", Config { max_width: 40, ..d() }),
        ("width-60", Config { max_width: 60, ..d() }),
        ("width-100", d()),
        ("width-60 no-align", Config { max_width: 60, align: false, align_trailing_comments: false, ..d() }),
        ("width-60 indent-4", Config { max_width: 60, indent_width: 4, ..d() }),
        (
            "width-60 auto-lists",
            Config { max_width: 60, port_list: ListStyle::Auto, instance_connections: ListStyle::Auto, ..d() },
        ),
    ];
    let failures: Vec<String> = (first..first + count)
        .into_par_iter()
        .flat_map_iter(|seed| {
            let mut rng = Rng::new(&format!("generated-{seed}"));
            let (src, lang) = generate(&mut rng);
            configs
                .iter()
                .filter_map(|(name, config)| {
                    let e = check_generated(&src, lang, config).err()?;
                    Some(format!("seed {seed} [{name}]: {e}\n--- input:\n{src}"))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let shown: Vec<&String> = failures.iter().take(5).collect();
    assert!(failures.is_empty(), "{} failures, first {}:\n{}", failures.len(), shown.len(), shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n\n"));
}

#[test]
fn generated_systemverilog_fits_the_width() {
    check_generator(200, |rng| (SvGen { rng }.module(), Lang::SystemVerilog));
}

#[test]
fn generated_vhdl_fits_the_width() {
    check_generator(200, |rng| (VhdlGen { rng }.architecture(), Lang::Vhdl));
}

