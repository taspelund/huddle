//! SystemVerilog front end: parses the token stream and builds a Doc that
//! describes the possible layouts. It decides nothing about line breaks
//! except where a style rule demands one; the resolver chooses.

pub mod lexer;

use crate::config::{Config, ListStyle};
use crate::doc::{Doc, DocId, SENTINEL};
use lexer::{Comment, Kind, Token};

pub struct Built {
    pub doc: Doc,
    pub items: Vec<DocId>,
    pub warnings: Vec<String>,
}

type PR<T> = Result<T, ()>;

/// Cost, in half lines, of breaking inside an operand. Large, so that the
/// resolver breaks outer structures before inner ones (apfmt's
/// KeepTogether).
const KEEP_TOGETHER: i32 = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctx {
    /// Module, package and generate items.
    Module,
    /// Procedural statements (and block-level declarations).
    Stmt,
}

/// A parsed item: a finished doc, or a row of cells that can be aligned
/// with similar rows next to it. The last cell is never padded.
enum Out {
    Doc(DocId),
    Row(&'static str, Vec<Option<DocId>>),
}

struct Entry {
    first: usize,
    out: Out,
}

/// An element of a comma-separated list, with its comma in the last cell.
struct ListItem {
    first: usize,
    cells: Vec<Option<DocId>>,
    /// Cells join without a space unless padded: `.a(x)`.
    tight: bool,
}

enum E {
    /// A primary, with the first character of its text.
    P(DocId, char),
    Un(DocId, char, Box<E>),
    Bin(Box<E>, DocId, u8, Box<E>),
    Tern(Box<E>, DocId, Box<E>, DocId, Box<E>),
}

impl E {
    fn first_char(&self) -> char {
        match self {
            E::P(_, c) | E::Un(_, c, _) => *c,
            E::Bin(l, ..) | E::Tern(l, ..) => l.first_char(),
        }
    }
}

const DIRECTIONS: &[&str] = &["input", "output", "inout", "ref"];
const TYPE_KEYWORDS: &[&str] = &[
    "wire", "reg", "logic", "bit", "byte", "int", "integer", "shortint", "longint", "time", "real",
    "realtime", "shortreal", "string", "event", "chandle", "tri", "tri0", "tri1", "triand",
    "trior", "trireg", "wand", "wor", "supply0", "supply1", "uwire", "var", "genvar", "void",
    "signed", "unsigned", "const", "static", "automatic", "interconnect", "enum", "struct",
    "union", "packed", "type", "rand", "randc", "local", "protected", "virtual",
];
/// Qualifiers that may come before `function`, `task` or `class`.
const METHOD_QUALIFIERS: &[&str] = &["virtual", "pure", "extern", "static", "local", "protected"];
const OPENERS: &[&str] = &[
    "begin", "fork", "case", "casex", "casez", "randcase", "module", "macromodule", "interface",
    "program", "package", "class", "function", "task", "generate", "specify", "covergroup",
    "property", "sequence", "clocking", "config", "primitive", "table", "checker",
];

fn closes(s: &str) -> bool {
    (s.starts_with("end") && lexer::is_keyword(s)) || matches!(s, "join" | "join_any" | "join_none")
}

fn bin_prec(t: &Token) -> Option<u8> {
    if !matches!(t.kind, Kind::Op | Kind::Keyword) {
        return None;
    }
    Some(match t.text.as_str() {
        "->" | "<->" | "|->" | "|=>" => 1,
        "||" => 3,
        "&&" => 4,
        "|" => 5,
        "^" | "~^" | "^~" => 6,
        "&" => 7,
        "==" | "!=" | "===" | "!==" | "==?" | "!=?" => 8,
        "<" | "<=" | ">" | ">=" | "inside" | "dist" => 9,
        "<<" | ">>" | "<<<" | ">>>" => 10,
        "+" | "-" => 11,
        "*" | "/" | "%" => 12,
        "**" => 13,
        _ => return None,
    })
}

const UNARY: &[&str] = &["+", "-", "!", "~", "&", "~&", "|", "~|", "^", "~^", "^~", "++", "--"];
const ASSIGN_OPS: &[&str] =
    &["=", "<=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "<<<=", ">>>="];

struct P<'a> {
    t: &'a [Token],
    src: &'a str,
    pos: usize,
    d: Doc,
    cfg: &'a Config,
    /// The token whose leading comments the caller emits itself.
    skip: Option<usize>,
    warnings: Vec<String>,
    ind: u32,
    cont: u32,
    /// The furthest token the parser consumed, to report where an
    /// unsupported construct stops parsing.
    furthest: usize,
    /// Inside `[...]`, where arithmetic is written without spaces.
    in_index: u32,
}

pub fn build(src: &str, tokens: &[Token], cfg: &Config) -> Built {
    let mut p = P {
        t: tokens,
        src,
        pos: 0,
        d: Doc::default(),
        cfg,
        skip: None,
        warnings: Vec::new(),
        ind: cfg.indent_width as u32,
        cont: 2 * cfg.indent_width as u32,
        furthest: 0,
        in_index: 0,
    };
    let items = p.file();
    Built { doc: p.d, items, warnings: p.warnings }
}

impl<'a> P<'a> {
    // --- Tokens ----------------------------------------------------------

    fn cur(&self) -> &'a Token {
        &self.t[self.pos]
    }
    fn nth(&self, k: usize) -> &'a Token {
        &self.t[(self.pos + k).min(self.t.len() - 1)]
    }
    fn at(&self, s: &str) -> bool {
        self.cur().is(s)
    }
    fn at_any(&self, v: &[&str]) -> bool {
        v.iter().any(|s| self.at(s))
    }
    fn at_eof(&self) -> bool {
        self.cur().kind == Kind::Eof
    }
    fn sp(&mut self) -> DocId {
        self.d.text(" ")
    }

    fn comment_text(&mut self, c: &Comment) -> DocId {
        let lines = c.lines.iter().map(|(r, s)| (*r, s.clone().into_boxed_str())).collect();
        self.d.raw(lines)
    }

    /// One leading comment: on its own line or inline before the token.
    fn comment_doc(&mut self, c: &Comment, allow_blank: bool) -> DocId {
        let text = self.comment_text(c);
        let mut v = Vec::new();
        if c.own_line {
            v.push(if allow_blank && c.blank_before && self.cfg.blank_lines_upper_bound > 0 {
                self.d.blank()
            } else {
                self.d.brk()
            });
        }
        v.push(text);
        v.push(if c.newline_after { self.d.hard() } else { self.sp() });
        self.d.cat(v)
    }

    fn lead_doc(&mut self, i: usize, allow_blank: bool) -> DocId {
        let t = &self.t[i];
        let v: Vec<DocId> = t.leading.iter().map(|c| self.comment_doc(c, allow_blank)).collect();
        self.d.cat(v)
    }

    fn trail_doc(&mut self, i: usize) -> DocId {
        let t = &self.t[i];
        let mut v = Vec::new();
        for (k, c) in t.trailing.iter().enumerate() {
            let pad = if k == 0 { self.cfg.trailing_comment_spaces.max(1) } else { 1 };
            let mut lines: Vec<(i32, Box<str>)> =
                c.lines.iter().map(|(r, s)| (*r, s.clone().into_boxed_str())).collect();
            lines[0].1 = format!("{SENTINEL}{}{}", " ".repeat(pad), lines[0].1).into();
            let text = self.d.raw(lines);
            v.push(self.d.ignore_overflow(text));
        }
        if !v.is_empty() {
            v.push(self.d.end_line());
        }
        self.d.cat(v)
    }

    /// The doc of token i with its comments.
    fn tok_doc(&mut self, i: usize, with_leading: bool) -> DocId {
        let t = &self.t[i];
        let mut v = Vec::new();
        if with_leading && self.skip != Some(i) && !t.leading.is_empty() {
            v.push(self.lead_doc(i, false));
        }
        v.push(if t.text.contains('\n') { self.d.verbatim(&t.text) } else { self.d.text(t.text.as_str()) });
        if !t.trailing.is_empty() {
            v.push(self.trail_doc(i));
        }
        self.d.cat(v)
    }

    /// Starts a list item or block entry whose leading comments the caller
    /// emits.
    fn begin_item(&mut self) -> usize {
        self.skip = Some(self.pos);
        self.pos
    }

    fn bump(&mut self) -> DocId {
        let i = self.pos;
        if self.cur().kind != Kind::Eof {
            self.pos += 1;
        }
        self.furthest = self.furthest.max(i);
        self.tok_doc(i, true)
    }

    fn eat(&mut self, s: &str) -> Option<DocId> {
        if self.at(s) { Some(self.bump()) } else { None }
    }

    fn expect(&mut self, s: &str) -> PR<DocId> {
        self.eat(s).ok_or(())
    }

    fn ident(&mut self) -> PR<DocId> {
        if self.cur().kind == Kind::Ident || self.cur().kind == Kind::Macro { Ok(self.bump()) } else { Err(()) }
    }

    /// Comments before a closing token, placed at the inner indentation,
    /// and then the token itself.
    fn close_parts(&mut self, i: usize) -> (DocId, DocId) {
        let t = &self.t[i];
        let mut v = Vec::new();
        for c in &t.leading {
            let text = self.comment_text(c);
            if c.own_line {
                v.push(if c.blank_before { self.d.blank() } else { self.d.brk() });
            } else {
                v.push(self.d.text(" "));
            }
            v.push(text);
            if c.newline_after {
                v.push(self.d.hard());
            }
        }
        let inner = self.d.cat(v);
        let saved = self.skip.replace(i);
        let tok = self.tok_doc(i, true);
        self.skip = saved;
        (inner, tok)
    }

    fn expect_close(&mut self, s: &str) -> PR<(DocId, DocId)> {
        if !self.at(s) {
            return Err(());
        }
        let i = self.pos;
        self.pos += 1;
        Ok(self.close_parts(i))
    }

    // --- Layout helpers --------------------------------------------------

    fn join_row(&mut self, cells: &[Option<DocId>]) -> DocId {
        self.join_cells(cells, false)
    }

    fn join_cells(&mut self, cells: &[Option<DocId>], tight: bool) -> DocId {
        let mut v = Vec::new();
        for c in cells.iter().flatten() {
            if !v.is_empty() && !tight {
                v.push(self.sp());
            }
            v.push(*c);
        }
        self.d.cat(v)
    }

    /// Pads the cells of rows into columns.
    fn align_rows(&mut self, rows: &[Vec<Option<DocId>>], tight: bool) -> Vec<DocId> {
        if !self.cfg.align || rows.len() < 2 {
            return rows.iter().map(|r| self.join_cells(r, tight)).collect();
        }
        let widths: Vec<Option<Vec<u32>>> = rows
            .iter()
            .map(|r| {
                r[..r.len().saturating_sub(1)]
                    .iter()
                    .map(|c| match c {
                        None => Some(0),
                        Some(c) => self.d.flat_width(*c),
                    })
                    .collect()
            })
            .collect();
        let ncol = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let mut colw = vec![0u32; ncol];
        let mut present = vec![false; ncol];
        for (r, w) in rows.iter().zip(&widths) {
            if let Some(w) = w {
                for j in 0..w.len() {
                    colw[j] = colw[j].max(w[j]);
                    present[j] |= r[j].is_some();
                }
            }
        }
        let mut out = Vec::new();
        for (r, w) in rows.iter().zip(&widths) {
            let Some(w) = w else {
                out.push(self.join_cells(r, tight));
                continue;
            };
            let mut v = Vec::new();
            for j in 0..w.len() {
                if !present[j] {
                    continue;
                }
                if let Some(c) = r[j] {
                    v.push(c);
                }
                v.push(self.d.spaces((colw[j] - w[j] + 1) as usize));
            }
            if let Some(Some(last)) = r.last() {
                v.push(*last);
            }
            out.push(self.d.cat(v));
        }
        out
    }

    fn breaks_run(&self, first: usize) -> bool {
        let t = &self.t[first];
        t.leading.first().map_or(t.blank_before, |c| c.blank_before)
    }

    /// Aligns runs of rows of the same kind not separated by blank lines
    /// (or, in lists, the whole list).
    fn finish_entries(&mut self, entries: &[Entry]) -> Vec<DocId> {
        self.finish_entries_in(entries, true)
    }

    fn finish_entries_in(&mut self, entries: &[Entry], blank_breaks_run: bool) -> Vec<DocId> {
        let mut docs = vec![0; entries.len()];
        let mut i = 0;
        while i < entries.len() {
            match &entries[i].out {
                Out::Doc(d) => {
                    docs[i] = *d;
                    i += 1;
                }
                Out::Row(kind, _) => {
                    let mut j = i + 1;
                    while j < entries.len()
                        && matches!(&entries[j].out, Out::Row(k, _) if k == kind)
                        && !(blank_breaks_run && self.breaks_run(entries[j].first))
                    {
                        j += 1;
                    }
                    let rows: Vec<Vec<Option<DocId>>> = entries[i..j]
                        .iter()
                        .map(|e| match &e.out {
                            Out::Row(_, cells) => cells.clone(),
                            Out::Doc(_) => unreachable!(),
                        })
                        .collect();
                    for (k, d) in self.align_rows(&rows, *kind == "conn").into_iter().enumerate() {
                        docs[i + k] = d;
                    }
                    i = j;
                }
            }
        }
        docs
    }

    /// Joins block entries, each on its own line, keeping blank lines and
    /// the comments in front of each entry.
    fn assemble(&mut self, entries: &[Entry], top: bool) -> DocId {
        let docs = self.finish_entries(entries);
        let mut v = Vec::new();
        for (n, (e, d)) in entries.iter().zip(docs).enumerate() {
            let t = &self.t[e.first];
            let blank = n > 0 && self.breaks_run(e.first) && self.cfg.blank_lines_upper_bound > 0;
            v.push(if blank { self.d.blank() } else { self.d.brk() });
            for (k, c) in t.leading.iter().enumerate() {
                let text = self.comment_text(c);
                if k > 0 {
                    let b = c.blank_before && self.cfg.blank_lines_upper_bound > 0;
                    v.push(if b { self.d.blank() } else { self.d.brk() });
                }
                v.push(text);
                v.push(if c.newline_after { self.d.hard() } else { self.sp() });
            }
            if !t.leading.is_empty() && t.blank_before && self.cfg.blank_lines_upper_bound > 0 {
                v.push(self.d.blank());
            }
            v.push(d);
        }
        let _ = top;
        self.d.cat(v)
    }

    fn nest_block(&mut self, inner: DocId) -> DocId {
        self.d.nest(self.ind, inner)
    }

    /// The body of a module, interface or package: unlike `begin` blocks,
    /// it keeps a blank line after the header and before the end keyword.
    fn unit_body(&mut self, entries: &[Entry], end_kw: &str) -> PR<(DocId, DocId)> {
        let keep = self.cfg.blank_lines_upper_bound > 0;
        let mut v = Vec::new();
        if keep && entries.first().is_some_and(|e| self.breaks_run(e.first)) {
            v.push(self.d.blank());
        }
        v.push(self.assemble(entries, false));
        let end_tok = &self.t[self.pos];
        let blank_end = keep && !entries.is_empty() && end_tok.leading.is_empty() && end_tok.blank_before;
        let (inner, end) = self.expect_close(end_kw)?;
        v.push(inner);
        if blank_end {
            v.push(self.d.blank());
        }
        let inner = self.d.cat(v);
        Ok((self.nest_block(inner), end))
    }

    /// A comma-separated list between an opening token (already in `open`)
    /// and the closing token `close`.
    fn list(&mut self, open: DocId, items: Vec<ListItem>, close: &str, style: ListStyle, together: bool) -> PR<DocId> {
        let (close_inner, close_tok) = self.expect_close(close)?;
        if items.is_empty() {
            return Ok(self.d.cat(vec![open, close_inner, close_tok]));
        }
        let saved = self.skip;
        let mut flat_items = Vec::new();
        let leads: Vec<DocId> = items
            .iter()
            .map(|it| {
                self.skip = None;
                self.lead_doc(it.first, true)
            })
            .collect();
        self.skip = saved;
        for (it, lead) in items.iter().zip(&leads) {
            let row = self.join_cells(&it.cells, it.tight);
            flat_items.push(self.d.cat(vec![*lead, row]));
        }
        // Vertical layout, aligned in runs separated by blank lines.
        let entries: Vec<Entry> =
            {
                let kind = if items.iter().any(|it| it.tight) { "conn" } else { "item" };
                items.iter().map(|it| Entry { first: it.first, out: Out::Row(kind, it.cells.clone()) }).collect()
            };
        let aligned = self.finish_entries_in(&entries, false);
        let mut vert = Vec::new();
        for (n, ((it, lead), row)) in items.iter().zip(&leads).zip(aligned).enumerate() {
            let blank = n > 0 && self.breaks_run(it.first) && self.cfg.blank_lines_upper_bound > 0;
            vert.push(if blank { self.d.blank() } else { self.d.brk() });
            vert.push(*lead);
            vert.push(row);
        }
        vert.push(close_inner);
        let vert_inner = self.d.cat(vert);
        let nested = self.nest_block(vert_inner);
        let b = self.d.brk();
        let vertical = self.d.cat(vec![open, nested, b, close_tok]);
        if style == ListStyle::Vertical {
            return Ok(vertical);
        }
        let mut joined = Vec::new();
        for (k, it) in flat_items.iter().enumerate() {
            if k > 0 {
                joined.push(self.sp());
            }
            joined.push(*it);
        }
        let joined = self.d.cat(joined);
        let flat_inner = self.d.cat(vec![open, joined, close_inner, close_tok]);
        let flat = self.d.flat(flat_inner);
        let mut res = vertical;
        if together && items.len() > 1 {
            let b1 = self.d.brk();
            let fj = self.d.flat(joined);
            let inner = self.d.cat(vec![b1, fj, close_inner]);
            let nested = self.nest_block(inner);
            let b2 = self.d.brk();
            let tog = self.d.cat(vec![open, nested, b2, close_tok]);
            res = self.d.alt(tog, res);
        }
        Ok(self.d.alt(flat, res))
    }

    // --- File and fallback ------------------------------------------------

    fn file(&mut self) -> Vec<DocId> {
        let mut items = Vec::new();
        let mut entries = Vec::new();
        while !self.at_eof() {
            let e = self.entry(Ctx::Module);
            entries.push(e);
        }
        // Top-level items are resolved one by one, so each carries its own
        // separator and comments.
        let docs = self.finish_entries(&entries);
        for (n, (e, d)) in entries.iter().zip(docs).enumerate() {
            let one = [Entry { first: e.first, out: Out::Doc(d) }];
            let doc = self.assemble(&one, true);
            let blank = n > 0 && self.breaks_run(e.first) && self.cfg.blank_lines_upper_bound > 0;
            let item = if blank {
                let b = self.d.blank();
                self.d.cat(vec![b, doc])
            } else {
                doc
            };
            items.push(item);
        }
        let eof = self.pos;
        if !self.t[eof].leading.is_empty() {
            let (inner, _) = self.close_parts(eof);
            items.push(inner);
        }
        items
    }

    /// Parses one block entry; the entry's first-token comments are left
    /// to `assemble`.
    fn entry(&mut self, ctx: Ctx) -> Entry {
        let first = self.begin_item();
        self.skip = Some(first);
        let out = self.item(ctx);
        Entry { first, out }
    }

    fn item(&mut self, ctx: Ctx) -> Out {
        let start = self.pos;
        let skip = self.skip;
        let furthest = std::mem::replace(&mut self.furthest, start);
        let out = match self.try_item(ctx) {
            Ok(o) if self.pos > start => o,
            _ => {
                let stop = self.furthest;
                self.pos = start;
                self.skip = skip;
                Out::Doc(self.fallback(stop))
            }
        };
        self.furthest = self.furthest.max(furthest);
        out
    }

    fn line_of(&self, offset: usize) -> usize {
        self.src[..offset].matches('\n').count() + 1
    }

    /// Copies an unsupported construct as written, adjusting only its
    /// indentation, up to the end of the statement or block.
    fn fallback(&mut self, stop: usize) -> DocId {
        let start = self.pos;
        let mut depth = 0i32;
        let mut blocks = 0i32;
        let opened = self.cur().is_keyword_opener(self.t, start);
        loop {
            let t = self.cur();
            if t.kind == Kind::Eof {
                break;
            }
            if t.kind == Kind::Keyword && closes(&t.text) {
                if blocks == 0 {
                    if self.pos == start {
                        self.pos += 1;
                    }
                    break;
                }
                blocks -= 1;
                self.pos += 1;
                if blocks == 0 && opened && depth == 0 {
                    // `end : label`
                    if self.at(":") && self.nth(1).kind == Kind::Ident {
                        self.pos += 2;
                    }
                    break;
                }
                continue;
            }
            if t.kind == Kind::Keyword && t.is_keyword_opener(self.t, self.pos) {
                blocks += 1;
            }
            match t.text.as_str() {
                "(" | "[" | "{" | "'{" if t.kind == Kind::Op => depth += 1,
                ")" | "]" | "}" if t.kind == Kind::Op => depth -= 1,
                _ => {}
            }
            self.pos += 1;
            if t.is(";") && depth <= 0 && blocks == 0 {
                break;
            }
            if t.is("}") && depth == 0 && blocks == 0 && self.cur().kind != Kind::Op {
                break;
            }
        }
        let end = self.pos.max(start + 1).min(self.t.len() - 1);
        self.pos = end;
        let (first, last) = (&self.t[start], &self.t[end - 1]);
        let near = &self.t[(stop + 1).min(self.t.len() - 1)];
        self.warnings.push(format!(
            "line {}: unsupported syntax, kept as written (stopped at `{}` on line {})",
            self.line_of(first.start),
            near.text.trim(),
            self.line_of(near.start)
        ));
        let lead = if self.skip == Some(start) { self.d.nil() } else { self.lead_doc(start, false) };
        let text = &self.src[first.start..last.end];
        let base = first.col as i32;
        let lines: Vec<(i32, Box<str>)> = text
            .split('\n')
            .enumerate()
            .map(|(n, l)| {
                let l = l.trim_end();
                if n == 0 {
                    (0, l.into())
                } else {
                    let ind = l.chars().take_while(|c| c.is_whitespace()).count() as i32;
                    let t = l.trim_start();
                    (if t.is_empty() { 0 } else { ind - base }, t.into())
                }
            })
            .collect();
        let multiline_token = self.t[start..end].iter().any(|t| t.text.contains('\n'));
        let raw = if multiline_token { self.d.verbatim(text) } else { self.d.raw(lines) };
        let trail = self.trail_doc(end - 1);
        self.d.cat(vec![lead, raw, trail])
    }

    // --- Items and statements ---------------------------------------------

    fn try_item(&mut self, ctx: Ctx) -> PR<Out> {
        let t = self.cur();
        if t.kind == Kind::Keyword {
            match t.text.as_str() {
                "module" | "macromodule" | "interface" | "program" => return self.module().map(Out::Doc),
                "package" => return self.package().map(Out::Doc),
                "begin" | "fork" => return self.block(ctx).map(Out::Doc),
                "class" => return self.class(Vec::new()).map(Out::Doc),
                "generate" => return self.generate().map(Out::Doc),
                "if" => return self.if_stmt(ctx).map(Out::Doc),
                "unique" | "unique0" | "priority" => {
                    return if self.nth(1).is("if") { self.if_stmt(ctx) } else { self.case_stmt(ctx) }
                        .map(Out::Doc);
                }
                "case" | "casex" | "casez" => return self.case_stmt(ctx).map(Out::Doc),
                "for" => return self.for_stmt(ctx).map(Out::Doc),
                "while" | "repeat" | "foreach" => return self.loop_stmt(ctx).map(Out::Doc),
                "forever" => {
                    let kw = self.bump();
                    let body = self.body(ctx)?;
                    return Ok(Out::Doc(self.d.cat(vec![kw, body])));
                }
                "do" => return self.do_while().map(Out::Doc),
                "always" | "always_comb" | "always_ff" | "always_latch" | "initial" | "final" => {
                    return self.process().map(Out::Doc);
                }
                "assign" if ctx == Ctx::Module => return self.cont_assign(),
                "parameter" | "localparam" => return self.param_decl(),
                "typedef" => return self.typedef(),
                "import" | "export" => return self.import().map(Out::Doc),
                "function" | "task" => return self.subroutine(Vec::new()).map(Out::Doc),
                "return" => {
                    let kw = self.bump();
                    let mut v = vec![kw];
                    if !self.at(";") {
                        v.push(self.sp());
                        let e = self.expr()?;
                        v.push(self.edoc(e));
                    }
                    v.push(self.expect(";")?);
                    return Ok(Out::Doc(self.d.cat(v)));
                }
                "break" | "continue" => {
                    let kw = self.bump();
                    let semi = self.expect(";")?;
                    return Ok(Out::Doc(self.d.cat(vec![kw, semi])));
                }
                "super" | "this" | "void" | "new" if ctx == Ctx::Stmt => return self.expr_stmt(),
                "disable" | "wait" if self.nth(1).is("fork") => {
                    let kw = self.bump();
                    let s = self.sp();
                    let f = self.bump();
                    let semi = self.expect(";")?;
                    return Ok(Out::Doc(self.d.cat(vec![kw, s, f, semi])));
                }
                "disable" => {
                    let kw = self.bump();
                    let s = self.sp();
                    let e = self.expr()?;
                    let e = self.edoc(e);
                    let semi = self.expect(";")?;
                    return Ok(Out::Doc(self.d.cat(vec![kw, s, e, semi])));
                }
                "wait" => {
                    let kw = self.bump();
                    let s = self.sp();
                    let open = self.expect("(")?;
                    let e = self.expr()?;
                    let e = self.edoc(e);
                    let close = self.expect(")")?;
                    let body = self.body_or_semi(ctx)?;
                    return Ok(Out::Doc(self.d.cat(vec![kw, s, open, e, close, body])));
                }
                _ => {}
            }
            if METHOD_QUALIFIERS.contains(&t.text.as_str()) {
                let mut k = 0;
                while self.nth(k).kind == Kind::Keyword && METHOD_QUALIFIERS.contains(&self.nth(k).text.as_str()) {
                    k += 1;
                }
                if matches!(self.nth(k).text.as_str(), "function" | "task" | "class") {
                    let mut quals = Vec::new();
                    for _ in 0..k {
                        quals.push(self.bump());
                        quals.push(self.sp());
                    }
                    return if self.at("class") { self.class(quals) } else { self.subroutine(quals) }.map(Out::Doc);
                }
            }
            if self.starts_decl() {
                return self.decl(ctx);
            }
            return Err(());
        }
        if t.is(";") {
            return Ok(Out::Doc(self.bump()));
        }
        if (t.is("->") || t.is("->>")) && ctx == Ctx::Stmt {
            let op = self.bump();
            let s = self.sp();
            let e = self.expr()?;
            let e = self.edoc(e);
            let semi = self.expect(";")?;
            return Ok(Out::Doc(self.d.cat(vec![op, s, e, semi])));
        }
        if t.is("@") || t.is("#") {
            let c = self.timing()?;
            let body = self.body_or_semi(ctx)?;
            return Ok(Out::Doc(self.d.cat(vec![c, body])));
        }
        if t.kind == Kind::Ident {
            if ctx == Ctx::Module && self.looks_like_instance() {
                return self.instance().map(Out::Doc);
            }
            if self.looks_like_decl() {
                return self.decl(ctx);
            }
        }
        if ctx == Ctx::Stmt || t.kind == Kind::Macro || t.kind == Kind::SysIdent {
            return self.expr_stmt();
        }
        Err(())
    }

    fn starts_decl(&self) -> bool {
        let t = self.cur();
        t.kind == Kind::Keyword
            && (DIRECTIONS.contains(&t.text.as_str()) || TYPE_KEYWORDS.contains(&t.text.as_str()))
    }

    /// Skips a balanced group starting at token index i; returns the index
    /// after it.
    fn skip_group(&self, mut i: usize) -> usize {
        let mut depth = 0;
        loop {
            let t = &self.t[i];
            if t.kind == Kind::Eof {
                return i;
            }
            if t.kind == Kind::Op {
                match t.text.as_str() {
                    "(" | "[" | "{" | "'{" => depth += 1,
                    ")" | "]" | "}" => {
                        depth -= 1;
                        if depth <= 0 {
                            return i + 1;
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
    }

    /// After an identifier (and an optional `#(...)`): an instance name
    /// with optional dimensions, then `(`.
    fn looks_like_instance(&self) -> bool {
        let mut i = self.pos + 1;
        if self.t[i].is("#") {
            if !self.t[i + 1].is("(") {
                return false;
            }
            i = self.skip_group(i + 1);
        }
        if self.t[i].kind != Kind::Ident {
            return false;
        }
        i += 1;
        while self.t[i].is("[") {
            i = self.skip_group(i);
        }
        self.t[i].is("(")
    }

    /// A user-defined type followed by a name: `t x`, `p::t x`, `t [3:0] x`.
    fn looks_like_decl(&self) -> bool {
        let mut i = self.pos + 1;
        while self.t[i].is("::") && self.t[i + 1].kind == Kind::Ident {
            i += 2;
        }
        if self.t[i].is("#") && self.t[i + 1].is("(") {
            i = self.skip_group(i + 1);
        }
        while self.t[i].is("[") {
            i = self.skip_group(i);
        }
        self.t[i].kind == Kind::Ident
            && matches!(self.t[i + 1].text.as_str(), ";" | "," | "=" | "[")
            && self.t[i + 1].kind == Kind::Op
    }

    /// Parses statements or items until one of the end keywords.
    fn entries_until(&mut self, ctx: Ctx, ends: &[&str]) -> Vec<Entry> {
        let mut v = Vec::new();
        while !self.at_eof() && !self.at_any(ends) {
            v.push(self.entry(ctx));
        }
        v
    }

    /// `begin [: label] ... end [: label]` or `fork ... join`.
    fn block(&mut self, ctx: Ctx) -> PR<DocId> {
        let ends: &[&str] = if self.at("fork") { &["join", "join_any", "join_none"] } else { &["end"] };
        let mut head = vec![self.bump()];
        if self.at(":") {
            head.push(self.sp());
            head.push(self.bump());
            head.push(self.sp());
            head.push(self.ident()?);
        }
        let entries = self.entries_until(ctx, ends);
        let body = self.assemble(&entries, false);
        let end_kw = self.cur().text.clone();
        if !ends.contains(&end_kw.as_str()) {
            return Err(());
        }
        let (inner, end) = self.expect_close(&end_kw)?;
        let label = self.end_label()?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    fn end_label(&mut self) -> PR<DocId> {
        if self.at(":") {
            let s = self.sp();
            let c = self.bump();
            let s2 = self.sp();
            let n = self.ident()?;
            Ok(self.d.cat(vec![s, c, s2, n]))
        } else {
            Ok(self.d.nil())
        }
    }

    /// The body of `if`, `for`, `always`, ...: a block on the same line, or
    /// another statement on the same line if it fits on one line,
    /// otherwise on the next line.
    fn body(&mut self, ctx: Ctx) -> PR<DocId> {
        let s = self.sp();
        if self.at("begin") || self.at("fork") {
            let b = self.block(ctx)?;
            return Ok(self.d.cat(vec![s, b]));
        }
        let stmt = match self.item(ctx) {
            Out::Doc(d) => d,
            Out::Row(_, cells) => self.join_row(&cells),
        };
        let same = self.d.cat(vec![s, stmt]);
        let same = self.d.flat(same);
        let b = self.d.brk();
        let next = self.d.cat(vec![b, stmt]);
        let next = self.nest_block(next);
        Ok(self.d.alt(same, next))
    }

    fn body_or_semi(&mut self, ctx: Ctx) -> PR<DocId> {
        if self.at(";") { Ok(self.bump()) } else { self.body(ctx) }
    }

    fn paren_expr(&mut self) -> PR<DocId> {
        let open = self.expect("(")?;
        let e = self.expr()?;
        let e = self.edoc(e);
        let close = self.expect(")")?;
        Ok(self.d.cat(vec![open, e, close]))
    }

    fn if_stmt(&mut self, ctx: Ctx) -> PR<DocId> {
        let mut v = Vec::new();
        if self.at_any(&["unique", "unique0", "priority"]) {
            v.push(self.bump());
            v.push(self.sp());
        }
        v.push(self.expect("if")?);
        v.push(self.sp());
        v.push(self.paren_expr()?);
        let then_block = self.at("begin");
        v.push(self.body(ctx)?);
        if self.at("else") {
            let ends_line = self.t[self.pos - 1].trailing.is_empty();
            v.push(if then_block && ends_line { self.sp() } else { self.d.brk() });
            v.push(self.bump());
            if self.at("if") {
                v.push(self.sp());
                v.push(self.if_stmt(ctx)?);
            } else {
                v.push(self.body(ctx)?);
            }
        }
        Ok(self.d.cat(v))
    }

    fn case_stmt(&mut self, ctx: Ctx) -> PR<DocId> {
        let mut head = Vec::new();
        if self.at_any(&["unique", "unique0", "priority"]) {
            head.push(self.bump());
            head.push(self.sp());
        }
        if !self.at_any(&["case", "casex", "casez"]) {
            return Err(());
        }
        head.push(self.bump());
        head.push(self.sp());
        head.push(self.paren_expr()?);
        if self.at("inside") {
            head.push(self.sp());
            head.push(self.bump());
        }
        let mut entries = Vec::new();
        while !self.at_eof() && !self.at("endcase") {
            let first = self.begin_item();
            self.skip = Some(first);
            let start = self.pos;
            let out = match self.case_item(ctx) {
                Ok(o) => o,
                Err(()) => {
                    let stop = self.furthest;
                    self.pos = start;
                    self.skip = Some(first);
                    Out::Doc(self.fallback(stop))
                }
            };
            entries.push(Entry { first, out });
        }
        let body = self.assemble(&entries, false);
        let (inner, end) = self.expect_close("endcase")?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end]))
    }

    fn case_item(&mut self, ctx: Ctx) -> PR<Out> {
        let mut label = Vec::new();
        if self.at("default") {
            label.push(self.bump());
        } else {
            loop {
                let e = self.expr()?;
                label.push(self.edoc(e));
                if self.at(",") {
                    label.push(self.bump());
                    // Labels fill lines, wrapping after a comma.
                    let s = self.sp();
                    let b = self.d.brk();
                    label.push(self.d.alt(s, b));
                } else {
                    break;
                }
            }
        }
        if self.at(":") {
            label.push(self.bump());
        } else if !self.t[self.pos - 1].is("default") {
            return Err(());
        }
        let label = self.d.cat(label);
        if self.at("begin") {
            let b = self.block(ctx)?;
            let s = self.sp();
            return Ok(Out::Doc(self.d.cat(vec![label, s, b])));
        }
        let stmt = match self.item(ctx) {
            Out::Doc(d) => d,
            Out::Row(_, cells) => self.join_row(&cells),
        };
        Ok(Out::Row("case", vec![Some(label), Some(stmt)]))
    }

    fn for_stmt(&mut self, ctx: Ctx) -> PR<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let open = self.expect("(")?;
        let mut v = vec![kw, s, open];
        // Initialization: optional type, then assignments.
        while self.at_any(&["genvar", "int", "integer", "automatic", "var", "logic", "bit", "byte", "longint", "shortint"])
            || (self.at("unsigned") || self.at("signed"))
        {
            v.push(self.bump());
            v.push(self.sp());
        }
        v.push(self.assign_list(";")?);
        v.push(self.expect(";")?);
        if !self.at(";") {
            v.push(self.sp());
            let e = self.expr()?;
            v.push(self.edoc(e));
        }
        v.push(self.expect(";")?);
        if !self.at(")") {
            v.push(self.sp());
            v.push(self.assign_list(")")?);
        }
        v.push(self.expect(")")?);
        v.push(self.body(ctx)?);
        Ok(self.d.cat(v))
    }

    /// `a = 1, b++` inside `for (...)`.
    fn assign_list(&mut self, end: &str) -> PR<DocId> {
        let mut v = Vec::new();
        while !self.at(end) {
            let lhs = self.unary()?;
            v.push(self.edoc(lhs));
            if self.at_any(ASSIGN_OPS) {
                v.push(self.sp());
                v.push(self.bump());
                v.push(self.sp());
                let e = self.expr()?;
                v.push(self.edoc(e));
            } else if self.at("++") || self.at("--") {
                v.push(self.bump());
            }
            if self.at(",") {
                v.push(self.bump());
                v.push(self.sp());
            } else if !self.at(end) {
                return Err(());
            }
        }
        Ok(self.d.cat(v))
    }

    fn loop_stmt(&mut self, ctx: Ctx) -> PR<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let cond = self.paren_expr()?;
        let body = self.body(ctx)?;
        Ok(self.d.cat(vec![kw, s, cond, body]))
    }

    fn do_while(&mut self) -> PR<DocId> {
        let kw = self.bump();
        let block = self.at("begin");
        let body = self.body(Ctx::Stmt)?;
        let sep = if block { self.sp() } else { self.d.brk() };
        let w = self.expect("while")?;
        let s = self.sp();
        let cond = self.paren_expr()?;
        let semi = self.expect(";")?;
        Ok(self.d.cat(vec![kw, body, sep, w, s, cond, semi]))
    }

    /// `@(...)`, `@*`, `@name`, `#delay`.
    fn timing(&mut self) -> PR<DocId> {
        if self.at("#") {
            let h = self.bump();
            let v = if self.at("(") { self.paren_expr()? } else { self.primary()? };
            return Ok(self.d.cat(vec![h, v]));
        }
        let at = self.expect("@")?;
        if self.at("*") {
            let s = self.bump();
            return Ok(self.d.cat(vec![at, s]));
        }
        if !self.at("(") {
            let n = self.ident()?;
            return Ok(self.d.cat(vec![at, n]));
        }
        let open = self.bump();
        let mut v = vec![at, open];
        if self.at("*") {
            v.push(self.bump());
        } else {
            loop {
                if self.at_any(&["posedge", "negedge", "edge"]) {
                    v.push(self.bump());
                    v.push(self.sp());
                }
                let e = self.expr()?;
                v.push(self.edoc(e));
                if self.at("iff") {
                    v.push(self.sp());
                    v.push(self.bump());
                    v.push(self.sp());
                    let e = self.expr()?;
                    v.push(self.edoc(e));
                }
                if self.at("or") {
                    v.push(self.sp());
                    v.push(self.bump());
                    v.push(self.sp());
                } else if self.at(",") {
                    v.push(self.bump());
                    v.push(self.sp());
                } else {
                    break;
                }
            }
        }
        v.push(self.expect(")")?);
        Ok(self.d.cat(v))
    }

    fn process(&mut self) -> PR<DocId> {
        let mut v = vec![self.bump()];
        if self.at("@") || self.at("#") {
            v.push(self.sp());
            v.push(self.timing()?);
        }
        v.push(self.body(Ctx::Stmt)?);
        Ok(self.d.cat(v))
    }

    fn generate(&mut self) -> PR<DocId> {
        let kw = self.bump();
        let entries = self.entries_until(Ctx::Module, &["endgenerate"]);
        let body = self.assemble(&entries, false);
        let (inner, end) = self.expect_close("endgenerate")?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        Ok(self.d.cat(vec![kw, nested, b, end]))
    }

    /// `lhs = rhs;` with the right side on the same line or the next one.
    fn rhs(&mut self, op: DocId) -> PR<DocId> {
        let mut pre = Vec::new();
        if self.at("#") || self.at("@") {
            pre.push(self.timing()?);
            pre.push(self.sp());
        }
        let e = self.expr()?;
        let e = self.edoc(e);
        pre.push(e);
        let rhs = self.d.cat(pre);
        let s = self.sp();
        let same = self.d.cat(vec![op, s, rhs]);
        let b = self.d.brk();
        let inner = self.d.cat(vec![b, rhs]);
        let nested = self.d.nest(self.cont, inner);
        let next = self.d.cat(vec![op, nested]);
        let next = self.d.cost(1, next);
        Ok(self.d.alt(same, next))
    }

    fn expr_stmt(&mut self) -> PR<Out> {
        let lhs = self.unary()?;
        let lhs = self.edoc(lhs);
        if self.at_any(ASSIGN_OPS) {
            let op = self.bump();
            let rhs = self.rhs(op)?;
            let semi = self.expect(";")?;
            let rest = self.d.cat(vec![rhs, semi]);
            return Ok(Out::Row("assign", vec![Some(lhs), Some(rest)]));
        }
        let mut v = vec![lhs];
        if self.at("++") || self.at("--") {
            v.push(self.bump());
        }
        if self.at(";") {
            v.push(self.bump());
        } else if self.t[self.pos - 1].kind != Kind::Op || self.t[self.pos - 1].is(")") {
            // A macro call needs no semicolon.
            if !matches!(self.t[self.pos.saturating_sub(1)].kind, Kind::Macro | Kind::Op) {
                return Err(());
            }
            if !self.t.iter().take(self.pos).rev().any(|t| t.kind == Kind::Macro) {
                return Err(());
            }
        } else {
            return Err(());
        }
        Ok(Out::Doc(self.d.cat(v)))
    }

    fn cont_assign(&mut self) -> PR<Out> {
        let mut kw = self.bump();
        if self.at("#") {
            let s = self.sp();
            let delay = self.timing()?;
            kw = self.d.cat(vec![kw, s, delay]);
        }
        let mut assigns = Vec::new();
        loop {
            let lhs = self.unary()?;
            let lhs = self.edoc(lhs);
            let op = self.expect("=")?;
            let rhs = self.rhs(op)?;
            assigns.push((lhs, rhs));
            if self.at(",") {
                let c = self.bump();
                let last = assigns.last_mut().unwrap();
                last.1 = self.d.cat(vec![last.1, c]);
            } else {
                break;
            }
        }
        let semi = self.expect(";")?;
        if assigns.len() == 1 {
            let (lhs, rhs) = assigns[0];
            let rest = self.d.cat(vec![rhs, semi]);
            return Ok(Out::Row("cont_assign", vec![Some(kw), Some(lhs), Some(rest)]));
        }
        let mut v = vec![kw];
        let mut inner = Vec::new();
        for (lhs, rhs) in assigns {
            inner.push(self.d.brk());
            let s = self.sp();
            inner.push(self.d.cat(vec![lhs, s, rhs]));
        }
        inner.push(semi);
        let inner = self.d.cat(inner);
        v.push(self.d.nest(self.cont, inner));
        Ok(Out::Doc(self.d.cat(v)))
    }

    // --- Declarations -----------------------------------------------------

    /// Type keywords, a user type, signing, and packed dimensions, as one
    /// cell (`logic [7:0]`), so that names line up after the longest type.
    fn type_cell(&mut self) -> PR<Option<DocId>> {
        let (ty, dims) = self.data_type()?;
        Ok(match (ty, dims) {
            (Some(t), Some(d)) => {
                let s = self.sp();
                Some(self.d.cat(vec![t, s, d]))
            }
            (t, d) => t.or(d),
        })
    }

    /// Type keywords, a user type, signing, and packed dimensions. Returns
    /// (type, dims).
    fn data_type(&mut self) -> PR<(Option<DocId>, Option<DocId>)> {
        let mut ty = Vec::new();
        loop {
            let t = self.cur();
            if t.is("enum") {
                ty.push(self.enum_type()?);
            } else if t.is("struct") || t.is("union") {
                ty.push(self.struct_type()?);
            } else if t.kind == Kind::Keyword && TYPE_KEYWORDS.contains(&t.text.as_str()) {
                if !ty.is_empty() {
                    ty.push(self.sp());
                }
                ty.push(self.bump());
                continue;
            } else if t.kind == Kind::Ident && self.ident_is_type() {
                if !ty.is_empty() {
                    ty.push(self.sp());
                }
                ty.push(self.bump());
                while self.at("::") || (self.at(".") && self.nth(1).kind == Kind::Ident) {
                    ty.push(self.bump());
                    ty.push(self.bump());
                }
                if self.at("#") {
                    let h = self.bump();
                    let (open, items) = self.conn_items(")")?;
                    let open = self.d.cat(vec![h, open]);
                    ty.push(self.list(open, items, ")", ListStyle::Auto, true)?);
                }
                continue;
            }
            break;
        }
        let dims = self.dims()?;
        let ty = if ty.is_empty() { None } else { Some(self.d.cat(ty)) };
        Ok((ty, dims))
    }

    /// An identifier is a type when a name follows it (after a scope,
    /// parameters or packed dimensions).
    fn ident_is_type(&self) -> bool {
        let mut i = self.pos + 1;
        while (self.t[i].is("::") || self.t[i].is(".")) && self.t[i + 1].kind == Kind::Ident {
            i += 2;
        }
        if self.t[i].is("#") && self.t[i + 1].is("(") {
            i = self.skip_group(i + 1);
        }
        while self.t[i].is("[") {
            i = self.skip_group(i);
        }
        self.t[i].kind == Kind::Ident
    }

    fn dims(&mut self) -> PR<Option<DocId>> {
        let mut v = Vec::new();
        while self.at("[") {
            v.push(self.select()?);
        }
        Ok(if v.is_empty() { None } else { Some(self.d.cat(v)) })
    }

    fn enum_type(&mut self) -> PR<DocId> {
        let kw = self.bump();
        let mut head = vec![kw];
        let (ty, dims) = self.data_type()?;
        for c in [ty, dims].into_iter().flatten() {
            head.push(self.sp());
            head.push(c);
        }
        head.push(self.sp());
        let open = self.expect("{")?;
        head.push(open);
        let mut items = Vec::new();
        while !self.at("}") && !self.at_eof() {
            let first = self.begin_item();
            let name = self.ident()?;
            let mut v = vec![name];
            if let Some(d) = self.dims()? {
                v.push(d);
            }
            if self.at("=") {
                v.push(self.sp());
                v.push(self.bump());
                v.push(self.sp());
                let e = self.expr()?;
                v.push(self.edoc(e));
            }
            if self.at(",") {
                v.push(self.bump());
            }
            let cell = self.d.cat(v);
            items.push(ListItem { first, cells: vec![Some(cell)], tight: false });
        }
        let open = self.d.cat(head);
        self.list(open, items, "}", ListStyle::Auto, false)
    }

    fn struct_type(&mut self) -> PR<DocId> {
        let mut head = vec![self.bump()];
        while self.at_any(&["packed", "signed", "unsigned", "tagged"]) {
            head.push(self.sp());
            head.push(self.bump());
        }
        head.push(self.sp());
        head.push(self.expect("{")?);
        let entries = self.entries_until(Ctx::Stmt, &["}"]);
        let body = self.assemble(&entries, false);
        let (inner, close) = self.expect_close("}")?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, close]))
    }

    /// One declarator: name, unpacked dimensions, optional `= value`.
    /// Returns (name cell, value cell).
    fn declarator(&mut self) -> PR<(DocId, Option<DocId>)> {
        let name = self.ident()?;
        let mut v = vec![name];
        if let Some(d) = self.dims()? {
            v.push(self.sp());
            v.push(d);
        }
        let name = self.d.cat(v);
        if self.at("=") {
            let op = self.bump();
            let rhs = self.rhs(op)?;
            return Ok((name, Some(rhs)));
        }
        Ok((name, None))
    }

    fn decl(&mut self, _ctx: Ctx) -> PR<Out> {
        let dir = if self.at_any(DIRECTIONS) { Some(self.bump()) } else { None };
        let ty = self.type_cell()?;
        let mut decls = Vec::new();
        loop {
            let (name, value) = self.declarator()?;
            let comma = self.eat(",");
            decls.push((name, value, comma));
            if comma.is_none() {
                break;
            }
        }
        let semi = self.expect(";")?;
        let mut cells = vec![dir, ty];
        if decls.len() == 1 {
            let (name, value, _) = decls[0];
            match value {
                Some(v) => {
                    cells.push(Some(name));
                    cells.push(Some(self.d.cat(vec![v, semi])));
                }
                None => cells.push(Some(self.d.cat(vec![name, semi]))),
            }
        } else {
            let mut v = Vec::new();
            for (k, (name, value, comma)) in decls.into_iter().enumerate() {
                if k > 0 {
                    v.push(self.sp());
                }
                v.push(name);
                if let Some(val) = value {
                    v.push(self.sp());
                    v.push(val);
                }
                if let Some(c) = comma {
                    v.push(c);
                }
            }
            v.push(semi);
            cells.push(Some(self.d.cat(v)));
        }
        Ok(Out::Row("decl", cells))
    }

    fn param_decl(&mut self) -> PR<Out> {
        let kw = self.bump();
        let mut cells = vec![Some(kw)];
        let ty = if self.at("type") { Some(self.bump()) } else { self.type_cell()? };
        cells.push(ty);
        let mut decls = Vec::new();
        loop {
            let (name, value) = self.declarator()?;
            let comma = self.eat(",");
            decls.push((name, value, comma));
            if comma.is_none() {
                break;
            }
        }
        let semi = self.expect(";")?;
        if decls.len() == 1 && decls[0].1.is_some() {
            let (name, value, _) = decls[0];
            cells.push(Some(name));
            cells.push(Some(self.d.cat(vec![value.unwrap(), semi])));
            return Ok(Out::Row("param", cells));
        }
        let mut v = Vec::new();
        for (k, (name, value, comma)) in decls.into_iter().enumerate() {
            if k > 0 {
                v.push(self.sp());
            }
            v.push(name);
            if let Some(val) = value {
                v.push(self.sp());
                v.push(val);
            }
            if let Some(c) = comma {
                v.push(c);
            }
        }
        v.push(semi);
        cells.push(Some(self.d.cat(v)));
        Ok(Out::Row("param", cells))
    }

    fn typedef(&mut self) -> PR<Out> {
        let kw = self.bump();
        if self.at("class") || self.at("interface") {
            let c = self.bump();
            let s1 = self.sp();
            let s2 = self.sp();
            let name = self.ident()?;
            let semi = self.expect(";")?;
            return Ok(Out::Doc(self.d.cat(vec![kw, s1, c, s2, name, semi])));
        }
        let ty = self.type_cell()?;
        let name = self.ident()?;
        let mut n = vec![name];
        if let Some(d) = self.dims()? {
            n.push(self.sp());
            n.push(d);
        }
        n.push(self.expect(";")?);
        let name = self.d.cat(n);
        Ok(Out::Row("typedef", vec![Some(kw), ty, Some(name)]))
    }

    fn import(&mut self) -> PR<DocId> {
        let kw = self.bump();
        let mut v = vec![kw, self.d.text(" ")];
        loop {
            if self.cur().kind == Kind::Str {
                // import "DPI-C" ... is not supported.
                return Err(());
            }
            v.push(self.ident()?);
            while self.at("::") {
                v.push(self.bump());
                if self.at("*") { v.push(self.bump()) } else { v.push(self.ident()?) }
            }
            if self.at(",") {
                v.push(self.bump());
                v.push(self.sp());
            } else {
                break;
            }
        }
        v.push(self.expect(";")?);
        Ok(self.d.cat(v))
    }

    /// An ANSI port or a subroutine argument: direction, type, dims, name.
    fn port_item(&mut self, end: &str) -> PR<ListItem> {
        let first = self.begin_item();
        let dir = if self.at_any(DIRECTIONS) { Some(self.bump()) } else { None };
        let ty = self.type_cell()?;
        let (name, value) = self.declarator()?;
        let mut cells = vec![dir, ty];
        match value {
            Some(v) => {
                cells.push(Some(name));
                cells.push(Some(v));
            }
            None => cells.push(Some(name)),
        }
        self.list_comma(&mut cells, end)?;
        Ok(ListItem { first, cells, tight: false })
    }

    /// Appends the separating comma to the last cell, or checks that the
    /// list ends here.
    fn list_comma(&mut self, cells: &mut [Option<DocId>], end: &str) -> PR<()> {
        if self.at(",") {
            let c = self.bump();
            let last = cells.last_mut().unwrap();
            *last = Some(match *last {
                Some(d) => self.d.cat(vec![d, c]),
                None => c,
            });
            Ok(())
        } else if self.at(end) {
            Ok(())
        } else {
            Err(())
        }
    }

    fn param_item(&mut self) -> PR<ListItem> {
        let first = self.begin_item();
        let kw = if self.at("parameter") || self.at("localparam") { Some(self.bump()) } else { None };
        let ty = if self.at("type") { Some(self.bump()) } else { self.type_cell()? };
        let (name, value) = self.declarator()?;
        let mut cells = vec![kw, ty, Some(name)];
        if let Some(v) = value {
            cells.push(Some(v));
        }
        self.list_comma(&mut cells, ")")?;
        Ok(ListItem { first, cells, tight: false })
    }

    fn module(&mut self) -> PR<DocId> {
        let kw = self.bump();
        let end_kw = match self.t[self.pos - 1].text.as_str() {
            "interface" => "endinterface",
            "program" => "endprogram",
            _ => "endmodule",
        };
        let mut head = vec![kw, self.d.text(" ")];
        if self.at("automatic") || self.at("static") {
            head.push(self.bump());
            head.push(self.sp());
        }
        head.push(self.ident()?);
        // Package imports in the header.
        while self.at("import") {
            head.push(self.sp());
            head.push(self.import()?);
        }
        if self.at("#") {
            let h = self.bump();
            let open = self.expect("(")?;
            let open = self.d.cat(vec![h, open]);
            let mut items = Vec::new();
            while !self.at(")") && !self.at_eof() {
                items.push(self.param_item()?);
            }
            head.push(self.sp());
            head.push(self.list(open, items, ")", self.cfg.port_list, false)?);
        }
        if self.at("(") {
            let open = self.bump();
            let mut items = Vec::new();
            let ansi = !(self.cur().kind == Kind::Ident && matches!(self.nth(1).text.as_str(), "," | ")"))
                || self.at(")");
            while !self.at(")") && !self.at_eof() {
                if ansi {
                    items.push(self.port_item(")")?);
                } else {
                    let first = self.begin_item();
                    let mut cells = vec![Some(self.ident()?)];
                    self.list_comma(&mut cells, ")")?;
                    items.push(ListItem { first, cells, tight: false });
                }
            }
            head.push(self.sp());
            let style = if ansi { self.cfg.port_list } else { ListStyle::Auto };
            head.push(self.list(open, items, ")", style, true)?);
        }
        head.push(self.expect(";")?);
        let entries = self.entries_until(Ctx::Module, &[end_kw]);
        let (nested, end) = self.unit_body(&entries, end_kw)?;
        let label = self.end_label()?;
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    fn package(&mut self) -> PR<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let name = self.ident()?;
        let semi = self.expect(";")?;
        let entries = self.entries_until(Ctx::Module, &["endpackage"]);
        let (nested, end) = self.unit_body(&entries, "endpackage")?;
        let label = self.end_label()?;
        let b = self.d.brk();
        Ok(self.d.cat(vec![kw, s, name, semi, nested, b, end, label]))
    }

    fn subroutine(&mut self, quals: Vec<DocId>) -> PR<DocId> {
        let proto = (0..self.pos).rev().take_while(|&i| METHOD_QUALIFIERS.contains(&self.t[i].text.as_str()))
            .any(|i| self.t[i].is("pure") || self.t[i].is("extern"));
        let kw = self.bump();
        let end_kw = if self.t[self.pos - 1].is("task") { "endtask" } else { "endfunction" };
        let mut head = quals;
        head.push(kw);
        if self.at("automatic") || self.at("static") {
            head.push(self.sp());
            head.push(self.bump());
        }
        // Return type, unless the name follows directly.
        let is_name = |t: &Token| t.kind == Kind::Ident || t.is("new");
        let name_next = is_name(self.cur())
            && (self.nth(1).is("(") || self.nth(1).is(";") || self.nth(1).is("::"));
        if !name_next {
            let (ty, dims) = self.data_type()?;
            for c in [ty, dims].into_iter().flatten() {
                head.push(self.sp());
                head.push(c);
            }
        }
        head.push(self.sp());
        head.push(self.method_name()?);
        while self.at("::") {
            head.push(self.bump());
            head.push(self.method_name()?);
        }
        if self.at("(") {
            let open = self.bump();
            let mut items = Vec::new();
            while !self.at(")") && !self.at_eof() {
                items.push(self.port_item(")")?);
            }
            head.push(self.list(open, items, ")", ListStyle::Auto, true)?);
        }
        head.push(self.expect(";")?);
        if proto {
            return Ok(self.d.cat(head));
        }
        let entries = self.entries_until(Ctx::Stmt, &[end_kw]);
        let body = self.assemble(&entries, false);
        let (inner, end) = self.expect_close(end_kw)?;
        let label = self.end_label()?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    fn method_name(&mut self) -> PR<DocId> {
        if self.at("new") { Ok(self.bump()) } else { self.ident() }
    }

    /// `[virtual] class name [#(...)] [extends base [#(...)] [(args)]];`
    fn class(&mut self, quals: Vec<DocId>) -> PR<DocId> {
        let mut head = quals;
        head.push(self.expect("class")?);
        head.push(self.sp());
        if self.at("automatic") || self.at("static") {
            head.push(self.bump());
            head.push(self.sp());
        }
        head.push(self.ident()?);
        if self.at("#") {
            let h = self.bump();
            let open = self.expect("(")?;
            let open = self.d.cat(vec![h, open]);
            let mut items = Vec::new();
            while !self.at(")") && !self.at_eof() {
                items.push(self.param_item()?);
            }
            head.push(self.sp());
            head.push(self.list(open, items, ")", ListStyle::Auto, false)?);
        }
        while self.at("extends") || self.at("implements") {
            head.push(self.sp());
            head.push(self.bump());
            head.push(self.sp());
            head.push(self.ident()?);
            while self.at("::") {
                head.push(self.bump());
                head.push(self.ident()?);
            }
            if self.at("#") {
                let h = self.bump();
                let (open, items) = self.conn_items(")")?;
                let open = self.d.cat(vec![h, open]);
                head.push(self.list(open, items, ")", ListStyle::Auto, true)?);
            }
            if self.at("(") {
                head.push(self.call_args()?);
            }
        }
        head.push(self.expect(";")?);
        let entries = self.entries_until(Ctx::Module, &["endclass"]);
        let (nested, end) = self.unit_body(&entries, "endclass")?;
        let label = self.end_label()?;
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    /// `(` and named (`.a(x)`, `.a`, `.*`) or positional connections up to
    /// `end`. Returns the opening token and the items.
    fn conn_items(&mut self, end: &str) -> PR<(DocId, Vec<ListItem>)> {
        let open = self.expect("(")?;
        let mut items = Vec::new();
        while !self.at(end) && !self.at_eof() {
            let first = self.begin_item();
            let mut tight = false;
            let mut cells = if self.at(".") {
                let dot = self.bump();
                if self.at("*") {
                    let s = self.bump();
                    vec![Some(self.d.cat(vec![dot, s]))]
                } else {
                    let name = self.ident()?;
                    let name = self.d.cat(vec![dot, name]);
                    if self.at("(") {
                        let open = self.bump();
                        let mut v = vec![open];
                        if !self.at(")") {
                            let e = self.expr()?;
                            v.push(self.edoc(e));
                        }
                        v.push(self.expect(")")?);
                        tight = true;
                        vec![Some(name), Some(self.d.cat(v))]
                    } else {
                        vec![Some(name)]
                    }
                }
            } else if self.at(",") {
                // An empty positional connection.
                vec![None]
            } else {
                let e = self.expr()?;
                vec![Some(self.edoc(e))]
            };
            self.list_comma(&mut cells, end)?;
            if cells.iter().all(|c| c.is_none()) {
                return Err(());
            }
            items.push(ListItem { first, cells, tight });
        }
        Ok((open, items))
    }

    fn instance(&mut self) -> PR<DocId> {
        let mut v = vec![self.ident()?];
        if self.at("#") {
            let h = self.bump();
            let (open, items) = self.conn_items(")")?;
            let open = self.d.cat(vec![h, open]);
            v.push(self.sp());
            v.push(self.list(open, items, ")", self.cfg.instance_connections, false)?);
        }
        loop {
            v.push(self.sp());
            v.push(self.ident()?);
            if let Some(d) = self.dims()? {
                v.push(self.sp());
                v.push(d);
            }
            v.push(self.sp());
            let (open, items) = self.conn_items(")")?;
            let named = items.iter().any(|it| it.cells.len() > 1);
            let style = if named { self.cfg.instance_connections } else { ListStyle::Auto };
            v.push(self.list(open, items, ")", style, !named)?);
            if self.at(",") {
                v.push(self.bump());
            } else {
                break;
            }
        }
        v.push(self.expect(";")?);
        Ok(self.d.cat(v))
    }

    // --- Expressions ------------------------------------------------------

    fn expr(&mut self) -> PR<E> {
        let c = self.binary(1)?;
        if self.at("?") {
            let q = self.bump();
            let a = self.expr()?;
            let colon = self.expect(":")?;
            let b = self.expr()?;
            return Ok(E::Tern(Box::new(c), q, Box::new(a), colon, Box::new(b)));
        }
        Ok(c)
    }

    fn binary(&mut self, min: u8) -> PR<E> {
        let mut lhs = self.unary()?;
        while let Some(p) = bin_prec(self.cur()) {
            if p < min {
                break;
            }
            let op = self.bump();
            let rhs = if self.t[self.pos - 1].is("inside") || self.t[self.pos - 1].is("dist") {
                self.unary()?
            } else {
                self.binary(p + 1)?
            };
            lhs = E::Bin(Box::new(lhs), op, p, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> PR<E> {
        if self.cur().kind == Kind::Op && UNARY.contains(&self.cur().text.as_str()) {
            let c = self.cur().text.chars().next().unwrap();
            let op = self.bump();
            let e = self.unary()?;
            return Ok(E::Un(op, c, Box::new(e)));
        }
        let c = self.cur().text.chars().next().unwrap_or(' ');
        let p = self.postfix()?;
        Ok(E::P(p, c))
    }

    fn postfix(&mut self) -> PR<DocId> {
        let mut v = vec![self.primary()?];
        loop {
            if self.at("[") {
                v.push(self.select()?);
            } else if self.at(".") && (self.nth(1).kind == Kind::Ident || self.nth(1).is("new")) {
                v.push(self.bump());
                v.push(self.bump());
            } else if self.at("(") && (self.t[self.pos - 1].kind == Kind::Ident || self.t[self.pos - 1].is("new")) {
                v.push(self.call_args()?);
            } else if (self.at("++") || self.at("--")) && !self.nth(1).is("(") && self.nth(1).kind != Kind::Ident {
                v.push(self.bump());
            } else {
                break;
            }
        }
        Ok(self.d.cat(v))
    }

    fn select(&mut self) -> PR<DocId> {
        if !self.cfg.spaces_in_index_arithmetic {
            self.in_index += 1;
        }
        let r = self.select_inner();
        if !self.cfg.spaces_in_index_arithmetic {
            self.in_index -= 1;
        }
        r
    }

    fn select_inner(&mut self) -> PR<DocId> {
        let open = self.expect("[")?;
        if self.at("]") {
            let close = self.bump();
            return Ok(self.d.cat(vec![open, close]));
        }
        let mut v = vec![open];
        let e = self.expr()?;
        v.push(self.edoc(e));
        if self.at(":") {
            v.push(self.bump());
            let e = self.expr()?;
            v.push(self.edoc(e));
        } else if self.at("+:") || self.at("-:") {
            v.push(self.sp());
            v.push(self.bump());
            v.push(self.sp());
            let e = self.expr()?;
            v.push(self.edoc(e));
        }
        v.push(self.expect("]")?);
        Ok(self.d.cat(v))
    }

    /// Call arguments, positional or named (`.a(x)`).
    fn call_args(&mut self) -> PR<DocId> {
        let (open, items) = self.conn_items(")")?;
        self.list(open, items, ")", ListStyle::Auto, true)
    }

    fn primary(&mut self) -> PR<DocId> {
        let t = self.cur();
        match t.kind {
            Kind::Number if self.nth(1).is("'") && self.nth(2).is("(") => {
                let n = self.bump();
                let q = self.bump();
                let e = self.paren_expr()?;
                Ok(self.d.cat(vec![n, q, e]))
            }
            Kind::Number | Kind::Str => Ok(self.bump()),
            Kind::SysIdent | Kind::Macro => {
                let n = self.bump();
                if self.at("(") {
                    let a = self.call_args()?;
                    return Ok(self.d.cat(vec![n, a]));
                }
                Ok(n)
            }
            Kind::Ident => {
                let mut v = vec![self.bump()];
                while self.at("::") {
                    v.push(self.bump());
                    v.push(self.ident()?);
                }
                if self.at("'") && self.nth(1).is("(") {
                    v.push(self.bump());
                    v.push(self.paren_expr()?);
                }
                Ok(self.d.cat(v))
            }
            Kind::Keyword => match t.text.as_str() {
                "null" | "this" | "super" | "default" => Ok(self.bump()),
                "new" => {
                    let n = self.bump();
                    if self.at("[") {
                        let s = self.select()?;
                        return Ok(self.d.cat(vec![n, s]));
                    }
                    Ok(n)
                }
                "signed" | "unsigned" | "int" | "logic" | "bit" | "byte" | "integer" | "string"
                | "shortint" | "longint" | "real" | "void" | "const"
                    if self.nth(1).is("'") =>
                {
                    let k = self.bump();
                    let q = self.bump();
                    let e = self.paren_expr()?;
                    Ok(self.d.cat(vec![k, q, e]))
                }
                _ => Err(()),
            },
            Kind::Op => match t.text.as_str() {
                "(" => {
                    let p = self.paren_expr()?;
                    if self.at("'") && self.nth(1).is("(") {
                        // Size cast: `(W+1)'(x)`.
                        let q = self.bump();
                        let e = self.paren_expr()?;
                        return Ok(self.d.cat(vec![p, q, e]));
                    }
                    Ok(p)
                }
                // A value range in `inside {[a:b]}`.
                "[" => self.select(),
                "{" => self.concat(),
                "'{" => self.pattern(),
                "$" => Ok(self.bump()),
                _ => Err(()),
            },
            Kind::Eof => Err(()),
        }
    }

    /// `{a, b}` or `{n{a, b}}`.
    fn concat(&mut self) -> PR<DocId> {
        let open = self.bump();
        if self.at("<<") || self.at(">>") {
            return Err(());
        }
        if self.at("}") {
            let c = self.bump();
            return Ok(self.d.cat(vec![open, c]));
        }
        let first = self.begin_item();
        let e = self.expr()?;
        let e = self.edoc(e);
        if self.at("{") {
            let lead = self.lead_doc(first, false);
            let inner = self.concat()?;
            let close = self.expect("}")?;
            return Ok(self.d.cat(vec![open, lead, e, inner, close]));
        }
        let mut cells = vec![Some(e)];
        self.list_comma(&mut cells, "}")?;
        let mut items = vec![ListItem { first, cells, tight: false }];
        while !self.at("}") && !self.at_eof() {
            let first = self.begin_item();
            let e = self.expr()?;
            let mut cells = vec![Some(self.edoc(e))];
            self.list_comma(&mut cells, "}")?;
            items.push(ListItem { first, cells, tight: false });
        }
        self.list(open, items, "}", ListStyle::Auto, true)
    }

    /// `'{a, b}` or `'{key: value, default: 0}`.
    fn pattern(&mut self) -> PR<DocId> {
        let open = self.bump();
        let mut items = Vec::new();
        while !self.at("}") && !self.at_eof() {
            let first = self.begin_item();
            let e = self.expr()?;
            let mut v = vec![self.edoc(e)];
            if self.at(":") {
                v.push(self.bump());
                v.push(self.sp());
                let e = self.expr()?;
                v.push(self.edoc(e));
            }
            let mut cells = vec![Some(self.d.cat(v))];
            self.list_comma(&mut cells, "}")?;
            items.push(ListItem { first, cells, tight: false });
        }
        self.list(open, items, "}", ListStyle::Auto, true)
    }

    /// The doc of an operand, which costs extra when broken.
    fn operand(&mut self, e: E) -> DocId {
        let d = self.edoc(e);
        self.d.keep_together(KEEP_TOGETHER, d)
    }

    /// Builds the doc of an expression. Chains of operators of one
    /// precedence wrap before an operator, filling lines.
    fn edoc(&mut self, e: E) -> DocId {
        match e {
            E::P(d, _) => d,
            E::Un(op, c, inner) => {
                let space = matches!(c, '+' | '-' | '&' | '|' | '^' | '~') && inner.first_char() == c;
                let inner = self.edoc(*inner);
                if space {
                    let s = self.sp();
                    self.d.cat(vec![op, s, inner])
                } else {
                    self.d.cat(vec![op, inner])
                }
            }
            E::Bin(..) => {
                let mut ops = Vec::new();
                let mut cur = e;
                let prec = match &cur {
                    E::Bin(_, _, p, _) => *p,
                    _ => unreachable!(),
                };
                loop {
                    match cur {
                        E::Bin(l, op, p, r) if p == prec => {
                            ops.push((op, *r));
                            cur = *l;
                        }
                        other => {
                            cur = other;
                            break;
                        }
                    }
                }
                ops.reverse();
                let first = self.operand(cur);
                if self.in_index > 0 && prec >= 11 {
                    let mut v = vec![first];
                    for (op, r) in ops {
                        v.push(op);
                        v.push(self.edoc(r));
                    }
                    return self.d.cat(v);
                }
                let mut rest = Vec::new();
                for (op, r) in ops {
                    let s = self.sp();
                    let b = self.d.brk();
                    rest.push(self.d.alt(s, b));
                    rest.push(op);
                    rest.push(self.sp());
                    rest.push(self.operand(r));
                }
                let rest = self.d.cat(rest);
                let rest = self.d.nest(self.cont, rest);
                self.d.cat(vec![first, rest])
            }
            E::Tern(c, q, a, colon, b) => {
                // Either on one line, or `?` and `:` each start a line.
                let c = self.operand(*c);
                let a = self.operand(*a);
                let b = self.operand(*b);
                let (s1, s2, sa, sb) = (self.sp(), self.sp(), self.sp(), self.sp());
                let flat = self.d.cat(vec![s1, q, sa, a, s2, colon, sb, b]);
                let flat = self.d.flat(flat);
                let (b1, b2) = (self.d.brk(), self.d.brk());
                let broken = self.d.cat(vec![b1, q, sa, a, b2, colon, sb, b]);
                let broken = self.d.nest(self.cont, broken);
                let rest = self.d.alt(flat, broken);
                self.d.cat(vec![c, rest])
            }
        }
    }
}

trait Opener {
    fn is_keyword_opener(&self, toks: &[Token], i: usize) -> bool;
}

impl Opener for Token {
    /// Keywords that open a block closed by an `end...` keyword.
    fn is_keyword_opener(&self, toks: &[Token], i: usize) -> bool {
        if self.kind != Kind::Keyword || !OPENERS.contains(&self.text.as_str()) {
            return false;
        }
        let prev = if i > 0 { toks[i - 1].text.as_str() } else { "" };
        match self.text.as_str() {
            "fork" => !matches!(prev, "wait" | "disable"),
            "function" | "task" => {
                // Prototypes have no body: `extern`, `pure virtual`, and DPI
                // `import "DPI-C" [context|pure] function ...`.
                let back = |k: usize| if i >= k { toks[i - k].text.as_str() } else { "" };
                let proto_word = |w: &str| matches!(w, "extern" | "import" | "export" | "pure");
                !(proto_word(prev)
                    || (prev == "virtual" && proto_word(back(2)))
                    || (1..=3).any(|k| toks[i.saturating_sub(k)].kind == Kind::Str && proto_word(back(k + 1))))
            }
            "class" | "interface" => prev != "typedef" && prev != "virtual",
            "property" | "sequence" => !matches!(prev, "assert" | "assume" | "cover" | "restrict" | "expect"),
            _ => true,
        }
    }
}
