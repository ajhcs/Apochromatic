//! Things placed on a page.

use std::sync::Arc;

use super::File;
use super::look::{self, Style};
use super::tree::El;
use crate::iwa::end_named;
use crate::model::{
    CharStyle, Chart, ChartAxis, ChartKind, Content, Drawable, End, Fill, Frame, Inline, OBJECT,
    Paragraph, Picture, Point, Segment, Series, Shape, Story, Wrap, WrapKind,
};
use crate::shapes;

const MAX_DEPTH: usize = 24;
const MAX_CHILDREN: usize = 50_000;

pub fn frame(geometry: Option<El<'_>>) -> Frame {
    let Some(geometry) = geometry else {
        return Frame::default();
    };
    let at = geometry.child("position").map(look::point);
    let at = at.unwrap_or_default();
    let (width, height) = geometry
        .child("size")
        .or_else(|| geometry.child("naturalSize"))
        .map_or((0.0, 0.0), look::size);
    Frame {
        x: at.x.clamp(-1e6, 1e6),
        y: at.y.clamp(-1e6, 1e6),
        width,
        height,
        // Written counterclockwise.
        angle: -geometry.float("angle").unwrap_or(0.0),
        flip_x: geometry.flag("horizontalFlip") == Some(true),
        flip_y: geometry.flag("verticalFlip") == Some(true),
    }
}

/// An outline, drawn for its frame.
fn outline(holder: El<'_>, natural: (f32, f32), width: f32, height: f32) -> Vec<Segment> {
    let Some(source) = holder.first().map(El::follow) else {
        return shapes::rectangle(width, height);
    };
    if let Some(path) = source.find("bezier").and_then(|b| b.attr("path")) {
        return shapes::scale(look::path(path), natural, width, height);
    }
    let kind = source.attr("type").unwrap_or("");
    let natural = source.child("size").map_or(natural, look::size);
    let at = source.child("point").map(look::point).unwrap_or_default();
    let by_point = |kind| shapes::by_point(kind, at, natural, width, height);
    match (source.name(), kind) {
        ("scalar-path", "1" | "regular-polygon") => {
            shapes::polygon(source.float("scalar").unwrap_or(5.0), width, height)
        }
        ("scalar-path", "2" | "chevron") => {
            shapes::chevron(source.float("scalar").unwrap_or(0.0), width, height)
        }
        ("scalar-path", _) => shapes::rounded(source.float("scalar").unwrap_or(0.0), width, height),
        ("point-path", "1" | "left-single-arrow") => by_point(shapes::Point::LeftArrow),
        ("point-path", "10" | "double-arrow") => by_point(shapes::Point::DoubleArrow),
        ("point-path", "100" | "star") => by_point(shapes::Point::Star),
        ("point-path", "200" | "plus") => by_point(shapes::Point::Plus),
        ("point-path", _) => by_point(shapes::Point::RightArrow),
        ("callout-path" | "callout2-path", _) => {
            let tip = Point {
                x: source.float("tailPositionX").unwrap_or(0.0),
                y: source.float("tailPositionY").unwrap_or(0.0),
            };
            let number = |name| source.float(name).unwrap_or(0.0);
            let (tail, corner) = (number("tailSize"), number("cornerRadius"));
            shapes::callout(natural, tip, tail, corner, width, height)
        }
        _ => shapes::rectangle(width, height),
    }
}

fn line_end(style: &Style<'_>, name: &str) -> Option<End> {
    let end = style.get(name)?;
    end_named(end.attr("identifier")?)
}

fn wrap(style: &Style<'_>) -> Option<Wrap> {
    let wrap = style.get("externalTextWrap")?;
    if wrap.name() == "null" || wrap.flag("floating-wrap-enabled") == Some(false) {
        return None;
    }
    let kind = match wrap.attr("floating-wrap-type").or(wrap.attr("direction")) {
        Some("neither" | "above-below") => WrapKind::Above,
        _ => WrapKind::Around,
    };
    Some(Wrap {
        kind,
        margin: wrap.float("margin").unwrap_or(0.0).clamp(0.0, 1000.0),
    })
}

fn is_drawable(name: &str) -> bool {
    matches!(
        name,
        "shape"
            | "drawable-shape"
            | "media"
            | "image"
            | "movie-media"
            | "group"
            | "line"
            | "connection-line"
            | "tabular-info"
            | "chart-info"
            | "title-placeholder"
            | "body-placeholder"
            | "object-placeholder"
            | "slide-number-placeholder"
    )
}

impl File {
    /// What an element shows, if it is something to show.
    pub fn drawable(&self, of: El<'_>, depth: usize) -> Option<Drawable> {
        let of = of.follow();
        if depth > MAX_DEPTH || !is_drawable(of.name()) {
            return None;
        }
        let style = Style::of(of.child("style").and_then(El::first));
        let geometry = of.child("geometry");
        let mut frame = frame(geometry);
        let natural = geometry
            .and_then(|g| g.child("naturalSize"))
            .map_or((0.0, 0.0), look::size);
        let content = match of.name() {
            "shape" | "drawable-shape" => {
                let mut shape = self.shape(&style);
                let path = of.child("path");
                shape.path = path.map_or_else(
                    || shapes::rectangle(frame.width, frame.height),
                    |path| outline(path, natural, frame.width, frame.height),
                );
                if let Some(holder) = of.child("text") {
                    let story = self.story(holder, depth + 1);
                    let layout = self.layout(holder, &style);
                    let mut text = self.text_box(&layout, story);
                    text.grows = of.flag("can-autosize-h") == Some(true);
                    shape.text = Some(text);
                }
                Content::Shape(Box::new(shape))
            }
            "title-placeholder"
            | "body-placeholder"
            | "object-placeholder"
            | "slide-number-placeholder" => {
                // Its place is part of its style; the one beside it is not
                // used.
                if let Some(own) = style.get("geometry").filter(|g| g.name() == "geometry") {
                    frame = self::frame(Some(own));
                }
                let mut shape = self.shape(&style);
                shape.path = shapes::rectangle(frame.width, frame.height);
                if of.name() == "object-placeholder" {
                    return None;
                }
                if of.name() == "slide-number-placeholder" {
                    let layout = style.style("layoutStyle").unwrap_or_default();
                    let story = self.slide_number(&layout);
                    shape.text = Some(self.text_box(&layout, story));
                } else if let Some(holder) = of.child("text") {
                    let story = self.story(holder, depth + 1);
                    let layout = self.layout(holder, &style);
                    shape.text = Some(self.text_box(&layout, story));
                }
                Content::Shape(Box::new(shape))
            }
            "line" | "connection-line" => {
                let end = |name: &str| of.child(name).map(look::point);
                let (from, to) = (end("tail")?, end("head")?);
                frame = Frame {
                    x: from.x.min(to.x),
                    y: from.y.min(to.y),
                    width: (from.x - to.x).abs(),
                    height: (from.y - to.y).abs(),
                    ..Frame::default()
                };
                let within = |p: Point| Point {
                    x: p.x - frame.x,
                    y: p.y - frame.y,
                };
                let mut shape = self.shape(&style);
                shape.fill = Fill::None;
                shape.path = vec![Segment::Move(within(from)), Segment::Line(within(to))];
                Content::Shape(Box::new(shape))
            }
            "group" => {
                let holder = of.child("drawables").unwrap_or(of);
                let children = holder.children().take(MAX_CHILDREN);
                Content::Group(
                    children
                        .filter_map(|child| self.drawable(child, depth + 1))
                        .collect(),
                )
            }
            "tabular-info" => {
                let table = self.table(of, depth + 1)?;
                Content::Table(Arc::new(table))
            }
            "chart-info" => {
                frame.flip_x = false;
                frame.flip_y = false;
                self.chart(of, frame)
                    .map_or(Content::Nothing, |chart| Content::Chart(Box::new(chart)))
            }
            _ => {
                let poster = of
                    .find("poster-image")
                    .or_else(|| of.child("content"))
                    .unwrap_or(of);
                let mask = of.child("crop-geometry").map(|crop| {
                    let mut seen = self::frame(Some(crop));
                    let path = of
                        .child("masking-shape-path-source")
                        .map(|path| {
                            let natural = crop.child("naturalSize");
                            let natural = natural.map_or((0.0, 0.0), look::size);
                            outline(path, natural, seen.width, seen.height)
                        })
                        .unwrap_or_else(|| shapes::rectangle(seen.width, seen.height));
                    seen.x -= frame.x;
                    seen.y -= frame.y;
                    (seen, path)
                });
                Content::Picture(Picture {
                    name: look::picture(poster).filter(|name| self.package.has(name)),
                    mask,
                    stroke: style.stroke("stroke").flatten(),
                })
            }
        };
        let link = of.attr("href").filter(|address| !address.is_empty());
        Some(Drawable {
            opacity: style.number("opacity").unwrap_or(1.0).clamp(0.0, 1.0),
            shadow: style.shadow(),
            wrap: wrap(&style),
            link: link.map(Arc::from),
            ..Drawable::new(frame, content)
        })
    }

    fn shape(&self, style: &Style<'_>) -> Shape {
        Shape {
            fill: style.fill("fill").unwrap_or_default(),
            stroke: style.stroke("stroke").flatten(),
            head: line_end(style, "headLineEnd"),
            tail: line_end(style, "tailLineEnd"),
            ..Shape::default()
        }
    }

    /// The layout style of a text: its own, or that of the shape's style.
    fn layout<'t>(&self, text: El<'t>, shape: &Style<'t>) -> Style<'t> {
        let sheet = text
            .child("text-storage")
            .and_then(|storage| storage.child("stylesheet-ref"))
            .and_then(|sheet| text.tree.sheet_of(sheet.follow().at));
        text.attr("layoutstyle")
            .and_then(|name| text.tree.style(name, sheet, None))
            .map(|layout| Style::of(Some(layout)))
            .or_else(|| shape.style("layoutStyle"))
            .unwrap_or_default()
    }

    fn slide_number(&self, layout: &Style<'_>) -> Story {
        let style = layout.get("layoutParagraphStyle");
        let (para, letters) = self.paragraph_style(style);
        Story {
            paragraphs: vec![Paragraph {
                text: OBJECT.to_string(),
                runs: vec![(OBJECT.len_utf8(), Arc::clone(&letters))],
                inlines: vec![Inline::PageNumber(None)],
                style: para,
                lead: letters,
                level: 0,
                label: None,
                before: Default::default(),
            }],
            footnotes: Vec::new(),
        }
    }

    /// Only the kinds seen in files are told apart; others become columns.
    fn chart(&self, of: El<'_>, frame: Frame) -> Option<Chart> {
        let model = of.child("chart-model-object")?.first()?.follow();
        let kind = match of.count("chart-type") {
            Some(1) => ChartKind::Pie,
            Some(14) => ChartKind::Line,
            Some(15) => ChartKind::Area,
            _ => ChartKind::Bar,
        };
        let data = ["chart-data", "cached-data"]
            .into_iter()
            .filter_map(|name| model.child(name).map(El::follow))
            .find(|data| data.first().is_some())?;
        let mut rows: Vec<Vec<f64>> = data
            .children()
            .take(1000)
            .map(|row| {
                row.follow()
                    .children()
                    .take(100_000)
                    .map(|cell| cell.number("number").unwrap_or(f64::NAN))
                    .collect()
            })
            .collect();
        let names = |name: &str| -> Vec<String> {
            let list = model.child(name).map(El::follow);
            list.into_iter()
                .flat_map(El::children)
                .take(100_000)
                .map(|name| name.follow().attr("string").unwrap_or("").to_owned())
                .collect()
        };
        let (mut series, mut across) = (names("chart-row_names"), names("chart-column_names"));
        if model.count("chart-direction") == Some(1) {
            let count = rows.iter().map(Vec::len).max().unwrap_or(0).min(1000);
            rows = (0..count)
                .map(|at| {
                    let cell = |row: &Vec<f64>| row.get(at).copied().unwrap_or(f64::NAN);
                    rows.iter().map(cell).collect()
                })
                .collect();
            std::mem::swap(&mut series, &mut across);
        }
        let style = Style::of(of.child("style").and_then(El::first));
        let made = rows.into_iter().enumerate().map(|(index, values)| {
            let look = style.style(&format!("Series_{}", index % 6));
            let fill = look.as_ref().and_then(|look| {
                look.fill(match kind {
                    ChartKind::Pie => "SFC2DPieFillProperty",
                    _ => "SFC2DMixedColumnFillProperty",
                })
            });
            Series {
                name: series.get(index).cloned().unwrap_or_default(),
                values,
                fill: match fill {
                    Some(Fill::Solid(color)) => Some(color),
                    Some(Fill::Gradient(ramp)) => ramp.stops.first().map(|stop| stop.1),
                    _ => None,
                },
                ..Series::default()
            }
        });
        let series = made.collect();
        let text = CharStyle::default();
        let legend = model
            .find("chart-legendInfo")
            .or_else(|| of.find("chart-legendInfo"))
            .map(|legend| {
                let legend = self::frame(legend.child("geometry"));
                Frame {
                    x: legend.x - frame.x,
                    y: legend.y - frame.y,
                    width: legend.width.max(1.0),
                    height: legend.height.max(1.0),
                    ..Frame::default()
                }
            });
        Some(Chart {
            kind,
            horizontal: false,
            stacked: false,
            series,
            categories: across,
            title: None,
            legend,
            values: ChartAxis::default(),
            across: ChartAxis::default(),
            text: text.clone(),
            legend_text: text.clone(),
            title_text: text,
            bar_gap: 10.0,
            group_gap: 40.0,
        })
    }
}
