//! Per-repository configuration, read from `huddle.toml` or `.huddle.toml`.
//!
//! The nearest file found walking up from the formatted file wins, as with
//! rustfmt. Omitted keys take their defaults; unknown keys are errors.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE_NAMES: [&str; 2] = ["huddle.toml", ".huddle.toml"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListStyle {
    /// One element per line whenever the list is not empty.
    Vertical,
    /// On one line if it fits, otherwise one element per line.
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VFiles {
    /// `.v` files use the Verilog-2005 reserved words, so SystemVerilog
    /// words such as `logic` or `expect` are ordinary identifiers.
    #[serde(rename = "verilog-2005")]
    Verilog2005,
    Systemverilog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeywordCase {
    Preserve,
    Lower,
    Upper,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Lines longer than this count as overflow.
    pub max_width: usize,
    /// Spaces per indentation level.
    pub indent_width: usize,
    /// Most blank lines kept in a row.
    pub blank_lines_upper_bound: usize,
    /// Ports and parameters of module, interface and program headers.
    pub port_list: ListStyle,
    /// Port and parameter connections of instances.
    pub instance_connections: ListStyle,
    /// Align ports, declarations, named connections, case items and runs
    /// of assignments into columns.
    pub align: bool,
    /// Align the trailing comments of consecutive lines.
    pub align_trailing_comments: bool,
    /// Spaces between code and a trailing comment.
    pub trailing_comment_spaces: usize,
    /// Spaces around arithmetic operators inside `[...]`: `[W - 1:0]`
    /// rather than `[W-1:0]`.
    pub spaces_in_index_arithmetic: bool,
    /// Language of `.v` and `.vh` files: "verilog-2005" or "systemverilog".
    pub v_files: VFiles,
    /// Glob patterns, relative to the config file, that directory walks
    /// skip. Files named on the command line are always formatted.
    pub exclude: Vec<String>,
    pub vhdl: VhdlConfig,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct VhdlConfig {
    /// Case of VHDL reserved words. The default keeps them as written, so
    /// that the first run on a codebase does not rewrite every keyword.
    pub keyword_case: KeywordCase,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            max_width: 100,
            indent_width: 2,
            blank_lines_upper_bound: 1,
            port_list: ListStyle::Vertical,
            instance_connections: ListStyle::Vertical,
            align: true,
            align_trailing_comments: true,
            trailing_comment_spaces: 2,
            spaces_in_index_arithmetic: false,
            v_files: VFiles::Verilog2005,
            exclude: Vec::new(),
            vhdl: VhdlConfig::default(),
        }
    }
}

impl Default for VhdlConfig {
    fn default() -> Self {
        VhdlConfig { keyword_case: KeywordCase::Preserve }
    }
}

/// A loaded config and the directory its `exclude` patterns are relative to.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub config: Config,
    pub path: Option<PathBuf>,
}

impl Loaded {
    pub fn root(&self) -> Option<&Path> {
        self.path.as_deref().and_then(Path::parent)
    }
}

pub fn load_file(path: &Path) -> Result<Loaded> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let config: Config = toml::from_str(&text).with_context(|| format!("invalid config {}", path.display()))?;
    if config.indent_width == 0 {
        anyhow::bail!("invalid config {}: indent_width is 0, and must be at least 1", path.display());
    }
    if config.max_width < 20 {
        anyhow::bail!("invalid config {}: max_width is {}, and must be at least 20", path.display(), config.max_width);
    }
    Ok(Loaded { config, path: Some(path.to_path_buf()) })
}

/// Finds the config for a file or directory by walking up from it.
pub fn find(start: &Path) -> Result<Loaded> {
    let start = std::path::absolute(start).unwrap_or_else(|_| start.to_path_buf());
    let mut dir = if start.is_dir() { Some(start.as_path()) } else { start.parent() };
    while let Some(d) = dir {
        for name in FILE_NAMES {
            let p = d.join(name);
            if p.is_file() {
                return load_file(&p);
            }
        }
        dir = d.parent();
    }
    Ok(Loaded { config: Config::default(), path: None })
}
