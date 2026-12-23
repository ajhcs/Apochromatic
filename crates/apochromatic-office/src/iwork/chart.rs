//! Hands a document's charts to the drawing of PowerPoint's.

use apochromatic_iwork::model::{self, ChartAxis, ChartKind};

use super::draw::color;
use crate::chart::model::{
    Axis, AxisKind, Blanks, Chart, Grouping, Kind, LabelPlace, LabelSide, Labels, Legend,
    LegendSide, LineSpec, Manual, Marker, Plot, Series, Shape, Spec, Symbol, Text, TextStyle, Tick,
    Title,
};
use crate::slide::Render;
use crate::types::{Color, Rect};

/// Apple's colors for a chart that names none.
const ACCENTS: [Color; 6] = [
    Color::rgb(0.0, 0.64, 1.0),
    Color::rgb(0.38, 0.85, 0.22),
    Color::rgb(0.97, 0.73, 0.0),
    Color::rgb(1.0, 0.39, 0.31),
    Color::rgb(0.94, 0.26, 0.58),
    Color::rgb(0.57, 0.57, 0.57),
];

fn line(from: &model::Stroke) -> LineSpec {
    let width = from.width.max(0.1);
    LineSpec {
        paint: Spec::Color(color(from.color)),
        width: Some(width),
        dash: from.dash.iter().map(|length| length / width).collect(),
    }
}

fn kind(from: ChartKind) -> Kind {
    match from {
        ChartKind::Bar => Kind::Bar,
        ChartKind::Line => Kind::Line,
        ChartKind::Area => Kind::Area,
        ChartKind::Pie => Kind::Pie,
        ChartKind::Donut => Kind::Doughnut,
        ChartKind::Scatter => Kind::Scatter,
        ChartKind::Bubble => Kind::Bubble,
        ChartKind::Radar => Kind::Radar,
    }
}

fn labels(share: bool) -> Labels {
    Labels {
        value: !share,
        percent: share,
        side: share.then_some(LabelSide::Center),
        linked: true,
        ..Labels::default()
    }
}

fn text_style(from: &model::CharStyle) -> TextStyle {
    TextStyle {
        size: Some(from.size),
        bold: Some(from.bold || from.font.contains("Bold")),
        color: Some(color(from.color)),
        typeface: Some(from.font.to_string()),
        rotation: None,
    }
}

fn title(text: &str, style: TextStyle) -> Title {
    Title {
        text: Some(Text {
            lines: text.lines().map(str::to_owned).collect(),
            style,
        }),
        ..Title::default()
    }
}

fn axis(from: &ChartAxis, id: i64, kind: AxisKind, position: char) -> Axis {
    Axis {
        id,
        kind,
        position,
        min: from.min,
        max: from.max,
        grid: from.grid.as_ref().map(line),
        tick: Tick::None,
        label_place: if from.hidden {
            LabelPlace::Hidden
        } else {
            LabelPlace::NextTo
        },
        title: from
            .title
            .as_deref()
            .map(|text| title(text, TextStyle::default())),
        ..Axis::default()
    }
}

fn series(from: &model::Series, index: usize, own: ChartKind) -> Series {
    let fill = from
        .fill
        .map_or(Spec::Auto, |fill| Spec::Color(color(fill)));
    let as_line = matches!(own, ChartKind::Line | ChartKind::Radar);
    let stroke = match (&from.stroke, as_line) {
        (Some(stroke), _) => line(stroke),
        (None, true) => LineSpec {
            paint: fill,
            width: Some(2.0),
            dash: Vec::new(),
        },
        (None, false) => LineSpec {
            paint: Spec::Off,
            ..LineSpec::default()
        },
    };
    let ink = if as_line { stroke.paint } else { fill };
    let shape = Shape { fill, line: stroke };
    Series {
        index,
        name: Some(from.name.clone()),
        values: from.values.clone(),
        xs: from.xs.clone(),
        sizes: from.sizes.clone(),
        marker: Marker {
            symbol: if from.symbol {
                Symbol::Circle
            } else {
                Symbol::None
            },
            size: 6.0,
            shape: Shape {
                fill: ink,
                line: LineSpec {
                    paint: Spec::Off,
                    ..LineSpec::default()
                },
            },
        },
        shape,
        labels: from.labels.then(|| labels(false)),
        ..Series::default()
    }
}

fn plot(from: &model::Chart, own: ChartKind, series: Vec<Series>, axes: Vec<i64>) -> Plot {
    Plot {
        kind: kind(own),
        series,
        axes,
        horizontal: from.horizontal,
        grouping: if from.stacked {
            Grouping::Stacked
        } else {
            Grouping::Clustered
        },
        gap: from.group_gap,
        overlap: Some(if from.stacked { 100.0 } else { -from.bar_gap }),
        vary_colors: false,
        hole: 60.0,
        first_angle: 0.0,
        lines: false,
        smooth: false,
        filled: false,
        bubble_scale: 100.0,
        labels: None,
        tilt: None,
    }
}

/// Where a value axis ends: as many round steps up as it is divided into.
fn limits(from: &model::Chart) -> (Option<f64>, Option<f64>, Option<f64>) {
    let steps = f64::from(from.values.steps.unwrap_or(4));
    let mut sums: Vec<(f64, f64)> = Vec::new();
    let (mut low, mut high) = (0.0f64, 0.0f64);
    for series in from.series.iter().filter(|series| !series.second) {
        for (at, value) in series.values.iter().enumerate() {
            if !value.is_finite() {
                continue;
            }
            let mut value = *value;
            if from.stacked {
                if sums.len() <= at {
                    sums.resize(at + 1, (0.0, 0.0));
                }
                let sum = if value < 0.0 {
                    &mut sums[at].0
                } else {
                    &mut sums[at].1
                };
                *sum += value;
                value = *sum;
            }
            low = low.min(value);
            high = high.max(value);
        }
    }
    if from.values.min.is_some() || from.values.max.is_some() {
        let (low, high) = (
            from.values.min.unwrap_or(low),
            from.values.max.unwrap_or(high),
        );
        return (Some(low), Some(high), Some((high - low) / steps));
    }
    let rough = (high - low) / steps;
    if low < 0.0 || !(rough.is_finite() && rough > 0.0) {
        return (None, None, None);
    }
    let unit = 10f64.powf(rough.log10().floor());
    let step = [1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 7.5, 8.0, 10.0]
        .into_iter()
        .map(|times| times * unit)
        .find(|step| *step >= rough * 0.999_999)
        .unwrap_or(unit * 10.0);
    (Some(0.0), Some(step * steps), Some(step))
}

/// The chart in the shape PowerPoint's come in, with this much room around
/// the frame.
fn converted(from: &model::Chart, frame: (f32, f32), room: f32) -> Chart {
    let (width, height) = (frame.0 + 2.0 * room, frame.1 + 2.0 * room);
    let round = matches!(from.kind, ChartKind::Pie | ChartKind::Donut);
    let mut categories = from.categories.clone();
    let mut plots = Vec::new();
    let mut axes = Vec::new();
    if round {
        // Each series is a slice, as large as its first value.
        let mut one = Series {
            values: from
                .series
                .iter()
                .map(|series| series.values.first().copied().unwrap_or(f64::NAN))
                .collect(),
            labels: Some(labels(true)),
            ..Series::default()
        };
        for (index, slice) in from.series.iter().enumerate() {
            if let Some(fill) = slice.fill {
                let shape = Shape {
                    fill: Spec::Color(color(fill)),
                    ..Shape::default()
                };
                one.points.insert(index, shape);
            }
        }
        categories = from
            .series
            .iter()
            .map(|series| series.name.clone())
            .collect();
        let mut plot = plot(from, from.kind, vec![one], Vec::new());
        plot.vary_colors = true;
        plots.push(plot);
    } else {
        // Series drawn another way than the rest get a plot of their own.
        let mut parts: Vec<(ChartKind, bool, Vec<Series>)> = Vec::new();
        for (index, one) in from.series.iter().enumerate() {
            let own = one.kind.unwrap_or(from.kind);
            let made = series(one, index, own);
            match parts
                .iter_mut()
                .find(|part| part.0 == own && part.1 == one.second)
            {
                Some(part) => part.2.push(made),
                None => parts.push((own, one.second, vec![made])),
            }
        }
        let second = parts.iter().any(|part| part.1);
        for (own, second, series) in parts {
            let ids = if second { vec![3, 4] } else { vec![1, 2] };
            plots.push(plot(from, own, series, ids));
        }
        let points = matches!(from.kind, ChartKind::Scatter | ChartKind::Bubble);
        let across = if points {
            AxisKind::Value
        } else {
            AxisKind::Category
        };
        let (low, side) = if from.horizontal {
            ('l', 'b')
        } else {
            ('b', 'l')
        };
        let mut first = axis(&from.across, 1, across, low);
        first.reversed = from.horizontal;
        let mut values = axis(&from.values, 2, AxisKind::Value, side);
        values.has_line_spec = true;
        values.line.paint = Spec::Off;
        if let Some(base) = &from.values.base {
            first.has_line_spec = true;
            first.line = line(base);
        }
        if !points {
            (values.min, values.max, values.major) = limits(from);
            values.cross_between = Some(from.kind == ChartKind::Bar);
        }
        axes.extend([first, values]);
        if second {
            let mut hidden = axis(&ChartAxis::default(), 3, across, low);
            hidden.deleted = true;
            let mut values = axis(&ChartAxis::default(), 4, AxisKind::Value, 'r');
            values.crosses_max = true;
            axes.extend([hidden, values]);
        }
    }
    let legend = from.legend.map(|frame| {
        let (x, y) = ((frame.x + room) / width, (frame.y + room) / height);
        let shown = frame.width > 2.0 && (0.0..1.0).contains(&x) && (0.0..1.0).contains(&y);
        Legend {
            side: if y < 0.5 {
                LegendSide::Top
            } else {
                LegendSide::Bottom
            },
            layout: shown.then_some(Manual {
                x: Some(x),
                y: Some(y),
                width: Some(frame.width / width),
                height: Some(frame.height / height),
                inner: false,
            }),
            style: text_style(&from.legend_text),
            ..Legend::default()
        }
    });
    let ink = color(from.text.color);
    Chart {
        title: from
            .title
            .as_deref()
            .map(|text| title(text, text_style(&from.title_text))),
        legend,
        plots,
        axes,
        categories,
        category_numbers: Vec::new(),
        category_format: String::new(),
        plot_layout: Some(Manual {
            x: Some(room / width),
            y: Some(room / height),
            width: Some(frame.0 / width),
            height: Some(frame.1 / height),
            inner: true,
        }),
        chart_shape: Shape {
            fill: Spec::Off,
            line: LineSpec {
                paint: Spec::Off,
                ..LineSpec::default()
            },
        },
        plot_fill: Spec::Off,
        base: text_style(&from.text),
        font: from.text.font.to_string(),
        accents: ACCENTS.to_vec(),
        blanks: Blanks::Gap,
        auto_title: false,
        styled: true,
        tx1: ink,
        style: 2,
    }
}

/// How far what is written around a chart reaches to the left, up, right and
/// down of its frame.
pub fn around(chart: &model::Chart, width: f32, height: f32) -> [f32; 4] {
    let mut reach = [0.0f32; 4];
    if !matches!(chart.kind, ChartKind::Pie | ChartKind::Donut) {
        let size = chart.text.size;
        let digits = limits(chart).1.unwrap_or(0.0).to_string().len().min(12);
        let beside = digits as f32 * 0.556 * size + 0.75 * size;
        let below = 1.6 * size;
        (reach[0], reach[3]) = if chart.horizontal {
            (
                chart
                    .categories
                    .iter()
                    .map(|c| c.chars().count())
                    .max()
                    .unwrap_or(0) as f32
                    * 0.5
                    * size,
                below,
            )
        } else {
            (beside, below)
        };
    }
    if chart.title.is_some() {
        reach[1] = chart.title_text.size * 1.5;
    }
    if let Some(legend) = chart.legend {
        reach[1] = reach[1].max(-legend.y);
        reach[3] = reach[3].max(legend.y + legend.height - height);
        reach[2] = (legend.x + legend.width / 2.0 - width).max(0.0);
    }
    reach.map(|far| {
        if far.is_finite() {
            far.clamp(0.0, 1000.0)
        } else {
            0.0
        }
    })
}

pub fn draw(render: &mut Render<'_>, chart: &model::Chart, width: f32, height: f32) {
    if !(width > 1.0 && height > 1.0) {
        return;
    }
    let legend = chart.legend.map_or(0.0, |frame| {
        let right = frame.x + frame.width - width;
        let below = frame.y + frame.height - height;
        (-frame.x).max(-frame.y).max(right).max(below) + 4.0
    });
    let title = chart
        .title
        .as_ref()
        .map_or(0.0, |_| chart.title_text.size * 2.5);
    let room = (chart.text.size * 6.0).max(legend).max(title).min(4000.0);
    let area = Rect {
        x: -room,
        y: -room,
        width: width + 2.0 * room,
        height: height + 2.0 * room,
    };
    crate::chart::draw_model(render, &converted(chart, (width, height), room), area);
}
