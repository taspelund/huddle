//! Tokens with their comments, shared by the language front ends.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ident,
    Keyword,
    SysIdent,
    Macro,
    Number,
    Str,
    Op,
    Eof,
}

#[derive(Debug, Clone)]
pub struct Comment {
    /// The text, with lines after the first stored with their column
    /// relative to the first line.
    pub lines: Vec<(i32, String)>,
    /// Starts on its own line.
    pub own_line: bool,
    /// Blank lines right before it.
    pub blank_lines: usize,
    /// Code does not follow on its line (always true for line comments
    /// and directives).
    pub newline_after: bool,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: Kind,
    pub text: String,
    /// Byte offsets in the source.
    pub start: usize,
    pub end: usize,
    /// Column of the token in its source line.
    pub col: u32,
    pub leading: Vec<Comment>,
    pub trailing: Vec<Comment>,
    /// The token starts a source line.
    pub own_line: bool,
    /// Blank lines right before the token (after its comments).
    pub blank_lines: usize,
    /// Keywords compare case-insensitively (VHDL).
    pub ci: bool,
}

impl Token {
    pub fn is(&self, s: &str) -> bool {
        matches!(self.kind, Kind::Op | Kind::Keyword)
            && if self.ci { self.text.eq_ignore_ascii_case(s) } else { self.text == s }
    }
}

/// The token and comment stream that formatting must preserve: token texts
/// and comment texts with white space normalized. It is produced one
/// element at a time, so that comparing two streams of a large file does
/// not hold either in memory.
pub fn fingerprint(tokens: &[Token]) -> impl Iterator<Item = String> + '_ {
    let comment = |c: &Comment| {
        let words: Vec<&str> = c.lines.iter().map(|(_, l)| l.trim()).filter(|l| !l.is_empty()).collect();
        format!("c:{}", words.join(" "))
    };
    tokens.iter().flat_map(move |t| {
        let text = if t.ci && t.kind == Kind::Keyword {
            format!("t:{}", t.text.to_ascii_lowercase())
        } else {
            format!("t:{}", t.text)
        };
        let leading = t.leading.iter().map(comment);
        let trailing = t.trailing.iter().map(comment);
        leading.chain(std::iter::once(text)).chain(trailing)
    })
}

