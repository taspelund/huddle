//! hdlfmt: a SystemVerilog and VHDL formatter built on a pretty expressive
//! printer.
//!
//! Pipeline: lex (keeping comments) → build a Doc of possible layouts →
//! resolve the cheapest layout → align trailing comments → check that the
//! output has exactly the tokens and comments of the input.

pub mod config;
pub mod doc;
pub mod lexer;
pub mod build;
pub mod sv;
pub mod token;
pub mod vhdl;

use config::Config;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    /// `.v` and `.vh` files: Verilog-2005 keywords unless the config says
    /// they are SystemVerilog.
    Verilog,
    SystemVerilog,
    Vhdl,
}

impl Lang {
    pub fn from_path(p: &Path) -> Option<Lang> {
        match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "v" | "vh" | "vlg" | "verilog" => Some(Lang::Verilog),
            "sv" | "svh" => Some(Lang::SystemVerilog),
            "vhd" | "vhdl" => Some(Lang::Vhdl),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Formatted {
    pub text: String,
    /// Constructs that were copied as written, with their lines.
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub enum Error {
    /// The input could not be tokenized.
    Lex { line: usize, msg: String },
    /// The output would change the tokens or comments. This is a bug in
    /// hdlfmt; the input is left as it is.
    Changed { detail: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Lex { line, msg } => write!(f, "line {line}: {msg}"),
            Error::Changed { detail } => {
                write!(f, "internal error: formatting would change the code ({detail}); file left unchanged")
            }
        }
    }
}

impl std::error::Error for Error {}

pub fn format(src: &str, lang: Lang, cfg: &Config) -> Result<Formatted, Error> {
    match lang {
        Lang::Verilog => format_sv(src, cfg, cfg.v_files == config::VFiles::Systemverilog),
        Lang::SystemVerilog => format_sv(src, cfg, true),
        Lang::Vhdl => vhdl::format(src, cfg),
    }
}

fn line_of(src: &str, offset: usize) -> usize {
    src[..offset.min(src.len())].matches('\n').count() + 1
}

fn format_sv(src: &str, cfg: &Config, sv_keywords: bool) -> Result<Formatted, Error> {
    let tokens = lexer::lex(src, sv_keywords).map_err(|e| Error::Lex { line: line_of(src, e.offset), msg: e.msg })?;
    let built = sv::build(src, &tokens, cfg);
    let text = finish(&built.doc, &built.items, cfg);
    let out_tokens = lexer::lex(&text, sv_keywords).map_err(|e| Error::Changed { detail: e.msg })?;
    check_same(&token::fingerprint(&tokens), &token::fingerprint(&out_tokens))?;
    Ok(Formatted { text, warnings: built.warnings })
}

/// Resolves and renders the items, then aligns trailing comments.
pub(crate) fn finish(doc: &doc::Doc, items: &[doc::DocId], cfg: &Config) -> String {
    let text = doc::render_items(doc, items, cfg.max_width as u32);
    let mut text = doc::align_trailing_comments(&text, cfg.max_width, cfg.align_trailing_comments);
    while text.ends_with("\n\n") {
        text.pop();
    }
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if text.trim().is_empty() {
        text.clear();
    }
    text
}

pub(crate) fn check_same(a: &[String], b: &[String]) -> Result<(), Error> {
    if a == b {
        return Ok(());
    }
    let i = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
    let show = |v: &[String]| v.get(i).cloned().unwrap_or_else(|| "<end>".into());
    Err(Error::Changed { detail: format!("element {i}: {:?} became {:?}", show(a), show(b)) })
}
