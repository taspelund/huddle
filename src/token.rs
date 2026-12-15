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
    /// A blank line comes before it.
    pub blank_before: bool,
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
    /// A blank line comes right before the token (after its comments).
    pub blank_before: bool,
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
/// and comment texts with white space normalized.
pub fn fingerprint(tokens: &[Token]) -> Vec<String> {
    let mut v = Vec::new();
    let norm = |c: &Comment| {
        c.lines.iter().map(|(_, l)| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
    };
    for t in tokens {
        for c in &t.leading {
            v.push(format!("c:{}", norm(c)));
        }
        if t.ci && t.kind == Kind::Keyword {
            v.push(format!("t:{}", t.text.to_ascii_lowercase()));
        } else {
            v.push(format!("t:{}", t.text));
        }
        for c in &t.trailing {
            v.push(format!("c:{}", norm(c)));
        }
    }
    v
}

