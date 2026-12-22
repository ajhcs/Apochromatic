use super::solve::{BEG_PAD, END_PAD, H, Solver};
use super::tree::AlgKind;

/// The arrow a connector node draws in the space its parent gave it.
pub fn arrow(s: &Solver<'_, '_>, n: usize, rects: &[[f32; 4]]) -> (String, f32, [f32; 4]) {
    let [x, y, w, h] = rects[n];
    let begin = s.get(n, BEG_PAD).filter(|v| v.is_finite()).unwrap_or(0.0);
    let end = s.get(n, END_PAD).filter(|v| v.is_finite()).unwrap_or(0.0);
    let parent = s.tree.nodes[n].parent;
    let direction = parent
        .and_then(|p| s.tree.nodes[p].param("linDir"))
        .unwrap_or("fromL");
    let thick = s.get(n, H).filter(|v| v.is_finite()).unwrap_or(h);
    let _ = AlgKind::Conn;
    match direction {
        "fromT" | "fromB" => {
            let height = (h - begin - end).max(0.0);
            let width = thick.min(w);
            let name = if direction == "fromT" {
                "downArrow"
            } else {
                "upArrow"
            };
            (
                name.into(),
                0.0,
                [x + (w - width) / 2.0, y + begin, width, height],
            )
        }
        _ => {
            let width = (w - begin - end).max(0.0);
            let height = thick.min(h);
            let name = if direction == "fromR" {
                "leftArrow"
            } else {
                "rightArrow"
            };
            (
                name.into(),
                0.0,
                [x + begin, y + (h - height) / 2.0, width, height],
            )
        }
    }
}
