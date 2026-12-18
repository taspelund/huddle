use anyhow::{Context, Result, bail};
use clap::Parser;
use hdlfmt::config::{self, Loaded};
use hdlfmt::{Lang, format};
use rayon::prelude::*;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Format SystemVerilog and VHDL files.
///
/// With paths, files are formatted in place (directories are walked,
/// honoring .gitignore and the config's `exclude`). With no paths or `-`,
/// stdin is formatted to stdout.
///
/// Configuration comes from the nearest hdlfmt.toml or .hdlfmt.toml above
/// each file.
#[derive(Parser)]
#[command(version)]
struct Cli {
    paths: Vec<PathBuf>,
    /// Do not write; list files that are not formatted and exit with 1.
    #[arg(long)]
    check: bool,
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
    let mut src = String::new();
    std::io::stdin().read_to_string(&mut src)?;
    let path = cli.stdin_filepath.clone().unwrap_or_else(|| PathBuf::from("."));
    let lang = match cli.lang {
        Some(LangArg::Sv) => Lang::SystemVerilog,
        Some(LangArg::Vhdl) => Lang::Vhdl,
        None => Lang::from_path(&path).unwrap_or(Lang::SystemVerilog),
    };
    let loaded = config_for(cli, &path)?;
    let name = path.display().to_string();
    let out = format(&src, lang, &loaded.config).map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
    report_warnings(cli, &name, &out.warnings);
    if cli.strict && !out.warnings.is_empty() {
        bail!("{name}: unsupported syntax (--strict)");
    }
    if cli.check {
        return Ok(out.text == src);
    }
    std::io::stdout().write_all(out.text.as_bytes())?;
    Ok(true)
}

fn format_file(cli: &Cli, path: &Path, lang: Lang) -> Outcome {
    let name = path.display().to_string();
    let result = (|| -> Result<Outcome> {
        let src = std::fs::read_to_string(path).with_context(|| format!("reading {name}"))?;
        let loaded = config_for(cli, path)?;
        let out = format(&src, lang, &loaded.config).map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        report_warnings(cli, &name, &out.warnings);
        if cli.strict && !out.warnings.is_empty() {
            bail!("{name}: unsupported syntax (--strict)");
        }
        if out.text == src {
            return Ok(Outcome::Unchanged);
        }
        if cli.check {
            println!("{name}");
        } else {
            write_in_place(path, &out.text).with_context(|| format!("writing {name}"))?;
        }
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
fn write_in_place(path: &Path, text: &str) -> std::io::Result<()> {
    let path = std::fs::canonicalize(path)?;
    let permissions = std::fs::metadata(&path)?.permissions();
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{file_name}.{}.hdlfmt-tmp", std::process::id()));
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
            None => println!("# defaults (no hdlfmt.toml found)"),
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
