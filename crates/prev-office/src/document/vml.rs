//! The shapes of older documents, and of watermarks in new ones: VML inside
//! `w:pict` and `w:object`.

use std::sync::Arc;

use super::drawing::{Content, Drawing};
use super::model::{Anchor, Place, Relative, Wrap};
use super::props::Name;
use super::shared::PartText;
use crate::color::{hex, preset_color};
use crate::package::{self, Node, attr_ns, child};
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

#[derive(Debug, Clone)]
pub enum Kind {
    Picture {
        part: Name,
        /// How much of each side is cut off: left, top, right, bottom.
        crop: [f32; 4],
    },
    Outline {
        preset: &'static str,
        fill: Option<Color>,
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
pub struct Text {
    /// Where its `w:txbxContent` is in the part.
    pub at: usize,
    pub insets: [f32; 4],
    pub turns: i8,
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
        wrap: match child(node, "wrap").and_then(|wrap| wrap.attribute("type")) {
            Some("square" | "tight" | "through") => Wrap::Square,
            Some("topAndBottom") => Wrap::TopBottom,
            _ => Wrap::None,
        },
        behind: style.get("z-index").is_some_and(|z| z.starts_with('-')),
        distance: [
            style.length("mso-wrap-distance-top").unwrap_or(0.0),
            style.length("mso-wrap-distance-left").unwrap_or(9.0),
            style.length("mso-wrap-distance-bottom").unwrap_or(0.0),
            style.length("mso-wrap-distance-right").unwrap_or(9.0),
        ],
    });
    Some(Drawing {
        width,
        height,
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
    let preset = match node.tag_name().name() {
        "rect" => "rect",
        "roundrect" => "roundRect",
        "oval" => "ellipse",
        "line" => "line",
        "shape" => preset_of(node.attribute("type")?)?,
        _ => return None,
    };
    let stroke_node = child(node, "stroke");
    let stroked = node.attribute("stroked").is_none_or(on)
        && stroke_node
            .and_then(|stroke| stroke.attribute("on"))
            .is_none_or(on);
    let weight = node.attribute("strokeweight").and_then(length);
    let line = stroked.then(|| {
        let color = color(node.attribute("strokecolor")).unwrap_or(Color::BLACK);
        (weight.unwrap_or(0.75).clamp(0.0, 200.0), color)
    });
    Some(Kind::Outline {
        preset,
        fill: (filled && preset != "line").then_some(fill),
        line,
    })
}

/// The shape Office's number for it (`#_x0000_t202`) means.
fn preset_of(kind: &str) -> Option<&'static str> {
    let number = kind.rsplit_once("_t")?.1;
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
            Kind::Outline { fill: Some(color), .. } if color == Color::rgb(1.0, 0.0, 0.0)
        ));
    }
}
