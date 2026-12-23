//! Connectors: the arrow or line a connector node draws between two others.

use super::constraint::*;
use super::model::Kind;
use super::solve::Solver;
use super::tree::AlgKind;

pub enum Drawn {
    /// A block arrow: outline name, place and turn.
    Arrow(&'static str, [f32; 4], f32),
    /// An arrow bent round a circle: outline name, place, adjustments.
    Ring(&'static str, [f32; 4], Vec<(i32, f32)>),
    Line(Line),
}

/// The stem and head of a block arrow, unless the definition says more.
pub const STEM_AND_HEAD: [(i32, f32); 2] = [(1, 0.6), (2, 0.5)];

pub struct Line {
    pub points: Vec<[f32; 2]>,
    /// Goes around this point rather than straight.
    pub around: Option<[f32; 2]>,
    pub arrows: [bool; 2],
}

fn center(r: [f32; 4]) -> [f32; 2] {
    [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0]
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The node a connector leaves from (`end` 0) or goes to (1).
fn end_node(s: &Solver<'_, '_>, n: usize, end: usize) -> Option<usize> {
    let node = s.node(n);
    let model = s.model;
    let owner = model.owner[node.point];
    let points = owner.and_then(|owner| {
        if model.kind(node.point) == Kind::ParTrans {
            return Some([model.parent[owner]?, owner]);
        }
        let list = &model.children[model.parent[owner]?];
        let at = list.iter().position(|p| *p == owner)?;
        Some([owner, list[(at + 1) % list.len()]])
    });
    let named = node.param(["srcNode", "dstNode"][end]);
    let near = |fits: &dyn Fn(usize) -> bool| {
        let found = (0..s.tree.nodes.len()).filter(|i| fits(*i));
        found.min_by_key(|i| i.abs_diff(n))
    };
    if let (Some(name), Some(points)) = (named, points) {
        let found = near(&|i| s.node(i).name == name && s.node(i).point == points[end]);
        if found.is_some() {
            return found;
        }
    }
    if let Some(found) = named.and_then(|name| near(&|i| s.node(i).name == name)) {
        return Some(found);
    }
    let parent = node.parent?;
    let list = &s.node(parent).children;
    let at = list.iter().position(|c| *c == n)?;
    let solid = |c: &&usize| !matches!(s.node(**c).alg, AlgKind::Conn | AlgKind::Sp);
    if s.node(parent).alg == AlgKind::HierChild {
        if end == 1 {
            return list[at..].iter().find(solid).map(|c| box_of(s, *c));
        }
        return s.node(parent).parent.map(|r| box_of(s, r));
    }
    let hub = s.node(parent).param("ctrShpMap") == Some("fNode");
    if hub && model.kind(node.point) == Kind::ParTrans {
        // Spokes run from the middle to the next around it.
        return if end == 0 {
            list.iter().find(solid).copied()
        } else {
            list[at..].iter().find(solid).copied()
        };
    }
    if end == 0 {
        list[..at].iter().rev().find(solid).copied()
    } else {
        let after = list[at..].iter().find(solid);
        after.or_else(|| list.iter().find(solid)).copied()
    }
}

/// The box a tree root stands for.
fn box_of(s: &Solver<'_, '_>, mut n: usize) -> usize {
    for _ in 0..8 {
        if !matches!(s.node(n).alg, AlgKind::HierRoot | AlgKind::HierChild) {
            break;
        }
        let solid = |c: &&usize| !matches!(s.node(**c).alg, AlgKind::Conn | AlgKind::Sp);
        match s.node(n).children.iter().find(solid) {
            Some(c) => n = *c,
            None => break,
        }
    }
    n
}

/// What is drawn for a node: itself, or the shapes in it.
fn outline(s: &Solver<'_, '_>, n: usize, rects: &[[f32; 4]]) -> ([f32; 4], bool) {
    let shown = |i: usize| s.node(i).shape.as_ref().and_then(|p| p.kind).is_some();
    let round = |i: usize| {
        let kind = s.node(i).shape.as_ref().and_then(|p| p.kind);
        kind == Some("ellipse")
    };
    if shown(n) || s.node(n).children.is_empty() {
        return (rects[n], round(n));
    }
    let node = s.node(n);
    let first = (n + 1..node.end).find(|i| shown(*i) && rects[*i][2] > 0.0);
    if s.node(n).tweak.scale == [1.0; 2] && first.is_some_and(|f| rects[f][2] < rects[n][2] * 0.7) {
        return (rects[n], false);
    }
    first.map_or((rects[n], false), |f| (rects[f], round(f)))
}

/// Where a line from the center of a box towards `to` leaves it.
fn leave(rect: [f32; 4], round: bool, to: [f32; 2]) -> [f32; 2] {
    let from = center(rect);
    let d = [to[0] - from[0], to[1] - from[1]];
    let half = [rect[2] / 2.0, rect[3] / 2.0];
    let share = |a: usize| d[a].abs() / half[a].max(1e-3);
    let across = if round {
        share(0).hypot(share(1))
    } else {
        share(0).max(share(1))
    };
    let t = if across > 0.0 {
        (1.0 / across).min(1.0)
    } else {
        0.0
    };
    [from[0] + d[0] * t, from[1] + d[1] * t]
}

/// The point of a box a definition names, and the way out from there.
fn port(rect: [f32; 4], name: &str) -> Option<([f32; 2], [f32; 2])> {
    let [x, y, w, h] = rect;
    let (l, c, r) = (x, x + w / 2.0, x + w);
    let (t, m, b) = (y, y + h / 2.0, y + h);
    Some(match name {
        "bCtr" => ([c, b], [0.0, 1.0]),
        "tCtr" => ([c, t], [0.0, -1.0]),
        "midL" => ([l, m], [-1.0, 0.0]),
        "midR" => ([r, m], [1.0, 0.0]),
        "bL" => ([l, b], [0.0, 1.0]),
        "bR" => ([r, b], [0.0, 1.0]),
        "tL" => ([l, t], [0.0, -1.0]),
        "tR" => ([r, t], [0.0, -1.0]),
        "ctr" => ([c, m], [0.0, 0.0]),
        _ => return None,
    })
}

/// Both ends of a connector, and the ways it leaves and arrives.
fn ends(s: &Solver<'_, '_>, n: usize, rects: &[[f32; 4]]) -> Option<[([f32; 2], [f32; 2]); 2]> {
    let node = s.node(n);
    let boxes = [end_node(s, n, 0)?, end_node(s, n, 1)?].map(|i| outline(s, i, rects));
    let names = ["begPts", "endPts"].map(|p| node.param(p).unwrap_or("auto"));
    let ports = |end: usize| -> Vec<([f32; 2], [f32; 2])> {
        let (rect, round) = boxes[end];
        let radial = names[end] == "radial";
        let listed: Vec<_> = names[end]
            .split_whitespace()
            .filter_map(|name| port(rect, name))
            .collect();
        if listed.is_empty() {
            let to = center(boxes[1 - end].0);
            vec![(leave(rect, round || radial, to), [0.0; 2])]
        } else {
            listed
        }
    };
    let (from, to) = (ports(0), ports(1));
    let pairs = from.iter().flat_map(|a| to.iter().map(move |b| [*a, *b]));
    pairs.min_by(|a, b| distance(a[0].0, a[1].0).total_cmp(&distance(b[0].0, b[1].0)))
}

/// The space a connector leaves at an end of a gap of `dist`.
fn pad(s: &Solver<'_, '_>, n: usize, prop: usize, dist: f32) -> f32 {
    let own = s
        .node(n)
        .constraints
        .iter()
        .rfind(|c| c.prop == prop && c.reference.is_some_and(|r| r.0 == CONN_DIST));
    match own {
        Some(c) => dist * c.factor.unwrap_or(1.0),
        None => s.stated(n, prop).unwrap_or(0.0),
    }
}

pub fn drawn(s: &Solver<'_, '_>, n: usize, rects: &[[f32; 4]]) -> Option<Drawn> {
    let node = s.node(n);
    let [(from, out), (to, into)] = ends(s, n, rects)?;
    let dist = distance(from, to);
    let whole_turn = s.stated(n, DIAM).is_some_and(|d| d.abs() > 0.1);
    if !dist.is_finite() || dist < 0.01 && !whole_turn {
        return None;
    }
    let way = [0, 1].map(|a| (to[a] - from[a]) / dist.max(1e-3));
    let (begin, end) = (pad(s, n, BEG_PAD, dist), pad(s, n, END_PAD, dist));
    let length = dist - begin - end;
    let arrows = [
        node.param("begSty").is_some_and(|v| v != "noArr"),
        node.param("endSty") != Some("noArr"),
    ];
    let route = node.param("connRout").unwrap_or("stra");
    if node.param("dim") == Some("1D") {
        let a = [from[0] + way[0] * begin, from[1] + way[1] * begin];
        let b = [to[0] - way[0] * end, to[1] - way[1] * end];
        let ring = node.parent.filter(|p| s.node(*p).alg == AlgKind::Cycle);
        let around = ring
            .filter(|_| route.to_ascii_lowercase().contains("curve"))
            .map(|p| center(rects[p]));
        let points = if route == "bend" {
            bent(s, n, [(from, out), (to, into)])
        } else {
            vec![a, b]
        };
        return Some(Drawn::Line(Line {
            points,
            around,
            arrows,
        }));
    }
    if route.to_ascii_lowercase().contains("curve")
        && let Some(ring) = ring(s, n, [from, to], arrows, rects)
    {
        return Some(ring);
    }
    if length <= 0.0 {
        return None;
    }
    let size = s.size(n);
    let thick = if size[1] > 0.0 { size[1] } else { length * 0.6 };
    let middle = begin + length / 2.0;
    let at = [from[0] + way[0] * middle, from[1] + way[1] * middle];
    let kind = match arrows {
        [true, true] => "leftRightArrow",
        [true, false] => "leftArrow",
        [false, true] => "rightArrow",
        _ => "rect",
    };
    let rect = [at[0] - length / 2.0, at[1] - thick / 2.0, length, thick];
    Some(Drawn::Arrow(kind, rect, way[1].atan2(way[0]).to_degrees()))
}

/// The arrow round the circle whose width `diam` states: with the clock where
/// that is positive. On a cycle it follows the ring.
fn ring(
    s: &Solver<'_, '_>,
    n: usize,
    ends: [[f32; 2]; 2],
    arrows: [bool; 2],
    rects: &[[f32; 4]],
) -> Option<Drawn> {
    let stated = s.stated(n, DIAM).filter(|d| d.abs() > 0.1);
    let cycle = s
        .node(n)
        .parent
        .filter(|p| s.node(*p).alg == AlgKind::Cycle);
    let [mut from, mut to] = ends;
    let (middle, radius, mut clockwise) = match (stated, cycle) {
        (Some(diam), None) => {
            let half = distance(from, to) / 2.0;
            let radius = (diam.abs() / 2.0).max(half);
            let clockwise = diam > 0.0;
            let up = (radius * radius - half * half).max(0.0).sqrt();
            let up = if clockwise { up } else { -up };
            let along = half.max(1e-3) * 2.0;
            let way = [(to[0] - from[0]) / along, (to[1] - from[1]) / along];
            let center = if half < 0.01 {
                [from[0], from[1] + radius]
            } else {
                let mid = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
                [mid[0] - way[1] * up, mid[1] + way[0] * up]
            };
            (center, radius, clockwise)
        }
        (_, Some(parent)) => {
            let center = center(rects[parent]);
            let turn = (from[0] - center[0]) * (to[1] - center[1])
                - (from[1] - center[1]) * (to[0] - center[0]);
            (center, distance(center, from), turn >= 0.0)
        }
        _ => return None,
    };
    if arrows == [true, false] {
        (from, to) = (to, from);
        clockwise = !clockwise;
    }
    let thick = Some(s.size(n)[1])
        .filter(|h| *h > 0.0)
        .unwrap_or(radius * 0.2);
    let around = |p: [f32; 2]| (p[1] - middle[1]).atan2(p[0] - middle[0]).to_degrees();
    let head = (0.5 * thick / radius.max(0.1)).to_degrees();
    let sign = if clockwise { 1.0 } else { -1.0 };
    let pads = [BEG_PAD, END_PAD].map(|p| s.stated(n, p).unwrap_or(0.0).max(0.0));
    let pads = pads.map(|p| (p / radius.max(0.1)).to_degrees() * sign);
    let mut angles = [around(from) + pads[0], around(to) - pads[1] - head * sign];
    if distance(from, to) < 0.01 {
        angles[1] -= sign;
    }
    let side = radius * 2.0 + 1.3 * thick;
    if !side.is_finite() || side <= 0.0 {
        return None;
    }
    let name = if clockwise {
        "circularArrow"
    } else {
        "leftCircularArrow"
    };
    let adjust = vec![
        (1, 0.6 * thick / side),
        (2, head),
        (3, angles[1].rem_euclid(360.0)),
        (4, angles[0].rem_euclid(360.0)),
        (5, 0.7 * thick / side),
    ];
    let rect = [middle[0] - side / 2.0, middle[1] - side / 2.0, side, side];
    Some(Drawn::Ring(name, rect, adjust))
}

/// The width and height words have in the arrow a connector draws, for the
/// text node within it.
pub fn text_room(s: &Solver<'_, '_>, n: usize, rects: &[[f32; 4]]) -> Option<[f32; 2]> {
    let Drawn::Arrow(name, rect, rot) = drawn(s, n, rects)? else {
        return None;
    };
    let [_, _, w, h] = arrow_words(name, rect, rot);
    Some([w, h])
}

/// Where words go in a block arrow, whatever its direction.
pub fn arrow_words(name: &str, rect: [f32; 4], rot: f32) -> [f32; 4] {
    let [x, y, w, h] = rect;
    let tall = (rot.rem_euclid(180.0) - 90.0).abs() < 45.0;
    let (pw, ph) = if tall { (h, w) } else { (w, h) };
    let upright = [x + (w - pw) / 2.0, y + (h - ph) / 2.0, pw, ph];
    super::solve::outline_area(name, &STEM_AND_HEAD, upright, rot, [false; 2])
}

/// A line of level and upright parts between two ports.
fn bent(s: &Solver<'_, '_>, n: usize, ends: [([f32; 2], [f32; 2]); 2]) -> Vec<[f32; 2]> {
    let [(a, out), (b, into)] = ends;
    let upright = |way: [f32; 2]| way[1] != 0.0;
    if (a[0] - b[0]).abs() < 0.05 || (a[1] - b[1]).abs() < 0.05 {
        return vec![a, b];
    }
    if upright(out) != upright(into) {
        // One corner, straight out of the first and into the second.
        let corner = if upright(out) {
            [a[0], b[1]]
        } else {
            [b[0], a[1]]
        };
        return vec![a, corner, b];
    }
    let axis = usize::from(upright(out));
    let gap = b[axis] - a[axis];
    let from_end = s.stated(n, BEND_DIST).filter(|v| *v > 0.0);
    let turn = match (s.node(n).param("bendPt"), from_end) {
        (Some("end"), Some(by)) => b[axis] - by.min(gap.abs()) * gap.signum(),
        (Some("beg"), Some(by)) => a[axis] + by.min(gap.abs()) * gap.signum(),
        _ => a[axis] + gap / 2.0,
    };
    let corner = |p: [f32; 2]| {
        let mut out = p;
        out[axis] = turn;
        out
    };
    vec![a, corner(a), corner(b), b]
}
