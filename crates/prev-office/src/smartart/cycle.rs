//! Children around a circle, with the first in the middle if asked for.

use super::constraint::*;
use super::solve::Solver;
use super::tree::AlgKind;

pub fn place(s: &mut Solver<'_, '_>, n: usize, kids: &[usize], size: [f32; 2]) -> bool {
    let node = s.node(n);
    let number = |name: &str, default: f32| -> f32 {
        let stated = node.param(name).and_then(|v| v.parse::<f32>().ok());
        stated.filter(|v| v.is_finite()).unwrap_or(default)
    };
    let (start, span) = (number("stAng", 0.0), number("spanAng", 360.0));
    let turns = node.param("rotPath") == Some("alongPath");
    let mut ring: Vec<usize> = kids
        .iter()
        .copied()
        .filter(|c| !matches!(s.node(*c).alg, AlgKind::Sp | AlgKind::Conn))
        .collect();
    for &c in kids {
        s.st[c].rect = [size[0] / 2.0, size[1] / 2.0, 0.0, 0.0];
    }
    let middle = (node.param("ctrShpMap") == Some("fNode") && !ring.is_empty())
        .then(|| ring.remove(0));
    if ring.is_empty() && middle.is_none() {
        return false;
    }
    let count = ring.len();
    let whole = span.abs() >= 359.9;
    let steps = if whole {
        count.max(1)
    } else {
        count.saturating_sub(1).max(1)
    };
    let step = span / steps as f32;
    // The author's scale changes how large a node is drawn, not the ring.
    let scales: Vec<[f32; 2]> = ring.iter().map(|c| s.node(*c).tweak.scale).collect();
    let plain = |(c, scale): (&usize, &[f32; 2])| {
        let size = s.size(*c);
        [size[0] / scale[0], size[1] / scale[1]]
    };
    let sizes: Vec<[f32; 2]> = ring.iter().zip(&scales).map(plain).collect();
    let wide = sizes.iter().map(|z| z[0].max(z[1])).fold(0.0, f32::max);
    let gap = s.stated(n, SIB_SP).unwrap_or(0.0);
    let mut radius = s.stated(n, DIAM).unwrap_or(0.0).abs() / 2.0;
    if count > 1 {
        let half = (step.to_radians() / 2.0).sin().abs().max(0.01);
        let mut least = (wide + gap) / 2.0 / half;
        if turns {
            // Turned with the ring, neighbors meet at their inner corners.
            let slope = (step.to_radians() / 2.0).tan().abs().max(0.01);
            least = (wide + wide / slope) / 2.0 + gap / 2.0 / half;
        }
        radius = radius.max(least);
    }
    let center = middle.map_or([0.0; 2], |m| s.size(m));
    if middle.is_some() {
        let space = s.stated(n, SP).unwrap_or(0.0);
        radius = radius.max((center[0].max(center[1]) + wide) / 2.0 + space);
    }
    let places: Vec<[f32; 2]> = (0..count)
        .map(|i| {
            let (sin, cos) = (start + step * i as f32).to_radians().sin_cos();
            [radius * sin, -radius * cos]
        })
        .collect();
    // The ring and its middle, as one block, fill the room.
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for axis in 0..2 {
        let half = center[axis] / 2.0;
        if middle.is_some() {
            (low[axis], high[axis]) = (-half, half);
        }
        for (place, z) in places.iter().zip(&sizes) {
            low[axis] = low[axis].min(place[axis] - z[axis] / 2.0);
            high[axis] = high[axis].max(place[axis] + z[axis] / 2.0);
        }
    }
    let scale = (0..2)
        .map(|a| size[a] / (high[a] - low[a]).max(1e-6))
        .fold(1.0, f32::min);
    if scale < 0.998 {
        for &c in kids {
            s.scale(c, scale);
        }
    }
    let origin = [0, 1].map(|a| (size[a] - (high[a] - low[a]) * scale) / 2.0 - low[a] * scale);
    let mut put = |c: usize, at: [f32; 2], z: [f32; 2]| {
        let z = z.map(|v| v * scale);
        let [x, y] = [0, 1].map(|a| origin[a] + at[a] * scale - z[a] / 2.0);
        s.st[c].rect = [x, y, z[0], z[1]];
    };
    if let Some(m) = middle {
        put(m, [0.0; 2], center);
    }
    for (i, &c) in ring.iter().enumerate() {
        put(c, places[i], [0, 1].map(|a| sizes[i][a] * scales[i][a]));
    }
    if turns {
        for (i, &c) in ring.iter().enumerate() {
            s.turn[c] = start + step * i as f32;
        }
    }
    // Lengths that follow from the shrunken ones settle in one more pass.
    scale < 0.998 && s.node(n).children.iter().any(|c| s.st[*c].textual)
}
