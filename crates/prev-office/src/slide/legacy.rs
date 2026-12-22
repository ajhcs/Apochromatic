//! Diagrams from before 2007 (org charts, cycles, targets), which a slide
//! keeps as a group of shapes in its legacy VML drawing.

use super::Render;
use crate::package::{self, Node, attr_ns, children};
use crate::text;
use crate::types::{Affine, Cap, Color, Join, Paint, Path, Point, Rect, Segment, Stroke};

const MAX_DEPTH: u32 = 8;
const MAX_SHAPES: usize = 2_000;
/// The text size of a diagram that names none, in points.
const TEXT_SIZE: f32 = 12.0;

struct Drawing {
    /// The part it is in, for the texts beside it.
    part: String,
    size: f32,
    left: usize,
}

/// Draws the VML group `spid` into `area`. `false` when it is not there.
pub fn draw(render: &mut Render<'_>, spid: &str, area: Rect) -> bool {
    let parts: Vec<String> = ["vmlDrawing", "legacyDrawing"]
        .iter()
        .filter_map(|kind| render.relations.of_kind(kind).map(str::to_string))
        .collect();
    for part in parts {
        let Some(source) = render.package.text(&part) else {
            continue;
        };
        let Some(document) = package::parse(&source) else {
            continue;
        };
        let group = document.descendants().find(|node| {
            node.tag_name().name() == "group" && [name(*node), id(*node)].contains(&Some(spid))
        });
        let Some(group) = group else {
            continue;
        };
        let size = group
            .descendants()
            .find_map(|node| node.attributes().find(|a| a.name() == "dgmfontsize"))
            .and_then(|size| size.value().parse::<f32>().ok())
            .filter(|size| (1.0..200.0).contains(size));
        let mut drawing = Drawing {
            part,
            size: size.unwrap_or(TEXT_SIZE),
            left: MAX_SHAPES,
        };
        draw_group(render, &mut drawing, group, area, 0);
        return true;
    }
    false
}

fn id(node: Node<'_>) -> Option<&str> {
    node.attribute("id")
}

/// `o:spid`, which is the id a slide uses when `id` is a name.
fn name(node: Node<'_>) -> Option<&str> {
    node.attributes()
        .find(|attribute| attribute.name() == "spid")
        .map(|attribute| attribute.value())
}

/// A value of the `style` attribute.
fn styled<'a>(node: Node<'a>, wanted: &str) -> Option<&'a str> {
    node.attribute("style")?.split(';').find_map(|entry| {
        let (key, value) = entry.split_once(':')?;
        (key.trim() == wanted).then_some(value.trim())
    })
}

/// The box of a shape in the units of its group.
fn box_of(node: Node<'_>) -> Option<Rect> {
    let side = |name: &str| {
        styled(node, name)
            .map_or(Some(0.0), |value| value.parse::<f32>().ok())
            .filter(|value| value.is_finite())
    };
    Some(Rect {
        x: side("left")?,
        y: side("top")?,
        width: side("width")?,
        height: side("height")?,
    })
}

fn pair(node: Node<'_>, name: &str) -> Option<(f32, f32)> {
    let (a, b) = node.attribute(name)?.split_once(',')?;
    let (a, b) = (a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?);
    (a.is_finite() && b.is_finite()).then_some((a, b))
}

fn draw_group(
    render: &mut Render<'_>,
    drawing: &mut Drawing,
    group: Node<'_>,
    area: Rect,
    depth: u32,
) {
    let (x, y) = pair(group, "coordorigin").unwrap_or((0.0, 0.0));
    let (width, height) = pair(group, "coordsize").unwrap_or((1000.0, 1000.0));
    if width <= 0.0 || height <= 0.0 || depth > MAX_DEPTH {
        return;
    }
    let to_page = Affine::translate(-x, -y)
        .then(Affine::scale(area.width / width, area.height / height))
        .then(Affine::translate(area.x, area.y));
    for node in group.children().filter(Node::is_element) {
        if drawing.left == 0 {
            return;
        }
        drawing.left -= 1;
        let Some(own) = box_of(node) else {
            continue;
        };
        if node.tag_name().name() == "group" {
            draw_group(render, drawing, node, mapped(own, to_page), depth + 1);
        } else {
            draw_shape(render, drawing, node, own, to_page);
        }
    }
}

fn mapped(area: Rect, by: Affine) -> Rect {
    let at = by.apply(Point {
        x: area.x,
        y: area.y,
    });
    Rect {
        x: at.x,
        y: at.y,
        width: area.width * by.0[0],
        height: area.height * by.0[3],
    }
}

fn draw_shape(
    render: &mut Render<'_>,
    drawing: &Drawing,
    node: Node<'_>,
    own: Rect,
    to_page: Affine,
) {
    let kind = node.attribute("type").unwrap_or_default();
    let on_page = mapped(own, to_page);
    let outline = match (node.tag_name().name(), kind) {
        ("roundrect", _) => {
            let share = node.attribute("arcsize").and_then(arc_share).unwrap_or(0.2);
            rounded(on_page, share.clamp(0.0, 0.5))
        }
        ("rect", _) | (_, "#_x0000_t1") => Path::rect(on_page),
        ("oval", _) | (_, "#_x0000_t3") => oval(on_page),
        (_, "#_x0000_t32" | "#_x0000_t33" | "#_x0000_t34") => connector(node, kind, own, to_page),
        _ => return,
    };
    let is_line = kind.starts_with("#_x0000_t3") && kind.len() > 10;
    let said = |name: &str| !matches!(node.attribute(name), Some("f" | "false"));
    if said("filled") && !is_line {
        let color = node.attribute("fillcolor").and_then(color);
        let paint = Paint::Solid(color.unwrap_or(Color::WHITE));
        render.canvas.fill(&outline, &paint, false);
    }
    if said("stroked") {
        let width = node
            .attribute("strokeweight")
            .and_then(|width| width.strip_suffix("pt")?.parse::<f32>().ok())
            .unwrap_or(0.75);
        let color = node.attribute("strokecolor").and_then(color);
        let stroke = Stroke {
            width,
            paint: Paint::Solid(color.unwrap_or(Color::BLACK)),
            cap: Cap::Butt,
            join: Join::Miter,
            dash: Vec::new(),
        };
        render.canvas.stroke(&outline, &stroke);
    }
    if let Some(words) = words(render, drawing, node) {
        draw_words(render, &words, drawing.size, on_page);
    }
}

/// `arcsize`: a share of the shorter side, in 65536ths when it ends in `f`.
fn arc_share(value: &str) -> Option<f32> {
    match value.strip_suffix('f') {
        Some(parts) => Some(parts.parse::<f32>().ok()? / 65_536.0),
        None => value.parse().ok(),
    }
    .filter(|share| share.is_finite())
}

/// `#rrggbb` or a name, with the scheme's number after it.
fn color(value: &str) -> Option<Color> {
    let value = value.split_whitespace().next()?;
    match value {
        "black" => return Some(Color::BLACK),
        "white" => return Some(Color::WHITE),
        "red" => return Some(Color::rgb(1.0, 0.0, 0.0)),
        "blue" => return Some(Color::rgb(0.0, 0.0, 1.0)),
        "yellow" => return Some(Color::rgb(1.0, 1.0, 0.0)),
        _ => {}
    }
    let digits = value.strip_prefix('#')?;
    let number = u32::from_str_radix(digits, 16).ok()?;
    let part = |shift: u32| ((number >> shift) & 255) as f32 / 255.0;
    match digits.len() {
        6 => Some(Color::rgb(part(16), part(8), part(0))),
        3 => {
            let part = |shift: u32| ((number >> shift) & 15) as f32 / 15.0;
            Some(Color::rgb(part(8), part(4), part(0)))
        }
        _ => None,
    }
}

/// A line between two shapes, straight or with corners. It is turned in the
/// units of its group, before those are stretched to the page.
fn connector(node: Node<'_>, kind: &str, own: Rect, to_page: Affine) -> Path {
    let (w, h) = (own.width / 2.0, own.height / 2.0);
    let middle = node
        .attribute("adj")
        .and_then(|adj| adj.split(',').next()?.trim().parse::<f32>().ok())
        .unwrap_or(10_800.0)
        / 21_600.0;
    let bend = own.width * middle - w;
    let points = match kind {
        "#_x0000_t32" => vec![(-w, -h), (w, h)],
        "#_x0000_t33" => vec![(-w, -h), (w, -h), (w, h)],
        _ => vec![(-w, -h), (bend, -h), (bend, h), (w, h)],
    };
    let flip = styled(node, "flip").unwrap_or_default();
    let sign = |axis: char| if flip.contains(axis) { -1.0 } else { 1.0 };
    let turn = styled(node, "rotation")
        .and_then(|turn| turn.parse::<f32>().ok())
        .filter(|turn| turn.is_finite())
        .unwrap_or(0.0);
    // VML turns first and mirrors what comes of it.
    let place = Affine::rotate(turn)
        .then(Affine::scale(sign('x'), sign('y')))
        .then(Affine::translate(own.x + w, own.y + h))
        .then(to_page);
    let mut path = Vec::with_capacity(points.len());
    for (x, y) in points {
        let at = place.apply(Point { x, y });
        path.push(if path.is_empty() {
            Segment::Move(at)
        } else {
            Segment::Line(at)
        });
    }
    Path(path)
}

fn oval(area: Rect) -> Path {
    corners(area, area.width / 2.0, area.height / 2.0)
}

fn rounded(area: Rect, share: f32) -> Path {
    let radius = area.width.min(area.height) * share;
    corners(area, radius, radius)
}

/// A box whose corners are quarters of an ellipse.
fn corners(area: Rect, rx: f32, ry: f32) -> Path {
    const K: f32 = 0.447_715_2;
    let (l, t) = (area.x, area.y);
    let (r, b) = (l + area.width, t + area.height);
    let at = |x, y| Point { x, y };
    let (kx, ky) = (rx * K, ry * K);
    Path(vec![
        Segment::Move(at(l + rx, t)),
        Segment::Line(at(r - rx, t)),
        Segment::Curve(at(r - kx, t), at(r, t + ky), at(r, t + ry)),
        Segment::Line(at(r, b - ry)),
        Segment::Curve(at(r, b - ky), at(r - kx, b), at(r - rx, b)),
        Segment::Line(at(l + rx, b)),
        Segment::Curve(at(l + kx, b), at(l, b - ky), at(l, b - ry)),
        Segment::Line(at(l, t + ry)),
        Segment::Curve(at(l, t + ky), at(l + kx, t), at(l + rx, t)),
        Segment::Close,
    ])
}

/// The words of a shape, from the part its `p:textdata` names: records as in
/// the old binary format.
fn words(render: &Render<'_>, drawing: &Drawing, node: Node<'_>) -> Option<String> {
    let id = children(node, "textdata").next()?;
    let id = id.attribute("id").or_else(|| attr_ns(id, "id"))?;
    let relations = render.package.relations(&drawing.part);
    let bytes = render.package.bytes(relations.part(id)?)?;
    text_of(&bytes)
}

fn text_of(bytes: &[u8]) -> Option<String> {
    let mut rest = bytes;
    while let [version, _, k0, k1, a, b, c, d, body @ ..] = rest {
        // A record that holds others.
        if version & 15 == 15 {
            rest = body;
            continue;
        }
        let length = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        let data = body.get(..length)?;
        match u16::from_le_bytes([*k0, *k1]) {
            0x0FA0 => {
                let units: Vec<u16> = data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_le_bytes(*pair))
                    .collect();
                return Some(String::from_utf16_lossy(&units));
            }
            0x0FA8 => return Some(data.iter().map(|byte| char::from(*byte)).collect()),
            _ => rest = &body[length..],
        }
    }
    None
}

fn draw_words(render: &mut Render<'_>, words: &str, size: f32, area: Rect) {
    let mut xml =
        String::from("<b><bodyPr anchor=\"ctr\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\"/>");
    for line in words.split(['\r', '\n', '\u{b}']) {
        xml.push_str("<p><pPr algn=\"ctr\"/><r><t>");
        for letter in line.chars() {
            match letter {
                '<' => xml.push_str("&lt;"),
                '&' => xml.push_str("&amp;"),
                other if other >= ' ' => xml.push(other),
                _ => {}
            }
        }
        xml.push_str("</t></r></p>");
    }
    xml.push_str("</b>");
    let Some(document) = package::parse(&xml) else {
        return;
    };
    let body = text::Body {
        node: document.root_element(),
        properties: Vec::new(),
        lists: Vec::new(),
        color: None,
        typeface: None,
        bold: None,
        italic: None,
        size,
        insets: None,
        anchor: None,
    };
    text::draw(render, &body, area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_connector_runs_from_child_to_parent() {
        let document = roxmltree::Document::parse(
            r#"<shape style="left:3006;top:1126;width:144;height:1008;rotation:270;flip:x" adj="10800,0,0"/>"#,
        )
        .unwrap();
        let node = document.root_element();
        let own = box_of(node).unwrap();
        let path = connector(node, "#_x0000_t34", own, Affine::IDENTITY);
        let ends: Vec<(i32, i32)> = path
            .0
            .iter()
            .filter_map(|step| match step {
                Segment::Move(at) | Segment::Line(at) => {
                    Some((at.x.round() as i32, at.y.round() as i32))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            ends,
            [(3582, 1702), (3582, 1630), (2574, 1630), (2574, 1558)]
        );
    }

    #[test]
    fn text_records_are_read_and_damage_is_not_followed() {
        let mut bytes = vec![
            15, 0, 0x22, 0x10, 36, 0, 0, 0, 0, 0, 0x9F, 0x0F, 4, 0, 0, 0, 1, 2, 3, 4,
        ];
        bytes.extend_from_slice(&[0, 0, 0xA0, 0x0F, 4, 0, 0, 0, b'H', 0, b'i', 0]);
        assert_eq!(text_of(&bytes).as_deref(), Some("Hi"));
        assert_eq!(text_of(&bytes[..bytes.len() - 1]), None);
        assert_eq!(text_of(&[0, 0, 1, 1, 255, 255, 255, 255]), None);
    }

    #[test]
    fn colors_carry_a_scheme_number_that_is_not_needed() {
        assert_eq!(color("#ff0000 [4]"), Some(Color::rgb(1.0, 0.0, 0.0)));
        assert_eq!(color("black [1]"), Some(Color::BLACK));
        assert_eq!(color("#12"), None);
    }
}
