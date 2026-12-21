//! The language-independent part of the Doc builders: tokens and their
//! comments, lists, column alignment, blocks of entries, and the fallback
//! that copies unsupported code as written.

use crate::config::{Config, KeywordCase, ListStyle};
use crate::doc::{Doc, DocId, SENTINEL};
use crate::lexer::would_join;
use crate::Lang;
use crate::token::{Comment, Kind, Token};

pub struct Built {
    pub doc: Doc,
    pub items: Vec<DocId>,
    pub warnings: Vec<String>,
}

/// Builds the Doc of a token stream from `lexer::lex` or `lexer::lex_vhdl`.
pub fn build(src: &str, tokens: &[Token], cfg: &Config, lang: Lang) -> Built {
    let mut p = Builder {
        t: tokens,
        src,
        line_starts: std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect(),
        pos: 0,
        d: Doc::default(),
        cfg,
        skip: None,
        warnings: Vec::new(),
        ind: cfg.indent_width as u32,
        cont: 2 * cfg.indent_width as u32,
        furthest: 0,
        vhdl: lang == Lang::Vhdl,
        in_index: 0,
        in_property: 0,
        run_on: 0,
    };
    p.run_on = p.d.text("");
    let items = p.file();
    Built { doc: p.d, items, warnings: p.warnings }
}

/// The result of trying to parse a construct. `Err` means the tokens at the
/// current position are not that construct, and the caller tries another
/// or keeps the entry as written.
pub(crate) type Parsed<T> = Result<T, ()>;

/// Cost, in half lines, of breaking inside an operand. Large, so that the
/// resolver breaks outer structures before inner ones (apfmt's
/// KeepTogether).
pub(crate) const KEEP_TOGETHER: i32 = 200;

/// Where an item appears, which decides the constructs it can be.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Scope {
    /// Module, package and generate items.
    Module,
    /// Procedural statements (and block-level declarations).
    Stmt,
    /// The items of a constraint block, `constraint c { ... }` or
    /// `randomize() with { ... }`.
    Constraint,
}

/// A parsed item: a finished doc, or a row of cells that can be aligned
/// with similar rows next to it. The last cell is never padded.
pub(crate) enum Item {
    Doc(DocId),
    Row(RowKind, Vec<Option<DocId>>),
}

/// Where a closing token is printed, relative to the code in front of it.
/// It decides how an inline comment in front of the token is printed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloserPlace {
    /// On the same line as the code, as in `f(a /* c */)`.
    SameLine,
    /// At the start of a new line, as `end` always is, and `)` is when a
    /// list puts each item on its own line.
    NewLine,
}

/// What a row holds. Neighboring rows align into columns only when they
/// have the same kind.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// `lhs = rhs;` in either language. Case items whose statement is an
    /// assignment take its cells, so they align at the operator too.
    Assign,
    /// `assign lhs = rhs;`
    ContAssign,
    /// `force lhs = rhs;`
    Force,
    /// `defparam inst.P = value;`
    Defparam,
    /// A data or signal declaration.
    Decl,
    /// A SystemVerilog declaration with a direction, such as a port
    /// declared in a module body. It does not line up with other
    /// declarations, which have no direction to pad.
    DirDecl,
    /// `parameter` or `localparam`.
    Param,
    /// `typedef`.
    Typedef,
    /// A SystemVerilog case item.
    Case,
    /// A VHDL `when` alternative of a case statement.
    When,
    /// A VHDL record field.
    Field,
    /// A VHDL selected assignment alternative: `value when choice,`.
    Selected,
    /// An element of a list, such as a port or an argument.
    ListItem,
    /// An element of a list that has named connections (`.a(x)`). Its cells
    /// join without a space unless padded.
    Connection,
}

pub(crate) struct Entry {
    pub(crate) first: usize,
    pub(crate) out: Item,
}

/// An element of a comma-separated list, with its comma in the last cell.
pub(crate) struct ListItem {
    pub(crate) first: usize,
    pub(crate) cells: Vec<Option<DocId>>,
    /// Cells join without a space unless padded: `.a(x)`.
    pub(crate) tight: bool,
}

/// An operator token, with what the printer needs to know to put it next
/// to its operands without a space.
pub(crate) struct Op {
    pub(crate) doc: DocId,
    /// The first character printed for the operator: a leading comment's,
    /// if it has one.
    pub(crate) first: char,
    /// The last character of the operator itself.
    pub(crate) last: char,
}

/// A parsed expression, kept as a tree until its layout is decided.
pub(crate) enum Expr {
    /// A primary, with the first character printed for it.
    Primary(DocId, char),
    Unary(Op, Box<Expr>),
    Binary(Box<Expr>, Op, u8, Box<Expr>),
    Ternary(Box<Expr>, DocId, Box<Expr>, DocId, Box<Expr>),
}

impl Expr {
    /// The first character printed for the expression.
    pub(crate) fn first_char(&self) -> char {
        match self {
            Expr::Primary(_, c) => *c,
            Expr::Unary(op, _) => op.first,
            Expr::Binary(l, ..) | Expr::Ternary(l, ..) => l.first_char(),
        }
    }
}

/// Parses a file's tokens and builds the doc of its possible layouts. The
/// language front ends in `sv` and `vhdl` are `impl` blocks on this type.
pub(crate) struct Builder<'a> {
    /// The tokens of the file, ending with an end-of-file token.
    pub(crate) t: &'a [Token],
    pub(crate) src: &'a str,
    /// The byte offset of the start of each source line, for `line_of`.
    line_starts: Vec<usize>,
    /// The index in `t` of the next token to parse.
    pub(crate) pos: usize,
    /// The doc being built.
    pub(crate) d: Doc,
    pub(crate) cfg: &'a Config,
    /// The token whose leading comments the caller emits itself.
    pub(crate) skip: Option<usize>,
    pub(crate) warnings: Vec<String>,
    /// Spaces per block indentation level.
    pub(crate) ind: u32,
    /// Spaces of continuation indent, for lines that continue a statement.
    pub(crate) cont: u32,
    /// The furthest token the parser consumed, to report where an
    /// unsupported construct stops parsing.
    pub(crate) furthest: usize,
    /// VHDL rather than SystemVerilog.
    pub(crate) vhdl: bool,
    /// Inside `[...]`, where arithmetic is written without spaces.
    pub(crate) in_index: u32,
    /// Inside a SystemVerilog property or sequence, where `and`, `or`,
    /// `not`, `iff` and the other word operators of assertions apply.
    /// Elsewhere `or` separates events, as in `@(posedge a or posedge b)`.
    pub(crate) in_property: u32,
    /// An empty cell that the cell before it runs on into when rows are
    /// aligned. A declaration without packed dimensions has it in their
    /// place, so that a wide type such as `int unsigned` does not push
    /// the dimensions of the other rows to the right.
    pub(crate) run_on: DocId,
}

impl<'a> Builder<'a> {
    // --- Tokens ----------------------------------------------------------

    pub(crate) fn cur(&self) -> &'a Token {
        &self.t[self.pos]
    }
    pub(crate) fn nth(&self, k: usize) -> &'a Token {
        &self.t[(self.pos + k).min(self.t.len() - 1)]
    }
    pub(crate) fn at(&self, s: &str) -> bool {
        self.cur().is(s)
    }
    pub(crate) fn at_any(&self, v: &[&str]) -> bool {
        v.iter().any(|s| self.at(s))
    }
    pub(crate) fn at_eof(&self) -> bool {
        self.cur().kind == Kind::Eof
    }
    pub(crate) fn sp(&mut self) -> DocId {
        self.d.text(" ")
    }

    pub(crate) fn comment_text(&mut self, c: &Comment) -> DocId {
        let lines = c.lines.iter().map(|(r, s)| (*r, s.clone().into_boxed_str())).collect();
        self.d.raw(lines)
    }

    /// One leading comment: on its own line or inline before the token.
    pub(crate) fn comment_doc(&mut self, c: &Comment) -> DocId {
        let text = self.comment_text(c);
        let mut v = Vec::new();
        if c.own_line {
            v.push(self.d.brk());
        }
        v.push(text);
        v.push(if c.newline_after { self.d.hard() } else { self.sp() });
        self.d.cat(v)
    }

    pub(crate) fn lead_doc(&mut self, i: usize) -> DocId {
        let t = &self.t[i];
        // A `,` or `;` follows a block comment in front of it directly:
        // `8 /* width */,`. A comment on the line of the value before it
        // stays with the value, after a space.
        let separator = t.kind == Kind::Op && (t.text == "," || t.text == ";");
        let mut v = Vec::new();
        for c in &t.leading {
            if separator && !c.newline_after {
                v.push(if c.own_line { self.d.brk() } else { self.sp() });
                v.push(self.comment_text(c));
            } else {
                v.push(self.comment_doc(c));
            }
        }
        self.d.cat(v)
    }

    /// The comments in front of the block or list entry that starts at
    /// token `first`, with the blank lines between them and after the last
    /// one. Blank lines above the first comment belong to the line break in
    /// front of the entry (see `blank_lines_before`).
    pub(crate) fn entry_comments(&mut self, first: usize) -> DocId {
        let t = &self.t[first];
        let mut v = Vec::new();
        for (k, c) in t.leading.iter().enumerate() {
            let text = self.comment_text(c);
            if k > 0 {
                let n = self.kept_blank_lines(c.blank_lines);
                v.push(self.line_sep(n));
            }
            v.push(text);
            v.push(if c.newline_after { self.d.hard() } else { self.sp() });
        }
        let after_comments = self.kept_blank_lines(t.blank_lines);
        if !t.leading.is_empty() && after_comments > 0 {
            v.push(self.d.blank(after_comments as u32));
        }
        self.d.cat(v)
    }

    pub(crate) fn trail_doc(&mut self, i: usize) -> DocId {
        let t = &self.t[i];
        let mut v = Vec::new();
        for (k, c) in t.trailing.iter().enumerate() {
            v.push(self.trailing_comment(c, k == 0));
        }
        if !v.is_empty() {
            v.push(self.d.end_line());
        }
        self.d.cat(v)
    }

    /// A comment at the end of a code line, marked for alignment with the
    /// trailing comments of nearby lines. Only the first comment on a line
    /// gets `trailing_comment_spaces` in front of it.
    pub(crate) fn trailing_comment(&mut self, c: &Comment, first: bool) -> DocId {
        let pad = if first { self.cfg.trailing_comment_spaces.max(1) } else { 1 };
        let mut lines: Vec<(i32, Box<str>)> = c.lines.iter().map(|(r, s)| (*r, s.clone().into_boxed_str())).collect();
        lines[0].1 = format!("{SENTINEL}{}{}", " ".repeat(pad), lines[0].1).into();
        let text = self.d.raw(lines);
        self.d.ignore_overflow(text)
    }

    /// The doc of token i with its comments.
    pub(crate) fn tok_doc(&mut self, i: usize, with_leading: bool) -> DocId {
        let t = &self.t[i];
        let mut v = Vec::new();
        if with_leading && self.skip != Some(i) && !t.leading.is_empty() {
            v.push(self.lead_doc(i));
        }
        let text = if t.ci && t.kind == Kind::Keyword {
            match self.cfg.vhdl.keyword_case {
                KeywordCase::Lower => t.text.to_ascii_lowercase(),
                KeywordCase::Upper => t.text.to_ascii_uppercase(),
                KeywordCase::Preserve => t.text.clone(),
            }
        } else {
            t.text.clone()
        };
        let escaped = !self.vhdl && text.starts_with('\\');
        v.push(if text.contains('\n') { self.d.verbatim(&text) } else { self.d.text(text) });
        if escaped {
            // A SystemVerilog escaped identifier ends at white space, so
            // something like `\a+b ;` needs its space even before `;`.
            v.push(self.d.space_before_next());
        }
        if !t.trailing.is_empty() {
            v.push(self.trail_doc(i));
        }
        self.d.cat(v)
    }

    /// Starts a list item or block entry whose leading comments the caller
    /// emits.
    pub(crate) fn begin_item(&mut self) -> usize {
        self.skip = Some(self.pos);
        self.pos
    }

    pub(crate) fn bump(&mut self) -> DocId {
        let i = self.pos;
        if self.cur().kind != Kind::Eof {
            self.pos += 1;
        }
        self.furthest = self.furthest.max(i);
        self.tok_doc(i, true)
    }

    pub(crate) fn eat(&mut self, s: &str) -> Option<DocId> {
        if self.at(s) { Some(self.bump()) } else { None }
    }

    pub(crate) fn expect(&mut self, s: &str) -> Parsed<DocId> {
        self.eat(s).ok_or(())
    }

    pub(crate) fn ident(&mut self) -> Parsed<DocId> {
        if self.cur().kind == Kind::Ident || self.cur().kind == Kind::Macro { Ok(self.bump()) } else { Err(()) }
    }

    /// Comments before a closing token, placed at the inner indentation,
    /// and then the token itself.
    pub(crate) fn close_parts(&mut self, i: usize, place: CloserPlace) -> (DocId, DocId) {
        let t = &self.t[i];
        let mut v = Vec::new();
        for (k, c) in t.leading.iter().enumerate() {
            if c.own_line {
                let n = self.kept_blank_lines(c.blank_lines);
                v.push(self.line_sep(n));
            } else if place == CloserPlace::NewLine {
                // The closing token starts a new line, as `endtask` does in
                // `end /* c */ endtask`, so the comment ends the line before
                // it. The next pass reads it as a trailing comment, so print
                // it as one.
                v.push(self.trailing_comment(c, k == 0));
                if t.leading.get(k + 1).is_none_or(|next| next.own_line) {
                    v.push(self.d.end_line());
                }
                continue;
            } else {
                v.push(self.d.text(" "));
            }
            v.push(self.comment_text(c));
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

    pub(crate) fn expect_close(&mut self, s: &str, place: CloserPlace) -> Parsed<(DocId, DocId)> {
        if !self.at(s) {
            return Err(());
        }
        let i = self.pos;
        self.pos += 1;
        self.furthest = self.furthest.max(i);
        Ok(self.close_parts(i, place))
    }

    // --- Layout helpers --------------------------------------------------

    pub(crate) fn join_row(&mut self, cells: &[Option<DocId>]) -> DocId {
        self.join_cells(cells, false)
    }

    pub(crate) fn join_cells(&mut self, cells: &[Option<DocId>], tight: bool) -> DocId {
        let mut v = Vec::new();
        let run_on = self.run_on;
        for c in cells.iter().flatten().filter(|&&c| c != run_on) {
            if !v.is_empty() && !tight {
                v.push(self.sp());
            }
            v.push(*c);
        }
        self.d.cat(v)
    }

    /// Pads the cells of rows into columns.
    pub(crate) fn align_rows(&mut self, rows: &[Vec<Option<DocId>>], tight: bool) -> Vec<DocId> {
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
        // Each column starts one space past the widest cell before it. A
        // cell followed by `run_on` cells is not counted there, but before
        // the column after them.
        let ncol = rows.iter().map(|r| r.len()).max().unwrap_or(0);
        let mut present = vec![false; ncol];
        for (r, w) in rows.iter().zip(&widths) {
            if w.is_some() {
                for (j, c) in r.iter().enumerate() {
                    present[j] |= c.is_some_and(|c| c != self.run_on);
                }
            }
        }
        let mut start = vec![0u32; ncol];
        for k in 1..ncol {
            let mut s = start[k - 1] + present[k - 1] as u32;
            for (r, w) in rows.iter().zip(&widths) {
                let Some(w) = w else { continue };
                if r.get(k) == Some(&Some(self.run_on)) {
                    continue;
                }
                let mut j = k - 1;
                while j > 0 && r.get(j) == Some(&Some(self.run_on)) {
                    j -= 1;
                }
                if j < w.len() && r[j].is_some_and(|c| c != self.run_on) {
                    s = s.max(start[j] + w[j] + 1);
                }
            }
            start[k] = s;
        }
        let mut out = Vec::new();
        for (r, w) in rows.iter().zip(&widths) {
            let Some(w) = w else {
                out.push(self.join_cells(r, tight));
                continue;
            };
            let mut v = Vec::new();
            let mut col = 0;
            for (k, c) in r.iter().enumerate() {
                let Some(c) = *c else { continue };
                if c == self.run_on {
                    continue;
                }
                if start[k] > col {
                    v.push(self.d.spaces((start[k] - col) as usize));
                }
                if k == w.len() {
                    v.push(c);
                } else {
                    // Padding lines up only cells that stay on one line.
                    v.push(self.d.flat(c));
                    col = start[k] + w[k];
                }
            }
            // A row drops its padding, for a small cost, when the padded
            // cells would not fit on one line with the rest of the row.
            let aligned = self.d.cat(v);
            let unaligned = self.join_cells(r, tight);
            let unaligned = self.d.cost(1, unaligned);
            out.push(self.d.alt(aligned, unaligned));
        }
        out
    }

    /// Blank lines printed where the source has `n` of them.
    pub(crate) fn kept_blank_lines(&self, n: usize) -> usize {
        n.min(self.cfg.blank_lines_upper_bound)
    }

    /// Blank lines printed before the entry that starts at token `first`,
    /// above its comments if it has any. A run of aligned rows ends there.
    pub(crate) fn blank_lines_before(&self, first: usize) -> usize {
        let t = &self.t[first];
        let n = t.leading.first().map_or(t.blank_lines, |c| c.blank_lines);
        self.kept_blank_lines(n)
    }

    /// A line break followed by `blank_lines` empty lines.
    pub(crate) fn line_sep(&mut self, blank_lines: usize) -> DocId {
        match blank_lines {
            0 => self.d.brk(),
            n => self.d.blank(n as u32),
        }
    }

    /// Aligns runs of rows of the same kind not separated by blank lines
    /// (or, in lists, the whole list).
    pub(crate) fn finish_entries(&mut self, entries: &[Entry]) -> Vec<DocId> {
        self.finish_entries_in(entries, true)
    }

    pub(crate) fn finish_entries_in(&mut self, entries: &[Entry], blank_breaks_run: bool) -> Vec<DocId> {
        let mut docs = vec![0; entries.len()];
        let mut i = 0;
        while i < entries.len() {
            match &entries[i].out {
                Item::Doc(d) => {
                    docs[i] = *d;
                    i += 1;
                }
                Item::Row(kind, _) => {
                    let mut j = i + 1;
                    while j < entries.len()
                        && matches!(&entries[j].out, Item::Row(k, _) if k == kind)
                        && !(blank_breaks_run && self.blank_lines_before(entries[j].first) > 0)
                    {
                        j += 1;
                    }
                    let rows: Vec<Vec<Option<DocId>>> = entries[i..j]
                        .iter()
                        .map(|e| match &e.out {
                            Item::Row(_, cells) => cells.clone(),
                            Item::Doc(_) => unreachable!(),
                        })
                        .collect();
                    for (k, d) in self.align_rows(&rows, *kind == RowKind::Connection).into_iter().enumerate() {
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
    pub(crate) fn assemble(&mut self, entries: &[Entry]) -> DocId {
        let docs = self.finish_entries(entries);
        let mut v = Vec::new();
        for (n, (e, d)) in entries.iter().zip(docs).enumerate() {
            let blank_lines = if n > 0 { self.blank_lines_before(e.first) } else { 0 };
            v.push(self.line_sep(blank_lines));
            let comments = self.entry_comments(e.first);
            let entry = self.d.cat(vec![comments, d]);
            v.push(self.d.separate(entry));
        }
        self.d.cat(v)
    }

    pub(crate) fn nest_block(&mut self, inner: DocId) -> DocId {
        self.d.nest(self.ind, inner)
    }

    /// The body of a module, interface or package: unlike `begin` blocks,
    /// it keeps a blank line after the header and before the end keyword.
    pub(crate) fn unit_body(&mut self, entries: &[Entry], end_kw: &str) -> Parsed<(DocId, DocId)> {
        let mut v = Vec::new();
        let blank_start = entries.first().map_or(0, |e| self.blank_lines_before(e.first));
        if blank_start > 0 {
            v.push(self.d.blank(blank_start as u32));
        }
        v.push(self.assemble(entries));
        let end_tok = &self.t[self.pos];
        let blank_end = if !entries.is_empty() && end_tok.leading.is_empty() {
            self.kept_blank_lines(end_tok.blank_lines)
        } else {
            0
        };
        let (inner, end) = self.expect_close(end_kw, CloserPlace::NewLine)?;
        v.push(inner);
        if blank_end > 0 {
            v.push(self.d.blank(blank_end as u32));
        }
        let inner = self.d.cat(v);
        Ok((self.nest_block(inner), end))
    }

    /// A comma-separated list between an opening token (already in `open`)
    /// and the closing token `close`.
    pub(crate) fn list(&mut self, open: DocId, items: Vec<ListItem>, close: &str, style: ListStyle, together: bool) -> Parsed<DocId> {
        // The flat layout keeps `close` on the line of the last item; the
        // others put it on a new line.
        let close_pos = self.pos;
        let (flat_close_inner, close_tok) = self.expect_close(close, CloserPlace::SameLine)?;
        if items.is_empty() {
            return Ok(self.d.cat(vec![open, flat_close_inner, close_tok]));
        }
        let (close_inner, _) = self.close_parts(close_pos, CloserPlace::NewLine);
        let saved = self.skip;
        let mut flat_items = Vec::new();
        let leads: Vec<DocId> = items
            .iter()
            .map(|it| {
                self.skip = None;
                self.lead_doc(it.first)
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
                let kind = if items.iter().any(|it| it.tight) { RowKind::Connection } else { RowKind::ListItem };
                items.iter().map(|it| Entry { first: it.first, out: Item::Row(kind, it.cells.clone()) }).collect()
            };
        let aligned = self.finish_entries_in(&entries, false);
        let mut vert = Vec::new();
        for (n, (it, row)) in items.iter().zip(aligned).enumerate() {
            let blank_lines = if n > 0 { self.blank_lines_before(it.first) } else { 0 };
            vert.push(self.line_sep(blank_lines));
            vert.push(self.entry_comments(it.first));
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
        let flat_inner = self.d.cat(vec![open, joined, flat_close_inner, close_tok]);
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
        // The items indent past the line the list opens on, not past the
        // continuation indent of an operator chain it is in.
        let res = self.d.hung(res);
        let res = self.d.hang(0, res);
        Ok(self.d.alt(flat, res))
    }

    // --- File and fallback ------------------------------------------------

    pub(crate) fn file(&mut self) -> Vec<DocId> {
        let mut items = Vec::new();
        let mut entries = Vec::new();
        while !self.at_eof() {
            let e = self.entry(Scope::Module);
            entries.push(e);
        }
        // Top-level items are resolved one by one, so each carries its own
        // separator and comments.
        let docs = self.finish_entries(&entries);
        for (n, (e, d)) in entries.iter().zip(docs).enumerate() {
            let one = [Entry { first: e.first, out: Item::Doc(d) }];
            let doc = self.assemble(&one);
            let blank_lines = if n > 0 { self.blank_lines_before(e.first) } else { 0 };
            let item = if blank_lines > 0 {
                let b = self.d.blank(blank_lines as u32);
                self.d.cat(vec![b, doc])
            } else {
                doc
            };
            items.push(item);
        }
        let eof = self.pos;
        if !self.t[eof].leading.is_empty() {
            let (inner, _) = self.close_parts(eof, CloserPlace::NewLine);
            items.push(inner);
        }
        items
    }

    /// Parses statements or items until one of the end keywords.
    pub(crate) fn entries_until(&mut self, scope: Scope, ends: &[&str]) -> Vec<Entry> {
        let mut v = Vec::new();
        while !self.at_eof() && !self.at_any(ends) {
            v.push(self.entry(scope));
        }
        v
    }

    /// Parses one block entry; the entry's first-token comments are left
    /// to `assemble`.
    pub(crate) fn entry(&mut self, scope: Scope) -> Entry {
        let first = self.begin_item();
        // expect(): callers stop at the end of the file before asking for
        // another entry.
        let out = self.item(scope).expect("entry() called at end of file");
        Entry { first, out }
    }

    /// Parses one statement or item, or keeps it as written if the parser
    /// does not support it. Fails only at the end of the file, where there
    /// is nothing to keep, so that the construct that wanted a statement
    /// fails instead.
    pub(crate) fn item(&mut self, scope: Scope) -> Parsed<Item> {
        if self.at_eof() {
            return Err(());
        }
        Ok(self.parse_or_keep(|p| if p.vhdl { p.vhdl_item(scope) } else { p.sv_item(scope) }))
    }

    /// Runs `parse`, and rewinds to where it started if it fails, so that
    /// the caller can try another reading of the same tokens.
    pub(crate) fn attempt<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        let start = self.pos;
        let skip = self.skip;
        let warnings = self.warnings.len();
        let out = parse(self);
        if out.is_err() {
            self.pos = start;
            self.skip = skip;
            self.warnings.truncate(warnings);
        }
        out
    }

    /// Parses one entry with `parse`. If `parse` fails or consumes nothing,
    /// rewinds, drops the warnings recorded during the attempt, and keeps
    /// the entry as written instead.
    pub(crate) fn parse_or_keep(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<Item>) -> Item {
        let start = self.pos;
        let skip = self.skip;
        let warnings = self.warnings.len();
        let furthest = std::mem::replace(&mut self.furthest, start.saturating_sub(1));
        let reason = match parse(self) {
            Ok(o) if self.pos > start && self.groups_complete(start, self.pos) => {
                self.furthest = self.furthest.max(furthest);
                return o;
            }
            // The construct parsed, but holds only part of an `ifdef group,
            // so its layout would show the branches as if they ran one
            // after another.
            Ok(_) if self.pos > start => "an `ifdef group splits it".to_string(),
            _ => {
                let near = &self.t[(self.furthest + 1).min(self.t.len() - 1)];
                if near.kind == Kind::Eof {
                    "unsupported syntax, stopped at the end of the file".to_string()
                } else {
                    format!("unsupported syntax, stopped at `{}` on line {}", near.text.trim(), self.line_of(near.start))
                }
            }
        };
        self.pos = start;
        self.skip = skip;
        self.warnings.truncate(warnings);
        self.warnings.push(format!("line {}: kept as written ({reason})", self.line_of(self.t[start].start)));
        self.furthest = self.furthest.max(furthest);
        Item::Doc(self.fallback())
    }

    /// Whether the `ifdef groups opened in front of tokens `start + 1 ..
    /// end` are all closed there too, with no branch or end there that
    /// belongs to a group opened before `start`.
    fn groups_complete(&self, start: usize, end: usize) -> bool {
        let mut open = 0u32;
        for c in self.t[start + 1..end].iter().flat_map(|t| &t.leading) {
            match directive(c) {
                Some(Directive::Open) => open += 1,
                Some(Directive::Branch) if open == 0 => return false,
                Some(Directive::Close) if open == 0 => return false,
                Some(Directive::Close) => open -= 1,
                Some(Directive::Branch) | None => {}
            }
        }
        open == 0
    }

    /// Whether the directives in front of token `i` end an `ifdef group:
    /// they close the last of the `open` groups, or, with none open, they
    /// start another branch of the enclosing group or close it.
    fn group_ends_before(&self, i: usize, mut open: u32) -> bool {
        for c in &self.t[i].leading {
            match directive(c) {
                Some(Directive::Branch | Directive::Close) if open == 0 => return true,
                Some(Directive::Open) => open += 1,
                Some(Directive::Close) if open == 1 => return true,
                Some(Directive::Close) => open -= 1,
                Some(Directive::Branch) | None => {}
            }
        }
        false
    }

    /// Consumes an operator token.
    pub(crate) fn op(&mut self) -> Op {
        let first = self.first_printed_char(self.pos);
        let last = self.cur().text.chars().last().unwrap_or(' ');
        Op { doc: self.bump(), first, last }
    }

    /// The first character printed for token `i`: its first leading
    /// comment's, if it has one.
    pub(crate) fn first_printed_char(&self, i: usize) -> char {
        let t = &self.t[i];
        let text = t.leading.first().map_or(t.text.as_str(), |c| c.lines[0].1.as_str());
        text.chars().next().unwrap_or(' ')
    }

    pub(crate) fn line_of(&self, offset: usize) -> usize {
        // A failed attempt records a warning, so this runs often, and
        // counting the lines before `offset` made it quadratic.
        self.line_starts.partition_point(|&start| start <= offset)
    }

    /// Copies a construct as written, adjusting only its indentation, up to
    /// the end of the statement or block, and on until the `ifdef groups
    /// opened inside it are closed.
    pub(crate) fn fallback(&mut self) -> DocId {
        let start = self.pos;
        let mut depth = 0i32;
        let mut blocks = 0i32;
        // `ifdef groups opened after the first token and not yet closed.
        let mut groups = 0u32;
        let opened = self.opens_block(start);
        loop {
            if self.pos > start {
                for c in &self.t[self.pos].leading {
                    match directive(c) {
                        Some(Directive::Open) => groups += 1,
                        Some(Directive::Close) => groups = groups.saturating_sub(1),
                        Some(Directive::Branch) | None => {}
                    }
                }
            }
            let t = self.cur();
            if t.kind == Kind::Eof {
                break;
            }
            if self.closes_block(self.pos) {
                if blocks == 0 {
                    // A closer with no opener here, kept with the rest of
                    // its line: `end for;`.
                    if self.pos == start {
                        self.pos += 1;
                        self.after_block_end();
                    }
                    break;
                }
                blocks -= 1;
                self.pos += 1;
                if blocks == 0 && opened && depth == 0 && (groups == 0 || self.group_ends_before(self.pos, groups)) {
                    self.after_block_end();
                    break;
                }
                continue;
            }
            if self.opens_block(self.pos) {
                blocks += 1;
            }
            match t.text.as_str() {
                "(" | "[" | "{" | "'{" if t.kind == Kind::Op => depth += 1,
                // A closer that no opener here matches belongs to the
                // construct around this one, as the `}` of a constraint
                // block does.
                ")" | "]" | "}" if t.kind == Kind::Op && depth == 0 && self.pos > start => break,
                ")" | "]" | "}" if t.kind == Kind::Op => depth -= 1,
                _ => {}
            }
            self.pos += 1;
            // The construct ends at the end of its statement, unless it
            // opened `ifdef groups, which it must then close. It never
            // runs on into another branch of the group around it.
            if depth <= 0 && blocks == 0 && self.group_ends_before(self.pos, groups) {
                break;
            }
            if t.is(";") && depth <= 0 && blocks == 0 && groups == 0 {
                break;
            }
            // A macro call such as `DV_CHECK(x, a == b;) holds statements
            // the parser does not read, and needs no semicolon after it.
            if depth == 0 && blocks == 0 && groups == 0 && self.macro_call_ends(start, self.pos) {
                break;
            }
            // A `}` at the end of its line ends a block such as a
            // constraint; `} name;` ends a typedef, which goes on to `;`.
            if t.is("}") && depth == 0 && blocks == 0 && self.starts_line(self.pos) && groups == 0 {
                break;
            }
        }
        if self.vhdl && let Some(end) = self.vhdl_declaration_end(start) {
            self.pos = self.pos.max(end);
        }
        let end = self.pos.max(start + 1).min(self.t.len() - 1);
        self.pos = end;
        let (first, last) = (&self.t[start], &self.t[end - 1]);
        let lead = if self.skip == Some(start) { self.d.nil() } else { self.lead_doc(start) };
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
                    let t = l.trim_start();
                    let ind = crate::lexer::columns(&l[..l.len() - t.len()]) as i32;
                    (if t.is_empty() { 0 } else { ind - base }, t.into())
                }
            })
            .collect();
        let multiline_token = self.t[start..end].iter().any(|t| t.text.contains('\n'));
        let raw = if multiline_token { self.d.verbatim(text) } else { self.d.raw(lines) };
        let trail = self.trail_doc(end - 1);
        self.d.cat(vec![lead, raw, trail])
    }

    /// `op` followed by the right side of an assignment or initializer
    /// (`=`, `<=`, `:=`). The right side stays on the operator's line, or
    /// moves to the next line at continuation indent for a cost of half a
    /// line. It moves when that avoids overflow, or when the layout with
    /// the move has fewer lines in total; a tie keeps it on the line. It
    /// always moves when it starts with a comment on its own line, so that
    /// the comment gets the continuation indent too. `start` is the index of
    /// the right side's first token.
    ///
    /// Called by:
    /// - SystemVerilog assignments and declarations (`sv::rhs`)
    /// - VHDL initializers (`vhdl::rhs_v`)
    /// - VHDL signal and variable assignments (`vhdl::conditional`)
    pub(crate) fn after_op(&mut self, op: DocId, rhs: DocId, start: usize) -> DocId {
        let b = self.d.brk();
        let inner = self.d.cat(vec![b, rhs]);
        let nested = self.d.nest(self.cont, inner);
        let next = self.d.cat(vec![op, nested]);
        if self.t[start].leading.first().is_some_and(|c| c.own_line) {
            return next;
        }
        let next = self.d.cost(1, next);
        let s = self.sp();
        let same = self.d.cat(vec![op, s, rhs]);
        self.d.alt(same, next)
    }

    /// The doc of an operand, which costs extra when broken.
    pub(crate) fn operand(&mut self, e: Expr) -> DocId {
        let d = self.edoc(e);
        self.d.keep_together(KEEP_TOGETHER, d)
    }

    /// Builds the doc of an expression. Chains of operators of one
    /// precedence wrap before an operator, filling lines.
    pub(crate) fn edoc(&mut self, e: Expr) -> DocId {
        match e {
            Expr::Primary(d, _) => d,
            Expr::Unary(op, inner) => {
                // VHDL's word operators: `not a`. A repeated operator reads
                // better spaced (`~ ~a`), and some must be spaced so they do
                // not join into another operator (`- -a`, `~ &a`).
                let next = inner.first_char();
                let space = op.last.is_ascii_alphabetic()
                    || (matches!(op.last, '+' | '-' | '&' | '|' | '^' | '~') && next == op.last)
                    || would_join(op.last, next, self.vhdl);
                let inner = self.edoc(*inner);
                if space {
                    let s = self.sp();
                    self.d.cat(vec![op.doc, s, inner])
                } else {
                    self.d.cat(vec![op.doc, inner])
                }
            }
            Expr::Binary(..) => {
                let mut ops = Vec::new();
                let mut cur = e;
                let prec = match &cur {
                    Expr::Binary(_, _, p, _) => *p,
                    _ => unreachable!(),
                };
                loop {
                    match cur {
                        Expr::Binary(l, op, p, r) if p == prec => {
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
                // Each operator with the doc of its right operand, and
                // whether the two must be spaced so they do not join.
                let mut rights = Vec::new();
                for (op, r) in ops {
                    // `v[a - -1]` cannot be written `v[a--1]`.
                    let joins = would_join(op.last, r.first_char(), self.vhdl);
                    let d = self.edoc(r);
                    rights.push((op.doc, d, joins));
                }
                let mut rest = Vec::new();
                for &(op, d, _) in &rights {
                    let s = self.sp();
                    let b = self.d.brk();
                    rest.push(self.d.alt(s, b));
                    rest.push(op);
                    rest.push(self.sp());
                    rest.push(self.d.keep_together(KEEP_TOGETHER, d));
                }
                let rest = self.d.cat(rest);
                // Relative to the line the chain starts on, so that a
                // chain inside another indents once more only if the outer
                // one broke.
                let rest = self.d.hung(rest);
                let spaced = self.d.cat(vec![first, rest]);
                let spaced = self.d.hang(self.cont, spaced);
                if self.in_index > 0 && prec >= crate::sv::ADDITIVE_PREC {
                    // In an index, on one line without spaces, or spaced
                    // and wrapped when that does not fit.
                    let mut v = vec![first];
                    for (op, d, joins) in rights {
                        v.push(op);
                        if joins {
                            v.push(self.sp());
                        }
                        v.push(d);
                    }
                    let compact = self.d.cat(v);
                    let compact = self.d.flat(compact);
                    // Breaking inside the index is the last resort.
                    let spaced = self.d.keep_together(KEEP_TOGETHER, spaced);
                    return self.d.fits_or(compact, spaced);
                }
                spaced
            }
            Expr::Ternary(c, q, a, colon, b) if matches!(*b, Expr::Ternary(..)) => self.ternary_chain(*c, q, *a, colon, *b),
            Expr::Ternary(c, q, a, colon, b) => {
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

    /// `c1 ? a : c2 ? b : d`, a priority mux: either on one line, or each
    /// `: c ? x` and the final `: d` starts a line, aligned with `c1`.
    fn ternary_chain(&mut self, c: Expr, q: DocId, a: Expr, colon: DocId, b: Expr) -> DocId {
        let first = self.ternary_arm(c, q, a);
        // Each later piece is a colon and what follows it: another arm, or
        // the final value.
        let mut pieces = Vec::new();
        let mut colon = colon;
        let mut rest = b;
        loop {
            match rest {
                Expr::Ternary(c, q, a, next_colon, b) => {
                    pieces.push((colon, self.ternary_arm(*c, q, *a)));
                    colon = next_colon;
                    rest = *b;
                }
                last => {
                    pieces.push((colon, self.operand(last)));
                    break;
                }
            }
        }
        let mut flat = vec![first];
        let mut broken = vec![first];
        for (colon, piece) in pieces {
            let (s1, s2, s3) = (self.sp(), self.sp(), self.sp());
            flat.extend([s1, colon, s2, piece]);
            let b = self.d.brk();
            broken.extend([b, colon, s3, piece]);
        }
        let flat = self.d.cat(flat);
        let flat = self.d.flat(flat);
        let broken = self.d.cat(broken);
        let broken = self.d.align(broken);
        self.d.alt(flat, broken)
    }

    /// `c ? x`, one arm of a ternary chain. `? x` may start a line.
    fn ternary_arm(&mut self, c: Expr, q: DocId, a: Expr) -> DocId {
        let c = self.operand(c);
        let a = self.operand(a);
        let q = self.space_or_break(q);
        let s = self.sp();
        self.d.cat(vec![c, q, s, a])
    }

    /// `item` after a space, or at the start of a line at continuation
    /// indent: a place where a long list may wrap. `start` is the token
    /// `item` starts at. A comment on its own line in front of it takes the
    /// line break, which keeps the comment at continuation indent, where a
    /// first pass that wrapped here put it.
    pub(crate) fn wrap(&mut self, start: usize, item: DocId) -> DocId {
        let b = self.d.brk();
        let broken = self.d.cat(vec![b, item]);
        let broken = self.d.nest(self.cont, broken);
        if self.t[start].leading.first().is_some_and(|c| c.own_line) {
            return broken;
        }
        let s = self.sp();
        let same = self.d.cat(vec![s, item]);
        self.d.alt(same, broken)
    }

    /// `next`, a token, after a space, or at the start of a line at
    /// continuation indent. A comment on its own line in front of `next`
    /// rules out the space: its line break would put the comment at the
    /// outer indent.
    pub(crate) fn space_or_break(&mut self, next: DocId) -> DocId {
        let s = self.sp();
        let same = self.d.cat(vec![s, next]);
        let same = self.d.flat(same);
        let b = self.d.brk();
        let broken = self.d.cat(vec![b, next]);
        let broken = self.d.nest(self.cont, broken);
        self.d.alt(same, broken)
    }

    /// Keywords that open a block closed by an end keyword.
    pub(crate) fn opens_block(&self, i: usize) -> bool {
        if self.vhdl { crate::vhdl::opens_block(self.t, i) } else { crate::sv::opens_block(self.t, i) }
    }

    /// Whether token `i` starts a line in the source, or follows a comment
    /// that does.
    pub(crate) fn starts_line(&self, i: usize) -> bool {
        let t = &self.t[i];
        t.leading.first().map_or(t.own_line, |c| c.own_line)
    }

    /// Whether the tokens from `start` up to `end` are a macro call that
    /// ends its statement without a semicolon.
    pub(crate) fn macro_call_ends(&self, start: usize, end: usize) -> bool {
        let last = &self.t[end - 1];
        // A macro call, such as `uvm_info(...), needs no semicolon. It must
        // end its line, or `error "msg" would be a call to `error followed
        // by a string. A closing keyword such as `end` right after it is
        // printed on a new line, so the call ends its line in the output,
        // and the next pass must read it the same way.
        let macro_call = self.t[start].kind == Kind::Macro && (last.kind == Kind::Macro || last.is(")"));
        let next = &self.t[end];
        let ends_line = next.kind == Kind::Eof || self.closes_block(end) || self.starts_line(end);
        macro_call && ends_line
    }

    pub(crate) fn closes_block(&self, i: usize) -> bool {
        if self.vhdl { crate::vhdl::closes_block(self.t, i) } else { crate::sv::closes_block(self.t, i) }
    }

    /// For a VHDL declaration that starts at `start`, such as `view v of
    /// r is` or `context c is`, the token after its `end view;` or `end
    /// context c;`, so that a construct the parser does not support is
    /// kept as written as a whole. None if its header has no `is` or
    /// nothing ends it with its keyword.
    fn vhdl_declaration_end(&self, start: usize) -> Option<usize> {
        let t = self.t;
        let is = (start..t.len()).take_while(|&i| !t[i].is(";") && t[i].kind != Kind::Eof).find(|&i| t[i].is("is"))?;
        // Most repeat their first keyword; `type t is protected` ends with
        // `end protected`.
        let ends_with = |k: &Token| {
            let keyword = k.kind == Kind::Keyword && !k.is("end");
            (is..t.len() - 1).find(|&i| keyword && t[i].is("end") && t[i + 1].text.eq_ignore_ascii_case(&k.text))
        };
        let close = ends_with(&t[start]).or_else(|| ends_with(&t[is + 1]))?;
        (close..t.len()).find(|&i| t[i].is(";")).map(|i| i + 1)
    }

    /// Consumes what follows a block's closing keyword: `: label` in
    /// SystemVerilog, `[keyword] [name] ;` in VHDL.
    pub(crate) fn after_block_end(&mut self) {
        if self.vhdl {
            while !self.at_eof() && !self.at(";") {
                self.pos += 1;
            }
            if self.at(";") {
                self.pos += 1;
            }
        } else if self.at(":") && (self.nth(1).kind == Kind::Ident || self.nth(1).is("new")) {
            self.pos += 2;
        }
    }
}

/// A conditional-compilation directive, by what it does to the nesting of
/// `ifdef groups.
enum Directive {
    /// `ifdef, `ifndef
    Open,
    /// `elsif, `else
    Branch,
    /// `endif
    Close,
}

fn directive(c: &Comment) -> Option<Directive> {
    let text = c.lines.first()?.1.trim_start().strip_prefix('`')?;
    let name = text.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_').next()?;
    match name {
        "ifdef" | "ifndef" => Some(Directive::Open),
        "elsif" | "else" => Some(Directive::Branch),
        "endif" => Some(Directive::Close),
        _ => None,
    }
}
