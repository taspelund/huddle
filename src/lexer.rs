//! Lossless SystemVerilog and VHDL lexers. Comments and compiler directives are
//! attached to tokens as trivia, so the parser never sees them and the
//! formatter can put them back where they were.

pub use crate::token::{Comment, Kind, Token};

const KEYWORDS: &[&str] = &[
    "accept_on", "alias", "always", "always_comb", "always_ff", "always_latch", "and", "assert",
    "assign", "assume", "automatic", "before", "begin", "bind", "bins", "binsof", "bit", "break",
    "buf", "bufif0", "bufif1", "byte", "case", "casex", "casez", "cell", "chandle", "checker",
    "class", "clocking", "cmos", "config", "const", "constraint", "context", "continue", "cover",
    "covergroup", "coverpoint", "cross", "deassign", "default", "defparam", "design", "disable",
    "dist", "do", "edge", "else", "end", "endcase", "endchecker", "endclass", "endclocking",
    "endconfig", "endfunction", "endgenerate", "endgroup", "endinterface", "endmodule",
    "endpackage", "endprimitive", "endprogram", "endproperty", "endspecify", "endsequence",
    "endtable", "endtask", "enum", "event", "eventually", "expect", "export", "extends", "extern",
    "final", "first_match", "for", "force", "foreach", "forever", "fork", "forkjoin", "function",
    "generate", "genvar", "global", "highz0", "highz1", "if", "iff", "ifnone", "ignore_bins",
    "illegal_bins", "implements", "implies", "import", "incdir", "include", "initial", "inout",
    "input", "inside", "instance", "int", "integer", "interconnect", "interface", "intersect",
    "join", "join_any", "join_none", "large", "let", "liblist", "library", "local", "localparam",
    "logic", "longint", "macromodule", "matches", "medium", "modport", "module", "nand",
    "negedge", "nettype", "new", "nexttime", "nmos", "nor", "noshowcancelled", "not", "notif0",
    "notif1", "null", "or", "output", "package", "packed", "parameter", "pmos", "posedge",
    "primitive", "priority", "program", "property", "protected", "pull0", "pull1", "pulldown",
    "pullup", "pulsestyle_ondetect", "pulsestyle_onevent", "pure", "rand", "randc", "randcase",
    "randsequence", "rcmos", "real", "realtime", "ref", "reg", "reject_on", "release", "repeat",
    "restrict", "return", "rnmos", "rpmos", "rtran", "rtranif0", "rtranif1", "s_always",
    "s_eventually", "s_nexttime", "s_until", "s_until_with", "scalared", "sequence", "shortint",
    "shortreal", "showcancelled", "signed", "small", "soft", "solve", "specify", "specparam",
    "static", "string", "strong", "strong0", "strong1", "struct", "super", "supply0", "supply1",
    "sync_accept_on", "sync_reject_on", "table", "tagged", "task", "this", "throughout", "time",
    "timeprecision", "timeunit", "tran", "tranif0", "tranif1", "tri", "tri0", "tri1", "triand",
    "trior", "trireg", "type", "typedef", "union", "unique", "unique0", "unsigned", "until",
    "until_with", "untyped", "use", "uwire", "var", "vectored", "virtual", "void", "wait",
    "wait_order", "wand", "weak", "weak0", "weak1", "while", "wildcard", "wire", "with", "within",
    "wor", "xnor", "xor",
];

/// Directives that take the rest of the line (with `\` continuations).
const LINE_DIRECTIVES: &[&str] = &[
    "define", "undef", "include", "timescale", "default_nettype", "line", "pragma",
    "unconnected_drive", "begin_keywords", "end_keywords",
];
/// Directives followed by one identifier.
const NAME_DIRECTIVES: &[&str] = &["ifdef", "ifndef", "elsif"];
/// Directives without arguments.
const BARE_DIRECTIVES: &[&str] =
    &["else", "endif", "resetall", "celldefine", "endcelldefine", "nounconnected_drive", "undefineall"];

const OPS: &[&str] = &[
    "<<<=", ">>>=", "===", "!==", "==?", "!=?", "<<<", ">>>", "<->", "->>", "|->", "|=>", "<<=",
    ">>=", "+:", "-:", "::", "**", "==", "!=", "<=", ">=", "&&", "||", "<<", ">>", "++", "--",
    "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "~&", "~|", "~^", "^~", "->", "=>", "##", "'{",
    "+", "-", "*", "/", "%", "<", ">", "=", "!", "~", "&", "|", "^", "?", ":", ";", ",", ".",
    "(", ")", "[", "]", "{", "}", "@", "#", "'", "$",
];

/// IEEE 1364-2005 reserved words, for `.v` files.
const KEYWORDS_2005: &[&str] = &[
    "always", "and", "assign", "automatic", "begin", "buf", "bufif0", "bufif1", "case", "casex",
    "casez", "cell", "cmos", "config", "deassign", "default", "defparam", "design", "disable",
    "edge", "else", "end", "endcase", "endconfig", "endfunction", "endgenerate", "endmodule",
    "endprimitive", "endspecify", "endtable", "endtask", "event", "for", "force", "forever",
    "fork", "function", "generate", "genvar", "highz0", "highz1", "if", "ifnone", "incdir",
    "include", "initial", "inout", "input", "instance", "integer", "join", "large", "liblist",
    "library", "localparam", "macromodule", "medium", "module", "nand", "negedge", "nmos", "nor",
    "noshowcancelled", "not", "notif0", "notif1", "or", "output", "parameter", "pmos", "posedge",
    "primitive", "pull0", "pull1", "pulldown", "pullup", "pulsestyle_ondetect",
    "pulsestyle_onevent", "rcmos", "real", "realtime", "reg", "release", "repeat", "rnmos",
    "rpmos", "rtran", "rtranif0", "rtranif1", "scalared", "showcancelled", "signed", "small",
    "specify", "specparam", "strong0", "strong1", "supply0", "supply1", "table", "task", "time",
    "tran", "tranif0", "tranif1", "tri", "tri0", "tri1", "triand", "trior", "trireg", "unsigned",
    "use", "uwire", "vectored", "wait", "wand", "weak0", "weak1", "while", "wire", "wor", "xnor",
    "xor",
];

pub fn is_keyword_2005(s: &str) -> bool {
    static SET: std::sync::OnceLock<rustc_hash::FxHashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| KEYWORDS_2005.iter().copied().collect()).contains(s)
}

pub fn is_keyword(s: &str) -> bool {
    static SET: std::sync::OnceLock<rustc_hash::FxHashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| KEYWORDS.iter().copied().collect()).contains(s)
}

#[derive(Debug)]
pub struct LexError {
    pub offset: usize,
    pub msg: String,
}

struct Lexer<'a> {
    src: &'a str,
    b: &'a [u8],
    i: usize,
    line_start: usize,
    /// The last offset `col` measured and its column. Measuring the next
    /// token on the same line starts from there, so that a long line is
    /// not scanned again from its start for every token.
    last_col: std::cell::Cell<(usize, u32)>,
    tokens: Vec<Token>,
    pending: Vec<Comment>,
    /// Newlines seen since the last token or comment.
    newlines: u32,
    at_file_start: bool,
    /// SystemVerilog keywords; otherwise Verilog-2005 ones.
    sv: bool,
}

/// VHDL-2008 reserved words.
const VHDL_KEYWORDS: &[&str] = &[
    "abs", "access", "after", "alias", "all", "and", "architecture", "array", "assert", "assume",
    "assume_guarantee", "attribute", "begin", "block", "body", "buffer", "bus", "case",
    "component", "configuration", "constant", "context", "cover", "default", "disconnect",
    "downto", "else", "elsif", "end", "entity", "exit", "fairness", "file", "for", "force",
    "function", "generate", "generic", "group", "guarded", "if", "impure", "in", "inertial",
    "inout", "is", "label", "library", "linkage", "literal", "loop", "map", "mod", "nand", "new",
    "next", "nor", "not", "null", "of", "on", "open", "or", "others", "out", "package", "parameter",
    "port", "postponed", "procedure", "process", "property", "protected", "pure", "range",
    "record", "register", "reject", "release", "rem", "report", "restrict", "restrict_guarantee",
    "return", "rol", "ror", "select", "sequence", "severity", "shared", "signal", "sla", "sll",
    "sra", "srl", "strong", "subtype", "then", "to", "transport", "type", "unaffected", "units",
    "until", "use", "variable", "view", "vmode", "vprop", "vunit", "wait", "when", "while", "with",
    "xnor", "xor",
];

pub fn is_vhdl_keyword(s: &str) -> bool {
    static SET: std::sync::OnceLock<rustc_hash::FxHashSet<&'static str>> = std::sync::OnceLock::new();
    SET.get_or_init(|| VHDL_KEYWORDS.iter().copied().collect()).contains(s.to_ascii_lowercase().as_str())
}

const VHDL_OPS: &[&str] = &[
    "?/=", "?<=", "?>=", "=>", "<=", ":=", "/=", ">=", "**", "<>", "??", "?=", "?<", "?>", "<<",
    ">>", "&", "'", "(", ")", "*", "+", ",", "-", ".", "/", ":", ";", "<", "=", ">", "|", "[", "]",
    "?", "@", "^",
];

/// Whether `left` printed directly before `right` would lex as one longer
/// operator, or as the start of a comment. The printer then needs a space
/// between them: `- -a`, not `--a`.
pub fn would_join(left: char, right: char, vhdl: bool) -> bool {
    let pair: String = [left, right].into_iter().collect();
    let (ops, line_comment) = if vhdl { (VHDL_OPS, "--") } else { (OPS, "//") };
    pair == line_comment || pair == "/*" || ops.iter().any(|op| op.starts_with(&pair))
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}
fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

impl<'a> Lexer<'a> {
    fn col(&self, at: usize) -> u32 {
        let (last, last_col) = self.last_col.get();
        let col = if (self.line_start..=at).contains(&last) {
            columns_after(last_col, &self.src[last..at])
        } else {
            columns(&self.src[self.line_start..at])
        };
        self.last_col.set((at, col));
        col
    }

    /// Blank lines since the last token or comment: one newline ends the
    /// previous line, and each further one leaves an empty line.
    fn blank_lines(&self) -> usize {
        self.newlines.saturating_sub(1) as usize
    }

    fn peek(&self, k: usize) -> u8 {
        *self.b.get(self.i + k).unwrap_or(&0)
    }

    /// Splits multi-line comment text into lines with relative columns.
    fn comment_lines(&self, start: usize, text: &str) -> Vec<(i32, String)> {
        let base = self.col(start) as i32;
        let mut out = Vec::new();
        for (n, line) in text.split('\n').enumerate() {
            let line = line.trim_end_matches('\r');
            if n == 0 {
                out.push((0, line.trim_end().to_string()));
            } else {
                let t = line.trim();
                let indent = columns(&line[..line.len() - line.trim_start().len()]) as i32;
                out.push((if t.is_empty() { 0 } else { indent - base }, t.to_string()));
            }
        }
        out
    }

    fn push_comment(&mut self, start: usize, end: usize, always_newline_after: bool) {
        let text = &self.src[start..end];
        let lines = self.comment_lines(start, text);
        // Advance line bookkeeping past newlines inside the comment.
        if let Some(p) = text.rfind('\n') {
            self.line_start = start + p + 1;
        }
        let own_line = self.newlines > 0 || self.at_file_start;
        let rest = &self.src[end..];
        let next_line_break = rest.find('\n').unwrap_or(rest.len());
        let newline_after = always_newline_after
            || rest[..next_line_break].trim().is_empty()
            || rest[..next_line_break].trim_start().starts_with("//");
        // A comment on the line of a directive (or of another comment that
        // has no code after it) stays on that line.
        if !own_line && !self.pending.is_empty() {
            let last = self.pending.last_mut().unwrap();
            if last.newline_after || always_newline_after {
                let mut lines = lines.into_iter();
                let (_, first) = lines.next().unwrap();
                let tail = &mut last.lines.last_mut().unwrap().1;
                tail.push(' ');
                tail.push_str(&first);
                last.lines.extend(lines);
                last.newline_after = newline_after;
                self.newlines = 0;
                return;
            }
        }
        let c = Comment { lines, own_line, blank_lines: self.blank_lines(), newline_after };
        // A comment on the line of the previous token, followed by the end
        // of the line, trails that token.
        if !own_line && newline_after
            && let Some(t) = self.tokens.last_mut()
                && self.pending.is_empty() {
                    t.trailing.push(c);
                    self.newlines = 0;
                    return;
                }
        self.pending.push(c);
        self.newlines = 0;
        self.at_file_start = false;
    }

    fn run_vhdl(mut self) -> Result<Vec<Token>, LexError> {
        let b = self.b;
        while self.i < b.len() {
            let c = b[self.i];
            let start = self.i;
            match c {
                b'\n' => {
                    self.newlines += 1;
                    self.i += 1;
                    self.line_start = self.i;
                }
                b' ' | b'\t' | b'\r' | 0x0c => self.i += 1,
                b'-' if self.peek(1) == b'-' => {
                    while self.i < b.len() && b[self.i] != b'\n' {
                        self.i += 1;
                    }
                    self.push_comment(start, self.i, true);
                }
                b'/' if self.peek(1) == b'*' => {
                    match self.src[self.i + 2..].find("*/") {
                        Some(p) => self.i += 2 + p + 2,
                        None => return Err(self.err(start, "unterminated block comment")),
                    }
                    self.push_comment(start, self.i, false);
                }
                b'"' => {
                    self.vhdl_string(start)?;
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::Str, start, self.i, t);
                }
                b'\\' => {
                    // Extended identifier.
                    self.i += 1;
                    loop {
                        match b.get(self.i) {
                            None | Some(b'\n') => return Err(self.err(start, "unterminated extended identifier")),
                            Some(b'\\') if self.peek(1) == b'\\' => self.i += 2,
                            Some(b'\\') => {
                                self.i += 1;
                                break;
                            }
                            _ => self.i += 1,
                        }
                    }
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::Ident, start, self.i, t);
                }
                b'\'' if self.char_literal_here() => {
                    self.i += 3;
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::Number, start, self.i, t);
                }
                c if c.is_ascii_alphabetic() => {
                    while self.i < b.len() && (b[self.i].is_ascii_alphanumeric() || b[self.i] == b'_') {
                        self.i += 1;
                    }
                    let word = &self.src[start..self.i];
                    // Bit string literal: x"FF", ub"0101".
                    if self.peek(0) == b'"' && is_bit_string_base(word) {
                        self.vhdl_string(start)?;
                        let t = self.src[start..self.i].to_string();
                        self.push_token(Kind::Number, start, self.i, t);
                        continue;
                    }
                    let kind = if is_vhdl_keyword(word) { Kind::Keyword } else { Kind::Ident };
                    self.push_token(kind, start, self.i, word.to_string());
                }
                c if c.is_ascii_digit() => {
                    let digits = |l: &mut Self| {
                        while l.i < b.len() && (b[l.i].is_ascii_alphanumeric() || b[l.i] == b'_') {
                            l.i += 1;
                        }
                    };
                    while self.i < b.len() && (b[self.i].is_ascii_digit() || b[self.i] == b'_') {
                        self.i += 1;
                    }
                    if self.peek(0) == b'#' {
                        // Based literal: 16#FF#, 2#1.0#e3.
                        self.i += 1;
                        while self.i < b.len() && (b[self.i].is_ascii_alphanumeric() || b"_.".contains(&b[self.i])) {
                            self.i += 1;
                        }
                        if self.peek(0) == b'#' {
                            self.i += 1;
                        }
                    } else if self.peek(0) == b'.' && self.peek(1).is_ascii_digit() {
                        self.i += 1;
                        while self.i < b.len() && (b[self.i].is_ascii_digit() || b[self.i] == b'_') {
                            self.i += 1;
                        }
                    }
                    if matches!(self.peek(0), b'e' | b'E')
                        && (self.peek(1).is_ascii_digit() || (matches!(self.peek(1), b'+' | b'-') && self.peek(2).is_ascii_digit()))
                    {
                        self.i += 2;
                        while self.i < b.len() && b[self.i].is_ascii_digit() {
                            self.i += 1;
                        }
                    }
                    // Sized bit string: 8x"FF".
                    if self.peek(0).is_ascii_alphabetic() {
                        let save = self.i;
                        digits(&mut self);
                        if self.peek(0) == b'"' && is_bit_string_base(&self.src[save..self.i]) {
                            self.vhdl_string(start)?;
                        } else {
                            self.i = save;
                        }
                    }
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::Number, start, self.i, t);
                }
                _ => {
                    let rest = &self.src[self.i..];
                    match VHDL_OPS.iter().find(|op| rest.starts_with(**op)) {
                        Some(op) => {
                            self.i += op.len();
                            self.push_token(Kind::Op, start, self.i, op.to_string());
                        }
                        None => {
                            let ch = rest.chars().next().unwrap();
                            return Err(self.err(start, &format!("unexpected character {ch:?}")));
                        }
                    }
                }
            }
        }
        let end = b.len();
        self.push_token(Kind::Eof, end, end, String::new());
        for t in &mut self.tokens {
            t.ci = true;
        }
        Ok(self.tokens)
    }

    /// A string at self.i, with `""` as an escaped quote.
    fn vhdl_string(&mut self, start: usize) -> Result<(), LexError> {
        self.i += 1;
        loop {
            match self.b.get(self.i) {
                None | Some(b'\n') => return Err(self.err(start, "unterminated string")),
                Some(b'"') if self.peek(1) == b'"' => self.i += 2,
                Some(b'"') => {
                    self.i += 1;
                    return Ok(());
                }
                _ => self.i += 1,
            }
        }
    }

    /// `'x'` is a character literal unless the tick follows a name, as in
    /// `clk'event` or `t'('0')`.
    fn char_literal_here(&self) -> bool {
        if self.peek(2) != b'\'' {
            return false;
        }
        match self.tokens.last() {
            Some(t) => !(t.kind == Kind::Ident || t.text == ")" || t.text == "]" || t.text.eq_ignore_ascii_case("all")),
            None => true,
        }
    }

    fn push_token(&mut self, kind: Kind, start: usize, end: usize, text: String) {
        let own_line = self.newlines > 0 || self.at_file_start;
        let blank_lines = self.blank_lines();
        let col = self.col(start);
        self.tokens.push(Token {
            kind,
            text,
            start,
            end,
            col,
            leading: std::mem::take(&mut self.pending),
            trailing: Vec::new(),
            own_line,
            blank_lines,
            ci: false,
        });
        self.newlines = 0;
        self.at_file_start = false;
        // A string can span lines; columns after it count from its last.
        if let Some(p) = self.src[start..end].rfind('\n') {
            self.line_start = start + p + 1;
        }
    }

    fn run(mut self) -> Result<Vec<Token>, LexError> {
        while self.i < self.b.len() {
            let c = self.b[self.i];
            let start = self.i;
            match c {
                b'\n' => {
                    self.newlines += 1;
                    self.i += 1;
                    self.line_start = self.i;
                }
                b' ' | b'\t' | b'\r' | 0x0c => self.i += 1,
                b'/' if self.peek(1) == b'/' => {
                    while self.i < self.b.len() && self.b[self.i] != b'\n' {
                        self.i += 1;
                    }
                    self.push_comment(start, self.i, true);
                }
                b'/' if self.peek(1) == b'*' => {
                    match self.src[self.i + 2..].find("*/") {
                        Some(p) => self.i += 2 + p + 2,
                        None => return Err(self.err(start, "unterminated block comment")),
                    }
                    self.push_comment(start, self.i, false);
                }
                b'(' if self.peek(1) == b'*' && !self.src[self.i + 2..].trim_start().starts_with(')') => {
                    // Attribute instance `(* ... *)`: kept like a comment.
                    match self.src[self.i + 2..].find("*)") {
                        Some(p) => self.i += 2 + p + 2,
                        None => return Err(self.err(start, "unterminated attribute")),
                    }
                    let text = &self.src[start..self.i];
                    let lines = self.comment_lines(start, text);
                    let own_line = self.newlines > 0 || self.at_file_start;
                    let rest = &self.src[self.i..];
                    let eol = rest.find('\n').unwrap_or(rest.len());
                    let newline_after = rest[..eol].trim().is_empty();
                    self.pending.push(Comment { lines, own_line, blank_lines: self.blank_lines(), newline_after });
                    self.newlines = 0;
                    self.at_file_start = false;
                }
                b'`' => self.directive_or_macro(start)?,
                b'"' if self.sv && self.b[self.i..].starts_with(b"\"\"\"") => {
                    // A SystemVerilog-2023 triple-quoted string, which may
                    // span lines and hold unescaped quotes.
                    self.i += 3;
                    loop {
                        match self.b.get(self.i) {
                            None => return Err(self.err(start, "unterminated string")),
                            Some(b'\\') => self.i += 2,
                            Some(b'"') if self.b[self.i..].starts_with(b"\"\"\"") => {
                                self.i += 3;
                                break;
                            }
                            _ => self.i += 1,
                        }
                    }
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::Str, start, self.i, t);
                }
                b'"' => {
                    self.i += 1;
                    loop {
                        match self.b.get(self.i) {
                            None | Some(b'\n') => return Err(self.err(start, "unterminated string")),
                            // A backslash escapes the next character, or
                            // continues the string on the next line, which
                            // can end in CRLF.
                            Some(b'\\') if self.b[self.i + 1..].starts_with(b"\r\n") => self.i += 3,
                            Some(b'\\') => self.i += 2,
                            Some(b'"') => {
                                self.i += 1;
                                break;
                            }
                            _ => self.i += 1,
                        }
                    }
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::Str, start, self.i, t);
                }
                b'\\' => {
                    // Escaped identifier: up to white space, which the
                    // printer must keep after it (see `tok_doc`).
                    while self.i < self.b.len() && !self.b[self.i].is_ascii_whitespace() {
                        self.i += 1;
                    }
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::Ident, start, self.i, t);
                }
                b'$' if is_ident(self.peek(1)) => {
                    self.i += 1;
                    while self.i < self.b.len() && is_ident(self.b[self.i]) {
                        self.i += 1;
                    }
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::SysIdent, start, self.i, t);
                }
                c if is_ident_start(c) => {
                    while self.i < self.b.len() && is_ident(self.b[self.i]) {
                        self.i += 1;
                    }
                    let t = &self.src[start..self.i];
                    let kw = if self.sv { is_keyword(t) } else { is_keyword_2005(t) };
                    let kind = if kw { Kind::Keyword } else { Kind::Ident };
                    self.push_token(kind, start, self.i, t.to_string());
                }
                c if c.is_ascii_digit() => self.number(start),
                b'\'' if self.based_follows(self.i) => self.number(start),
                b'\'' if matches!(self.peek(1), b'0' | b'1' | b'x' | b'X' | b'z' | b'Z')
                    && !is_ident(self.peek(2)) =>
                {
                    self.i += 2;
                    let t = self.src[start..self.i].to_string();
                    self.push_token(Kind::Number, start, self.i, t);
                }
                _ => {
                    let rest = &self.src[self.i..];
                    match OPS.iter().find(|op| rest.starts_with(**op)) {
                        Some(op) => {
                            self.i += op.len();
                            self.push_token(Kind::Op, start, self.i, op.to_string());
                        }
                        None => {
                            let ch = rest.chars().next().unwrap();
                            return Err(self.err(start, &format!("unexpected character {ch:?}")));
                        }
                    }
                }
            }
        }
        let end = self.b.len();
        self.push_token(Kind::Eof, end, end, String::new());
        Ok(self.tokens)
    }

    fn err(&self, offset: usize, msg: &str) -> LexError {
        LexError { offset, msg: msg.to_string() }
    }

    /// `'` [sS] base, possibly after a size.
    fn based_follows(&self, at: usize) -> bool {
        let b = self.b;
        if b.get(at) != Some(&b'\'') {
            return false;
        }
        let mut j = at + 1;
        if matches!(b.get(j), Some(b's' | b'S')) {
            j += 1;
        }
        matches!(b.get(j), Some(b'b' | b'B' | b'o' | b'O' | b'd' | b'D' | b'h' | b'H'))
    }

    fn number(&mut self, start: usize) {
        let b = self.b;
        if b[self.i].is_ascii_digit() {
            while self.i < b.len() && (b[self.i].is_ascii_digit() || b[self.i] == b'_') {
                self.i += 1;
            }
            // Real number or time literal.
            if self.peek(0) == b'.' && self.peek(1).is_ascii_digit() {
                self.i += 1;
                while self.i < b.len() && (b[self.i].is_ascii_digit() || b[self.i] == b'_') {
                    self.i += 1;
                }
            }
            if matches!(self.peek(0), b'e' | b'E')
                && (self.peek(1).is_ascii_digit()
                    || (matches!(self.peek(1), b'+' | b'-') && self.peek(2).is_ascii_digit()))
            {
                self.i += 2;
                while self.i < b.len() && b[self.i].is_ascii_digit() {
                    self.i += 1;
                }
            }
            // `step` appears only in `1step`, the smallest time step.
            for unit in ["fs", "ps", "ns", "us", "ms", "s", "step"] {
                if self.src[self.i..].starts_with(unit)
                    && !is_ident(*b.get(self.i + unit.len()).unwrap_or(&0))
                {
                    self.i += unit.len();
                    break;
                }
            }
            // A size, then spaces, then a base.
            let mut j = self.i;
            while matches!(b.get(j), Some(b' ' | b'\t')) {
                j += 1;
            }
            if !self.based_follows(j) {
                let t = self.src[start..self.i].to_string();
                self.push_token(Kind::Number, start, self.i, t);
                return;
            }
            self.i = j;
        }
        // Base and value.
        self.i += 1;
        if matches!(self.peek(0), b's' | b'S') {
            self.i += 1;
        }
        self.i += 1;
        let mut j = self.i;
        while matches!(b.get(j), Some(b' ' | b'\t')) {
            j += 1;
        }
        if b.get(j).is_some_and(|c| c.is_ascii_hexdigit() || b"xXzZ?_".contains(c)) {
            self.i = j;
            while self.i < b.len() && (b[self.i].is_ascii_hexdigit() || b"xXzZ?_".contains(&b[self.i])) {
                self.i += 1;
            }
        }
        // Spaces inside a based number are dropped.
        let t: String = self.src[start..self.i].chars().filter(|c| !c.is_whitespace()).collect();
        self.push_token(Kind::Number, start, self.i, t);
    }

    fn directive_or_macro(&mut self, start: usize) -> Result<(), LexError> {
        let b = self.b;
        self.i += 1;
        let name_start = self.i;
        while self.i < b.len() && is_ident(b[self.i]) {
            self.i += 1;
        }
        let name = &self.src[name_start..self.i];
        if name.is_empty() {
            return Err(self.err(start, "stray backtick"));
        }
        if LINE_DIRECTIVES.contains(&name) {
            // To the end of the line, following `\` continuations.
            loop {
                while self.i < b.len() && b[self.i] != b'\n' {
                    self.i += 1;
                }
                let line = self.src[start..self.i].trim_end_matches(['\r', ' ', '\t']);
                if line.ends_with('\\') && self.i < b.len() {
                    self.i += 1;
                    continue;
                }
                break;
            }
            // Keep a trailing `// comment` on the directive line attached.
            self.push_directive(start, self.i);
        } else if NAME_DIRECTIVES.contains(&name) {
            while matches!(b.get(self.i), Some(b' ' | b'\t')) {
                self.i += 1;
            }
            while self.i < b.len() && is_ident(b[self.i]) {
                self.i += 1;
            }
            self.push_directive(start, self.i);
        } else if BARE_DIRECTIVES.contains(&name) {
            self.push_directive(start, self.i);
        } else {
            let t = self.src[start..self.i].to_string();
            self.push_token(Kind::Macro, start, self.i, t);
        }
        Ok(())
    }

    fn push_directive(&mut self, start: usize, end: usize) {
        // Directives always sit on their own line.
        let text = &self.src[start..end];
        let lines = self.comment_lines(start, text);
        if let Some(p) = text.rfind('\n') {
            self.line_start = start + p + 1;
        }
        let blank_lines = self.blank_lines();
        self.pending.push(Comment { lines, own_line: true, blank_lines, newline_after: true });
        self.newlines = 0;
        self.at_file_start = false;
    }
}

fn is_bit_string_base(w: &str) -> bool {
    matches!(w.to_ascii_lowercase().as_str(), "b" | "o" | "x" | "d" | "ub" | "uo" | "ux" | "sb" | "so" | "sx")
}

/// The width of `s` in columns, with tab stops every 8 columns. The
/// relative indentation of comment lines and of code kept as written is
/// measured this way. 8 is the width terminals, `git diff` and Emacs
/// verilog-mode (which mixes tabs and spaces) assume, so a line keeps the
/// place its author most likely saw it at.
pub fn columns(s: &str) -> u32 {
    columns_after(0, s)
}

/// The column after `s`, printed starting at column `col`.
fn columns_after(mut col: u32, s: &str) -> u32 {
    const TAB_WIDTH: u32 = 8;
    for c in s.chars() {
        col = if c == '\t' { (col / TAB_WIDTH + 1) * TAB_WIDTH } else { col + 1 };
    }
    col
}

pub fn lex_vhdl(src: &str) -> Result<Vec<Token>, LexError> {
    Lexer {
        sv: false,
        src,
        b: src.as_bytes(),
        i: 0,
        line_start: 0,
        last_col: std::cell::Cell::new((0, 0)),
        tokens: Vec::new(),
        pending: Vec::new(),
        newlines: 0,
        at_file_start: true,
    }
    .run_vhdl()
}

pub fn lex(src: &str, sv: bool) -> Result<Vec<Token>, LexError> {
    Lexer {
        sv,
        src,
        b: src.as_bytes(),
        i: 0,
        line_start: 0,
        last_col: std::cell::Cell::new((0, 0)),
        tokens: Vec::new(),
        pending: Vec::new(),
        newlines: 0,
        at_file_start: true,
    }
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex_sv(s: &str) -> Result<Vec<Token>, LexError> {
        lex(s, true)
    }

    #[test]
    fn sized_number_with_spaces() {
        let t = lex_sv("x = 25'd 27_000_000 + 8 'hFF + 'x;").unwrap();
        let texts: Vec<_> = t.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["x", "=", "25'd27_000_000", "+", "8'hFF", "+", "'x", ";", ""]);
    }

    #[test]
    fn time_literals() {
        let t = lex_sv("#1step #10ns #1.5us #2 s;").unwrap();
        let texts: Vec<_> = t.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["#", "1step", "#", "10ns", "#", "1.5us", "#", "2", "s", ";", ""]);
    }

    #[test]
    fn string_continued_after_crlf() {
        let t = lex_sv("s = \"a \\\r\n b\";\r\n").unwrap();
        assert_eq!(t[2].text, "\"a \\\r\n b\"");
    }

    #[test]
    fn file_and_line_macros_are_not_line_directives() {
        let t = lex_sv("x = `__LINE__; y = 1;").unwrap();
        let texts: Vec<_> = t.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["x", "=", "`__LINE__", ";", "y", "=", "1", ";", ""]);
    }

    #[test]
    fn trailing_and_leading_comments() {
        let t = lex_sv("a; // one\n// two\nb;").unwrap();
        assert_eq!(t[1].trailing.len(), 1);
        assert_eq!(t[2].leading.len(), 1);
        assert!(t[2].leading[0].own_line);
    }
}
