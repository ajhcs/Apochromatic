//! Fills, lines, arrow heads and shadows: what a shape's paint says, worked
//! out from the XML and the theme.

use crate::color::{Palette, Theme};
use crate::package::{Node, child, children, number};
use crate::pdf::Canvas;
use crate::types::{
    Cap, Color, EMU, Gradient, GradientKind, Join, Paint, Path, Point, Rect, Segment, Stroke,
};

pub const FILLS: [&str; 6] = [
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];

/// What a shape is filled with.
#[derive(Debug, Clone)]
pub enum Fill<'a> {
    None,
    Paint(Paint),
    /// A picture: the `a:blipFill`.
    Blip(Node<'a>),
    /// Whatever the enclosing group is filled with.
    Group,
}

/// The first fill element among the children of `node`.
pub fn fill_element<'a>(node: Node<'a>) -> Option<Node<'a>> {
    node.children()
        .find(|child| child.is_element() && FILLS.contains(&child.tag_name().name()))
}

/// What the fill element `node` (`a:solidFill`, `a:gradFill`...) paints in
/// an area `width` by `height`.
pub fn resolve_fill<'a>(
    palette: &Palette,
    node: Node<'a>,
    placeholder: Option<Color>,
    width: f32,
    height: f32,
) -> Fill<'a> {
    match node.tag_name().name() {
        "solidFill" => match palette.color(node, placeholder) {
            Some(color) => Fill::Paint(Paint::Solid(color)),
            None => Fill::None,
        },
        "gradFill" => {
            gradient(palette, node, placeholder, width, height).map_or(Fill::None, Fill::Paint)
        }
        "pattFill" => pattern(palette, node, placeholder).map_or(Fill::None, Fill::Paint),
        "blipFill" => Fill::Blip(node),
        "grpFill" => Fill::Group,
        _ => Fill::None,
    }
}

fn gradient(
    palette: &Palette,
    node: Node<'_>,
    placeholder: Option<Color>,
    width: f32,
    height: f32,
) -> Option<Paint> {
    let mut stops: Vec<(f32, Color)> = child(node, "gsLst")
        .map(|list| {
            children(list, "gs")
                .filter_map(|stop| {
                    let position = (number(stop, "pos")? / 100_000.0).clamp(0.0, 1.0);
                    Some((position, palette.color(stop, placeholder)?))
                })
                .collect()
        })
        .unwrap_or_default();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    match stops.len() {
        0 => return None,
        1 => return Some(Paint::Solid(stops[0].1)),
        _ => {}
    }
    let center = Point {
        x: width / 2.0,
        y: height / 2.0,
    };
    let kind = if let Some(path) = child(node, "path") {
        // An empty `a:tileRect` makes PowerPoint ignore the focus and centre
        // the ramp (measured in Oxi's PowerPoint experiments).
        let centred = child(node, "tileRect").is_some_and(|rect| rect.attributes().len() == 0);
        let rect = child(path, "fillToRect").filter(|_| !centred);
        let share =
            |name: &str| rect.and_then(|rect| number(rect, name)).unwrap_or(50_000.0) / 100_000.0;
        let cx = width * (share("l") + (1.0 - share("r"))) / 2.0;
        let cy = height * (share("t") + (1.0 - share("b"))) / 2.0;
        let reach_x = cx.max(width - cx);
        let reach_y = cy.max(height - cy);
        GradientKind::Radial {
            center: Point { x: cx, y: cy },
            radius: reach_x.hypot(reach_y).max(0.01),
        }
    } else {
        let lin = child(node, "lin");
        let angle = lin.and_then(|lin| number(lin, "ang")).unwrap_or(0.0) / 60_000.0;
        let scaled = lin
            .and_then(|lin| lin.attribute("scaled"))
            .is_some_and(|v| v == "1" || v == "true");
        let radians = angle.to_radians();
        let mut direction = (radians.cos(), radians.sin());
        if scaled && width > 0.0 && height > 0.0 {
            direction = (direction.0 / width, direction.1 / height);
            let length = direction.0.hypot(direction.1).max(f32::EPSILON);
            direction = (direction.0 / length, direction.1 / length);
        }
        let reach = (width / 2.0 * direction.0).abs() + (height / 2.0 * direction.1).abs();
        let reach = reach.max(0.01);
        GradientKind::Linear {
            from: Point {
                x: center.x - direction.0 * reach,
                y: center.y - direction.1 * reach,
            },
            to: Point {
                x: center.x + direction.0 * reach,
                y: center.y + direction.1 * reach,
            },
        }
    };
    Some(Paint::Gradient(Gradient { stops, kind }))
}

/// Patterns become a blend of both colors by how much ink the pattern has.
fn pattern(palette: &Palette, node: Node<'_>, placeholder: Option<Color>) -> Option<Paint> {
    let front = child(node, "fgClr").and_then(|n| palette.color(n, placeholder))?;
    let back = child(node, "bgClr")
        .and_then(|n| palette.color(n, placeholder))
        .unwrap_or(Color::WHITE);
    let name = node.attribute("prst").unwrap_or("pct50");
    let ink = if let Some(percent) = name.strip_prefix("pct") {
        percent.parse::<f32>().unwrap_or(50.0) / 100.0
    } else if name.starts_with("dk") || name.starts_with("wd") || name == "solidDmnd" {
        0.6
    } else if name.starts_with("lt") || name.starts_with("sm") {
        0.3
    } else if name.starts_with("dash") || name.contains("Cross") || name == "trellis" {
        0.4
    } else {
        0.35
    };
    Some(Paint::Solid(mix(back, front, ink)))
}

pub fn mix(from: Color, to: Color, amount: f32) -> Color {
    let amount = amount.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * amount;
    Color {
        red: lerp(from.red, to.red),
        green: lerp(from.green, to.green),
        blue: lerp(from.blue, to.blue),
        alpha: lerp(from.alpha, to.alpha),
    }
}

/// A paint lightened (above 0) or darkened (below 0).
pub fn shade(paint: &Paint, amount: f32) -> Paint {
    if amount == 0.0 {
        return paint.clone();
    }
    let target = if amount > 0.0 {
        Color::WHITE
    } else {
        Color::BLACK
    };
    let adjust = |color: Color| {
        let mixed = mix(color, target, amount.abs());
        Color {
            alpha: color.alpha,
            ..mixed
        }
    };
    match paint {
        Paint::Solid(color) => Paint::Solid(adjust(*color)),
        Paint::Gradient(gradient) => Paint::Gradient(Gradient {
            stops: gradient
                .stops
                .iter()
                .map(|&(at, color)| (at, adjust(color)))
                .collect(),
            kind: gradient.kind,
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndKind {
    Triangle,
    Arrow,
    Stealth,
    Diamond,
    Oval,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct End {
    pub kind: EndKind,
    /// Width and length as multiples of the line's width.
    pub width: f32,
    pub length: f32,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub stroke: Stroke,
    pub head: Option<End>,
    pub tail: Option<End>,
}

/// Collects what `a:ln` elements say, the most general first.
pub struct LineBuilder<'p> {
    palette: &'p Palette,
    width: f32,
    paint: Option<Paint>,
    cap: Cap,
    join: Join,
    dash: Vec<f32>,
    head: Option<End>,
    tail: Option<End>,
    drawn: bool,
}

impl<'p> LineBuilder<'p> {
    pub fn new(palette: &'p Palette) -> Self {
        Self {
            palette,
            width: 0.75,
            paint: None,
            cap: Cap::Butt,
            join: Join::Round,
            dash: Vec::new(),
            head: None,
            tail: None,
            drawn: false,
        }
    }

    /// Applies one `a:ln`; what it does not state stays as it was.
    pub fn apply(&mut self, line: Node<'_>, placeholder: Option<Color>, area: (f32, f32)) {
        self.drawn = true;
        if let Some(width) = number(line, "w") {
            self.width = (width / EMU).max(0.0);
        }
        match line.attribute("cap") {
            Some("rnd") => self.cap = Cap::Round,
            Some("sq") => self.cap = Cap::Square,
            Some("flat") => self.cap = Cap::Butt,
            _ => {}
        }
        if let Some(fill) = fill_element(line) {
            self.paint = match resolve_fill(self.palette, fill, placeholder, area.0, area.1) {
                Fill::Paint(paint) => Some(paint),
                _ => None,
            };
        }
        if let Some(dash) = child(line, "prstDash").and_then(|n| n.attribute("val")) {
            self.dash = preset_dash(dash);
        }
        if let Some(custom) = child(line, "custDash") {
            self.dash = children(custom, "ds")
                .flat_map(|ds| {
                    [
                        number(ds, "d").unwrap_or(100_000.0) / 100_000.0,
                        number(ds, "sp").unwrap_or(100_000.0) / 100_000.0,
                    ]
                })
                .collect();
        }
        for node in line.children().filter(|node| node.is_element()) {
            match node.tag_name().name() {
                "round" => self.join = Join::Round,
                "bevel" => self.join = Join::Bevel,
                "miter" => self.join = Join::Miter,
                "headEnd" => self.head = line_end(node),
                "tailEnd" => self.tail = line_end(node),
                _ => {}
            }
        }
    }

    pub fn build(self) -> Option<Line> {
        let paint = self.paint?;
        if !self.drawn || self.width <= 0.0 {
            return None;
        }
        let unit = self.width.max(0.75);
        // The lengths take in the caps, which stick out half a line width at
        // each end: a round dot is a circle, not a pill that meets the next.
        let caps = if self.cap == Cap::Butt {
            0.0
        } else {
            self.width
        };
        let dash = self
            .dash
            .iter()
            .enumerate()
            .map(|(at, part)| {
                let part = if at % 2 == 0 {
                    part * unit - caps
                } else {
                    part * unit + caps
                };
                part.max(0.05)
            })
            .collect();
        Some(Line {
            stroke: Stroke {
                width: self.width,
                paint,
                cap: self.cap,
                join: self.join,
                dash,
            },
            head: self.head,
            tail: self.tail,
        })
    }
}

fn preset_dash(name: &str) -> Vec<f32> {
    match name {
        "dot" => vec![1.0, 3.0],
        "dash" => vec![4.0, 3.0],
        "lgDash" => vec![8.0, 3.0],
        "dashDot" => vec![4.0, 3.0, 1.0, 3.0],
        "lgDashDot" => vec![8.0, 3.0, 1.0, 3.0],
        "lgDashDotDot" => vec![8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
        "sysDash" => vec![3.0, 1.0],
        "sysDot" => vec![1.0, 1.0],
        "sysDashDot" => vec![3.0, 1.0, 1.0, 1.0],
        "sysDashDotDot" => vec![3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        _ => Vec::new(),
    }
}

fn line_end(node: Node<'_>) -> Option<End> {
    let kind = match node.attribute("type")? {
        "triangle" => EndKind::Triangle,
        "arrow" => EndKind::Arrow,
        "stealth" => EndKind::Stealth,
        "diamond" => EndKind::Diamond,
        "oval" => EndKind::Oval,
        _ => return None,
    };
    let size = |name: &str| match node.attribute(name) {
        Some("sm") => 2.0,
        Some("lg") => 5.0,
        _ => 3.0,
    };
    Some(End {
        kind,
        width: size("w"),
        length: size("len"),
    })
}

/// How far a line is cut short so it does not poke through a filled head.
fn setback(end: &End, width: f32) -> f32 {
    let length = end.length * width.max(1.5);
    match end.kind {
        EndKind::Triangle | EndKind::Stealth => length * 0.75,
        EndKind::Diamond | EndKind::Oval => length * 0.5,
        EndKind::Arrow => 0.0,
    }
}

fn first_point(path: &Path) -> Option<(Point, Point)> {
    let mut at = None;
    for segment in &path.0 {
        match *segment {
            Segment::Move(point) => at = Some(point),
            Segment::Line(next) | Segment::Curve(next, _, _) => {
                let from = at?;
                let toward = match *segment {
                    Segment::Curve(control, _, _) if distance(from, control) > 1e-4 => control,
                    _ => next,
                };
                return Some((from, toward));
            }
            Segment::Close => return None,
        }
    }
    None
}

fn last_point(path: &Path) -> Option<(Point, Point)> {
    let mut previous = None;
    let mut at = None;
    for segment in &path.0 {
        match *segment {
            Segment::Move(point) => {
                at = Some(point);
                previous = None;
            }
            Segment::Line(next) => {
                previous = at;
                at = Some(next);
            }
            Segment::Curve(first, second, next) => {
                previous = Some(if distance(second, next) > 1e-4 {
                    second
                } else {
                    first
                });
                at = Some(next);
            }
            Segment::Close => return None,
        }
    }
    Some((at?, previous?))
}

fn distance(a: Point, b: Point) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn unit(from: Point, to: Point) -> Option<(f32, f32)> {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx.hypot(dy);
    (length > 1e-5).then(|| (dx / length, dy / length))
}

/// The path with each end that has a filled head pulled back.
pub fn trimmed(path: &Path, line: &Line) -> Path {
    let mut segments = path.0.clone();
    if let (Some(end), Some((from, toward))) = (line.head, first_point(path))
        && let Some(direction) = unit(from, toward)
    {
        let back = setback(&end, line.stroke.width).min(distance(from, toward).max(0.0) * 4.0);
        let moved = Point {
            x: from.x + direction.0 * back,
            y: from.y + direction.1 * back,
        };
        if let Some(Segment::Move(point)) =
            segments.iter_mut().find(|s| matches!(s, Segment::Move(_)))
        {
            *point = moved;
        }
    }
    if let (Some(end), Some((to, from))) = (line.tail, last_point(path))
        && let Some(direction) = unit(to, from)
    {
        let back = setback(&end, line.stroke.width);
        let moved = Point {
            x: to.x + direction.0 * back,
            y: to.y + direction.1 * back,
        };
        if let Some(last) = segments
            .iter_mut()
            .rev()
            .find(|s| !matches!(s, Segment::Close))
        {
            match last {
                Segment::Move(point) | Segment::Line(point) => *point = moved,
                Segment::Curve(_, _, point) => *point = moved,
                Segment::Close => {}
            }
        }
    }
    Path(segments)
}

/// Draws the heads at the ends of an open path.
pub fn draw_ends(canvas: &mut Canvas, path: &Path, line: &Line) {
    if let (Some(end), Some((tip, toward))) = (line.head, first_point(path))
        && let Some(direction) = unit(toward, tip)
    {
        draw_end(canvas, tip, direction, &end, line);
    }
    if let (Some(end), Some((tip, from))) = (line.tail, last_point(path))
        && let Some(direction) = unit(from, tip)
    {
        draw_end(canvas, tip, direction, &end, line);
    }
}

/// `direction` points out of the line, at the tip.
fn draw_end(canvas: &mut Canvas, tip: Point, direction: (f32, f32), end: &End, line: &Line) {
    let unit_width = line.stroke.width.max(1.5);
    let length = end.length * unit_width;
    let width = end.width * unit_width;
    let normal = (-direction.1, direction.0);
    let at = |along: f32, across: f32| Point {
        x: tip.x - direction.0 * along + normal.0 * across,
        y: tip.y - direction.1 * along + normal.1 * across,
    };
    let solid = Stroke {
        dash: Vec::new(),
        cap: Cap::Butt,
        join: Join::Miter,
        ..line.stroke.clone()
    };
    let polygon = |points: &[Point]| {
        let mut segments = vec![Segment::Move(points[0])];
        segments.extend(points[1..].iter().map(|&point| Segment::Line(point)));
        segments.push(Segment::Close);
        Path(segments)
    };
    match end.kind {
        EndKind::Triangle => {
            let path = polygon(&[
                at(0.0, 0.0),
                at(length, width / 2.0),
                at(length, -width / 2.0),
            ]);
            canvas.fill(&path, &line.stroke.paint, false);
        }
        EndKind::Stealth => {
            let path = polygon(&[
                at(0.0, 0.0),
                at(length, width / 2.0),
                at(length * 0.6, 0.0),
                at(length, -width / 2.0),
            ]);
            canvas.fill(&path, &line.stroke.paint, false);
        }
        EndKind::Diamond => {
            let path = polygon(&[
                at(0.0, 0.0),
                at(length / 2.0, width / 2.0),
                at(length, 0.0),
                at(length / 2.0, -width / 2.0),
            ]);
            canvas.fill(&path, &line.stroke.paint, false);
        }
        EndKind::Oval => {
            let center = at(length / 2.0, 0.0);
            let k = 0.552_284_8;
            let (rx, ry) = (length / 2.0, width / 2.0);
            let place = |x: f32, y: f32| Point {
                x: center.x + direction.0 * x + normal.0 * y,
                y: center.y + direction.1 * x + normal.1 * y,
            };
            let path = Path(vec![
                Segment::Move(place(rx, 0.0)),
                Segment::Curve(place(rx, ry * k), place(rx * k, ry), place(0.0, ry)),
                Segment::Curve(place(-rx * k, ry), place(-rx, ry * k), place(-rx, 0.0)),
                Segment::Curve(place(-rx, -ry * k), place(-rx * k, -ry), place(0.0, -ry)),
                Segment::Curve(place(rx * k, -ry), place(rx, -ry * k), place(rx, 0.0)),
                Segment::Close,
            ]);
            canvas.fill(&path, &line.stroke.paint, false);
        }
        EndKind::Arrow => {
            let path = Path(vec![
                Segment::Move(at(length, width / 2.0)),
                Segment::Line(at(0.0, 0.0)),
                Segment::Line(at(length, -width / 2.0)),
            ]);
            let open = Stroke {
                join: Join::Miter,
                cap: Cap::Butt,
                ..solid
            };
            canvas.stroke(&path, &open);
        }
    }
}

/// A soft shadow cast by a shape.
#[derive(Debug, Clone, Copy)]
pub struct Shadow {
    pub color: Color,
    pub dx: f32,
    pub dy: f32,
    pub blur: f32,
    /// How much the silhouette is stretched, about the `algn` point.
    pub sx: f32,
    pub sy: f32,
    /// That point as a share of the shape's width and height.
    pub align: (f32, f32),
}

impl Shadow {
    /// The point of `bounds` the shadow is scaled about.
    pub fn anchor(&self, bounds: Rect) -> Point {
        Point {
            x: bounds.x + bounds.width * self.align.0,
            y: bounds.y + bounds.height * self.align.1,
        }
    }
}

fn scale_of(node: Node<'_>, name: &str) -> f32 {
    number(node, name)
        .map(|value| value / 100_000.0)
        .filter(|value| value.is_finite() && *value > 0.0 && *value < 20.0)
        .unwrap_or(1.0)
}

/// The `a:outerShdw` of an `a:effectLst`.
pub fn shadow(palette: &Palette, effects: Node<'_>, placeholder: Option<Color>) -> Option<Shadow> {
    let node = child(effects, "outerShdw")?;
    let color = palette.color(node, placeholder).unwrap_or(Color {
        alpha: 0.4,
        ..Color::BLACK
    });
    let distance = number(node, "dist").unwrap_or(0.0) / EMU;
    let angle = (number(node, "dir").unwrap_or(0.0) / 60_000.0).to_radians();
    Some(Shadow {
        color,
        dx: distance * angle.cos(),
        dy: distance * angle.sin(),
        blur: number(node, "blurRad").unwrap_or(0.0) / EMU,
        sx: scale_of(node, "sx"),
        sy: scale_of(node, "sy"),
        align: match node.attribute("algn") {
            Some("tl") => (0.0, 0.0),
            Some("t") => (0.5, 0.0),
            Some("tr") => (1.0, 0.0),
            Some("l") => (0.0, 0.5),
            Some("ctr") => (0.5, 0.5),
            Some("r") => (1.0, 0.5),
            Some("bl") => (0.0, 1.0),
            Some("br") => (1.0, 1.0),
            _ => (0.5, 1.0),
        },
    })
}

/// How far in `a:softEdge` fades a shape's edge, in points.
pub fn soft_edge(effects: Node<'_>) -> Option<f32> {
    let radius = number(child(effects, "softEdge")?, "rad")? / EMU;
    (radius.is_finite() && radius > 0.0).then_some(radius)
}

/// The `a:glow` of an `a:effectLst`: a halo, which is a shadow with no
/// offset, and how far out it reaches.
pub fn glow(palette: &Palette, effects: Node<'_>) -> Option<(Shadow, f32)> {
    let node = child(effects, "glow")?;
    let radius = number(node, "rad")? / EMU;
    if !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let color = palette.color(node, None)?;
    let halo = Shadow {
        color,
        dx: 0.0,
        dy: 0.0,
        blur: radius,
        sx: 1.0,
        sy: 1.0,
        align: (0.5, 0.5),
    };
    Some((halo, radius * 2.0))
}

/// The theme's fill or line for a style reference, with its color.
pub struct StyleRef {
    pub index: i64,
    pub color: Option<Color>,
}

impl StyleRef {
    pub fn of(palette: &Palette, node: Node<'_>) -> Option<Self> {
        Some(Self {
            index: node.attribute("idx")?.trim().parse().ok()?,
            color: palette.color(node, None),
        })
    }

    pub fn fill<'a>(&self, theme: &Theme<'a>) -> Option<Node<'a>> {
        theme.fill(self.index)
    }
}
