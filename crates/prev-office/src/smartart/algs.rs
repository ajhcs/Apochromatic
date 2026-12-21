//! The layout algorithms: where each kind puts its children.

use super::solve::{B, CTR_X, CTR_Y, H, L, R, SP, Solver, T, W};
use super::tree::AlgKind;

pub fn place(s: &mut Solver<'_, '_>, n: usize, kids: &[usize]) {
    match s.tree.nodes[n].alg {
        AlgKind::Lin => lin(s, n, kids),
        AlgKind::Snake => snake(s, n, kids),
        AlgKind::Cycle => cycle(s, n, kids),
        AlgKind::HierRoot | AlgKind::HierChild => super::hier::place(s, n, kids),
        AlgKind::Pyra => super::pyra::place(s, n, kids),
        _ => composite(s, n, kids),
    }
}

fn set(s: &mut Solver<'_, '_>, c: usize, x: f32, y: f32, w: f32, h: f32) {
    s.st[c].x = x;
    s.st[c].y = y;
    s.st[c].v[W] = w;
    s.st[c].v[H] = h;
}

fn finite(s: &Solver<'_, '_>, c: usize, prop: usize) -> Option<f32> {
    s.get(c, prop).filter(|v| v.is_finite())
}

pub fn composite(s: &mut Solver<'_, '_>, n: usize, kids: &[usize]) {
    let (pw, ph) = s.size(n);
    for &c in kids {
        let left = finite(s, c, L);
        let right = finite(s, c, R);
        let top = finite(s, c, T);
        let bottom = finite(s, c, B);
        let w = finite(s, c, W)
            .or_else(|| Some(right? - left?))
            .unwrap_or(pw)
            .max(0.0);
        let h = finite(s, c, H)
            .or_else(|| Some(bottom? - top?))
            .unwrap_or(ph)
            .max(0.0);
        let axis = |start: Option<f32>, end: Option<f32>, center: Option<f32>, size: f32| {
            start
                .or_else(|| Some(end? - size))
                .or_else(|| Some(center? - size / 2.0))
                .unwrap_or(0.0)
        };
        let x = axis(left, right, finite(s, c, CTR_X), w);
        let y = axis(top, bottom, finite(s, c, CTR_Y), h);
        set(s, c, x, y, w, h);
    }
}

fn align(value: Option<&str>, default: &'static str) -> f32 {
    match value.unwrap_or(default) {
        "l" | "t" | "none" => 0.0,
        "r" | "b" => 1.0,
        _ => 0.5,
    }
}

fn lin(s: &mut Solver<'_, '_>, n: usize, kids: &[usize]) {
    let node = &s.tree.nodes[n];
    let dir = node.param("linDir").unwrap_or("fromL");
    let horizontal = matches!(dir, "fromL" | "fromR");
    let reverse = matches!(dir, "fromR" | "fromB");
    let (group_main, group_cross, node_cross) = if horizontal {
        (
            align(node.param("horzAlign"), "ctr"),
            align(node.param("vertAlign"), "mid"),
            align(node.param("nodeVertAlign"), "mid"),
        )
    } else {
        (
            align(node.param("vertAlign"), "mid"),
            align(node.param("horzAlign"), "ctr"),
            align(node.param("nodeHorzAlign"), "ctr"),
        )
    };
    let (pw, ph) = s.size(n);
    let (avail_main, avail_cross) = if horizontal { (pw, ph) } else { (ph, pw) };
    let spacing = finite(s, n, SP).unwrap_or(0.0);
    let sizes: Vec<(f32, f32)> = kids
        .iter()
        .map(|c| {
            let (w, h) = s.size(*c);
            if horizontal { (w, h) } else { (h, w) }
        })
        .collect();
    let total: f32 =
        sizes.iter().map(|m| m.0).sum::<f32>() + spacing * kids.len().saturating_sub(1) as f32;
    let mut scale = 1.0f32;
    if total > 0.0 {
        scale = scale.min(avail_main / total);
    }
    if scale < 0.995 {
        s.overflow = true;
    }
    // A child that fills the cross direction keeps filling it; the others
    // shrink the same way along both.
    let cross_scale = |cross: f32| {
        if cross >= avail_cross * 0.99 {
            avail_cross / cross.max(1e-6)
        } else {
            scale
        }
        .min(1.0)
    };
    let widest = sizes
        .iter()
        .map(|m| m.1 * cross_scale(m.1))
        .fold(0.0, f32::max);
    let used = total * scale;
    let line_cross = widest;
    let start = (avail_main - used) * group_main;
    let line_start = (avail_cross - line_cross) * group_cross;
    let mut cursor = 0.0;
    for (i, &c) in kids.iter().enumerate() {
        let (main, cross) = sizes[i];
        let (main, cross) = (main * scale, cross * cross_scale(cross));
        let along = if reverse {
            start + used - cursor - main
        } else {
            start + cursor
        };
        let across = line_start + (line_cross - cross) * node_cross;
        cursor += main + spacing * scale;
        let (x, y, w, h) = if horizontal {
            (along, across, main, cross)
        } else {
            (across, along, cross, main)
        };
        set(s, c, x, y, w, h);
    }
}

fn snake(s: &mut Solver<'_, '_>, n: usize, kids: &[usize]) {
    let node = &s.tree.nodes[n];
    let by_column = node.param("flowDir") == Some("col");
    let dir = node.param("grDir").unwrap_or("tL");
    let (from_right, from_bottom) = (dir.ends_with('R'), dir.starts_with('b'));
    let items: Vec<usize> = kids
        .iter()
        .copied()
        .filter(|c| s.tree.nodes[*c].alg != AlgKind::Sp || s.tree.nodes[*c].shape.is_some())
        .collect();
    let items: Vec<usize> = items
        .into_iter()
        .filter(|c| s.tree.nodes[*c].alg != AlgKind::Sp)
        .collect();
    let count = items.len();
    if count == 0 {
        return;
    }
    let (pw, ph) = s.size(n);
    let (iw, ih) = items
        .iter()
        .map(|c| s.size(*c))
        .fold((0.0f32, 0.0f32), |a, b| (a.0.max(b.0), a.1.max(b.1)));
    if iw <= 0.0 || ih <= 0.0 {
        return;
    }
    let gap = finite(s, n, SP).unwrap_or(0.0);
    let mut best = (0.0f32, 1usize);
    for lines in 1..=count {
        let across = count.div_ceil(lines);
        let (cols, rows) = if by_column {
            (lines, across)
        } else {
            (across, lines)
        };
        let width = cols as f32 * iw + (cols - 1) as f32 * gap;
        let height = rows as f32 * ih + (rows - 1) as f32 * gap;
        let scale = (pw / width).min(ph / height).min(1.0);
        if scale > best.0 + 1e-4 {
            best = (scale, lines);
        }
    }
    let (scale, lines) = best;
    let across = count.div_ceil(lines);
    let (cols, rows) = if by_column {
        (lines, across)
    } else {
        (across, lines)
    };
    if scale < 0.995 {
        s.overflow = false;
    }
    let width = (cols as f32 * iw + (cols - 1) as f32 * gap) * scale;
    let height = (rows as f32 * ih + (rows - 1) as f32 * gap) * scale;
    let (ox, oy) = ((pw - width) / 2.0, (ph - height) / 2.0);
    for (i, &c) in items.iter().enumerate() {
        let (mut col, mut row) = if by_column {
            (i / across, i % across)
        } else {
            (i % across, i / across)
        };
        if from_right {
            col = cols - 1 - col;
        }
        if from_bottom {
            row = rows - 1 - row;
        }
        let x = ox + col as f32 * (iw + gap) * scale;
        let y = oy + row as f32 * (ih + gap) * scale;
        set(s, c, x, y, iw * scale, ih * scale);
    }
    for &c in kids {
        if !items.contains(&c) {
            set(s, c, 0.0, 0.0, 0.0, 0.0);
        }
    }
}

fn cycle(s: &mut Solver<'_, '_>, n: usize, kids: &[usize]) {
    let node = &s.tree.nodes[n];
    let start: f32 = node
        .param("stAng")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let span: f32 = node
        .param("spanAng")
        .and_then(|v| v.parse().ok())
        .unwrap_or(360.0);
    let centered = node.param("ctrShpMap") == Some("fNode");
    let items: Vec<usize> = kids
        .iter()
        .copied()
        .filter(|c| !matches!(s.tree.nodes[*c].alg, AlgKind::Sp | AlgKind::Conn))
        .collect();
    let (pw, ph) = s.size(n);
    let ring: Vec<usize> = if centered {
        items.iter().skip(1).copied().collect()
    } else {
        items.clone()
    };
    let count = ring.len().max(1);
    let (mw, mh) = items
        .iter()
        .map(|c| s.size(*c))
        .fold((0.0f32, 0.0f32), |a, b| (a.0.max(b.0), a.1.max(b.1)));
    let reach = |scale: f32| (pw.min(ph) - mw.max(mh) * scale) / 2.0;
    let mut scale = 1.0f32;
    // Shrink the nodes until the ring and they fit, and do not overlap.
    for _ in 0..40 {
        let radius = reach(scale);
        let chord = if count > 1 {
            2.0 * radius * (std::f32::consts::PI * span.abs() / 360.0 / count as f32).sin()
        } else {
            f32::MAX
        };
        if radius > 0.0 && mw.max(mh) * scale <= chord * 1.05 + 0.001 {
            break;
        }
        scale *= 0.95;
    }
    let radius = reach(scale).max(0.0);
    let (cx, cy) = (pw / 2.0, ph / 2.0);
    if centered && let Some(&first) = items.first() {
        let (w, h) = s.size(first);
        let (w, h) = (w * scale, h * scale);
        set(s, first, cx - w / 2.0, cy - h / 2.0, w, h);
    }
    let steps = if span.abs() >= 359.9 {
        count
    } else {
        count.saturating_sub(1).max(1)
    };
    for (i, &c) in ring.iter().enumerate() {
        let angle = (start + span * i as f32 / steps as f32).to_radians();
        let (w, h) = s.size(c);
        let (w, h) = (w * scale, h * scale);
        let (px, py) = (cx + radius * angle.sin(), cy - radius * angle.cos());
        set(s, c, px - w / 2.0, py - h / 2.0, w, h);
    }
    for &c in kids {
        if !items.contains(&c) {
            set(s, c, cx, cy, 0.0, 0.0);
        }
    }
}
