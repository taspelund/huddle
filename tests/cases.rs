//! Golden tests: each `tests/cases/NAME.EXT` is formatted (with
//! `NAME.toml` as its config, if present) and compared with
//! `NAME.expected.EXT`. The expected output must also format to itself.
//! Run with `BLESS=1` to rewrite the expected files.

use hdlfmt::config::{Config, load_file};
use hdlfmt::{Error, Lang, format};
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
        if bless {
            std::fs::write(&expected_path, &out.text).unwrap();
            continue;
        }
        let expected = std::fs::read_to_string(&expected_path).unwrap_or_default();
        if out.text != expected {
            failures.push(format!("{name}: output differs from {stem}.expected.{ext}:\n{}", out.text));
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
/// save, must not panic. Every prefix of every case input is formatted;
/// other errors are fine.
#[test]
fn truncated_cases_do_not_panic() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/cases");
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let Some(lang) = Lang::from_path(&path) else { continue };
        let input = std::fs::read_to_string(&path).unwrap();
        for (end, _) in input.char_indices() {
            if let Err(e @ Error::Panic { .. }) = format(&input[..end], lang, &Config::default()) {
                panic!("{} cut at byte {end}: {e}", path.display());
            }
        }
    }
}
