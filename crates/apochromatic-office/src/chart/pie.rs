//! Pie and doughnut charts: slices from the first slice angle, round the
//! circle clockwise, one ring per series for doughnuts.

use crate::chart::model::{Kind, LabelSide, Plot};
use crate::chart::series::{label_font, label_for};
use crate::chart::sheet::{Ctx, Look, Sheet, contrast, shaded};
use crate::types::{Color, Path, Point, Rect, Segment};

pub fn layout(ctx: &Ctx<'_>, area: Rect, sheet: &mut Sheet) {
    let chart = ctx.chart;
    let Some(plot) = chart
        .plots
        .iter()
        .find(|p| matches!(p.kind, Kind::Pie | Kind::Doughnut))
    else {
        return;
    };
    let rings: Vec<usize> = if plot.kind == Kind::Doughnut {
        (0..plot.series.len().min(12)).collect()
    } else {
        (0..plot.series.len().min(1)).collect()
    };
    if rings.is_empty() {
        return;
    }
    let space = match chart.plot_layout {
        Some(m) if m.inner => match (m.x, m.y, m.width, m.height) {
            (Some(x), Some(y), Some(w), Some(h)) if w > 0.05 && h > 0.05 => Rect {
                x: x * ctx.width,
                y: y * ctx.height,
                width: w * ctx.width,
                height: h * ctx.height,
            },
            _ => area,
        },
        _ => area,
    };
    let outside = plot.series.iter().any(|s| {
        s.labels.as_ref().or(plot.labels.as_ref()).is_some_and(|l| {
            l.shows_anything() && matches!(l.side, Some(LabelSide::OutsideEnd | LabelSide::BestFit))
        })
    });
    let margin = if outside { 26.0 } else { 6.0 };
    let tilt = plot.tilt.map(Tilt::new);
    let radius = match &tilt {
        Some(tilt) => {
            let high = (space.height / 2.0 - margin) / (tilt.squash + tilt.wall / 2.0);
            high.min(space.width / 2.0 - margin)
        }
        None => space.width.min(space.height) / 2.0 - margin,
    }
    .max(10.0);
    let (cx, cy) = (space.x + space.width / 2.0, space.y + space.height / 2.0);
    let explosion = plot
        .series
        .iter()
        .flat_map(|s| std::iter::once(s.explosion).chain(s.explosions.values().copied()))
        .fold(0.0f32, f32::max)
        .clamp(0.0, 100.0);
    let radius = radius / (1.0 + explosion / 100.0);
    let hole = if plot.kind == Kind::Doughnut {
        radius * (plot.hole / 100.0).clamp(0.1, 0.9)
    } else {
        0.0
    };
    let width = (radius - hole) / rings.len() as f32;
    if let crate::chart::model::Spec::Color(color) = chart.plot_fill {
        sheet.rect(space, color);
    }
    let mut pending = Vec::new();
    for (ring, &index) in rings.iter().enumerate() {
        let inner = hole + ring as f32 * width;
        let geometry = Ring {
            center: (cx, cy),
            inner,
            outer: inner + width,
            tilt,
        };
        slices(ctx, sheet, plot, index, &geometry, &mut pending);
    }
    for (text, font, x, middle, anchor) in pending {
        ctx.label(sheet, &text, &font, x, middle, anchor);
    }
}

struct Ring {
    center: (f32, f32),
    inner: f32,
    outer: f32,
    tilt: Option<Tilt>,
}

/// A round slab leaning back: a circle seen as an ellipse, over a wall.
#[derive(Clone, Copy)]
struct Tilt {
    /// The height of the ellipse, as a share of its width.
    squash: f32,
    /// The height of the wall, as a share of the radius.
    wall: f32,
}

impl Tilt {
    fn new(degrees: f32) -> Self {
        // Flatter than this nothing of the top is left to read.
        let (sin, cos) = degrees.clamp(10.0, 90.0).to_radians().sin_cos();
        Self {
            squash: sin,
            wall: 0.22 * cos,
        }
    }
}

struct Slab {
    origin: (f32, f32),
    from: f32,
    to: f32,
    look: Look,
}

/// Draws the slices of a leaning pie, the ones at the back first: a slice
/// pulled out shows its cut sides, and may hide what is behind it.
fn slabs(sheet: &mut Sheet, ring: &Ring, tilt: Tilt, mut slabs: Vec<Slab>, exploded: bool) {
    let drop = ring.outer * tilt.wall;
    let lean = |path: Path, down: f32| {
        let top = ring.center.1 - drop / 2.0;
        let to_page = |p: Point| Point {
            x: p.x,
            y: top + (p.y - ring.center.1) * tilt.squash + down,
        };
        Path(
            path.0
                .into_iter()
                .map(|step| match step {
                    Segment::Move(p) => Segment::Move(to_page(p)),
                    Segment::Line(p) => Segment::Line(to_page(p)),
                    Segment::Curve(a, b, p) => Segment::Curve(to_page(a), to_page(b), to_page(p)),
                    Segment::Close => Segment::Close,
                })
                .collect(),
        )
    };
    if exploded {
        let height = |slab: &Slab| ((slab.from + slab.to) / 2.0).to_radians().cos();
        slabs.sort_by(|a, b| height(b).total_cmp(&height(a)));
    }
    let walls = |sheet: &mut Sheet, slab: &Slab| {
        let Some(color) = slab.look.fill else {
            return;
        };
        let mut faces = Vec::new();
        if exploded {
            for (angle, seen) in [
                (slab.from, -slab.from.to_radians().sin()),
                (slab.to, slab.to.to_radians().sin()),
            ] {
                if seen > 0.0 {
                    let (cx, cy) = slab.origin;
                    let edge = point(slab.origin, ring.outer, angle);
                    faces.push(vec![
                        Segment::Move(Point { x: cx, y: cy }),
                        Segment::Line(edge),
                    ]);
                }
            }
        }
        // The wall shows on the near half, which a slice may reach twice.
        for near in [90.0, 450.0] {
            let (from, to) = (slab.from.max(near), slab.to.min(near + 180.0));
            if from < to {
                let mut edge = vec![Segment::Move(point(slab.origin, ring.outer, from))];
                arc(&mut edge, slab.origin, ring.outer, from, to);
                faces.push(edge);
            }
        }
        for face in faces {
            let mut side = lean(Path(face.clone()), 0.0);
            side.0.extend(backwards(&lean(Path(face), drop)));
            side.0.push(Segment::Close);
            sheet.fill(side, shaded(color, 0.65));
        }
    };
    let top = |sheet: &mut Sheet, slab: &Slab| {
        let path = slice_path(slab.origin, ring.inner, ring.outer, slab.from, slab.to);
        let path = lean(path, 0.0);
        if let Some(color) = slab.look.fill {
            sheet.fill_look(path.clone(), &slab.look, color);
        }
        if let Some(line) = &slab.look.line {
            sheet.stroke(path, line);
        }
    };
    if exploded {
        for slab in &slabs {
            walls(sheet, slab);
            top(sheet, slab);
        }
    } else {
        slabs.iter().for_each(|slab| walls(sheet, slab));
        slabs.iter().for_each(|slab| top(sheet, slab));
    }
}

/// An open path from its end to its start, to go on from another one.
fn backwards(path: &Path) -> Vec<Segment> {
    let end = |step: &Segment| match step {
        Segment::Move(p) | Segment::Line(p) | Segment::Curve(_, _, p) => Some(*p),
        Segment::Close => None,
    };
    let mut out = Vec::with_capacity(path.0.len());
    out.extend(path.0.last().and_then(end).map(Segment::Line));
    for pair in path.0.windows(2).rev() {
        let [before, step] = pair else { continue };
        let Some(to) = end(before) else { continue };
        out.push(match step {
            Segment::Curve(a, b, _) => Segment::Curve(*b, *a, to),
            _ => Segment::Line(to),
        });
    }
    out
}

fn slices(
    ctx: &Ctx<'_>,
    sheet: &mut Sheet,
    plot: &Plot,
    index: usize,
    ring: &Ring,
    pending: &mut Vec<(String, crate::chart::sheet::Font, f32, f32, f32)>,
) {
    let series = &plot.series[index];
    let values: Vec<f64> = series
        .values
        .iter()
        .map(|v| if v.is_finite() { v.abs() } else { 0.0 })
        .collect();
    let total: f64 = values.iter().sum();
    if total.is_nan() || total <= 0.0 {
        return;
    }
    let (cx, cy) = ring.center;
    let mut leaning = Vec::new();
    let mut exploded = false;
    let mut start = plot.first_angle.rem_euclid(360.0);
    for (i, value) in values.iter().enumerate().take(2000) {
        let sweep = (360.0 * value / total) as f32;
        if sweep <= 0.0 {
            continue;
        }
        let end = start + sweep;
        let middle = (start + end) / 2.0;
        let explode = series
            .explosions
            .get(&i)
            .copied()
            .unwrap_or(series.explosion)
            .clamp(0.0, 100.0);
        let offset = ring.outer * explode / 100.0;
        let (dx, dy) = (
            middle.to_radians().sin() * offset,
            -middle.to_radians().cos() * offset,
        );
        let origin = (cx + dx, cy + dy);
        let look = ctx.look(plot, series, index, Some(i));
        if ring.tilt.is_some() {
            exploded |= explode > 0.0;
            leaning.push(Slab {
                origin,
                from: start,
                to: end,
                look: look.clone(),
            });
        } else {
            let path = slice_path(origin, ring.inner, ring.outer, start, end);
            if let Some(color) = look.fill {
                sheet.fill_look(path.clone(), &look, color);
            }
            if let Some(line) = &look.line {
                sheet.stroke(path, line);
            }
        }
        let share = value / total;
        if let Some((text, labels)) =
            label_for(&ctx.chart.categories, plot, series, i, *value, Some(share))
        {
            let (mut font, own_color) = label_font(ctx, &labels);
            let side = match labels.side {
                Some(LabelSide::BestFit) | None => {
                    if sweep >= 25.0 {
                        LabelSide::Center
                    } else {
                        LabelSide::OutsideEnd
                    }
                }
                Some(side) => side,
            };
            let rad = middle.to_radians();
            let (sin, cos) = (rad.sin(), rad.cos());
            let inside = !matches!(side, LabelSide::OutsideEnd);
            let reach = match side {
                LabelSide::InsideEnd => ring.outer * 0.86,
                LabelSide::OutsideEnd => ring.outer + 5.0,
                _ if ring.inner > 0.0 => (ring.inner + ring.outer) / 2.0,
                _ => ring.outer * 0.62,
            };
            let (x, mut y) = (origin.0 + sin * reach, origin.1 - cos * reach);
            if let Some(tilt) = ring.tilt {
                let drop = ring.outer * tilt.wall;
                // Below the pie a name also clears the wall.
                let down = if inside || cos > 0.0 { -0.5 } else { 0.5 };
                y = cy + (y - cy) * tilt.squash + drop * down;
            }
            if inside && !own_color {
                font.color = contrast(look.fill.unwrap_or(Color::WHITE));
            }
            let (anchor, middle_y) = if inside {
                (0.5, y)
            } else {
                let anchor = if sin > 0.25 {
                    0.0
                } else if sin < -0.25 {
                    1.0
                } else {
                    0.5
                };
                (anchor, y - cos * font.size * 0.55)
            };
            pending.push((text, font, x, middle_y, anchor));
        }
        start = end;
    }
    if let Some(tilt) = ring.tilt {
        slabs(sheet, ring, tilt, leaning, exploded);
    }
}

fn point(center: (f32, f32), radius: f32, angle: f32) -> Point {
    let rad = angle.to_radians();
    Point {
        x: center.0 + radius * rad.sin(),
        y: center.1 - radius * rad.cos(),
    }
}

/// Curves along a circle from `from` to `to` degrees, clockwise from the top
/// when `to` is the larger, as segments of at most a quarter turn.
pub fn arc(segments: &mut Vec<Segment>, center: (f32, f32), radius: f32, from: f32, to: f32) {
    let parts = ((to - from).abs() / 90.0).ceil().max(1.0) as usize;
    let step = (to - from) / parts as f32;
    for k in 0..parts {
        let a = from + step * k as f32;
        let b = a + step;
        let (ra, rb) = (a.to_radians(), b.to_radians());
        let reach = 4.0 / 3.0 * ((rb - ra) / 4.0).tan() * radius;
        let (p0, p3) = (point(center, radius, a), point(center, radius, b));
        let c1 = Point {
            x: p0.x + reach * ra.cos(),
            y: p0.y + reach * ra.sin(),
        };
        let c2 = Point {
            x: p3.x - reach * rb.cos(),
            y: p3.y - reach * rb.sin(),
        };
        segments.push(Segment::Curve(c1, c2, p3));
    }
}

fn slice_path(center: (f32, f32), inner: f32, outer: f32, from: f32, to: f32) -> Path {
    let mut segments = Vec::new();
    if inner <= 0.5 {
        segments.push(Segment::Move(Point {
            x: center.0,
            y: center.1,
        }));
        if to - from < 359.99 {
            segments.push(Segment::Line(point(center, outer, from)));
        } else {
            segments.clear();
            segments.push(Segment::Move(point(center, outer, from)));
        }
        arc(&mut segments, center, outer, from, to);
    } else {
        segments.push(Segment::Move(point(center, outer, from)));
        arc(&mut segments, center, outer, from, to);
        segments.push(Segment::Line(point(center, inner, to)));
        arc(&mut segments, center, inner, to, from);
    }
    segments.push(Segment::Close);
    Path(segments)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::layout::layout;
    use crate::chart::layout::tests::{Half, chart_of, series, texts};
    use crate::chart::sheet::Prim;

    fn endpoints(path: &Path) -> Vec<Point> {
        path.0
            .iter()
            .filter_map(|s| match s {
                Segment::Move(p) | Segment::Line(p) | Segment::Curve(_, _, p) => Some(*p),
                Segment::Close => None,
            })
            .collect()
    }

    #[test]
    fn arcs_stay_on_the_circle() {
        let mut segments = Vec::new();
        arc(&mut segments, (10.0, 10.0), 5.0, 30.0, 300.0);
        for point in endpoints(&Path(segments)) {
            let distance = ((point.x - 10.0).powi(2) + (point.y - 10.0).powi(2)).sqrt();
            assert!((distance - 5.0).abs() < 1e-3);
        }
    }

    #[test]
    fn slices_start_at_the_top_and_go_clockwise() {
        let path = slice_path((0.0, 0.0), 0.0, 10.0, 0.0, 90.0);
        let ends = endpoints(&path);
        // Centre, top, then the right-hand end.
        assert!((ends[1].x).abs() < 1e-4 && (ends[1].y + 10.0).abs() < 1e-4);
        let last = ends[ends.len() - 1];
        assert!((last.x - 10.0).abs() < 1e-3 && last.y.abs() < 1e-3);
    }

    fn pie(extra: &str) -> crate::chart::model::Chart {
        let plot = format!(
            r#"<c:pieChart><c:varyColors val="1"/>{}{extra}</c:pieChart>"#,
            series(0, "Share", &[1.0, 1.0, 2.0])
        );
        chart_of(&plot, "")
    }

    #[test]
    fn a_pie_has_a_slice_per_value_and_labels_that_sum_to_all() {
        let chart = pie(r#"<c:dLbls><c:showVal val="0"/><c:showPercent val="1"/></c:dLbls>"#);
        let prims = layout(&chart, 300.0, 300.0, &Half);
        let slices = prims
            .iter()
            .filter(|p| matches!(p, Prim::Fill { .. }))
            .count();
        assert_eq!(slices, 3);
        let words = texts(&prims);
        assert!(
            words.contains(&"50%".to_string()) && words.contains(&"25%".to_string()),
            "{words:?}"
        );
    }

    #[test]
    fn a_leaning_pie_is_flatter_and_shows_its_wall_in_front() {
        let plot = format!(
            r#"<c:pie3DChart><c:varyColors val="1"/>{}</c:pie3DChart>"#,
            series(0, "Share", &[1.0, 1.0, 2.0])
        );
        let prims = layout(&chart_of(&plot, ""), 300.0, 300.0, &Half);
        let paths: Vec<Vec<Point>> = prims
            .iter()
            .filter_map(|p| match p {
                Prim::Fill { path, .. } => Some(endpoints(path)),
                _ => None,
            })
            .collect();
        // The first quarter lies at the back, so two walls and three tops.
        assert_eq!(paths.len(), 5);
        let all = || paths.iter().flatten();
        let span = |of: fn(&Point) -> f32| {
            let most = all().map(of).fold(f32::NEG_INFINITY, f32::max);
            most - all().map(of).fold(f32::INFINITY, f32::min)
        };
        assert!(span(|p| p.y) < span(|p| p.x) * 0.7);
    }

    #[test]
    fn empty_and_zero_pies_draw_nothing() {
        let plot = format!(
            r#"<c:pieChart>{}</c:pieChart>"#,
            series(0, "S", &[0.0, 0.0])
        );
        let chart = chart_of(&plot, "");
        let prims = layout(&chart, 200.0, 200.0, &Half);
        assert!(!prims.iter().any(|p| matches!(p, Prim::Fill { .. })));
    }

    #[test]
    fn doughnut_rings_have_a_hole() {
        let plot = format!(
            r#"<c:doughnutChart><c:varyColors val="1"/>{}<c:holeSize val="60"/></c:doughnutChart>"#,
            series(0, "S", &[1.0, 3.0])
        );
        let chart = chart_of(&plot, "");
        let prims = layout(&chart, 300.0, 300.0, &Half);
        let fill = prims.iter().find_map(|p| match p {
            Prim::Fill { path, .. } => Some(path.clone()),
            _ => None,
        });
        let ends = endpoints(&fill.unwrap());
        let nearest = ends
            .iter()
            .map(|p| ((p.x - 150.0).powi(2) + (p.y - 150.0).powi(2)).sqrt())
            .fold(f32::INFINITY, f32::min);
        assert!(nearest > 50.0, "hole radius {nearest}");
    }
}
