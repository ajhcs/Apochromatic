//! Sizes and places the layout nodes: constraints, rules and algorithms.

use super::algs;
use super::model::{Kind, Model};
use super::text::TextBody;
use super::tree::{AlgKind, Tree};
use crate::package::Node;

pub const PT_PER_MM: f32 = 72.0 / 25.4;
const MAX_WORK: usize = 60_000;

pub const W: usize = 0;
pub const H: usize = 1;
pub const L: usize = 2;
pub const T: usize = 3;
pub const R: usize = 4;
pub const B: usize = 5;
pub const CTR_X: usize = 6;
pub const CTR_Y: usize = 7;
pub const PRIM: usize = 17;
pub const SEC: usize = 18;
pub const SP: usize = 19;
pub const L_MARG: usize = 22;
pub const R_MARG: usize = 23;
pub const T_MARG: usize = 24;
pub const B_MARG: usize = 25;
pub const BEG_PAD: usize = 26;
pub const END_PAD: usize = 27;
pub const COUNT: usize = 40;

const NAMES: [&str; 40] = [
    "w",
    "h",
    "l",
    "t",
    "r",
    "b",
    "ctrX",
    "ctrY",
    "lOff",
    "tOff",
    "rOff",
    "bOff",
    "ctrXOff",
    "ctrYOff",
    "wOff",
    "hOff",
    "diam",
    "primFontSz",
    "secFontSz",
    "sp",
    "sibSp",
    "secSibSp",
    "lMarg",
    "rMarg",
    "tMarg",
    "bMarg",
    "begPad",
    "endPad",
    "bendDist",
    "connDist",
    "stemThick",
    "userA",
    "userB",
    "userC",
    "userD",
    "userE",
    "userF",
    "userG",
    "userH",
    "alignOff",
];

pub fn prop_index(name: &str) -> Option<usize> {
    NAMES.iter().position(|n| *n == name)
}

/// Measures laid-out text; the caller owns the fonts.
pub trait Measure {
    /// The height in points of the text body `xml` set at `size` points in
    /// `width` points, insets included.
    fn height(&self, xml: &str, size: f32, width: f32) -> f32;
}

#[derive(Clone)]
pub struct St {
    pub v: [f32; COUNT],
    pub x: f32,
    pub y: f32,
}

impl St {
    fn new() -> Self {
        Self {
            v: [f32::NAN; COUNT],
            x: 0.0,
            y: 0.0,
        }
    }
}

pub struct Solver<'a, 'm> {
    pub tree: &'m Tree<'a>,
    pub model: &'m Model<'a>,
    pub st: Vec<St>,
    pub body: Vec<Option<TextBody>>,
    /// Whether the node's own box is where its text is set.
    pub texts: Vec<bool>,
    measure: &'m dyn Measure,
    locked: Vec<bool>,
    pub overflow: bool,
    work: usize,
    pins: Vec<(usize, usize, f32)>,
}

type Equal = (usize, Vec<usize>);

fn number_of(text: &str) -> f32 {
    match text {
        "INF" => f32::INFINITY,
        other => other.parse().unwrap_or(f32::NAN),
    }
}

impl<'a, 'm> Solver<'a, 'm> {
    pub fn new(
        tree: &'m Tree<'a>,
        model: &'m Model<'a>,
        source: &str,
        measure: &'m dyn Measure,
    ) -> Self {
        let body = tree
            .nodes
            .iter()
            .map(|node| {
                if node.shows.is_empty() {
                    None
                } else {
                    TextBody::read(model, node, source)
                }
            })
            .collect();
        let body: Vec<Option<TextBody>> = body;
        let texts = (0..tree.nodes.len())
            .map(|n| {
                let node = &tree.nodes[n];
                if body[n].is_none() {
                    return false;
                }
                if node.alg == AlgKind::Tx {
                    return true;
                }
                // A shape that is not a text box shows its words itself only
                // when no text box beside it shows the same.
                let first = node.shows.first();
                !node.parent.is_some_and(|p| {
                    tree.nodes[p].children.iter().any(|c| {
                        *c != n
                            && tree.nodes[*c].alg == AlgKind::Tx
                            && tree.nodes[*c].shows.first() == first
                    })
                })
            })
            .collect();
        Self {
            tree,
            model,
            st: vec![St::new(); tree.nodes.len()],
            body,
            texts,
            measure,
            locked: vec![false; tree.nodes.len()],
            overflow: false,
            work: 0,
            pins: Vec::new(),
        }
    }

    pub fn run(&mut self, width: f32, height: f32) {
        self.st[0].v[W] = width;
        self.st[0].v[H] = height;
        self.layout(0);
    }

    pub fn get(&self, n: usize, prop: usize) -> Option<f32> {
        Some(self.st[n].v[prop])
            .filter(|v| !v.is_nan())
            .or_else(|| self.derived(n, prop))
    }

    /// A box edge or size that the others in its direction settle.
    fn derived(&self, n: usize, prop: usize) -> Option<f32> {
        let v = &self.st[n].v;
        let at = |p: usize| Some(v[p]).filter(|x| x.is_finite());
        let (start, end, size, center) = match prop {
            W | L | R | CTR_X => (L, R, W, CTR_X),
            H | T | B | CTR_Y => (T, B, H, CTR_Y),
            _ => return None,
        };
        match prop {
            p if p == size => Some(at(end)? - at(start)?)
                .or_else(|| Some((at(center)? - at(start)?) * 2.0))
                .or_else(|| Some((at(end)? - at(center)?) * 2.0)),
            p if p == start => at(end)
                .zip(at(size))
                .map(|(e, s)| e - s)
                .or_else(|| at(center).zip(at(size)).map(|(c, s)| c - s / 2.0)),
            p if p == end => at(start)
                .zip(at(size))
                .map(|(a, s)| a + s)
                .or_else(|| at(center).zip(at(size)).map(|(c, s)| c + s / 2.0)),
            _ => at(start)
                .zip(at(end))
                .map(|(a, b)| (a + b) / 2.0)
                .or_else(|| at(start).zip(at(size)).map(|(a, s)| a + s / 2.0)),
        }
    }

    pub fn size(&self, n: usize) -> (f32, f32) {
        (
            self.get(n, W).filter(|v| v.is_finite()).unwrap_or(0.0),
            self.get(n, H).filter(|v| v.is_finite()).unwrap_or(0.0),
        )
    }

    fn matches(&self, n: usize, name: Option<&str>, kind: Option<&str>) -> bool {
        let node = &self.tree.nodes[n];
        if name.is_some_and(|name| node.name != name) {
            return false;
        }
        match kind {
            None | Some("all") => true,
            Some("node") => matches!(self.model.kind(node.point), Kind::Node | Kind::Doc),
            Some("sibTrans") => self.model.kind(node.point) == Kind::SibTrans,
            Some("parTrans") => self.model.kind(node.point) == Kind::ParTrans,
            Some("asst") => self.model.kind(node.point) == Kind::Asst,
            Some("doc") => self.model.kind(node.point) == Kind::Doc,
            Some("nonAsst") => self.model.kind(node.point) != Kind::Asst,
            Some(_) => true,
        }
    }

    fn scope(&self, n: usize, scope: &str, name: Option<&str>, kind: Option<&str>) -> Vec<usize> {
        match scope {
            "ch" => self.tree.nodes[n]
                .children
                .iter()
                .copied()
                .filter(|c| self.matches(*c, name, kind))
                .collect(),
            "des" => {
                let mut found = Vec::new();
                let mut stack: Vec<usize> =
                    self.tree.nodes[n].children.iter().rev().copied().collect();
                while let Some(top) = stack.pop() {
                    if self.matches(top, name, kind) {
                        found.push(top);
                    }
                    stack.extend(self.tree.nodes[top].children.iter().rev());
                }
                found
            }
            _ => vec![n],
        }
    }

    /// Applies one constraint; `false` when it refers to what is not yet known.
    fn apply(&mut self, n: usize, c: Node<'a>, own: bool, reapply: bool) -> Option<Option<Equal>> {
        let scope = c.attribute("for").unwrap_or("self");
        if (scope == "self") != own {
            return Some(None);
        }
        let Some(prop) = c.attribute("type").and_then(prop_index) else {
            return Some(None);
        };
        let op = c.attribute("op").unwrap_or("none");
        let name = c.attribute("forName");
        let kind = c.attribute("ptType");
        let targets = self.scope(n, scope, name, kind);
        let reference = c.attribute("refType").filter(|r| *r != "none");
        if op == "equ" && reference.is_none() && c.attribute("val").is_none() {
            return Some(Some((prop, targets)));
        }
        let fonts = prop == PRIM || prop == SEC;
        let value = match reference {
            Some(kind_name) => {
                let ref_prop = prop_index(kind_name)?;
                let ref_scope = c.attribute("refFor").unwrap_or("self");
                let found = self.scope(
                    n,
                    ref_scope,
                    c.attribute("refForName"),
                    c.attribute("refPtType"),
                );
                let source = *found.first()?;
                let base = self.get(source, ref_prop)?;
                base * c.attribute("fact").map_or(1.0, number_of)
            }
            None => {
                if fonts && reapply {
                    return Some(None);
                }
                if c.attribute("val").is_none()
                    && c.attribute("type").is_some_and(|t| t.starts_with("user"))
                {
                    return Some(None);
                }
                c.attribute("val").map_or(0.0, number_of)
            }
        };
        if value.is_nan() {
            return Some(None);
        }
        for t in targets.iter().copied() {
            let slot = &mut self.st[t].v[prop];
            let have = *slot;
            *slot = match op {
                "gte" if !have.is_nan() => have.max(value),
                "lte" if !have.is_nan() => have.min(value),
                _ if fonts && reference.is_none() && !have.is_nan() => have.min(value),
                _ => value,
            };
        }
        Some((op == "equ").then_some((prop, targets)))
    }

    fn apply_all(&mut self, n: usize, own: bool, reapply: bool) -> Vec<Equal> {
        let list = self.tree.nodes[n].constraints.clone();
        let mut equal = Vec::new();
        let mut waiting = Vec::new();
        for c in list {
            match self.apply(n, c, own, reapply) {
                Some(Some(e)) => equal.push(e),
                Some(None) => {}
                None => waiting.push(c),
            }
        }
        for _ in 0..3 {
            if waiting.is_empty() {
                break;
            }
            let mut still = Vec::new();
            for c in waiting {
                if self.apply(n, c, own, reapply).is_none() {
                    still.push(c);
                }
            }
            waiting = still;
        }
        for (t, prop, value) in self.pins.clone() {
            if own == (t == n) {
                self.st[t].v[prop] = value;
            }
        }
        equal
    }

    /// The work budget ran out, so the sizes cannot be trusted.
    pub fn exhausted(&self) -> bool {
        self.work > MAX_WORK
    }

    pub fn layout(&mut self, n: usize) {
        self.work += 1;
        if self.work > MAX_WORK {
            self.overflow = false;
            return;
        }
        let groups = self.apply_all(n, false, false);
        self.run_fonts(n, &groups);
    }

    fn run_fonts(&mut self, n: usize, groups: &[Equal]) {
        let font_targets: Vec<usize> = groups
            .iter()
            .filter(|g| g.0 == PRIM)
            .flat_map(|g| g.1.iter().copied())
            .filter(|t| !self.body[*t].as_ref().is_some_and(|b| b.fixed))
            .collect();
        let mut font_targets = font_targets;
        for rule in self.tree.nodes[n].rules.clone() {
            let scope = rule.attribute("for").unwrap_or("self");
            if rule.attribute("type") == Some("primFontSz") && scope != "self" {
                let found = self.scope(
                    n,
                    scope,
                    rule.attribute("forName"),
                    rule.attribute("ptType"),
                );
                for t in found {
                    if !font_targets.contains(&t) && !self.body[t].as_ref().is_some_and(|b| b.fixed)
                    {
                        font_targets.push(t);
                    }
                }
            }
        }
        for t in &font_targets {
            self.apply_all(*t, true, false);
        }
        let floor = self.font_floor(n, &font_targets);
        let top = font_targets
            .iter()
            .filter_map(|t| self.get(*t, PRIM))
            .fold(f32::MIN, f32::max);
        if font_targets.is_empty() || floor.is_none() || top <= floor.unwrap_or(0.0) {
            self.layout_children(n);
            return;
        }
        let floor = floor.unwrap_or(5.0);
        let start: Vec<(usize, f32)> = font_targets
            .iter()
            .filter_map(|t| Some((*t, self.get(*t, PRIM)?)))
            .collect();
        let saved = self.overflow;
        let trial = |this: &mut Self, size: f32| -> bool {
            for (t, initial) in &start {
                this.st[*t].v[PRIM] = initial.min(size);
                this.locked[*t] = true;
            }
            this.overflow = false;
            this.apply_all(n, false, true);
            for (t, initial) in &start {
                this.st[*t].v[PRIM] = initial.min(size);
            }
            this.layout_children(n);
            !this.overflow
        };
        let mut best = floor;
        if trial(self, top) {
            best = top;
        } else {
            let (mut low, mut high) = (floor, top);
            while high - low > 0.5 && self.work < MAX_WORK {
                let mid = (low + high).round() / 2.0;
                let mid = mid.clamp(low + 0.5, high - 0.5);
                if trial(self, mid) {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            best = best.max(low);
            trial(self, best);
        }
        let fits = !self.overflow;
        for (t, _) in &start {
            self.locked[*t] = false;
        }
        self.overflow = saved || (!fits && best <= floor + 0.01);
    }

    /// The smallest size the rules allow, when they allow a smaller one.
    fn font_floor(&self, n: usize, targets: &[usize]) -> Option<f32> {
        let limit = |rule: &Node<'_>| -> Option<f32> {
            if rule.attribute("type") != Some("primFontSz") {
                return None;
            }
            rule.attribute("val")?.parse::<f32>().ok()
        };
        let mut found: Vec<f32> = self.tree.nodes[n]
            .rules
            .iter()
            .filter(|r| r.attribute("for").is_some_and(|f| f != "self"))
            .filter_map(limit)
            .collect();
        if found.is_empty() {
            found = targets
                .iter()
                .flat_map(|t| self.tree.nodes[*t].rules.iter().filter_map(limit))
                .collect();
        }
        found.into_iter().reduce(f32::max)
    }

    fn layout_children(&mut self, n: usize) {
        let kids = self.tree.nodes[n].children.clone();
        if kids.is_empty() {
            return;
        }
        let composite = self.tree.nodes[n].alg == AlgKind::Composite;
        for c in &kids {
            self.apply_all(*c, true, false);
        }
        if !composite {
            for c in &kids {
                self.grow(n, *c, true);
            }
        }
        algs::place(self, n, &kids);
        if composite {
            for c in &kids {
                self.grow(n, *c, false);
            }
        }
        for c in kids {
            self.layout(c);
        }
    }

    fn is_text(&self, c: usize) -> bool {
        self.texts[c]
    }

    /// Growth of a child to fit what it holds, where its rules allow.
    fn grow(&mut self, parent: usize, c: usize, default_size: bool) {
        let (pw, ph) = self.size(parent);
        let mut natural: Vec<usize> = Vec::new();
        if default_size {
            let line = self.tree.nodes[parent].alg == AlgKind::Lin;
            let horizontal = !matches!(
                self.tree.nodes[parent].param("linDir"),
                Some("fromT" | "fromB")
            );
            for (prop, space) in [(W, pw), (H, ph)] {
                if self.get(c, prop).is_none() {
                    self.st[c].v[prop] = space;
                    if line && (prop == W) == horizontal {
                        natural.push(prop);
                    }
                }
            }
        }
        let infinite_w = self.st[c].v[W].is_infinite();
        let infinite_h = self.st[c].v[H].is_infinite();
        if infinite_w {
            self.st[c].v[W] = pw;
        }
        if infinite_h {
            self.st[c].v[H] = ph;
        }
        if self.is_text(c) {
            self.fit_text(c);
        }
        if !natural.is_empty() {
            self.natural(c, &natural);
        }
        let grows = self.tree.nodes[c].rules.iter().any(|r| {
            r.attribute("for").is_none_or(|f| f == "self")
                && matches!(r.attribute("type"), Some("h" | "w"))
        });
        if (grows || infinite_h || infinite_w) && !self.tree.nodes[c].children.is_empty() {
            self.layout(c);
            let (right, bottom) = self.extent(c);
            let (w, h) = self.size(c);
            if infinite_w || grows && right > w {
                self.st[c].v[W] = right.max(if infinite_w { 0.0 } else { w });
            }
            if infinite_h || grows && bottom > h {
                self.st[c].v[H] = bottom.max(if infinite_h { 0.0 } else { h });
            }
        }
    }

    /// The size a node's content asks for, in the directions given.
    fn natural(&mut self, c: usize, props: &[usize]) {
        if self.tree.nodes[c].children.is_empty() {
            if props.contains(&H) && self.is_text(c) {
                let font = self.get(c, PRIM).filter(|f| f.is_finite()).unwrap_or(18.0);
                let w = self.size(c).0;
                self.st[c].v[H] = self.needed(c, font, w);
            } else {
                for p in props {
                    self.st[c].v[*p] = 0.0;
                }
            }
            return;
        }
        let saved = self.overflow;
        self.layout(c);
        self.overflow = saved;
        let (right, bottom) = self.extent(c);
        for p in props {
            self.st[c].v[*p] = if *p == W { right } else { bottom };
        }
    }

    /// How far down and right the children of `c` reach.
    pub fn extent(&self, c: usize) -> (f32, f32) {
        let mut right = 0.0f32;
        let mut bottom = 0.0f32;
        for k in &self.tree.nodes[c].children {
            let (w, h) = self.size(*k);
            right = right.max(self.st[*k].x + w);
            bottom = bottom.max(self.st[*k].y + h);
        }
        (right, bottom)
    }

    pub fn margin(&self, c: usize, which: usize, font: f32, w: f32, h: f32) -> f32 {
        for k in &self.tree.nodes[c].constraints {
            if k.attribute("type") != NAMES.get(which).copied()
                || k.attribute("for").is_some_and(|f| f != "self")
            {
                continue;
            }
            let reference = k.attribute("refType").filter(|r| *r != "none");
            let fact = k.attribute("fact").map_or(1.0, number_of);
            return match reference {
                Some("primFontSz") => font * fact,
                Some("w") => w * fact,
                Some("h") => h * fact,
                Some(other) => prop_index(other)
                    .and_then(|p| self.get(c, p))
                    .map_or(0.0, |v| v * fact),
                None => k.attribute("val").map_or(0.0, number_of).max(0.0),
            };
        }
        match self.get(c, which) {
            Some(v) if v.is_finite() => v,
            _ => font * 0.56,
        }
    }

    pub fn insets(&self, c: usize, font: f32) -> [f32; 4] {
        let (w, h) = self.size(c);
        [L_MARG, T_MARG, R_MARG, B_MARG].map(|m| self.margin(c, m, font, w, h))
    }

    fn needed(&self, c: usize, font: f32, w: f32) -> f32 {
        let Some(body) = &self.body[c] else {
            return 0.0;
        };
        let insets = self.insets(c, font);
        let xml = body.xml(None, insets, super::text::anchor_of(&self.tree.nodes[c]));
        self.measure.height(&xml, font, w * PT_PER_MM) / PT_PER_MM
    }

    /// Settles the size of a node's text, growing the node where its rules say.
    fn fit_text(&mut self, c: usize) {
        let (w, mut h) = self.size(c);
        if w <= 0.0 {
            return;
        }
        let mut font = self.get(c, PRIM).filter(|f| f.is_finite()).unwrap_or(18.0);
        let fixed = self.body[c].as_ref().is_some_and(|b| b.fixed);
        let locked = self.locked[c] || fixed;
        let fits = |this: &Self, font: f32, h: f32| this.needed(c, font, w) <= h + 0.2;
        let rules = self.tree.nodes[c].rules.clone();
        let mut ok = fits(self, font, h);
        for rule in rules {
            if ok {
                break;
            }
            if rule.attribute("for").is_some_and(|f| f != "self") {
                continue;
            }
            let limit = rule.attribute("val").map_or(f32::NAN, number_of);
            match rule.attribute("type") {
                Some("h") if !limit.is_nan() => {
                    let need = self.needed(c, font, w);
                    h = h.max(need.min(limit.max(h)));
                    ok = fits(self, font, h);
                }
                Some("primFontSz") if !locked && !limit.is_nan() => {
                    let mut size = font;
                    while size > limit && !fits(self, size, h) {
                        size = (size - 0.5).max(limit);
                    }
                    font = size;
                    ok = fits(self, font, h);
                }
                _ => {}
            }
        }
        if !ok && !fixed {
            self.overflow = true;
        }
        self.st[c].v[H] = h;
        self.st[c].v[PRIM] = font;
    }
}
