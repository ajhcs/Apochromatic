//! Charts with axes: bars, lines and areas over categories, and scatter and
//! bubbles over two value axes. Works out the scales, how much room the
//! labels need, then draws gridlines, data, axes and labels in that order.

use std::borrow::Cow;

use crate::chart::format::{civil, format_number, serial_of};
use crate::chart::layout::show;
use crate::chart::model::{
    Axis, AxisKind, Chart, Grouping, Kind, LabelPlace, Plot, Spec, Tick, Title,
};
use crate::chart::scale::{Fixed, Scale, build, resample_by, stack};
use crate::chart::series::{Data, Env, Frame, Pending, XyEnv, areas, bars, flush, lines, scatter};
use crate::chart::sheet::{Ctx, Font, Line, Sheet};
use crate::types::{Color, Rect};

const LABEL_GAP: f32 = 5.0;
const TICK: f32 = 4.0;

pub fn layout(ctx: &Ctx<'_>, area: Rect, sheet: &mut Sheet) {
    let xy = ctx
        .chart
        .plots
        .iter()
        .any(|p| matches!(p.kind, Kind::Scatter | Kind::Bubble));
    if xy {
        layout_xy(ctx, area, sheet);
    } else {
        layout_categories(ctx, area, sheet);
    }
}

fn find_axis(chart: &Chart, id: i64) -> Option<&Axis> {
    chart.axes.iter().find(|axis| axis.id == id)
}

/// The value axis a plot reads, and the category axis beside it.
fn axes_of<'a>(chart: &'a Chart, plot: &Plot) -> (Option<&'a Axis>, Option<&'a Axis>) {
    let found: Vec<&Axis> = plot
        .axes
        .iter()
        .filter_map(|id| find_axis(chart, *id))
        .collect();
    let value = found.iter().copied().find(|a| a.kind == AxisKind::Value);
    let category = found
        .iter()
        .copied()
        .find(|a| matches!(a.kind, AxisKind::Category | AxisKind::Date));
    (value, category)
}

/// Where each category sits: its index, or for dates its place in time.
pub struct Slots {
    pub count: usize,
    pub positions: Vec<f32>,
    pub dates: Option<Dates>,
}

/// What a slot of a date axis stands for: a month or a number of days.
#[derive(Debug, Clone, Copy)]
pub struct Dates {
    months: bool,
    /// The serial of the first slot.
    origin: f64,
    /// Days to a slot, where slots are not months.
    unit: f64,
}

impl Dates {
    fn serial(&self, slot: usize) -> f64 {
        if !self.months {
            return self.origin + slot as f64 * self.unit;
        }
        let (year, month, day) = civil(self.origin);
        let total = year * 12 + month as i64 - 1 + slot as i64;
        serial_of(
            total.div_euclid(12),
            total.rem_euclid(12) as u32 + 1,
            day.min(28),
        )
    }
}

fn date_slots(numbers: &[f64]) -> Option<Slots> {
    let finite: Vec<f64> = numbers.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.len() < 2 {
        return None;
    }
    let low = finite.iter().copied().fold(f64::INFINITY, f64::min);
    let high = finite.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (y0, m0, d0) = civil(low);
    let months = finite.iter().all(|v| civil(*v).2 == d0);
    let at = |v: f64| -> f32 {
        if !v.is_finite() {
            return 0.0;
        }
        if months {
            let (y, m, _) = civil(v);
            ((y - y0) * 12 + m as i64 - m0 as i64) as f32
        } else {
            v.floor() as f32 - low.floor() as f32
        }
    };
    let mut positions: Vec<f32> = numbers.iter().map(|v| at(*v)).collect();
    let last = at(high).max(0.0);
    if !months {
        // Days that all fall on a regular step use that step.
        let mut step = 0u64;
        for p in positions.iter().copied().filter(|p| *p > 0.0) {
            step = gcd(step, p as u64);
        }
        if step > 1 {
            for p in &mut positions {
                *p /= step as f32;
            }
        }
        let step = step.max(1);
        let count = (last / step as f32) as usize + 1;
        let dates = Dates {
            months: false,
            origin: low.floor(),
            unit: step as f64,
        };
        return (count <= 4000).then_some(Slots {
            count,
            positions,
            dates: Some(dates),
        });
    }
    let count = last as usize + 1;
    let dates = Dates {
        months: true,
        origin: low.floor(),
        unit: 1.0,
    };
    (count <= 4000).then_some(Slots {
        count,
        positions,
        dates: Some(dates),
    })
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn category_count(chart: &Chart, plots: &[&Plot]) -> usize {
    let longest = plots
        .iter()
        .flat_map(|p| p.series.iter().map(|s| s.values.len()))
        .max()
        .unwrap_or(0);
    longest.max(chart.categories.len())
}

fn plot_data<'a>(plot: &'a Plot, cap: usize, thin_ok: bool) -> Data<'a> {
    let longest = plot
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0);
    let group = if thin_ok && matches!(plot.kind, Kind::Bar | Kind::Area) && longest > cap {
        longest.div_ceil(cap.max(1))
    } else {
        1
    };
    let values: Vec<Cow<'a, [f64]>> = plot
        .series
        .iter()
        .map(|s| {
            if group > 1 {
                Cow::Owned(resample_by(&s.values, group))
            } else {
                Cow::Borrowed(s.values.as_slice())
            }
        })
        .collect();
    let stacked = match plot.grouping {
        Grouping::Clustered => None,
        mode => {
            let rows: Vec<&[f64]> = values.iter().map(|v| &v[..]).collect();
            Some(stack(
                &rows,
                plot.kind != Kind::Bar,
                mode == Grouping::Percent,
            ))
        }
    };
    Data {
        values,
        stacked,
        group,
    }
}

fn extent(plot: &Plot, data: &Data<'_>) -> (f64, f64) {
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut see = |v: f64| {
        if v.is_finite() {
            low = low.min(v);
            high = high.max(v);
        }
    };
    match &data.stacked {
        Some(_) if plot.grouping == Grouping::Percent => {
            see(0.0);
            see(1.0);
        }
        Some(rows) => {
            see(0.0);
            for row in rows {
                for (from, to) in row {
                    see(*from);
                    see(*to);
                }
            }
        }
        None => {
            for values in &data.values {
                for v in values.iter() {
                    see(*v);
                }
            }
        }
    }
    if low > high { (0.0, 1.0) } else { (low, high) }
}

struct Group<'a> {
    axis: Option<&'a Axis>,
    plots: Vec<usize>,
    scale: Scale,
    format: String,
    side: char,
}

fn fixed_of(axis: Option<&Axis>) -> Fixed {
    axis.map_or_else(Fixed::default, |a| Fixed {
        min: a.min,
        max: a.max,
        major: a.major,
        log: a.log_base,
        reversed: a.reversed,
    })
}

fn axis_format(axis: Option<&Axis>, source: &str, percent: bool) -> String {
    match axis {
        Some(a) if !a.linked => a.format.clone().unwrap_or_default(),
        _ if percent => "0%".to_string(),
        Some(a) => match &a.format {
            Some(code) if source.is_empty() || source == "General" => code.clone(),
            _ => source.to_string(),
        },
        None => source.to_string(),
    }
}

fn axis_font(ctx: &Ctx<'_>, axis: Option<&Axis>) -> Font {
    ctx.font(
        &axis.map(|a| a.style.clone()).unwrap_or_default(),
        10.0,
        false,
    )
}

fn title_of(ctx: &Ctx<'_>, axis: Option<&Axis>) -> Option<(String, Font)> {
    let title: &Title = axis?.title.as_ref()?;
    let text = title.text.as_ref()?;
    let font = ctx.font(&text.style.over(&title.style), 10.0, true);
    Some((text.lines.join(" "), font))
}

fn visible(axis: Option<&Axis>) -> bool {
    axis.is_none_or(|a| !a.deleted)
}

fn labels_shown(axis: Option<&Axis>) -> bool {
    visible(axis) && axis.is_none_or(|a| a.label_place != LabelPlace::Hidden)
}

/// How much room an axis of values takes beside the plot.
fn value_strip(
    ctx: &Ctx<'_>,
    side: char,
    labels: &[String],
    font: &Font,
    axis: Option<&Axis>,
) -> f32 {
    if !visible(axis) {
        return 0.0;
    }
    let tick = tick_length(axis);
    let mut size = 0.0;
    if labels_shown(axis) {
        size += tick + LABEL_GAP;
        size += if matches!(side, 'l' | 'r') {
            labels
                .iter()
                .map(|l| ctx.text_width(l, font))
                .fold(0.0, f32::max)
        } else {
            font.size * 1.2
        };
    }
    if let Some((_, title_font)) = title_of(ctx, axis) {
        size += title_font.size * 1.2 + 4.0;
    }
    size
}

fn tick_length(axis: Option<&Axis>) -> f32 {
    match axis.map_or(Tick::Out, |a| a.tick) {
        Tick::Out | Tick::Cross => TICK,
        _ => 0.0,
    }
}

fn manual_rect(ctx: &Ctx<'_>, chart: &Chart) -> Option<(Rect, bool)> {
    let m = chart.plot_layout?;
    let (x, y, w, h) = (m.x?, m.y?, m.width?, m.height?);
    (w > 0.02 && h > 0.02).then_some((
        Rect {
            x: x * ctx.width,
            y: y * ctx.height,
            width: w * ctx.width,
            height: h * ctx.height,
        },
        m.inner,
    ))
}

#[derive(Default, Clone, Copy)]
struct Strips {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl Strips {
    fn add(&mut self, side: char, size: f32) {
        match side {
            'l' => self.left += size,
            'r' => self.right += size,
            't' => self.top += size,
            _ => self.bottom += size,
        }
    }

    fn inside(self, area: Rect) -> Rect {
        Rect {
            x: area.x + self.left,
            y: area.y + self.top,
            width: (area.width - self.left - self.right).max(10.0),
            height: (area.height - self.top - self.bottom).max(10.0),
        }
    }
}

fn plot_rect(ctx: &Ctx<'_>, area: Rect, strips: Strips) -> Rect {
    match manual_rect(ctx, ctx.chart) {
        Some((rect, true)) => rect,
        Some((rect, false)) => strips.inside(rect),
        None => strips.inside(area),
    }
}

fn layout_categories(ctx: &Ctx<'_>, area: Rect, sheet: &mut Sheet) {
    let chart = ctx.chart;
    let plots: Vec<&Plot> = chart
        .plots
        .iter()
        .filter(|p| matches!(p.kind, Kind::Bar | Kind::Line | Kind::Area))
        .collect();
    let Some(first) = plots.first() else { return };
    let horizontal = plots.iter().any(|p| p.kind == Kind::Bar && p.horizontal);
    // Plots on second axes often have a category axis that is hidden.
    let shown = plots.iter().map(|plot| axes_of(chart, plot).1);
    let shown = shown.flatten().find(|axis| visible(Some(axis)));
    let cat_axis = shown.or(axes_of(chart, first).1);
    let count = category_count(chart, &plots);
    let slots = match cat_axis {
        Some(axis) if axis.kind == AxisKind::Date => date_slots(&chart.category_numbers),
        _ => None,
    }
    .unwrap_or(Slots {
        count,
        positions: Vec::new(),
        dates: None,
    });
    let cap = ((if horizontal { area.height } else { area.width }) * 1.5).max(64.0) as usize;
    let data: Vec<Data<'_>> = plots
        .iter()
        .map(|p| plot_data(p, cap, slots.positions.is_empty()))
        .collect();

    let mut groups = build_groups(ctx, &plots, &data, area, horizontal);
    let cat_reversed = cat_axis.is_some_and(|a| a.reversed);
    assign_sides(&mut groups, horizontal, cat_reversed);

    let mut strips = Strips::default();
    let mut labels: Vec<Vec<(f64, String)>> = Vec::new();
    for group in &groups {
        let texts: Vec<(f64, String)> = group
            .scale
            .ticks()
            .into_iter()
            .map(|v| (v, show(Some(&group.format), "General", v)))
            .collect();
        let font = axis_font(ctx, group.axis);
        let strings: Vec<String> = texts.iter().map(|t| t.1.clone()).collect();
        strips.add(
            group.side,
            value_strip(ctx, group.side, &strings, &font, group.axis),
        );
        labels.push(texts);
    }
    if let Some(group) = groups.first() {
        let font = axis_font(ctx, group.axis);
        if horizontal {
            strips.right += labels[0]
                .last()
                .map_or(0.0, |l| ctx.text_width(&l.1, &font) / 2.0);
            // The first label is centred on the plot's edge too.
            let first = labels[0]
                .first()
                .map_or(0.0, |l| ctx.text_width(&l.1, &font) / 2.0);
            strips.left = strips.left.max(first);
        } else if !labels[0].is_empty() {
            strips.top += font.size * 0.6;
        }
    }
    let between = between_slots(&plots, groups.first().and_then(|g| g.axis));
    if !between && !horizontal && count > 1 {
        let last = CatLabels::new(ctx, cat_axis, &slots, count).text(count - 1);
        strips.right = strips
            .right
            .max(ctx.text_width(&last, &axis_font(ctx, cat_axis)) / 2.0);
    }

    let cat_side = category_side(cat_axis, groups.first().map(|g| &g.scale), horizontal);
    let cat_font = axis_font(ctx, cat_axis);
    let manual = manual_rect(ctx, chart);
    // Space for the category labels depends on how much room each gets.
    let mut rough = strips.inside(area);
    if let Some((rect, true)) = manual {
        rough = rect;
    }
    let slot_length = (if horizontal {
        rough.height
    } else {
        rough.width
    }) / slots.count.max(1) as f32;
    let names = CatLabels::new(ctx, cat_axis, &slots, count);
    let plan = plan_labels(
        ctx,
        &names,
        slot_length,
        &cat_font,
        cat_axis,
        horizontal,
        rough,
    );
    let cat_strip = if labels_shown(cat_axis) {
        plan.size + tick_length(cat_axis)
    } else {
        0.0
    } + title_of(ctx, cat_axis).map_or(0.0, |(_, f)| f.size * 1.2 + 4.0);
    strips.add(cat_side, if visible(cat_axis) { cat_strip } else { 0.0 });

    let rect = plot_rect(ctx, area, strips);
    let frame = Frame {
        rect,
        horizontal,
        cat_reversed,
    };
    if let Spec::Color(color) = chart.plot_fill {
        sheet.rect(rect, color);
    }

    let base_of = |group: &Group<'_>| crossing(cat_axis, &group.scale);
    draw_grids(ctx, sheet, &frame, &groups, cat_axis, &slots, between);

    let clipped = groups
        .iter()
        .any(|g| g.axis.is_some_and(|a| a.min.is_some() || a.max.is_some()));
    if clipped {
        let grow = if plots.iter().any(|p| p.kind == Kind::Bar) {
            0.0
        } else {
            6.0
        };
        sheet.clip(Rect {
            x: rect.x - grow,
            y: rect.y - grow,
            width: rect.width + 2.0 * grow,
            height: rect.height + 2.0 * grow,
        });
    }
    let mut pending: Vec<Pending> = Vec::new();
    let mut order: Vec<usize> = (0..plots.len()).collect();
    order.sort_by_key(|i| match plots[*i].kind {
        Kind::Area => 0,
        Kind::Bar => 1,
        _ => 2,
    });
    let firsts = first_orders(&plots);
    for i in order {
        let plot = plots[i];
        let group = groups.iter().find(|g| g.plots.contains(&i));
        let Some(group) = group else { continue };
        let thinned = data[i].group > 1;
        let env = Env {
            ctx,
            frame,
            scale: group.scale,
            base: base_of(group),
            between: between || plot.kind == Kind::Bar,
            slots: if thinned {
                count.div_ceil(data[i].group)
            } else {
                slots.count
            },
            positions: &slots.positions,
            categories: &chart.categories,
        };
        match plot.kind {
            Kind::Bar => bars(&env, sheet, &mut pending, plot, &data[i], firsts[i]),
            Kind::Line => lines(
                &env,
                sheet,
                &mut pending,
                plot,
                &data[i],
                firsts[i],
                chart.blanks,
            ),
            _ => areas(&env, sheet, plot, &data[i], firsts[i]),
        }
    }
    if clipped {
        sheet.restore();
    }

    for (g, group) in groups.iter().enumerate() {
        draw_value_axis(ctx, sheet, &frame, group, &labels[g]);
    }
    let cat = CatDraw {
        axis: cat_axis,
        side: cat_side,
        slots: &slots,
        names: &names,
        plan: &plan,
        font: &cat_font,
        between,
        base: groups.first().map_or(0.0, base_of),
        scale: groups.first().map(|g| g.scale),
    };
    draw_category_axis(ctx, sheet, &frame, &cat);
    draw_axis_titles(ctx, sheet, &frame, &groups, cat_axis, cat_side, area);
    flush(ctx, sheet, pending);
}

/// The color index each plot's first series takes.
fn first_orders(plots: &[&Plot]) -> Vec<usize> {
    let mut next = 0;
    plots
        .iter()
        .map(|p| {
            let at = next;
            next += p.series.len();
            at
        })
        .collect()
}

fn between_slots(plots: &[&Plot], value_axis: Option<&Axis>) -> bool {
    if plots.iter().any(|p| p.kind == Kind::Bar) {
        return true;
    }
    match value_axis.and_then(|a| a.cross_between) {
        Some(between) => between,
        None => plots.iter().any(|p| p.kind == Kind::Line),
    }
}

/// Where the category axis meets the value axis.
fn crossing(cat_axis: Option<&Axis>, scale: &Scale) -> f64 {
    let at = match cat_axis {
        Some(a) if a.crosses_max => scale.max,
        Some(a) => a.crosses_at.unwrap_or(0.0),
        None => 0.0,
    };
    scale.clamp(if scale.log.is_some() { scale.min } else { at })
}

fn build_groups<'a>(
    ctx: &Ctx<'a>,
    plots: &[&'a Plot],
    data: &[Data<'_>],
    area: Rect,
    horizontal: bool,
) -> Vec<Group<'a>> {
    let chart = ctx.chart;
    let mut groups: Vec<Group<'a>> = Vec::new();
    for (i, plot) in plots.iter().enumerate() {
        let (axis, _) = axes_of(chart, plot);
        let id = axis.map(|a| a.id);
        let at = groups.iter().position(|g| g.axis.map(|a| a.id) == id);
        match at {
            Some(at) => groups[at].plots.push(i),
            None if groups.len() < 2 => groups.push(Group {
                axis,
                plots: vec![i],
                scale: Scale {
                    min: 0.0,
                    max: 1.0,
                    step: 1.0,
                    log: None,
                    reversed: false,
                },
                format: String::new(),
                side: 'l',
            }),
            None => groups[1].plots.push(i),
        }
    }
    for group in &mut groups {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut percent = false;
        let mut source = String::new();
        for &i in &group.plots {
            let (l, h) = extent(plots[i], &data[i]);
            low = low.min(l);
            high = high.max(h);
            percent |= plots[i].grouping == Grouping::Percent;
            if source.is_empty() {
                source = plots[i]
                    .series
                    .first()
                    .map(|s| s.value_format.clone())
                    .unwrap_or_default();
            }
        }
        let font = axis_font(ctx, group.axis);
        let length = if horizontal {
            area.width - 60.0
        } else {
            area.height - 50.0
        };
        let per = if horizontal {
            let shown =
                crate::chart::format::format_number(&source, high.abs().max(low.abs()).ceil());
            let chars = if percent {
                4
            } else {
                shown.chars().count().max(1)
            };
            font.size * (chars as f32 * 0.55 + 0.6) + 4.0
        } else {
            font.size * 1.4
        };
        let intervals = (length / per).floor().clamp(2.0, 10.0) as usize;
        let mut fixed = fixed_of(group.axis);
        if percent {
            fixed.min = fixed.min.or(Some(0.0));
            fixed.max = fixed.max.or(Some(1.0));
            fixed.log = None;
        }
        group.scale = build(low, high, intervals, fixed);
        group.format = axis_format(group.axis, &source, percent);
    }
    groups
}

/// Which side of the plot each value axis is on: the first by what its file
/// says, a second on the other.
fn assign_sides(groups: &mut [Group<'_>], horizontal: bool, cat_reversed: bool) {
    let (near, far) = if horizontal { ('b', 't') } else { ('l', 'r') };
    let first_far = groups
        .first()
        .is_some_and(|g| g.axis.is_some_and(|a| a.crosses_max) != cat_reversed);
    for (i, group) in groups.iter_mut().enumerate() {
        let is_far = if i == 0 { first_far } else { !first_far };
        group.side = if is_far { far } else { near };
    }
}

fn category_side(axis: Option<&Axis>, scale: Option<&Scale>, horizontal: bool) -> char {
    let far = axis.is_some_and(|a| a.crosses_max) != scale.is_some_and(|s| s.reversed);
    match (horizontal, far) {
        (false, false) => 'b',
        (false, true) => 't',
        (true, false) => 'l',
        (true, true) => 'r',
    }
}

struct CatLabels<'a> {
    axis: Option<&'a Axis>,
    chart: &'a Chart,
    count: usize,
    dates: Option<Dates>,
    slots: usize,
}

impl<'a> CatLabels<'a> {
    fn new(ctx: &Ctx<'a>, axis: Option<&'a Axis>, slots: &Slots, count: usize) -> Self {
        Self {
            axis,
            chart: ctx.chart,
            count,
            dates: slots.dates,
            slots: slots.count,
        }
    }

    /// The label of a date axis at slot `slot`.
    fn date_at(&self, dates: &Dates, slot: usize) -> String {
        let code = match self.axis {
            Some(a) if !a.linked || a.kind == AxisKind::Date => a.format.clone(),
            _ => None,
        }
        .unwrap_or_else(|| self.chart.category_format.clone());
        let code = if code.is_empty() || code.eq_ignore_ascii_case("general") {
            "m/d/yyyy".to_string()
        } else {
            code
        };
        format_number(&code, dates.serial(slot))
    }

    fn text(&self, i: usize) -> String {
        let chart = self.chart;
        let number = chart
            .category_numbers
            .get(i)
            .copied()
            .filter(|n| n.is_finite());
        if let Some(number) = number {
            let format = match self.axis {
                Some(a) if !a.linked => a.format.clone(),
                Some(a) if a.kind == AxisKind::Date => a.format.clone(),
                _ => None,
            };
            let code = format.unwrap_or_else(|| chart.category_format.clone());
            return format_number(&code, number);
        }
        match chart.categories.get(i) {
            Some(name) => name.clone(),
            None if chart.categories.is_empty() => (i + 1).to_string(),
            None => String::new(),
        }
    }

    /// A spread of labels to judge widths by.
    fn sample(&self) -> Vec<String> {
        if let Some(dates) = &self.dates {
            let last = self.slots.saturating_sub(1);
            return [0, last / 2, last]
                .into_iter()
                .map(|slot| self.date_at(dates, slot))
                .collect();
        }
        let count = self.count;
        let step = (count / 48).max(1);
        (0..count).step_by(step).map(|i| self.text(i)).collect()
    }
}

pub struct LabelPlan {
    pub rotate: f32,
    pub skip: usize,
    pub wrap: bool,
    /// Room on the page the labels take, away from the axis.
    pub size: f32,
}

/// Decides how category labels fit: as they are, wrapped, turned or thinned.
fn plan_labels(
    ctx: &Ctx<'_>,
    names: &CatLabels<'_>,
    slot: f32,
    font: &Font,
    axis: Option<&Axis>,
    horizontal: bool,
    plot: Rect,
) -> LabelPlan {
    let sample = names.sample();
    let widest = sample
        .iter()
        .map(|t| ctx.text_width(t, font))
        .fold(0.0, f32::max);
    let line = font.size * 1.2;
    if horizontal {
        let limit = (ctx.width * 0.35).max(40.0);
        let skip = axis
            .and_then(|a| a.tick_skip)
            .unwrap_or_else(|| (line / slot.max(0.001)).ceil().max(1.0) as usize);
        return LabelPlan {
            rotate: 0.0,
            skip,
            wrap: false,
            size: widest.min(limit) + LABEL_GAP,
        };
    }
    let given = axis
        .and_then(|a| a.style.rotation)
        .filter(|r| r.abs() <= 90.0);
    let set_skip = axis.and_then(|a| a.tick_skip);
    if let Some(dates) = &names.dates {
        // Dates that do not all fit side by side lean at 45 degrees and
        // thin out to a regular step, as PowerPoint does.
        let raw = ((widest + 12.0) / slot.max(0.01)).ceil().max(1.0) as usize;
        let rotate = given.unwrap_or(if raw > 1 { -45.0 } else { 0.0 });
        let reach = if rotate == 0.0 { raw } else { 1 };
        let across = (line * 1.5 / slot.max(0.001)).ceil().max(1.0) as usize;
        let want = if rotate == 0.0 { reach } else { across };
        return LabelPlan {
            rotate,
            skip: set_skip.unwrap_or_else(|| nice_skip(want, dates.months)),
            wrap: false,
            size: if rotate != 0.0 {
                widest * rotate.abs().to_radians().sin() + line + LABEL_GAP
            } else {
                line + LABEL_GAP
            },
        };
    }
    let ceiling = names.count.div_ceil(2000).max(1);
    let mut plan = plan_inner(
        ctx, &sample, widest, slot, font, given, set_skip, plot, line,
    );
    plan.skip = plan.skip.max(ceiling);
    plan
}

#[allow(clippy::too_many_arguments)]
fn plan_inner(
    ctx: &Ctx<'_>,
    sample: &[String],
    widest: f32,
    slot: f32,
    font: &Font,
    given: Option<f32>,
    set_skip: Option<usize>,
    plot: Rect,
    line: f32,
) -> LabelPlan {
    let fits = |width: f32| width + 4.0 <= slot;
    let tall = |rotate: f32, lines: f32| {
        let angle = rotate.abs().to_radians();
        widest * angle.sin() + line * lines * angle.cos().max(0.2) + LABEL_GAP
    };
    let max_size = plot.height.max(60.0) * 0.4;
    if let Some(rotate) = given {
        let skip =
            set_skip.unwrap_or_else(|| (line * 1.4 / slot.max(0.001)).ceil().max(1.0) as usize);
        return LabelPlan {
            rotate,
            skip,
            wrap: false,
            size: tall(rotate, 1.0).min(max_size),
        };
    }
    if fits(widest) {
        return LabelPlan {
            rotate: 0.0,
            skip: set_skip.unwrap_or(1),
            wrap: false,
            size: line + LABEL_GAP,
        };
    }
    let words_fit = sample.iter().all(|t| {
        t.split_whitespace()
            .map(|w| ctx.text_width(w, font))
            .fold(0.0, f32::max)
            + 4.0
            <= slot
    });
    if words_fit && slot > font.size * 2.5 {
        let lines = sample
            .iter()
            .map(|t| wrap(ctx, t, font, slot - 4.0).len())
            .max()
            .unwrap_or(1) as f32;
        return LabelPlan {
            rotate: 0.0,
            skip: set_skip.unwrap_or(1),
            wrap: true,
            size: line * lines + LABEL_GAP,
        };
    }
    if slot >= line * 1.41 {
        return LabelPlan {
            rotate: -45.0,
            skip: set_skip.unwrap_or(1),
            wrap: false,
            size: tall(45.0, 1.0).min(max_size),
        };
    }
    let skip = set_skip.unwrap_or_else(|| (line * 1.4 / slot.max(0.001)).ceil().max(1.0) as usize);
    if fits(widest / 1.0) && widest + 4.0 <= slot * skip as f32 {
        return LabelPlan {
            rotate: 0.0,
            skip,
            wrap: false,
            size: line + LABEL_GAP,
        };
    }
    LabelPlan {
        rotate: -90.0,
        skip,
        wrap: false,
        size: tall(90.0, 1.0).min(max_size),
    }
}

/// The next step in dates that people read as regular: every few days, a
/// fortnight, a quarter.
fn nice_skip(raw: usize, months: bool) -> usize {
    let steps: &[usize] = if months {
        &[1, 2, 3, 4, 6, 12, 24, 36, 60, 120]
    } else {
        &[1, 2, 5, 7, 10, 14, 30, 60, 90, 180, 365, 730]
    };
    steps
        .iter()
        .copied()
        .find(|step| *step >= raw)
        .unwrap_or(raw)
}

/// Breaks `text` at spaces into lines no wider than `limit` where it can.
pub fn wrap(ctx: &Ctx<'_>, text: &str, font: &Font, limit: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if ctx.text_width(&format!("{line} {word}"), font) <= limit => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines.truncate(4);
    lines
}

/// Cuts `text` to `limit` with an ellipsis.
pub(crate) fn clip_text(ctx: &Ctx<'_>, text: &str, font: &Font, limit: f32) -> String {
    if ctx.text_width(text, font) <= limit {
        return text.to_string();
    }
    let mut shown: String = text.chars().take(80).collect();
    while !shown.is_empty() && ctx.text_width(&format!("{shown}…"), font) > limit {
        shown.pop();
    }
    format!("{shown}…")
}

fn grid_line(ctx: &Ctx<'_>, spec: &crate::chart::model::LineSpec) -> Option<Line> {
    Line::from_spec(spec, Some(ctx.rule()), 0.75)
}

fn draw_grids(
    ctx: &Ctx<'_>,
    sheet: &mut Sheet,
    frame: &Frame,
    groups: &[Group<'_>],
    cat_axis: Option<&Axis>,
    slots: &Slots,
    between: bool,
) {
    for group in groups {
        let Some(axis) = group.axis else { continue };
        if let Some(minor) = axis
            .minor_grid
            .as_ref()
            .and_then(|s| Line::from_spec(s, Some(Color::rgb(0.92, 0.92, 0.92)), 0.5))
        {
            let step = group.scale.step / 5.0;
            let ticks = crate::chart::scale::ticks(group.scale.min, group.scale.max, step);
            if group.scale.log.is_none() {
                for v in ticks {
                    grid_across(sheet, frame, group.scale.fraction(v), &minor);
                }
            }
        }
        if let Some(line) = axis.grid.as_ref().and_then(|s| grid_line(ctx, s)) {
            for v in group.scale.ticks() {
                grid_across(sheet, frame, group.scale.fraction(v), &line);
            }
        }
    }
    let Some(line) = cat_axis
        .and_then(|a| a.grid.as_ref())
        .and_then(|s| grid_line(ctx, s))
    else {
        return;
    };
    let count = slots.count.clamp(1, 600);
    for k in 0..=count {
        let c = if between {
            k as f32 / count as f32
        } else if count > 1 {
            k as f32 / (count - 1) as f32
        } else {
            0.5
        };
        if c > 1.0 {
            break;
        }
        let (a, b) = (frame.point(c, 0.0), frame.point(c, 1.0));
        sheet.segment(a, b, &line);
    }
}

fn grid_across(sheet: &mut Sheet, frame: &Frame, v: f32, line: &Line) {
    if !(-0.001..=1.001).contains(&v) {
        return;
    }
    sheet.segment(frame.point(0.0, v), frame.point(1.0, v), line);
}

/// The axis line to draw: stated, or a faint one where nothing says.
fn axis_line(ctx: &Ctx<'_>, axis: Option<&Axis>, fallback: bool) -> Option<Line> {
    match axis {
        Some(a) if a.deleted => None,
        Some(a) if a.has_line_spec => Line::from_spec(&a.line, Some(ctx.rule()), 0.75),
        _ if fallback => Some(Line::plain(ctx.rule(), 0.75)),
        _ => None,
    }
}

fn draw_value_axis(
    ctx: &Ctx<'_>,
    sheet: &mut Sheet,
    frame: &Frame,
    group: &Group<'_>,
    labels: &[(f64, String)],
) {
    let axis = group.axis;
    if !visible(axis) {
        return;
    }
    let p = frame.rect;
    let font = axis_font(ctx, axis);
    let tick = tick_length(axis);
    let has_grid = axis.is_some_and(|a| a.grid.is_some());
    let line = axis_line(ctx, axis, !has_grid);
    let side = group.side;
    let at = |v: f64| group.scale.fraction(v);
    let edge = match side {
        'l' => p.x,
        'r' => p.x + p.width,
        't' => p.y,
        _ => p.y + p.height,
    };
    if let Some(line) = &line {
        if matches!(side, 'l' | 'r') {
            sheet.segment((edge, p.y), (edge, p.y + p.height), line);
        } else {
            sheet.segment((p.x, edge), (p.x + p.width, edge), line);
        }
    }
    let outward = if matches!(side, 'l' | 't') { -1.0 } else { 1.0 };
    for (v, text) in labels {
        let f = at(*v);
        if !(-0.001..=1.001).contains(&f) {
            continue;
        }
        let along = if matches!(side, 'l' | 'r') {
            p.y + p.height - f * p.height
        } else {
            p.x + f * p.width
        };
        if let Some(line) = &line
            && tick > 0.0
        {
            if matches!(side, 'l' | 'r') {
                sheet.segment((edge, along), (edge + outward * tick, along), line);
            } else {
                sheet.segment((along, edge), (along, edge + outward * tick), line);
            }
        }
        if !labels_shown(axis) {
            continue;
        }
        match side {
            'l' => ctx.label(sheet, text, &font, edge - tick - LABEL_GAP, along, 1.0),
            'r' => ctx.label(sheet, text, &font, edge + tick + LABEL_GAP, along, 0.0),
            't' => ctx.label(
                sheet,
                text,
                &font,
                along,
                edge - tick - LABEL_GAP - font.size * 0.5,
                0.5,
            ),
            _ => ctx.label(
                sheet,
                text,
                &font,
                along,
                edge + tick + LABEL_GAP + font.size * 0.5,
                0.5,
            ),
        }
    }
}

struct CatDraw<'a> {
    axis: Option<&'a Axis>,
    side: char,
    slots: &'a Slots,
    names: &'a CatLabels<'a>,
    plan: &'a LabelPlan,
    font: &'a Font,
    between: bool,
    base: f64,
    scale: Option<Scale>,
}

fn draw_category_axis(ctx: &Ctx<'_>, sheet: &mut Sheet, frame: &Frame, cat: &CatDraw<'_>) {
    let axis = cat.axis;
    if !visible(axis) {
        return;
    }
    let p = frame.rect;
    let line = axis_line(ctx, axis, true);
    let tick = tick_length(axis);
    let v = cat.scale.map_or(0.0, |s| s.fraction(cat.base));
    let place = axis.map_or(LabelPlace::NextTo, |a| a.label_place);
    // Labels follow the axis line where it crosses inside the plot ("next to"),
    // and sit at the plot edge only when asked to ("low") or when the line is there.
    let beside = place == LabelPlace::NextTo && (0.02..=0.98).contains(&v);
    let line_at = |c: f32| frame.point(c, v);
    if let Some(line) = &line {
        sheet.segment(line_at(0.0), line_at(1.0), line);
    }
    let count = cat.slots.count.max(1);
    let marks = (count + 1).min(2000);
    if let (Some(line), true) = (&line, tick > 0.0) {
        let spacing = frame.cat_length() / count as f32;
        let step = (count + 1)
            .div_ceil(marks)
            .max((3.0 / spacing.max(0.001)).ceil() as usize)
            .max(1);
        for k in (0..=count).step_by(step) {
            let c = if cat.between {
                k as f32 / count as f32
            } else if count > 1 {
                k as f32 / (count - 1) as f32
            } else {
                0.5
            };
            if c > 1.0 {
                continue;
            }
            let (x, y) = line_at(c);
            let out = if frame.horizontal {
                (-tick, 0.0)
            } else {
                (0.0, tick)
            };
            sheet.segment((x, y), (x + out.0, y + out.1), line);
        }
    }
    if !labels_shown(axis) {
        return;
    }
    let font = cat.font;
    let plan = cat.plan;
    let far_label_side = place == LabelPlace::High;
    let slot_pts = frame.cat_length() / count as f32;
    let dates = cat.slots.dates.filter(|_| !frame.horizontal);
    let shown = if dates.is_some() {
        count
    } else {
        cat.names.count
    };
    for i in (0..shown).step_by(plan.skip.max(1)) {
        let slot = match dates {
            Some(_) => i as f32,
            None => cat.slots.positions.get(i).copied().unwrap_or(i as f32),
        };
        let c = if cat.between {
            (slot + 0.5) / count as f32
        } else if count > 1 {
            slot / (count - 1) as f32
        } else {
            0.5
        };
        let (x, y) = line_at(c);
        let (x_line, y_line) = line_at(0.0);
        let text = match &dates {
            Some(dates) => cat.names.date_at(dates, i),
            None => cat.names.text(i),
        };
        if text.is_empty() {
            continue;
        }
        if frame.horizontal {
            let text = clip_text(ctx, &text, font, ctx.width * 0.35);
            let near = if beside { x_line } else { p.x };
            let (edge, anchor, gap) = match (cat.side, far_label_side) {
                ('r', _) => (p.x + p.width, 0.0, tick + LABEL_GAP),
                (_, true) => (p.x + p.width, 0.0, tick + LABEL_GAP),
                _ => (near, 1.0, tick + LABEL_GAP),
            };
            let x = if anchor == 1.0 {
                edge - gap
            } else {
                edge + gap
            };
            ctx.label(sheet, &text, font, x, y, anchor);
            continue;
        }
        let top_side = cat.side == 't' || far_label_side;
        let edge = if beside {
            y_line
        } else if top_side {
            p.y
        } else {
            p.y + p.height
        };
        let dir = if top_side { -1.0 } else { 1.0 };
        if plan.rotate != 0.0 {
            let room =
                (plan.size - LABEL_GAP - tick) / plan.rotate.abs().to_radians().sin().max(0.3);
            let text = clip_text(ctx, &text, font, room.max(24.0));
            let start = edge + dir * (tick + 3.0);
            let spot = (x + font.size * 0.3 * dir.max(0.0), start + font.size * 0.4);
            ctx.label_rotated(sheet, &text, font, spot, 1.0, plan.rotate);
        } else if plan.wrap {
            let lines = wrap(
                ctx,
                &text,
                font,
                (slot_pts * plan.skip as f32 - 4.0).max(10.0),
            );
            for (n, line) in lines.iter().enumerate() {
                let middle = edge + dir * (tick + LABEL_GAP + font.size * (0.5 + 1.2 * n as f32));
                ctx.label(sheet, line, font, x, middle, 0.5);
            }
        } else {
            let middle = edge + dir * (tick + LABEL_GAP + font.size * 0.5);
            ctx.label(sheet, &text, font, x, middle, 0.5);
        }
    }
}

fn draw_axis_titles(
    ctx: &Ctx<'_>,
    sheet: &mut Sheet,
    frame: &Frame,
    groups: &[Group<'_>],
    cat_axis: Option<&Axis>,
    cat_side: char,
    area: Rect,
) {
    let p = frame.rect;
    let mut place = |title: Option<(String, Font)>, side: char| {
        let Some((text, font)) = title else { return };
        let band = font.size * 0.6 + 2.0;
        match side {
            'l' => {
                let spot = (area.x + band + font.size * 0.34, p.y + p.height / 2.0);
                ctx.label_rotated(sheet, &text, &font, spot, 0.5, -90.0);
            }
            'r' => {
                let spot = (
                    area.x + area.width - band + font.size * 0.34,
                    p.y + p.height / 2.0,
                );
                ctx.label_rotated(sheet, &text, &font, spot, 0.5, -90.0);
            }
            't' => ctx.label(sheet, &text, &font, p.x + p.width / 2.0, area.y + band, 0.5),
            _ => ctx.label(
                sheet,
                &text,
                &font,
                p.x + p.width / 2.0,
                area.y + area.height - band,
                0.5,
            ),
        }
    };
    for group in groups {
        place(title_of(ctx, group.axis), group.side);
    }
    place(title_of(ctx, cat_axis), cat_side);
}

fn layout_xy(ctx: &Ctx<'_>, area: Rect, sheet: &mut Sheet) {
    let chart = ctx.chart;
    let plots: Vec<&Plot> = chart
        .plots
        .iter()
        .filter(|p| matches!(p.kind, Kind::Scatter | Kind::Bubble))
        .collect();
    let Some(first) = plots.first() else { return };
    let value_axes: Vec<&Axis> = first
        .axes
        .iter()
        .filter_map(|id| find_axis(chart, *id))
        .filter(|a| a.kind != AxisKind::Series)
        .collect();
    let x_axis = value_axes
        .iter()
        .copied()
        .find(|a| matches!(a.position, 'b' | 't'))
        .or(value_axes.first().copied());
    let y_of = |plot: &Plot| {
        plot.axes
            .iter()
            .filter_map(|id| find_axis(chart, *id))
            .find(|a| Some(a.id) != x_axis.map(|x| x.id))
    };
    // The y axes by plot: the first is primary, another is on the right.
    let mut y_groups: Vec<(Option<&Axis>, Vec<usize>)> = Vec::new();
    for (i, plot) in plots.iter().enumerate() {
        let axis = y_of(plot);
        let at = y_groups
            .iter()
            .position(|g| g.0.map(|a| a.id) == axis.map(|a| a.id));
        match at {
            Some(at) => y_groups[at].1.push(i),
            None if y_groups.len() < 2 => y_groups.push((axis, vec![i])),
            None => y_groups[1].1.push(i),
        }
    }
    let (mut x_low, mut x_high) = (f64::INFINITY, f64::NEG_INFINITY);
    for plot in &plots {
        for s in &plot.series {
            let count = s.values.len();
            for i in 0..count {
                let x = s.xs.get(i).copied().unwrap_or((i + 1) as f64);
                if x.is_finite() {
                    x_low = x_low.min(x);
                    x_high = x_high.max(x);
                }
            }
        }
    }
    if x_low > x_high {
        (x_low, x_high) = (0.0, 1.0);
    }
    let x_font = axis_font(ctx, x_axis);
    let y_font = axis_font(ctx, y_groups.first().and_then(|g| g.0));
    let x_scale = build(
        x_low,
        x_high,
        (((area.width - 80.0) / (x_font.size * 6.0)).floor()).clamp(2.0, 10.0) as usize,
        fixed_of(x_axis),
    );
    let x_format = x_axis.and_then(|a| a.format.clone()).unwrap_or_default();
    let mut scales = Vec::new();
    let mut strips = Strips::default();
    let mut y_labels: Vec<Vec<(f64, String)>> = Vec::new();
    for (g, (axis, members)) in y_groups.iter().enumerate() {
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut source = String::new();
        for &i in members {
            for s in &plots[i].series {
                for v in s.values.iter().filter(|v| v.is_finite()) {
                    low = low.min(*v);
                    high = high.max(*v);
                }
                if source.is_empty() {
                    source = s.value_format.clone();
                }
            }
        }
        if low > high {
            (low, high) = (0.0, 1.0);
        }
        let intervals = ((area.height - 50.0) / (y_font.size * 1.4))
            .floor()
            .clamp(2.0, 10.0) as usize;
        let scale = build(low, high, intervals, fixed_of(*axis));
        let format = axis_format(*axis, &source, false);
        let texts: Vec<(f64, String)> = scale
            .ticks()
            .into_iter()
            .map(|v| (v, show(Some(&format), "General", v)))
            .collect();
        let side = if g == 0 { 'l' } else { 'r' };
        let strings: Vec<String> = texts.iter().map(|t| t.1.clone()).collect();
        strips.add(
            side,
            value_strip(ctx, side, &strings, &axis_font(ctx, *axis), *axis),
        );
        y_labels.push(texts);
        scales.push((scale, format, side));
    }
    let x_texts: Vec<(f64, String)> = x_scale
        .ticks()
        .into_iter()
        .map(|v| (v, show(Some(&x_format), "General", v)))
        .collect();
    let x_strings: Vec<String> = x_texts.iter().map(|t| t.1.clone()).collect();
    strips.add('b', value_strip(ctx, 'b', &x_strings, &x_font, x_axis));
    strips.top += y_font.size * 0.6;
    strips.right += x_texts
        .last()
        .map_or(0.0, |l| ctx.text_width(&l.1, &x_font) / 2.0)
        .min(40.0);
    let rect = plot_rect(ctx, area, strips);
    if let Spec::Color(color) = chart.plot_fill {
        sheet.rect(rect, color);
    }
    let frame = Frame {
        rect,
        horizontal: false,
        cat_reversed: false,
    };
    // Gridlines.
    for (g, (axis, _)) in y_groups.iter().enumerate() {
        if let Some(line) = axis
            .and_then(|a| a.grid.as_ref())
            .and_then(|s| grid_line(ctx, s))
        {
            for v in scales[g].0.ticks() {
                grid_across(sheet, &frame, scales[g].0.fraction(v), &line);
            }
        }
    }
    if let Some(line) = x_axis
        .and_then(|a| a.grid.as_ref())
        .and_then(|s| grid_line(ctx, s))
    {
        for v in x_scale.ticks() {
            let f = x_scale.fraction(v);
            if (-0.001..=1.001).contains(&f) {
                sheet.segment(frame.point(f, 0.0), frame.point(f, 1.0), &line);
            }
        }
    }
    let clipped = x_axis.is_some_and(|a| a.min.is_some() || a.max.is_some())
        || y_groups
            .iter()
            .any(|g| g.0.is_some_and(|a| a.min.is_some() || a.max.is_some()));
    if clipped {
        sheet.clip(Rect {
            x: rect.x - 6.0,
            y: rect.y - 6.0,
            width: rect.width + 12.0,
            height: rect.height + 12.0,
        });
    }
    let firsts = first_orders(&plots);
    let mut pending = Vec::new();
    for (g, (_, members)) in y_groups.iter().enumerate() {
        for &i in members {
            let env = XyEnv {
                ctx,
                rect,
                x: x_scale,
                y: scales[g].0,
            };
            scatter(&env, sheet, &mut pending, plots[i], firsts[i], chart.blanks);
        }
    }
    if clipped {
        sheet.restore();
    }
    // Axes: x along the bottom as an axis of values, y as in other charts.
    let x_group = Group {
        axis: x_axis,
        plots: Vec::new(),
        scale: x_scale,
        format: x_format,
        side: 'b',
    };
    draw_value_axis(ctx, sheet, &frame, &x_group, &x_texts);
    let mut groups = vec![x_group];
    for (g, (axis, _)) in y_groups.iter().enumerate() {
        let group = Group {
            axis: *axis,
            plots: Vec::new(),
            scale: scales[g].0,
            format: scales[g].1.clone(),
            side: scales[g].2,
        };
        draw_value_axis(ctx, sheet, &frame, &group, &y_labels[g]);
        groups.push(group);
    }
    draw_axis_titles(ctx, sheet, &frame, &groups, None, 'b', area);
    flush(ctx, sheet, pending);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::layout::layout;
    use crate::chart::layout::tests::{Half, chart_of, series, texts};
    use crate::chart::sheet::Prim;

    #[test]
    fn monthly_dates_get_even_slots() {
        // 2024-01-01, 2024-02-01, 2024-04-01.
        let slots = date_slots(&[45292.0, 45323.0, 45383.0]).unwrap();
        assert_eq!(slots.count, 4);
        assert_eq!(slots.positions, [0.0, 1.0, 3.0]);
    }

    #[test]
    fn daily_dates_use_their_step() {
        let slots = date_slots(&[45000.0, 45007.0, 45021.0]).unwrap();
        assert_eq!(slots.count, 4);
        assert_eq!(slots.positions, [0.0, 1.0, 3.0]);
        assert!(date_slots(&[1.0]).is_none());
        assert!(date_slots(&[1.0, 100_000.0, 100_001.0]).is_none());
    }

    fn ctx_for<'a>(chart: &'a Chart) -> Ctx<'a> {
        Ctx {
            chart,
            measure: &Half,
            width: 400.0,
            height: 300.0,
        }
    }

    #[test]
    fn crowded_labels_wrap_turn_then_thin() {
        let plot = format!(
            r#"<c:barChart><c:barDir val="col"/>{}<c:axId val="1"/><c:axId val="2"/></c:barChart>"#,
            series(0, "A", &[1.0; 4])
        );
        let chart = chart_of(&plot, "");
        let ctx = ctx_for(&chart);
        let font = ctx.font(&Default::default(), 10.0, false);
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: 300.0,
            height: 200.0,
        };
        let labels = |names: &[&str]| {
            let mut c = chart.clone();
            c.categories = names.iter().map(|s| s.to_string()).collect();
            c
        };
        let roomy = labels(&["Jan", "Feb"]);
        let cx = ctx_for(&roomy);
        let plan = plan_labels(
            &cx,
            &CatLabels::new(
                &cx,
                None,
                &Slots {
                    count: 2,
                    positions: vec![],
                    dates: None,
                },
                2,
            ),
            100.0,
            &font,
            None,
            false,
            rect,
        );
        assert_eq!((plan.rotate, plan.skip, plan.wrap), (0.0, 1, false));

        let words = labels(&["North America", "South America"]);
        let cx = ctx_for(&words);
        let plan = plan_labels(
            &cx,
            &CatLabels::new(
                &cx,
                None,
                &Slots {
                    count: 2,
                    positions: vec![],
                    dates: None,
                },
                2,
            ),
            45.0,
            &font,
            None,
            false,
            rect,
        );
        assert!(plan.wrap && plan.rotate == 0.0);

        let long = labels(&["Averyveryverylongname", "Another long name here"]);
        let cx = ctx_for(&long);
        let plan = plan_labels(
            &cx,
            &CatLabels::new(
                &cx,
                None,
                &Slots {
                    count: 2,
                    positions: vec![],
                    dates: None,
                },
                2,
            ),
            30.0,
            &font,
            None,
            false,
            rect,
        );
        assert_eq!(plan.rotate, -45.0);

        let plan = plan_labels(
            &cx,
            &CatLabels::new(
                &cx,
                None,
                &Slots {
                    count: 2,
                    positions: vec![],
                    dates: None,
                },
                2,
            ),
            9.0,
            &font,
            None,
            false,
            rect,
        );
        assert!(plan.skip >= 2 || plan.rotate == -90.0);
    }

    fn label_y(position: &str) -> f32 {
        let plot = format!(
            r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>{}<c:axId val="1"/><c:axId val="2"/></c:barChart>
            <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/>{position}<c:crossAx val="2"/></c:catAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>"#,
            series(0, "S", &[-4.0, 4.0, -2.0, 6.0])
        );
        let prims = layout(&chart_of(&plot, ""), 400.0, 300.0, &Half);
        prims
            .iter()
            .find_map(|p| match p {
                Prim::Text(l) if l.text == "Cat 0" => Some(l.y),
                _ => None,
            })
            .expect("category label")
    }

    #[test]
    fn labels_follow_the_axis_unless_low() {
        let beside = label_y("");
        let low = label_y(r#"<c:tickLblPos val="low"/>"#);
        assert!(beside < low - 20.0, "{beside} vs {low}");
    }

    #[test]
    fn a_huge_chart_stays_bounded() {
        let values: Vec<f64> = (0..20_000).map(|i| ((i * 37) % 101) as f64).collect();
        let many: String = (0..8).map(|k| series(k, "S", &values)).collect();
        let plot = format!(
            r#"<c:lineChart><c:grouping val="standard"/>{many}<c:axId val="1"/><c:axId val="2"/></c:lineChart>
            <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>"#
        );
        let chart = chart_of(&plot, "");
        let prims = layout(&chart, 500.0, 300.0, &Half);
        assert!(prims.len() < 150_000, "{} primitives", prims.len());
        assert!(texts(&prims).len() < 200);
        let bars = plot
            .replace("lineChart", "barChart")
            .replace("<c:grouping", "<c:barDir val=\"col\"/><c:grouping");
        let chart = chart_of(&bars, "");
        let prims = layout(&chart, 500.0, 300.0, &Half);
        assert!(prims.len() < 400_001);
    }

    /// `cargo test --release -- --ignored big_chart`: a chart as large as the
    /// reader accepts, parsed and laid out.
    #[test]
    #[ignore]
    fn big_chart_timing() {
        let values: Vec<f64> = (0..20_000).map(|i| ((i * 37) % 101) as f64).collect();
        let many: String = (0..64).map(|k| series(k, "S", &values)).collect();
        let plot = format!(
            r#"<c:lineChart>{many}<c:axId val="1"/><c:axId val="2"/></c:lineChart>
            <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>"#
        );
        let started = std::time::Instant::now();
        let chart = chart_of(&plot, "");
        let parsed = started.elapsed();
        let prims = layout(&chart, 500.0, 300.0, &Half);
        eprintln!(
            "{} primitives; parsed in {parsed:?}, all in {:?}",
            prims.len(),
            started.elapsed()
        );
    }

    #[test]
    fn scatter_marks_each_distinct_pixel_once() {
        let xs: String = (0..5000)
            .map(|i| format!(r#"<c:pt idx="{i}"><c:v>{}</c:v></c:pt>"#, i % 10))
            .collect();
        let ys: String = (0..5000)
            .map(|i| format!(r#"<c:pt idx="{i}"><c:v>{}</c:v></c:pt>"#, i % 7))
            .collect();
        let plot = format!(
            r#"<c:scatterChart><c:scatterStyle val="lineMarker"/><c:ser><c:idx val="0"/>
            <c:spPr><a:ln><a:noFill/></a:ln></c:spPr>
            <c:xVal><c:numLit><c:ptCount val="5000"/>{xs}</c:numLit></c:xVal>
            <c:yVal><c:numLit><c:ptCount val="5000"/>{ys}</c:numLit></c:yVal></c:ser>
            <c:axId val="1"/><c:axId val="2"/></c:scatterChart>
            <c:valAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:valAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>"#
        );
        let chart = chart_of(&plot, "");
        let prims = layout(&chart, 400.0, 300.0, &Half);
        let marks = prims
            .iter()
            .filter(|p| matches!(p, Prim::Fill { .. }))
            .count();
        assert!(marks <= 70, "{marks} markers for 70 distinct points");
        assert!(marks >= 30);
    }

    #[test]
    fn percent_stacked_axis_reads_in_percent() {
        let plot = format!(
            r#"<c:barChart><c:barDir val="col"/><c:grouping val="percentStacked"/>{}{}<c:overlap val="100"/><c:axId val="1"/><c:axId val="2"/></c:barChart>
            <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>"#,
            series(0, "A", &[1.0, 3.0]),
            series(1, "B", &[3.0, 1.0])
        );
        let chart = chart_of(&plot, "");
        let words = texts(&layout(&chart, 400.0, 300.0, &Half));
        assert!(words.contains(&"100%".to_string()), "{words:?}");
        assert!(words.contains(&"0%".to_string()));
    }
}
