//! Places the parts of a chart: background, title, legend and the plot,
//! as a list of things to draw. Nothing here needs a font file.

use crate::chart::format::format_number;
use crate::chart::model::{Chart, Kind, Legend, LegendSide, Manual, Plot, Spec, Symbol, Title};
use crate::chart::sheet::{Ctx, Font, Line, Look, Measure, Prim, Sheet, draw_mark};
use crate::chart::{cartesian, pie, radar};
use crate::types::{Color, Rect};

const PAD: f32 = 7.0;

/// The drawing list for `chart` in a `width` by `height` area.
pub fn layout(chart: &Chart, width: f32, height: f32, measure: &dyn Measure) -> Vec<Prim> {
    let mut sheet = Sheet::default();
    if !(width > 1.0 && height > 1.0 && width.is_finite() && height.is_finite()) {
        return sheet.prims;
    }
    let ctx = Ctx {
        chart,
        measure,
        width,
        height,
    };
    background(&ctx, &mut sheet);
    let mut area = Rect {
        x: PAD,
        y: PAD,
        width: width - 2.0 * PAD,
        height: height - 2.0 * PAD,
    };
    let title = title_block(&ctx, &mut area);
    let legend = legend_block(&ctx, &mut area);
    plot_area(&ctx, area, &mut sheet);
    if let Some(block) = title {
        block.draw(&ctx, &mut sheet);
    }
    if let Some(block) = legend {
        block.draw(&ctx, &mut sheet);
    }
    sheet.prims
}

fn background(ctx: &Ctx<'_>, sheet: &mut Sheet) {
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        width: ctx.width,
        height: ctx.height,
    };
    let shape = &ctx.chart.chart_shape;
    if let Spec::Color(color) = shape.fill {
        sheet.rect(whole, color);
    }
    if let Some(line) = Line::from_spec(&shape.line, None, 0.75) {
        sheet.stroke(crate::chart::sheet::polygon(&rect_points(whole)), &line);
    }
}

pub fn rect_points(rect: Rect) -> [(f32, f32); 4] {
    [
        (rect.x, rect.y),
        (rect.x + rect.width, rect.y),
        (rect.x + rect.width, rect.y + rect.height),
        (rect.x, rect.y + rect.height),
    ]
}

fn plot_area(ctx: &Ctx<'_>, area: Rect, sheet: &mut Sheet) {
    let kinds = |wanted: &[Kind]| ctx.chart.plots.iter().any(|p| wanted.contains(&p.kind));
    if area.width < 8.0 || area.height < 8.0 {
        return;
    }
    if kinds(&[Kind::Pie, Kind::Doughnut]) {
        pie::layout(ctx, area, sheet);
    } else if kinds(&[Kind::Radar]) {
        radar::layout(ctx, area, sheet);
    } else {
        cartesian::layout(ctx, area, sheet);
    }
}

/// The text to show as the chart's title.
fn title_lines(chart: &Chart) -> Option<Vec<String>> {
    let named = || {
        let mut series = chart.plots.iter().flat_map(|p| &p.series);
        let first = series.next()?;
        if series.next().is_some() {
            return None;
        }
        Some(vec![
            first.name.clone().unwrap_or_else(|| "Chart Title".into()),
        ])
    };
    match &chart.title {
        Some(title) => match &title.text {
            Some(text) => Some(text.lines.clone()),
            None => named().or_else(|| Some(vec!["Chart Title".into()])),
        },
        None if chart.auto_title => named(),
        None => None,
    }
}

struct TitleBlock {
    lines: Vec<String>,
    font: Font,
    x: f32,
    y: f32,
    anchor: f32,
}

impl TitleBlock {
    fn draw(&self, ctx: &Ctx<'_>, sheet: &mut Sheet) {
        for (i, line) in self.lines.iter().enumerate() {
            let top = self.y + i as f32 * self.font.size * 1.2;
            ctx.label(
                sheet,
                line,
                &self.font,
                self.x,
                top + self.font.size * 0.6,
                self.anchor,
            );
        }
    }
}

fn title_font(ctx: &Ctx<'_>, title: Option<&Title>) -> Font {
    let own = title.map(|t| match &t.text {
        Some(text) => text.style.over(&t.style),
        None => t.style.clone(),
    });
    let default_size = match ctx.chart.base.size {
        Some(base) => base * 1.2,
        None if ctx.chart.styled => 14.0,
        None => 18.0,
    };
    ctx.font(&own.unwrap_or_default(), default_size, true)
}

fn title_block(ctx: &Ctx<'_>, area: &mut Rect) -> Option<TitleBlock> {
    let lines = title_lines(ctx.chart)?;
    if lines.is_empty() {
        return None;
    }
    let title = ctx.chart.title.as_ref();
    let font = title_font(ctx, title);
    // A long title wraps at about four fifths of the chart, as Office's does.
    let limit = ctx.width * 0.8;
    let lines: Vec<String> = lines
        .iter()
        .take(4)
        .flat_map(|line| {
            if ctx.text_width(line, &font) <= limit {
                vec![line.clone()]
            } else {
                cartesian::wrap(ctx, line, &font, limit)
            }
        })
        .take(4)
        .collect();
    let height = font.size * 1.2 * lines.len() as f32;
    let widest = lines
        .iter()
        .map(|l| ctx.text_width(l, &font))
        .fold(0.0, f32::max);
    let manual = title.and_then(|t| t.layout);
    let (x, y, anchor) = match manual {
        Some(Manual {
            x: Some(x),
            y: Some(y),
            ..
        }) => (x * ctx.width, y * ctx.height, 0.0),
        _ => (ctx.width / 2.0, area.y, 0.5),
    };
    let overlay = title.is_some_and(|t| t.overlay);
    if manual.is_none() && !overlay {
        let used = height + 6.0;
        area.y += used;
        area.height -= used;
    }
    let x = if anchor == 0.0 {
        x.min(ctx.width - widest).max(0.0)
    } else {
        x
    };
    Some(TitleBlock {
        lines,
        font,
        x,
        y,
        anchor,
    })
}

enum Key {
    Square(Color),
    Line(Color, f32, Option<Symbol>),
    Marker(Color, Symbol),
}

struct Entry {
    text: String,
    key: Key,
}

pub fn series_name(series: &crate::chart::model::Series, fallback: usize) -> String {
    series
        .name
        .clone()
        .unwrap_or_else(|| format!("Series{}", fallback + 1))
}

fn entries(ctx: &Ctx<'_>, legend: &Legend) -> Vec<Entry> {
    let chart = ctx.chart;
    let mut out = Vec::new();
    let mut order = 0;
    for plot in &chart.plots {
        if per_category(plot) {
            let Some(series) = plot.series.first() else {
                continue;
            };
            for i in 0..series.values.len().min(200) {
                let look = ctx.look(plot, series, order, Some(i));
                let name = chart
                    .categories
                    .get(i)
                    .filter(|name| !name.is_empty())
                    .cloned()
                    .unwrap_or_else(|| (i + 1).to_string());
                out.push(Entry {
                    text: name,
                    key: Key::Square(look.fill.unwrap_or(look.base)),
                });
            }
            order += 1;
            continue;
        }
        for series in &plot.series {
            let look = ctx.look(plot, series, order, None);
            order += 1;
            out.push(Entry {
                text: series_name(series, series.index),
                key: key_for(ctx, plot, series, &look, order - 1),
            });
        }
    }
    let stacked_columns = chart.plots.iter().all(|p| {
        p.kind == Kind::Bar
            && !p.horizontal
            && p.grouping != crate::chart::model::Grouping::Clustered
    });
    if stacked_columns
        && matches!(
            legend.side,
            LegendSide::Right | LegendSide::Left | LegendSide::TopRight
        )
    {
        out.reverse();
    }
    out.truncate(400);
    out
}

fn per_category(plot: &Plot) -> bool {
    match plot.kind {
        Kind::Pie | Kind::Doughnut => true,
        Kind::Bar => plot.vary_colors && plot.series.len() == 1,
        _ => false,
    }
}

fn key_for(
    ctx: &Ctx<'_>,
    plot: &Plot,
    series: &crate::chart::model::Series,
    look: &Look,
    order: usize,
) -> Key {
    match plot.kind {
        Kind::Line | Kind::Scatter | Kind::Radar if look.fill.is_none() => {
            let mark = ctx.marker(series, order, None, look.base);
            let line = look.line.as_ref();
            match (line, mark) {
                (Some(line), mark) => Key::Line(line.color, line.width, mark.map(|m| m.symbol)),
                (None, Some(mark)) => Key::Marker(mark.fill.unwrap_or(look.base), mark.symbol),
                (None, None) => Key::Square(look.base),
            }
        }
        _ => Key::Square(look.fill.unwrap_or(look.base)),
    }
}

struct LegendBlock {
    rect: Rect,
    font: Font,
    entries: Vec<(Entry, f32, f32)>,
    outline: Option<Line>,
    fill: Option<Color>,
}

impl LegendBlock {
    fn draw(&self, ctx: &Ctx<'_>, sheet: &mut Sheet) {
        if let Some(color) = self.fill {
            sheet.rect(self.rect, color);
        }
        if let Some(line) = &self.outline {
            sheet.stroke(crate::chart::sheet::polygon(&rect_points(self.rect)), line);
        }
        let key_width = key_width(&self.font);
        for (entry, x, y) in &self.entries {
            let middle = *y + self.font.size * 0.6;
            draw_key(sheet, &entry.key, *x, middle, &self.font);
            ctx.label(
                sheet,
                &entry.text,
                &self.font,
                *x + key_width + 4.0,
                middle,
                0.0,
            );
        }
    }
}

fn key_width(font: &Font) -> f32 {
    font.size * 1.3
}

fn draw_key(sheet: &mut Sheet, key: &Key, x: f32, middle: f32, font: &Font) {
    let width = key_width(font);
    match key {
        Key::Square(color) => {
            let side = font.size * 0.75;
            sheet.rect(
                Rect {
                    x: x + (width - side) / 2.0,
                    y: middle - side / 2.0,
                    width: side,
                    height: side,
                },
                *color,
            );
        }
        Key::Line(color, line_width, symbol) => {
            let line = Line::plain(*color, line_width.clamp(1.0, 3.0));
            sheet.segment((x, middle), (x + width, middle), &line);
            if let Some(symbol) = symbol.filter(|s| *s != Symbol::None) {
                let mark = crate::chart::sheet::Mark {
                    symbol,
                    size: 5.0,
                    fill: Some(*color),
                    line: Some(Line::plain(*color, 0.75)),
                };
                draw_mark(sheet, &mark, x + width / 2.0, middle);
            }
        }
        Key::Marker(color, symbol) => {
            let mark = crate::chart::sheet::Mark {
                symbol: *symbol,
                size: 6.0,
                fill: Some(*color),
                line: Some(Line::plain(*color, 0.75)),
            };
            draw_mark(sheet, &mark, x + width / 2.0, middle);
        }
    }
}

fn legend_block(ctx: &Ctx<'_>, area: &mut Rect) -> Option<LegendBlock> {
    let legend = ctx.chart.legend.as_ref()?;
    let mut list = entries(ctx, legend);
    for at in legend.hidden.iter().copied().rev() {
        if at < list.len() {
            list.remove(at);
        }
    }
    if list.is_empty() {
        return None;
    }
    let font = ctx.font(&legend.style, 10.0, false);
    let line_height = font.size * 1.35;
    let widths: Vec<f32> = list
        .iter()
        .map(|e| key_width(&font) + 4.0 + ctx.text_width(&e.text, &font))
        .collect();
    let pad = 5.0;
    let vertical = !matches!(legend.side, LegendSide::Top | LegendSide::Bottom);
    // Where the author put it, which also says how large it is.
    let manual = legend.layout.filter(|m| m.x.is_some() && m.y.is_some());
    let stated = |share: fn(&Manual) -> Option<f32>, whole: f32| {
        let length = manual.as_ref().and_then(share)? * whole;
        (length > 20.0).then_some(length.min(whole))
    };
    let own_width = stated(|m| m.width, ctx.width);
    let own_height = stated(|m| m.height, ctx.height);
    // In a wide and low box the names stand beside each other.
    let widest = widths.iter().copied().fold(0.0, f32::max) + 14.0;
    let column = list.len() as f32 * line_height;
    let wide = own_width.is_some_and(|w| w >= 2.0 * widest)
        && own_height.is_some_and(|height| height < column);
    let vertical = vertical && !wide;
    let mut placed = Vec::new();
    let (mut width, mut height);
    if vertical {
        let tall = own_height.unwrap_or(0.0).max(area.height);
        let rows = ((tall - 2.0 * pad) / line_height).floor().max(1.0) as usize;
        let shown = list.len().min(rows);
        list.truncate(shown);
        width = widths.iter().take(shown).copied().fold(0.0, f32::max) + 2.0 * pad;
        // Other fonts than the author's may need a little more than the box.
        let most = own_width.map_or(area.width * 0.45, |own| {
            let start = manual.and_then(|m| m.x).unwrap_or(0.0) * ctx.width;
            own.max(ctx.width - start - 2.0)
        });
        width = width.min(most);
        height = shown as f32 * line_height + 2.0 * pad;
        // A name may take most of the room at the right end.
        let most = width - pad - 1.0;
        let room = most - key_width(&font) - 4.0;
        for (entry, w) in list.iter_mut().zip(&widths) {
            if *w > most {
                entry.text = cartesian::clip_text(ctx, &entry.text, &font, room.max(20.0));
            }
        }
        for (i, entry) in list.into_iter().enumerate() {
            placed.push((entry, pad, pad + i as f32 * line_height));
        }
    } else {
        let limit = (own_width.unwrap_or(area.width) - 2.0 * pad).max(40.0);
        let (mut x, mut row) = (0.0f32, 0usize);
        let mut widest = 0.0f32;
        let mut widths = widths;
        for (entry, w) in list.iter_mut().zip(widths.iter_mut()) {
            if *w > limit {
                let room = limit - key_width(&font) - 4.0;
                entry.text = cartesian::clip_text(ctx, &entry.text, &font, room.max(20.0));
                *w = key_width(&font) + 4.0 + ctx.text_width(&entry.text, &font);
            }
        }
        for (entry, w) in list.into_iter().zip(widths) {
            if x > 0.0 && x + w > limit {
                x = 0.0;
                row += 1;
            }
            placed.push((entry, pad + x, pad + row as f32 * line_height));
            x += w + 14.0;
            widest = widest.max(x - 14.0);
        }
        width = widest + 2.0 * pad;
        height = (row + 1) as f32 * line_height + 2.0 * pad;
        let most = own_height.unwrap_or(0.0).max(area.height * 0.4);
        if height > most {
            height = most;
            placed.retain(|(_, _, y)| *y + line_height <= height);
        }
    }
    let rect = match manual {
        Some(m) => Rect {
            x: m.x.unwrap_or(0.0) * ctx.width,
            y: m.y.unwrap_or(0.0) * ctx.height,
            width: own_width.unwrap_or(width),
            height: own_height.unwrap_or(height),
        },
        None => position(legend.side, *area, width, height),
    };
    if !legend.overlay {
        let side = side_of(legend.side, *area, rect);
        let (wide, tall) = room_taken(side, *area, rect);
        shrink(area, side, wide, tall);
    }
    // In a larger box the lines spread out evenly.
    let lines = ((height - 2.0 * pad) / line_height).round().max(1.0);
    let spread = ((rect.height - height) / lines).max(0.0);
    let aside = if vertical {
        0.0
    } else {
        ((rect.width - width) / 2.0).max(0.0)
    };
    let placed = placed
        .into_iter()
        .map(|(entry, x, y)| {
            let line = (y - pad) / line_height;
            let down = spread * (line + 0.5);
            (entry, rect.x + aside + x, rect.y + y + down)
        })
        .collect();
    let outline = Line::from_spec(&legend.shape.line, None, 0.75);
    let fill = match legend.shape.fill {
        Spec::Color(color) => Some(color),
        _ => None,
    };
    Some(LegendBlock {
        rect,
        font,
        entries: placed,
        outline,
        fill,
    })
}

fn position(side: LegendSide, area: Rect, width: f32, height: f32) -> Rect {
    let (x, y) = match side {
        LegendSide::Right => (
            area.x + area.width - width,
            area.y + (area.height - height) / 2.0,
        ),
        LegendSide::TopRight => (area.x + area.width - width, area.y),
        LegendSide::Left => (area.x, area.y + (area.height - height) / 2.0),
        LegendSide::Top => (area.x + (area.width - width) / 2.0, area.y),
        LegendSide::Bottom => (
            area.x + (area.width - width) / 2.0,
            area.y + area.height - height,
        ),
    };
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// The side a legend at `rect` takes its room from: the stated one, unless the
/// author moved it so that another edge gives up much less of the plot.
fn side_of(stated: LegendSide, area: Rect, rect: Rect) -> LegendSide {
    // All of the area from the legend's inner edge to that side.
    let share = |side: LegendSide| {
        let (wide, tall) = (area.width.max(1.0), area.height.max(1.0));
        match side {
            LegendSide::Top => (rect.y + rect.height - area.y) / tall,
            LegendSide::Bottom => (area.y + area.height - rect.y) / tall,
            LegendSide::Left => (rect.x + rect.width - area.x) / wide,
            _ => (area.x + area.width - rect.x) / wide,
        }
    };
    let sides = [
        LegendSide::Right,
        LegendSide::Bottom,
        LegendSide::Left,
        LegendSide::Top,
    ];
    let best = sides
        .into_iter()
        .min_by(|a, b| share(*a).total_cmp(&share(*b)));
    best.filter(|best| share(*best) * 2.0 < share(stated))
        .unwrap_or(stated)
}

/// How much of `area` a legend at `rect` takes on its side: all up to its
/// inner edge, or its own size where the author moved it past the middle.
fn room_taken(side: LegendSide, area: Rect, rect: Rect) -> (f32, f32) {
    let pick = |up_to_edge: f32, own: f32, whole: f32| {
        let taken = if up_to_edge > whole / 2.0 {
            own
        } else {
            up_to_edge
        };
        taken.clamp(0.0, whole / 2.0)
    };
    let (right, bottom) = (area.x + area.width, area.y + area.height);
    let wide = match side {
        LegendSide::Left => rect.x + rect.width - area.x,
        _ => right - rect.x,
    };
    let tall = match side {
        LegendSide::Top => rect.y + rect.height - area.y,
        _ => bottom - rect.y,
    };
    (
        pick(wide, rect.width, area.width),
        pick(tall, rect.height, area.height),
    )
}

fn shrink(area: &mut Rect, side: LegendSide, width: f32, height: f32) {
    const GAP: f32 = 6.0;
    match side {
        LegendSide::Right | LegendSide::TopRight => area.width -= width + GAP,
        LegendSide::Left => {
            area.x += width + GAP;
            area.width -= width + GAP;
        }
        LegendSide::Top => {
            area.y += height + GAP;
            area.height -= height + GAP;
        }
        LegendSide::Bottom => area.height -= height + GAP,
    }
}

/// A value as a label or axis shows it, under the format that applies.
pub fn show(format: Option<&str>, source: &str, value: f64) -> String {
    format_number(format.filter(|f| !f.is_empty()).unwrap_or(source), value)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::chart::model::fake::Plain;
    use crate::chart::model::{Parsed, Theme, parse};
    use crate::chart::sheet::Label;
    use crate::package::Node;

    /// Half an em per character.
    pub struct Half;

    impl Measure for Half {
        fn width(&self, text: &str, _face: &str, size: f32, _bold: bool) -> f32 {
            text.chars().count() as f32 * size * 0.5
        }
    }

    pub fn chart_of(plots: &str, extra: &str) -> Chart {
        let xml = format!(
            r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"
            xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart>{extra}
            <c:plotArea>{plots}</c:plotArea></c:chart></c:chartSpace>"#
        );
        match parse(&xml, &Plain) {
            Some(Parsed::Chart(chart)) => *chart,
            _ => panic!("not a chart"),
        }
    }

    pub fn series(index: usize, name: &str, values: &[f64]) -> String {
        let points: String = values
            .iter()
            .enumerate()
            .map(|(i, v)| format!(r#"<c:pt idx="{i}"><c:v>{v}</c:v></c:pt>"#))
            .collect();
        let cats: String = (0..values.len())
            .map(|i| format!(r#"<c:pt idx="{i}"><c:v>Cat {i}</c:v></c:pt>"#))
            .collect();
        format!(
            r#"<c:ser><c:idx val="{index}"/><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>{name}</c:v></c:pt></c:strCache></c:strRef></c:tx>
            <c:cat><c:strRef><c:strCache><c:ptCount val="{n}"/>{cats}</c:strCache></c:strRef></c:cat>
            <c:val><c:numRef><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{n}"/>{points}</c:numCache></c:numRef></c:val></c:ser>"#,
            n = values.len()
        )
    }

    pub fn texts(prims: &[Prim]) -> Vec<String> {
        prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text(label) => Some(label.text.clone()),
                _ => None,
            })
            .collect()
    }

    const AXES: &str = r#"<c:axId val="1"/><c:axId val="2"/></c:barChart>
        <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
        <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:majorGridlines/><c:crossAx val="1"/></c:valAx>"#;

    #[test]
    fn a_bar_chart_gets_title_legend_labels_and_bars() {
        let plot = format!(
            r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>{}{}{AXES}"#,
            series(0, "North", &[1.0, 2.0, 4.5]),
            series(1, "South", &[2.0, 3.0, 1.0])
        );
        let extra = r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>"#;
        let mut chart = chart_of(&plot, extra);
        chart.legend = Some(Legend::default());
        let prims = layout(&chart, 400.0, 300.0, &Half);
        let words = texts(&prims);
        for expected in ["Sales", "North", "South", "Cat 0", "Cat 2", "0", "5"] {
            assert!(
                words.iter().any(|w| w == expected),
                "missing {expected}: {words:?}"
            );
        }
        let bars = prims
            .iter()
            .filter(|p| matches!(p, Prim::Fill { color, .. } if color.alpha == 1.0))
            .count();
        assert!(bars >= 6, "only {bars} fills");
    }

    #[test]
    fn everything_stays_inside_the_chart() {
        let plot = format!(
            r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>{}{AXES}"#,
            series(0, "A", &[10.0, 20.0, 30.0, 25.0, 12.0, 8.0])
        );
        let chart = chart_of(&plot, "");
        let prims = layout(&chart, 300.0, 200.0, &Half);
        for prim in &prims {
            if let Prim::Text(label) = prim {
                assert!(label.x > -5.0 && label.x < 305.0, "{label:?}");
                assert!(label.y > 0.0 && label.y < 205.0, "{label:?}");
            }
        }
    }

    #[test]
    fn tiny_or_empty_charts_draw_nothing_odd() {
        let chart = chart_of(r#"<c:lineChart><c:ser><c:val/></c:ser></c:lineChart>"#, "");
        let _ = layout(&chart, 300.0, 200.0, &Half);
        assert!(layout(&chart, 0.0, 10.0, &Half).is_empty());
        assert!(layout(&chart, f32::NAN, 10.0, &Half).is_empty());
        let _ = layout(&chart, 12.0, 12.0, &Half);
    }

    #[test]
    fn the_only_series_names_an_untitled_chart() {
        let plot = format!(
            r#"<c:barChart><c:barDir val="col"/>{}{AXES}"#,
            series(0, "Revenue", &[1.0, 2.0])
        );
        let chart = chart_of(&plot, r#"<c:autoTitleDeleted val="0"/>"#);
        assert!(texts(&layout(&chart, 300.0, 200.0, &Half)).contains(&"Revenue".to_string()));
        let chart = chart_of(&plot, r#"<c:autoTitleDeleted val="1"/>"#);
        assert!(!texts(&layout(&chart, 300.0, 200.0, &Half)).contains(&"Revenue".to_string()));
    }

    fn fills(prims: &[Prim]) -> Vec<Rect> {
        prims
            .iter()
            .filter_map(|p| match p {
                Prim::Fill { path, .. } => bounds(path),
                _ => None,
            })
            .collect()
    }

    fn bounds(path: &crate::types::Path) -> Option<Rect> {
        use crate::types::Segment;
        let points: Vec<_> = path
            .0
            .iter()
            .filter_map(|s| match s {
                Segment::Move(p) | Segment::Line(p) | Segment::Curve(_, _, p) => Some(*p),
                Segment::Close => None,
            })
            .collect();
        let (x0, x1) = points
            .iter()
            .fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.x), a.1.max(p.x)));
        let (y0, y1) = points
            .iter()
            .fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.y), a.1.max(p.y)));
        (x0 <= x1).then_some(Rect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    }

    fn column_chart(settings: &str, count: usize, extra: &str) -> Chart {
        let plot = format!(
            r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>{}{}{settings}{AXES}"#,
            series(0, "A", &vec![10.0; count]),
            series(1, "B", &vec![10.0; count]),
        );
        chart_of(&plot, extra)
    }

    #[test]
    fn gap_and_overlap_set_the_bar_widths() {
        let chart = column_chart(r#"<c:gapWidth val="100"/>"#, 1, "");
        let rects = fills(&layout(&chart, 400.0, 300.0, &Half));
        let bars: Vec<&Rect> = rects.iter().filter(|r| r.height > 20.0).collect();
        assert_eq!(bars.len(), 2);
        // Two bars and a gap as wide as one bar fill the slot: 3 bar widths.
        let slot_width = bars[0].width * 3.0;
        let group = bars[1].x + bars[1].width - bars[0].x;
        assert!((group - bars[0].width * 2.0).abs() < 0.5);
        assert!((bars[0].width - bars[1].width).abs() < 0.01);
        assert!(slot_width > 30.0);

        let chart = column_chart(r#"<c:gapWidth val="100"/><c:overlap val="100"/>"#, 1, "");
        let rects = fills(&layout(&chart, 400.0, 300.0, &Half));
        let bars: Vec<&Rect> = rects.iter().filter(|r| r.height > 20.0).collect();
        assert!(
            (bars[0].x - bars[1].x).abs() < 0.01,
            "full overlap stacks the bars"
        );
        assert!(
            bars[0].width > bars[1].width * 1.9 || (bars[0].width - bars[1].width).abs() < 0.01
        );
    }

    #[test]
    fn legends_take_their_side() {
        let side = |pos: &str| {
            let mut chart = column_chart("", 2, "");
            chart.legend = Some(Legend {
                side: match pos {
                    "l" => LegendSide::Left,
                    "t" => LegendSide::Top,
                    "b" => LegendSide::Bottom,
                    _ => LegendSide::Right,
                },
                ..Legend::default()
            });
            let prims = layout(&chart, 400.0, 300.0, &Half);
            prims
                .iter()
                .find_map(|p| match p {
                    Prim::Text(l) if l.text == "A" => Some((l.x, l.y)),
                    _ => None,
                })
                .unwrap()
        };
        assert!(side("r").0 > 300.0);
        assert!(side("l").0 < 100.0);
        assert!(side("t").1 < 60.0);
        assert!(side("b").1 > 240.0);
    }

    #[test]
    fn a_legend_put_by_hand_takes_its_room_from_the_plot() {
        let bars_end = |layout_xml: &str, overlay: u8| {
            let legend = format!(
                r#"<c:legend><c:legendPos val="r"/><c:layout><c:manualLayout><c:xMode val="edge"/><c:yMode val="edge"/>{layout_xml}</c:manualLayout></c:layout><c:overlay val="{overlay}"/></c:legend>"#
            );
            let rects = fills(&layout(&column_chart("", 2, &legend), 400.0, 300.0, &Half));
            let bars = rects.iter().filter(|r| r.height > 20.0);
            bars.map(|r| r.x + r.width).fold(0.0, f32::max)
        };
        let put = r#"<c:x val="0.6"/><c:y val="0.4"/><c:w val="0.3"/><c:h val="0.3"/>"#;
        let low = r#"<c:x val="0.6"/><c:y val="0.1"/><c:w val="0.35"/><c:h val="0.07"/>"#;
        let legend = format!(
            r#"<c:legend><c:legendPos val="r"/><c:layout><c:manualLayout>{low}</c:manualLayout></c:layout></c:legend>"#
        );
        let words = texts(&layout(&column_chart("", 2, &legend), 400.0, 300.0, &Half));
        assert!(
            ["A", "B"]
                .iter()
                .all(|name| words.iter().any(|w| w == name))
        );
        let corner = Rect {
            x: 330.0,
            y: 150.0,
            width: 60.0,
            height: 140.0,
        };
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 300.0,
        };
        let side = side_of(LegendSide::Bottom, whole, corner);
        assert!(matches!(side, LegendSide::Right));
        assert!(bars_end(put, 0) < 240.0);
        assert!(bars_end(put, 1) > 300.0);
    }

    #[test]
    fn value_labels_use_their_format() {
        let labels = r#"<c:dLbls><c:numFmt formatCode="0.0%" sourceLinked="0"/><c:showVal val="1"/></c:dLbls>"#;
        let chart = column_chart(labels, 2, "");
        let words = texts(&layout(&chart, 400.0, 300.0, &Half));
        assert!(words.iter().any(|w| w == "1000.0%"), "{words:?}");
    }

    #[test]
    fn missing_points_break_a_line() {
        let ser = r#"<c:ser><c:idx val="0"/><c:val><c:numLit><c:ptCount val="5"/>
            <c:pt idx="0"><c:v>1</c:v></c:pt><c:pt idx="1"><c:v>2</c:v></c:pt>
            <c:pt idx="3"><c:v>2</c:v></c:pt><c:pt idx="4"><c:v>1</c:v></c:pt></c:numLit></c:val><c:marker><c:symbol val="none"/></c:marker></c:ser>"#;
        let plot = format!(
            r#"<c:lineChart>{ser}<c:axId val="1"/><c:axId val="2"/></c:lineChart>
            <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>"#
        );
        let strokes = |blanks: &str| {
            let chart = chart_of(&plot, blanks);
            layout(&chart, 400.0, 300.0, &Half)
                .iter()
                .filter(|p| matches!(p, Prim::Stroke { width, .. } if *width > 2.0))
                .count()
        };
        assert_eq!(strokes(r#"<c:dispBlanksAs val="gap"/>"#), 2);
        assert_eq!(strokes(r#"<c:dispBlanksAs val="span"/>"#), 1);
        assert_eq!(strokes(r#"<c:dispBlanksAs val="zero"/>"#), 1);
    }

    #[test]
    fn a_manual_plot_layout_places_the_plot() {
        let mut chart = column_chart("", 2, "");
        chart.plot_layout = Some(Manual {
            x: Some(0.5),
            y: Some(0.25),
            width: Some(0.4),
            height: Some(0.5),
            inner: true,
        });
        let rects = fills(&layout(&chart, 400.0, 300.0, &Half));
        let bars: Vec<&Rect> = rects.iter().filter(|r| r.height > 5.0).collect();
        assert!(
            bars.iter()
                .all(|r| r.x >= 200.0 - 0.1 && r.x + r.width <= 360.0 + 0.1)
        );
        assert!(
            bars.iter()
                .all(|r| r.y >= 75.0 - 0.1 && r.y + r.height <= 225.0 + 0.1)
        );
    }

    #[test]
    fn a_second_value_axis_gets_its_own_scale() {
        let plot = format!(
            r#"<c:barChart><c:barDir val="col"/>{}<c:axId val="1"/><c:axId val="2"/></c:barChart>
            <c:lineChart>{}<c:axId val="3"/><c:axId val="4"/></c:lineChart>
            <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>
            <c:catAx><c:axId val="3"/><c:scaling/><c:delete val="1"/><c:axPos val="b"/><c:crossAx val="4"/></c:catAx>
            <c:valAx><c:axId val="4"/><c:scaling/><c:axPos val="r"/><c:crosses val="max"/><c:crossAx val="3"/></c:valAx>"#,
            series(0, "Big", &[1000.0, 2000.0, 1500.0]),
            series(1, "Small", &[0.1, 0.4, 0.2])
        );
        let chart = chart_of(&plot, "");
        let prims = layout(&chart, 400.0, 300.0, &Half);
        let labels: Vec<_> = prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text(l) => Some((l.text.clone(), l.x)),
                _ => None,
            })
            .collect();
        assert!(
            labels.iter().any(|(t, x)| t == "2500" && *x < 100.0),
            "{labels:?}"
        );
        assert!(
            labels.iter().any(|(t, x)| t == "0.45" && *x > 300.0),
            "{labels:?}"
        );
    }

    #[test]
    fn date_axes_show_dates_in_their_format() {
        let ser = r#"<c:ser><c:idx val="0"/><c:cat><c:numRef><c:numCache><c:formatCode>mmm-yy</c:formatCode><c:ptCount val="3"/>
            <c:pt idx="0"><c:v>45292</c:v></c:pt><c:pt idx="1"><c:v>45323</c:v></c:pt><c:pt idx="2"><c:v>45352</c:v></c:pt></c:numCache></c:numRef></c:cat>
            <c:val><c:numLit><c:ptCount val="3"/><c:pt idx="0"><c:v>1</c:v></c:pt><c:pt idx="1"><c:v>3</c:v></c:pt><c:pt idx="2"><c:v>2</c:v></c:pt></c:numLit></c:val></c:ser>"#;
        let plot = format!(
            r#"<c:lineChart>{ser}<c:axId val="1"/><c:axId val="2"/></c:lineChart>
            <c:dateAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:dateAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>"#
        );
        let words = texts(&layout(&chart_of(&plot, ""), 400.0, 300.0, &Half));
        assert!(words.contains(&"Jan-24".to_string()), "{words:?}");
        assert!(words.contains(&"Feb-24".to_string()));
    }

    #[test]
    fn bars_in_three_dimensions_keep_their_height_and_gain_two_sides() {
        let plot = format!(
            r#"<c:bar3DChart><c:barDir val="col"/>{}<c:axId val="1"/><c:axId val="2"/><c:axId val="3"/></c:bar3DChart>
            <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>
            <c:serAx><c:axId val="3"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:serAx>"#,
            series(0, "S", &[3.0, 5.0])
        );
        let rects = fills(&layout(&chart_of(&plot, ""), 400.0, 300.0, &Half));
        let fronts: Vec<&Rect> = rects.iter().filter(|r| r.height > 10.0).collect();
        assert!(fronts.len() >= 2 && rects.len() >= 6, "{rects:?}");
        let flat = plot.replace("bar3DChart", "barChart");
        let flat = fills(&layout(&chart_of(&flat, ""), 400.0, 300.0, &Half));
        for bar in flat.iter().filter(|r| r.height > 10.0) {
            assert!(rects.contains(bar));
        }
    }

    /// A deck whose main text colour is white, as on a dark slide.
    struct Dark;

    impl Theme for Dark {
        fn color(&self, node: Node<'_>) -> Option<Color> {
            Plain.color(node)
        }

        fn named(&self, name: &str) -> Option<Color> {
            (name == "tx1").then_some(Color::WHITE)
        }

        fn typeface(&self, name: &str) -> String {
            Plain.typeface(name)
        }
    }

    const BARS: &str = r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/>SER<c:axId val="1"/><c:axId val="2"/></c:barChart>
        <c:catAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx>
        <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:majorGridlines/><c:crossAx val="1"/></c:valAx>"#;

    fn drawn(title: &str, theme: &dyn Theme) -> Vec<Prim> {
        let plot = BARS.replace("SER", &series(0, "S", &[3.0, 5.0]));
        let xml = format!(
            r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"
            xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart>{title}
            <c:plotArea>{plot}</c:plotArea></c:chart></c:chartSpace>"#
        );
        let Some(Parsed::Chart(chart)) = parse(&xml, theme) else {
            panic!("not a chart")
        };
        layout(&chart, 400.0, 300.0, &Half)
    }

    fn label_of<'a>(prims: &'a [Prim], text: &str) -> &'a Label {
        prims
            .iter()
            .find_map(|p| match p {
                Prim::Text(l) if l.text == text => Some(l),
                _ => None,
            })
            .expect("label")
    }

    const TITLE: &str = r#"<c:title><c:tx><c:rich><a:p><a:r>RUN<a:t>Hello</a:t></a:r></a:p></c:rich></c:tx></c:title>"#;

    #[test]
    fn an_unstyled_title_is_bold_black() {
        let prims = drawn(&TITLE.replace("RUN", ""), &Plain);
        let title = label_of(&prims, "Hello");
        assert!(title.bold);
        assert_eq!(title.color, Color::BLACK);
        assert!(!label_of(&prims, "Cat 0").bold);
        assert_eq!(label_of(&prims, "Cat 0").color, Color::BLACK);
    }

    #[test]
    fn stated_title_properties_win_piece_by_piece() {
        let red = r#"<a:rPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr>"#;
        let prims = drawn(&TITLE.replace("RUN", red), &Plain);
        let title = label_of(&prims, "Hello");
        assert!(title.bold, "colour stated, weight not");
        assert_eq!(title.color, Color::rgb(1.0, 0.0, 0.0));
        let plain = drawn(&TITLE.replace("RUN", r#"<a:rPr b="0"/>"#), &Plain);
        assert!(!label_of(&plain, "Hello").bold);
    }

    #[test]
    fn dark_slides_get_light_text_and_rules() {
        let prims = drawn(&TITLE.replace("RUN", ""), &Dark);
        assert_eq!(label_of(&prims, "Hello").color, Color::WHITE);
        assert_eq!(label_of(&prims, "Cat 0").color, Color::WHITE);
        let light = drawn("", &Plain);
        let rule = |prims: &[Prim]| {
            prims.iter().find_map(|p| match p {
                Prim::Stroke { color, .. } if color.red > 0.0 && color.red < 1.0 => Some(color.red),
                _ => None,
            })
        };
        assert!(rule(&light).unwrap() > 0.4);
        let dark = drawn("", &Dark);
        assert!(rule(&dark).unwrap() < 1.0);
    }

    #[test]
    fn style_numbers_come_from_the_newer_element_first() {
        let xml = |inner: &str| {
            format!(
                r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:mc="m" xmlns:c14="c">{inner}<c:chart><c:plotArea><c:lineChart><c:ser><c:idx val="0"/><c:val><c:numLit><c:pt idx="0"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser></c:lineChart></c:plotArea></c:chart></c:chartSpace>"#
            )
        };
        let style = |inner: &str| match parse(&xml(inner), &Plain) {
            Some(Parsed::Chart(chart)) => chart.style,
            _ => panic!("not a chart"),
        };
        assert_eq!(style(""), 2);
        assert_eq!(style(r#"<c:style val="18"/>"#), 18);
        let both = r#"<mc:AlternateContent><mc:Choice><c14:style val="118"/></mc:Choice><mc:Fallback><c:style val="18"/></mc:Fallback></mc:AlternateContent>"#;
        assert_eq!(style(both), 18);
        assert_eq!(crate::chart::sheet::style_line_width(2), 2.25);
        assert_eq!(crate::chart::sheet::style_line_width(18), 3.75);
        assert!(crate::chart::sheet::intense(18) && !crate::chart::sheet::intense(2));
    }

    #[test]
    fn numeric_categories_show_as_their_format_says() {
        let plot = r#"<c:radarChart><c:radarStyle val="marker"/><c:ser><c:idx val="0"/>
            <c:cat><c:numRef><c:numCache><c:formatCode>m/d/yy</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>37261.0</c:v></c:pt><c:pt idx="1"><c:v>37262.0</c:v></c:pt></c:numCache></c:numRef></c:cat>
            <c:val><c:numLit><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>4</c:v></c:pt></c:numLit></c:val></c:ser></c:radarChart>"#;
        let chart = chart_of(plot, "");
        assert_eq!(chart.categories, ["1/5/02", "1/6/02"]);
    }

    #[test]
    fn a_crowded_date_axis_leans_its_labels() {
        let days: String = (0..60)
            .map(|i| format!(r#"<c:pt idx="{i}"><c:v>{}</c:v></c:pt>"#, 43000 + i))
            .collect();
        let vals: String = (0..60)
            .map(|i| format!(r#"<c:pt idx="{i}"><c:v>{i}</c:v></c:pt>"#))
            .collect();
        let plot = format!(
            r#"<c:lineChart><c:ser><c:idx val="0"/><c:cat><c:numRef><c:numCache><c:formatCode>m/d/yy</c:formatCode><c:ptCount val="60"/>{days}</c:numCache></c:numRef></c:cat>
            <c:val><c:numRef><c:numCache><c:ptCount val="60"/>{vals}</c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:lineChart>
            <c:dateAx><c:axId val="1"/><c:scaling/><c:axPos val="b"/><c:crossAx val="2"/></c:dateAx>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx>"#
        );
        let prims = layout(&chart_of(&plot, ""), 220.0, 200.0, &Half);
        let leaning = prims
            .iter()
            .filter(|p| matches!(p, Prim::Text(l) if l.rotate == -45.0))
            .count();
        assert!(leaning >= 2, "{leaning}");
    }

    #[test]
    fn a_long_title_wraps_inside_the_chart() {
        let long = "Employment of workers with a Bachelors degree or better grew at a rate over the past two decades";
        let extra = format!(
            r#"<c:title><c:tx><c:rich><a:p><a:r><a:t>{long}</a:t></a:r></a:p></c:rich></c:tx></c:title>"#
        );
        let plot = BARS.replace("SER", &series(0, "S", &[3.0, 5.0]));
        let prims = layout(&chart_of(&plot, &extra), 400.0, 300.0, &Half);
        let titles: Vec<&Label> = prims
            .iter()
            .filter_map(|p| match p {
                Prim::Text(l) if l.bold && l.size > 12.0 => Some(l),
                _ => None,
            })
            .collect();
        assert!(titles.len() >= 2, "{}", titles.len());
        for t in titles {
            assert!(t.text.chars().count() as f32 * t.size * 0.5 <= 400.0 * 0.8 + 1.0);
        }
    }

    #[test]
    fn a_title_without_text_over_many_series_says_chart_title() {
        let both = format!("{}{}", series(0, "A", &[1.0]), series(1, "B", &[2.0]));
        let plot = BARS.replace("SER", &both);
        let prims = layout(&chart_of(&plot, "<c:title/>"), 300.0, 200.0, &Half);
        assert!(texts(&prims).contains(&"Chart Title".to_string()));
        let none = layout(&chart_of(&plot, ""), 300.0, 200.0, &Half);
        assert!(!texts(&none).contains(&"Chart Title".to_string()));
    }

    #[test]
    fn a_long_legend_name_is_cut_to_the_chart() {
        let long = "A legend entry far too long to fit beside the plot of this small chart";
        let plot = BARS.replace("SER", &series(0, long, &[3.0, 5.0]));
        let prims = layout(
            &chart_of(&plot, r#"<c:legend><c:legendPos val="r"/></c:legend>"#),
            300.0,
            200.0,
            &Half,
        );
        let entry = prims
            .iter()
            .find_map(|p| match p {
                Prim::Text(l) if l.text.starts_with("A legend") => Some(l),
                _ => None,
            })
            .expect("legend entry");
        assert!(entry.text.ends_with('\u{2026}'));
        assert!(entry.x + entry.text.chars().count() as f32 * entry.size * 0.5 <= 300.0);
    }

    #[test]
    fn radar_names_stay_inside_the_chart() {
        let plot = r#"<c:radarChart><c:radarStyle val="marker"/><c:ser><c:idx val="0"/>
            <c:cat><c:strLit><c:ptCount val="3"/><c:pt idx="0"><c:v>A very long category name number zero</c:v></c:pt><c:pt idx="1"><c:v>B</c:v></c:pt><c:pt idx="2"><c:v>C</c:v></c:pt></c:strLit></c:cat>
            <c:val><c:numLit><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>4</c:v></c:pt><c:pt idx="2"><c:v>2</c:v></c:pt></c:numLit></c:val></c:ser></c:radarChart>"#;
        let prims = layout(&chart_of(plot, ""), 300.0, 300.0, &Half);
        for p in &prims {
            if let Prim::Text(l) = p
                && l.text.chars().count() > 1
            {
                let width = l.text.chars().count() as f32 * l.size * 0.5;
                let left = l.x - l.anchor * width;
                assert!(
                    left >= -0.5 && left + width <= 300.5,
                    "{} at {}",
                    l.text,
                    l.x
                );
            }
        }
    }
}
