use anyhow::{Context, Result, bail};
use clap::Parser;
use huddle::config::{self, Loaded};
use huddle::{Lang, format};
use rayon::prelude::*;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Format SystemVerilog and VHDL files.
///
/// With paths, files are formatted in place (directories are walked,
/// honoring .gitignore and the config's `exclude`). With no paths or `-`,
/// stdin is formatted to stdout.
///
/// Configuration comes from the nearest huddle.toml or .huddle.toml above
/// each file.
#[derive(Parser)]
#[command(name = "huddle", version)]
struct Cli {
    paths: Vec<PathBuf>,
    /// Do not write; show what formatting would change and exit with 1 if
    /// anything would.
    #[arg(long)]
    check: bool,
    /// Print the names of files that formatting changes; with --check,
    /// instead of their diffs.
    #[arg(short = 'l', long)]
    files_with_diff: bool,
    /// Use this config file instead of searching for one.
    #[arg(long)]
    config: Option<PathBuf>,
    /// Path of the stdin input, used to find its config and language.
    #[arg(long)]
    stdin_filepath: Option<PathBuf>,
    /// Language of stdin when it cannot be told from --stdin-filepath.
    #[arg(long, value_enum)]
    lang: Option<LangArg>,
    /// Print the effective config for a path (default: current directory)
    /// and exit.
    #[arg(long)]
    print_config: bool,
    /// Treat unsupported syntax (copied as written) as an error.
    #[arg(long)]
    strict: bool,
    /// Do not print warnings.
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum LangArg {
    Sv,
    Vhdl,
}

fn config_for(cli: &Cli, path: &Path) -> Result<Loaded> {
    match &cli.config {
        Some(p) => config::load_file(p),
        None => config::find(path),
    }
}

/// How a source file's bytes map to text.
#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    /// Each byte is one character. VHDL's character set is Latin-1, and
    /// older Verilog files often have Latin-1 comments.
    Latin1,
}

/// Reads bytes as UTF-8 if they are valid UTF-8, and as Latin-1
/// otherwise. Latin-1 maps every byte to a character, so no file is
/// refused, and `encode` gives back the same bytes.
fn decode(bytes: Vec<u8>) -> (String, Encoding) {
    match String::from_utf8(bytes) {
        Ok(text) => (text, Encoding::Utf8),
        Err(e) => (e.into_bytes().into_iter().map(char::from).collect(), Encoding::Latin1),
    }
}

fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        // expect(): every character of the output comes from the input,
        // which `decode` made of Latin-1 characters, or is ASCII.
        Encoding::Latin1 => text.chars().map(|c| u8::try_from(c).expect("output character outside Latin-1")).collect(),
    }
}

enum Outcome {
    Unchanged,
    Changed,
    Failed,
}

fn report_warnings(cli: &Cli, name: &str, warnings: &[String]) {
    if !cli.quiet {
        for w in warnings {
            eprintln!("warning: {name}: {w}");
        }
    }
}

fn run_stdin(cli: &Cli) -> Result<bool> {
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    let (src, encoding) = decode(bytes);
    let path = cli.stdin_filepath.clone().unwrap_or_else(|| PathBuf::from("."));
    let lang = match cli.lang {
        Some(LangArg::Sv) => Lang::SystemVerilog,
        Some(LangArg::Vhdl) => Lang::Vhdl,
        None => Lang::from_path(&path).unwrap_or(Lang::SystemVerilog),
    };
    let loaded = config_for(cli, &path)?;
    // Without --stdin-filepath, `path` is only where the config search
    // starts, so messages name stdin instead.
    let name = match &cli.stdin_filepath {
        Some(p) => p.display().to_string(),
        None => "<stdin>".to_string(),
    };
    let out = format(&src, lang, &loaded.config).map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
    report_warnings(cli, &name, &out.warnings);
    if cli.strict && !out.warnings.is_empty() {
        bail!("{name}: unsupported syntax (--strict)");
    }
    if cli.check {
        if out.text != src {
            report_change(cli, &name, &src, &out.text);
        }
        return Ok(out.text == src);
    }
    std::io::stdout().write_all(&encode(&out.text, encoding))?;
    Ok(true)
}

/// Prints the name of a file that formatting changes, or with --check
/// alone, the diff between `old` and `new` the way rustfmt prints it: a
/// "Diff in FILE:LINE:" heading for each hunk, with three lines of
/// context, colored when stdout is a terminal and NO_COLOR is unset. One
/// print per file keeps parallel output from interleaving.
fn report_change(cli: &Cli, name: &str, old: &str, new: &str) {
    if cli.files_with_diff {
        println!("{name}");
        return;
    }
    if !cli.check {
        return;
    }
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    // Formatting gives every line the first line's ending, so endings can
    // only change in a file that mixes them.
    let crlf = old.matches("\r\n").count();
    let mark_cr = crlf > 0 && crlf < old.matches('\n').count();
    let diff = similar::TextDiff::from_lines(old, new);
    let mut out = String::new();
    for group in diff.grouped_ops(3) {
        out.push_str(&format!("Diff in {name}:{}:\n", group[0].old_range().start + 1));
        for op in &group {
            for change in diff.iter_changes(op) {
                let (sign, start) = match change.tag() {
                    similar::ChangeTag::Delete => ('-', "\x1b[31m"),
                    similar::ChangeTag::Insert => ('+', "\x1b[32m"),
                    similar::ChangeTag::Equal => (' ', ""),
                };
                if start.is_empty() {
                    out.push_str(&format!("{sign}{}\n", change.value().trim_end_matches(['\r', '\n'])));
                    continue;
                }
                let line = visible_end(change.value(), mark_cr);
                if color {
                    out.push_str(&format!("{start}{sign}{line}\x1b[0m\n"));
                } else {
                    out.push_str(&format!("{sign}{line}\n"));
                }
            }
        }
    }
    print!("{out}");
}

/// Shows what a terminal hides at the end of a changed line, so that a
/// change to white space alone does not look like no change: trailing
/// spaces as `·`, trailing tabs as `→`, and with `mark_cr`, a carriage
/// return as `␍`.
fn visible_end(value: &str, mark_cr: bool) -> String {
    let line = value.strip_suffix('\n').unwrap_or(value);
    let (line, cr) = match line.strip_suffix('\r') {
        Some(l) => (l, true),
        None => (line, false),
    };
    let code = line.trim_end_matches([' ', '\t']);
    let mut s = code.to_string();
    s.extend(line[code.len()..].chars().map(|c| if c == '\t' { '→' } else { '·' }));
    if cr && mark_cr {
        s.push('␍');
    }
    s
}

fn format_file(cli: &Cli, path: &Path, lang: Lang) -> Outcome {
    let name = path.display().to_string();
    let result = (|| -> Result<Outcome> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {name}"))?;
        let (src, encoding) = decode(bytes);
        let loaded = config_for(cli, path)?;
        let out = format(&src, lang, &loaded.config).map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        report_warnings(cli, &name, &out.warnings);
        if cli.strict && !out.warnings.is_empty() {
            bail!("{name}: unsupported syntax (--strict)");
        }
        if out.text == src {
            return Ok(Outcome::Unchanged);
        }
        if !cli.check {
            write_in_place(path, &encode(&out.text, encoding)).with_context(|| format!("writing {name}"))?;
        }
        report_change(cli, &name, &src, &out.text);
        Ok(Outcome::Changed)
    })();
    result.unwrap_or_else(|e| {
        eprintln!("error: {e:#}");
        Outcome::Failed
    })
}

/// Files to format: named files always, files under directories unless
/// ignored by git or excluded by their config.
/// Replaces the contents of the file at `path` by writing a temporary file
/// next to it and renaming it over the original, so that an interrupted
/// run never leaves a half-written file. A symlink is followed, not
/// replaced, and the file keeps its permissions.
fn write_in_place(path: &Path, text: &[u8]) -> std::io::Result<()> {
    let path = std::fs::canonicalize(path)?;
    let permissions = std::fs::metadata(&path)?.permissions();
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{file_name}.{}.huddle-tmp", std::process::id()));
    let written = std::fs::write(&tmp, text)
        .and_then(|()| std::fs::set_permissions(&tmp, permissions))
        .and_then(|()| std::fs::rename(&tmp, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

fn collect(cli: &Cli) -> Result<Vec<(PathBuf, Lang)>> {
    let mut files = Vec::new();
    for p in &cli.paths {
        if p.is_file() {
            let lang = Lang::from_path(p).with_context(|| format!("{}: unknown file type", p.display()))?;
            files.push((p.clone(), lang));
            continue;
        }
        if !p.is_dir() {
            bail!("{}: no such file or directory", p.display());
        }
        for entry in ignore::WalkBuilder::new(p).build() {
            let entry = entry?;
            let path = entry.path();
            let Some(lang) = Lang::from_path(path) else { continue };
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            if excluded(cli, path)? {
                continue;
            }
            files.push((path.to_path_buf(), lang));
        }
    }
    Ok(files)
}

fn excluded(cli: &Cli, path: &Path) -> Result<bool> {
    let loaded = config_for(cli, path)?;
    let Some(root) = loaded.root() else { return Ok(false) };
    if loaded.config.exclude.is_empty() {
        return Ok(false);
    }
    let mut b = globset::GlobSetBuilder::new();
    for pat in &loaded.config.exclude {
        b.add(globset::Glob::new(pat).with_context(|| format!("bad exclude pattern {pat:?}"))?);
    }
    let set = b.build()?;
    let abs = std::path::absolute(path)?;
    let rel = abs.strip_prefix(root).unwrap_or(&abs);
    Ok(set.is_match(rel) || rel.ancestors().any(|a| !a.as_os_str().is_empty() && set.is_match(a)))
}

fn run(cli: Cli) -> Result<ExitCode> {
    if cli.print_config {
        let p = cli.paths.first().cloned().unwrap_or_else(|| PathBuf::from("."));
        let loaded = config_for(&cli, &p)?;
        match &loaded.path {
            Some(path) => println!("# from {}", path.display()),
            None => println!("# defaults (no huddle.toml found)"),
        }
        print!("{}", toml::to_string(&loaded.config)?);
        return Ok(ExitCode::SUCCESS);
    }
    if cli.paths.is_empty() || cli.paths.iter().any(|p| p.as_os_str() == "-") {
        let ok = run_stdin(&cli)?;
        return Ok(if ok { ExitCode::SUCCESS } else { ExitCode::from(1) });
    }
    let files = collect(&cli)?;
    let outcomes: Vec<Outcome> = files.par_iter().map(|(p, l)| format_file(&cli, p, *l)).collect();
    let failed = outcomes.iter().any(|o| matches!(o, Outcome::Failed));
    let changed = outcomes.iter().any(|o| matches!(o, Outcome::Changed));
    Ok(if failed {
        ExitCode::from(2)
    } else if cli.check && changed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(2)
        }
    }
}
