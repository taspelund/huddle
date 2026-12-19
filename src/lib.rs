//! huddle: a SystemVerilog and VHDL formatter built on a pretty expressive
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
    /// huddle; the input is left as it is.
    Changed { detail: String },
    /// huddle panicked. This is a bug in huddle; the input is left as it
    /// is.
    Panic { msg: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Lex { line, msg } => write!(f, "line {line}: {msg}"),
            Error::Changed { detail } => {
                write!(f, "internal error: formatting would change the code ({detail}); file left unchanged")
            }
            Error::Panic { msg } => write!(f, "internal error: huddle panicked ({msg}); file left unchanged"),
        }
    }
}

impl std::error::Error for Error {}

/// Stack for one call to `format`. The parser and the resolver recurse as
/// deep as the input nests; 256 MiB covers nesting in the tens of
/// thousands. The memory is only reserved, not committed, until used.
const STACK_SIZE: usize = 256 << 20;

pub fn format(src: &str, lang: Lang, cfg: &Config) -> Result<Formatted, Error> {
    // Run on a thread of our own, so that callers do not have to know how
    // much stack formatting needs. A panic on that thread becomes an error,
    // so that a caller formatting many files can say which one hit the bug
    // and carry on with the rest.
    std::thread::scope(|s| {
        let joined = std::thread::Builder::new()
            .stack_size(STACK_SIZE)
            .spawn_scoped(s, || format_here(src, lang, cfg))
            .expect("spawning a formatting thread")
            .join();
        joined.unwrap_or_else(|panic| {
            let msg = match panic.downcast_ref::<&str>() {
                Some(s) => s.to_string(),
                None => panic.downcast_ref::<String>().cloned().unwrap_or_default(),
            };
            Err(Error::Panic { msg })
        })
    })
}

fn format_here(src: &str, lang: Lang, cfg: &Config) -> Result<Formatted, Error> {
    // A byte order mark, as some Windows editors write, stays at the start
    // of the output.
    if let Some(rest) = src.strip_prefix('\u{feff}') {
        let out = format_here(rest, lang, cfg)?;
        return Ok(Formatted { text: format!("\u{feff}{}", out.text), warnings: out.warnings });
    }
    // The output uses the line ending of the input's first line. The
    // input is formatted with LF line endings throughout, so that a file
    // with mixed endings comes out consistent.
    if src.split('\n').next().is_some_and(|line| line.ends_with('\r') && src.contains('\n')) {
        let lf = src.replace("\r\n", "\n");
        let out = format_lf(&lf, lang, cfg)?;
        return Ok(Formatted { text: out.text.replace('\n', "\r\n"), warnings: out.warnings });
    }
    format_lf(src, lang, cfg)
}

fn format_lf(src: &str, lang: Lang, cfg: &Config) -> Result<Formatted, Error> {
    let tokens = lex(src, lang, cfg).map_err(|e| Error::Lex { line: line_of(src, e.offset), msg: e.msg })?;
    // The doc goes out of scope before the output is lexed, so that a large
    // file never holds the doc and both token lists at once.
    let (text, warnings) = {
        let built = build::build(src, &tokens, cfg, lang);
        (finish(&built.doc, &built.items, cfg), built.warnings)
    };
    let out_tokens = lex(&text, lang, cfg).map_err(|e| Error::Changed { detail: e.msg })?;
    check_same(token::fingerprint(&tokens), token::fingerprint(&out_tokens))?;
    Ok(Formatted { text, warnings })
}

/// Lexes with the keywords of `lang`. The input and the output of `format`
/// go through this one function, so that they are compared token for token
/// under the same rules.
fn lex(src: &str, lang: Lang, cfg: &Config) -> Result<Vec<token::Token>, lexer::LexError> {
    match lang {
        Lang::Verilog => lexer::lex(src, cfg.v_files == config::VFiles::Systemverilog),
        Lang::SystemVerilog => lexer::lex(src, true),
        Lang::Vhdl => lexer::lex_vhdl(src),
    }
}

fn line_of(src: &str, offset: usize) -> usize {
    src[..offset.min(src.len())].matches('\n').count() + 1
}

/// Resolves and renders the items, then aligns trailing comments.
fn finish(doc: &doc::Doc, items: &[doc::DocId], cfg: &Config) -> String {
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

/// Compares the fingerprints of the input and the output, and describes
/// the first difference.
fn check_same(mut a: impl Iterator<Item = String>, mut b: impl Iterator<Item = String>) -> Result<(), Error> {
    let mut i = 0;
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Ok(()),
            (x, y) if x == y => i += 1,
            (x, y) => {
                let show = |v: Option<String>| v.unwrap_or_else(|| "<end>".into());
                let detail = format!("element {i}: {:?} became {:?}", show(x), show(y));
                return Err(Error::Changed { detail });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_nesting_formats_on_a_default_stack() {
        // Test threads get a 2 MiB stack, like most threads a library
        // caller would use.
        let depth = 3000;
        let src = format!("module m; assign x = {}a{}; endmodule\n", "(".repeat(depth), " + b)".repeat(depth));
        let out = format(&src, Lang::SystemVerilog, &Config::default()).unwrap();
        assert!(out.text.starts_with("module m;\n"));
    }

    #[test]
    fn crlf_input_gives_crlf_output() {
        // The second line ends in LF only; the first line decides.
        let crlf = "module m;\r\n  assign a=b;  // c\n  initial $display(\"x \\\r\n y\");\r\nendmodule\r\n";
        let lf = crlf.replace("\r\n", "\n");
        let cfg = Config::default();
        let out = format(crlf, Lang::SystemVerilog, &cfg).unwrap().text;
        let out_lf = format(&lf, Lang::SystemVerilog, &cfg).unwrap().text;
        assert_eq!(out, out_lf.replace('\n', "\r\n"));
    }

    #[test]
    fn byte_order_mark_is_kept() {
        let src = "\u{feff}module m;assign a=b;endmodule\r\n";
        let out = format(src, Lang::SystemVerilog, &Config::default()).unwrap().text;
        assert_eq!(out, "\u{feff}module m;\r\n  assign a = b;\r\nendmodule\r\n");
    }

    #[test]
    fn one_unsupported_construct_gives_one_warning() {
        // The `ifdef splits the always_ff header, so the whole module is
        // kept as written. The parser's earlier attempts inside the module
        // kept smaller pieces as written before the module failed; their
        // warnings must not be reported.
        let src = "module m;\n`ifdef A\n  always_ff @(posedge a) begin\n`else\n  always_ff @(posedge b) begin\n`endif\n    x <= y;\n  end\nendmodule\n";
        let out = format(src, Lang::SystemVerilog, &Config::default()).unwrap();
        assert_eq!(out.warnings, ["line 1: kept as written (unsupported syntax, stopped at `endmodule` on line 9)"]);
    }

    #[test]
    fn check_same_reports_the_first_difference() {
        let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter();
        assert!(check_same(strings(&["t:a", "t:+", "t:b"]), strings(&["t:a", "t:+", "t:b"])).is_ok());
        let changed = check_same(strings(&["t:a", "t:+", "t:b"]), strings(&["t:a", "t:-", "t:b"])).unwrap_err();
        assert_eq!(
            changed.to_string(),
            "internal error: formatting would change the code (element 1: \"t:+\" became \"t:-\"); file left unchanged"
        );
        let added = check_same(strings(&["t:a"]), strings(&["t:a", "c:x"])).unwrap_err();
        assert!(added.to_string().contains("element 1: \"<end>\" became \"c:x\""), "{added}");
    }

    #[test]
    fn fingerprint_ignores_keyword_case_and_comment_layout() {
        let vhdl = |s: &str| token::fingerprint(&lexer::lex_vhdl(s).unwrap()).collect::<Vec<_>>();
        let sv = |s: &str| token::fingerprint(&lexer::lex(s, true).unwrap()).collect::<Vec<_>>();
        let base = vhdl("signal a : bit; -- note\n");
        assert_eq!(base, ["t:signal", "t:a", "t::", "t:bit", "t:;", "c:-- note", "t:"]);
        assert_eq!(vhdl("SIGNAL a : bit;   -- note\n"), base);
        // Identifiers keep their case, even in VHDL.
        assert_ne!(vhdl("signal A : bit; -- note\n"), base);
        assert_ne!(vhdl("signal a : bit;\n"), base);
        // Indentation and blank lines inside a block comment do not count.
        assert_eq!(sv("/* a\n\n   b */ x\n"), sv("/* a\n b */ x\n"));
        assert_ne!(sv("/* a b */ x\n"), sv("/* a c */ x\n"));
    }

    #[test]
    fn warning_names_the_token_after_a_closing_paren() {
        // The call parses up to its `)`; the parser stops at the string.
        let src = "module m;\n  initial begin\n    `error(a) \"msg\"\n  end\nendmodule\n";
        let out = format(src, Lang::SystemVerilog, &Config::default()).unwrap();
        assert_eq!(out.warnings, ["line 3: kept as written (unsupported syntax, stopped at `\"msg\"` on line 3)"]);
    }

    #[test]
    fn warning_in_macro_argument_names_where_the_argument_stopped() {
        // The `if` has no statement; reading the argument as statements
        // must not run on past the call.
        let src = "module m;\n  initial begin\n    `M(a = 1;,\n      if (done))\n    x = 1;\n  end\nendmodule\n";
        let out = format(src, Lang::SystemVerilog, &Config::default()).unwrap();
        assert_eq!(out.warnings, ["line 3: kept as written (unsupported syntax, stopped at `)` on line 4)"]);
    }
}
