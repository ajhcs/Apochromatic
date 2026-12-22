//! The shapes of older documents, and of watermarks in new ones: VML inside
//! `w:pict` and `w:object`.

use std::sync::Arc;

use super::drawing::{Content, Drawing};
use super::model::{Anchor, Place, Relative, Wrap};
use super::props::Name;
use super::shared::PartText;
use super::vml_path::{self, Piece};
use crate::color::{hex, preset_color};
use crate::package::{self, Node, Relations, attr_ns, child};
use crate::types::{Color, Rect};

const MAX_SHAPES: usize = 5_000;
const MAX_DEPTH: u32 = 16;

#[derive(Debug, Clone)]
pub struct Shape {
    /// From the drawing's top left.
    pub rect: Rect,
    /// Degrees, clockwise.
    pub rotation: f32,
    pub flip: [bool; 2],
    pub kind: Kind,
    pub text: Option<Text>,
}

impl Shape {
    /// Where it is when its drawing, `size` large as stated, fills `area`.
    pub fn rect_in(&self, size: (f32, f32), area: Rect) -> Rect {
        let scale = |to: f32, from: f32| if from > 0.0 { to / from } else { 1.0 };
        let (sx, sy) = (scale(area.width, size.0), scale(area.height, size.1));
        Rect {
            x: area.x + self.rect.x * sx,
            y: area.y + self.rect.y * sy,
            width: self.rect.width * sx,
            height: self.rect.height * sy,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Kind {
    Picture {
        part: Name,
        /// How much of each side is cut off: left, top, right, bottom.
        crop: [f32; 4],
        /// Below 1 for a picture washed out to stand behind text.
        alpha: f32,
    },
    Outline {
        form: Form,
        fill: Option<Fill>,
        line: Option<(f32, Color)>,
    },
    /// Text stretched to fill the shape, as in "CONFIDENTIAL" across a page.
    Words {
        text: String,
        family: String,
        bold: bool,
        italic: bool,
        color: Color,
    },
}

#[derive(Debug, Clone)]
pub enum Form {
    /// One of the shapes of DrawingML.
    Preset(&'static str),
    Own(Vec<Piece>),
}

#[derive(Debug, Clone)]
pub enum Fill {
    Plain(Color),
    /// From one side to the other, in the direction given in degrees: 0 is
    /// up and 90 to the right.
    Linear(Vec<(f32, Color)>, f32),
    /// From the middle outwards.
    Radial(Vec<(f32, Color)>),
    /// The picture with this id, once over the shape or side by side.
    Picture {
        id: String,
        tiled: bool,
        rels: Arc<Relations>,
        /// What a pattern has for black and for white.
        inks: Option<[Color; 2]>,
    },
}

#[derive(Debug, Clone)]
pub struct Text {
    /// Where its `w:txbxContent` is in the part.
    pub at: usize,
    pub insets: [f32; 4],
    /// 0 for the top, 1 for the middle and 2 for the bottom.
    pub anchor: u8,
    pub turns: i8,
    /// The shape is as tall as its text.
    pub fits: bool,
}

/// Lengths of a group's children in points.
#[derive(Clone, Copy)]
struct Space {
    origin: (f32, f32),
    scale: (f32, f32),
}

struct Source {
    /// Where the text parsed starts in the part's own.
    start: usize,
    offset: usize,
}

/// Reads the drawings of the `w:pict` or `w:object` between `start` and `end`.
pub fn read(part: &Arc<PartText>, start: usize, end: usize) -> Vec<Drawing> {
    let (xml, offset) = part.element(start, end);
    let Some(document) = package::parse(&xml) else {
        return Vec::new();
    };
    let Some(holder) = document.root_element().first_element_child() else {
        return Vec::new();
    };
    let source = Source { start, offset };
    holder
        .children()
        .filter(|node| node.is_element())
        .filter_map(|node| read_one(part, &source, node, end))
        .collect()
}

fn read_one(part: &Arc<PartText>, source: &Source, node: Node<'_>, end: usize) -> Option<Drawing> {
    let style = Style::of(node);
    let mut width = style.length("width").unwrap_or(0.0);
    let mut height = style.length("height").unwrap_or(0.0);
    let mut left = style.length("margin-left").or_else(|| style.length("left"));
    let mut top = style.length("margin-top").or_else(|| style.length("top"));
    let ends = line_ends(node);
    if let Some([x0, y0, x1, y1]) = ends {
        (width, height) = ((x1 - x0).abs(), (y1 - y0).abs());
        left = Some(left.unwrap_or(0.0) + x0.min(x1));
        top = Some(top.unwrap_or(0.0) + y0.min(y1));
    }
    let whole_line = attr_ns(node, "hr").is_some_and(on);
    if !(width > 0.0 || height > 0.0) {
        return None;
    }
    let mut shapes = Vec::new();
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    collect(part, source, node, &style, rect, 0, &mut shapes);
    if shapes.is_empty() {
        return None;
    }
    let anchor = (style.get("position") == Some("absolute")).then(|| Anchor {
        h: (
            Relative::named(match style.get("mso-position-horizontal-relative") {
                Some("page") => "page",
                Some("margin") => "margin",
                Some("left-margin-area") => "leftMargin",
                Some("right-margin-area") => "rightMargin",
                _ => "column",
            }),
            style
                .get("mso-position-horizontal")
                .and_then(Place::named)
                .unwrap_or(Place::Offset(left.unwrap_or(0.0))),
        ),
        v: (
            Relative::named(match style.get("mso-position-vertical-relative") {
                Some("page") => "page",
                Some("margin") => "margin",
                Some("top-margin-area") => "topMargin",
                Some("bottom-margin-area") => "bottomMargin",
                Some("line") => "line",
                _ => "paragraph",
            }),
            style
                .get("mso-position-vertical")
                .and_then(Place::named)
                .unwrap_or(Place::Offset(top.unwrap_or(0.0))),
        ),
        wrap: match child(node, "wrap").map(|wrap| (wrap.attribute("type"), wrap.attribute("side")))
        {
            Some((Some("square" | "tight" | "through"), Some("left" | "right" | "largest"))) => {
                Wrap::OneSide
            }
            Some((Some("square" | "tight" | "through"), _)) => Wrap::Square,
            Some((Some("topAndBottom"), _)) => Wrap::TopBottom,
            _ => Wrap::None,
        },
        behind: style.get("z-index").is_some_and(|z| z.starts_with('-')),
        level: style
            .get("z-index")
            .and_then(|z| z.parse().ok())
            .unwrap_or(0),
        distance: [
            style.length("mso-wrap-distance-top").unwrap_or(0.0),
            style.length("mso-wrap-distance-left").unwrap_or(9.0),
            style.length("mso-wrap-distance-bottom").unwrap_or(0.0),
            style.length("mso-wrap-distance-right").unwrap_or(9.0),
        ],
    });
    let share = |axis: &str| {
        let percent = style.get(&format!("mso-{axis}-percent"))?;
        let share = percent.parse::<f32>().ok()? / 1000.0;
        let of = Relative::named(match style.get(&format!("mso-{axis}-relative")) {
            Some("page") => "page",
            Some("left-margin-area") => "leftMargin",
            Some("right-margin-area") => "rightMargin",
            Some("top-margin-area") => "topMargin",
            Some("bottom-margin-area") => "bottomMargin",
            _ => "margin",
        });
        (share > 0.0 && share <= 20.0).then_some((of, share))
    };
    Some(Drawing {
        width,
        height,
        share: [share("width"), share("height")],
        whole_line: whole_line && width <= 0.0,
        content: Content::Vml(shapes),
        anchor,
        link: None,
        part: part.clone(),
        start: source.start,
        end,
    })
}

/// Adds the shape `node` in `rect`, or the shapes of a group.
fn collect(
    part: &Arc<PartText>,
    source: &Source,
    node: Node<'_>,
    style: &Style<'_>,
    rect: Rect,
    depth: u32,
    out: &mut Vec<Shape>,
) {
    if depth > MAX_DEPTH || out.len() >= MAX_SHAPES {
        return;
    }
    if node.tag_name().name() == "group" {
        let origin = pair(node.attribute("coordorigin")).unwrap_or((0.0, 0.0));
        let size = pair(node.attribute("coordsize")).unwrap_or((1000.0, 1000.0));
        let ratio = |points: f32, units: f32| if units > 0.0 { points / units } else { 1.0 };
        let space = Space {
            origin,
            scale: (ratio(rect.width, size.0), ratio(rect.height, size.1)),
        };
        for inner in node.children().filter(|node| node.is_element()) {
            let style = Style::of(inner);
            let units = |key: &str| style.length(key).unwrap_or(0.0);
            let [x, y, w, h] = match line_ends(inner) {
                Some([x0, y0, x1, y1]) => {
                    [x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs()]
                }
                None => [units("left"), units("top"), units("width"), units("height")],
            };
            let place = Rect {
                x: rect.x + (x - space.origin.0) * space.scale.0,
                y: rect.y + (y - space.origin.1) * space.scale.1,
                width: w * space.scale.0,
                height: h * space.scale.1,
            };
            collect(part, source, inner, &style, place, depth + 1, out);
        }
        return;
    }
    let Some(kind) = kind_of(part, node) else {
        return;
    };
    let text = child(node, "textbox").and_then(|holder| {
        let content = child(holder, "txbxContent")?;
        let layout = Style::of(holder);
        Some(Text {
            at: content.range().start - source.offset + source.start,
            insets: insets(holder.attribute("inset")),
            anchor: match style.get("v-text-anchor") {
                Some("middle" | "middle-center") => 1,
                Some("bottom" | "bottom-center") => 2,
                _ => 0,
            },
            fits: layout.get("mso-fit-shape-to-text").is_some_and(on),
            turns: match (layout.get("layout-flow"), layout.get("mso-layout-flow-alt")) {
                (Some("vertical"), Some("bottom-to-top")) => -1,
                (Some("vertical"), _) => 1,
                _ => 0,
            },
        })
    });
    let flips = style.get("flip").unwrap_or("");
    let mut flip = [flips.contains('x'), flips.contains('y')];
    if let Some([x0, y0, x1, y1]) = line_ends(node) {
        flip = [x1 < x0, y1 < y0];
    }
    out.push(Shape {
        rect,
        rotation: style.get("rotation").map_or(0.0, angle),
        flip,
        kind,
        text,
    });
}

fn kind_of(part: &PartText, node: Node<'_>) -> Option<Kind> {
    if let Some(data) = child(node, "imagedata") {
        let id = attr_ns(data, "id").or_else(|| attr_ns(data, "relid"))?;
        let share = |key: &str| data.attribute(key).map_or(0.0, fraction);
        return Some(Kind::Picture {
            part: Arc::from(part.rels.part(id)?),
            crop: [
                share("cropleft"),
                share("croptop"),
                share("cropright"),
                share("cropbottom"),
            ],
            alpha: data
                .attribute("blacklevel")
                .and(data.attribute("gain"))
                .map_or(1.0, |gain| fraction(gain).clamp(0.05, 1.0)),
        });
    }
    let fill_node = child(node, "fill");
    let opacity = fill_node
        .and_then(|fill| fill.attribute("opacity"))
        .map_or(1.0, |v| fraction(v).clamp(0.0, 1.0));
    let filled = node.attribute("filled").is_none_or(on)
        && fill_node
            .and_then(|fill| fill.attribute("on"))
            .is_none_or(on);
    let fill = Color {
        alpha: opacity,
        ..color(node.attribute("fillcolor")).unwrap_or(Color::WHITE)
    };
    if let Some(path) = child(node, "textpath")
        && let Some(text) = path.attribute("string").filter(|text| !text.is_empty())
    {
        let style = Style::of(path);
        let family = style.get("font-family").unwrap_or("Arial");
        return Some(Kind::Words {
            text: text.to_string(),
            family: family.trim_matches(['"', '\'']).to_string(),
            bold: style.get("font-weight") == Some("bold"),
            italic: style.get("font-style") == Some("italic"),
            color: fill,
        });
    }
    let form = match node.tag_name().name() {
        "rect" | "background" => Form::Preset("rect"),
        "roundrect" => Form::Preset("roundRect"),
        "oval" => Form::Preset("ellipse"),
        "line" => Form::Preset("line"),
        "shape" | "polyline" => form_of(part, node)?,
        _ => return None,
    };
    let stroke_node = child(node, "stroke");
    let stroked = node.tag_name().name() != "background"
        && node.attribute("stroked").is_none_or(on)
        && stroke_node
            .and_then(|stroke| stroke.attribute("on"))
            .is_none_or(on);
    let weight = node.attribute("strokeweight").and_then(length);
    let line = stroked.then(|| {
        let color = color(node.attribute("strokecolor")).unwrap_or(Color::BLACK);
        (weight.unwrap_or(0.75).clamp(0.0, 200.0), color)
    });
    let open = matches!(form, Form::Preset("line"));
    let shaded =
        fill_node.and_then(|node| picture_fill(part, node, fill).or_else(|| gradient(node, fill)));
    Some(Kind::Outline {
        form,
        fill: (filled && !open).then(|| shaded.unwrap_or(Fill::Plain(fill))),
        line,
    })
}

/// The outline of a `v:shape`: its own path, or that of its type, which
/// stands once in the part. Types the author has not bent are drawn as the
/// shapes of DrawingML they are.
fn form_of(part: &PartText, node: Node<'_>) -> Option<Form> {
    let own = |kind: Option<Node<'_>>| {
        let pieces = vml_path::outline(node, kind);
        (!pieces.is_empty()).then_some(Form::Own(pieces))
    };
    if node.attribute("path").is_some() {
        return own(None);
    }
    let kind = node.attribute("type")?.trim_start_matches('#');
    // Files of other programs number their types as they like, and state
    // which of Office's shapes they mean.
    let stated = type_of(&part.text, kind).and_then(|(start, end)| {
        let tag = part.text.get(start..end)?.split('>').next()?;
        Some(tag.split_once("o:spt=\"")?.1.split('"').next()?)
    });
    let preset = match stated {
        Some(number) => preset_of(number),
        None => preset_of(kind.rsplit_once("_t").map_or("", |(_, number)| number)),
    };
    if let Some(preset) = preset.filter(|_| node.attribute("adj").is_none()) {
        return Some(Form::Preset(preset));
    }
    let bent = || {
        let (start, end) = type_of(&part.text, kind)?;
        let (xml, _) = part.element(start, end);
        let document = package::parse(&xml)?;
        own(document.root_element().first_element_child())
    };
    bent().or(preset.map(Form::Preset))
}

/// Where the `v:shapetype` named `id` stands in the text.
fn type_of(text: &str, id: &str) -> Option<(usize, usize)> {
    let named = format!("id=\"{id}\"");
    let mut from = 0;
    while let Some(at) = text.get(from..)?.find("<v:shapetype") {
        let start = from + at;
        let rest = &text[start..];
        let end = rest.find("</v:shapetype>")? + "</v:shapetype>".len();
        let tag = &rest[..rest.find('>')?];
        if tag.contains(&named) {
            return Some((start, start + end));
        }
        from = start + end;
    }
    None
}

fn picture_fill(part: &PartText, node: Node<'_>, from: Color) -> Option<Fill> {
    let kind = node.attribute("type")?;
    let tiled = match kind {
        "frame" => false,
        "tile" | "pattern" => true,
        _ => return None,
    };
    let id = attr_ns(node, "id").or_else(|| attr_ns(node, "relid"))?;
    part.rels.part(id)?;
    Some(Fill::Picture {
        id: id.to_string(),
        tiled,
        rels: part.rels.clone(),
        inks: (kind == "pattern").then(|| {
            let other = color(node.attribute("color2")).unwrap_or(Color::WHITE);
            [other, from]
        }),
    })
}

/// What the `v:background` between `start` and `end` fills a page with, a
/// point large until it is placed.
pub fn background(part: &Arc<PartText>, start: usize, end: usize) -> Option<Drawing> {
    let (xml, _) = part.element(start, end);
    let document = package::parse(&xml)?;
    let node = document.root_element().first_element_child()?;
    let kind = kind_of(part, child(node, "background")?)?;
    let rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };
    let shape = Shape {
        rect,
        rotation: 0.0,
        flip: [false; 2],
        kind,
        text: None,
    };
    Some(Drawing {
        width: 1.0,
        height: 1.0,
        share: [None; 2],
        whole_line: false,
        content: Content::Vml(vec![shape]),
        anchor: None,
        link: None,
        part: part.clone(),
        start,
        end,
    })
}

/// The colours of a `v:fill` that runs from one to another.
fn gradient(node: Node<'_>, from: Color) -> Option<Fill> {
    let kind = node.attribute("type")?;
    if !kind.starts_with("gradient") {
        return None;
    }
    let listed = |list: &str| {
        let stops = list.split(';').filter_map(|stop| {
            let (at, name) = stop.trim().split_once(' ')?;
            let at = fraction(at).clamp(0.0, 1.0);
            Some((at, color(Some(name))?))
        });
        let mut stops: Vec<_> = stops.take(100).collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        (stops.len() > 1).then_some(stops)
    };
    let to = color(node.attribute("color2")).unwrap_or(Color::WHITE);
    let to = Color {
        alpha: node
            .attribute(("urn:schemas-microsoft-com:office:office", "opacity2"))
            .map_or(from.alpha, |v| fraction(v).clamp(0.0, 1.0)),
        ..to
    };
    let mut stops = node
        .attribute("colors")
        .and_then(listed)
        .unwrap_or_else(|| vec![(0.0, from), (1.0, to)]);
    if kind == "gradientRadial" {
        return Some(Fill::Radial(stops));
    }
    let turn = |stops: &mut Vec<(f32, Color)>| {
        stops.reverse();
        stops.iter_mut().for_each(|stop| stop.0 = 1.0 - stop.0);
    };
    // The first colour stands where the focus is: at 100% where the angle
    // points from, at 0 where it points to.
    let focus = node
        .attribute("focus")
        .map_or(0.0, fraction)
        .clamp(-1.0, 1.0);
    if focus < 0.0 {
        turn(&mut stops);
    }
    let focus = 1.0 - focus.abs();
    let stops = if focus > 0.99 {
        turn(&mut stops);
        stops
    } else if focus < 0.01 {
        stops
    } else {
        let mut before = stops.clone();
        turn(&mut before);
        let low = before.into_iter().map(|(at, c)| (at * focus, c));
        let high = stops
            .into_iter()
            .map(|(at, c)| (focus + at * (1.0 - focus), c));
        low.chain(high).collect()
    };
    let angle = node.attribute("angle").map_or(0.0, angle);
    Some(Fill::Linear(stops, angle))
}

/// The shape Office's number for it, as in `o:spt="202"`, means.
fn preset_of(number: &str) -> Option<&'static str> {
    Some(match number {
        "1" | "202" | "109" => "rect",
        "2" | "176" => "roundRect",
        "3" => "ellipse",
        "4" | "110" => "diamond",
        "5" => "triangle",
        "6" => "rtTriangle",
        "7" => "parallelogram",
        "8" => "trapezoid",
        "9" => "hexagon",
        "10" => "octagon",
        "11" => "plus",
        "12" => "star5",
        "13" => "rightArrow",
        "20" | "32" => "line",
        "61" => "wedgeRectCallout",
        "62" => "wedgeRoundRectCallout",
        "63" => "wedgeEllipseCallout",
        "66" => "leftArrow",
        "67" => "downArrow",
        "68" => "upArrow",
        "69" => "leftRightArrow",
        _ => return None,
    })
}

/// The `style` attribute, which is CSS.
struct Style<'a>(&'a str);

impl<'a> Style<'a> {
    fn of(node: Node<'a>) -> Self {
        Self(node.attribute("style").unwrap_or(""))
    }

    fn get(&self, key: &str) -> Option<&'a str> {
        self.0.split(';').find_map(|pair| {
            let (name, value) = pair.split_once(':')?;
            (name.trim() == key).then(|| value.trim())
        })
    }

    fn length(&self, key: &str) -> Option<f32> {
        self.get(key).and_then(length)
    }
}

/// A CSS length in points. A number alone is in the group's units, or
/// pixels, which Word writes only for nothing.
fn length(value: &str) -> Option<f32> {
    let value = value.trim();
    let split = value
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(value.len());
    let number: f32 = value[..split].parse().ok()?;
    let points = match value[split..].trim() {
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "px" => 0.75,
        "pc" => 12.0,
        "emu" => 1.0 / 12700.0,
        _ => 1.0,
    };
    let length = number * points;
    (length.is_finite() && length.abs() < 1e6).then_some(length)
}

fn pair(value: Option<&str>) -> Option<(f32, f32)> {
    let (a, b) = value?.split_once(',')?;
    Some((length(a)?, length(b)?))
}

/// The ends of a `v:line`.
fn line_ends(node: Node<'_>) -> Option<[f32; 4]> {
    if node.tag_name().name() != "line" {
        return None;
    }
    let from = pair(node.attribute("from")).unwrap_or((0.0, 0.0));
    let to = pair(node.attribute("to"))?;
    Some([from.0, from.1, to.0, to.1])
}

fn insets(value: Option<&str>) -> [f32; 4] {
    let mut found = [7.2, 3.6, 7.2, 3.6];
    if let Some(value) = value {
        for (slot, text) in found.iter_mut().zip(value.split(',')) {
            if let Some(length) = length(text) {
                *slot = length;
            }
        }
    }
    found
}

fn on(value: &str) -> bool {
    !matches!(value.trim(), "f" | "false" | "0" | "False")
}

/// A share: `.5`, `50%`, or `32768f`, which counts in parts of 65536.
fn fraction(value: &str) -> f32 {
    let value = value.trim();
    let (number, unit) = match (value.strip_suffix('f'), value.strip_suffix('%')) {
        (Some(number), _) => (number, 1.0 / 65536.0),
        (_, Some(number)) => (number, 0.01),
        _ => (value, 1.0),
    };
    let share = number.parse::<f32>().unwrap_or(0.0) * unit;
    if share.is_finite() { share } else { 0.0 }
}

/// Degrees, or with `fd` parts of 65536 of one.
fn angle(value: &str) -> f32 {
    let (number, unit) = match value.strip_suffix("fd") {
        Some(number) => (number, 1.0 / 65536.0),
        None => (value, 1.0),
    };
    let degrees = number.parse::<f32>().unwrap_or(0.0) * unit;
    if degrees.is_finite() {
        degrees % 360.0
    } else {
        0.0
    }
}

/// `#4472c4 [3204]` or `silver`.
fn color(value: Option<&str>) -> Option<Color> {
    let name = value?.split_whitespace().next()?;
    match name.strip_prefix('#') {
        Some(short) if short.len() == 3 => {
            let doubled: String = short.chars().flat_map(|c| [c, c]).collect();
            hex(&doubled)
        }
        Some(long) => hex(long),
        None => preset_color(name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Relations;

    fn shapes(xml: &str) -> Vec<Drawing> {
        let part = Arc::new(PartText::new(
            Arc::from(xml),
            Arc::new(Relations::default()),
        ));
        read(&part, 0, xml.len())
    }

    #[test]
    fn a_watermark_is_words_stretched_over_the_middle_of_the_page() {
        let found = shapes(
            r##"<w:pict><v:shapetype id="_x0000_t136"/><v:shape type="#_x0000_t136" style="position:absolute;margin-left:0;margin-top:0;width:412.4pt;height:247.45pt;rotation:315;z-index:-251658752;mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin" fillcolor="silver" stroked="f"><v:fill opacity=".5"/><v:textpath style="font-family:&quot;Calibri&quot;;font-size:1pt" string="DRAFT"/></v:shape></w:pict>"##,
        );
        let anchor = found[0].anchor.unwrap();
        assert!(anchor.behind);
        assert_eq!(anchor.h, (Relative::Margin, Place::Center));
        let Content::Vml(shapes) = &found[0].content else {
            panic!("not VML");
        };
        assert_eq!(shapes[0].rotation, 315.0);
        let Kind::Words {
            text,
            family,
            color,
            ..
        } = &shapes[0].kind
        else {
            panic!("not words");
        };
        assert_eq!((text.as_str(), family.as_str()), ("DRAFT", "Calibri"));
        assert_eq!(color.alpha, 0.5);
    }

    #[test]
    fn a_shape_takes_its_outline_from_its_type_and_its_colours_from_its_fill() {
        // The number in a type's name means nothing beside the one it states.
        let named = r##"<w:pict><v:shapetype id="_x0000_t3" o:spt="202" path="m,l,1,1,1xe"></v:shapetype><v:shape type="#_x0000_t3" style="width:20pt;height:20pt"/></w:pict>"##;
        let found = shapes(named);
        let Content::Vml(made) = &found[0].content else {
            panic!("not VML");
        };
        assert!(matches!(
            made[0].kind,
            Kind::Outline {
                form: Form::Preset("rect"),
                ..
            }
        ));
        let xml = r##"<w:pict><v:shapetype id="_x0000_t99" coordsize="10,10" path="m,l10,5,,10xe"></v:shapetype><v:shape type="#_x0000_t99" style="width:20pt;height:20pt" fillcolor="red"><v:fill color2="blue" angle="180" focus="100%" type="gradient"/></v:shape></w:pict>"##;
        let found = shapes(xml);
        let Content::Vml(made) = &found[0].content else {
            panic!("not VML");
        };
        let Kind::Outline {
            form: Form::Own(pieces),
            fill: Some(Fill::Linear(stops, angle)),
            ..
        } = &made[0].kind
        else {
            panic!("not an outline of its own");
        };
        assert_eq!((pieces.len(), stops.len(), *angle), (1, 2, 180.0));
        assert_eq!(stops[0].1, Color::rgb(1.0, 0.0, 0.0));
    }

    #[test]
    fn a_page_is_filled_with_a_picture_only_when_the_file_has_it() {
        let text = r##"<w:document xmlns:w="w" xmlns:v="v" xmlns:r="urn:r/relationships"><w:background w:color="FFFFFF"><v:background fillcolor="#ffc"><v:fill r:id="rId2" type="tile"/></v:background></w:background></w:document>"##;
        let part = Arc::new(PartText::new(Arc::from(text), Arc::default()));
        let start = text.find("<w:background").unwrap();
        let end = text.find("</w:document>").unwrap();
        let drawing = background(&part, start, end).unwrap();
        let Content::Vml(shapes) = &drawing.content else {
            panic!("not VML");
        };
        let Kind::Outline { fill, line, .. } = &shapes[0].kind else {
            panic!("not an outline");
        };
        assert!(matches!(fill, Some(Fill::Plain(_))) && line.is_none());
    }

    #[test]
    fn a_group_places_its_shapes_in_its_own_units() {
        let found = shapes(
            r##"<w:pict><v:group style="width:100pt;height:50pt" coordorigin="1000,0" coordsize="2000,1000"><v:rect style="left:2000;top:500;width:1000;height:500" fillcolor="#f00"/></v:group></w:pict>"##,
        );
        let Content::Vml(shapes) = &found[0].content else {
            panic!("not VML");
        };
        let rect = shapes[0].rect;
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (50.0, 25.0, 50.0, 25.0)
        );
        assert!(matches!(
            shapes[0].kind,
            Kind::Outline { fill: Some(ref color), .. } if matches!(*color, Fill::Plain(c) if c == Color::rgb(1.0, 0.0, 0.0))
        ));
    }
}
