//! VHDL front end: parses design units, declarations and statements into a
//! Doc, sharing lists, alignment, comments and fallback with SystemVerilog.

use crate::build::{Builder, CloserPlace, Entry, Expr, Item, ListItem, Parsed, RowKind, Scope};
use crate::config::ListStyle;
use crate::doc::DocId;
use crate::token::{Kind, Token};

fn lower(t: &Token) -> String {
    t.text.to_ascii_lowercase()
}

/// Keywords that open a block closed by `end`.
pub(crate) fn opens_block(t: &[Token], i: usize) -> bool {
    let tok = &t[i];
    if tok.kind != Kind::Keyword || (i > 0 && t[i - 1].is("end")) {
        return false;
    }
    let prev = if i > 0 { lower(&t[i - 1]) } else { String::new() };
    match lower(tok).as_str() {
        "process" | "if" | "case" | "loop" | "block" | "component" | "architecture" | "configuration"
        | "record" | "units" | "protected" => true,
        // `u : entity work.foo` instantiates; it opens nothing.
        "entity" => prev != ":",
        "package" => !t.get(i + 3).is_some_and(|x| x.is("new")),
        // Only a for-generate opens a block of its own; an if- or
        // case-generate was counted at its `if` or `case`.
        "generate" => {
            let mut j = i;
            while j > 0 {
                j -= 1;
                let w = lower(&t[j]);
                if matches!(w.as_str(), ";" | "begin" | "is" | "then" | "generate") {
                    return true;
                }
                if matches!(w.as_str(), "if" | "elsif" | "else" | "case" | "when") {
                    return false;
                }
            }
            true
        }
        // A subprogram body has `is` before its first `;`.
        "function" | "procedure" => {
            let mut depth = 0;
            for x in &t[i + 1..] {
                match x.text.as_str() {
                    "(" => depth += 1,
                    ")" => depth -= 1,
                    ";" if depth == 0 => return false,
                    _ if depth == 0 && x.is("is") => return true,
                    _ => {}
                }
                if x.kind == Kind::Eof {
                    break;
                }
            }
            false
        }
        _ => false,
    }
}

pub(crate) fn closes_block(t: &[Token], i: usize) -> bool {
    t[i].is("end")
}

const MODES: &[&str] = &["in", "out", "inout", "buffer", "linkage"];
const OBJECT_CLASSES: &[&str] = &["signal", "variable", "constant", "file", "shared"];

fn bin_prec(t: &Token) -> Option<u8> {
    if !matches!(t.kind, Kind::Op | Kind::Keyword) {
        return None;
    }
    Some(match lower(t).as_str() {
        "and" | "or" | "nand" | "nor" | "xor" | "xnor" => 1,
        "=" | "/=" | "<" | "<=" | ">" | ">=" | "?=" | "?/=" | "?<" | "?<=" | "?>" | "?>=" => 2,
        "sll" | "srl" | "sla" | "sra" | "rol" | "ror" => 3,
        "+" | "-" | "&" => 4,
        "*" | "/" | "mod" | "rem" => 6,
        "**" => 7,
        _ => return None,
    })
}

impl<'a> Builder<'a> {
    pub(crate) fn vhdl_item(&mut self, scope: Scope) -> Parsed<Item> {
        let t = self.cur();
        // `label : statement`
        if t.kind == Kind::Ident && self.nth(1).is(":") {
            return self.labeled(scope);
        }
        let w = lower(t);
        match w.as_str() {
            "context" if self.nth(2).is("is") => self.context_decl().map(Item::Doc),
            "library" | "use" | "context" if self.nth(1).kind == Kind::Ident => self.clause().map(Item::Doc),
            "entity" => self.entity().map(Item::Doc),
            "generic" | "port" if self.nth(1).is("(") => self.interface_clause().map(Item::Doc),
            // In a block header.
            "generic" | "port" if self.nth(1).is("map") => {
                let list = self.map_aspect(self.cfg.instance_connections)?;
                let semi = self.expect(";")?;
                Ok(Item::Doc(self.d.cat(vec![list, semi])))
            }
            "architecture" | "configuration" => self.architecture().map(Item::Doc),
            // An unlabeled `for` is a block or component configuration; a
            // for-generate has a label.
            "for" if scope == Scope::Module => self.config_for().map(Item::Doc),
            "use" if matches!(lower(self.nth(1)).as_str(), "entity" | "configuration" | "open") => {
                self.binding().map(Item::Doc)
            }
            "package" => self.package_v().map(Item::Doc),
            "component" => self.component().map(Item::Doc),
            "signal" | "constant" | "variable" | "shared" | "file" => self.object_decl(),
            "type" | "subtype" => self.type_decl(),
            "alias" | "attribute" => self.loose_stmt().map(Item::Doc),
            "function" | "procedure" | "pure" | "impure" => self.subprogram().map(Item::Doc),
            "postponed" if !self.nth(1).is("process") => self.postponed_stmt(None).map(Item::Doc),
            "process" | "postponed" => self.process_v(None).map(Item::Doc),
            "if" if scope == Scope::Stmt => self.if_v(None).map(Item::Doc),
            "case" if scope == Scope::Stmt => self.case_v(None).map(Item::Doc),
            "for" | "while" | "loop" if scope == Scope::Stmt => self.loop_v(None).map(Item::Doc),
            "wait" | "null" | "return" | "exit" | "next" => self.loose_stmt().map(Item::Doc),
            "assert" | "report" => self.assert_v().map(Item::Doc),
            "with" => self.selected_assign().map(Item::Doc),
            _ if t.kind == Kind::Ident || t.is("(") => self.assign_or_call(),
            _ => Err(()),
        }
    }

    fn labeled(&mut self, scope: Scope) -> Parsed<Item> {
        let name = self.ident()?;
        let s1 = self.sp();
        let colon = self.expect(":")?;
        let s2 = self.sp();
        let label = self.d.cat(vec![name, s1, colon, s2]);
        let w = lower(self.cur());
        let doc = match w.as_str() {
            "postponed" if !self.nth(1).is("process") => self.postponed_stmt(Some(label))?,
            "process" | "postponed" => self.process_v(Some(label))?,
            "block" => self.block_v(label)?,
            "for" if scope == Scope::Module => self.for_generate(label)?,
            "if" if scope == Scope::Module => self.if_generate(label)?,
            "case" if scope == Scope::Module => self.case_generate(label)?,
            "if" => self.if_v(Some(label))?,
            "case" => self.case_v(Some(label))?,
            "for" | "while" | "loop" => self.loop_v(Some(label))?,
            "assert" => {
                let a = self.assert_v()?;
                self.d.cat(vec![label, a])
            }
            "entity" | "component" | "configuration" => self.instance_v(label)?,
            _ if self.cur().kind == Kind::Ident && self.instance_follows() => self.instance_v(label)?,
            _ => {
                let out = self.assign_or_call()?;
                let d = match out {
                    Item::Doc(d) => d,
                    Item::Row(_, cells) => self.join_row(&cells),
                };
                self.d.cat(vec![label, d])
            }
        };
        Ok(Item::Doc(doc))
    }

    /// After a label: a component name followed by `generic map` or
    /// `port map`.
    fn instance_follows(&self) -> bool {
        // Skip the selected name: `lib.pkg.comp`. A truncated file can end
        // just after a dot, so the index can run past the end-of-file token.
        let mut i = self.pos + 1;
        while self.t.get(i).is_some_and(|t| t.is(".")) {
            i += 2;
        }
        self.t.get(i).is_some_and(|t| t.is("generic") || t.is("port"))
    }

    // --- Pieces --------------------------------------------------------

    /// `end [keywords] [name] ;`, with comments before `end` kept inside the
    /// block. Returns (inner comments, end clause).
    fn end_clause(&mut self) -> Parsed<(DocId, DocId)> {
        let (inner, end) = self.expect_close("end", CloserPlace::NewLine)?;
        let mut v = vec![end];
        while !self.at(";") && !self.at_eof() {
            v.push(self.sp());
            v.push(self.bump());
        }
        v.push(self.expect(";")?);
        Ok((inner, self.d.cat(v)))
    }

    /// `head`, an indented region of entries, then the end clause.
    fn region(&mut self, head: DocId, scope: Scope, ends: &[&str], keep_blanks: bool) -> Parsed<DocId> {
        let entries = self.entries_until(scope, ends);
        let (nested, end) = if keep_blanks {
            let (nested, end_kw) = self.unit_body(&entries, "end")?;
            let mut v = vec![end_kw];
            while !self.at(";") && !self.at_eof() {
                v.push(self.sp());
                v.push(self.bump());
            }
            v.push(self.expect(";")?);
            (nested, self.d.cat(v))
        } else {
            let body = self.assemble(&entries);
            let (inner, end) = self.end_clause()?;
            let inner = self.d.cat(vec![body, inner]);
            (self.nest_block(inner), end)
        };
        let b = self.d.brk();
        Ok(self.d.cat(vec![head, nested, b, end]))
    }

    /// Declarations, `begin`, statements, end clause.
    fn decls_then_stmts(&mut self, head: DocId, decl_ctx: Scope, stmt_ctx: Scope, keep_blanks: bool) -> Parsed<DocId> {
        let decls = self.entries_until(decl_ctx, &["begin", "end"]);
        let mut v = vec![head];
        if self.at("begin") && keep_blanks {
            let (nested, begin) = self.unit_body(&decls, "begin")?;
            v.push(nested);
            v.push(self.d.brk());
            v.push(begin);
            return self.region_after(v, stmt_ctx, keep_blanks);
        }
        if self.at("begin") {
            let body = self.assemble(&decls);
            let (inner, begin) = self.expect_close("begin", CloserPlace::NewLine)?;
            let inner = self.d.cat(vec![body, inner]);
            if !decls.is_empty() || !self.t[self.pos - 1].leading.is_empty() {
                v.push(self.nest_block(inner));
            }
            v.push(self.d.brk());
            v.push(begin);
            return self.region_after(v, stmt_ctx, keep_blanks);
        }
        // No `begin`: the declarations are the whole region.
        let (nested, end) = self.unit_body(&decls, "end")?;
        v.push(nested);
        let mut e = vec![end];
        while !self.at(";") && !self.at_eof() {
            e.push(self.sp());
            e.push(self.bump());
        }
        e.push(self.expect(";")?);
        v.push(self.d.brk());
        v.push(self.d.cat(e));
        Ok(self.d.cat(v))
    }

    fn region_after(&mut self, mut v: Vec<DocId>, scope: Scope, keep_blanks: bool) -> Parsed<DocId> {
        let head = self.d.cat(std::mem::take(&mut v));
        self.region(head, scope, &["end"], keep_blanks)
    }

    /// `library ieee;`, `use ieee.std_logic_1164.all;`
    fn clause(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump(), self.d.text(" ")];
        loop {
            let n = self.name()?;
            v.push(n);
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

    /// Statements this front end does not structure, such as `wait` or
    /// `alias`: keywords and expressions on one line.
    fn loose_stmt(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        while !self.at(";") && !self.at_eof() {
            // A comma follows the item before it, as in `wait on a, b;`.
            if !v.is_empty() && !self.at(",") {
                let s = self.sp();
                let b = self.d.brk();
                let sep = self.d.alt(s, b);
                v.push(sep);
            }
            let t = self.cur();
            let starts_expr = !(t.kind == Kind::Keyword && !matches!(lower(t).as_str(), "not" | "abs" | "null" | "others" | "open"))
                && !(t.kind == Kind::Op && !t.is("(") && !t.is("-") && !t.is("+"));
            if starts_expr {
                let e = self.vrange()?;
                v.push(e);
            } else {
                v.push(self.bump());
            }
        }
        let body = self.d.cat(v);
        let body = self.d.nest(self.cont, body);
        let semi = self.expect(";")?;
        Ok(self.d.cat(vec![body, semi]))
    }

    /// `assert cond report msg severity level;`, `report msg;`
    fn assert_v(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump()];
        v.push(self.sp());
        let e = self.vexpr()?;
        v.push(self.operand(e));
        let mut rest = Vec::new();
        for kw in ["report", "severity"] {
            if self.at(kw) {
                let s = self.sp();
                let b = self.d.brk();
                rest.push(self.d.alt(s, b));
                rest.push(self.bump());
                rest.push(self.sp());
                let e = self.vexpr()?;
                rest.push(self.operand(e));
            }
        }
        let rest = self.d.cat(rest);
        v.push(self.d.nest(self.cont, rest));
        v.push(self.expect(";")?);
        Ok(self.d.cat(v))
    }

    // --- Design units ----------------------------------------------------

    fn entity(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        let (s1, s2) = (self.sp(), self.sp());
        let name = self.ident()?;
        let is = self.expect("is")?;
        let head = self.d.cat(vec![kw, s1, name, s2, is]);
        self.decls_then_stmts(head, Scope::Module, Scope::Module, true)
    }

    fn architecture(&mut self) -> Parsed<DocId> {
        // `architecture name of entity is`, or `configuration name of
        // entity is`, whose items are all declarations.
        let kw = self.bump();
        let (s1, s2, s3, s4) = (self.sp(), self.sp(), self.sp(), self.sp());
        let name = self.ident()?;
        let of = self.expect("of")?;
        let entity = self.ident()?;
        let is = self.expect("is")?;
        let head = self.d.cat(vec![kw, s1, name, s2, of, s3, entity, s4, is]);
        self.decls_then_stmts(head, Scope::Module, Scope::Module, true)
    }

    fn package_v(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump()];
        if self.at("body") {
            v.push(self.sp());
            v.push(self.bump());
        }
        v.push(self.sp());
        v.push(self.ident()?);
        v.push(self.sp());
        v.push(self.expect("is")?);
        if self.at("new") {
            return Err(());
        }
        let head = self.d.cat(v);
        self.region(head, Scope::Module, &["end"], true)
    }

    /// `context name is`, library and use clauses, `end [context] [name];`.
    fn context_decl(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        let (s1, s2) = (self.sp(), self.sp());
        let name = self.ident()?;
        let is = self.expect("is")?;
        let head = self.d.cat(vec![kw, s1, name, s2, is]);
        self.region(head, Scope::Module, &["end"], true)
    }

    fn component(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump(), self.d.text(" ")];
        v.push(self.ident()?);
        if self.at("is") {
            v.push(self.sp());
            v.push(self.bump());
        }
        let head = self.d.cat(v);
        self.region(head, Scope::Module, &["end"], false)
    }

    /// `generic (...);` or `port (...);` inside an entity or component.
    fn interface_clause(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let open = self.expect("(")?;
        let open = self.d.cat(vec![kw, s, open]);
        let mut items = Vec::new();
        while !self.at(")") && !self.at_eof() {
            items.push(self.interface_item()?);
        }
        let style = self.cfg.port_list;
        let list = self.list(open, items, ")", style, false)?;
        let semi = self.expect(";")?;
        Ok(self.d.cat(vec![list, semi]))
    }

    /// `[class] a, b : [mode] subtype [:= default]` with its `;`.
    fn interface_item(&mut self) -> Parsed<ListItem> {
        let first = self.begin_item();
        let w = lower(self.cur());
        if matches!(w.as_str(), "type" | "function" | "procedure" | "pure" | "impure" | "package") {
            let generic = self.generic_item()?;
            let mut cells = vec![Some(generic)];
            self.list_sep(&mut cells, ";", ")")?;
            return Ok(ListItem { first, cells, tight: false });
        }
        let mut names = Vec::new();
        if self.cur().kind == Kind::Keyword && OBJECT_CLASSES.contains(&lower(self.cur()).as_str()) {
            names.push(self.bump());
            names.push(self.sp());
        }
        names.push(self.names()?);
        let names = self.d.cat(names);
        let colon = self.expect(":")?;
        let mode = if self.cur().kind == Kind::Keyword && MODES.contains(&lower(self.cur()).as_str()) {
            Some(self.bump())
        } else {
            None
        };
        let mut ty = vec![self.subtype()?];
        if self.at(":=") {
            ty.push(self.sp());
            let op = self.bump();
            ty.push(self.rhs_v(op)?);
        }
        let mut cells = vec![Some(names), Some(colon), mode, Some(self.d.cat(ty))];
        self.list_sep(&mut cells, ";", ")")?;
        Ok(ListItem { first, cells, tight: false })
    }

    /// Appends a separator (`;` or `,`) to the last cell, or checks that
    /// the list ends here.
    fn list_sep(&mut self, cells: &mut [Option<DocId>], sep: &str, end: &str) -> Parsed<()> {
        if self.at(sep) {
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

    // --- Declarations -------------------------------------------------------

    /// The names before the `:` of a declaration: `a, b, c`. Lines wrap
    /// after a comma, at continuation indent.
    fn names(&mut self) -> Parsed<DocId> {
        let mut names = vec![self.ident()?];
        while self.at(",") {
            names.push(self.bump());
            let start = self.pos;
            let name = self.ident()?;
            names.push(self.wrap(start, name));
        }
        Ok(self.d.cat(names))
    }

    /// `signal a, b : subtype [:= value];` and the like.
    fn object_decl(&mut self) -> Parsed<Item> {
        let mut kw = vec![self.bump()];
        if self.t[self.pos - 1].is("shared") {
            kw.push(self.sp());
            kw.push(self.expect("variable")?);
        }
        let kw = self.d.cat(kw);
        let names = self.names()?;
        let colon = self.expect(":")?;
        let ty_start = self.pos;
        let mut ty = vec![self.subtype()?];
        while !self.at(";") && !self.at(":=") && !self.at_eof() {
            // `file f : text open read_mode is "x";`, signal kinds.
            ty.push(self.sp());
            if self.cur().kind == Kind::Keyword {
                ty.push(self.bump());
            } else {
                let e = self.vexpr()?;
                ty.push(self.edoc(e));
            }
        }
        if self.at(":=") {
            ty.push(self.sp());
            let op = self.bump();
            ty.push(self.rhs_v(op)?);
        }
        ty.push(self.expect(";")?);
        let ty = self.d.cat(ty);
        // The subtype may move to the next line rather than break inside.
        let ty = self.d.keep_together(crate::build::KEEP_TOGETHER, ty);
        let b = self.d.brk();
        let next = self.d.cat(vec![b, ty]);
        let next = self.d.nest(self.cont, next);
        // A comment on its own line in front of the subtype must get the
        // continuation indent too, as in `after_op`.
        let ty = if self.t[ty_start].leading.first().is_some_and(|c| c.own_line) {
            next
        } else {
            let next = self.d.cost(1, next);
            self.d.alt(ty, next)
        };
        Ok(Item::Row(RowKind::Decl, vec![Some(kw), Some(names), Some(colon), Some(ty)]))
    }

    /// `type t is (A, B);`, `type r is record ... end record;`, other type
    /// definitions on one line.
    fn type_decl(&mut self) -> Parsed<Item> {
        let kw = self.bump();
        let s = self.sp();
        let name = self.ident()?;
        let mut v = vec![kw, s, name];
        if self.at(";") {
            v.push(self.bump());
            return Ok(Item::Doc(self.d.cat(v)));
        }
        v.push(self.sp());
        v.push(self.expect("is")?);
        v.push(self.sp());
        if self.at("(") {
            // Enumeration.
            let open = self.bump();
            let mut items = Vec::new();
            while !self.at(")") && !self.at_eof() {
                let first = self.begin_item();
                let mut cells = vec![Some(self.bump())];
                self.list_sep(&mut cells, ",", ")")?;
                items.push(ListItem { first, cells, tight: false });
            }
            let list = self.list(open, items, ")", ListStyle::Auto, true)?;
            v.push(list);
            v.push(self.expect(";")?);
        } else if self.at("record") {
            let r = self.bump();
            v.push(r);
            let head = self.d.cat(v);
            let mut entries = Vec::new();
            while !self.at("end") && !self.at_eof() {
                let first = self.begin_item();
                let out = self.parse_or_keep(|p| p.record_field());
                entries.push(Entry { first, out });
            }
            let body = self.assemble(&entries);
            let (inner, end) = self.end_clause()?;
            let inner = self.d.cat(vec![body, inner]);
            let nested = self.nest_block(inner);
            let b = self.d.brk();
            return Ok(Item::Doc(self.d.cat(vec![head, nested, b, end])));
        } else if self.at("protected") || self.at("units") {
            return Err(());
        } else {
            let rest = self.loose_stmt()?;
            v.push(rest);
        }
        Ok(Item::Doc(self.d.cat(v)))
    }

    /// `a, b : subtype;` inside a record.
    fn record_field(&mut self) -> Parsed<Item> {
        let names = self.names()?;
        let colon = self.expect(":")?;
        let ty = self.subtype()?;
        let semi = self.expect(";")?;
        let ty = self.d.cat(vec![ty, semi]);
        Ok(Item::Row(RowKind::Field, vec![Some(names), Some(colon), Some(ty)]))
    }

    /// `[pure|impure] function f (params) return t [is ... end];` and
    /// procedures.
    fn subprogram(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.subprogram_spec()?];
        if self.at(";") {
            v.push(self.bump());
            return Ok(self.d.cat(v));
        }
        v.push(self.sp());
        v.push(self.expect("is")?);
        let head = self.d.cat(v);
        self.decls_then_stmts(head, Scope::Module, Scope::Stmt, false)
    }

    /// `[pure|impure] function name [(parameters)] return type`, or
    /// `procedure name [(parameters)]`.
    fn subprogram_spec(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        if self.at("pure") || self.at("impure") {
            v.push(self.bump());
            v.push(self.sp());
        }
        if !(self.at("function") || self.at("procedure")) {
            return Err(());
        }
        v.push(self.bump());
        v.push(self.sp());
        v.push(if self.cur().kind == Kind::Str { self.bump() } else { self.ident()? });
        if self.at("parameter") {
            v.push(self.sp());
            v.push(self.bump());
        }
        if self.at("(") {
            v.push(self.sp());
            let open = self.bump();
            let mut items = Vec::new();
            while !self.at(")") && !self.at_eof() {
                items.push(self.interface_item()?);
            }
            v.push(self.list(open, items, ")", ListStyle::Auto, true)?);
        }
        if self.at("return") {
            v.push(self.sp());
            v.push(self.bump());
            v.push(self.sp());
            v.push(self.name()?);
        }
        Ok(self.d.cat(v))
    }

    // --- Concurrent statements ----------------------------------------------

    /// `label : block [(guard)] [is] declarations begin statements end
    /// block [label];`. A block's own generic and port clauses and maps
    /// are among its declarations.
    fn block_v(&mut self, label: DocId) -> Parsed<DocId> {
        let mut v = vec![label, self.bump()];
        if self.at("(") {
            v.push(self.sp());
            v.push(self.aggregate()?);
        }
        if self.at("is") {
            v.push(self.sp());
            v.push(self.bump());
        }
        let head = self.d.cat(v);
        self.decls_then_stmts(head, Scope::Module, Scope::Module, false)
    }

    /// `postponed` before a concurrent assertion, signal assignment or
    /// procedure call. (`postponed process` is in `process_v`.)
    fn postponed_stmt(&mut self, label: Option<DocId>) -> Parsed<DocId> {
        let mut v: Vec<DocId> = label.into_iter().collect();
        v.push(self.bump());
        v.push(self.sp());
        if self.at("assert") {
            v.push(self.assert_v()?);
        } else {
            let d = match self.assign_or_call()? {
                Item::Doc(d) => d,
                Item::Row(_, cells) => self.join_row(&cells),
            };
            v.push(d);
        }
        Ok(self.d.cat(v))
    }

    fn process_v(&mut self, label: Option<DocId>) -> Parsed<DocId> {
        let mut v: Vec<DocId> = label.into_iter().collect();
        if self.at("postponed") {
            v.push(self.bump());
            v.push(self.sp());
        }
        v.push(self.expect("process")?);
        if self.at("(") {
            v.push(self.sp());
            let open = self.bump();
            let mut items = Vec::new();
            while !self.at(")") && !self.at_eof() {
                let first = self.begin_item();
                let e = if self.at("all") { self.bump() } else { self.name()? };
                let mut cells = vec![Some(e)];
                self.list_sep(&mut cells, ",", ")")?;
                items.push(ListItem { first, cells, tight: false });
            }
            v.push(self.list(open, items, ")", ListStyle::Auto, true)?);
        }
        if self.at("is") {
            v.push(self.sp());
            v.push(self.bump());
        }
        let head = self.d.cat(v);
        self.decls_then_stmts(head, Scope::Module, Scope::Stmt, false)
    }

    fn for_generate(&mut self, label: DocId) -> Parsed<DocId> {
        let mut v = vec![label, self.bump(), self.d.text(" ")];
        v.push(self.ident()?);
        v.push(self.sp());
        v.push(self.expect("in")?);
        v.push(self.sp());
        v.push(self.vrange()?);
        v.push(self.sp());
        v.push(self.expect("generate")?);
        let head = self.d.cat(v);
        self.generate_body(head)
    }

    /// The body of a generate: optional declarations and `begin`, then
    /// statements, up to `end`, `elsif` or `else`.
    fn generate_body(&mut self, head: DocId) -> Parsed<DocId> {
        let entries = self.entries_until(Scope::Module, &["end", "elsif", "else", "begin"]);
        let mut v = vec![head];
        let mut entries = entries;
        if self.at("begin") {
            let body = self.assemble(&entries);
            v.push(self.nest_block(body));
            v.push(self.d.brk());
            v.push(self.bump());
            entries = self.entries_until(Scope::Module, &["end", "elsif", "else"]);
        }
        let body = self.assemble(&entries);
        if self.at("end") {
            let (inner, end) = self.end_clause()?;
            let inner = self.d.cat(vec![body, inner]);
            v.push(self.nest_block(inner));
            v.push(self.d.brk());
            v.push(end);
        } else {
            v.push(self.nest_block(body));
        }
        Ok(self.d.cat(v))
    }

    fn if_generate(&mut self, label: DocId) -> Parsed<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let e = self.vexpr()?;
        let cond = self.operand(e);
        let s2 = self.sp();
        let g = self.expect("generate")?;
        let head = self.d.cat(vec![label, kw, s, cond, s2, g]);
        let mut v = vec![self.generate_body(head)?];
        while self.at("elsif") || self.at("else") {
            v.push(self.d.brk());
            let mut h = vec![self.bump()];
            if !self.at("generate") {
                h.push(self.sp());
                let e = self.vexpr()?;
                h.push(self.operand(e));
            }
            h.push(self.sp());
            h.push(self.expect("generate")?);
            let h = self.d.cat(h);
            v.push(self.generate_body(h)?);
        }
        Ok(self.d.cat(v))
    }

    /// A VHDL-2008 case-generate: `g : case m generate when [alt :] 0 =>
    /// ... end generate;`. Each alternative may have declarations before
    /// `begin`, and an `end [alt];` of its own.
    fn case_generate(&mut self, label: DocId) -> Parsed<DocId> {
        let mut head = vec![label, self.bump(), self.sp()];
        let e = self.vexpr()?;
        head.push(self.edoc(e));
        head.push(self.sp());
        head.push(self.expect("generate")?);
        let mut alternatives = Vec::new();
        while self.at("when") {
            let first = self.begin_item();
            let mut v = vec![self.bump(), self.d.text(" ")];
            if self.cur().kind == Kind::Ident && self.nth(1).is(":") {
                v.push(self.bump());
                v.push(self.sp());
                v.push(self.bump());
                v.push(self.sp());
            }
            v.push(self.choices()?);
            v.push(self.sp());
            v.push(self.expect("=>")?);
            let mut entries = self.entries_until(Scope::Module, &["when", "end", "begin"]);
            if self.at("begin") {
                let decls = self.assemble(&entries);
                v.push(self.nest_block(decls));
                v.push(self.d.brk());
                v.push(self.bump());
                entries = self.entries_until(Scope::Module, &["when", "end"]);
            }
            let body = self.assemble(&entries);
            if self.at("end") && !self.nth(1).is("generate") {
                let (inner, end) = self.end_clause()?;
                let inner = self.d.cat(vec![body, inner]);
                v.push(self.nest_block(inner));
                v.push(self.d.brk());
                v.push(end);
            } else {
                v.push(self.nest_block(body));
            }
            alternatives.push(Entry { first, out: Item::Doc(self.d.cat(v)) });
        }
        let body = self.assemble(&alternatives);
        let (inner, end) = self.end_clause()?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end]))
    }

    /// `for rtl`, `for g(1)` or `for u1, u2 : comp`, with what it
    /// configures, up to `end for;`. A component configuration in an
    /// architecture, `for all : comp use entity work.e;`, has no
    /// `end for`.
    fn config_for(&mut self) -> Parsed<DocId> {
        let component = self.component_spec_at(self.pos);
        let mut v = vec![self.bump(), self.sp()];
        if self.at("all") || self.at("others") {
            v.push(self.bump());
        } else if component {
            v.push(self.names()?);
        } else {
            v.push(self.name()?);
        }
        if component {
            v.push(self.sp());
            v.push(self.expect(":")?);
            v.push(self.sp());
            v.push(self.selected_name()?);
        }
        let head = self.d.cat(v);
        if component && self.at("use") && !self.binding_then_more() {
            let start = self.pos;
            let binding = self.binding()?;
            let binding = self.wrap(start, binding);
            return Ok(self.d.cat(vec![head, binding]));
        }
        self.region(head, Scope::Module, &["end"], false)
    }

    /// Whether more of a component configuration follows the binding at
    /// `use`: its `end for`, or the block configuration of what it binds.
    /// Another component's `for` follows a configuration specification.
    fn binding_then_more(&self) -> bool {
        let mut depth = 0;
        let mut i = self.pos;
        while self.t[i].kind != Kind::Eof {
            match self.t[i].text.as_str() {
                "(" => depth += 1,
                ")" => depth -= 1,
                ";" if depth == 0 => {
                    let next = &self.t[i + 1];
                    return next.is("end") || next.is("for") && !self.component_spec_at(i + 1);
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// Whether the `for` at token `i` names component instances, `for
    /// all : comp` or `for u1, u2 : comp`, rather than a block.
    fn component_spec_at(&self, i: usize) -> bool {
        let after_first = self.t.get(i + 2).is_some_and(|t| t.is(":") || t.is(","));
        self.t[i + 1].is("all") || self.t[i + 1].is("others") || after_first
    }

    /// `use entity work.e(rtl) generic map (...);`, `use configuration
    /// work.cfg;` or `use open;`.
    fn binding(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        let s = self.sp();
        if self.at("open") {
            let open = self.bump();
            let semi = self.expect(";")?;
            return Ok(self.d.cat(vec![kw, s, open, semi]));
        }
        let mut v = vec![kw, s, self.entity_aspect()?];
        for map in ["generic", "port"] {
            if self.at(map) {
                let start = self.pos;
                let list = self.map_aspect(ListStyle::Auto)?;
                v.push(self.wrap(start, list));
            }
        }
        v.push(self.expect(";")?);
        Ok(self.d.cat(v))
    }

    /// `entity work.foo(rtl)`, `configuration work.cfg`, or a component
    /// name.
    fn entity_aspect(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        if self.at("entity") || self.at("component") || self.at("configuration") {
            v.push(self.bump());
            v.push(self.sp());
        }
        v.push(self.selected_name()?);
        if self.at("(") {
            // Architecture name.
            v.push(self.bump());
            v.push(self.ident()?);
            v.push(self.expect(")")?);
        }
        Ok(self.d.cat(v))
    }

    /// `u : entity work.foo(rtl) generic map (...) port map (...);`
    fn instance_v(&mut self, label: DocId) -> Parsed<DocId> {
        let keyword = self.at("entity") || self.at("component") || self.at("configuration");
        let mut head = vec![label, self.entity_aspect()?];
        let mut maps = Vec::new();
        for kw in ["generic", "port"] {
            if self.at(kw) {
                let list = self.map_aspect(self.cfg.instance_connections)?;
                let b = self.d.brk();
                maps.push(self.d.cat(vec![b, list]));
            }
        }
        if maps.is_empty() && !keyword {
            return Err(());
        }
        let maps = self.d.cat(maps);
        let semi = self.expect(";")?;
        let maps = self.nest_block(maps);
        head.push(maps);
        head.push(semi);
        Ok(self.d.cat(head))
    }

    /// A VHDL-2008 generic that is not a constant: `type T [is ...]`, a
    /// subprogram `[is <> | is name]`, or `package p is new name generic
    /// map (...)`.
    fn generic_item(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        match lower(self.cur()).as_str() {
            "type" => {
                v.push(self.bump());
                v.push(self.sp());
                v.push(self.ident()?);
            }
            "package" => {
                v.push(self.bump());
                v.push(self.sp());
                v.push(self.ident()?);
                v.push(self.sp());
                v.push(self.expect("is")?);
                v.push(self.sp());
                v.push(self.expect("new")?);
                v.push(self.sp());
                v.push(self.selected_name()?);
                v.push(self.sp());
                if !self.at("generic") {
                    return Err(());
                }
                v.push(self.map_aspect(ListStyle::Auto)?);
                return Ok(self.d.cat(v));
            }
            _ => v.push(self.subprogram_spec()?),
        }
        // `is private`, `is <>`, `is range <>`, `is default_f`, and the like.
        if self.at("is") {
            v.push(self.sp());
            v.push(self.bump());
            while !self.at(";") && !self.at(")") && !self.at_eof() {
                v.push(self.sp());
                if self.cur().kind == Kind::Keyword {
                    v.push(self.bump());
                } else {
                    let e = self.vexpr()?;
                    v.push(self.edoc(e));
                }
            }
        }
        Ok(self.d.cat(v))
    }

    /// `generic map (...)` or `port map (...)`, laid out in `style`.
    fn map_aspect(&mut self, style: ListStyle) -> Parsed<DocId> {
        let k = self.bump();
        let s = self.sp();
        let m = self.expect("map")?;
        let s2 = self.sp();
        let open = self.expect("(")?;
        let open = self.d.cat(vec![k, s, m, s2, open]);
        let items = self.assoc_items()?;
        self.list(open, items, ")", style, false)
    }

    /// `with sel select y <= a when "00", b when others;`
    fn selected_assign(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let e = self.vexpr()?;
        let sel = self.edoc(e);
        let s2 = self.sp();
        let select = self.expect("select")?;
        let mut head = vec![kw, s, sel, s2, select];
        if self.at("?") {
            head.push(self.bump());
        }
        head.push(self.sp());
        let target = self.vprimary()?;
        head.push(target);
        head.push(self.sp());
        head.push(self.expect("<=")?);
        let head = self.d.cat(head);
        let mut rows = Vec::new();
        let mut firsts = Vec::new();
        loop {
            let first = self.begin_item();
            let value = self.waveform()?;
            let mut choice = vec![self.expect("when")?, self.d.text(" ")];
            choice.push(self.choices()?);
            if self.at(",") {
                choice.push(self.bump());
            }
            let last = !self.t[self.pos - 1].is(",");
            let choice = self.d.cat(choice);
            rows.push(vec![Some(value), Some(choice)]);
            firsts.push(first);
            if last {
                break;
            }
        }
        let semi = self.expect(";")?;
        let entries: Vec<Entry> =
            rows.iter().zip(&firsts).map(|(r, f)| Entry { first: *f, out: Item::Row(RowKind::Selected, r.clone()) }).collect();
        let aligned = self.finish_entries(&entries);
        let mut vert = Vec::new();
        let mut flat = vec![head];
        for ((r, f), a) in rows.iter().zip(&firsts).zip(aligned) {
            let lead = self.lead_doc(*f);
            vert.push(self.d.brk());
            vert.push(lead);
            vert.push(a);
            flat.push(self.sp());
            flat.push(lead);
            let j = self.join_row(r);
            flat.push(j);
        }
        flat.push(semi);
        let flat = self.d.cat(flat);
        let flat = self.d.flat(flat);
        vert.push(semi);
        let vert = self.d.cat(vert);
        let vert = self.nest_block(vert);
        let vert = self.d.cat(vec![head, vert]);
        Ok(self.d.alt(flat, vert))
    }

    /// `target <= waveform [when cond else ...];`, `v := expr;`, or a
    /// procedure call.
    fn assign_or_call(&mut self) -> Parsed<Item> {
        let target = self.vprimary()?;
        if self.at("<=") || self.at(":=") {
            let op = self.bump();
            let rhs = self.conditional(op)?;
            let semi = self.expect(";")?;
            let rest = self.d.cat(vec![rhs, semi]);
            return Ok(Item::Row(RowKind::Assign, vec![Some(target), Some(rest)]));
        }
        let semi = self.expect(";")?;
        Ok(Item::Doc(self.d.cat(vec![target, semi])))
    }

    /// The right side of `<=` or `:=`: on the line of the operator or the
    /// next one. The alternatives of `a when c else b when d else e` are
    /// either all on one line, or each starts a line.
    fn conditional(&mut self, op: DocId) -> Parsed<DocId> {
        let start = self.pos;
        let mut mech = Vec::new();
        while self.at_any(&["guarded", "transport", "inertial", "reject", "force", "release"]) {
            mech.push(self.bump());
            mech.push(self.sp());
            if self.t[self.pos - 1].is("reject") {
                let e = self.vexpr()?;
                mech.push(self.edoc(e));
                mech.push(self.sp());
            }
        }
        // `waveform when condition else waveform ...`, where the last
        // waveform may have a condition without `else`.
        let mut waves = vec![self.waveform()?];
        // Each condition, as its `when` and the rest.
        let mut conds = Vec::new();
        while self.at("when") {
            let when = self.bump();
            let mut cond = vec![self.d.text(" ")];
            let e = self.vexpr()?;
            cond.push(self.operand(e));
            let more = self.at("else");
            if more {
                cond.push(self.sp());
                cond.push(self.bump());
            }
            conds.push((when, self.d.cat(cond)));
            if !more {
                break;
            }
            waves.push(self.waveform()?);
        }
        let mut v = mech;
        if waves.len() < 3 {
            // `a`, `a when c`, or `a when c else b`: the parts fill lines.
            v.push(waves[0]);
            let mut rest = Vec::new();
            for (k, &(when, cond)) in conds.iter().enumerate() {
                let cond = self.d.cat(vec![when, cond]);
                let parts = [Some(cond), waves.get(k + 1).copied()];
                for part in parts.into_iter().flatten() {
                    let s = self.sp();
                    let b = self.d.brk();
                    rest.push(self.d.alt(s, b));
                    rest.push(part);
                }
            }
            let rest = self.d.cat(rest);
            v.push(self.d.nest(self.cont, rest));
        } else {
            // A chain of three or more values: either on one line, or each
            // `value when condition else` starts a line, aligned with the
            // first.
            let mut flat = Vec::new();
            let mut broken = Vec::new();
            for (k, wave) in waves.iter().enumerate() {
                let alternative = match conds.get(k) {
                    Some(&(when, cond)) => {
                        let when = self.space_or_break(when);
                        self.d.cat(vec![*wave, when, cond])
                    }
                    None => *wave,
                };
                if k > 0 {
                    flat.push(self.sp());
                    broken.push(self.d.brk());
                }
                flat.push(alternative);
                broken.push(alternative);
            }
            let flat = self.d.cat(flat);
            let flat = self.d.flat(flat);
            let broken = self.d.cat(broken);
            let broken = self.d.align(broken);
            v.push(self.d.alt(flat, broken));
        }
        let rhs = self.d.cat(v);
        Ok(self.after_op(op, rhs, start))
    }

    /// `a after 1 ns, b after 2 ns` or `unaffected`.
    fn waveform(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        loop {
            let e = self.vexpr()?;
            v.push(self.operand(e));
            if self.at("after") {
                v.push(self.sp());
                v.push(self.bump());
                v.push(self.sp());
                let e = self.vexpr()?;
                v.push(self.edoc(e));
            }
            // In a selected assignment the comma after the choices ends an
            // alternative; a comma right after a value separates waveform
            // elements.
            if self.at(",") {
                v.push(self.bump());
                v.push(self.sp());
            } else {
                break;
            }
        }
        Ok(self.d.cat(v))
    }

    // --- Sequential statements ---------------------------------------------

    fn stmts_until(&mut self, ends: &[&str]) -> DocId {
        let entries = self.entries_until(Scope::Stmt, ends);
        let body = self.assemble(&entries);
        self.nest_block(body)
    }

    fn if_v(&mut self, label: Option<DocId>) -> Parsed<DocId> {
        let mut v: Vec<DocId> = label.into_iter().collect();
        loop {
            v.push(self.bump()); // if / elsif
            v.push(self.sp());
            let e = self.vexpr()?;
            v.push(self.operand(e));
            v.push(self.sp());
            v.push(self.expect("then")?);
            v.push(self.stmts_until(&["elsif", "else", "end"]));
            if self.at("elsif") {
                v.push(self.comments_before_keyword());
                v.push(self.d.brk());
                continue;
            }
            break;
        }
        if self.at("else") {
            v.push(self.comments_before_keyword());
            v.push(self.d.brk());
            v.push(self.bump());
            v.push(self.stmts_until(&["end"]));
        }
        let (inner, end) = self.end_clause()?;
        let inner = self.nest_block(inner);
        v.push(inner);
        v.push(self.d.brk());
        v.push(end);
        Ok(self.d.cat(v))
    }

    /// Comments before the current keyword (`elsif` or `else`), at the
    /// keyword's indentation, since they describe the branch it starts, as
    /// in SystemVerilog and before the `when` of a case. The keyword
    /// itself is then emitted without them.
    fn comments_before_keyword(&mut self) -> DocId {
        let i = self.pos;
        let (comments, _) = self.close_parts(i, CloserPlace::NewLine);
        self.skip = Some(i);
        comments
    }

    fn case_v(&mut self, label: Option<DocId>) -> Parsed<DocId> {
        let mut head: Vec<DocId> = label.into_iter().collect();
        head.push(self.bump());
        if self.at("?") {
            head.push(self.bump());
        }
        head.push(self.sp());
        let e = self.vexpr()?;
        head.push(self.edoc(e));
        head.push(self.sp());
        head.push(self.expect("is")?);
        let mut entries = Vec::new();
        while self.at("when") {
            let first = self.begin_item();
            let mut label = vec![self.bump(), self.d.text(" ")];
            label.push(self.choices()?);
            let label = self.d.cat(label);
            let arrow = self.expect("=>")?;
            let stmts = self.entries_until(Scope::Stmt, &["when", "end"]);
            let single = stmts.len() == 1 && self.t[stmts[0].first].leading.is_empty();
            if single {
                let stmt = match stmts.into_iter().next().unwrap().out {
                    Item::Row(RowKind::Assign, cells) => {
                        // `when x => a <= b;` aligns at `=>` and at `<=`.
                        let s = self.sp();
                        let lhs = self.d.cat(vec![arrow, s, cells[0].unwrap()]);
                        entries.push(Entry { first, out: Item::Row(RowKind::When, vec![Some(label), Some(lhs), cells[1]]) });
                        continue;
                    }
                    Item::Doc(d) => d,
                    Item::Row(_, cells) => self.join_row(&cells),
                };
                let flat = self.d.flat(stmt);
                let b = self.d.brk();
                let next = self.d.cat(vec![b, stmt]);
                let next = self.nest_block(next);
                let s = self.sp();
                let flat = self.d.cat(vec![s, flat]);
                let body = self.d.alt(flat, next);
                let body = self.d.cat(vec![arrow, body]);
                entries.push(Entry { first, out: Item::Row(RowKind::When, vec![Some(label), Some(body)]) });
            } else {
                let body = self.assemble(&stmts);
                let body = self.nest_block(body);
                let s = self.sp();
                entries.push(Entry { first, out: Item::Doc(self.d.cat(vec![label, s, arrow, body])) });
            }
        }
        let body = self.assemble(&entries);
        let (inner, end) = self.end_clause()?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end]))
    }

    fn loop_v(&mut self, label: Option<DocId>) -> Parsed<DocId> {
        let mut v: Vec<DocId> = label.into_iter().collect();
        if self.at("for") {
            v.push(self.bump());
            v.push(self.sp());
            v.push(self.ident()?);
            v.push(self.sp());
            v.push(self.expect("in")?);
            v.push(self.sp());
            v.push(self.vrange()?);
            v.push(self.sp());
        } else if self.at("while") {
            v.push(self.bump());
            v.push(self.sp());
            let e = self.vexpr()?;
            v.push(self.operand(e));
            v.push(self.sp());
        }
        v.push(self.expect("loop")?);
        v.push(self.stmts_until(&["end"]));
        let (inner, end) = self.end_clause()?;
        v.push(self.nest_block(inner));
        v.push(self.d.brk());
        v.push(end);
        Ok(self.d.cat(v))
    }

    // --- Expressions --------------------------------------------------------

    fn rhs_v(&mut self, op: DocId) -> Parsed<DocId> {
        let start = self.pos;
        let e = self.vexpr()?;
        let e = self.operand(e);
        Ok(self.after_op(op, e, start))
    }

    fn vexpr(&mut self) -> Parsed<Expr> {
        self.vbinary(1)
    }

    fn vbinary(&mut self, min: u8) -> Parsed<Expr> {
        let mut lhs = self.vunary()?;
        while let Some(p) = bin_prec(self.cur()) {
            if p < min {
                break;
            }
            let op = self.op();
            let rhs = self.vbinary(p + 1)?;
            lhs = Expr::Binary(Box::new(lhs), op, p, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn vunary(&mut self) -> Parsed<Expr> {
        let t = self.cur();
        let w = lower(t);
        if matches!(w.as_str(), "not" | "abs" | "??" | "+" | "-")
            || (t.kind == Kind::Keyword && matches!(w.as_str(), "and" | "or" | "nand" | "nor" | "xor" | "xnor"))
        {
            let op = self.op();
            // A sign applies to a whole term, so `-a * b` is `-(a * b)`: its
            // operand takes in the multiplying operators, which bind
            // tighter than 5. Other unary operators take a unary operand.
            let e = if matches!(w.as_str(), "+" | "-") { self.vbinary(5)? } else { self.vunary()? };
            return Ok(Expr::Unary(op, Box::new(e)));
        }
        let c = self.first_printed_char(self.pos);
        Ok(Expr::Primary(self.vprimary()?, c))
    }

    /// An expression, or a range `a to b` / `a downto b`.
    fn vrange(&mut self) -> Parsed<DocId> {
        let e = self.vexpr()?;
        let e = self.edoc(e);
        if self.at("to") || self.at("downto") {
            let s = self.sp();
            let kw = self.bump();
            let s2 = self.sp();
            let e2 = self.vexpr()?;
            let e2 = self.edoc(e2);
            return Ok(self.d.cat(vec![e, s, kw, s2, e2]));
        }
        Ok(e)
    }

    fn vprimary(&mut self) -> Parsed<DocId> {
        let t = self.cur();
        match t.kind {
            Kind::Number if self.nth(1).kind == Kind::Ident => {
                // Physical literal: `10 ns`.
                let n = self.bump();
                let s = self.sp();
                let unit = self.bump();
                Ok(self.d.cat(vec![n, s, unit]))
            }
            Kind::Number | Kind::Str => {
                let s = self.bump();
                // Operator symbol call: "and"(a, b).
                if t.kind == Kind::Str && self.at("(") {
                    let a = self.assoc_list()?;
                    return Ok(self.d.cat(vec![s, a]));
                }
                Ok(s)
            }
            Kind::Ident => self.name(),
            Kind::Keyword if matches!(lower(t).as_str(), "null" | "others" | "open" | "all" | "unaffected") => {
                Ok(self.bump())
            }
            Kind::Keyword if t.is("new") => {
                let n = self.bump();
                let s = self.sp();
                let e = self.vprimary()?;
                Ok(self.d.cat(vec![n, s, e]))
            }
            Kind::Op if t.is("(") => self.aggregate(),
            Kind::Op if t.is("<>") => Ok(self.bump()),
            Kind::Op if t.is("<<") => Err(()),
            _ => Err(()),
        }
    }

    /// `a.b.c`, without calls.
    fn selected_name(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.ident()?];
        while self.at(".") {
            v.push(self.bump());
            if self.cur().kind == Kind::Ident || self.cur().is("all") {
                v.push(self.bump());
            } else {
                return Err(());
            }
        }
        Ok(self.d.cat(v))
    }

    /// A name with selections, calls or indexes, slices, and attributes:
    /// `ieee.numeric_std.all`, `f(a, b)`, `x(7 downto 0)`, `clk'event`,
    /// `t'(a)`, `s'range`.
    fn name(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.ident()?];
        loop {
            if self.at(".") {
                v.push(self.bump());
                let t = self.cur();
                if t.kind == Kind::Ident || t.kind == Kind::Str || t.is("all") {
                    v.push(self.bump());
                } else {
                    return Err(());
                }
            } else if self.at("(") {
                v.push(self.assoc_list()?);
            } else if self.at("'") {
                v.push(self.bump());
                if self.at("(") {
                    v.push(self.aggregate()?);
                } else if matches!(self.cur().kind, Kind::Ident | Kind::Keyword) {
                    v.push(self.bump());
                } else {
                    return Err(());
                }
            } else {
                break;
            }
        }
        Ok(self.d.cat(v))
    }

    /// A subtype indication: `std_logic_vector(7 downto 0)`,
    /// `natural range 0 to 7`, `resolved std_ulogic`.
    fn subtype(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.name()?];
        if self.cur().kind == Kind::Ident {
            // A resolution function before the type mark.
            v.push(self.sp());
            v.push(self.name()?);
        }
        if self.at("range") {
            v.push(self.sp());
            v.push(self.bump());
            v.push(self.sp());
            v.push(self.vrange()?);
        }
        Ok(self.d.cat(v))
    }

    /// `(a, b => c, 7 downto 0)` after a name.
    fn assoc_list(&mut self) -> Parsed<DocId> {
        let open = self.expect("(")?;
        let items = self.assoc_items_after_open()?;
        self.list(open, items, ")", ListStyle::Auto, true)
    }

    /// Port and generic map associations; the `(` is consumed by the caller.
    fn assoc_items(&mut self) -> Parsed<Vec<ListItem>> {
        self.assoc_items_after_open()
    }

    fn assoc_items_after_open(&mut self) -> Parsed<Vec<ListItem>> {
        let mut items = Vec::new();
        while !self.at(")") && !self.at_eof() {
            let first = self.begin_item();
            let mut a = self.choices_or_range()?;
            if self.at("range") {
                // `natural range <>`, `integer range 0 to 7`
                let s = self.sp();
                let r = self.bump();
                let s2 = self.sp();
                let e = self.vrange()?;
                a = self.d.cat(vec![a, s, r, s2, e]);
            }
            let mut cells = if self.at("=>") {
                let arrow = self.bump();
                let s = self.sp();
                let actual = self.vrange()?;
                vec![Some(a), Some(self.d.cat(vec![arrow, s, actual]))]
            } else {
                vec![Some(a)]
            };
            self.list_sep(&mut cells, ",", ")")?;
            items.push(ListItem { first, cells, tight: false });
        }
        Ok(items)
    }

    /// `(a, b)`, `(others => '0')`, `(0 => x, 1 to 3 => y)` or `(expr)`.
    fn aggregate(&mut self) -> Parsed<DocId> {
        let open = self.expect("(")?;
        let items = self.assoc_items_after_open()?;
        if items.len() == 1 && items[0].cells.len() == 1 {
            let (inner, close) = self.expect_close(")", CloserPlace::SameLine)?;
            let lead = self.lead_doc(items[0].first);
            let e = items[0].cells[0].unwrap();
            // See `paren_expr` in the SystemVerilog builder.
            let e = self.d.nest(0, e);
            return Ok(self.d.cat(vec![open, lead, e, inner, close]));
        }
        self.list(open, items, ")", ListStyle::Auto, true)
    }

    /// Choices joined by `|`: `"00" | "01"`, `others`, `0 to 3`.
    fn choices(&mut self) -> Parsed<DocId> {
        self.choices_or_range()
    }

    fn choices_or_range(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.vrange()?];
        while self.at("|") {
            // Choices that wrap continue at continuation indent, so they
            // do not line up with the `when` in front of them.
            let start = self.pos;
            let bar = self.bump();
            let s = self.sp();
            let choice = self.vrange()?;
            let choice = self.d.cat(vec![bar, s, choice]);
            v.push(self.wrap(start, choice));
        }
        Ok(self.d.cat(v))
    }
}
