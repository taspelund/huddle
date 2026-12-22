//! The Doc language and its resolver, after "A Pretty Expressive Printer"
//! (Porncharoenwase, Pombrio, Torlak, 2023).
//!
//! A Doc is a DAG that describes a set of layouts. The language front ends
//! say which layouts exist; the resolver picks the cheapest one by keeping,
//! for every node and start position, only the Pareto frontier of layouts
//! over (cost, column where the last line ends).

use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;

pub type DocId = u32;

/// Marks where a trailing comment starts, so a pass after layout can align
/// trailing comments into one column. It has no width.
pub const SENTINEL: char = '\u{1}';

/// Badness added for each line that overflows, on top of the overflow.
const OVERFLOW_LINE_PENALTY: u32 = 20;
/// Bound on the frontier size, so pathological input stays fast. Past it,
/// the cheapest layouts so far are kept and the rest are dropped, even
/// though a dropped layout ends further left and might have led to a
/// cheaper result; the paper's printer keeps them all. No frontier in the
/// test corpora has more than 7 layouts.
const MAX_FRONTIER: usize = 64;

pub enum Node {
    /// Text without line breaks.
    Text(Box<str>),
    /// Multi-line text, such as a block comment or code copied as written.
    /// The first line starts at the current column; each later line keeps
    /// its column relative to the first line (the i32 offset).
    Raw(Vec<(i32, Box<str>)>),
    /// Multi-line text whose later lines are printed exactly as given, such
    /// as a string literal continued with `\`.
    Verbatim(Vec<Box<str>>),
    /// A line break, unless the line is still empty. `forced` breaks are
    /// allowed inside `Flat`, where they end line comments, but a layout
    /// with one loses to any layout without one.
    Break { forced: bool },
    /// A line break followed by this many empty lines (at least one).
    Blank(u32),
    /// The end of a line comment: the next text must start a new line, but
    /// the line break is only taken (and paid for) if text follows.
    EndLine,
    /// The docs one after another, each with the start of the docs after
    /// it (see `Ctx::reserve`).
    Concat(Vec<DocId>, Box<[Head]>),
    /// A choice between two layouts.
    Alt(DocId, DocId),
    /// A space before the next text, unless that text starts with a space
    /// or a new line comes first. Its width counts as zero.
    SpaceBeforeNext,
    /// Indents the lines that start inside it.
    Nest(u32, DocId),
    /// Indents the lines that start inside it to the column where it
    /// starts.
    Align(DocId),
    /// Sets the indent of `Hung` docs inside it: this much past the line
    /// it starts on, or past the enclosing `Nest` or `Align` if that is
    /// deeper. Nested hangs so indent only once per line taken.
    Hang(u32, DocId),
    /// Indents the lines that start inside it to the enclosing `Hang`.
    Hung(DocId),
    /// No optional line breaks inside.
    Flat(DocId),
    /// Adds a cost (in half lines) to every layout.
    Cost(i32, DocId),
    /// Adds a cost (in half lines) to the layouts that span several lines.
    KeepTogether(i32, DocId),
    /// Overflow inside does not count, as for a long trailing comment.
    IgnoreOverflow(DocId),
    /// The layouts of the first doc that fit, with the text that must
    /// follow them on their line; if none does, the layouts of the
    /// second. Only the first is tried until it overflows somewhere (see
    /// `Resolver::best`), so the second costs nothing where it is not
    /// needed.
    FitsOr(DocId, DocId),
    /// Only the cheapest layout of the doc, resolved on its own. For docs
    /// followed by a line break, which makes the cheapest layout the best
    /// whatever ends it; resolving them apart lets the resolver free their
    /// memo as soon as they are done.
    Separate(DocId),
}

#[derive(Default)]
pub struct Doc {
    nodes: Vec<Node>,
    widths: Vec<u32>,
    heads: Vec<Head>,
    /// Whether the doc holds a `FitsOr`, other than in a `Separate` doc.
    fallbacks: Vec<bool>,
}

/// The text a doc starts with, up to where it may first break its line.
#[derive(Clone, Copy)]
pub struct Head {
    /// The width of that text, at least.
    width: u32,
    /// Whether the doc may break its line; if not, `width` is all of it.
    breaks: bool,
}

impl Head {
    /// This head followed by `next`.
    fn then(self, next: Head) -> Head {
        if self.breaks { self } else { Head { width: self.width + next.width, breaks: next.breaks } }
    }
}

fn text_width(s: &str) -> u32 {
    s.chars().filter(|&c| c != SENTINEL).count() as u32
}

impl Doc {
    fn push(&mut self, n: Node) -> DocId {
        let w = match &n {
            Node::Text(s) => text_width(s),
            _ => 0,
        };
        let head = self.head_of(&n, w);
        let f = |d: &DocId| self.fallbacks[*d as usize];
        let fallbacks = match &n {
            Node::FitsOr(..) => true,
            Node::Separate(_) => false,
            Node::Concat(v, _) => v.iter().any(f),
            Node::Alt(a, b) => f(a) || f(b),
            Node::Nest(_, d)
            | Node::Hang(_, d)
            | Node::Hung(d)
            | Node::Align(d)
            | Node::Flat(d)
            | Node::Cost(_, d)
            | Node::KeepTogether(_, d)
            | Node::IgnoreOverflow(d) => f(d),
            _ => false,
        };
        self.nodes.push(n);
        self.widths.push(w);
        self.heads.push(head);
        self.fallbacks.push(fallbacks);
        (self.nodes.len() - 1) as DocId
    }

    fn head_of(&self, n: &Node, width: u32) -> Head {
        let h = |d: &DocId| self.heads[*d as usize];
        let breaking = Head { width: 0, breaks: true };
        match n {
            Node::Text(_) => Head { width, breaks: false },
            Node::Raw(lines) => Head { width: text_width(&lines[0].1), breaks: true },
            Node::Verbatim(lines) => Head { width: text_width(&lines[0]), breaks: true },
            Node::Break { .. } | Node::Blank(_) | Node::EndLine => breaking,
            // A trailing comment's overflow does not count.
            Node::IgnoreOverflow(_) => breaking,
            Node::SpaceBeforeNext => Head { width: 0, breaks: false },
            Node::Concat(v, _) => v.iter().fold(Head { width: 0, breaks: false }, |acc, c| acc.then(h(c))),
            // Either side may be taken, so only the narrower start is
            // certain, and the line may break after it.
            Node::Alt(a, b) | Node::FitsOr(a, b) => Head { width: h(a).width.min(h(b).width), breaks: true },
            Node::Nest(_, d)
            | Node::Hang(_, d)
            | Node::Hung(d)
            | Node::Align(d)
            | Node::Flat(d)
            | Node::Cost(_, d)
            | Node::KeepTogether(_, d)
            | Node::Separate(d) => h(d),
        }
    }

    pub fn text(&mut self, s: impl Into<Box<str>>) -> DocId {
        self.push(Node::Text(s.into()))
    }
    pub fn nil(&mut self) -> DocId {
        self.push(Node::Concat(Vec::new(), Box::new([])))
    }
    pub fn spaces(&mut self, n: usize) -> DocId {
        if n == 0 { self.nil() } else { self.text(" ".repeat(n)) }
    }
    pub fn raw(&mut self, lines: Vec<(i32, Box<str>)>) -> DocId {
        if lines.len() == 1 {
            let (_, s) = lines.into_iter().next().unwrap();
            return self.text(s);
        }
        self.push(Node::Raw(lines))
    }
    pub fn verbatim(&mut self, s: &str) -> DocId {
        self.push(Node::Verbatim(s.split('\n').map(Into::into).collect()))
    }
    pub fn brk(&mut self) -> DocId {
        self.push(Node::Break { forced: false })
    }
    pub fn hard(&mut self) -> DocId {
        self.push(Node::Break { forced: true })
    }
    pub fn end_line(&mut self) -> DocId {
        self.push(Node::EndLine)
    }
    pub fn blank(&mut self, lines: u32) -> DocId {
        self.push(Node::Blank(lines))
    }
    pub fn cat(&mut self, v: Vec<DocId>) -> DocId {
        if v.len() == 1 {
            return v[0];
        }
        let mut after = Head { width: 0, breaks: false };
        let mut follows = vec![after; v.len()];
        for (k, &c) in v.iter().enumerate().rev() {
            follows[k] = after;
            after = self.heads[c as usize].then(after);
        }
        self.push(Node::Concat(v, follows.into()))
    }
    pub fn alt(&mut self, a: DocId, b: DocId) -> DocId {
        self.push(Node::Alt(a, b))
    }
    pub fn nest(&mut self, n: u32, d: DocId) -> DocId {
        self.push(Node::Nest(n, d))
    }
    pub fn space_before_next(&mut self) -> DocId {
        self.push(Node::SpaceBeforeNext)
    }
    pub fn hang(&mut self, n: u32, d: DocId) -> DocId {
        self.push(Node::Hang(n, d))
    }
    pub fn hung(&mut self, d: DocId) -> DocId {
        self.push(Node::Hung(d))
    }
    pub fn align(&mut self, d: DocId) -> DocId {
        self.push(Node::Align(d))
    }
    pub fn flat(&mut self, d: DocId) -> DocId {
        self.push(Node::Flat(d))
    }
    pub fn cost(&mut self, c: i32, d: DocId) -> DocId {
        self.push(Node::Cost(c, d))
    }
    pub fn keep_together(&mut self, c: i32, d: DocId) -> DocId {
        self.push(Node::KeepTogether(c, d))
    }
    pub fn fits_or(&mut self, a: DocId, b: DocId) -> DocId {
        self.push(Node::FitsOr(a, b))
    }
    pub fn ignore_overflow(&mut self, d: DocId) -> DocId {
        self.push(Node::IgnoreOverflow(d))
    }
    pub fn separate(&mut self, d: DocId) -> DocId {
        self.push(Node::Separate(d))
    }

    /// The width of the narrowest single-line layout, or None if there is
    /// none. Used to align columns before resolving.
    pub fn flat_width(&self, id: DocId) -> Option<u32> {
        match &self.nodes[id as usize] {
            Node::Text(_) => Some(self.widths[id as usize]),
            Node::Raw(_) | Node::Verbatim(_) | Node::Break { forced: true } | Node::Blank(_) => None,
            // An optional break in a flat layout is either impossible or
            // empty (at the start of a line, which cells never are).
            Node::Break { forced: false } => None,
            // After a line comment, the next text starts a new line, so a
            // doc with one is never a single-line cell that the next cell
            // can follow. The comment text before it would otherwise count
            // toward the column width.
            Node::EndLine => None,
            Node::SpaceBeforeNext => Some(0),
            Node::Concat(v, _) => v.iter().map(|&c| self.flat_width(c)).sum(),
            Node::Alt(a, b) | Node::FitsOr(a, b) => {
                match (self.flat_width(*a), self.flat_width(*b)) {
                    (Some(x), Some(y)) => Some(x.min(y)),
                    (x, y) => x.or(y),
                }
            }
            Node::Nest(_, d)
            | Node::Hang(_, d)
            | Node::Hung(d)
            | Node::Align(d)
            | Node::Flat(d)
            | Node::Cost(_, d)
            | Node::KeepTogether(_, d)
            | Node::IgnoreOverflow(d)
            | Node::Separate(d) => self.flat_width(*d),
        }
    }
}

// ---------------------------------------------------------------------------
// Resolver

/// Where the current line stands.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum LineState {
    /// Text was printed on this line.
    Mid,
    /// Nothing was printed on this line yet.
    Bol,
    /// A line comment ended; the next text needs a new line.
    Due,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Ctx {
    col: u32,
    indent: u32,
    /// The indent of the current line, or the column of the innermost
    /// `Align` that starts on it. `Hang` indents relative to it.
    line: u32,
    /// The indent set by the innermost `Nest` or `Align`, ignoring `Hung`.
    base: u32,
    /// The indent set by the innermost `Hang`.
    hang: u32,
    /// The width of the text that follows the doc on its line, before
    /// the line may break. Only `FitsOr` uses it.
    reserve: u32,
    flat: bool,
    st: LineState,
    ignore: bool,
}

/// What a chosen layout prints. Cheap to copy: concatenations live in the
/// arena of the top-level item (see `Item::cats`) and only rendered text
/// is shared, so that building a layout allocates almost nothing.
#[derive(Clone)]
enum Print {
    Nil,
    Text(DocId),
    Raw(DocId, u32),
    Verbatim(DocId),
    Nl(u32),
    Indent(u32),
    SpaceBeforeNext,
    Rendered(Rc<Rendered>),
    /// An index into `Item::cats`.
    Cat(u32),
}

/// The output of a `Node::Separate`, rendered when it was resolved, with
/// the renderer's state at its end.
struct Rendered {
    text: String,
    pending: Option<u32>,
    space_before_next: bool,
}

/// One way to lay out a doc, and what it costs.
#[derive(Clone)]
struct Layout {
    /// Line breaks taken inside `Flat` nodes, which only line comments and
    /// multi-line text force. Compared first, so that any layout without
    /// one wins, however much it overflows.
    forced: u32,
    /// How far text runs past the page width, plus a penalty for each line
    /// that does. Compared before `cost`.
    overflow: u32,
    /// The part of `overflow` in `Separate` docs, which were resolved on
    /// their own and lay out the same however the rest is resolved.
    settled: u32,
    /// Line cost in half lines: 2 per line plus penalties.
    cost: i32,
    lines: u32,
    col: u32,
    /// `Ctx::line` at the end.
    line: u32,
    st: LineState,
    print: Print,
}

impl Layout {
    fn key(&self) -> (u32, u32, i32) {
        (self.forced, self.overflow, self.cost)
    }

    /// This layout followed by `next`.
    fn then(self, next: Layout, item: &Item) -> Layout {
        Layout {
            forced: self.forced + next.forced,
            overflow: self.overflow + next.overflow,
            settled: self.settled + next.settled,
            cost: self.cost + next.cost,
            lines: self.lines + next.lines,
            col: next.col,
            line: next.line,
            st: next.st,
            print: item.cat(self.print, next.print),
        }
    }
}

/// The layouts of a doc in one context that no other layout beats. Most
/// docs have exactly one, which is kept inline; more are shared, because
/// the memo and the docs around a doc hold the same set.
#[derive(Clone)]
enum Frontier {
    Empty,
    One(Layout),
    Many(Rc<Vec<Layout>>),
}

impl std::ops::Deref for Frontier {
    type Target = [Layout];
    fn deref(&self) -> &[Layout] {
        match self {
            Frontier::Empty => &[],
            Frontier::One(l) => std::slice::from_ref(l),
            Frontier::Many(v) => v,
        }
    }
}

impl FromIterator<Layout> for Frontier {
    fn from_iter<I: IntoIterator<Item = Layout>>(it: I) -> Frontier {
        it.into_iter().collect::<Vec<_>>().into()
    }
}

impl From<Vec<Layout>> for Frontier {
    fn from(mut v: Vec<Layout>) -> Frontier {
        match v.len() {
            0 => Frontier::Empty,
            1 => Frontier::One(v.pop().unwrap()),
            _ => Frontier::Many(Rc::new(v)),
        }
    }
}

pub struct Resolver<'a> {
    doc: &'a Doc,
    width: u32,
    memo: FxHashMap<(DocId, Ctx), Frontier>,
    /// Whether `FitsOr` may take its second doc.
    fallbacks: bool,
    item: &'a Item,
    /// Empty vectors for the frontiers of concatenations, so that they
    /// are not allocated again for every one.
    spare: Vec<Vec<Layout>>,
}

/// What every resolver of one top-level item shares.
#[derive(Default)]
struct Item {
    /// The layouts of `Separate` docs. They do not depend on `fallbacks`,
    /// so a doc tried again with fallbacks reuses those of the docs inside
    /// it instead of resolving them again, at each level of nesting. A
    /// `Separate` doc also recurs in the choices around it, which this
    /// saves resolving again too.
    separate: RefCell<FxHashMap<(DocId, Ctx), Frontier>>,
    /// The concatenations of the print trees of the item's layouts. Used
    /// as a stack: once a `Separate` doc is rendered, the concatenations
    /// made while resolving it are dropped together.
    cats: RefCell<Vec<(Print, Print)>>,
}

impl Item {
    /// `a` followed by `b`.
    fn cat(&self, a: Print, b: Print) -> Print {
        match (a, b) {
            (Print::Nil, b) => b,
            (a, Print::Nil) => a,
            (a, b) => {
                let mut cats = self.cats.borrow_mut();
                cats.push((a, b));
                Print::Cat(cats.len() as u32 - 1)
            }
        }
    }
}

fn prune(mut v: Vec<Layout>) -> Vec<Layout> {
    prune_in_place(&mut v);
    v
}

/// Keeps, for each line state, only the layouts that cost less than every
/// layout ending further left.
fn prune_in_place(v: &mut Vec<Layout>) {
    if v.len() <= 1 {
        return;
    }
    v.sort_by(|a, b| {
        (a.st, a.col, a.key()).cmp(&(b.st, b.col, b.key()))
    });
    let mut best: Option<(LineState, (u32, u32, i32))> = None;
    v.retain(|l| {
        let keep = match best {
            Some((st, k)) if st == l.st => l.key() < k,
            _ => true,
        };
        if keep {
            best = Some((l.st, l.key()));
        }
        keep
    });
    if v.len() > MAX_FRONTIER {
        v.sort_by_key(|l| l.key());
        v.truncate(MAX_FRONTIER);
    }
}

impl<'a> Resolver<'a> {
    fn new(doc: &'a Doc, width: u32, item: &'a Item, fallbacks: bool) -> Self {
        Resolver { doc, width, memo: FxHashMap::default(), fallbacks, item, spare: Vec::new() }
    }

    /// The best layout of `d`. It is first resolved without the
    /// fallbacks of `FitsOr`, and again with them only if that overflows:
    /// most docs fit without them, and trying them everywhere would make
    /// the resolver evaluate them in every layout it considers.
    fn best(doc: &'a Doc, width: u32, item: &'a Item, d: DocId, ctx: Ctx) -> Option<Layout> {
        let mut res = Resolver::new(doc, width, item, false);
        let best = res.eval(d, ctx).iter().min_by_key(|l| (l.key(), l.col)).cloned();
        // Overflow in a `Separate` doc is already as small as it gets.
        if !doc.fallbacks[d as usize] || best.as_ref().is_some_and(|l| l.overflow == l.settled) {
            return best;
        }
        let mut res = Resolver::new(doc, width, item, true);
        res.eval(d, ctx).iter().min_by_key(|l| (l.key(), l.col)).cloned()
    }

    fn overflow(&self, ctx: Ctx, start: u32, end: u32) -> u32 {
        if ctx.ignore || end <= self.width {
            return 0;
        }
        let over = end - start.max(self.width);
        over + if start <= self.width { OVERFLOW_LINE_PENALTY } else { 0 }
    }

    /// The line break owed after a line comment, taken before text.
    fn due_newline(&self, ctx: Ctx) -> (Option<Layout>, Ctx) {
        if ctx.st != LineState::Due {
            return (None, ctx);
        }
        let forced = if ctx.flat { 1 } else { 0 };
        let l = Layout { forced, overflow: 0, settled: 0, cost: 2, lines: 1, col: ctx.indent, line: ctx.indent, st: LineState::Bol, print: Print::Nl(ctx.indent) };
        (Some(l), Ctx { col: ctx.indent, line: ctx.indent, st: LineState::Bol, ..ctx })
    }

    /// The one layout of the text node `id`, whose text is `t`.
    fn text(&self, id: DocId, t: &str, ctx: Ctx) -> Layout {
        if ctx.st != LineState::Mid && t == " " {
            // A separating space at the start of a line (or after a line
            // comment) is not printed. Wider runs of spaces are alignment
            // padding and stay.
            return Layout { forced: 0, overflow: 0, settled: 0, cost: 0, lines: 0, col: ctx.col, line: ctx.line, st: ctx.st, print: Print::Nil };
        }
        let w = self.doc.widths[id as usize];
        let (pre, ctx) = self.due_newline(ctx);
        let end = ctx.col + w;
        let l = Layout {
            forced: 0,
            overflow: self.overflow(ctx, ctx.col, end),
            settled: 0,
            cost: 0,
            lines: 0,
            col: end,
            line: ctx.line,
            st: if w == 0 { ctx.st } else { LineState::Mid },
            print: Print::Text(id),
        };
        match pre {
            Some(p) => p.then(l, self.item),
            None => l,
        }
    }

    fn eval(&mut self, id: DocId, ctx: Ctx) -> Frontier {
        let node = &self.doc.nodes[id as usize];
        // Only choices are cached. A doc is shared only between the two
        // sides of a choice, so caching choices is enough to evaluate each
        // shared doc once per context; caching every node as well kept the
        // frontiers of the whole file alive and roughly doubled peak memory.
        let cacheable = matches!(node, Node::Alt(..) | Node::FitsOr(..));
        if cacheable
            && let Some(f) = self.memo.get(&(id, ctx)) {
                return f.clone();
            }
        let doc = self.doc;
        // Wrappers that only change the context return the frontier of
        // the doc inside as it is. They are not cached, so they return
        // before the memo.
        let res: Frontier = match &doc.nodes[id as usize] {
            Node::Text(t) => Frontier::One(self.text(id, t, ctx)),
            Node::Raw(lines) => {
                let (pre, ctx) = self.due_newline(ctx);
                let mut overflow = 0;
                let mut end = ctx.col;
                for (i, (rel, s)) in lines.iter().enumerate() {
                    let start = if i == 0 { ctx.col } else { (ctx.col as i32 + rel).max(0) as u32 };
                    end = start + text_width(s);
                    overflow += self.overflow(ctx, if i == 0 { start } else { 0 }, end);
                }
                let n = lines.len() as u32 - 1;
                let forced = if ctx.flat { n } else { 0 };
                let l = Layout { forced, overflow, settled: 0, cost: 2 * n as i32, lines: n, col: end, line: if n > 0 { (ctx.col as i32 + lines[n as usize].0).max(0) as u32 } else { ctx.line }, st: LineState::Mid, print: Print::Raw(id, ctx.col) };
                Frontier::One(match pre {
                    Some(p) => p.then(l, self.item),
                    None => l,
                })
            }
            Node::Verbatim(lines) => {
                let (pre, ctx) = self.due_newline(ctx);
                let mut overflow = 0;
                let mut end = ctx.col;
                for (i, l) in lines.iter().enumerate() {
                    let start = if i == 0 { ctx.col } else { 0 };
                    end = start + text_width(l);
                    overflow += self.overflow(ctx, start, end);
                }
                let n = lines.len() as u32 - 1;
                let forced = if ctx.flat { n } else { 0 };
                let l = Layout { forced, overflow, settled: 0, cost: 2 * n as i32, lines: n, col: end, line: if n > 0 { 0 } else { ctx.line }, st: LineState::Mid, print: Print::Verbatim(id) };
                Frontier::One(match pre {
                    Some(p) => p.then(l, self.item),
                    None => l,
                })
            }
            Node::EndLine => {
                let st = if ctx.st == LineState::Mid { LineState::Due } else { ctx.st };
                Frontier::One(Layout { forced: 0, overflow: 0, settled: 0, cost: 0, lines: 0, col: ctx.col, line: ctx.line, st, print: Print::Nil })
            }
            Node::SpaceBeforeNext => {
                Frontier::One(Layout { forced: 0, overflow: 0, settled: 0, cost: 0, lines: 0, col: ctx.col, line: ctx.line, st: ctx.st, print: Print::SpaceBeforeNext })
            }
            Node::Break { forced } => match ctx.st {
                LineState::Bol => Frontier::One(Layout {
                    forced: 0,
                    overflow: 0,
                    settled: 0,
                    cost: 0,
                    lines: 0,
                    col: ctx.indent,
                    line: ctx.indent,
                    st: LineState::Bol,
                    print: Print::Indent(ctx.indent),
                }),
                LineState::Mid if ctx.flat && !forced => Frontier::Empty,
                _ => {
                    Frontier::One(Layout { forced: if ctx.flat { 1 } else { 0 }, overflow: 0, settled: 0, cost: 2, lines: 1, col: ctx.indent, line: ctx.indent, st: LineState::Bol, print: Print::Nl(ctx.indent) })
                }
            },
            Node::Blank(blank) => {
                // At the start of a line, the line break is already taken.
                let lines = if ctx.st == LineState::Bol { *blank } else { *blank + 1 };
                let nl = Print::Nl(ctx.indent);
                let mut print = nl.clone();
                for _ in 1..lines {
                    print = self.item.cat(print, nl.clone());
                }
                let forced = if ctx.flat { lines } else { 0 };
                Frontier::One(Layout { forced, overflow: 0, settled: 0, cost: 2 * lines as i32, lines, col: ctx.indent, line: ctx.indent, st: LineState::Bol, print })
            }
            Node::Concat(children, follows) => {
                let mut cur = self.spare.pop().unwrap_or_default();
                cur.push(Layout {
                    forced: 0,
                    overflow: 0,
                    settled: 0,
                    cost: 0,
                    lines: 0,
                    col: ctx.col,
                    line: ctx.line,
                    st: ctx.st,
                    print: Print::Nil,
                });
                let mut next = self.spare.pop().unwrap_or_default();
                for (&c, after) in children.iter().zip(follows.iter()) {
                    // The start of the children after it, and if none of
                    // those may break, what follows this doc.
                    let reserve = after.then(Head { width: ctx.reserve, breaks: true }).width;
                    next.clear();
                    for l in &cur {
                        let cctx = Ctx { col: l.col, line: l.line, st: l.st, reserve, ..ctx };
                        // Text, most of every doc, has one layout, which
                        // needs no frontier of its own.
                        let text;
                        let f;
                        let ms: &[Layout] = match &doc.nodes[c as usize] {
                            Node::Text(t) => {
                                text = [self.text(c, t, cctx)];
                                &text
                            }
                            _ => {
                                f = self.eval(c, cctx);
                                &f
                            }
                        };
                        for m in ms {
                            next.push(Layout {
                                forced: l.forced + m.forced,
                                overflow: l.overflow + m.overflow,
                                settled: l.settled + m.settled,
                                cost: l.cost + m.cost,
                                lines: l.lines + m.lines,
                                col: m.col,
                                line: m.line,
                                st: m.st,
                                print: self.item.cat(l.print.clone(), m.print.clone()),
                            });
                        }
                    }
                    prune_in_place(&mut next);
                    std::mem::swap(&mut cur, &mut next);
                    if cur.is_empty() {
                        break;
                    }
                }
                next.clear();
                self.spare.push(next);
                // A frontier of more than one layout keeps its vector.
                match cur.len() {
                    0 | 1 => {
                        let f = cur.pop().map_or(Frontier::Empty, Frontier::One);
                        self.spare.push(cur);
                        f
                    }
                    _ => cur.into(),
                }
            }
            Node::Alt(a, b) => {
                let (a, b) = (*a, *b);
                let mut v: Vec<Layout> = self.eval(a, ctx).to_vec();
                v.extend(self.eval(b, ctx).iter().cloned());
                prune(v).into()
            }
            Node::Nest(n, d) => {
                let d = *d;
                return self.eval(d, Ctx { indent: ctx.indent + n, base: ctx.indent + n, ..ctx });
            }
            Node::Align(d) => {
                let d = *d;
                // After a line comment, the next text starts a new line at
                // the current indent, so that is where it aligns.
                let indent = if ctx.st == LineState::Due { ctx.indent } else { ctx.col };
                return self.eval(d, Ctx { indent, line: indent, base: indent, ..ctx });
            }
            Node::Hang(n, d) => {
                let d = *d;
                let line = if ctx.st == LineState::Due { ctx.indent } else { ctx.line };
                return self.eval(d, Ctx { hang: ctx.base.max(line) + n, ..ctx });
            }
            Node::Hung(d) => {
                let d = *d;
                return self.eval(d, Ctx { indent: ctx.hang, ..ctx });
            }
            Node::Flat(d) => {
                let d = *d;
                return self.eval(d, Ctx { flat: true, ..ctx });
            }
            Node::Cost(c, d) => {
                let (c, d) = (*c, *d);
                self.eval(d, ctx).iter().map(|l| Layout { cost: l.cost + c, ..l.clone() }).collect()
            }
            Node::KeepTogether(c, d) => {
                let (c, d) = (*c, *d);
                let v = self
                    .eval(d, ctx)
                    .iter()
                    .map(|l| Layout { cost: l.cost + if l.lines > 0 { c } else { 0 }, ..l.clone() })
                    .collect();
                prune(v).into()
            }
            Node::IgnoreOverflow(d) => {
                let d = *d;
                return self.eval(d, Ctx { ignore: true, ..ctx });
            }
            Node::FitsOr(a, b) => {
                let (a, b) = (*a, *b);
                let width = self.width;
                let fits = |l: &&Layout| l.overflow == 0 && (l.st != LineState::Mid || l.col + ctx.reserve <= width);
                let first = self.eval(a, ctx);
                if !self.fallbacks {
                    first
                } else {
                    let fit: Vec<Layout> = first.iter().filter(fits).cloned().collect();
                    if fit.is_empty() { self.eval(b, ctx) } else { fit.into() }
                }
            }
            Node::Separate(d) => {
                if let Some(f) = self.item.separate.borrow().get(&(id, ctx)) {
                    return f.clone();
                }
                let mark = self.item.cats.borrow().len();
                let best = Resolver::best(self.doc, self.width, self.item, *d, ctx);
                // Render the layout now, so that the module holds text
                // rather than the layout tree of every entry. At the start
                // of a line, the indent of the first text is still to be
                // written, and that indent is the current column.
                let f = best
                    .into_iter()
                    .map(|l| {
                        let pending = if ctx.st == LineState::Bol { Some(ctx.col) } else { None };
                        let mut out = Renderer { doc: self.doc, s: String::new(), pending, space_before_next: false };
                        out.render(&l.print, &self.item.cats.borrow());
                        let rendered = Rendered { text: out.s, pending: out.pending, space_before_next: out.space_before_next };
                        Layout { settled: l.overflow, print: Print::Rendered(Rc::new(rendered)), ..l }
                    })
                    .collect();
                // Nothing refers to the concatenations made since `mark`
                // now that the layout is rendered.
                self.item.cats.borrow_mut().truncate(mark);
                f
            }
        };
        let f = res;
        if cacheable {
            self.memo.insert((id, ctx), f.clone());
        }
        if matches!(node, Node::Separate(_)) {
            self.item.separate.borrow_mut().insert((id, ctx), f.clone());
        }
        f
    }
}

/// Writes the `Print` tree of a chosen layout to text.
struct Renderer<'a> {
    doc: &'a Doc,
    s: String,
    pending: Option<u32>,
    /// Set by `Node::SpaceBeforeNext` until the next text or line break.
    space_before_next: bool,
}

impl Renderer<'_> {
    fn write_text(&mut self, t: &str) {
        if t.is_empty() {
            return;
        }
        if let Some(i) = self.pending.take() {
            self.s.extend(std::iter::repeat_n(' ', i as usize));
        }
        if std::mem::take(&mut self.space_before_next) && !t.starts_with(' ') {
            self.s.push(' ');
        }
        self.s.push_str(t);
    }

    /// Renders `r`, whose concatenations are in `cats`.
    fn render(&mut self, r: &Print, cats: &[(Print, Print)]) {
        let doc = self.doc;
        let mut stack = vec![r];
        while let Some(r) = stack.pop() {
            match r {
                Print::Nil => {}
                Print::Text(id) => {
                    if let Node::Text(t) = &doc.nodes[*id as usize] {
                        self.write_text(t);
                    }
                }
                Print::Raw(id, start) => {
                    if let Node::Raw(lines) = &doc.nodes[*id as usize] {
                        for (i, (rel, t)) in lines.iter().enumerate() {
                            if i > 0 {
                                trim_trailing(&mut self.s);
                                self.s.push('\n');
                                self.pending = Some((*start as i32 + rel).max(0) as u32);
                            }
                            self.write_text(t);
                        }
                    }
                }
                Print::Verbatim(id) => {
                    if let Node::Verbatim(lines) = &doc.nodes[*id as usize] {
                        for (i, t) in lines.iter().enumerate() {
                            if i == 0 {
                                self.write_text(t);
                            } else {
                                self.s.push('\n');
                                self.s.push_str(t);
                            }
                        }
                    }
                }
                Print::Nl(i) => {
                    trim_trailing(&mut self.s);
                    self.s.push('\n');
                    self.pending = Some(*i);
                    self.space_before_next = false;
                }
                Print::SpaceBeforeNext => self.space_before_next = true,
                Print::Rendered(r) => {
                    // The text starts with the indent this renderer would
                    // have written; see `Node::Separate`.
                    if !r.text.is_empty() {
                        self.s.push_str(&r.text);
                    }
                    self.pending = r.pending;
                    self.space_before_next = r.space_before_next;
                }
                Print::Indent(i) => {
                    if self.pending.is_some() {
                        self.pending = Some(*i);
                    }
                }
                Print::Cat(i) => {
                    let (a, b) = &cats[*i as usize];
                    stack.push(b);
                    stack.push(a);
                }
            }
        }
    }
}

fn trim_trailing(s: &mut String) {
    let n = s.trim_end_matches([' ', '\t']).len();
    s.truncate(n);
}

/// Resolves a sequence of top-level docs, each starting on a new line, and
/// renders the result. Choosing per item is exact because each item starts
/// at the beginning of a line.
pub fn render_items(doc: &Doc, items: &[DocId], width: u32) -> String {
    let mut out = Renderer { doc, s: String::new(), pending: Some(0), space_before_next: false };
    for &item in items {
        // A fresh resolver per item keeps the memo small.
        let ctx = Ctx { col: 0, indent: 0, line: 0, base: 0, hang: 0, reserve: 0, flat: false, st: LineState::Bol, ignore: false };
        let shared = Item::default();
        let best = Resolver::best(doc, width, &shared, item, ctx).expect("a top-level item always has a layout");
        out.render(&best.print, &shared.cats.borrow());
        // Every item ends its line.
        trim_trailing(&mut out.s);
        if !out.s.is_empty() && !out.s.ends_with('\n') {
            out.s.push('\n');
        }
        out.pending = Some(0);
    }
    out.s
}

/// Aligns trailing comments (marked with SENTINEL) of consecutive lines into
/// one column, then removes the markers.
pub fn align_trailing_comments(s: &str, max_width: usize, enabled: bool) -> String {
    let lines: Vec<&str> = s.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        if !enabled || !lines[i].contains(SENTINEL) {
            out.push(lines[i].replace(SENTINEL, ""));
            i += 1;
            continue;
        }
        let mut j = i;
        while j < lines.len() && lines[j].contains(SENTINEL) {
            j += 1;
        }
        // Lines i..j form a run. Split each into code and comment.
        let parts: Vec<(String, String)> = lines[i..j]
            .iter()
            .map(|l| {
                let (code, rest) = l.split_once(SENTINEL).unwrap();
                (code.trim_end().to_string(), rest.replace(SENTINEL, ""))
            })
            .collect();
        // Split the run into groups whose comments all fit in max_width at
        // the group's column, so a comment that cannot move ends the group
        // instead of leaving its neighbors aligned around it.
        let w = |s: &str| s.chars().count();
        let mut start = 0;
        let mut col = 0;
        let mut longest = 0;
        for (k, p) in parts.iter().enumerate() {
            let c = col.max(w(&p.0));
            let l = longest.max(w(&p.1));
            if k > start && c + l > max_width {
                push_aligned(&mut out, &parts[start..k], col);
                start = k;
                col = w(&p.0);
                longest = w(&p.1);
            } else {
                col = c;
                longest = l;
            }
        }
        push_aligned(&mut out, &parts[start..], col);
        i = j;
    }
    out.join("\n")
}

fn push_aligned(out: &mut Vec<String>, group: &[(String, String)], col: usize) {
    for (code, comment) in group {
        let pad = col - code.chars().count();
        out.push(format!("{code}{}{comment}", " ".repeat(pad)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(d: &mut Doc, ws: &[&str]) -> DocId {
        let mut v = Vec::new();
        for (i, w) in ws.iter().enumerate() {
            if i > 0 {
                let sp = d.text(" ");
                let br = d.brk();
                v.push(d.alt(sp, br));
            }
            v.push(d.text(*w));
        }
        d.cat(v)
    }

    #[test]
    fn paragraph_wrapping_from_the_paper() {
        // Page width 8: "aaa bbb" fits, "ccc" goes to the next line.
        let mut d = Doc::default();
        let p = words(&mut d, &["aaa", "bbb", "ccc"]);
        assert_eq!(render_items(&d, &[p], 8), "aaa bbb\nccc\n");
    }

    #[test]
    fn non_greedy_choice() {
        // A greedy printer keeps `f(a, b, c)` flat on the first line and
        // then overflows the tail; the resolver breaks the earlier group
        // instead because that yields fewer lines without overflow.
        let mut d = Doc::default();
        let args = words(&mut d, &["xxxxx", "yyyyy"]);
        let flat = d.flat(args);
        let open = d.text("call(");
        let close = d.text(")");
        let b1 = d.brk();
        let b2 = d.brk();
        let inner = d.cat(vec![b1, args]);
        let nested = d.nest(2, inner);
        let broken = d.cat(vec![open, nested, b2, close]);
        let flat_call = d.cat(vec![open, flat, close]);
        let call = d.alt(flat_call, broken);
        let tail = d.text(" + zzzzzzzzz");
        let all = d.cat(vec![call, tail]);
        assert_eq!(render_items(&d, &[all], 20), "call(\n  xxxxx yyyyy\n) + zzzzzzzzz\n");
    }

    #[test]
    fn break_at_line_start_adds_no_empty_line() {
        let mut d = Doc::default();
        let a = d.text("a");
        let h = d.hard();
        let b = d.brk();
        let c = d.text("c");
        let all = d.cat(vec![a, h, b, c]);
        assert_eq!(render_items(&d, &[all], 80), "a\nc\n");
    }
}
