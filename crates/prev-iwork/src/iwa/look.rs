//! Colors, fills, strokes, shadows and paths (the `TSP` and `TSD`
//! messages).

use super::Reader;
use crate::model::{
    Cap, Color, End, Fill, Gradient, Join, PictureFill, Placing, Point, Segment, Shadow, Stroke,
};
use crate::shapes;
use crate::wire::Msg;

const MAX_SEGMENTS: usize = 200_000;

pub fn point(msg: Msg<'_>) -> Point {
    Point {
        x: msg.float(1).unwrap_or(0.0),
        y: msg.float(2).unwrap_or(0.0),
    }
}

pub fn color(msg: Msg<'_>) -> Color {
    let share = |number| msg.float(number).unwrap_or(0.0).clamp(0.0, 1.0);
    let mut color = match msg.int(1) {
        Some(2) => {
            let key = 1.0 - share(10);
            Color {
                red: (1.0 - share(7)) * key,
                green: (1.0 - share(8)) * key,
                blue: (1.0 - share(9)) * key,
                alpha: 1.0,
            }
        }
        Some(3) => Color::grey(share(11)),
        _ => Color {
            red: share(3),
            green: share(4),
            blue: share(5),
            alpha: 1.0,
        },
    };
    color.alpha = msg.float(6).unwrap_or(1.0).clamp(0.0, 1.0);
    color
}

/// A stated color; an empty message states that there is none.
pub fn some_color(msg: Msg<'_>) -> Option<Color> {
    (!msg.is_empty()).then(|| color(msg)).filter(|c| c.alpha > 0.0)
}

/// `TSP.Path`.
pub fn path(msg: Msg<'_>) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut at = Point::default();
    for element in msg.all(1).take(MAX_SEGMENTS) {
        let mut points = element.all(2).map(point);
        let mut next = || points.next();
        match element.int(1) {
            Some(1) => {
                at = next().unwrap_or(at);
                out.push(Segment::Move(at));
            }
            Some(2) => {
                at = next().unwrap_or(at);
                out.push(Segment::Line(at));
            }
            Some(3) => {
                if let (Some(control), Some(end)) = (next(), next()) {
                    let toward = |from: Point| Point {
                        x: from.x + (control.x - from.x) * 2.0 / 3.0,
                        y: from.y + (control.y - from.y) * 2.0 / 3.0,
                    };
                    out.push(Segment::Curve(toward(at), toward(end), end));
                    at = end;
                }
            }
            Some(4) => {
                if let (Some(a), Some(b), Some(end)) = (next(), next(), next()) {
                    out.push(Segment::Curve(a, b, end));
                    at = end;
                }
            }
            _ => out.push(Segment::Close),
        }
    }
    out
}

/// A path source as a path `width` by `height`.
pub fn path_source(msg: Msg<'_>, width: f32, height: f32) -> Vec<Segment> {
    let mut made = if let Some(source) = msg.get(5) {
        shapes::fit(path(source.msg(3)), width, height)
    } else if let Some(source) = msg.get(8) {
        editable(source, width, height)
    } else if let Some(source) = msg.get(3) {
        let size = point(source.msg(3));
        let at = point(source.msg(2));
        let kind = match source.int(1) {
            Some(0) => shapes::Point::LeftArrow,
            Some(1) => shapes::Point::RightArrow,
            Some(10) => shapes::Point::DoubleArrow,
            Some(100) => shapes::Point::Star,
            _ => shapes::Point::Plus,
        };
        shapes::by_point(kind, at, (size.x, size.y), width, height)
    } else if let Some(source) = msg.get(4) {
        let value = source.float(2).unwrap_or(0.0);
        let size = point(source.msg(3));
        let scale = if size.x > 0.0 { width / size.x } else { 1.0 };
        match source.int(1) {
            Some(1) => shapes::polygon(value, width, height),
            Some(2) => shapes::chevron(value * scale, width, height),
            _ => shapes::rounded(value * scale, width, height),
        }
    } else if let Some(source) = msg.get(6) {
        let size = point(source.msg(1));
        shapes::callout(
            (size.x, size.y),
            point(source.msg(2)),
            source.float(3).unwrap_or(0.0),
            source.float(4).unwrap_or(0.0),
            width,
            height,
        )
    } else if let Some(source) = msg.get(7) {
        connection(source, width, height)
    } else {
        shapes::rectangle(width, height)
    };
    let (across, down) = (msg.flag(1) == Some(true), msg.flag(2) == Some(true));
    if across || down {
        shapes::map(&mut made, |p| Point {
            x: if across { width - p.x } else { p.x },
            y: if down { height - p.y } else { p.y },
        });
    }
    made
}

/// Nodes with their handles.
fn editable(source: Msg<'_>, width: f32, height: f32) -> Vec<Segment> {
    let mut out = Vec::new();
    for part in source.all(1) {
        let nodes: Vec<[Point; 3]> = part
            .all(1)
            .take(MAX_SEGMENTS.saturating_sub(out.len()))
            .map(|node| [1, 2, 3].map(|number| point(node.msg(number))))
            .collect();
        let Some(first) = nodes.first() else {
            continue;
        };
        out.push(Segment::Move(first[1]));
        for pair in nodes.windows(2) {
            out.push(Segment::Curve(pair[0][2], pair[1][0], pair[1][1]));
        }
        if part.flag(2) == Some(true) {
            let last = nodes[nodes.len() - 1];
            if nodes.len() > 1 {
                out.push(Segment::Curve(last[2], first[0], first[1]));
            }
            out.push(Segment::Close);
        }
    }
    let size = point(source.msg(2));
    shapes::scale(out, (size.x, size.y), width, height)
}

/// A line between two objects: straight, bent at right angles, or through a
/// middle point as a curve.
fn connection(source: Msg<'_>, width: f32, height: f32) -> Vec<Segment> {
    let own = source.at(&[1]);
    let size = point(own.msg(2));
    let points: Vec<Point> = path(own.msg(3))
        .iter()
        .filter_map(|segment| match *segment {
            Segment::Move(p) | Segment::Line(p) | Segment::Curve(_, _, p) => Some(p),
            Segment::Close => None,
        })
        .collect();
    let mut out = Vec::new();
    let straight = source.int(2) == Some(1);
    match points[..] {
        [from, middle, to] if !straight => {
            // The curve goes through the middle point.
            let control = Point {
                x: 2.0 * middle.x - (from.x + to.x) / 2.0,
                y: 2.0 * middle.y - (from.y + to.y) / 2.0,
            };
            let toward = |end: Point| Point {
                x: end.x + (control.x - end.x) * 2.0 / 3.0,
                y: end.y + (control.y - end.y) * 2.0 / 3.0,
            };
            out.push(Segment::Move(from));
            out.push(Segment::Curve(toward(from), toward(to), to));
        }
        _ => {
            for (index, point) in points.into_iter().enumerate() {
                out.push(if index == 0 {
                    Segment::Move(point)
                } else {
                    Segment::Line(point)
                });
            }
        }
    }
    shapes::scale(out, (size.x, size.y), width, height)
}

fn gradient(msg: Msg<'_>) -> Fill {
    let opacity = msg.float(3).unwrap_or(1.0).clamp(0.0, 1.0);
    let mut stops: Vec<(f32, Color)> = msg
        .all(2)
        .take(256)
        .map(|stop| {
            let mut color = color(stop.msg(1));
            color.alpha *= opacity;
            (stop.float(2).unwrap_or(0.0).clamp(0.0, 1.0), color)
        })
        .collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    match stops[..] {
        [] => Fill::None,
        [(_, only)] => Fill::Solid(only),
        _ => Fill::Gradient(Gradient {
            stops,
            radial: msg.int(1) == Some(1),
            angle: msg
                .msg(5)
                .float(2)
                .unwrap_or(-std::f32::consts::FRAC_PI_2),
            ends: msg.get(6).map(|ends| {
                let size = point(ends.msg(3));
                (point(ends.msg(1)), point(ends.msg(2)), size.x, size.y)
            }),
        }),
    }
}

pub fn stroke(msg: Msg<'_>) -> Option<Stroke> {
    let width = msg.float(2).unwrap_or(1.0);
    let pattern = msg.msg(6);
    if msg.is_empty() || width <= 0.0 || pattern.int(1) == Some(2) {
        return None;
    }
    let dash = if pattern.int(1) == Some(0) {
        let count = pattern.int(3).unwrap_or(0).min(16) as usize;
        pattern
            .floats(4)
            .into_iter()
            .take(count)
            .map(|part| (part * width).clamp(0.0, 10_000.0))
            .collect()
    } else {
        Vec::new()
    };
    let color = color(msg.msg(1));
    (color.alpha > 0.0).then_some(Stroke {
        color,
        width: width.min(1000.0),
        cap: match msg.int(3) {
            Some(1) => Cap::Round,
            Some(2) => Cap::Square,
            _ => Cap::Butt,
        },
        join: match msg.int(4) {
            Some(1) => Join::Round,
            Some(2) => Join::Bevel,
            _ => Join::Miter,
        },
        dash,
    })
}

pub fn shadow(msg: Msg<'_>) -> Option<Shadow> {
    if msg.is_empty() || msg.flag(6) == Some(false) {
        return None;
    }
    let mut color = msg.get(1).map_or(Color::BLACK, color);
    color.alpha *= msg.float(5).unwrap_or(1.0).clamp(0.0, 1.0);
    let angle = msg.float(2).unwrap_or(315.0).to_radians();
    let offset = msg.float(3).unwrap_or(5.0);
    (color.alpha > 0.0).then(|| Shadow {
        color,
        dx: offset * angle.cos(),
        dy: -offset * angle.sin(),
        blur: msg.float(4).unwrap_or(1.0).clamp(0.0, 500.0),
    })
}

/// The end of a line, by the name Apple gives it.
pub fn line_end(msg: Msg<'_>) -> Option<End> {
    end_named(msg.text(5)?)
}

pub fn end_named(name: &str) -> Option<End> {
    let name = name.to_ascii_lowercase();
    if name.is_empty() || name.contains("none") {
        None
    } else if name.contains("circle") {
        Some(End::Circle)
    } else if name.contains("diamond") || name.contains("square") {
        Some(End::Diamond)
    } else if name.contains("filled") || name.contains("triangle") {
        Some(End::Triangle)
    } else {
        Some(End::Arrow)
    }
}

impl Reader {
    pub fn fill(&self, msg: Msg<'_>) -> Fill {
        if let Some(solid) = msg.get(1) {
            let color = color(solid);
            if color.alpha > 0.0 {
                Fill::Solid(color)
            } else {
                Fill::None
            }
        } else if let Some(ramp) = msg.get(2) {
            gradient(ramp)
        } else if let Some(picture) = msg.get(3) {
            let name = picture
                .id(6)
                .or_else(|| picture.id(1))
                .and_then(|id| self.objects.data_name(id));
            let Some(name) = name else {
                return picture.get(3).map_or(Fill::None, |c| Fill::Solid(color(c)));
            };
            Fill::Picture(PictureFill {
                name,
                placing: match picture.int(2) {
                    Some(1) => Placing::Natural,
                    Some(2) => Placing::Stretch,
                    Some(4) => Placing::Cover,
                    Some(5) => Placing::Fit,
                    _ => Placing::Tile,
                },
                size: picture
                    .get(4)
                    .map(|size| (point(size).x, point(size).y))
                    .filter(|(w, h)| *w > 0.0 && *h > 0.0),
                tint: picture.get(3).and_then(some_color),
            })
        } else {
            Fill::None
        }
    }
}
