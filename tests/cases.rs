//! Golden tests: each `tests/cases/NAME.EXT` is formatted (with
//! `NAME.toml` as its config, if present) and compared with
//! `NAME.expected.EXT`. The expected output must also format to itself.
//! Its warnings must match `NAME.EXT.warnings`, or be none if that file
//! does not exist. Run with `BLESS=1` to rewrite the expected files.

use huddle::config::{Config, load_file};
use huddle::{Error, Lang, format};
use std::path::Path;

#[test]
fn cases() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    let bless = std::env::var_os("BLESS").is_some();
    let mut failures = Vec::new();
    let mut n = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let Some(lang) = Lang::from_path(&path) else { continue };
        if name.contains(".expected.") {
            continue;
        }
        n += 1;
        let stem = name.split('.').next().unwrap();
        let ext = path.extension().unwrap().to_str().unwrap();
        let cfg_path = dir.join(format!("{stem}.toml"));
        let cfg = if cfg_path.exists() { load_file(&cfg_path).unwrap().config } else { Config::default() };
        let input = std::fs::read_to_string(&path).unwrap();
        let out = format(&input, lang, &cfg).unwrap_or_else(|e| panic!("{name}: {e}"));
        let expected_path = dir.join(format!("{stem}.expected.{ext}"));
        // Warnings for code kept as written, one per line. A case without
        // this file must format without warnings.
        let warnings_path = dir.join(format!("{name}.warnings"));
        let warnings: String = out.warnings.iter().map(|w| format!("{w}\n")).collect();
        if bless {
            std::fs::write(&expected_path, &out.text).unwrap();
            if warnings.is_empty() {
                let _ = std::fs::remove_file(&warnings_path);
            } else {
                std::fs::write(&warnings_path, &warnings).unwrap();
            }
            continue;
        }
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_default();
        if out.text != expected {
            failures.push(format!("{name}: output differs from {stem}.expected.{ext}:\n{}", out.text));
            continue;
        }
        let expected_warnings = std::fs::read_to_string(&warnings_path).unwrap_or_default();
        if warnings != expected_warnings {
            failures.push(format!("{name}: warnings differ from {name}.warnings:\n{warnings}"));
            continue;
        }
        let again = format(&expected, lang, &cfg).unwrap().text;
        if again != expected {
            failures.push(format!("{name}: expected output is not stable:\n{again}"));
        }
    }
    assert!(n > 0, "no cases found");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// Formatting a file that is only partly written, as an editor does on
/// save, must not panic. Prefixes of every case input are formatted; other
/// errors are fine. The prefixes end at every token start and line
/// start, where an edit usually stops, and at every eleventh byte, which
/// also cuts inside comments, strings and directives.
#[test]
fn truncated_cases_do_not_panic() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let Some(lang) = Lang::from_path(&path) else { continue };
        let input = std::fs::read_to_string(&path).unwrap();
        let tokens = match lang {
            Lang::Vhdl => huddle::lexer::lex_vhdl(&input),
            _ => huddle::lexer::lex(&input, true),
        }
        .unwrap();
        let mut ends: std::collections::BTreeSet<usize> = tokens.iter().map(|t| t.start).collect();
        ends.extend(input.match_indices('\n').map(|(i, _)| i + 1));
        ends.extend((0..input.len()).step_by(11));
        for end in ends.into_iter().filter(|&end| input.is_char_boundary(end)) {
            if let Err(e @ Error::Panic { .. }) = format(&input[..end], lang, &Config::default()) {
                panic!("{} cut at byte {end}: {e}", path.display());
            }
        }
    }
}
