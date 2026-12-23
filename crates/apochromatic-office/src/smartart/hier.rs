//! Trees: a root with its children beside or below it, and theirs.
//!
//! A whole tree is set out at its natural size, packed so that neighbouring
//! branches keep their distance level by level, and then scaled to the room.

use super::constraint::*;
use super::model::Kind;
use super::solve::Solver;
use super::tree::AlgKind;

/// Boxes set out relative to each other.
#[derive(Default)]
struct Block {
    items: Vec<Item>,
    /// The first and the last of the roots in `items`.
    ends: Option<[[f32; 4]; 2]>,
}

struct Item {
    node: usize,
    rect: [f32; 4],
}

impl Block {
    fn shift(&mut self, axis: usize, by: f32) {
        for item in &mut self.items {
            item.rect[axis] += by;
        }
        for end in self.ends.iter_mut().flatten() {
            end[axis] += by;
        }
    }

    /// Swaps low for high in one direction.
    fn mirror(&mut self, axis: usize) {
        for item in &mut self.items {
            item.rect[axis] = -item.rect[axis] - item.rect[axis + 2];
        }
        for end in self.ends.iter_mut().flatten() {
            end[axis] = -end[axis] - end[axis + 2];
        }
    }

    fn span(&self, axis: usize) -> [f32; 2] {
        self.items
            .iter()
            .fold([f32::INFINITY, f32::NEG_INFINITY], |[low, high], item| {
                let start = item.rect[axis];
                [low.min(start), high.max(start + item.rect[axis + 2])]
            })
    }

    /// Halfway from the near edge of the first root to the far one of the
    /// last.
    fn middle(&self, axis: usize) -> f32 {
        let [low, high] = self.root_edges(axis);
        (low + high) / 2.0
    }

    fn root_edges(&self, axis: usize) -> [f32; 2] {
        self.ends.map_or([0.0; 2], |[a, b]| {
            [
                a[axis].min(b[axis]),
                (a[axis] + a[axis + 2]).max(b[axis] + b[axis + 2]),
            ]
        })
    }

    fn take(&mut self, other: Self) {
        self.items.extend(other.items);
    }
}

fn is_tree(s: &Solver<'_, '_>, n: usize) -> bool {
    matches!(s.node(n).alg, AlgKind::HierRoot | AlgKind::HierChild)
}

fn is_space(s: &Solver<'_, '_>, n: usize) -> bool {
    let node = s.node(n);
    node.alg == AlgKind::Conn
        || node.alg == AlgKind::Sp && node.shape.as_ref().is_none_or(|p| p.kind.is_none())
}

/// Applies the constraints of the tree from the top down.
fn constrain(s: &mut Solver<'_, '_>, n: usize, size: [f32; 2]) {
    // Its own spacing may go by the boxes below.
    s.apply(n, false);
    s.apply(n, true);
    s.apply(n, false);
    let mut at = n + 1;
    while at < s.node(n).end {
        s.st[at].inner = size;
        s.apply(at, true);
        if is_tree(s, at) {
            s.apply(at, false);
            at += 1;
        } else {
            at = s.node(at).end;
        }
    }
}

pub fn place(s: &mut Solver<'_, '_>, n: usize, size: [f32; 2]) {
    constrain(s, n, size);
    let mut block = block_of(s, n, 0);
    if block.items.is_empty() {
        return;
    }
    // Moves the author made count for the room the tree takes.
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for item in &block.items {
        let moved = moved(s, item.node);
        for axis in 0..2 {
            let start = item.rect[axis] + moved[axis];
            low[axis] = low[axis].min(start);
            high[axis] = high[axis].max(start + item.rect[axis + 2]);
        }
    }
    let scale = (0..2)
        .map(|a| size[a] / (high[a] - low[a]).max(1e-3))
        .fold(1.0, f32::min);
    if scale < 0.999 {
        for &c in &s.node(n).children {
            s.scale(c, scale);
        }
        constrain(s, n, size);
    }
    for below in n + 1..s.node(n).end {
        s.st[below].rect = [0.0, 0.0, size[0], size[1]];
    }
    for axis in 0..2 {
        let start = (size[axis] - (high[axis] - low[axis]) * scale) / 2.0;
        for item in &mut block.items {
            item.rect[axis] = start + (item.rect[axis] - low[axis]) * scale;
            item.rect[axis + 2] *= scale;
        }
    }
    for item in block.items {
        let own = own_size(s, item.node);
        s.st[item.node].rect = [item.rect[0], item.rect[1], own[0], own[1]];
        if s.resized(item.node) {
            s.layout_covered(item.node, own);
        } else {
            s.layout(item.node, own, [false; 2]);
        }
    }
}

/// The size of a box before the author's scale of what is in it.
fn own_size(s: &Solver<'_, '_>, n: usize) -> [f32; 2] {
    let size = s.size(n);
    if s.texts[n] || s.node(n).children.is_empty() {
        size
    } else {
        let scale = s.node(n).tweak.scale;
        [0, 1].map(|a| size[a] / scale[a])
    }
}

/// How far the author moved a box or what is in it.
fn moved(s: &Solver<'_, '_>, n: usize) -> [f32; 2] {
    let shift = |n: usize| s.node(n).tweak.moved(s.size(n));
    let children = s.node(n).children.iter().map(|c| shift(*c));
    std::iter::once(shift(n))
        .chain(children)
        .max_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])))
        .unwrap_or_default()
}

fn box_of(s: &mut Solver<'_, '_>, n: usize) -> Block {
    let mut size = own_size(s, n);
    if s.resized(n)
        && let Some([_, _, w, h]) = s.covered(n, size)
    {
        size = [w, h];
    }
    let rect = [0.0, 0.0, size[0], size[1]];
    Block {
        items: vec![Item { node: n, rect }],
        ends: Some([rect, rect]),
    }
}

fn block_of(s: &mut Solver<'_, '_>, n: usize, depth: u32) -> Block {
    if depth > 40 {
        return Block::default();
    }
    match s.node(n).alg {
        AlgKind::HierRoot => root(s, n, depth),
        AlgKind::HierChild => children(s, n, depth),
        _ => box_of(s, n),
    }
}

/// A root and the blocks of children that belong to it.
fn root(s: &mut Solver<'_, '_>, n: usize, depth: u32) -> Block {
    let node = s.node(n);
    let mut block = Block::default();
    let mut parts = Vec::new();
    for &c in &node.children {
        if s.node(c).alg == AlgKind::HierChild {
            let assists = s
                .node(c)
                .children
                .iter()
                .any(|k| is_tree(s, *k) && s.model.kind(s.node(*k).point) == Kind::Asst);
            parts.push((c, assists));
        } else if block.items.is_empty() && !is_space(s, c) {
            block = box_of(s, c);
        }
    }
    // Assistants sit between their manager and the rest.
    parts.sort_by_key(|(_, assists)| !assists);
    let place = node.param("hierAlign").unwrap_or("tCtrCh");
    let (side, rest) = place.split_at_checked(1).unwrap_or(("t", "CtrCh"));
    let grow = usize::from(matches!(side, "t" | "b"));
    let cross = 1 - grow;
    let Some([root, _]) = block.ends else {
        // Without a box of its own the children stand for it.
        for (c, _) in parts {
            block = block_of(s, c, depth + 1);
        }
        return block;
    };
    let space = s.stated(n, SP).unwrap_or(0.0);
    let offset = s.stated(n, ALIGN_OFF).unwrap_or(0.0) * root[cross + 2];
    let mut end = root[grow + 2];
    for (c, assists) in parts {
        let mut part = block_of(s, c, depth + 1);
        if part.items.is_empty() {
            continue;
        }
        let [low, high] = part.span(cross);
        let by = match rest {
            _ if assists => root[cross + 2] / 2.0 - part.middle(cross),
            "L" | "T" => offset - part.root_edges(cross)[0],
            "R" | "B" => root[cross + 2] - offset - part.root_edges(cross)[1],
            "CtrDes" => root[cross + 2] / 2.0 - (low + high) / 2.0,
            _ => root[cross + 2] / 2.0 - part.middle(cross),
        };
        part.shift(cross, by);
        part.shift(grow, end + space - part.span(grow)[0]);
        if matches!(side, "b" | "r") {
            // Set out as if downwards; what faces the root stays nearest.
            let [from, to] = part.span(grow);
            part.mirror(grow);
            part.shift(grow, from + to);
        }
        end = part.span(grow)[1];
        block.take(part);
    }
    if matches!(side, "b" | "r") {
        block.mirror(grow);
    }
    block
}

fn children(s: &mut Solver<'_, '_>, n: usize, depth: u32) -> Block {
    let node = s.node(n);
    let mut parts: Vec<Block> = Vec::new();
    for &c in &node.children {
        if !is_space(s, c) {
            let part = block_of(s, c, depth + 1);
            if !part.items.is_empty() {
                parts.push(part);
            }
        }
    }
    let dir = node.param("linDir").unwrap_or("fromL");
    let along = usize::from(matches!(dir, "fromT" | "fromB"));
    let gap = s.stated(n, SIB_SP).unwrap_or(0.0);
    let align = node.param("chAlign").unwrap_or("");
    if node.param("secLinDir").is_some() {
        let second = s.stated(n, SEC_SIB_SP).unwrap_or(gap);
        return pairs(parts, 1 - along, gap, second, dir == "fromR");
    }
    if matches!(dir, "fromR" | "fromB") {
        parts.reverse();
    }
    row(parts, along, gap, matches!(align, "r" | "b"))
}

/// One block after the other, each as close to those before as `gap` lets it.
fn row(parts: Vec<Block>, along: usize, gap: f32, far: bool) -> Block {
    let cross = 1 - along;
    let mut out = Block::default();
    for mut part in parts {
        let edges = part.root_edges(cross);
        part.shift(cross, if far { -edges[1] } else { -edges[0] });
        let mut by = f32::NEG_INFINITY;
        for new in &part.items {
            for old in &out.items {
                let level = |r: &[f32; 4]| [r[cross], r[cross] + r[cross + 2]];
                let ([a, b], [c, d]) = (level(&old.rect), level(&new.rect));
                if a < d - 0.01 && c < b - 0.01 {
                    let edge = old.rect[along] + old.rect[along + 2] + gap;
                    by = by.max(edge - new.rect[along]);
                }
            }
        }
        if by.is_finite() {
            part.shift(along, by);
        }
        if let Some([first, _]) = out.ends
            && let Some([_, last]) = part.ends
        {
            out.ends = Some([first, last]);
        } else {
            out.ends = part.ends;
        }
        out.take(part);
    }
    out
}

/// Two columns either side of a stem, filled row by row.
fn pairs(parts: Vec<Block>, down: usize, gap: f32, second: f32, reversed: bool) -> Block {
    let cross = 1 - down;
    let mut out = Block::default();
    let mut top = 0.0;
    let mut lowest = 0.0f32;
    for (i, mut part) in parts.into_iter().enumerate() {
        if i % 2 == 0 {
            top = lowest + if i == 0 { 0.0 } else { second };
        }
        let [low, high] = part.span(cross);
        let before = (i % 2 == 0) != reversed;
        part.shift(
            cross,
            if before {
                -gap / 2.0 - high
            } else {
                gap / 2.0 - low
            },
        );
        part.shift(down, top - part.span(down)[0]);
        lowest = lowest.max(part.span(down)[1]);
        out.take(part);
    }
    // The stem itself is what the root is centered on.
    let mut stem = [0.0; 4];
    stem[down + 2] = lowest;
    out.ends = Some([stem, stem]);
    out
}
