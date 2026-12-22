//! Charts (the `TSCH` messages). The numbers a chart shows are kept with it.

use super::{Reader, look};
use crate::model::{Chart, ChartAxis, ChartKind, Fill, Frame, Series};
use crate::wire::Msg;

const MAX_POINTS: usize = 200_000;

/// The field in which the drawable's extension with the chart is.
const CHART: u32 = 10000;

fn double(msg: Msg<'_>, number: u32) -> Option<f64> {
    msg.double(number)
        .or_else(|| msg.float(number).map(f64::from))
}

impl Reader {
    pub fn chart(&self, drawable: Msg<'_>) -> Option<Chart> {
        let chart = drawable.get(CHART)?;
        let (kind, horizontal, stacked) = match chart.int(1)? {
            1 | 12 => (ChartKind::Bar, false, false),
            2 | 13 => (ChartKind::Bar, true, false),
            6 | 17 => (ChartKind::Bar, false, true),
            7 | 18 => (ChartKind::Bar, true, true),
            3 | 14 => (ChartKind::Line, false, false),
            4 | 15 => (ChartKind::Area, false, false),
            8 | 19 => (ChartKind::Area, false, true),
            5 | 16 => (ChartKind::Pie, false, false),
            9 => (ChartKind::Scatter, false, false),
            20 => (ChartKind::Bar, false, false),
            21 => (ChartKind::Bar, true, false),
            22 | 24 => (ChartKind::Bubble, false, false),
            25 | 26 => (ChartKind::Donut, false, false),
            27 => (ChartKind::Radar, false, false),
            10 | 11 => (ChartKind::Bar, false, false),
            _ => return None,
        };
        let mixed = matches!(chart.int(1), Some(10 | 11));
        let grid = chart.msg(7);
        let mut names: Vec<String> = grid.texts(1).take(1000).map(str::to_owned).collect();
        let mut across: Vec<String> = grid.texts(2).take(MAX_POINTS).map(str::to_owned).collect();
        let mut left = MAX_POINTS;
        let mut rows: Vec<Vec<f64>> = Vec::new();
        for row in grid.all(3).take(MAX_POINTS) {
            let row: Vec<f64> = row
                .all(1)
                .take(left)
                .map(|value| {
                    double(value, 1)
                        .or_else(|| double(value, 2))
                        .or_else(|| double(value, 3))
                        .unwrap_or(f64::NAN)
                })
                .collect();
            left = left.saturating_sub(row.len().max(1));
            rows.push(row);
        }
        if chart.int(5) == Some(2) {
            // Series go down the columns.
            let count = rows.iter().map(Vec::len).max().unwrap_or(0).min(1000);
            rows = (0..count)
                .map(|at| {
                    rows.iter()
                        .map(|row| row.get(at).copied().unwrap_or(f64::NAN))
                        .collect()
                })
                .collect();
            std::mem::swap(&mut names, &mut across);
        }

        let themes: Vec<u64> = chart.ids(17).take(100).collect();
        let theme = |index: usize| {
            let own = chart
                .msg(18)
                .all(2)
                .find(|entry| entry.int(1) == Some(index as u64))
                .and_then(|entry| entry.id(2));
            own.or_else(|| themes.get(index % themes.len().max(1)).copied())
        };
        let mut series: Vec<Series> = Vec::new();
        let points = matches!(kind, ChartKind::Scatter | ChartKind::Bubble);
        let step = if kind == ChartKind::Bubble { 3 } else { 2 };
        // Points come as rows of x and rows of y, in turn.
        let count = if points {
            rows.len() / step
        } else {
            rows.len()
        };
        for index in 0..count {
            let row = |at: usize| rows.get(at).cloned().unwrap_or_default();
            let mut one = if points {
                Series {
                    xs: row(index * step),
                    values: row(index * step + 1),
                    sizes: if step == 3 {
                        row(index * step + 2)
                    } else {
                        Vec::new()
                    },
                    name: names.get(index * step + 1).cloned().unwrap_or_default(),
                    symbol: true,
                    ..Series::default()
                }
            } else {
                Series {
                    values: row(index),
                    name: names.get(index).cloned().unwrap_or_default(),
                    ..Series::default()
                }
            };
            for object in self.chain(theme(index), &[1]) {
                let props = object.msg().msg(CHART);
                // A fill for every kind of chart; they seldom differ.
                let field = match kind {
                    ChartKind::Area => 6,
                    ChartKind::Pie | ChartKind::Donut => 14,
                    _ => 8,
                };
                if let Some(fill) = props.get(field).or_else(|| props.get(6)) {
                    one.fill = match self.fill(fill) {
                        Fill::Solid(color) => Some(color),
                        Fill::Gradient(ramp) => ramp.stops.first().map(|stop| stop.1),
                        _ => one.fill,
                    };
                }
                if kind == ChartKind::Line {
                    if let Some(stroke) = props.get(48).or_else(|| props.get(51)) {
                        one.stroke = look::stroke(stroke);
                    }
                }
            }
            if mixed && index % 2 == 1 {
                one.kind = Some(ChartKind::Line);
                one.second = chart.int(1) == Some(11);
            }
            series.push(one);
        }

        let own = |id: Option<u64>| id.and_then(|id| self.objects.get(id));
        let nonstyle = own(chart.id(10));
        let look_of_all = nonstyle
            .as_ref()
            .map(|o| o.msg().msg(CHART))
            .unwrap_or_default();
        let title = look_of_all
            .text(23)
            .filter(|_| look_of_all.flag(21) == Some(true))
            .map(str::to_owned);
        let own_frame = super::drawables::frame(drawable.msg(1).msg(1));
        let legend = (look_of_all.flag(20) == Some(true)).then(|| {
            // Its place is from the middle of the chart.
            let frame = super::drawables::frame(chart.msg(3));
            Frame {
                x: frame.x + own_frame.width / 2.0,
                y: frame.y + own_frame.height / 2.0,
                width: frame.width.max(1.0),
                height: frame.height.max(1.0),
                ..frame
            }
        });
        let axis = |style: Option<u64>, nonstyle: Option<u64>, value: bool| {
            let mut made = ChartAxis::default();
            if let Some(object) = own(nonstyle) {
                let props = object.msg().msg(CHART);
                let shows = own(style).is_some_and(|style| {
                    let field = if value { 30 } else { 29 };
                    style.msg().msg(CHART).flag(field) == Some(true)
                });
                made.title = props
                    .text(if value { 16 } else { 15 })
                    .filter(|_| shows)
                    .map(str::to_owned);
                made.max = props.get(17).and_then(|limit| double(limit, 1));
                made.steps = props.small(5).filter(|steps| (1..=100).contains(steps));
                made.min = props.get(18).and_then(|limit| double(limit, 1));
            }
            for object in self.chain(style, &[1]) {
                let props = object.msg().msg(CHART);
                let (field, shown) = if value { (17, 28) } else { (16, 26) };
                if let Some(stroke) = props.get(field) {
                    made.grid = look::stroke(stroke);
                }
                if let Some(stroke) = props.get(23).filter(|_| value) {
                    made.base = look::stroke(stroke);
                }
                if props.flag(shown) == Some(false) {
                    made.grid = None;
                }
            }
            made
        };
        // The texts' styles are in one list, which the parts point into.
        let styles: Vec<u64> = chart.ids(20).take(200).collect();
        let text = |part: Option<u64>, field: u32| {
            let at = own(part).and_then(|o| o.msg().msg(CHART).int(field));
            styles
                .get(at.unwrap_or(0) as usize)
                .map(|id| (*self.paragraph_style(Some(*id)).1).clone())
                .unwrap_or_default()
        };
        Some(Chart {
            kind,
            horizontal,
            stacked,
            series,
            categories: across,
            title,
            legend,
            values: axis(chart.ids(13).next(), chart.ids(14).next(), true),
            across: axis(chart.id(15), chart.id(16), false),
            text: text(chart.ids(13).next(), 8),
            legend_text: text(chart.id(11), 2),
            title_text: text(None, 0),
            bar_gap: 10.0,
            group_gap: 40.0,
        })
    }
}
