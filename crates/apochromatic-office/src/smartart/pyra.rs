//! Pyramids: levels that share one pair of slanting sides, with the notes
//! of each level beside it.

use super::constraint::*;
use super::solve::Solver;

/// Sets a box and what a slanted shape needs to follow the pyramid's side.
fn put(s: &mut Solver<'_, '_>, n: usize, rect: [f32; 4], adjust: Vec<(i32, f32)>) {
    s.apply(n, true);
    s.st[n].rect = rect;
    if !adjust.is_empty() {
        s.adjust.insert(n, adjust);
    }
}

pub fn place(s: &mut Solver<'_, '_>, n: usize, size: [f32; 2]) {
    let node = s.node(n);
    s.apply(n, false);
    let name = |param: &str, default: &'static str| node.param(param).unwrap_or(default);
    let level_name = name("pyraLvlNode", "level");
    let note_shape = name("pyraAcctBkgdNode", "acctBkgd");
    let note_text = name("pyraAcctTxNode", "acctTx");
    let named = |s: &Solver<'_, '_>, c: usize, want: &str| {
        let below = s.node(c).children.iter().copied();
        below.into_iter().find(|k| s.node(*k).name == want)
    };
    let weights: Vec<f32> = node
        .children
        .iter()
        .map(|c| named(s, *c, level_name).map_or(1.0, |l| s.node(l).tweak.scale[1]))
        .collect();
    let total: f32 = weights.iter().sum();
    if total <= 0.0 || size[0] <= 0.0 || size[1] <= 0.0 {
        return;
    }
    let ratio = s.stated(n, ACCENT).unwrap_or(0.0).clamp(0.0, 0.9);
    let base = size[0] * (1.0 - ratio);
    let before = node.param("pyraAcctPos") == Some("bef");
    let middle = if before {
        size[0] - base / 2.0
    } else {
        base / 2.0
    };
    let tip_down = node.param("linDir") == Some("fromT");
    // Half the pyramid's width at a height from the top.
    let half = |y: f32| {
        let share = (y / size[1]).clamp(0.0, 1.0);
        base / 2.0 * if tip_down { 1.0 - share } else { share }
    };
    let mut top = 0.0;
    for (&c, weight) in node.children.iter().zip(&weights) {
        let height = size[1] * weight / total;
        s.apply(c, true);
        s.apply(c, false);
        s.st[c].rect = [0.0, top, size[0], height];
        let (upper, lower) = (half(top), half(top + height));
        let wide = upper.max(lower);
        let slant = (upper - lower).abs();
        let level = [middle - wide, 0.0, wide * 2.0, height];
        let shorter = |w: f32| slant / w.min(height).max(1e-3);
        for &k in &s.node(c).children {
            let kid = s.node(k).name;
            if kid == level_name {
                put(s, k, level, vec![(1, shorter(level[2]))]);
            } else if kid == note_shape || kid == note_text {
                // The far side is upright, the near one follows the pyramid.
                let inner = upper.min(lower);
                let reach = if before {
                    [0.0, middle - inner]
                } else {
                    [middle + inner, size[0]]
                };
                let width = reach[1] - reach[0];
                if kid == note_text {
                    let inset = if before { 0.0 } else { slant };
                    let rect = [reach[0] + inset, 0.0, width - slant, height];
                    put(s, k, rect, Vec::new());
                } else {
                    let slope = shorter(width);
                    let sides = if before { [0.0, slope] } else { [slope, 0.0] };
                    put(
                        s,
                        k,
                        [reach[0], 0.0, width, height],
                        vec![(1, sides[0]), (2, sides[1])],
                    );
                }
            } else {
                let share = s
                    .node(c)
                    .constraints
                    .iter()
                    .find(|r| r.prop == W && r.target.name == Some(kid))
                    .and_then(|r| r.factor)
                    .unwrap_or(1.0);
                let width = level[2] * share.clamp(0.05, 1.0);
                put(s, k, [middle - width / 2.0, 0.0, width, height], Vec::new());
            }
        }
        top += height;
    }
}
