//! SystemVerilog front end: parses the token stream and builds a Doc that
//! describes the possible layouts. It decides nothing about line breaks
//! except where a style rule demands one; the resolver chooses.

use crate::build::{Ctx, E, Entry, ListItem, Out, P, PR};
use crate::config::ListStyle;
use crate::doc::DocId;
use crate::token::{Kind, Token};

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
    (s.starts_with("end") && crate::lexer::is_keyword(s)) || matches!(s, "join" | "join_any" | "join_none")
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

impl<'a> P<'a> {
    // --- Items and statements ---------------------------------------------

    pub(crate) fn sv_item(&mut self, ctx: Ctx) -> PR<Out> {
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
    pub(crate) fn entries_until(&mut self, ctx: Ctx, ends: &[&str]) -> Vec<Entry> {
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
                    if self.breaks_run(self.pos) {
                        // Keep a blank line the author put between labels.
                        label.push(self.d.blank());
                    } else {
                        // Labels fill lines, wrapping after a comma.
                        let s = self.sp();
                        let b = self.d.brk();
                        label.push(self.d.alt(s, b));
                    }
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
        if self.at(";") {
            // An empty statement (`default: ;`) has nothing to line up with
            // the statements of other items, so it is not padded.
            let s = self.sp();
            let semi = self.bump();
            return Ok(Out::Doc(self.d.cat(vec![label, s, semi])));
        }
        if !self.t[self.pos - 1].trailing.is_empty() {
            // A line comment after the colon ends the label's line, so the
            // statement goes on the next line, one level deeper.
            let stmt = match self.item(ctx) {
                Out::Doc(d) => d,
                Out::Row(_, cells) => self.join_row(&cells),
            };
            let b = self.d.brk();
            let inner = self.d.cat(vec![b, stmt]);
            let nested = self.nest_block(inner);
            return Ok(Out::Doc(self.d.cat(vec![label, nested])));
        }
        let stmt = match self.item(ctx) {
            // `x: a = b;` aligns at the label and at `=`.
            Out::Row("assign", cells) => return Ok(Out::Row("case", vec![Some(label), cells[0], cells[1]])),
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


pub(crate) fn opens_block(toks: &[Token], i: usize) -> bool {
    toks[i].is_keyword_opener(toks, i)
}

pub(crate) fn closes_block(toks: &[Token], i: usize) -> bool {
    toks[i].kind == Kind::Keyword && closes(&toks[i].text)
}
