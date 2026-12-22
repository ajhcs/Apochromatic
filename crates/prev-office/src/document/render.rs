//! Marks on a page written into a one page PDF.

use super::marks::{Item, Mark};
use super::model::Link;
use super::shared::Shared;
use crate::geometry::preset_outline;
use crate::pdf::{Canvas, Pdf};
use crate::types::{Affine, Cap, Color, Join, Paint, Path, Point, Rect, Segment, Stroke};

/// A link found on a page, to follow.
#[derive(Debug, Clone)]
pub struct Found {
    pub area: Rect,
    pub target: Link,
}

fn finite(rect: &Rect) -> bool {
    [rect.x, rect.y, rect.width, rect.height]
        .iter()
        .all(|v| v.is_finite())
}

fn solid(color: Color, width: f32, dash: &[f32]) -> Stroke {
    Stroke {
        width,
        paint: Paint::Solid(color),
        cap: Cap::Butt,
        join: Join::Miter,
        dash: dash.to_vec(),
    }
}

/// Draws `back` then `front`, and gives back the links found on the way.
pub fn draw(
    shared: &Shared,
    pdf: &mut Pdf,
    canvas: &mut Canvas,
    back: &[Item],
    front: &[Item],
) -> Vec<Found> {
    let mut links = Vec::new();
    for item in back.iter().chain(front) {
        draw_mark(shared, pdf, canvas, &item.mark, &mut links);
    }
    links
}

fn draw_mark(
    shared: &Shared,
    pdf: &mut Pdf,
    canvas: &mut Canvas,
    mark: &Mark,
    links: &mut Vec<Found>,
) {
    match mark {
        Mark::Glyphs {
            face,
            size,
            x,
            y,
            glyphs,
            text,
            color,
        } => {
            if x.is_finite() && y.is_finite() && size.is_finite() {
                canvas.glyphs(face, *size, *x, *y, glyphs, text, *color);
            }
        }
        Mark::Rect { rect, color } => {
            if finite(rect) && rect.width > 0.0 && rect.height > 0.0 {
                canvas.fill(&Path::rect(*rect), &Paint::Solid(*color), false);
            }
        }
        Mark::Line {
            from,
            to,
            width,
            color,
            dash,
        } => {
            let width = width.clamp(0.1, 50.0);
            let pattern: Vec<f32> = match dash {
                1 => vec![width * 4.0, width * 2.0],
                2 => vec![width, width * 2.0],
                _ => Vec::new(),
            };
            let mut path = Path::default();
            path.0.push(Segment::Move(Point {
                x: from.0,
                y: from.1,
            }));
            path.0.push(Segment::Line(Point { x: to.0, y: to.1 }));
            if [from.0, from.1, to.0, to.1].iter().all(|v| v.is_finite()) {
                canvas.stroke(&path, &solid(*color, width, &pattern));
            }
        }
        Mark::Image {
            part,
            rect,
            crop,
            rot,
            flip,
        } => draw_image(shared, pdf, canvas, part, *rect, *crop, *rot, *flip),
        Mark::Shape {
            preset,
            rect,
            fill,
            line,
            rot,
        } => draw_shape(canvas, preset, *rect, *fill, *line, *rot),
        Mark::Turned { items, angle, at } => {
            let turn = Affine::rotate(*angle).then(Affine::translate(at.0, at.1));
            canvas.save();
            canvas.transform(turn);
            let first = links.len();
            for item in items {
                draw_mark(shared, pdf, canvas, &item.mark, links);
            }
            canvas.restore();
            for link in &mut links[first..] {
                link.area = turned(link.area, turn);
            }
        }
        Mark::Link { rect, target } => {
            if finite(rect) {
                links.push(Found {
                    area: *rect,
                    target: target.clone(),
                });
            }
        }
    }
}

/// The box around `rect` after `turn`.
fn turned(rect: Rect, turn: Affine) -> Rect {
    let corners = [
        (rect.x, rect.y),
        (rect.x + rect.width, rect.y),
        (rect.x, rect.y + rect.height),
        (rect.x + rect.width, rect.y + rect.height),
    ]
    .map(|(x, y)| turn.apply(Point { x, y }));
    let low = |pick: fn(&Point) -> f32| corners.iter().map(pick).fold(f32::MAX, f32::min);
    let high = |pick: fn(&Point) -> f32| corners.iter().map(pick).fold(f32::MIN, f32::max);
    let (x, y) = (low(|p| p.x), low(|p| p.y));
    Rect {
        x,
        y,
        width: high(|p| p.x) - x,
        height: high(|p| p.y) - y,
    }
}

/// Turns about the middle of `rect`, then flips.
fn about(rect: Rect, rot: f32, flip: [bool; 2]) -> Affine {
    let (cx, cy) = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
    let sx = if flip[0] { -1.0 } else { 1.0 };
    let sy = if flip[1] { -1.0 } else { 1.0 };
    Affine::translate(-cx, -cy)
        .then(Affine::scale(sx, sy))
        .then(Affine::rotate(if rot.is_finite() { rot } else { 0.0 }))
        .then(Affine::translate(cx, cy))
}

#[allow(clippy::too_many_arguments)]
fn draw_image(
    shared: &Shared,
    pdf: &mut Pdf,
    canvas: &mut Canvas,
    part: &str,
    rect: Rect,
    crop: [f32; 4],
    rot: f32,
    flip: [bool; 2],
) {
    if !finite(&rect) || rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let Some(bytes) = shared.package.bytes(part) else {
        return;
    };
    let Some(picture) = pdf.picture(part, &bytes) else {
        return;
    };
    // The visible part is `rect`; the whole picture is larger by the crop.
    let [l, t, r, b] = crop.map(|v| {
        if v.is_finite() {
            v.clamp(-1.0, 0.95)
        } else {
            0.0
        }
    });
    let kept_w = (1.0 - l - r).max(0.05);
    let kept_h = (1.0 - t - b).max(0.05);
    let whole = Rect {
        x: rect.x - l / kept_w * rect.width,
        y: rect.y - t / kept_h * rect.height,
        width: rect.width / kept_w,
        height: rect.height / kept_h,
    };
    canvas.save();
    canvas.transform(about(rect, rot, flip));
    if crop != [0.0; 4] {
        canvas.clip(&Path::rect(rect));
    }
    canvas.picture(picture, whole, 1.0);
    canvas.restore();
}

fn draw_shape(
    canvas: &mut Canvas,
    preset: &str,
    rect: Rect,
    fill: Option<Color>,
    line: Option<(f32, Color)>,
    rot: f32,
) {
    if !finite(&rect) || rect.width < 0.0 || rect.height < 0.0 {
        return;
    }
    let outline = preset_outline(preset, &[], rect.width, rect.height);
    canvas.save();
    canvas.transform(about(rect, rot, [false; 2]));
    canvas.transform(Affine::translate(rect.x, rect.y));
    for part in &outline.parts {
        if let (Some(color), Some(_)) = (fill, part.fill) {
            canvas.fill(&part.path, &Paint::Solid(color), false);
        }
        if let (Some((width, color)), true) = (line, part.stroked) {
            canvas.stroke(&part.path, &solid(color, width.clamp(0.1, 50.0), &[]));
        }
    }
    canvas.restore();
}
