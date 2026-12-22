//! Drawing the data of charts with axes: bars, lines, areas, scatter and
//! bubbles, and the labels beside them. All coordinates are already on the
//! page; a [`Frame`] maps a spot on the category axis (0 to 1) and a spot on
//! the value axis (0 to 1) to the page.

use std::borrow::Cow;
use std::collections::HashSet;

use crate::chart::layout::show;
use crate::chart::model::{Blanks, Grouping, LabelSide, Labels, Plot, Series};
use crate::chart::scale::{Scale, decimate};
use crate::chart::sheet::{
    Ctx, Font, Line, Look, Sheet, contrast, draw_mark, polygon, polyline, shaded,
};
use crate::types::{Color, Path, Point, Rect, Segment};

#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub rect: Rect,
    /// Bars lie down: categories run up the page and values across it.
    pub horizontal: bool,
    /// The first category is at the far end.
    pub cat_reversed: bool,
}

impl Frame {
    pub fn point(&self, c: f32, v: f32) -> (f32, f32) {
        let c = if self.cat_reversed { 1.0 - c } else { c };
        let r = self.rect;
        if self.horizontal {
            (r.x + v * r.width, r.y + r.height - c * r.height)
        } else {
            (r.x + c * r.width, r.y + r.height - v * r.height)
        }
    }

    /// Length of the category axis on the page.
    pub fn cat_length(&self) -> f32 {
        if self.horizontal {
            self.rect.height
        } else {
            self.rect.width
        }
    }
}

pub struct Env<'a> {
    pub ctx: &'a Ctx<'a>,
    pub frame: Frame,
    pub scale: Scale,
    /// Where bars start and areas close, as a value.
    pub base: f64,
    /// Points sit in the middle of their slot, not on its edge.
    pub between: bool,
    /// How many slots the category axis has.
    pub slots: usize,
    /// The slot of each category, when that is not its index (dates).
    pub positions: &'a [f32],
    pub categories: &'a [String],
}

impl Env<'_> {
    /// Where on the category axis (0 to 1) slot `slot` is.
    pub fn along(&self, slot: f32) -> f32 {
        if self.between {
            (slot + 0.5) / self.slots.max(1) as f32
        } else if self.slots > 1 {
            slot / (self.slots - 1) as f32
        } else {
            0.5
        }
    }

    fn slot(&self, index: usize) -> f32 {
        self.positions.get(index).copied().unwrap_or(index as f32)
    }

    fn value(&self, v: f64) -> f32 {
        self.scale.fraction(v).clamp(-2.0, 3.0)
    }

    fn at(&self, index: usize, v: f64) -> (f32, f32) {
        self.frame
            .point(self.along(self.slot(index)), self.value(v))
    }
}

/// A label waiting to be drawn above everything.
pub struct Pending {
    pub text: String,
    pub font: Font,
    pub x: f32,
    pub middle: f32,
    pub anchor: f32,
}

pub fn flush(ctx: &Ctx<'_>, sheet: &mut Sheet, pending: Vec<Pending>) {
    for label in pending {
        ctx.label(
            sheet,
            &label.text,
            &label.font,
            label.x,
            label.middle,
            label.anchor,
        );
    }
}

/// A plot's values, stacked or thinned as drawing needs.
pub struct Data<'a> {
    pub values: Vec<Cow<'a, [f64]>>,
    pub stacked: Option<Vec<Vec<(f64, f64)>>>,
    /// How many categories each entry stands for.
    pub group: usize,
}

const MAX_LABELS: usize = 1500;
const MAX_MARKERS: usize = 6000;

/// A little label text: what the point's labels say, and where it can go.
pub fn label_for(
    categories: &[String],
    plot: &Plot,
    series: &Series,
    index: usize,
    value: f64,
    percent: Option<f64>,
) -> Option<(String, Labels)> {
    let set = series.labels.as_ref().or(plot.labels.as_ref())?;
    let own = set
        .points
        .iter()
        .find(|(at, _)| *at == index)
        .map_or(set, |(_, labels)| labels);
    if own.deleted || !own.shows_anything() {
        return None;
    }
    if let Some(text) = &own.text {
        return Some((text.clone(), own.clone()));
    }
    let separator = own.separator.as_deref().unwrap_or(", ");
    let mut parts = Vec::new();
    if own.series {
        parts.push(crate::chart::layout::series_name(series, series.index));
    }
    if own.category {
        let name = categories.get(index).filter(|n| !n.is_empty());
        parts.push(name.cloned().unwrap_or_else(|| (index + 1).to_string()));
    }
    if own.value && value.is_finite() {
        let format = own.format.as_deref().filter(|_| !own.linked);
        parts.push(show(format, &series.value_format, value));
    }
    if let (true, Some(percent)) = (own.percent, percent) {
        parts.push(crate::chart::format::format_number("0%", percent));
    }
    (!parts.is_empty()).then(|| (parts.join(separator), own.clone()))
}

pub fn label_font(ctx: &Ctx<'_>, labels: &Labels) -> (Font, bool) {
    let font = ctx.font(&labels.style, 10.0, false);
    let own_color = labels.style.over(&ctx.chart.base).color.is_some();
    (font, own_color)
}

pub fn bars(
    env: &Env<'_>,
    sheet: &mut Sheet,
    pending: &mut Vec<Pending>,
    plot: &Plot,
    data: &Data<'_>,
    order: usize,
) {
    let count = plot.series.len().max(1);
    let stacked = plot.grouping != Grouping::Clustered;
    let per_slot = if stacked { 1.0 } else { count as f32 };
    let overlap = plot.overlap.unwrap_or(if stacked { 100.0 } else { 0.0 });
    let overlap = overlap.clamp(-100.0, 100.0) / 100.0;
    let gap = plot.gap.clamp(0.0, 500.0) / 100.0;
    let group = per_slot - (per_slot - 1.0) * overlap;
    let slot = 1.0 / env.slots.max(1) as f32;
    let width = slot / (group + gap);
    let mut labelled = 0;
    let mut solids = Vec::new();
    for (j, series) in plot.series.iter().enumerate() {
        let Some(values) = data.values.get(j) else {
            continue;
        };
        let plain = env.ctx.look(plot, series, order + j, None);
        let varied = !series.points.is_empty() || plot.vary_colors;
        let shift = if stacked {
            0.0
        } else {
            j as f32 * width * (1.0 - overlap)
        };
        for (i, v) in values.iter().enumerate() {
            if !v.is_finite() {
                continue;
            }
            let (from, to) = match &data.stacked {
                Some(rows) => rows[j][i],
                None => (env.base, *v),
            };
            let center = env.along(env.slot(i));
            let left = center - group * width / 2.0 + shift;
            let a = env.frame.point(left, env.value(from));
            let b = env.frame.point(left + width, env.value(to));
            let rect = Rect {
                x: a.0.min(b.0),
                y: a.1.min(b.1),
                width: (a.0 - b.0).abs(),
                height: (a.1 - b.1).abs(),
            };
            let look = if varied {
                env.ctx.look(plot, series, order + j, Some(i * data.group))
            } else {
                plain.clone()
            };
            let fill = look.fill.unwrap_or(Color::WHITE);
            if plot.tilt.is_some() {
                solids.push((rect, look));
            } else {
                bar_face(sheet, rect, &look);
            }
            if labelled < MAX_LABELS {
                if bar_label(
                    env,
                    plot,
                    series,
                    i,
                    *v,
                    rect,
                    to >= from,
                    stacked,
                    fill,
                    pending,
                ) {
                    labelled += 1;
                }
            }
        }
    }
    if let Some(tilt) = plot.tilt {
        bar_solids(sheet, solids, tilt, env.frame.horizontal);
    }
}

fn bar_face(sheet: &mut Sheet, rect: Rect, look: &Look) {
    if let Some(color) = look.fill {
        sheet.fill_look(Path::rect(rect), look, color);
    }
    if let Some(line) = &look.line {
        sheet.stroke(polygon(&crate::chart::layout::rect_points(rect)), line);
    }
}

/// The most a bar goes back, in points across the page.
const MAX_DEPTH: f32 = 16.0;

/// Bars with a top and a right side, seen from above and from the right. The
/// front stays where a flat bar would be, so that it reads on the axis. Each
/// hides part of the one behind it: the one to its left, or below it.
fn bar_solids(sheet: &mut Sheet, mut bars: Vec<(Rect, Look)>, tilt: f32, horizontal: bool) {
    bars.sort_by(|(a, _), (b, _)| {
        if horizontal {
            b.y.total_cmp(&a.y)
        } else {
            a.x.total_cmp(&b.x)
        }
    });
    for (rect, look) in bars {
        let thick = if horizontal { rect.height } else { rect.width };
        let back = (thick * 0.35).min(MAX_DEPTH);
        let up = thick.min(MAX_DEPTH / 0.35) * tilt.to_radians().sin();
        let (l, t) = (rect.x, rect.y);
        let (r, b) = (l + rect.width, t + rect.height);
        if let Some(color) = look.fill {
            let top = [(l, t), (l + back, t - up), (r + back, t - up), (r, t)];
            let side = [(r, t), (r + back, t - up), (r + back, b - up), (r, b)];
            sheet.fill(polygon(&top), shaded(color, 0.85));
            sheet.fill(polygon(&side), shaded(color, 0.65));
        }
        bar_face(sheet, rect, &look);
    }
}

#[allow(clippy::too_many_arguments)]
fn bar_label(
    env: &Env<'_>,
    plot: &Plot,
    series: &Series,
    index: usize,
    value: f64,
    rect: Rect,
    positive: bool,
    stacked: bool,
    fill: Color,
    pending: &mut Vec<Pending>,
) -> bool {
    let Some((text, labels)) = label_for(env.categories, plot, series, index, value, None) else {
        return false;
    };
    let (mut font, own_color) = label_font(env.ctx, &labels);
    let side = labels.side.unwrap_or(if stacked {
        LabelSide::Center
    } else {
        LabelSide::OutsideEnd
    });
    let inside = matches!(
        side,
        LabelSide::Center | LabelSide::InsideEnd | LabelSide::InsideBase
    );
    if inside && !own_color {
        font.color = contrast(fill);
    }
    let half = font.size * 0.5;
    let (x, middle, anchor) = if env.frame.horizontal {
        let middle = rect.y + rect.height / 2.0;
        match (side, positive) {
            (LabelSide::InsideBase, true) => (rect.x + 3.0, middle, 0.0),
            (LabelSide::InsideBase, false) => (rect.x + rect.width - 3.0, middle, 1.0),
            (LabelSide::InsideEnd, true) => (rect.x + rect.width - 3.0, middle, 1.0),
            (LabelSide::InsideEnd, false) => (rect.x + 3.0, middle, 0.0),
            (LabelSide::Center, _) => (rect.x + rect.width / 2.0, middle, 0.5),
            (_, true) => (rect.x + rect.width + 3.0, middle, 0.0),
            (_, false) => (rect.x - 3.0, middle, 1.0),
        }
    } else {
        let x = rect.x + rect.width / 2.0;
        match (side, positive) {
            (LabelSide::InsideBase, true) => (x, rect.y + rect.height - 3.0 - half, 0.5),
            (LabelSide::InsideBase, false) => (x, rect.y + 3.0 + half, 0.5),
            (LabelSide::InsideEnd, true) => (x, rect.y + 3.0 + half, 0.5),
            (LabelSide::InsideEnd, false) => (x, rect.y + rect.height - 3.0 - half, 0.5),
            (LabelSide::Center, _) => (x, rect.y + rect.height / 2.0, 0.5),
            (_, true) => (x, rect.y - 3.0 - half, 0.5),
            (_, false) => (x, rect.y + rect.height + 3.0 + half, 0.5),
        }
    };
    pending.push(Pending {
        text,
        font,
        x,
        middle,
        anchor,
    });
    true
}

/// Splits a column of values into runs at missing ones, as the file asks
/// blanks to be shown.
fn runs(
    env: &Env<'_>,
    values: &[f64],
    top: impl Fn(usize) -> f64,
    blanks: Blanks,
) -> Vec<Vec<(f32, f32)>> {
    let mut out: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut open = false;
    for (i, v) in values.iter().enumerate() {
        let shown = if v.is_finite() {
            Some(top(i))
        } else if blanks == Blanks::Zero {
            Some(0.0)
        } else {
            None
        };
        match shown {
            Some(value) => {
                if !open {
                    out.push(Vec::new());
                    open = true;
                }
                if let Some(run) = out.last_mut() {
                    run.push(env.at(i, value));
                }
            }
            None => open = blanks == Blanks::Span && !out.is_empty(),
        }
    }
    out
}

fn thin(env: &Env<'_>, run: &[(f32, f32)]) -> Vec<(f32, f32)> {
    if env.frame.horizontal {
        let swapped: Vec<_> = run.iter().map(|p| (p.1, p.0)).collect();
        decimate(&swapped, 0.5)
            .into_iter()
            .map(|p| (p.1, p.0))
            .collect()
    } else {
        decimate(run, 0.5)
    }
}

pub fn lines(
    env: &Env<'_>,
    sheet: &mut Sheet,
    pending: &mut Vec<Pending>,
    plot: &Plot,
    data: &Data<'_>,
    order: usize,
    blanks: Blanks,
) {
    let mut labelled = 0;
    for (j, series) in plot.series.iter().enumerate() {
        let Some(values) = data.values.get(j) else {
            continue;
        };
        let look = env.ctx.look(plot, series, order + j, None);
        let top = |i: usize| match &data.stacked {
            Some(rows) => rows[j][i].1,
            None => values[i],
        };
        let found = runs(env, values, top, blanks);
        if let Some(line) = &look.line {
            for run in &found {
                let run = thin(env, run);
                let path = if series.smooth && run.len() > 2 {
                    smooth(&run)
                } else {
                    polyline(&run)
                };
                sheet.stroke(path, line);
            }
        }
        let crowded = found.iter().map(Vec::len).sum::<usize>() > MAX_MARKERS;
        if !crowded {
            for (i, v) in values.iter().enumerate() {
                if !v.is_finite() {
                    continue;
                }
                let spot = env.at(i, top(i));
                if let Some(mark) = env.ctx.marker(series, order + j, Some(i), look.base) {
                    draw_mark(sheet, &mark, spot.0, spot.1);
                }
                if labelled < MAX_LABELS {
                    point_label(env, plot, series, i, *v, spot, pending);
                    labelled += 1;
                }
            }
        }
    }
}

fn point_label(
    env: &Env<'_>,
    plot: &Plot,
    series: &Series,
    index: usize,
    value: f64,
    spot: (f32, f32),
    pending: &mut Vec<Pending>,
) {
    let Some((text, labels)) = label_for(env.categories, plot, series, index, value, None) else {
        return;
    };
    let (font, _) = label_font(env.ctx, &labels);
    let gap = 3.0 + series.marker.size * 0.5;
    let (x, middle, anchor) = match labels.side.unwrap_or(LabelSide::Right) {
        LabelSide::Above | LabelSide::OutsideEnd => (spot.0, spot.1 - gap - font.size * 0.5, 0.5),
        LabelSide::Below => (spot.0, spot.1 + gap + font.size * 0.5, 0.5),
        LabelSide::Left => (spot.0 - gap, spot.1, 1.0),
        LabelSide::Center => (spot.0, spot.1, 0.5),
        _ => (spot.0 + gap, spot.1, 0.0),
    };
    pending.push(Pending {
        text,
        font,
        x,
        middle,
        anchor,
    });
}

/// A smooth curve through `points` (Catmull-Rom as cubic curves).
pub fn smooth(points: &[(f32, f32)]) -> Path {
    let at = |p: (f32, f32)| Point { x: p.0, y: p.1 };
    let mut segments = vec![Segment::Move(at(points[0]))];
    for i in 0..points.len() - 1 {
        let p0 = points[i.saturating_sub(1)];
        let (p1, p2) = (points[i], points[i + 1]);
        let p3 = points[(i + 2).min(points.len() - 1)];
        let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0);
        let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) / 6.0);
        segments.push(Segment::Curve(at(c1), at(c2), at(p2)));
    }
    Path(segments)
}

pub fn areas(env: &Env<'_>, sheet: &mut Sheet, plot: &Plot, data: &Data<'_>, order: usize) {
    for (j, series) in plot.series.iter().enumerate() {
        let Some(values) = data.values.get(j) else {
            continue;
        };
        let look = env.ctx.look(plot, series, order + j, None);
        let top_of = |i: usize| match &data.stacked {
            Some(rows) => rows[j][i].1,
            None => {
                let v = values[i];
                if v.is_finite() { v } else { 0.0 }
            }
        };
        let base_of = |i: usize| match &data.stacked {
            Some(rows) => rows[j][i].0,
            None => env.base,
        };
        let count = values.len();
        let top: Vec<_> = (0..count).map(|i| env.at(i, top_of(i))).collect();
        let bottom: Vec<_> = (0..count).map(|i| env.at(i, base_of(i))).collect();
        if top.len() < 2 {
            continue;
        }
        let mut outline = thin(env, &top);
        let mut floor = thin(env, &bottom);
        let edge = outline.clone();
        floor.reverse();
        outline.extend(floor);
        if let Some(color) = look.fill {
            sheet.fill_look(polygon(&outline), &look, color);
        }
        if let Some(line) = &look.line {
            sheet.stroke(polyline(&edge), line);
        }
    }
}

/// Scatter and bubble charts: both axes are scales.
pub struct XyEnv<'a> {
    pub ctx: &'a Ctx<'a>,
    pub rect: Rect,
    pub x: Scale,
    pub y: Scale,
}

impl XyEnv<'_> {
    fn at(&self, x: f64, y: f64) -> (f32, f32) {
        let fx = self.x.fraction(x).clamp(-2.0, 3.0);
        let fy = self.y.fraction(y).clamp(-2.0, 3.0);
        let r = self.rect;
        (r.x + fx * r.width, r.y + r.height - fy * r.height)
    }
}

pub fn scatter(
    env: &XyEnv<'_>,
    sheet: &mut Sheet,
    pending: &mut Vec<Pending>,
    plot: &Plot,
    order: usize,
    blanks: Blanks,
) {
    let categories: &[String] = &[];
    let label_env = Env {
        ctx: env.ctx,
        frame: Frame {
            rect: env.rect,
            horizontal: false,
            cat_reversed: false,
        },
        scale: env.y,
        base: 0.0,
        between: false,
        slots: 1,
        positions: &[],
        categories,
    };
    let bubble = plot.kind == crate::chart::model::Kind::Bubble;
    let biggest = plot
        .series
        .iter()
        .flat_map(|s| s.sizes.iter().copied())
        .filter(|v| v.is_finite() && *v > 0.0)
        .fold(0.0f64, f64::max);
    for (j, series) in plot.series.iter().enumerate() {
        let look = env.ctx.look(plot, series, order + j, None);
        let x_of = |i: usize| match series.xs.get(i) {
            Some(x) if x.is_finite() => Some(*x),
            Some(_) => None,
            None => Some((i + 1) as f64),
        };
        let mut found: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut open = false;
        let mut dots: HashSet<(i32, i32)> = HashSet::new();
        let mark = env.ctx.marker(series, order + j, None, look.base);
        let mut labelled = 0;
        for (i, y) in series.values.iter().enumerate() {
            let x = x_of(i);
            let y = if y.is_finite() {
                Some(*y)
            } else if blanks == Blanks::Zero {
                Some(0.0)
            } else {
                None
            };
            let (Some(x), Some(y)) = (x, y) else {
                open = blanks == Blanks::Span && !found.is_empty();
                continue;
            };
            let spot = env.at(x, y);
            if !open {
                found.push(Vec::new());
                open = true;
            }
            if let Some(run) = found.last_mut() {
                run.push(spot);
            }
            if bubble {
                bubble_at(env, sheet, plot, series, i, spot, biggest, &look);
            } else if let Some(mark) = &mark {
                let key = ((spot.0 * 2.0).round() as i32, (spot.1 * 2.0).round() as i32);
                if dots.len() < MAX_MARKERS && dots.insert(key) {
                    let mark = match series.point_markers.get(&i) {
                        Some(_) => env
                            .ctx
                            .marker(series, order + j, Some(i), look.base)
                            .unwrap_or_else(|| mark.clone()),
                        None => mark.clone(),
                    };
                    draw_mark(sheet, &mark, spot.0, spot.1);
                }
            }
            if labelled < MAX_LABELS {
                point_label(&label_env, plot, series, i, y, spot, pending);
                labelled += 1;
            }
        }
        if plot.lines
            && !bubble
            && let Some(line) = &look.line
        {
            for run in found.iter().filter(|r| r.len() > 1) {
                let run = decimate(run, 0.5);
                let path = if (series.smooth || plot.smooth) && run.len() > 2 {
                    smooth(&run)
                } else {
                    polyline(&run)
                };
                sheet.stroke(path, line);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn bubble_at(
    env: &XyEnv<'_>,
    sheet: &mut Sheet,
    plot: &Plot,
    series: &Series,
    index: usize,
    spot: (f32, f32),
    biggest: f64,
    look: &crate::chart::sheet::Look,
) {
    let size = series.sizes.get(index).copied().unwrap_or(f64::NAN);
    if !(size.is_finite() && size > 0.0 && biggest > 0.0) {
        return;
    }
    let limit =
        env.rect.width.min(env.rect.height) * 0.125 * (plot.bubble_scale / 100.0).clamp(0.1, 3.0);
    let radius = limit * (size / biggest).sqrt() as f32;
    let path = crate::chart::sheet::ellipse(spot.0, spot.1, radius, radius);
    if let Some(mut color) = look.fill {
        if color.alpha >= 1.0 {
            color.alpha = 0.75;
        }
        sheet.fill(path.clone(), color);
    }
    let outline = look.line.clone().or_else(|| {
        look.fill
            .map(|c| Line::plain(Color { alpha: 1.0, ..c }, 0.75))
    });
    if let Some(line) = outline {
        sheet.stroke(path, &line);
    }
}
