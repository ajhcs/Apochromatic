//! The layout algorithms: where each kind puts its children.
//!
//! `place` sets the children's rectangles from their present sizes. When
//! those are too much for the room it shrinks the children's multipliers and
//! says so, and is called again once the constraints have followed.

use super::constraint::*;
use super::solve::Solver;
use super::tree::{AlgKind, PNode};

/// Below this, what is over is rounding.
const SLACK: f32 = 0.998;

/// Where the children's room starts in a node of this size, and how large it
/// is: a composite may ask for a shape of its own (`ar`).
pub fn room(node: &PNode<'_>, size: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let ratio = node
        .param("ar")
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| *v > 0.0 && node.alg == AlgKind::Composite);
    let Some(ratio) = ratio else {
        return ([0.0; 2], size);
    };
    let width = size[0].min(size[1] * ratio);
    let inner = [width, width / ratio];
    let share = [
        align(node.param("horzAlign"), "ctr"),
        align(node.param("vertAlign"), "mid"),
    ];
    (
        [0, 1].map(|a| (size[a] - inner[a]) * share[a]),
        inner,
    )
}

pub fn place(
    s: &mut Solver<'_, '_>,
    n: usize,
    kids: &[usize],
    size: [f32; 2],
    open: [bool; 2],
) -> bool {
    match s.node(n).alg {
        AlgKind::Lin => lin(s, n, kids, size, open),
        AlgKind::Snake => snake(s, n, kids, size),
        AlgKind::Cycle => super::cycle::place(s, n, kids, size),
        _ => {
            composite(s, n, kids, size, open);
            false
        }
    }
}

fn composite(
    s: &mut Solver<'_, '_>,
    n: usize,
    kids: &[usize],
    size: [f32; 2],
    open: [bool; 2],
) {
    let node = s.node(n);
    let (offset, _) = room(node, size);
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    // Whether some child says nothing of where it goes in a direction.
    let mut loose = [false; 2];
    for &c in kids {
        let mut rect = [0.0f32; 4];
        for (axis, places) in [[L, R, CTR_X], [T, B, CTR_Y]].into_iter().enumerate() {
            let length = s.length(c, axis).unwrap_or(0.0).max(0.0);
            let start = s.length(c, places[0]).unwrap_or(0.0);
            // The author's scale leaves the middle of a part where it was.
            let scale = s.node(c).tweak.scale[axis].max(1e-3);
            let extra = length - length / scale;
            let held = |p: usize| s.stated(c, p).is_some();
            let back = match (held(places[0]), held(places[1])) {
                (true, _) => extra / 2.0,
                (false, true) => -extra / 2.0,
                _ => 0.0,
            };
            rect[axis] = start + offset[axis] - back;
            rect[axis + 2] = length;
            let drawn = s.node(c).shape.is_some() || !s.node(c).children.is_empty();
            if drawn {
                loose[axis] |= places.iter().all(|p| s.stated(c, *p).is_none());
                low[axis] = low[axis].min(rect[axis]);
                high[axis] = high[axis].max(rect[axis] + length);
            }
        }
        s.st[c].rect = rect;
    }
    // What the children cover is centered, when that is asked for or a child
    // leaves its place open.
    for (axis, name) in ["horzAlign", "vertAlign"].into_iter().enumerate() {
        let asked = match node.param(name) {
            Some("ctr" | "mid") => true,
            Some(_) => false,
            None => loose[axis] && node.param("ar").is_none(),
        };
        if asked && !open[axis] && low[axis] < high[axis] {
            let shift = (size[axis] - low[axis] - high[axis]) / 2.0;
            for &c in kids {
                s.st[c].rect[axis] += shift;
            }
        }
    }
}

pub fn align(value: Option<&str>, default: &'static str) -> f32 {
    match value.unwrap_or(default) {
        "l" | "t" | "none" => 0.0,
        "r" | "b" => 1.0,
        _ => 0.5,
    }
}

fn lin(
    s: &mut Solver<'_, '_>,
    n: usize,
    kids: &[usize],
    size: [f32; 2],
    open: [bool; 2],
) -> bool {
    let node = s.node(n);
    let dir = node.param("linDir").unwrap_or("fromL");
    let main = usize::from(matches!(dir, "fromT" | "fromB"));
    let cross = 1 - main;
    let backward = matches!(dir, "fromR" | "fromB");
    let groups = ["horzAlign", "vertAlign"];
    let single = ["nodeHorzAlign", "nodeVertAlign"];
    // A line without a wish of its own goes where the lines around it align.
    let around = |axis: usize| {
        let parent = node.parent.map(|p| s.node(p));
        let line = parent.filter(|p| p.alg == AlgKind::Lin)?;
        line.param(single[axis])
    };
    let share = align(node.param(groups[main]).or(around(main)), "ctr");
    let group = align(node.param(groups[cross]).or(around(cross)), "ctr");
    let each = align(node.param(single[cross]), "ctr");
    let sizes: Vec<[f32; 2]> = kids.iter().map(|c| s.size(*c)).collect();
    let total: f32 = sizes.iter().map(|z| z[main]).sum();
    let mut shrunk = false;
    if !open[main] && total > 0.0 && size[main] / total < SLACK {
        let gives = s.yielding(n, kids, main);
        let some = sizes.iter().zip(&gives).filter(|(_, gives)| **gives);
        let flexible: f32 = some.map(|(z, _)| z[main]).sum();
        let left = (size[main] - (total - flexible)) / flexible.max(1e-6);
        let (gives, by) = if left > 0.01 {
            (gives, left)
        } else {
            (vec![true; kids.len()], size[main] / total)
        };
        for (&c, _) in kids.iter().zip(&gives).filter(|(_, gives)| **gives) {
            s.shrink(c, main, by);
            s.squeezed |= s.st[c].textual && main == 1;
        }
        shrunk = true;
    }
    // Those may yet follow from the shorter lengths, so they wait.
    let shrunk_main = shrunk;
    for (&c, z) in kids.iter().zip(&sizes) {
        // What the author made wider than the line stays so.
        let wide = z[cross] / s.node(c).tweak.scale[cross].max(1.0);
        if !shrunk_main && !open[cross] && wide > 0.0 && size[cross] / wide < SLACK {
            s.shrink(c, cross, size[cross] / wide);
            s.squeezed |= s.st[c].textual && cross == 1;
            shrunk = true;
        }
    }
    let sizes: Vec<[f32; 2]> = kids.iter().map(|c| s.size(*c)).collect();
    let total: f32 = sizes.iter().map(|z| z[main]).sum();
    let widest = sizes.iter().map(|z| z[cross]).fold(0.0, f32::max);
    let start = if open[main] {
        0.0
    } else {
        (size[main] - total) * share
    };
    let line = if open[cross] {
        0.0
    } else {
        (size[cross] - widest) * group
    };
    let mut cursor = 0.0;
    for (&c, z) in kids.iter().zip(&sizes) {
        let at = if backward {
            start + total - cursor - z[main]
        } else {
            start + cursor
        };
        cursor += z[main];
        let rect = &mut s.st[c].rect;
        rect[main] = at;
        rect[cross] = line + (widest - z[cross]) * each;
        rect[2] = z[0].max(0.0);
        rect[3] = z[1].max(0.0);
    }
    shrunk
}

/// A child of a snake, and the space that follows it.
struct Step {
    node: usize,
    size: [f32; 2],
    space: f32,
}

/// Lines the steps fall into at this many a line: how long each is, how
/// thick, and how thick all are together.
fn lines_of(steps: &[Step], count: usize, along: usize, gap: f32) -> (Vec<[f32; 2]>, [f32; 2]) {
    let mut lines = Vec::new();
    for line in steps.chunks(count) {
        let spaces: f32 = line.iter().map(|s| s.space).sum();
        let last = line.last().map_or(0.0, |s| s.space);
        let long: f32 = line.iter().map(|s| s.size[along]).sum::<f32>() + spaces - last;
        let thick = line.iter().map(|s| s.size[1 - along]).fold(0.0, f32::max);
        lines.push([long, thick]);
    }
    let long = lines.iter().map(|l| l[0]).fold(0.0, f32::max);
    let thick: f32 = lines.iter().map(|l| l[1]).sum();
    let all = [long, thick + gap * lines.len().saturating_sub(1) as f32];
    (lines, all)
}

fn snake(s: &mut Solver<'_, '_>, n: usize, kids: &[usize], size: [f32; 2]) -> bool {
    let node = s.node(n);
    let along = usize::from(node.param("flowDir") == Some("col"));
    let corner = node.param("grDir").unwrap_or("tL");
    let mirrored = [corner.ends_with('R'), corner.starts_with('b')];
    let back_and_forth = node.param("contDir") == Some("revDir");
    let centered = node.param("off") == Some("ctr");
    let gap = s.stated(n, SP).unwrap_or(0.0);
    let mut steps: Vec<Step> = Vec::new();
    for &c in kids {
        s.st[c].rect = [0.0; 4];
        if matches!(s.node(c).alg, AlgKind::Sp | AlgKind::Conn) {
            if let Some(step) = steps.last_mut() {
                step.space = s.size(c)[0].max(0.0);
            }
        } else {
            steps.push(Step {
                node: c,
                size: s.size(c),
                space: gap,
            });
        }
    }
    if steps.is_empty() {
        return false;
    }
    let scale_of = |count: usize| {
        let (_, all) = lines_of(&steps, count, along, gap);
        let room = [size[along], size[1 - along]];
        (room[0] / all[0].max(1e-6)).min(room[1] / all[1].max(1e-6))
    };
    // The widest lines of those that leave the children largest.
    let mut best = (0.0f32, 1usize);
    for count in (1..=steps.len()).rev().take(400) {
        let scale = scale_of(count).min(1.0);
        if scale > best.0 * 1.001 {
            best = (scale, count);
        }
    }
    let (scale, count) = best;
    if scale < SLACK {
        for &c in kids {
            s.scale(c, scale);
        }
        return true;
    }
    let (lines, all) = lines_of(&steps, count, along, gap);
    let start = [
        (size[along] - all[0]) / 2.0,
        (size[1 - along] - all[1]) / 2.0,
    ];
    let mut thick = start[1];
    for (at, (line, [long, high])) in steps.chunks(count).zip(&lines).enumerate() {
        let full = line.len() == count || !centered;
        let mut cursor = start[0] + if full { 0.0 } else { (all[0] - long) / 2.0 };
        for step in line {
            let mut place = [0.0; 2];
            place[along] = if back_and_forth && at % 2 == 1 {
                2.0 * start[0] + all[0] - cursor - step.size[along]
            } else {
                cursor
            };
            place[1 - along] = thick + (high - step.size[1 - along]) / 2.0;
            for axis in 0..2 {
                if mirrored[axis] {
                    place[axis] = size[axis] - place[axis] - step.size[axis];
                }
            }
            s.st[step.node].rect = [place[0], place[1], step.size[0], step.size[1]];
            cursor += step.size[along] + step.space;
        }
        thick += high + gap;
    }
    false
}
