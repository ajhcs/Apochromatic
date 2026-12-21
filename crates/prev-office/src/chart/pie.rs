//! Pie and doughnut charts: slices from the first slice angle, round the
//! circle clockwise, one ring per series for doughnuts.

use crate::chart::model::{Kind, LabelSide, Plot};
use crate::chart::series::{label_font, label_for};
use crate::chart::sheet::{Ctx, Sheet, contrast};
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
    let radius = (space.width.min(space.height) / 2.0 - margin).max(10.0);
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
        let path = slice_path(origin, ring.inner, ring.outer, start, end);
        if let Some(color) = look.fill {
            sheet.fill_look(path.clone(), &look, color);
        }
        if let Some(line) = &look.line {
            sheet.stroke(path, line);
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
            let (x, y) = (origin.0 + sin * reach, origin.1 - cos * reach);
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
