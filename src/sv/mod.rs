//! SystemVerilog front end: parses the token stream and builds a Doc that
//! describes the possible layouts. It decides nothing about line breaks
//! except where a style rule demands one; the resolver chooses.

use crate::build::{Builder, CloserPlace, Entry, Expr, Item, ListItem, Op, Parsed, RowKind, Scope};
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

/// One name of a declaration, with its value and the comma after it.
#[derive(Clone, Copy)]
struct Declarator {
    /// The token the name starts at.
    start: usize,
    name: DocId,
    value: Option<DocId>,
    comma: Option<DocId>,
}

fn closes(s: &str) -> bool {
    (s.starts_with("end") && crate::lexer::is_keyword(s)) || matches!(s, "join" | "join_any" | "join_none")
}

/// The precedence of `+` and `-`. In an index, operators at this level and
/// tighter are printed without spaces (see `spaces_in_index_arithmetic`).
pub(crate) const ADDITIVE_PREC: u8 = 19;
/// The precedence of a cycle delay between sequences, `a ##1 b`.
const DELAY_PREC: u8 = 9;
/// The precedence of `->` and `<->`.
const IMPLICATION_PREC: u8 = 10;

/// The precedence of the binary operator at `t`, from IEEE 1800 tables
/// 11-2 (expressions) and 16-3 (sequences and properties), which binds
/// looser than any expression operator. The word operators of properties
/// count only inside one (`property`).
fn bin_prec(t: &Token, property: bool) -> Option<u8> {
    if !matches!(t.kind, Kind::Op | Kind::Keyword) {
        return None;
    }
    Some(match t.text.as_str() {
        "|->" | "|=>" | "#-#" | "#=#" => 1,
        "until" | "s_until" | "until_with" | "s_until_with" | "implies" if property => 2,
        "iff" if property => 3,
        "or" if property => 4,
        "and" if property => 5,
        "intersect" if property => 6,
        "within" if property => 7,
        "throughout" if property => 8,
        "##" => DELAY_PREC,
        "->" | "<->" => IMPLICATION_PREC,
        "||" => 11,
        "&&" => 12,
        "|" => 13,
        "^" | "~^" | "^~" => 14,
        "&" => 15,
        "==" | "!=" | "===" | "!==" | "==?" | "!=?" => 16,
        "<" | "<=" | ">" | ">=" | "inside" | "dist" => 17,
        "<<" | ">>" | "<<<" | ">>>" => 18,
        "+" | "-" => ADDITIVE_PREC,
        "*" | "/" | "%" => 20,
        "**" => 21,
        _ => return None,
    })
}

/// Unary operators of properties, which may take a range in brackets:
/// `nexttime [2] p`, `s_eventually [1:$] p`.
const PROPERTY_UNARY: &[&str] =
    &["not", "nexttime", "s_nexttime", "always", "s_always", "eventually", "s_eventually"];
const UNARY: &[&str] = &["+", "-", "!", "~", "&", "~&", "|", "~|", "^", "~^", "^~", "++", "--"];
const ASSIGN_OPS: &[&str] =
    &["=", "<=", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "<<<=", ">>>="];

impl<'a> Builder<'a> {
    // --- Items and statements ---------------------------------------------

    pub(crate) fn sv_item(&mut self, scope: Scope) -> Parsed<Item> {
        if scope == Scope::Constraint {
            return self.constraint_item().map(Item::Doc);
        }
        let t = self.cur();
        // A statement label, as in `a1: assert property (p);`.
        if t.kind == Kind::Ident && self.nth(1).is(":") {
            let name = self.bump();
            let colon = self.bump();
            let s = self.sp();
            let stmt = match self.sv_item(scope)? {
                Item::Doc(d) => d,
                Item::Row(_, cells) => self.join_row(&cells),
            };
            return Ok(Item::Doc(self.d.cat(vec![name, colon, s, stmt])));
        }
        // A macro that expands to an attribute, on the line of the
        // declaration it applies to: `FORMAL_KEEP reg x;`.
        let next = self.nth(1);
        if t.kind == Kind::Macro
            && !next.own_line
            && next.kind == Kind::Keyword
            && (DIRECTIONS.contains(&next.text.as_str()) || TYPE_KEYWORDS.contains(&next.text.as_str()))
        {
            let m = self.bump();
            let s = self.sp();
            let decl = match self.decl()? {
                Item::Doc(d) => d,
                Item::Row(_, cells) => self.join_row(&cells),
            };
            return Ok(Item::Doc(self.d.cat(vec![m, s, decl])));
        }
        if t.kind == Kind::Keyword {
            match t.text.as_str() {
                "module" | "macromodule" | "interface" | "program" => return self.module().map(Item::Doc),
                "package" => return self.package().map(Item::Doc),
                "begin" | "fork" => return self.block(scope).map(Item::Doc),
                "class" => return self.class(Vec::new()).map(Item::Doc),
                "generate" => return self.generate().map(Item::Doc),
                "if" => return self.if_stmt(scope).map(Item::Doc),
                "unique" | "unique0" | "priority" => {
                    return if self.nth(1).is("if") { self.if_stmt(scope) } else { self.case_stmt(scope) }
                        .map(Item::Doc);
                }
                "case" | "casex" | "casez" | "randcase" => return self.case_stmt(scope).map(Item::Doc),
                "for" => return self.for_stmt(scope).map(Item::Doc),
                "while" | "repeat" | "foreach" => return self.loop_stmt(scope).map(Item::Doc),
                "forever" => {
                    let kw = self.bump();
                    let body = self.body(scope)?;
                    return Ok(Item::Doc(self.d.cat(vec![kw, body])));
                }
                "do" => return self.do_while().map(Item::Doc),
                "always" | "always_comb" | "always_ff" | "always_latch" | "initial" | "final" => {
                    return self.process().map(Item::Doc);
                }
                // In a statement, `assign` and `force` override a variable
                // until `deassign` or `release`. `defparam` overrides a
                // parameter of an instance.
                "assign" | "force" | "defparam" => return self.cont_assign(),
                "deassign" | "release" if scope == Scope::Stmt => {
                    let kw = self.bump();
                    let s = self.sp();
                    let e = self.expr()?;
                    let lhs = self.edoc(e);
                    let semi = self.expect(";")?;
                    return Ok(Item::Doc(self.d.cat(vec![kw, s, lhs, semi])));
                }
                "parameter" | "localparam" => return self.param_decl(),
                "typedef" => return self.typedef(),
                "import" | "export" => return self.import().map(Item::Doc),
                "modport" => return self.modport().map(Item::Doc),
                "assert" | "assume" | "cover" | "restrict" => return self.assertion(scope).map(Item::Doc),
                "property" | "sequence" => return self.property_decl().map(Item::Doc),
                "clocking" => return self.clocking(Vec::new()).map(Item::Doc),
                "default" | "global" if self.nth(1).is("clocking") => {
                    let prefix = vec![self.bump(), self.sp()];
                    return self.clocking(prefix).map(Item::Doc);
                }
                // `default input #1 output #2;` in a clocking block.
                "default" if self.nth(1).is("input") || self.nth(1).is("output") => {
                    let mut v = vec![self.bump()];
                    while self.at("input") || self.at("output") {
                        v.push(self.sp());
                        v.push(self.bump());
                        v.push(self.sp());
                        v.push(self.clocking_skew()?);
                    }
                    v.push(self.expect(";")?);
                    return Ok(Item::Doc(self.d.cat(v)));
                }
                // `default disable iff !rst_n;`, where the parentheses are optional.
                "default" if self.nth(1).is("disable") => {
                    let mut v = vec![self.bump(), self.sp(), self.bump(), self.sp()];
                    v.push(self.expect("iff")?);
                    v.push(self.sp());
                    let e = self.expr()?;
                    v.push(self.edoc(e));
                    v.push(self.expect(";")?);
                    return Ok(Item::Doc(self.d.cat(v)));
                }
                "function" | "task" => return self.subroutine(Vec::new()).map(Item::Doc),
                "constraint" => return self.constraint_decl(Vec::new()).map(Item::Doc),
                "covergroup" => return self.covergroup().map(Item::Doc),
                "and" | "nand" | "or" | "nor" | "xor" | "xnor" | "buf" | "not" | "bufif0" | "bufif1"
                | "notif0" | "notif1" | "nmos" | "pmos" | "rnmos" | "rpmos" | "cmos" | "rcmos" | "tran"
                | "rtran" | "tranif0" | "tranif1" | "rtranif0" | "rtranif1" | "pullup" | "pulldown"
                    if scope == Scope::Module =>
                {
                    return self.gate_instances().map(Item::Doc);
                }
                "coverpoint" | "cross" => return self.cover_point().map(Item::Doc),
                "wildcard" | "bins" | "illegal_bins" | "ignore_bins" => return self.bins().map(Item::Doc),
                // `bind target [: inst, ...] mod_type inst (...);` instantiates
                // a module inside another one.
                "bind" => {
                    let mut v = vec![self.bump(), self.sp(), self.postfix()?];
                    if self.at(":") {
                        v.push(self.sp());
                        v.push(self.bump());
                        v.push(self.sp());
                        self.expr_list(&mut v)?;
                    }
                    v.push(self.sp());
                    v.push(self.instance()?);
                    return Ok(Item::Doc(self.d.cat(v)));
                }
                "return" => {
                    let kw = self.bump();
                    let mut v = vec![kw];
                    if !self.at(";") {
                        v.push(self.sp());
                        let e = self.expr()?;
                        v.push(self.edoc(e));
                    }
                    v.push(self.expect(";")?);
                    return Ok(Item::Doc(self.d.cat(v)));
                }
                "break" | "continue" => {
                    let kw = self.bump();
                    let semi = self.expect(";")?;
                    return Ok(Item::Doc(self.d.cat(vec![kw, semi])));
                }
                "super" | "this" | "void" | "new" if scope == Scope::Stmt => return self.expr_stmt(),
                "disable" | "wait" if self.nth(1).is("fork") => {
                    let kw = self.bump();
                    let s = self.sp();
                    let f = self.bump();
                    let semi = self.expect(";")?;
                    return Ok(Item::Doc(self.d.cat(vec![kw, s, f, semi])));
                }
                "disable" => {
                    let kw = self.bump();
                    let s = self.sp();
                    let e = self.expr()?;
                    let e = self.edoc(e);
                    let semi = self.expect(";")?;
                    return Ok(Item::Doc(self.d.cat(vec![kw, s, e, semi])));
                }
                "wait" => {
                    let kw = self.bump();
                    let s = self.sp();
                    let open = self.expect("(")?;
                    let e = self.expr()?;
                    let e = self.edoc(e);
                    let close = self.expect(")")?;
                    // A macro argument may end with a wait whose statement
                    // the macro supplies: `DV_SPINWAIT_EXIT(..., wait (x))`.
                    if self.at(",") || self.at(")") {
                        return Ok(Item::Doc(self.d.cat(vec![kw, s, open, e, close])));
                    }
                    let body = self.body_or_semi(scope)?;
                    return Ok(Item::Doc(self.d.cat(vec![kw, s, open, e, close, body])));
                }
                _ => {}
            }
            if METHOD_QUALIFIERS.contains(&t.text.as_str()) {
                let mut k = 0;
                while self.nth(k).kind == Kind::Keyword && METHOD_QUALIFIERS.contains(&self.nth(k).text.as_str()) {
                    k += 1;
                }
                if matches!(self.nth(k).text.as_str(), "function" | "task" | "class" | "constraint") {
                    let mut quals = Vec::new();
                    for _ in 0..k {
                        quals.push(self.bump());
                        quals.push(self.sp());
                    }
                    return match self.cur().text.as_str() {
                        "class" => self.class(quals),
                        "constraint" => self.constraint_decl(quals),
                        _ => self.subroutine(quals),
                    }
                    .map(Item::Doc);
                }
            }
            if self.starts_decl() {
                return self.decl();
            }
            return Err(());
        }
        if t.is(";") {
            return Ok(Item::Doc(self.bump()));
        }
        if (t.is("->") || t.is("->>")) && scope == Scope::Stmt {
            let op = self.bump();
            let s = self.sp();
            let e = self.expr()?;
            let e = self.edoc(e);
            let semi = self.expect(";")?;
            return Ok(Item::Doc(self.d.cat(vec![op, s, e, semi])));
        }
        if t.is("@") || t.is("#") {
            let c = self.timing()?;
            let body = self.body_or_semi(scope)?;
            return Ok(Item::Doc(self.d.cat(vec![c, body])));
        }
        // A macro may name the module of an instance, as in
        // `PICORV32_REGS cpuregs (...);`.
        if (t.kind == Kind::Ident || t.kind == Kind::Macro) && scope == Scope::Module && self.looks_like_instance() {
            return self.instance().map(Item::Doc);
        }
        if t.kind == Kind::Ident && self.looks_like_decl() {
            return self.decl();
        }
        if scope == Scope::Stmt || t.kind == Kind::Macro || t.kind == Kind::SysIdent {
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

    /// `begin [: label] ... end [: label]`, `fork ... join`, or a set of
    /// constraints in braces.
    fn block(&mut self, scope: Scope) -> Parsed<DocId> {
        let ends: &[&str] = match self.cur().text.as_str() {
            "fork" => &["join", "join_any", "join_none"],
            "{" => &["}"],
            _ => &["end"],
        };
        let mut head = vec![self.bump()];
        if self.at(":") {
            head.push(self.sp());
            head.push(self.bump());
            head.push(self.sp());
            head.push(self.ident()?);
        }
        let entries = self.entries_until(scope, ends);
        let body = self.assemble(&entries);
        let end_kw = self.cur().text.clone();
        if !ends.contains(&end_kw.as_str()) {
            return Err(());
        }
        let (inner, end) = self.expect_close(&end_kw, CloserPlace::NewLine)?;
        let label = self.end_label()?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    fn end_label(&mut self) -> Parsed<DocId> {
        if self.at(":") {
            let s = self.sp();
            let c = self.bump();
            let s2 = self.sp();
            // `endfunction : new` ends a constructor.
            let n = if self.at("new") { self.bump() } else { self.ident()? };
            Ok(self.d.cat(vec![s, c, s2, n]))
        } else {
            Ok(self.d.nil())
        }
    }

    /// The body of `if`, `for`, `always`, ...: a block on the same line, or
    /// another statement on the same line if it fits on one line,
    /// otherwise on the next line.
    fn body(&mut self, scope: Scope) -> Parsed<DocId> {
        // An empty statement with a block comment in front, `/* x */;`,
        // gets its space from the comment (see `lead_doc`).
        let empty_after_comment = self.at(";") && self.cur().leading.first().is_some_and(|c| !c.newline_after);
        let s = if empty_after_comment { self.d.nil() } else { self.sp() };
        if self.at("begin") || self.at("fork") || self.at_constraint_set(scope) {
            let b = self.block(scope)?;
            return Ok(self.d.cat(vec![s, b]));
        }
        let stmt = match self.item(scope)? {
            Item::Doc(d) => d,
            Item::Row(_, cells) => self.join_row(&cells),
        };
        let same = self.d.cat(vec![s, stmt]);
        let same = self.d.flat(same);
        let b = self.d.brk();
        let next = self.d.cat(vec![b, stmt]);
        let next = self.nest_block(next);
        Ok(self.d.alt(same, next))
    }

    fn body_or_semi(&mut self, scope: Scope) -> Parsed<DocId> {
        if self.at(";") { Ok(self.bump()) } else { self.body(scope) }
    }

    fn paren_expr(&mut self) -> Parsed<DocId> {
        let open = self.expect("(")?;
        let e = self.expr()?;
        let e = self.edoc(e);
        // An operator chain inside hangs from the indent here, so it
        // indents past the chain the parentheses are in.
        let e = self.d.nest(0, e);
        let close = self.expect(")")?;
        Ok(self.d.cat(vec![open, e, close]))
    }

    fn if_stmt(&mut self, scope: Scope) -> Parsed<DocId> {
        let mut v = Vec::new();
        if self.at_any(&["unique", "unique0", "priority"]) {
            v.push(self.bump());
            v.push(self.sp());
        }
        v.push(self.expect("if")?);
        v.push(self.sp());
        v.push(self.paren_expr()?);
        let then_block = self.at("begin") || self.at_constraint_set(scope);
        v.push(self.body(scope)?);
        if self.at("else") {
            let ends_line = self.t[self.pos - 1].trailing.is_empty();
            v.push(if then_block && ends_line { self.sp() } else { self.d.brk() });
            v.push(self.bump());
            if self.at("if") {
                v.push(self.sp());
                v.push(self.if_stmt(scope)?);
            } else {
                v.push(self.body(scope)?);
            }
        }
        Ok(self.d.cat(v))
    }

    /// An immediate assertion, `assert [#0 | final] (expr)`, or a
    /// concurrent one, `assert property (spec)`, with its action block:
    /// `;`, a statement, `else` and a statement, or both, laid out like
    /// the branches of an `if`.
    fn assertion(&mut self, scope: Scope) -> Parsed<DocId> {
        let mut v = vec![self.bump()];
        if self.at("property") || self.at("sequence") || self.at("final") {
            v.push(self.sp());
            v.push(self.bump());
        } else if self.at("#") && self.nth(1).text == "0" {
            v.push(self.sp());
            v.push(self.bump());
            v.push(self.bump());
        }
        v.push(self.sp());
        let open = self.expect("(")?;
        let (prefix, prop) = self.property_spec()?;
        let close = self.expect(")")?;
        // On one line, or with the clock and reset on one line and the
        // property on the next, inside the parentheses.
        let mut flat = vec![open];
        let mut broken = vec![self.d.brk()];
        if let Some(p) = prefix {
            flat.extend([p, self.sp()]);
            broken.extend([p, self.d.brk()]);
        }
        flat.extend([prop, close]);
        broken.push(prop);
        let flat = self.d.cat(flat);
        let flat = self.d.flat(flat);
        let broken = self.d.cat(broken);
        let broken = self.nest_block(broken);
        let b = self.d.brk();
        let broken = self.d.cat(vec![open, broken, b, close]);
        v.push(self.d.alt(flat, broken));
        if self.at(";") {
            v.push(self.bump());
            return Ok(self.d.cat(v));
        }
        // With no pass statement, `else` stays on the assertion's line.
        let pass = !self.at("else");
        let pass_block = self.at("begin");
        if pass {
            v.push(self.body(scope)?);
        }
        if self.at("else") {
            let ends_line = self.t[self.pos - 1].trailing.is_empty();
            v.push(if (!pass || pass_block) && ends_line { self.sp() } else { self.d.brk() });
            v.push(self.bump());
            v.push(self.body_or_semi(scope)?);
        }
        Ok(self.d.cat(v))
    }

    /// `property name [(ports)]; [declarations] spec; endproperty`, or the
    /// same for `sequence`.
    fn property_decl(&mut self) -> Parsed<DocId> {
        let end_kw = if self.at("property") { "endproperty" } else { "endsequence" };
        let mut head = vec![self.bump(), self.sp(), self.ident()?];
        if self.at("(") {
            let open = self.bump();
            let mut items = Vec::new();
            while !self.at(")") && !self.at_eof() {
                items.push(self.formal_port()?);
            }
            head.push(self.list(open, items, ")", ListStyle::Auto, true)?);
        }
        head.push(self.expect(";")?);
        let mut body = Vec::new();
        // Local variables, as in `logic [7:0] v;`.
        while self.cur().kind == Kind::Keyword && TYPE_KEYWORDS.contains(&self.cur().text.as_str()) {
            body.push(self.d.brk());
            let d = match self.decl()? {
                Item::Doc(d) => d,
                Item::Row(_, cells) => self.join_row(&cells),
            };
            body.push(d);
        }
        let (prefix, prop) = self.property_spec()?;
        body.push(self.d.brk());
        if let Some(p) = prefix {
            body.push(p);
            body.push(self.d.brk());
        }
        body.push(prop);
        body.push(self.expect(";")?);
        let (inner, end) = self.expect_close(end_kw, CloserPlace::NewLine)?;
        body.push(inner);
        let label = self.end_label()?;
        let body = self.d.cat(body);
        let nested = self.nest_block(body);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    /// A port of a property or sequence: `a`, `logic [7:0] b`, `sequence
    /// s`, `untyped u`, `local input int n = 1`.
    fn formal_port(&mut self) -> Parsed<ListItem> {
        let first = self.begin_item();
        let mut ty = Vec::new();
        if self.at("local") {
            ty.push(self.bump());
            ty.push(self.sp());
            if self.at_any(DIRECTIONS) {
                ty.push(self.bump());
                ty.push(self.sp());
            }
        }
        if self.at_any(&["sequence", "property", "untyped"]) {
            ty.push(self.bump());
            ty.push(self.sp());
        } else if let Some(t) = self.type_cell()? {
            ty.push(t);
            ty.push(self.sp());
        }
        ty.push(self.ident()?);
        if self.at("=") {
            ty.push(self.sp());
            ty.push(self.bump());
            ty.push(self.sp());
            let e = self.expr()?;
            ty.push(self.edoc(e));
        }
        let mut cells = vec![Some(self.d.cat(ty))];
        self.list_comma(&mut cells, ")")?;
        Ok(ListItem { first, cells, tight: false })
    }

    /// A property with its optional clock and reset:
    /// `@(posedge clk) disable iff (!rst_n) a |-> b`. Returns the clock and
    /// reset, if any, and the property.
    fn property_spec(&mut self) -> Parsed<(Option<DocId>, DocId)> {
        self.in_property += 1;
        let spec = self.property_spec_inner();
        self.in_property -= 1;
        spec
    }

    fn property_spec_inner(&mut self) -> Parsed<(Option<DocId>, DocId)> {
        let mut prefix = Vec::new();
        if self.at("@") {
            prefix.push(self.timing()?);
        }
        if self.at("disable") {
            if !prefix.is_empty() {
                prefix.push(self.sp());
            }
            prefix.push(self.bump());
            prefix.push(self.sp());
            prefix.push(self.expect("iff")?);
            prefix.push(self.sp());
            prefix.push(self.paren_expr()?);
        }
        let e = self.expr()?;
        let e = self.edoc(e);
        let prefix = if prefix.is_empty() { None } else { Some(self.d.cat(prefix)) };
        Ok((prefix, e))
    }

    fn case_stmt(&mut self, scope: Scope) -> Parsed<DocId> {
        let mut head = Vec::new();
        if self.at_any(&["unique", "unique0", "priority"]) {
            head.push(self.bump());
            head.push(self.sp());
        }
        if self.at("randcase") {
            // `randcase` picks an item at random, by the weights in front
            // of the items, and has no expression of its own.
            head.push(self.bump());
        } else if self.at_any(&["case", "casex", "casez"]) {
            head.push(self.bump());
            head.push(self.sp());
            head.push(self.paren_expr()?);
        } else {
            return Err(());
        }
        if self.at("inside") {
            head.push(self.sp());
            head.push(self.bump());
        }
        let mut entries = Vec::new();
        while !self.at_eof() && !self.at("endcase") {
            let first = self.begin_item();
            let out = self.parse_or_keep(|p| p.case_item(scope));
            entries.push(Entry { first, out });
        }
        let body = self.assemble(&entries);
        let (inner, end) = self.expect_close("endcase", CloserPlace::NewLine)?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end]))
    }

    fn case_item(&mut self, scope: Scope) -> Parsed<Item> {
        let start = self.pos;
        let mut label = Vec::new();
        if self.at("default") {
            label.push(self.bump());
        } else {
            loop {
                let e = self.expr()?;
                label.push(self.edoc(e));
                if self.at(",") {
                    label.push(self.bump());
                    let blank_lines = self.blank_lines_before(self.pos);
                    if blank_lines > 0 {
                        // Keep blank lines the author put between labels.
                        label.push(self.d.blank(blank_lines as u32));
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
        } else if self.macro_call_ends(start, self.pos) {
            // A macro call that stands for case items, as in
            // `VECTOR_INCLUDE("items.sv").
            return Ok(Item::Doc(self.d.cat(label)));
        } else if !self.t[self.pos - 1].is("default") {
            return Err(());
        }
        let label = self.d.cat(label);
        if self.at("begin") {
            let b = self.block(scope)?;
            let s = self.sp();
            return Ok(Item::Doc(self.d.cat(vec![label, s, b])));
        }
        if self.at(";") {
            // An empty statement (`default: ;`) has nothing to line up with
            // the statements of other items, so it is not padded.
            let s = self.sp();
            let semi = self.bump();
            return Ok(Item::Doc(self.d.cat(vec![label, s, semi])));
        }
        if !self.t[self.pos - 1].trailing.is_empty() {
            // A line comment after the colon ends the label's line, so the
            // statement goes on the next line, one level deeper.
            let stmt = match self.item(scope)? {
                Item::Doc(d) => d,
                Item::Row(_, cells) => self.join_row(&cells),
            };
            let b = self.d.brk();
            let inner = self.d.cat(vec![b, stmt]);
            let nested = self.nest_block(inner);
            return Ok(Item::Doc(self.d.cat(vec![label, nested])));
        }
        let is_if = self.at("if") || (self.at_any(&["unique", "unique0", "priority"]) && self.nth(1).is("if"));
        let mut stmt = match self.item(scope)? {
            // `x: a = b;` aligns at the label and at `=`.
            Item::Row(RowKind::Assign, cells) => return Ok(Item::Row(RowKind::Case, vec![Some(label), cells[0], cells[1]])),
            Item::Doc(d) => d,
            Item::Row(_, cells) => self.join_row(&cells),
        };
        // `x: if (c) a; else b;` puts `else` under `if`, where it cannot
        // be read as the next case item.
        if is_if {
            stmt = self.d.align(stmt);
        }
        Ok(Item::Row(RowKind::Case, vec![Some(label), Some(stmt)]))
    }

    fn for_stmt(&mut self, scope: Scope) -> Parsed<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let open = self.expect("(")?;
        let mut v = vec![kw, s, open];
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
        v.push(self.body(scope)?);
        Ok(self.d.cat(v))
    }

    /// `a = 1, b++` inside `for (...)`. In the initialization, each
    /// assignment may declare its variable: `int i = 0, T t = t.first()`.
    fn assign_list(&mut self, end: &str) -> Parsed<DocId> {
        let mut v = Vec::new();
        while !self.at(end) {
            if let Some(ty) = self.type_cell()? {
                v.push(ty);
                v.push(self.sp());
            }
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

    fn loop_stmt(&mut self, scope: Scope) -> Parsed<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let cond = self.paren_expr()?;
        let body = self.body(scope)?;
        Ok(self.d.cat(vec![kw, s, cond, body]))
    }

    fn do_while(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        if self.at("begin") {
            let body = self.body(Scope::Stmt)?;
            let tail = self.do_while_tail()?;
            let s = self.sp();
            return Ok(self.d.cat(vec![kw, body, s, tail]));
        }
        // A statement on the line of `do` keeps `while` on that line too,
        // where it cannot be read as a loop of its own: `do k--; while (k);`.
        // A statement on the next line puts `while` on the line after it.
        let stmt = match self.item(Scope::Stmt)? {
            Item::Doc(d) => d,
            Item::Row(_, cells) => self.join_row(&cells),
        };
        let tail = self.do_while_tail()?;
        let (s1, s2) = (self.sp(), self.sp());
        let same = self.d.cat(vec![s1, stmt, s2, tail]);
        let same = self.d.flat(same);
        let (b1, b2) = (self.d.brk(), self.d.brk());
        let next = self.d.cat(vec![b1, stmt]);
        let next = self.nest_block(next);
        let next = self.d.cat(vec![next, b2, tail]);
        let rest = self.d.alt(same, next);
        Ok(self.d.cat(vec![kw, rest]))
    }

    /// `while (cond);` at the end of `do ... while`.
    fn do_while_tail(&mut self) -> Parsed<DocId> {
        let w = self.expect("while")?;
        let s = self.sp();
        let cond = self.paren_expr()?;
        let semi = self.expect(";")?;
        Ok(self.d.cat(vec![w, s, cond, semi]))
    }

    /// `@(...)`, `@*`, `@name`, `#delay`.
    fn timing(&mut self) -> Parsed<DocId> {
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
        // An event, which may be a member: `@done`, `@p_sequencer.tick`.
        if !self.at("(") {
            let mut v = vec![at, self.ident()?];
            while self.at(".") && self.nth(1).kind == Kind::Ident {
                v.push(self.bump());
                v.push(self.bump());
            }
            return Ok(self.d.cat(v));
        }
        let open = self.bump();
        let mut v = vec![at, open];
        if self.at("*") {
            v.push(self.bump());
        } else {
            // Long event lists wrap before `or` or after a comma.
            v.push(self.event()?);
            loop {
                if self.at("or") {
                    let start = self.pos;
                    let or = self.bump();
                    let s = self.sp();
                    let e = self.event()?;
                    let item = self.d.cat(vec![or, s, e]);
                    v.push(self.wrap(start, item));
                } else if self.at(",") {
                    v.push(self.bump());
                    let start = self.pos;
                    let e = self.event()?;
                    v.push(self.wrap(start, e));
                } else {
                    break;
                }
            }
        }
        v.push(self.expect(")")?);
        Ok(self.d.cat(v))
    }

    /// One event of an event control: `[posedge] e [iff cond]`.
    fn event(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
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
        Ok(self.d.cat(v))
    }

    fn process(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump()];
        if self.at("@") || self.at("#") {
            v.push(self.sp());
            v.push(self.timing()?);
        }
        v.push(self.body(Scope::Stmt)?);
        Ok(self.d.cat(v))
    }

    /// `[default|global] clocking [name] @(event); ... endclocking`, with
    /// `default` or `global` already in `prefix`.
    fn clocking(&mut self, prefix: Vec<DocId>) -> Parsed<DocId> {
        let mut head = prefix;
        head.push(self.bump());
        if self.cur().kind == Kind::Ident {
            head.push(self.sp());
            head.push(self.bump());
        }
        if self.at(";") {
            // `default clocking cb;` names a clocking block declared
            // elsewhere.
            head.push(self.bump());
            return Ok(self.d.cat(head));
        }
        head.push(self.sp());
        head.push(self.timing()?);
        head.push(self.expect(";")?);
        let entries = self.entries_until(Scope::Module, &["endclocking"]);
        let body = self.assemble(&entries);
        let (inner, end) = self.expect_close("endclocking", CloserPlace::NewLine)?;
        let label = self.end_label()?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    /// `constraint name { ... }`, or its prototype, `constraint name;`.
    /// `quals` holds qualifiers such as `static` or `extern`.
    fn constraint_decl(&mut self, mut v: Vec<DocId>) -> Parsed<DocId> {
        v.push(self.bump());
        v.push(self.sp());
        v.push(self.ident()?);
        // `constraint cls::name { ... }` defines an extern constraint.
        while self.at("::") {
            v.push(self.bump());
            v.push(self.ident()?);
        }
        if self.at(";") {
            v.push(self.bump());
        } else {
            v.push(self.sp());
            v.push(self.block(Scope::Constraint)?);
        }
        Ok(self.d.cat(v))
    }

    /// Whether a constraint set in braces starts here: `{ a < b; }`, as
    /// opposed to a concatenation, which holds no `;` and no `if` or
    /// `foreach`. A set may also hold only a macro call, as in
    /// ``{ `CHECK(x) }``; such a group is a set unless an operator follows
    /// it, as `==` follows the concatenation in `{a, b} == c;`.
    fn at_constraint_set(&self, scope: Scope) -> bool {
        if scope != Scope::Constraint || !self.at("{") {
            return false;
        }
        if self.group_holds(self.pos, &[";", "if", "foreach"]) {
            return true;
        }
        let after = &self.t[self.skip_group(self.pos)];
        let closer = after.is("}") || after.is(")") || after.is(",");
        let operator_follows = (after.kind == Kind::Op && !closer) || after.is("inside") || after.is("dist");
        !operator_follows
    }

    /// Whether the group that opens at token `open` holds one of `words`
    /// outside the groups nested in it.
    fn group_holds(&self, open: usize, words: &[&str]) -> bool {
        let end = self.skip_group(open);
        let mut i = open + 1;
        while i + 1 < end {
            let t = &self.t[i];
            if words.iter().any(|w| t.is(w)) {
                return true;
            }
            i = if matches!(t.text.as_str(), "(" | "[" | "{" | "'{") && t.kind == Kind::Op { self.skip_group(i) } else { i + 1 };
        }
        false
    }

    /// One item of a constraint block (IEEE 1800 18.5): an expression,
    /// `a -> b`, `if`, `foreach`, `solve a before b`, `soft a == b`,
    /// `disable soft a` or `unique {a, b}`.
    fn constraint_item(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        match self.cur().text.as_str() {
            "if" => return self.if_stmt(Scope::Constraint),
            "foreach" => return self.loop_stmt(Scope::Constraint),
            "solve" => {
                v.push(self.bump());
                v.push(self.sp());
                self.expr_list(&mut v)?;
                v.push(self.sp());
                v.push(self.expect("before")?);
                v.push(self.sp());
                self.expr_list(&mut v)?;
                v.push(self.expect(";")?);
                return Ok(self.d.cat(v));
            }
            "soft" => {
                v.push(self.bump());
                v.push(self.sp());
            }
            "disable" => {
                v.push(self.bump());
                v.push(self.sp());
                v.push(self.expect("soft")?);
                v.push(self.sp());
            }
            "unique" => {
                v.push(self.bump());
                v.push(self.sp());
                if !self.at("{") {
                    return Err(());
                }
                v.push(self.concat()?);
                v.push(self.expect(";")?);
                return Ok(self.d.cat(v));
            }
            _ => {}
        }
        // An implication, whose right side is a constraint or a set of
        // them, binds looser than any operator of an expression on its left.
        let start = self.pos;
        let e = self.binary(IMPLICATION_PREC + 1)?;
        v.push(self.edoc(e));
        if v.len() == 1 && self.at("->") {
            v.push(self.sp());
            v.push(self.bump());
            v.push(self.body(Scope::Constraint)?);
        } else if self.at(";") {
            v.push(self.bump());
        } else if !self.macro_call_ends(start, self.pos) {
            // A macro call, such as `DV_COMMON_CLK_CONSTRAINT(f), may stand
            // for a constraint, with no semicolon after it.
            return Err(());
        }
        Ok(self.d.cat(v))
    }

    /// `e1, e2, ...` for `solve ... before ...`.
    fn expr_list(&mut self, v: &mut Vec<DocId>) -> Parsed<()> {
        let e = self.expr()?;
        v.push(self.edoc(e));
        // Long lists wrap after a comma.
        while self.at(",") {
            v.push(self.bump());
            let start = self.pos;
            let e = self.expr()?;
            let e = self.edoc(e);
            v.push(self.wrap(start, e));
        }
        Ok(())
    }

    /// The weighted values after `dist`: `{0 := 1, [1:5] :/ 4, default :/ 1}`.
    fn dist_list(&mut self) -> Parsed<DocId> {
        let open = self.expect("{")?;
        let mut items = Vec::new();
        while !self.at("}") && !self.at_eof() {
            let first = self.begin_item();
            let value = if self.at("[") {
                self.select()?
            } else {
                let e = self.expr()?;
                self.edoc(e)
            };
            let mut v = vec![value];
            // `:=` and `:/` lex as two tokens each.
            if self.at(":") && (self.nth(1).is("=") || self.nth(1).is("/")) {
                v.push(self.sp());
                let colon = self.bump();
                let weight = self.bump();
                v.push(self.d.cat(vec![colon, weight]));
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

    /// `covergroup name [(args)] [@(event) | with function sample(args)];
    /// ... endgroup`.
    fn covergroup(&mut self) -> Parsed<DocId> {
        let mut head = vec![self.bump(), self.sp(), self.ident()?];
        if self.at("(") {
            head.push(self.tf_ports()?);
        }
        if self.at("@") {
            head.push(self.sp());
            head.push(self.timing()?);
        } else if self.at("with") {
            head.push(self.sp());
            head.push(self.bump());
            head.push(self.sp());
            head.push(self.expect("function")?);
            head.push(self.sp());
            head.push(self.ident()?);
            if !self.at("(") {
                return Err(());
            }
            head.push(self.tf_ports()?);
        }
        head.push(self.expect(";")?);
        let entries = self.entries_until(Scope::Stmt, &["endgroup"]);
        let body = self.assemble(&entries);
        let (inner, end) = self.expect_close("endgroup", CloserPlace::NewLine)?;
        let label = self.end_label()?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    /// `coverpoint e [iff (c)]` or `cross a, b [iff (c)]`, then `;` or
    /// bins in braces. The items of a covergroup parse as statements, so
    /// that a covergroup assembled by macros, as in riscv-dv, still parses.
    fn cover_point(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump(), self.sp()];
        self.expr_list(&mut v)?;
        if self.at("iff") {
            // A comment on its own line in front of `iff` takes the line
            // break, which keeps it at the indent a first pass that
            // wrapped here put it at.
            let comment_line = self.cur().leading.first().is_some_and(|c| c.own_line);
            let s = self.sp();
            let kw = self.bump();
            let s2 = self.sp();
            let cond = self.paren_expr()?;
            let iff = self.d.cat(vec![kw, s2, cond]);
            let b = self.d.brk();
            let next = self.d.cat(vec![b, iff]);
            let next = self.nest_block(next);
            if comment_line {
                v.push(next);
            } else {
                let same = self.d.cat(vec![s, iff]);
                v.push(self.d.alt(same, next));
            }
        }
        if self.at(";") {
            v.push(self.bump());
        } else {
            v.push(self.sp());
            v.push(self.block(Scope::Stmt)?);
        }
        Ok(self.d.cat(v))
    }

    /// `[wildcard] bins name [[n]] = values [with (e)] [iff (e)];`, where
    /// the values are a set in braces, `default`, transitions such as
    /// `(IDLE => BUSY)`, or an expression that selects bins of a cross.
    fn bins(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        if self.at("wildcard") {
            v.push(self.bump());
            v.push(self.sp());
        }
        v.push(self.bump());
        v.push(self.sp());
        v.push(self.ident()?);
        if self.at("[") {
            v.push(self.select()?);
        }
        v.push(self.sp());
        let op = self.expect("=")?;
        let start = self.pos;
        let mut value = Vec::new();
        if self.at("{") {
            value.push(self.concat()?);
        } else if self.at("default") {
            value.push(self.bump());
            if self.at("sequence") {
                value.push(self.sp());
                value.push(self.bump());
            }
        } else if self.at("(") && self.group_holds(self.pos, &["=>"]) {
            value.push(self.transitions()?);
        } else {
            let e = self.expr()?;
            value.push(self.edoc(e));
        }
        for kw in ["with", "iff"] {
            if self.at(kw) {
                value.push(self.sp());
                value.push(self.bump());
                value.push(self.sp());
                value.push(self.paren_expr()?);
            }
        }
        let value = self.d.cat(value);
        v.push(self.after_op(op, value, start));
        v.push(self.expect(";")?);
        Ok(self.d.cat(v))
    }

    /// Transitions of a coverpoint's values: `(0 => 1[*3] => 2), (4, 5 => 6)`.
    fn transitions(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        loop {
            v.push(self.expect("(")?);
            loop {
                let e = self.expr()?;
                v.push(self.edoc(e));
                if self.at(",") {
                    v.push(self.bump());
                    v.push(self.sp());
                } else if self.at("=>") {
                    v.push(self.sp());
                    v.push(self.bump());
                    v.push(self.sp());
                } else {
                    break;
                }
            }
            v.push(self.expect(")")?);
            if !self.at(",") {
                return Ok(self.d.cat(v));
            }
            v.push(self.bump());
            v.push(self.sp());
        }
    }

    /// A clocking skew: an edge, a delay, or both, as in `negedge`, `#1`,
    /// `posedge #2`.
    fn clocking_skew(&mut self) -> Parsed<DocId> {
        let mut v = Vec::new();
        if self.at_any(&["posedge", "negedge", "edge"]) {
            v.push(self.bump());
        }
        if self.at("#") {
            if !v.is_empty() {
                v.push(self.sp());
            }
            v.push(self.timing()?);
        }
        if v.is_empty() {
            return Err(());
        }
        Ok(self.d.cat(v))
    }

    fn generate(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        let entries = self.entries_until(Scope::Module, &["endgenerate"]);
        let body = self.assemble(&entries);
        let (inner, end) = self.expect_close("endgenerate", CloserPlace::NewLine)?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        Ok(self.d.cat(vec![kw, nested, b, end]))
    }

    /// `lhs = rhs;` with the right side on the same line or the next one.
    fn rhs(&mut self, op: DocId) -> Parsed<DocId> {
        let start = self.pos;
        let mut pre = Vec::new();
        if self.at("#") || self.at("@") {
            pre.push(self.timing()?);
            pre.push(self.sp());
        }
        // A type, for the default of `parameter type T = logic [7:0]`.
        pre.push(self.expr_or_type()?);
        let rhs = self.d.cat(pre);
        Ok(self.after_op(op, rhs, start))
    }

    fn expr_stmt(&mut self) -> Parsed<Item> {
        let start = self.pos;
        let lhs = self.unary()?;
        let lhs = self.edoc(lhs);
        if self.at_any(ASSIGN_OPS) {
            let op = self.bump();
            let rhs = self.rhs(op)?;
            let semi = self.expect(";")?;
            let rest = self.d.cat(vec![rhs, semi]);
            return Ok(Item::Row(RowKind::Assign, vec![Some(lhs), Some(rest)]));
        }
        let mut v = vec![lhs];
        if self.at("++") || self.at("--") {
            v.push(self.bump());
        }
        if self.at(";") {
            v.push(self.bump());
        } else if !self.macro_call_ends(start, self.pos) {
            return Err(());
        }
        Ok(Item::Doc(self.d.cat(v)))
    }

    /// The instances of a gate primitive: `and g1 (o, a, b), g2 (p, c, d);`,
    /// with an optional strength and delay after the gate, and optional
    /// names: `bufif0 (weak0, strong1) #2 (o, a, en);`.
    fn gate_instances(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump()];
        if self.at("(") && self.nth(1).kind == Kind::Keyword {
            v.push(self.sp());
            v.push(self.drive_strength()?);
        }
        if self.at("#") {
            v.push(self.sp());
            // `#(rise, fall)` takes several delays.
            if self.nth(1).is("(") {
                let h = self.bump();
                let args = self.call_args()?;
                v.push(self.d.cat(vec![h, args]));
            } else {
                v.push(self.timing()?);
            }
        }
        loop {
            v.push(self.sp());
            if self.cur().kind == Kind::Ident {
                v.push(self.bump());
                if let Some(d) = self.dims()? {
                    v.push(self.sp());
                    v.push(d);
                }
                v.push(self.sp());
            }
            if !self.at("(") {
                return Err(());
            }
            v.push(self.call_args()?);
            if !self.at(",") {
                break;
            }
            v.push(self.bump());
        }
        v.push(self.expect(";")?);
        Ok(self.d.cat(v))
    }

    /// A drive strength: `(weak0, weak1)`, `(strong0, pull1)`, `(highz1, supply0)`.
    fn drive_strength(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump(), self.bump()];
        // A pull gate takes one strength: `pullup (weak1) p (o);`.
        if self.at(",") {
            v.push(self.bump());
            v.push(self.sp());
            if self.cur().kind != Kind::Keyword {
                return Err(());
            }
            v.push(self.bump());
        }
        v.push(self.expect(")")?);
        Ok(self.d.cat(v))
    }

    fn cont_assign(&mut self) -> Parsed<Item> {
        let kind = match self.cur().text.as_str() {
            "force" => RowKind::Force,
            "defparam" => RowKind::Defparam,
            _ => RowKind::ContAssign,
        };
        let mut kw = self.bump();
        if self.at("(") && self.nth(1).kind == Kind::Keyword {
            let s = self.sp();
            let strength = self.drive_strength()?;
            kw = self.d.cat(vec![kw, s, strength]);
        }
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
            return Ok(Item::Row(kind, vec![Some(kw), Some(lhs), Some(rest)]));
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
        Ok(Item::Doc(self.d.cat(v)))
    }

    // --- Declarations -----------------------------------------------------

    /// Type keywords, a user type, signing, and packed dimensions, as one
    /// cell (`logic [7:0]`), so that names line up after the longest type.
    fn type_cell(&mut self) -> Parsed<Option<DocId>> {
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
    fn data_type(&mut self) -> Parsed<(Option<DocId>, Option<DocId>)> {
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
                    ty.push(self.param_values()?);
                }
                continue;
            }
            break;
        }
        let dims = self.dims()?;
        let ty = if ty.is_empty() { None } else { Some(self.d.cat(ty)) };
        Ok((ty, dims))
    }

    /// An argument or parameter value, which can be a type, as in
    /// `uvm_config_db#(virtual bus_if)` or `$bits(logic [3:0])`.
    fn expr_or_type(&mut self) -> Parsed<DocId> {
        let t = self.cur();
        // `bit'(x)` is a cast, which is an expression.
        let is_type = t.kind == Kind::Keyword && TYPE_KEYWORDS.contains(&t.text.as_str()) && !self.nth(1).is("'");
        if !is_type {
            let e = self.expr()?;
            return Ok(self.edoc(e));
        }
        let (ty, dims) = self.data_type()?;
        let mut v = vec![ty.ok_or(())?];
        // `virtual bus_if` or `virtual bus_if#(W)`: data_type takes a name
        // as a type only when another name follows it.
        if self.cur().kind == Kind::Ident {
            v.push(self.sp());
            v.push(self.bump());
            if self.at("#") && self.nth(1).is("(") {
                v.push(self.param_values()?);
            }
        }
        if let Some(d) = dims {
            v.push(self.sp());
            v.push(d);
        }
        Ok(self.d.cat(v))
    }

    /// `#(8, .W(2))`: the parameter values of a class or interface type.
    fn param_values(&mut self) -> Parsed<DocId> {
        let h = self.bump();
        let (open, items) = self.conn_items(")")?;
        let open = self.d.cat(vec![h, open]);
        self.list(open, items, ")", ListStyle::Auto, true)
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

    fn dims(&mut self) -> Parsed<Option<DocId>> {
        let mut v = Vec::new();
        while self.at("[") {
            // An associative array indexed by any value, `[*]`, or by a
            // type, as in `[string]`.
            let index = self.nth(1);
            if index.is("*") || (index.kind == Kind::Keyword && TYPE_KEYWORDS.contains(&index.text.as_str())) {
                let open = self.bump();
                let inner = if self.at("*") { self.bump() } else { self.expr_or_type()? };
                let close = self.expect("]")?;
                v.push(self.d.cat(vec![open, inner, close]));
                continue;
            }
            v.push(self.select()?);
        }
        Ok(if v.is_empty() { None } else { Some(self.d.cat(v)) })
    }

    fn enum_type(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        let mut head = vec![kw];
        let (mut ty, mut dims) = self.data_type()?;
        // data_type takes a name as a type only when another name follows
        // it, and a base type named by the user, as in
        // `enum action_mask_t {...}`, is followed by `{` or dimensions.
        if ty.is_none() && dims.is_none() && self.cur().kind == Kind::Ident {
            let mut v = vec![self.bump()];
            while self.at("::") {
                v.push(self.bump());
                v.push(self.ident()?);
            }
            ty = Some(self.d.cat(v));
            dims = self.dims()?;
        }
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
            // A macro call may stand for members, as in
            // `VECTOR_INCLUDE("members.sv"). Without a comma after it, it
            // must end its line, like a macro call that stands for a
            // statement.
            let macro_start = self.pos - 1;
            if self.t[macro_start].kind == Kind::Macro && self.at("(") {
                v.push(self.macro_args()?);
                if !self.at(",") && !self.at("}") {
                    if !self.macro_call_ends(macro_start, self.pos) {
                        return Err(());
                    }
                    v.push(self.d.hard());
                }
            }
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

    fn struct_type(&mut self) -> Parsed<DocId> {
        let mut head = vec![self.bump()];
        while self.at_any(&["packed", "signed", "unsigned", "tagged"]) {
            head.push(self.sp());
            head.push(self.bump());
        }
        head.push(self.sp());
        head.push(self.expect("{")?);
        let entries = self.entries_until(Scope::Stmt, &["}"]);
        let body = self.assemble(&entries);
        let (inner, close) = self.expect_close("}", CloserPlace::NewLine)?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, close]))
    }

    /// One declarator: name, unpacked dimensions, optional `= value`.
    /// Returns (name cell, value cell).
    fn declarator(&mut self) -> Parsed<(DocId, Option<DocId>)> {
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

    fn decl(&mut self) -> Parsed<Item> {
        let mut dir = if self.at_any(DIRECTIONS) { Some(self.bump()) } else { None };
        // A clocking block signal's skew, as in `input #1step a;`.
        if let Some(d) = dir
            && self.at_any(&["#", "posedge", "negedge", "edge"])
        {
            let s = self.sp();
            let skew = self.clocking_skew()?;
            dir = Some(self.d.cat(vec![d, s, skew]));
        }
        let (ty, dims) = self.data_type()?;
        let decls = self.declarator_list()?;
        let semi = self.expect(";")?;
        let kind = if dir.is_some() { RowKind::DirDecl } else { RowKind::Decl };
        let mut cells = vec![dir, ty, Some(dims.unwrap_or(self.run_on))];
        if let [one] = decls[..] {
            let Declarator { name, value, .. } = one;
            match value {
                Some(v) => {
                    cells.push(Some(name));
                    cells.push(Some(self.d.cat(vec![v, semi])));
                }
                None => cells.push(Some(self.d.cat(vec![name, semi]))),
            }
        } else {
            cells.push(Some(self.declarators(decls, semi)));
        }
        Ok(Item::Row(kind, cells))
    }

    fn param_decl(&mut self) -> Parsed<Item> {
        let kw = self.bump();
        let (ty, dims) = if self.at("type") { (Some(self.bump()), None) } else { self.data_type()? };
        let mut cells = vec![Some(kw), ty, Some(dims.unwrap_or(self.run_on))];
        let decls = self.declarator_list()?;
        let semi = self.expect(";")?;
        if let [Declarator { name, value: Some(value), .. }] = decls[..] {
            cells.push(Some(name));
            cells.push(Some(self.d.cat(vec![value, semi])));
            return Ok(Item::Row(RowKind::Param, cells));
        }
        cells.push(Some(self.declarators(decls, semi)));
        Ok(Item::Row(RowKind::Param, cells))
    }

    /// The names of a declaration, each with its value and the comma
    /// after it: `a = 1, b`.
    fn declarator_list(&mut self) -> Parsed<Vec<Declarator>> {
        let mut decls = Vec::new();
        loop {
            let start = self.pos;
            let (name, value) = self.declarator()?;
            let comma = self.eat(",");
            decls.push(Declarator { start, name, value, comma });
            if comma.is_none() {
                return Ok(decls);
            }
        }
    }

    /// The names of a declaration, each with its value and comma, and the
    /// `;` after them: `a = 1, b = 2;`. Lines wrap after a comma, at
    /// continuation indent, rather than inside a value.
    fn declarators(&mut self, decls: Vec<Declarator>, semi: DocId) -> DocId {
        let mut v = Vec::new();
        for (k, Declarator { start, name, value, comma }) in decls.into_iter().enumerate() {
            let mut one = vec![name];
            if let Some(val) = value {
                one.push(self.sp());
                one.push(val);
            }
            if let Some(c) = comma {
                one.push(c);
            }
            let one = self.d.cat(one);
            let one = self.d.keep_together(crate::build::KEEP_TOGETHER, one);
            v.push(if k > 0 { self.wrap(start, one) } else { one });
        }
        v.push(semi);
        self.d.cat(v)
    }

    fn typedef(&mut self) -> Parsed<Item> {
        let kw = self.bump();
        if self.at("class") || self.at("interface") {
            let c = self.bump();
            let s1 = self.sp();
            let s2 = self.sp();
            let name = self.ident()?;
            let semi = self.expect(";")?;
            return Ok(Item::Doc(self.d.cat(vec![kw, s1, c, s2, name, semi])));
        }
        let (ty, dims) = self.data_type()?;
        let name = self.ident()?;
        let mut n = vec![name];
        if let Some(d) = self.dims()? {
            n.push(self.sp());
            n.push(d);
        }
        n.push(self.expect(";")?);
        let name = self.d.cat(n);
        Ok(Item::Row(RowKind::Typedef, vec![Some(kw), ty, Some(dims.unwrap_or(self.run_on)), Some(name)]))
    }

    /// The rest of `import "DPI-C" [context|pure] [c_name =] function
    /// prototype;` or `export "DPI-C" [c_name =] function name;` after
    /// `import` or `export` (in `kw`).
    fn dpi(&mut self, kw: DocId) -> Parsed<DocId> {
        let mut quals = vec![kw, self.sp(), self.bump(), self.sp()];
        if self.at("context") || self.at("pure") {
            quals.push(self.bump());
            quals.push(self.sp());
        }
        if self.cur().kind == Kind::Ident && self.nth(1).is("=") {
            quals.push(self.bump());
            quals.push(self.sp());
            quals.push(self.bump());
            quals.push(self.sp());
        }
        if !(self.at("function") || self.at("task")) {
            return Err(());
        }
        self.subroutine(quals)
    }

    /// `modport name (dir a, b, dir c, import f, clocking cb), ...;`
    fn modport(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.bump()];
        loop {
            v.push(self.sp());
            v.push(self.ident()?);
            v.push(self.sp());
            let open = self.expect("(")?;
            let mut items = Vec::new();
            while !self.at(")") && !self.at_eof() {
                let first = self.begin_item();
                let mut cell = Vec::new();
                match self.cur().text.as_str() {
                    "input" | "output" | "inout" | "ref" | "clocking" => {
                        cell.push(self.bump());
                        cell.push(self.sp());
                    }
                    "import" | "export" => {
                        cell.push(self.bump());
                        cell.push(self.sp());
                        if self.at("task") || self.at("function") {
                            cell.push(self.bump());
                            cell.push(self.sp());
                        }
                    }
                    _ => {}
                }
                if self.at(".") {
                    // `.name(expr)`, a modport expression.
                    cell.push(self.bump());
                    cell.push(self.ident()?);
                    cell.push(self.paren_expr()?);
                } else {
                    cell.push(self.ident()?);
                }
                if self.at(",") {
                    cell.push(self.bump());
                } else if !self.at(")") {
                    return Err(());
                }
                let cell = self.d.cat(cell);
                items.push(ListItem { first, cells: vec![Some(cell)], tight: false });
            }
            v.push(self.list(open, items, ")", ListStyle::Auto, true)?);
            if !self.at(",") {
                break;
            }
            v.push(self.bump());
        }
        v.push(self.expect(";")?);
        Ok(self.d.cat(v))
    }

    fn import(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        if self.cur().kind == Kind::Str {
            return self.dpi(kw);
        }
        let mut v = vec![kw, self.d.text(" ")];
        // Long lists wrap after a comma.
        let mut first = true;
        loop {
            let start = self.pos;
            let mut item = vec![self.ident()?];
            while self.at("::") {
                item.push(self.bump());
                if self.at("*") { item.push(self.bump()) } else { item.push(self.ident()?) }
            }
            let item = self.d.cat(item);
            v.push(if first { item } else { self.wrap(start, item) });
            first = false;
            if !self.at(",") {
                break;
            }
            v.push(self.bump());
        }
        v.push(self.expect(";")?);
        Ok(self.d.cat(v))
    }

    /// An ANSI port or a subroutine argument: direction, type, dims, name.
    fn port_item(&mut self, end: &str) -> Parsed<ListItem> {
        let first = self.begin_item();
        let dir = if self.at("const") && self.nth(1).is("ref") {
            let c = self.bump();
            let s = self.sp();
            let r = self.bump();
            Some(self.d.cat(vec![c, s, r]))
        } else if self.at_any(DIRECTIONS) {
            Some(self.bump())
        } else {
            None
        };
        let (ty, dims) = if self.at("interface") {
            // A generic interface port: `interface bus` or
            // `interface.mp bus`.
            let mut v = vec![self.bump()];
            if self.at(".") {
                v.push(self.bump());
                v.push(self.ident()?);
            }
            (Some(self.d.cat(v)), None)
        } else {
            self.data_type()?
        };
        let (name, value) = self.declarator()?;
        let mut cells = vec![dir, ty, Some(dims.unwrap_or(self.run_on))];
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
    fn list_comma(&mut self, cells: &mut [Option<DocId>], end: &str) -> Parsed<()> {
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

    fn param_item(&mut self) -> Parsed<ListItem> {
        let first = self.begin_item();
        let kw = if self.at("parameter") || self.at("localparam") { Some(self.bump()) } else { None };
        let (ty, dims) = if self.at("type") { (Some(self.bump()), None) } else { self.data_type()? };
        let (name, value) = self.declarator()?;
        let mut cells = vec![kw, ty, Some(dims.unwrap_or(self.run_on)), Some(name)];
        if let Some(v) = value {
            cells.push(Some(v));
        }
        self.list_comma(&mut cells, ")")?;
        Ok(ListItem { first, cells, tight: false })
    }

    fn module(&mut self) -> Parsed<DocId> {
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
        let entries = self.entries_until(Scope::Module, &[end_kw]);
        let (nested, end) = self.unit_body(&entries, end_kw)?;
        let label = self.end_label()?;
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    fn package(&mut self) -> Parsed<DocId> {
        let kw = self.bump();
        let s = self.sp();
        let name = self.ident()?;
        let semi = self.expect(";")?;
        let entries = self.entries_until(Scope::Module, &["endpackage"]);
        let (nested, end) = self.unit_body(&entries, "endpackage")?;
        let label = self.end_label()?;
        let b = self.d.brk();
        Ok(self.d.cat(vec![kw, s, name, semi, nested, b, end, label]))
    }

    fn subroutine(&mut self, quals: Vec<DocId>) -> Parsed<DocId> {
        let proto = !opens_block(self.t, self.pos);
        let kw = self.bump();
        let end_kw = if self.t[self.pos - 1].is("task") { "endtask" } else { "endfunction" };
        let mut head = quals;
        head.push(kw);
        if self.at("automatic") || self.at("static") {
            head.push(self.sp());
            head.push(self.bump());
        }
        // Return type, unless the name follows directly. The name may be
        // scoped, as in `cls::f`, and so may a return type, as in
        // `function cls::t cls::f();`.
        let is_name = |t: &Token| t.kind == Kind::Ident || t.is("new");
        let mut k = 1;
        while self.nth(k).is("::") && is_name(self.nth(k + 1)) {
            k += 2;
        }
        let name_next = is_name(self.cur()) && (self.nth(k).is("(") || self.nth(k).is(";"));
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
            head.push(self.tf_ports()?);
        }
        head.push(self.expect(";")?);
        if proto {
            return Ok(self.d.cat(head));
        }
        let entries = self.entries_until(Scope::Stmt, &[end_kw]);
        let body = self.assemble(&entries);
        let (inner, end) = self.expect_close(end_kw, CloserPlace::NewLine)?;
        let label = self.end_label()?;
        let inner = self.d.cat(vec![body, inner]);
        let nested = self.nest_block(inner);
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    /// The arguments of a function or task: `(input int a, ref b)`.
    fn tf_ports(&mut self) -> Parsed<DocId> {
        let open = self.bump();
        let mut items = Vec::new();
        while !self.at(")") && !self.at_eof() {
            items.push(self.port_item(")")?);
        }
        self.list(open, items, ")", ListStyle::Auto, true)
    }

    fn method_name(&mut self) -> Parsed<DocId> {
        if self.at("new") { Ok(self.bump()) } else { self.ident() }
    }

    /// `[virtual] class name [#(...)] [extends base [#(...)] [(args)]];`
    fn class(&mut self, quals: Vec<DocId>) -> Parsed<DocId> {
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
        let entries = self.entries_until(Scope::Module, &["endclass"]);
        let (nested, end) = self.unit_body(&entries, "endclass")?;
        let label = self.end_label()?;
        let b = self.d.brk();
        let head = self.d.cat(head);
        Ok(self.d.cat(vec![head, nested, b, end, label]))
    }

    /// `(` and named (`.a(x)`, `.a`, `.*`) or positional connections up to
    /// `end`. Returns the opening token and the items.
    fn conn_items(&mut self, end: &str) -> Parsed<(DocId, Vec<ListItem>)> {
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
                            v.push(self.expr_or_type()?);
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
            } else if self.at("@") {
                // The clock of a sampled value function: `$past(a, 1, en, @(posedge clk))`.
                vec![Some(self.timing()?)]
            } else {
                vec![Some(self.expr_or_type()?)]
            };
            self.list_comma(&mut cells, end)?;
            if cells.iter().all(|c| c.is_none()) {
                return Err(());
            }
            items.push(ListItem { first, cells, tight });
        }
        Ok((open, items))
    }

    /// The arguments of a macro call, which may be empty.
    fn macro_args(&mut self) -> Parsed<DocId> {
        let open = self.expect("(")?;
        let mut items = Vec::new();
        while !self.at(")") && !self.at_eof() {
            let first = self.begin_item();
            let mut cells = if self.at(",") { vec![None] } else { vec![Some(self.macro_arg()?)] };
            self.list_comma(&mut cells, ")")?;
            items.push(ListItem { first, cells, tight: false });
        }
        self.list(open, items, ")", ListStyle::Auto, true)
    }

    /// One argument of a macro call: an expression or a type, a keyword,
    /// or statements, constraints or covergroup items, which the macro
    /// pastes into its body, as in `DV_CHECK_RANDOMIZE_WITH_FATAL(x, a < b;)`.
    fn macro_arg(&mut self) -> Parsed<DocId> {
        let ends_arg = |t: &Token| t.is(",") || t.is(")");
        // A keyword on its own, as in `R_INSTR_CG_BEGIN(xor).
        if self.cur().kind == Kind::Keyword && ends_arg(self.nth(1)) {
            return Ok(self.bump());
        }
        // An expression may be a property, as in
        // `ASSERT(name, a |-> ##1 b, clk, rst).
        self.in_property += 1;
        let expr = self.attempt(|p| {
            let d = p.expr_or_type()?;
            if ends_arg(p.cur()) { Ok(d) } else { Err(()) }
        });
        self.in_property -= 1;
        if expr.is_ok() {
            return expr;
        }
        let in_property = std::mem::replace(&mut self.in_property, 0);
        let mut items = self.attempt(|p| p.macro_items(Scope::Stmt));
        if items.is_err() {
            items = self.attempt(|p| p.macro_items(Scope::Constraint));
        }
        self.in_property = in_property;
        items
    }

    /// The statements or constraints of a macro argument: each on a line
    /// of its own, like the statements of a block, or all on one line if
    /// they are on one line in the source and fit.
    fn macro_items(&mut self, scope: Scope) -> Parsed<DocId> {
        // Any part kept as written means the argument is something else,
        // such as constraints read as statements.
        let warnings = self.warnings.len();
        let mut entries = Vec::new();
        while !self.at(",") && !self.at(")") {
            if self.at_eof() {
                return Err(());
            }
            let first = self.begin_item();
            let out = self.sv_item(scope)?;
            // Stop at once, before reading on past the argument.
            if self.warnings.len() > warnings {
                return Err(());
            }
            entries.push(Entry { first, out });
        }
        if entries.is_empty() {
            return Err(());
        }
        let docs = self.finish_entries(&entries);
        // The comments in front of the first item belong to the argument,
        // and the list of arguments prints them.
        let mut flat = vec![docs[0]];
        let mut lines = vec![docs[0]];
        let mut one_line = true;
        for (e, &d) in entries.iter().zip(&docs).skip(1) {
            one_line &= !self.starts_line(e.first);
            let c = self.entry_comments(e.first);
            let s = self.sp();
            flat.extend([s, c, d]);
            let n = self.blank_lines_before(e.first);
            let sep = self.line_sep(n);
            lines.extend([sep, c, d]);
        }
        let lines = self.d.cat(lines);
        if !one_line {
            return Ok(lines);
        }
        let flat = self.d.cat(flat);
        let flat = self.d.flat(flat);
        Ok(self.d.fits_or(flat, lines))
    }

    fn instance(&mut self) -> Parsed<DocId> {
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

    fn expr(&mut self) -> Parsed<Expr> {
        let c = self.binary(1)?;
        if self.at("?") {
            let q = self.bump();
            let a = self.expr()?;
            let colon = self.expect(":")?;
            let b = self.expr()?;
            return Ok(Expr::Ternary(Box::new(c), q, Box::new(a), colon, Box::new(b)));
        }
        Ok(c)
    }

    fn binary(&mut self, min: u8) -> Parsed<Expr> {
        let mut lhs = self.unary()?;
        while let Some(p) = bin_prec(self.cur(), self.in_property > 0) {
            if p < min {
                break;
            }
            let op = if p == DELAY_PREC { self.cycle_delay()? } else { self.op() };
            let rhs = if self.t[self.pos - 1].is("dist") {
                let c = self.first_printed_char(self.pos);
                Expr::Primary(self.dist_list()?, c)
            } else if self.t[self.pos - 1].is("inside") {
                self.unary()?
            } else {
                self.binary(p + 1)?
            };
            lhs = Expr::Binary(Box::new(lhs), op, p, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Parsed<Expr> {
        if self.cur().kind == Kind::Op && UNARY.contains(&self.cur().text.as_str()) {
            let op = self.op();
            let e = self.unary()?;
            return Ok(Expr::Unary(op, Box::new(e)));
        }
        // Prefixes of sequences and properties, each followed by a space
        // (so `last` is one): a delay, `##1 b`; and inside a property, a
        // clock, `@(posedge clk) a`, and the word operators, `not p`,
        // `nexttime [2] p`, `s_eventually [1:$] p`.
        let first = self.first_printed_char(self.pos);
        let prefix = if self.at("##") {
            Some(self.cycle_delay()?.doc)
        } else if self.in_property > 0 && self.at("@") {
            Some(self.timing()?)
        } else if self.in_property > 0 && self.at_any(PROPERTY_UNARY) {
            let mut v = vec![self.bump()];
            if self.at("[") {
                v.push(self.sp());
                v.push(self.select()?);
            }
            Some(self.d.cat(v))
        } else {
            None
        };
        if let Some(p) = prefix {
            let s = self.sp();
            let doc = self.d.cat(vec![p, s]);
            let e = self.unary()?;
            return Ok(Expr::Unary(Op { doc, first, last: ' ' }, Box::new(e)));
        }
        let c = self.first_printed_char(self.pos);
        let p = self.postfix()?;
        Ok(Expr::Primary(p, c))
    }

    fn postfix(&mut self) -> Parsed<DocId> {
        let mut v = vec![self.primary()?];
        // The name of the method or function called last, which decides
        // what may follow `with`.
        let last = &self.t[self.pos - 1];
        let mut called = if last.kind == Kind::Ident { last.text.clone() } else { String::new() };
        loop {
            // `randomize() with { ... }`, which may name the variables it
            // constrains: `with (a, b) { ... }`.
            if called == "randomize" && self.at("with") {
                v.push(self.sp());
                v.push(self.bump());
                v.push(self.sp());
                if self.at("(") {
                    v.push(self.call_args()?);
                    v.push(self.sp());
                }
                if !self.at("{") {
                    return Err(());
                }
                v.push(self.block(Scope::Constraint)?);
                break;
            }
            // An array method's `with` clause, `q.sum() with (item.len)`,
            // or the one of a selection of bins, `binsof(a) with (a > 2)`.
            if (!called.is_empty() || self.t[self.pos - 1].is(")")) && self.at("with") && self.nth(1).is("(") {
                v.push(self.sp());
                v.push(self.bump());
                v.push(self.sp());
                v.push(self.paren_expr()?);
                break;
            }
            // A repetition: `[*3]`, `[*1:$]`, `[*]`, `[+]`, `[->2]`, `[=1]`.
            if self.at("[") && self.nth(1).kind == Kind::Op && matches!(self.nth(1).text.as_str(), "*" | "+" | "->" | "=") {
                let mut r = vec![self.bump(), self.bump()];
                if !self.at("]") {
                    r.push(self.range_in_brackets()?);
                }
                r.push(self.expect("]")?);
                v.push(self.d.cat(r));
            } else if self.at("[") {
                v.push(self.select()?);
            } else if self.at(".") && (matches!(self.nth(1).kind, Kind::Ident | Kind::Macro) || self.nth(1).is("new")) {
                // A member or method, or a macro that names one: `blk.`gfn`.
                v.push(self.bump());
                v.push(self.bump());
                called = self.t[self.pos - 1].text.clone();
                continue;
            } else if self.at("(") && (self.t[self.pos - 1].kind == Kind::Ident || self.t[self.pos - 1].is("new")) {
                v.push(self.call_args()?);
                continue;
            } else if (self.at("++") || self.at("--")) && !self.nth(1).is("(") && self.nth(1).kind != Kind::Ident {
                v.push(self.bump());
            } else {
                break;
            }
            called.clear();
        }
        Ok(self.d.cat(v))
    }

    /// `##` and its delay, `##1`, `##N`, `##[1:3]`, `##[*]` or `##(n)`,
    /// as an operator.
    fn cycle_delay(&mut self) -> Parsed<Op> {
        let mut v = vec![self.bump()];
        if self.at("[") {
            let open = self.bump();
            let inner = if (self.at("*") || self.at("+")) && self.nth(1).is("]") {
                self.bump()
            } else {
                self.range_in_brackets()?
            };
            let close = self.expect("]")?;
            v.push(self.d.cat(vec![open, inner, close]));
        } else if self.at("(") {
            v.push(self.paren_expr()?);
        } else {
            v.push(self.primary()?);
        }
        let last = self.t[self.pos - 1].text.chars().last().unwrap_or(' ');
        Ok(Op { doc: self.d.cat(v), first: '#', last })
    }

    /// A parenthesized sequence, which may end in match items that assign
    /// local variables: `(valid, v = data, n++)`.
    fn paren_sequence(&mut self) -> Parsed<DocId> {
        let open = self.bump();
        let e = self.expr()?;
        let mut v = vec![open, self.edoc(e)];
        while self.at(",") {
            v.push(self.bump());
            v.push(self.sp());
            let lhs = self.expr()?;
            v.push(self.edoc(lhs));
            if self.at_any(ASSIGN_OPS) {
                v.push(self.sp());
                v.push(self.bump());
                v.push(self.sp());
                let rhs = self.expr()?;
                v.push(self.edoc(rhs));
            }
        }
        v.push(self.expect(")")?);
        Ok(self.d.cat(v))
    }

    /// `a` or `a:b` inside brackets that the caller handles, where `b` may
    /// be `$`.
    fn range_in_brackets(&mut self) -> Parsed<DocId> {
        let e = self.expr()?;
        let mut v = vec![self.edoc(e)];
        if self.at(":") {
            v.push(self.bump());
            let e = self.expr()?;
            v.push(self.edoc(e));
        }
        Ok(self.d.cat(v))
    }

    fn select(&mut self) -> Parsed<DocId> {
        if !self.cfg.spaces_in_index_arithmetic {
            self.in_index += 1;
        }
        let r = self.select_inner();
        if !self.cfg.spaces_in_index_arithmetic {
            self.in_index -= 1;
        }
        r
    }

    fn select_inner(&mut self) -> Parsed<DocId> {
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
    fn call_args(&mut self) -> Parsed<DocId> {
        let (open, items) = self.conn_items(")")?;
        self.list(open, items, ")", ListStyle::Auto, true)
    }

    fn primary(&mut self) -> Parsed<DocId> {
        let t = self.cur();
        match t.kind {
            Kind::Number if self.nth(1).is("'") && self.nth(2).is("(") => {
                let n = self.bump();
                let q = self.bump();
                let e = self.paren_expr()?;
                Ok(self.d.cat(vec![n, q, e]))
            }
            // A based number whose digits come from a macro: `32'h`ADDR`.
            Kind::Number if t.text.ends_with(|c: char| c.is_ascii_alphabetic())
                && self.nth(1).kind == Kind::Macro
                && self.nth(1).start == t.end =>
            {
                let n = self.bump();
                let m = self.bump();
                Ok(self.d.cat(vec![n, m]))
            }
            Kind::Number | Kind::Str => Ok(self.bump()),
            Kind::SysIdent | Kind::Macro => {
                let mut n = self.bump();
                // `$unit::x` names x in the compilation-unit scope.
                if self.t[self.pos - 1].text == "$unit" {
                    let mut v = vec![n];
                    while self.at("::") {
                        v.push(self.bump());
                        v.push(self.ident()?);
                    }
                    n = self.d.cat(v);
                }
                if self.at("(") {
                    let a = if t.kind == Kind::Macro { self.macro_args()? } else { self.call_args()? };
                    return Ok(self.d.cat(vec![n, a]));
                }
                // A macro as the size of a number or a cast: `W'd3`, `W'(x)`.
                if t.kind == Kind::Macro && self.cur().start == t.end {
                    if self.cur().kind == Kind::Number && self.cur().text.starts_with('\'') {
                        let num = self.bump();
                        return Ok(self.d.cat(vec![n, num]));
                    }
                    if self.at("'") && self.nth(1).is("(") {
                        let q = self.bump();
                        let e = self.paren_expr()?;
                        return Ok(self.d.cat(vec![n, q, e]));
                    }
                }
                Ok(n)
            }
            Kind::Ident => {
                let mut v = vec![self.bump()];
                // `pkg::cls#(W)::create`: a scope, possibly through a
                // parameterized class.
                loop {
                    if self.at("::") {
                        v.push(self.bump());
                        v.push(self.ident()?);
                    } else if self.at("#") && self.nth(1).is("(") {
                        v.push(self.param_values()?);
                    } else {
                        break;
                    }
                }
                if self.at("'") && self.nth(1).is("(") {
                    v.push(self.bump());
                    v.push(self.paren_expr()?);
                }
                Ok(self.d.cat(v))
            }
            Kind::Keyword => match t.text.as_str() {
                "null" | "this" | "super" | "default" => Ok(self.bump()),
                // `local::x` names a member of the object being randomized
                // from an inline constraint, rather than of the constraint's.
                "local" if self.nth(1).is("::") => {
                    let l = self.bump();
                    let c = self.bump();
                    let n = self.ident()?;
                    Ok(self.d.cat(vec![l, c, n]))
                }
                // `binsof(cp) intersect {1, [4:7]}` selects bins of a cross.
                "binsof" => {
                    let mut v = vec![self.bump(), self.paren_expr()?];
                    if self.at("intersect") {
                        v.push(self.sp());
                        v.push(self.bump());
                        v.push(self.sp());
                        v.push(self.concat()?);
                    }
                    Ok(self.d.cat(v))
                }
                // `strong(s)`, `weak(s)`, `first_match(s, v = 1)`.
                "strong" | "weak" | "first_match" if self.in_property > 0 && self.nth(1).is("(") => {
                    let k = self.bump();
                    let a = self.call_args()?;
                    Ok(self.d.cat(vec![k, a]))
                }
                "new" => {
                    let n = self.bump();
                    if self.at("[") {
                        let s = self.select()?;
                        return Ok(self.d.cat(vec![n, s]));
                    }
                    // A shallow copy of an object: `new src`.
                    if self.cur().kind == Kind::Ident || self.at("this") {
                        let s = self.sp();
                        let src = self.postfix()?;
                        return Ok(self.d.cat(vec![n, s, src]));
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
                    let p = if self.in_property > 0 { self.paren_sequence()? } else { self.paren_expr()? };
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

    /// The rest of a streaming concatenation after its `{` (in `open`):
    /// `{<<8{a, b}}`, `{>>{x}}`, `{<<byte{p with [0 +: n]}}`.
    fn streaming(&mut self, open: DocId) -> Parsed<DocId> {
        let mut v = vec![open, self.bump()];
        if !self.at("{") {
            // The slice size: a number, a constant, or a type.
            if self.cur().kind == Kind::Keyword {
                v.push(self.bump());
            } else {
                let e = self.expr()?;
                v.push(self.edoc(e));
            }
        }
        let inner_open = self.expect("{")?;
        let mut items = Vec::new();
        while !self.at("}") && !self.at_eof() {
            let first = self.begin_item();
            let e = self.expr()?;
            let mut cell = vec![self.edoc(e)];
            if self.at("with") {
                cell.push(self.sp());
                cell.push(self.bump());
                cell.push(self.sp());
                cell.push(self.select()?);
            }
            let mut cells = vec![Some(self.d.cat(cell))];
            self.list_comma(&mut cells, "}")?;
            items.push(ListItem { first, cells, tight: false });
        }
        v.push(self.list(inner_open, items, "}", ListStyle::Auto, true)?);
        v.push(self.expect("}")?);
        Ok(self.d.cat(v))
    }

    /// `{a, b}` or `{n{a, b}}`.
    fn concat(&mut self) -> Parsed<DocId> {
        let open = self.bump();
        if self.at("<<") || self.at(">>") {
            return self.streaming(open);
        }
        if self.at("}") {
            let c = self.bump();
            return Ok(self.d.cat(vec![open, c]));
        }
        let first = self.begin_item();
        let e = self.expr()?;
        let e = self.edoc(e);
        if self.at("{") {
            let lead = self.lead_doc(first);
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
    fn pattern(&mut self) -> Parsed<DocId> {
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

/// Keywords that open a block closed by an `end...` keyword.
pub(crate) fn opens_block(toks: &[Token], i: usize) -> bool {
    let tok = &toks[i];
    if tok.kind != Kind::Keyword || !OPENERS.contains(&tok.text.as_str()) {
        return false;
    }
    let prev = if i > 0 { toks[i - 1].text.as_str() } else { "" };
    match tok.text.as_str() {
        "fork" => !matches!(prev, "wait" | "disable"),
        "function" | "task" => {
            // Prototypes have no body: a method with `extern` or `pure`
            // among its qualifiers (`extern static`, `pure virtual`), and
            // DPI `import "DPI-C" [context|pure] [c_name =] function ...`
            // and `export "DPI-C" function name;`.
            let back = |k: usize| if i >= k { toks[i - k].text.as_str() } else { "" };
            let qualified_proto =
                (1..=i).map(back).take_while(|w| METHOD_QUALIFIERS.contains(w)).any(|w| w == "extern" || w == "pure");
            // Walk back from `function` over `c_name =`, then over
            // `context` or `pure`, to the "DPI-C" string.
            let mut k = 1;
            if back(k) == "=" {
                k += 2;
            }
            if matches!(back(k), "context" | "pure") {
                k += 1;
            }
            let dpi = i >= k && toks[i - k].kind == Kind::Str && matches!(back(k + 1), "import" | "export");
            // A covergroup's `with function sample(...)` declares the
            // arguments of its sample method.
            let sample = prev == "with";
            !(qualified_proto || dpi || sample)
        }
        // `typedef class c;` and `typedef interface class c;` declare a
        // class ahead of its body. `virtual class` has a body.
        "class" => !(prev == "typedef" || (prev == "interface" && i >= 2 && toks[i - 2].is("typedef"))),
        // `virtual interface` is a type, and so is `interface` in a port
        // list, as in `module m (interface bus)`. In `interface class`,
        // `class` opens the block.
        "interface" => !(matches!(prev, "typedef" | "virtual" | "(" | ",") || toks[i + 1].is("class")),
        // `default clocking cb;` names a clocking block declared elsewhere.
        "clocking" => !(toks[i + 1].kind == Kind::Ident && toks[i + 2].is(";")),
        "property" | "sequence" => !matches!(prev, "assert" | "assume" | "cover" | "restrict" | "expect"),
        _ => true,
    }
}

pub(crate) fn closes_block(toks: &[Token], i: usize) -> bool {
    toks[i].kind == Kind::Keyword && closes(&toks[i].text)
}
