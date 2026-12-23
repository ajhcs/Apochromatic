//! Radar charts: one spoke per category, rings for the value ticks, one
//! polygon per series.

use crate::chart::layout::show;
use crate::chart::model::{AxisKind, Kind, Spec, Symbol};
use crate::chart::scale::{Fixed, build};
use crate::chart::sheet::{Ctx, Line, Sheet, draw_mark, polygon};
use crate::types::Rect;

pub fn layout(ctx: &Ctx<'_>, area: Rect, sheet: &mut Sheet) {
    let chart = ctx.chart;
    let Some(plot) = chart.plots.iter().find(|p| p.kind == Kind::Radar) else {
        return;
    };
    let count = plot
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0)
        .max(chart.categories.len())
        .min(360);
    if count < 2 {
        return;
    }
    let axis = plot
        .axes
        .iter()
        .filter_map(|id| chart.axes.iter().find(|a| a.id == *id))
        .find(|a| a.kind == AxisKind::Value);
    let font = ctx.font(
        &axis.map(|a| a.style.clone()).unwrap_or_default(),
        10.0,
        false,
    );
    let cat_font = ctx.font(&Default::default(), 10.0, false);
    // Names that would run off the side are cut, and what is left of the
    // width is kept clear for them.
    let side_room = area.width * 0.28;
    let names: Vec<String> = (0..count)
        .map(|i| {
            let name = chart
                .categories
                .get(i)
                .cloned()
                .unwrap_or_else(|| (i + 1).to_string());
            crate::chart::cartesian::clip_text(ctx, &name, &cat_font, side_room)
        })
        .collect();
    let widest = names
        .iter()
        .map(|n| ctx.text_width(n, &cat_font))
        .fold(0.0, f32::max);
    let margin = cat_font.size * 2.2;
    let radius = (area.height / 2.0 - margin)
        .min(area.width / 2.0 - widest - 8.0)
        .max(10.0);
    let center = (area.x + area.width / 2.0, area.y + area.height / 2.0);
    if let Spec::Color(color) = chart.plot_fill {
        sheet.rect(area, color);
    }

    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for s in &plot.series {
        for v in s.values.iter().filter(|v| v.is_finite()) {
            low = low.min(*v);
            high = high.max(*v);
        }
    }
    if low > high {
        (low, high) = (0.0, 1.0);
    }
    let fixed = axis.map_or_else(Fixed::default, |a| Fixed {
        min: a.min,
        max: a.max,
        major: a.major,
        ..Fixed::default()
    });
    let scale = build(low, high, 5, fixed);
    let angle = |i: usize| (360.0 * i as f32 / count as f32).to_radians();
    let spot = |i: usize, f: f32| {
        let a = angle(i);
        (
            center.0 + radius * f * a.sin(),
            center.1 - radius * f * a.cos(),
        )
    };
    let source = plot.series.first().map_or("", |s| s.value_format.as_str());
    let format = match axis {
        Some(a) if !a.linked => a.format.as_deref(),
        _ => None,
    };
    let grid = axis.and_then(|a| a.grid.as_ref()).map_or_else(
        || Line::plain(ctx.rule(), 0.75),
        |spec| {
            Line::from_spec(spec, Some(ctx.rule()), 0.75)
                .unwrap_or_else(|| Line::plain(ctx.rule(), 0.75))
        },
    );
    for v in scale.ticks() {
        let f = scale.fraction(v).clamp(0.0, 1.0);
        if f > 0.0 {
            let ring: Vec<_> = (0..count).map(|i| spot(i, f)).collect();
            sheet.stroke(polygon(&ring), &grid);
        }
        let (x, y) = (center.0 - 4.0, center.1 - radius * f);
        ctx.label(sheet, &show(format, source, v), &font, x, y, 1.0);
    }
    for (i, text) in names.iter().enumerate() {
        sheet.segment(center, spot(i, 1.0), &grid);
        let a = angle(i);
        let (sin, cos) = (a.sin(), a.cos());
        let (x, y) = spot(i, 1.0);
        let anchor = if sin > 0.3 {
            0.0
        } else if sin < -0.3 {
            1.0
        } else {
            0.5
        };
        ctx.label(
            sheet,
            text,
            &cat_font,
            x + sin * 5.0,
            y - cos * 6.0 - cos * cat_font.size * 0.9 + (1.0 - cos.abs()) * 0.0,
            anchor,
        );
    }
    for (j, series) in plot.series.iter().enumerate() {
        let look = ctx.look(plot, series, j, None);
        let points: Vec<_> = (0..count)
            .map(|i| {
                let v = series
                    .values
                    .get(i)
                    .copied()
                    .filter(|v| v.is_finite())
                    .unwrap_or(scale.min);
                spot(i, scale.fraction(v).clamp(0.0, 1.0))
            })
            .collect();
        if let Some(mut color) = look.fill {
            if color.alpha >= 1.0 {
                color.alpha = 0.6;
            }
            sheet.fill(polygon(&points), color);
        }
        if let Some(line) = &look.line {
            sheet.stroke(polygon(&points), line);
        }
        if !plot.filled
            && series.marker.symbol != Symbol::None
            && series.marker.symbol != Symbol::Auto
            && let Some(mark) = ctx.marker(series, j, None, look.base)
        {
            for (x, y) in &points {
                draw_mark(sheet, &mark, *x, *y);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::chart::layout::layout;
    use crate::chart::layout::tests::{Half, chart_of, series, texts};
    use crate::chart::sheet::Prim;

    #[test]
    fn a_radar_names_its_spokes_and_draws_each_series() {
        let plot = format!(
            r#"<c:radarChart><c:radarStyle val="marker"/>{}{}<c:axId val="1"/><c:axId val="2"/></c:radarChart>
            <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:majorGridlines/><c:crossAx val="1"/></c:valAx>"#,
            series(0, "A", &[1.0, 3.0, 2.0, 4.0]),
            series(1, "B", &[2.0, 2.0, 3.0, 1.0])
        );
        let chart = chart_of(&plot, "");
        let prims = layout(&chart, 300.0, 300.0, &Half);
        let words = texts(&prims);
        assert!(words.contains(&"Cat 3".to_string()), "{words:?}");
        let strokes = prims
            .iter()
            .filter(|p| matches!(p, Prim::Stroke { .. }))
            .count();
        assert!(strokes >= 8);
    }
}
