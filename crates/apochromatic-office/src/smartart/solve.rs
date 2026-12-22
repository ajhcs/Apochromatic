//! Sizes the layout nodes and settles their type sizes.
//!
//! A pass over the tree applies constraints from the top down, measures what
//! a node's content asks for where its rules let it grow, and lets the node's
//! algorithm place its children. An algorithm short of room shrinks whole
//! subtrees through their multipliers, so one pass more with the constraints
//! applied again gives lengths that follow from the shrunken ones.
//!
//! Type sizes come last: each is the largest whole number at which the words
//! fit, and nodes tied by an `equ` constraint share the smallest.

use std::collections::HashMap;

use super::algs;
use super::constraint::*;
use super::model::Model;
use super::text::{SECOND, TextBody};
use super::tree::{AlgKind, PNode, Tree};
use crate::geometry;
use crate::text::WrapPiece;

pub const PT_PER_MM: f32 = 72.0 / 25.4;
/// Constraint targets visited before the search for a better fit stops.
const MAX_WORK: usize = 120_000;

/// Measures laid-out text; the caller owns the fonts.
pub trait Measure {
    /// What the paragraphs of the text body `xml` wrap by, set at `size`.
    fn pieces(&self, xml: &str, size: f32) -> Vec<Vec<Vec<WrapPiece>>>;
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    size: [f32; 2],
    open: [bool; 2],
    mult: [f32; 2],
    even: f32,
}

#[derive(Clone)]
pub struct St {
    /// What constraints say, before multipliers.
    v: [f32; COUNT],
    /// For the lengths a definition keeps for its own use: which direction
    /// each came from, and what it is for the other.
    ways: [Option<(usize, f32)>; COUNT - USER],
    /// Properties an ancestor's constraint set, which win over the node's own.
    firm: u64,
    /// What the content asked for, before multipliers.
    grown: [f32; 2],
    /// The least and the most of a size that constraints allow.
    least: [f32; 2],
    most: [f32; 2],
    /// A square by constraint: what holds one side back holds both.
    square: bool,
    /// What the content asks for goes even below what constraints say.
    hug: [bool; 2],
    /// A size to fall back on.
    spare: [f32; 2],
    /// The least size an equal sibling asks for.
    floor: [f32; 2],
    pub mult: [f32; 2],
    /// The part of `mult` that shrank both directions alike.
    even: f32,
    /// Shrinks all below this node, so that equal nodes stay equal.
    pre: [f32; 2],
    /// The room the children have, and whether it has no end.
    pub inner: [f32; 2],
    open: [bool; 2],
    /// Left, top, width and height within the parent.
    pub rect: [f32; 4],
    /// What the parts of a composite cover on the page, where the author
    /// scaled one: the composite then takes that room.
    pub cover: Option<[f32; 4]>,
    /// The largest type size that fits.
    cap: f32,
    /// The height follows from text.
    pub textual: bool,
    laid: Option<Key>,
}

impl St {
    fn new() -> Self {
        Self {
            v: [f32::NAN; COUNT],
            ways: [None; COUNT - USER],
            firm: 0,
            grown: [f32::NAN; 2],
            least: [f32::NAN; 2],
            most: [f32::NAN; 2],
            square: false,
            hug: [false; 2],
            spare: [f32::NAN; 2],
            floor: [f32::NAN; 2],
            mult: [1.0; 2],
            even: 1.0,
            pre: [1.0; 2],
            inner: [0.0; 2],
            open: [false; 2],
            rect: [0.0; 4],
            cover: None,
            cap: f32::INFINITY,
            textual: false,
            laid: None,
        }
    }

    fn limited(&self) -> bool {
        [self.least, self.most]
            .iter()
            .flatten()
            .any(|v| !v.is_nan())
    }

    /// Forgets sizes, but not type sizes nor what makes equals equal.
    fn clear(&mut self) {
        let (cap, floor, pre) = (self.cap, self.floor, self.pre);
        *self = Self::new();
        (self.cap, self.floor, self.pre) = (cap, floor, pre);
    }
}

pub struct Solver<'a, 'm> {
    pub tree: &'m Tree<'a>,
    pub model: &'m Model<'a>,
    pub st: Vec<St>,
    pub body: Vec<Option<TextBody<'a>>>,
    /// Whether the node is where its words are set.
    pub texts: Vec<bool>,
    /// Text ran out of room and was squeezed.
    pub squeezed: bool,
    /// How far a child of a cycle is turned with it.
    pub turn: Vec<f32>,
    /// Adjustments the placement works out for a shape.
    pub adjust: HashMap<usize, Vec<(i32, f32)>>,
    work: usize,
    /// The room words have in the arrows connectors draw.
    arrows: HashMap<usize, [f32; 2]>,
    /// Lengths given to nodes the diagram turns out not to have, which
    /// others may still go by.
    absent: HashMap<(&'a str, usize), f32>,
    /// Links nodes whose type sizes are equal, each to another or itself.
    ties: Vec<usize>,
    /// Sets of nodes equal in one direction, under the node that says so.
    equals: Vec<(usize, usize, Vec<usize>)>,
}

/// What a constraint refers to: the node, and the value for its property.
#[derive(Clone, Copy)]
struct Referred {
    source: usize,
    value: f32,
    way: Option<(usize, f32)>,
}

impl Referred {
    fn plain(source: usize, value: f32) -> Self {
        Self {
            source,
            value,
            way: None,
        }
    }
}

fn is_type(prop: usize) -> bool {
    prop == PRIM || prop == SEC
}

/// The larger, or the one that is a number.
fn larger(a: f32, b: f32) -> f32 {
    a.max(b)
}

impl<'a, 'm> Solver<'a, 'm> {
    pub fn new(
        tree: &'m Tree<'a>,
        model: &'m Model<'a>,
        source: &str,
        measure: &'m dyn Measure,
    ) -> Self {
        let body: Vec<Option<TextBody<'a>>> = (0..tree.nodes.len())
            .map(|n| {
                sets_text(tree, n)
                    .then(|| {
                        let bullets = has_bullets(tree, n);
                        TextBody::read(model, &tree.nodes[n], bullets, source, measure)
                    })
                    .flatten()
            })
            .collect();
        let texts = body.iter().map(Option::is_some).collect();
        Self {
            tree,
            model,
            st: vec![St::new(); tree.nodes.len()],
            body,
            texts,
            squeezed: false,
            turn: vec![0.0; tree.nodes.len()],
            adjust: HashMap::new(),
            work: 0,
            arrows: HashMap::new(),
            absent: HashMap::new(),
            ties: (0..tree.nodes.len()).collect(),
            equals: Vec::new(),
        }
    }

    pub fn run(&mut self, width: f32, height: f32) {
        self.st[0].rect = [0.0, 0.0, width, height];
        self.settle();
        let tree = self.tree;
        for (n, node) in tree.nodes.iter().enumerate() {
            for rule in &node.rules {
                if rule.target.reach != Reach::Own && rule.prop == PRIM {
                    self.search(n, rule);
                }
            }
        }
    }

    /// The largest type size at which the text a rule speaks of leaves room
    /// for everything in `n`.
    fn search(&mut self, n: usize, rule: &Constraint<'a>) {
        let free = |t: &usize| self.body[*t].as_ref().is_some_and(|b| b.fixed.is_none());
        let targets: Vec<usize> = self
            .scope(n, &rule.target)
            .into_iter()
            .filter(free)
            .collect();
        let top = targets.iter().map(|t| self.font(*t)).fold(0.0, f32::max);
        let floor = rule.value.filter(|v| v.is_finite()).unwrap_or(5.0);
        if targets.is_empty() || top <= floor || self.roomy(n, &targets) {
            return;
        }
        let before: Vec<f32> = self.st.iter().map(|s| s.cap).collect();
        let (mut low, mut high) = (floor, top.ceil());
        while high - low > 1.0 && self.work < MAX_WORK {
            let middle = ((low + high) / 2.0).round();
            self.attempt(&before, &targets, middle);
            if self.roomy(n, &targets) {
                low = middle;
            } else {
                high = middle;
            }
        }
        self.attempt(&before, &targets, low);
    }

    fn attempt(&mut self, before: &[f32], targets: &[usize], size: f32) {
        for (st, cap) in self.st.iter_mut().zip(before) {
            st.cap = *cap;
        }
        for t in targets {
            self.st[*t].cap = size;
        }
        self.settle();
    }

    /// Whether the text below `n` has the room it needs.
    fn roomy(&self, n: usize, targets: &[usize]) -> bool {
        if self.squeezed {
            return false;
        }
        let bottom = self.top_of(n) + self.st[n].rect[3];
        let textual = (n + 1..self.tree.nodes[n].end).filter(|t| self.st[*t].textual);
        targets.iter().copied().chain(textual).all(|t| {
            self.top_of(t) + self.st[t].rect[3] <= bottom + 0.5
                && (!self.texts[t] || self.fits(t, self.font(t), self.st[t].rect[3]))
        })
    }

    fn top_of(&self, mut n: usize) -> f32 {
        let mut top = self.st[n].rect[1];
        while let Some(parent) = self.tree.nodes[n].parent {
            top += self.st[parent].rect[1];
            n = parent;
        }
        top
    }

    /// Lays everything out and shrinks type to fit, until neither changes.
    fn settle(&mut self) {
        for st in &mut self.st {
            st.pre = [1.0; 2];
        }
        for round in 0..6 {
            for st in &mut self.st {
                st.floor = [f32::NAN; 2];
            }
            self.place_all();
            if round == 0 {
                self.even_out();
            }
            for _ in 0..2 {
                if !self.level_heights() {
                    break;
                }
                self.place_all();
            }
            let changed = self.shrink_type();
            if !changed || self.work > MAX_WORK || !self.st.iter().any(|s| s.textual) {
                break;
            }
        }
    }

    /// How much more one of a set of equals shrank than another, as the
    /// smallest share left and the largest.
    fn shares(&self, owner: usize, axis: usize, targets: &[usize]) -> [f32; 2] {
        let whole = self.st[owner].mult[axis].max(1e-6);
        let share = |t: &usize| self.st[*t].mult[axis] / whole;
        let each = targets.iter().map(share);
        each.fold([f32::INFINITY, 0.0], |[low, high], v| {
            [low.min(v), high.max(v)]
        })
    }

    /// Where room ran out for some of a set of equal nodes only, shrinks all
    /// around them as far as makes them equal again, and no further.
    fn even_out(&mut self) {
        let uneven = |[low, high]: [f32; 2]| low > 0.0 && high > low * 1.005;
        let mut done: Vec<(usize, usize)> = Vec::new();
        for (owner, axis, targets) in self.equals.clone() {
            let shares = self.shares(owner, axis, &targets);
            if !uneven(shares) || done.contains(&(owner, axis)) || self.work > MAX_WORK {
                continue;
            }
            done.push((owner, axis));
            let [mut low, mut high] = [shares[0], 1.0];
            for step in 0..8 {
                let last = step == 7;
                let middle = if last { low } else { (low + high) / 2.0 };
                self.st[owner].pre[axis] = middle;
                self.place_all();
                if uneven(self.shares(owner, axis, &targets)) {
                    high = middle;
                    // The first guess may itself be too much.
                    low = low.min(middle * 0.5);
                } else {
                    low = middle;
                }
            }
        }
    }

    fn place_all(&mut self) {
        let [_, _, w, h] = self.st[0].rect;
        for st in &mut self.st {
            st.clear();
        }
        self.equals.clear();
        self.squeezed = false;
        self.st[0].rect = [0.0, 0.0, w, h];
        (self.st[0].v[W], self.st[0].v[H]) = (w, h);
        self.st[0].firm = 0b11;
        self.apply(0, true);
        self.layout(0, [w, h], [false; 2]);
    }

    /// Makes equal nodes as tall as the one whose content asks for most;
    /// true when that changes the layout.
    fn level_heights(&mut self) -> bool {
        let mut changed = false;
        for (_, axis, targets) in std::mem::take(&mut self.equals) {
            let st = &self.st;
            let raw = |t: &usize| larger(st[*t].grown[axis], st[*t].floor[axis]);
            let asked = targets.iter().map(raw).fold(f32::NAN, f32::max);
            if !asked.is_finite() {
                continue;
            }
            for t in &targets {
                let st = &mut self.st[*t];
                let have = larger(larger(st.grown[axis], st.floor[axis]), st.v[axis]);
                if have.is_nan() || have < asked * 0.995 {
                    st.floor[axis] = asked;
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn node(&self, n: usize) -> &'m PNode<'a> {
        &self.tree.nodes[n]
    }

    fn raw(&self, n: usize, prop: usize) -> f32 {
        let st = &self.st[n];
        match prop {
            W | H => {
                let hugs = st.hug[prop] && !st.grown[prop].is_nan();
                let v = Some(st.v[prop]).filter(|v| v.is_finite() && !hugs);
                let grown = larger(st.grown[prop], st.floor[prop]);
                let own = larger(v.unwrap_or(f32::NAN), grown);
                let own = if own.is_nan() { st.spare[prop] } else { own };
                let most = if st.square {
                    self.square_side(n) / st.mult[prop].max(1e-6)
                } else {
                    st.most[prop]
                };
                own.min(most).max(st.least[prop])
            }
            PRIM | SEC if st.v[prop].is_nan() => f32::NAN,
            PRIM | SEC => match self.body[n].as_ref().and_then(|b| b.fixed) {
                Some(size) => size,
                None => st.v[prop].min(st.cap),
            },
            _ => st.v[prop],
        }
    }

    /// The longest side a square has room for on the page.
    fn square_side(&self, n: usize) -> f32 {
        let st = &self.st[n];
        let parent = self.node(n).parent;
        let around = parent.filter(|p| self.node(*p).alg == AlgKind::Composite);
        [W, H].into_iter().fold(f32::INFINITY, |least, a| {
            let room = around.map_or(f32::INFINITY, |p| match self.st[p].open[a] {
                true => f32::INFINITY,
                false => self.st[p].inner[a],
            });
            least.min(st.most[a] * st.mult[a]).min(room)
        })
    }

    /// A stated or measured length on the page, in millimetres.
    pub fn stated(&self, n: usize, prop: usize) -> Option<f32> {
        let raw = self.raw(n, prop);
        let mult = axis(prop).map_or(1.0, |a| self.st[n].mult[a]);
        Some(raw * mult).filter(|v| v.is_finite())
    }

    /// Width and height as drawn, with the author's own scale.
    pub fn size(&self, n: usize) -> [f32; 2] {
        if let Some([_, _, w, h]) = self.st[n].cover {
            return [w, h];
        }
        self.whole(n)
    }

    /// The size of a node by its own constraints.
    fn whole(&self, n: usize) -> [f32; 2] {
        let scale = self.node(n).tweak.scale;
        [W, H].map(|a| self.stated(n, a).unwrap_or(0.0) * scale[a])
    }

    /// Whether the author scaled a part of this composite.
    pub fn resized(&self, n: usize) -> bool {
        let node = self.node(n);
        let scaled = |c: &usize| self.node(*c).tweak.scale != [1.0; 2];
        let fixed = node.alg == AlgKind::Composite
            || node.alg == AlgKind::Lin && !self.endless(n, 0) && !self.endless(n, 1);
        fixed && node.children.iter().any(scaled)
    }

    /// Lays such a composite out at `size` and tells what its parts cover.
    pub fn covered(&mut self, n: usize, size: [f32; 2]) -> Option<[f32; 4]> {
        self.layout(n, size, [false; 2]);
        let mut low = [f32::INFINITY; 2];
        let mut high = [f32::NEG_INFINITY; 2];
        for c in &self.node(n).children {
            let drawn = self.node(*c).shape.is_some() || !self.node(*c).children.is_empty();
            let [x, y, w, h] = self.st[*c].rect;
            if drawn && w > 0.0 && h > 0.0 {
                low = [low[0].min(x), low[1].min(y)];
                high = [high[0].max(x + w), high[1].max(y + h)];
            }
        }
        for axis in 0..2 {
            let scaled = |c: &usize| self.node(*c).tweak.scale[axis] != 1.0;
            let line = self.node(n).alg == AlgKind::Lin;
            if line && !self.node(n).children.iter().any(scaled) {
                (low[axis], high[axis]) = (0.0, size[axis]);
            }
        }
        let some = low[0] < high[0] && low[1] < high[1];
        some.then(|| [low[0], low[1], high[0] - low[0], high[1] - low[1]])
    }

    /// Lays such a composite out so that its parts start where it does.
    pub fn layout_covered(&mut self, n: usize, size: [f32; 2]) {
        self.st[n].laid = None;
        if let Some([x, y, ..]) = self.covered(n, size) {
            for k in &self.node(n).children {
                self.st[*k].rect[0] -= x;
                self.st[*k].rect[1] -= y;
            }
        }
        self.st[n].laid = None;
    }

    /// Whether anything but the room at hand sizes the node this way.
    fn sized(&self, n: usize, axis: usize) -> bool {
        let st = &self.st[n];
        st.v[axis].is_finite() || !st.grown[axis].is_nan() || !st.floor[axis].is_nan()
    }

    /// A length within the parent, from the others in its direction if need be.
    pub fn length(&self, n: usize, prop: usize) -> Option<f32> {
        let (start, end, size, center) = match prop {
            W | L | R | CTR_X => (L, R, W, CTR_X),
            H | T | B | CTR_Y => (T, B, H, CTR_Y),
            _ => return self.stated(n, prop),
        };
        let offset = |p: usize| match p {
            W => W_OFF,
            H => H_OFF,
            _ => p + L_OFF - L,
        };
        let at = |p: usize| Some(self.stated(n, p)? + self.stated(n, offset(p)).unwrap_or(0.0));
        let whole = || Some(at(size)?.max(0.0) * self.node(n).tweak.scale[size]);
        let size_now = self
            .sized(n, size)
            .then(whole)
            .flatten()
            .or_else(|| Some(at(end)? - at(start)?))
            .or_else(whole);
        if prop == size {
            return size_now;
        }
        if self.st[n].v[prop].is_finite() {
            return at(prop);
        }
        let begin = at(start)
            .or_else(|| Some(at(end)? - size_now?))
            .or_else(|| Some(at(center)? - size_now? / 2.0));
        match prop {
            p if p == start => begin,
            p if p == end => Some(begin.unwrap_or(0.0) + size_now?),
            _ => Some(begin.unwrap_or(0.0) + size_now? / 2.0),
        }
    }

    fn accepts(&self, target: &Target<'_>, n: usize) -> bool {
        let node = &self.tree.nodes[n];
        target.accepts(node.name, self.model.kind(node.point))
    }

    pub fn scope(&self, n: usize, target: &Target<'_>) -> Vec<usize> {
        let node = &self.tree.nodes[n];
        let accepts = |c: &usize| self.accepts(target, *c);
        match target.reach {
            Reach::Own => vec![n],
            Reach::Children => node.children.iter().copied().filter(accepts).collect(),
            Reach::Below => (n + 1..node.end).filter(accepts).collect(),
        }
    }

    fn first(&self, n: usize, target: &Target<'_>) -> Option<usize> {
        let node = &self.tree.nodes[n];
        let accepts = |c: &usize| self.accepts(target, *c);
        match target.reach {
            Reach::Own => Some(n),
            Reach::Children => node.children.iter().copied().find(accepts),
            Reach::Below => (n + 1..node.end).find(accepts),
        }
    }

    /// What a constraint refers to, in the units of the property it sets.
    fn referred(&self, n: usize, c: &Constraint<'a>, own: bool) -> Option<Referred> {
        let (prop, target) = c.reference?;
        let factor = c.factor.unwrap_or(1.0);
        let Some(source) = self.first(n, &target) else {
            let value = self.absent.get(&(target.name?, prop))? * factor;
            return Some(Referred::plain(n, value));
        };
        let (from, to) = (axis(prop), axis(c.prop));
        let st = &self.st[source];
        let places = to.is_some() && c.prop > H;
        let value = match from {
            None => {
                // One length kept for others: it knows which way it went.
                let way = st.ways.get(prop.wrapping_sub(USER)).copied().flatten();
                let value = match (way, to) {
                    (Some((way, across)), Some(to)) if way != to => across,
                    _ => st.v[prop].min(if is_type(prop) {
                        self.raw(source, prop)
                    } else {
                        f32::INFINITY
                    }),
                };
                let way = way.map(|(way, across)| (way, across * factor));
                return Some(Referred {
                    source,
                    value: value * factor,
                    way,
                })
                .filter(|r| !r.value.is_nan());
            }
            Some(axis) if source == n && !own && prop <= H => st.inner[axis],
            // Places follow the size drawn; sizes the one before scaling.
            Some(_) if prop > H || places => self.length(source, prop)?,
            Some(axis) if self.sized(source, axis) => self.raw(source, prop) * st.mult[axis],
            Some(_) => self.length(source, prop)?,
        } * factor;
        if value.is_nan() {
            return None;
        }
        // A height that goes by a width shrinks with it, and once more with
        // the height of all around it.
        let along = from.map_or(value, |axis| value / st.mult[axis].max(1e-6));
        let across = value / st.even.max(1e-6);
        Some(match to {
            Some(to) if from == Some(to) => Referred::plain(source, along),
            Some(_) => Referred::plain(source, across),
            None if c.prop >= USER => Referred {
                source,
                value: along,
                way: from.map(|from| (from, across)),
            },
            None => Referred::plain(source, value),
        })
    }

    /// Applies one list: the constraints `n` puts on itself, or on others.
    pub fn apply(&mut self, n: usize, own: bool) {
        let tree = self.tree;
        // Twice, as a constraint may refer to one that comes later.
        for round in 0..2 {
            let mut waiting = false;
            for c in &tree.nodes[n].constraints {
                if (c.target.reach == Reach::Own) == own {
                    waiting |= !self.apply_one(n, c, own, round == 0);
                }
            }
            if !waiting {
                break;
            }
        }
    }

    fn apply_one(&mut self, n: usize, c: &Constraint<'a>, own: bool, first: bool) -> bool {
        let on_type = c.reference.is_some_and(|r| is_type(r.0));
        let targets = self.scope(n, &c.target);
        self.work += targets.len() + 1;
        let referred = self.referred(n, c, own);
        if c.op == Op::Equal && first {
            if is_type(c.prop) {
                self.tie(&targets, referred.filter(|_| on_type).map(|r| r.source));
            } else if c.prop <= H && targets.len() > 1 {
                self.equals.push((n, c.prop, self.innermost(&targets)));
            }
        }
        if c.reference.is_some() && referred.is_none() {
            return false;
        }
        if c.op == Op::AtMost && first && on_type && c.prop == PRIM && targets.len() > 1 {
            // Those that keep below another keep to one size.
            self.tie(&targets, None);
        }
        let value = referred.map(|r| r.value).or(c.value);
        if let (true, Some(name), Some(value)) = (targets.is_empty(), c.target.name, value) {
            self.absent.insert((name, c.prop), value);
        }
        let bit = 1u64 << c.prop;
        let from = c.reference.map(|r| r.0).filter(|p| *p <= H && *p != c.prop);
        let square = from.filter(|_| c.op == Op::Equal && c.prop <= H && c.factor.is_none());
        for t in targets {
            let square = square.filter(|_| referred.is_some_and(|r| r.source == t));
            let page = square.and_then(|from| self.stated(t, from));
            let st = &mut self.st[t];
            // The sides are equal on the page, however much each shrank.
            let value = page.map(|v| v / st.mult[c.prop].max(1e-6)).or(value);
            st.square |= page.is_some();
            let have = st.v[c.prop];
            let Some(value) = value else {
                // A bare constraint only declares its property, as zero.
                if (own || c.prop <= CTR_Y)
                    && have.is_nan()
                    && c.op != Op::Equal
                    && !is_type(c.prop)
                {
                    st.v[c.prop] = 0.0;
                }
                continue;
            };
            // The proportions a node keeps to hold whatever is above it.
            let shaped = matches!(c.op, Op::AtLeast | Op::AtMost) && c.prop <= H && from.is_some();
            if own && c.op != Op::Equal && !shaped && st.firm & bit != 0 {
                continue;
            }
            if c.prop <= H && matches!(c.op, Op::AtLeast | Op::AtMost) {
                // Kept apart, so that whatever sets the size later obeys.
                // A bound by the other direction holds on the page.
                let across = c.reference.is_some_and(|r| axis(r.0) == Some(1 - c.prop));
                let value = if across {
                    value * st.even / st.mult[c.prop].max(1e-6)
                } else {
                    value
                };
                if c.op == Op::AtLeast {
                    st.least[c.prop] = st.least[c.prop].max(value);
                } else {
                    st.most[c.prop] = st.most[c.prop].min(value);
                }
                continue;
            }
            st.v[c.prop] = match c.op {
                Op::AtLeast => larger(have, value),
                Op::AtMost => have.min(value),
                _ => value,
            };
            if let Some(way) = st.ways.get_mut(c.prop.wrapping_sub(USER)) {
                *way = referred.and_then(|r| r.way);
            }
            if !own {
                st.firm |= bit;
            }
            st.textual |= c.prop == H && on_type;
        }
        true
    }

    /// The targets that hold no other target.
    fn innermost(&self, targets: &[usize]) -> Vec<usize> {
        let mut out = Vec::new();
        for (at, t) in targets.iter().enumerate() {
            // Nodes lie parent first, so what `t` holds follows it.
            let next = targets.get(at + 1);
            if next.is_none_or(|next| *next >= self.tree.nodes[*t].end) {
                out.push(*t);
            }
        }
        out
    }

    fn root_of(&self, mut n: usize) -> usize {
        while self.ties[n] != n {
            n = self.ties[n];
        }
        n
    }

    fn tie(&mut self, targets: &[usize], source: Option<usize>) {
        let mut shared: Option<usize> = None;
        for t in targets.iter().copied().chain(source) {
            let own = self.root_of(t);
            let root = *shared.get_or_insert(own);
            self.ties[own] = root;
            // Keeps the chains short.
            self.ties[t] = root;
        }
    }

    /// Which children of a line a rule of it lets shrink, in place of all:
    /// those it names, and those whose length goes by theirs.
    pub fn yielding(&self, n: usize, kids: &[usize], axis: usize) -> Vec<bool> {
        let node = self.node(n);
        let rule = node
            .rules
            .iter()
            .find(|r| r.prop == axis && r.target.reach == Reach::Children && r.value == Some(0.0));
        let Some(rule) = rule else {
            return vec![true; kids.len()];
        };
        let follows = |c: &usize| {
            node.constraints.iter().any(|k| {
                let refers = k.reference.is_some_and(|(prop, target)| {
                    prop == axis
                        && target.reach == Reach::Children
                        && target.name == rule.target.name
                });
                k.prop == axis && refers && self.scope(n, &k.target).contains(c)
            })
        };
        let named = |c: &usize| self.accepts(&rule.target, *c) || follows(c);
        kids.iter().map(named).collect()
    }

    /// Shrinks one direction of everything from `n` down.
    pub fn shrink(&mut self, n: usize, axis: usize, by: f32) {
        for st in &mut self.st[n..self.tree.nodes[n].end] {
            st.mult[axis] *= by;
        }
    }

    /// Shrinks both directions of everything from `n` down alike.
    pub fn scale(&mut self, n: usize, by: f32) {
        for st in &mut self.st[n..self.tree.nodes[n].end] {
            st.mult = st.mult.map(|m| m * by);
            st.even *= by;
        }
    }

    /// Places all below `n` in `size`. An open direction has no end, and its
    /// extent is what the content asks for.
    pub fn layout(&mut self, n: usize, size: [f32; 2], open: [bool; 2]) {
        let node = self.node(n);
        let (mult, pre, even) = (self.st[n].mult, self.st[n].pre, self.st[n].even);
        let key = Key {
            size,
            open,
            mult,
            even,
        };
        if node.children.is_empty() || self.st[n].laid == Some(key) {
            return;
        }
        self.work += 2 + node.children.len() * 4;
        for st in &mut self.st[n + 1..node.end] {
            st.mult = [mult[0] * pre[0], mult[1] * pre[1]];
            st.even = even;
            st.laid = None;
        }
        self.st[n].inner = size;
        self.st[n].open = open;
        match node.alg {
            AlgKind::HierRoot | AlgKind::HierChild => super::hier::place(self, n, size),
            AlgKind::Pyra => super::pyra::place(self, n, size),
            _ => self.layout_plain(n, size, open),
        }
        self.st[n].laid = Some(key);
    }

    fn layout_plain(&mut self, n: usize, size: [f32; 2], open: [bool; 2]) {
        let kids = &self.node(n).children;
        for pass in 0..4 {
            self.st[n].inner = algs::room(self.node(n), size).1;
            self.apply(n, false);
            if tells_by_children(self.node(n)) {
                self.apply(n, true);
                self.apply(n, false);
            }
            let mut grew = false;
            for &c in kids {
                self.set_spare(n, c);
                self.apply(c, true);
            }
            if kids.iter().any(|c| self.st[*c].limited()) {
                self.apply(n, false);
            }
            for &c in kids {
                grew |= self.measure(n, c, pass == 0);
            }
            if grew {
                self.apply(n, false);
                for &c in kids {
                    self.apply(c, true);
                }
            }
            if matches!(self.node(n).alg, AlgKind::Lin | AlgKind::Snake) {
                for &c in kids {
                    if self.resized(c) {
                        let whole = self.whole(c);
                        self.st[c].cover = self.covered(c, whole);
                    }
                }
            }
            if !algs::place(self, n, kids, size, open) || self.work > MAX_WORK * 2 {
                break;
            }
        }
        for &c in kids {
            let [_, _, w, h] = self.st[c].rect;
            if self.st[c].cover.is_some() {
                self.layout_covered(c, self.whole(c));
            } else {
                self.layout(c, [w, h], [false; 2]);
            }
        }
    }

    /// Whether a child without a size this way takes what it needs: a line
    /// of children runs this way, or the room has no end.
    fn along(&self, parent: usize, axis: usize) -> bool {
        if self.st[parent].open[axis] {
            return true;
        }
        let node = self.node(parent);
        let down = matches!(node.param("linDir"), Some("fromT" | "fromB"));
        node.alg == AlgKind::Lin && (axis == 1) == down
    }

    /// Children fill what nothing else sizes.
    fn set_spare(&mut self, parent: usize, c: usize) {
        for axis in 0..2 {
            let line = self.along(parent, axis) && !(self.texts[c] && axis == 0);
            let room = if line {
                0.0
            } else {
                self.st[parent].inner[axis]
            };
            self.st[c].spare[axis] = room / self.st[c].mult[axis].max(1e-6);
        }
    }

    /// Whether rules let a node grow without end, or a line of children in it.
    fn endless(&self, n: usize, axis: usize) -> bool {
        let node = self.node(n);
        let own = node.rules.iter().any(|r| {
            r.target.reach == Reach::Own && r.prop == axis && r.value == Some(f32::INFINITY)
        });
        let line = |c: &usize| self.node(*c).alg == AlgKind::Lin && !self.texts[*c];
        own || node.alg == AlgKind::Lin
            && node
                .children
                .iter()
                .any(|c| line(c) && self.endless(*c, axis))
    }

    /// A part that only tells its left side is as wide as the room beyond it.
    fn fill_right(&mut self, parent: usize, c: usize) {
        if self.sized(c, W) || [R, CTR_X].iter().any(|p| self.stated(c, *p).is_some()) {
            return;
        }
        if let Some(left) = self.stated(c, L) {
            let room = self.st[parent].inner[0] - left;
            if room.is_finite() && room > 0.0 {
                self.st[c].v[W] = room / self.st[c].mult[0].max(1e-6);
            }
        }
    }

    /// Lets a child grow to what it holds, where its rules or the lack of a
    /// size allow; true when it did.
    fn measure(&mut self, parent: usize, c: usize, first: bool) -> bool {
        let node = self.node(c);
        let mut open = [false; 2];
        let mut free = [false; 2];
        if self.node(parent).alg == AlgKind::Composite {
            self.fill_right(parent, c);
        }
        for axis in 0..2 {
            let endless = self.endless(c, axis);
            if endless && !self.along(parent, axis) {
                // Asking for more than there is means asking for all of it.
                let room = self.st[parent].inner[axis] / self.st[c].mult[axis].max(1e-6);
                let v = &mut self.st[c].v[axis];
                *v = if v.is_finite() { v.min(room) } else { *v };
            }
            let v = self.st[c].v[axis];
            free[axis] = v.is_infinite() || v.is_nan() && self.along(parent, axis);
            open[axis] = endless || free[axis];
        }
        if self.texts[c] {
            return first && self.grow_text(c, free[1]);
        }
        if node.children.is_empty() || open == [false; 2] {
            return false;
        }
        if !first {
            return self.st[c].grown.iter().any(|g| !g.is_nan());
        }
        self.st[c].grown = [f32::NAN; 2];
        let mut size = self.size(c);
        for axis in 0..2 {
            if free[axis] && self.st[c].v[axis].is_infinite() {
                size[axis] = self.st[parent].inner[axis];
            }
        }
        self.layout(c, size, open);
        let reach = self.reach(c);
        let textual = self.st[c + 1..node.end].iter().any(|st| st.textual);
        let below = &self.tree.nodes[c + 1..node.end];
        let hugs = |axis: usize| {
            let scaled = below.iter().any(|k| k.tweak.scale[axis] != 1.0);
            scaled && node.alg == AlgKind::Lin && self.endless(c, axis)
        };
        let hug = [hugs(0), hugs(1)];
        let mut grew = false;
        for axis in 0..2 {
            let scale = node.tweak.scale[axis] * self.st[c].mult[axis];
            let raw = reach[axis] / scale.max(1e-6);
            self.st[c].hug[axis] = hug[axis];
            if open[axis] && (free[axis] || hug[axis] || raw > self.st[c].v[axis]) {
                self.st[c].grown[axis] = raw;
                grew = true;
            }
        }
        self.st[c].textual |= textual && grew;
        grew
    }

    /// How far right and down the children of `n` reach.
    pub fn reach(&self, n: usize) -> [f32; 2] {
        let mut out = [0.0f32; 2];
        for k in &self.node(n).children {
            let [x, y, w, h] = self.st[*k].rect;
            out = [out[0].max(x + w), out[1].max(y + h)];
        }
        out
    }

    /// The tallest box the rules allow at this type size, from one of `base`.
    fn allowance(&self, c: usize, font: f32, base: f32) -> f32 {
        let mut limit = base;
        for rule in &self.node(c).rules {
            if rule.target.reach != Reach::Own {
                continue;
            }
            match (rule.prop, rule.value, rule.factor) {
                // Type shrinks this far before the box grows any more.
                (PRIM | SEC, Some(value), _) if value < font => break,
                (H, Some(value), _) => limit = limit.max(value * self.st[c].mult[1]),
                (H, None, Some(factor)) => limit = limit.max(base * factor),
                _ => {}
            }
        }
        limit
    }

    /// How tall constraints let a node become.
    fn most_tall(&self, n: usize) -> f32 {
        let st = &self.st[n];
        (st.most[1] * st.mult[1]).min(f32::INFINITY)
    }

    fn grow_text(&mut self, c: usize, free: bool) -> bool {
        self.st[c].grown[1] = f32::NAN;
        let [w, h] = self.size(c);
        let font = self.font(c);
        let (h, limit) = if free {
            (0.0, f32::INFINITY)
        } else {
            (h, self.allowance(c, font, h))
        };
        if limit <= h + 0.01 || w <= 0.0 {
            return false;
        }
        self.st[c].textual = true;
        // A shape's outline takes room from the words as it grows.
        let mut need = h;
        for _ in 0..3 {
            let (room, words) = self.room_and_need(c, font, [w, need.max(1.0)]);
            if words <= room + 0.01 {
                break;
            }
            need += words - room;
        }
        let need = need.min(limit).min(self.most_tall(c));
        if need <= h {
            return false;
        }
        let scale = self.node(c).tweak.scale[1] * self.st[c].mult[1];
        self.st[c].grown[1] = need / scale.max(1e-6);
        true
    }

    /// The type size of the first level.
    pub fn font(&self, n: usize) -> f32 {
        if let Some(size) = self.body[n].as_ref().and_then(|b| b.fixed) {
            return size;
        }
        let v = &self.st[n].v;
        let stated = [PRIM, SEC].into_iter().find(|p| v[*p].is_finite());
        let size = stated.map_or(65.0, |p| v[p]);
        size.min(self.st[n].cap).max(1.0)
    }

    /// The type size of the levels below the first, when that has `first`.
    pub fn second(&self, n: usize, first: f32) -> f32 {
        let v = &self.st[n].v;
        let share = match (self.raw(n, PRIM), v[SEC]) {
            (p, s) if p > 0.0 && s > 0.0 => (s / p).min(1.0),
            (_, s) if s > 0.0 => 1.0,
            _ => SECOND,
        };
        (first * share).round().max(1.0)
    }

    pub fn insets(&self, n: usize, font: f32) -> [f32; 4] {
        let mut out = [font * 0.56; 4];
        for (slot, prop) in out.iter_mut().zip([L_MARG, T_MARG, R_MARG, B_MARG]) {
            let own = |c: &&Constraint<'a>| c.prop == prop && c.target.reach == Reach::Own;
            // Margins that go by the type size follow the size being tried.
            let by_type = self.node(n).constraints.iter().rfind(own).and_then(|c| {
                let (reference, _) = c.reference.filter(|r| r.0 == PRIM || r.0 == SEC)?;
                let size = if reference == PRIM {
                    font
                } else {
                    self.second(n, font)
                };
                Some(size * c.factor.unwrap_or(1.0))
            });
            let stated = self.stated(n, prop).map(|v| v.max(0.0));
            *slot = by_type.or(stated).unwrap_or(*slot);
        }
        match &self.body[n] {
            Some(body) => body.insets(out),
            None => out,
        }
    }

    /// The width and height words have in a box of this size.
    fn room(&self, n: usize, font: f32, size: [f32; 2]) -> [f32; 2] {
        let [mut w, mut h] = match self.arrows.get(&n) {
            Some(room) => *room,
            None => {
                let [_, _, w, h] = self.text_area(n, [0.0, 0.0, size[0], size[1]]);
                [w, h]
            }
        };
        if self.body[n].as_ref().is_some_and(|b| b.vertical) {
            std::mem::swap(&mut w, &mut h);
        }
        let [l, t, r, b] = self.insets(n, font).map(|v| v / PT_PER_MM);
        [(w - l - r).max(0.0), h - t - b]
    }

    /// The height the words have in a box of this size, and the one they need.
    fn room_and_need(&self, n: usize, font: f32, size: [f32; 2]) -> (f32, f32) {
        let [w, h] = self.room(n, font, size);
        (h, self.needs(n, font, w).0)
    }

    fn needs(&self, n: usize, font: f32, width: f32) -> (f32, bool) {
        self.body[n].as_ref().map_or((0.0, true), |body| {
            let (need, whole) = body.needs(font, self.second(n, font), width * PT_PER_MM);
            (need / PT_PER_MM, whole)
        })
    }

    fn fits(&self, n: usize, font: f32, height: f32) -> bool {
        let [w, h] = self.room(n, font, [self.st[n].rect[2], height]);
        let (need, whole) = self.needs(n, font, w);
        whole && need <= h + 0.05
    }

    pub fn adjust_of(&self, n: usize) -> &[(i32, f32)] {
        let shape = self.node(n).shape.as_ref();
        match self.adjust.get(&n) {
            Some(adjust) => adjust,
            None => shape.map_or(&[], |s| s.adjust.as_slice()),
        }
    }

    /// The part of `rect` a node's outline leaves for words, upright.
    pub fn text_area(&self, n: usize, rect: [f32; 4]) -> [f32; 4] {
        let shape = self.node(n).shape.as_ref();
        let kind = shape.and_then(|s| s.kind);
        match (shape, kind) {
            (Some(shape), Some(kind)) if kind != "rect" && kind != "conn" => {
                let flip = self.node(n).tweak.flip;
                outline_area(kind, self.adjust_of(n), rect, shape.rot, flip)
            }
            _ => rect,
        }
    }

    /// Shrinks the type of what does not fit; true when any changed.
    fn shrink_type(&mut self) -> bool {
        let count = self.tree.nodes.len();
        let mut caps = vec![f32::INFINITY; count];
        self.find_arrows();
        for n in 0..count {
            let free = self.body[n].as_ref().is_some_and(|b| b.fixed.is_none());
            if free && self.st[n].rect[2] > 0.0 {
                let root = self.root_of(n);
                caps[root] = caps[root].min(self.fitting(n));
            }
        }
        let mut changed = false;
        for n in 0..count {
            let cap = caps[self.root_of(n)];
            changed |= self.texts[n] && cap < self.font(n) - 0.01;
            self.st[n].cap = self.st[n].cap.min(cap);
        }
        changed
    }

    /// Works out how large the arrows are that have words in them.
    fn find_arrows(&mut self) {
        let in_arrow = |n: &usize| {
            let parent = self.node(*n).parent;
            self.texts[*n] && parent.is_some_and(|p| self.node(p).alg == AlgKind::Conn)
        };
        let nodes: Vec<usize> = (0..self.tree.nodes.len()).filter(in_arrow).collect();
        if nodes.is_empty() {
            return;
        }
        let rects = super::emit::absolute(self);
        for n in nodes {
            let parent = self.node(n).parent.unwrap_or(n);
            if let Some(room) = super::conn::text_room(self, parent, &rects) {
                self.arrows.insert(n, room);
            }
        }
    }

    /// The largest type size from the present one down that fits.
    fn fitting(&mut self, n: usize) -> f32 {
        let node = self.node(n);
        let font = self.font(n);
        let own = node.rules.iter().filter(|r| r.target.reach == Reach::Own);
        let floor = own
            .filter(|r| r.prop == PRIM || r.prop == SEC)
            .filter_map(|r| r.value.or(r.max))
            .fold(f32::INFINITY, f32::min);
        let height = self.st[n].rect[3];
        // What may grow has the room its parent has left.
        let most = node.parent.map_or(height, |p| {
            let room = self.st[p].rect[3];
            let down = matches!(self.node(p).param("linDir"), Some("fromT" | "fromB"));
            if down && self.node(p).alg == AlgKind::Lin {
                let kids = self.node(p).children.iter();
                height + (room - kids.map(|c| self.st[*c].rect[3]).sum::<f32>()).max(0.0)
            } else {
                room
            }
        });
        let fits = |this: &Self, size: f32| {
            let allowed = this.allowance(n, size, height).min(most);
            let allowed = allowed.min(this.most_tall(n)).max(height);
            this.fits(n, size, allowed)
        };
        if !floor.is_finite() || font <= floor || fits(self, font) {
            return font;
        }
        let (mut low, mut high) = (floor, font.ceil());
        while high - low > 1.0 {
            self.work += 20;
            let middle = ((low + high) / 2.0).round();
            if fits(self, middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
        low
    }
}

/// Whether a length the node sets itself goes by its children.
fn tells_by_children(node: &PNode<'_>) -> bool {
    node.constraints.iter().any(|c| {
        let below = c.reference.is_some_and(|(_, t)| t.reach != Reach::Own);
        c.target.reach == Reach::Own && below
    })
}

/// The text rectangle of a preset turned by `rot` that fills `rect` on the
/// page, as an upright box on the page.
pub fn outline_area(
    kind: &str,
    adjust: &[(i32, f32)],
    rect: [f32; 4],
    rot: f32,
    flip: [bool; 2],
) -> [f32; 4] {
    let [x, y, w, h] = rect;
    let swapped = (rot.rem_euclid(180.0) - 90.0).abs() < 45.0;
    let (lw, lh) = if swapped { (h, w) } else { (w, h) };
    let values = super::emit::adjustments(kind, adjust);
    let values: Vec<(&str, &str)> = values.iter().map(|(n, v)| (*n, v.as_str())).collect();
    let text = geometry::preset_outline(kind, &values, lw * PT_PER_MM, lh * PT_PER_MM).text;
    let [tx, ty, tw, th] = [text.x, text.y, text.width, text.height].map(|v| v / PT_PER_MM);
    let (dx, dy) = (tx + tw / 2.0 - lw / 2.0, ty + th / 2.0 - lh / 2.0);
    // An outline is mirrored before it is turned.
    let dx = if flip[0] { -dx } else { dx };
    let dy = if flip[1] { -dy } else { dy };
    let (sin, cos) = rot.to_radians().sin_cos();
    let cx = x + w / 2.0 + dx * cos - dy * sin;
    let cy = y + h / 2.0 + dx * sin + dy * cos;
    let (tw, th) = if swapped { (th, tw) } else { (tw, th) };
    [cx - tw / 2.0, cy - th / 2.0, tw, th]
}

/// Whether the words of `n` have bullets: it says so, or the shape beside it
/// that they go on does.
fn has_bullets(tree: &Tree<'_>, n: usize) -> bool {
    let node = &tree.nodes[n];
    let beside = node.parent.is_some_and(|p| {
        let mut others = tree.nodes[p].children.iter().map(|c| &tree.nodes[*c]);
        others.any(|other| other.vars.bullets && other.shows == node.shows)
    });
    node.vars.bullets || beside
}

/// Whether node `n` is where its words go: a text node, or a shape that no
/// text node beside it speaks for.
fn sets_text(tree: &Tree<'_>, n: usize) -> bool {
    let node = &tree.nodes[n];
    let first = node.shows.first();
    if first.is_none() || node.alg == AlgKind::Tx {
        return first.is_some();
    }
    let drawn = node.shape.as_ref().is_some_and(|s| s.kind.is_some());
    let spoken_for = node.parent.is_some_and(|p| {
        tree.nodes[p].children.iter().any(|c| {
            let other = &tree.nodes[*c];
            *c != n && other.alg == AlgKind::Tx && other.shows.first() == first
        })
    });
    drawn && node.children.is_empty() && !spoken_for
}
