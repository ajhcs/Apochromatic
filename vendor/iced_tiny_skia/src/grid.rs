//! Apochromatic: places in physical pixels, on a grid fine enough not to be
//! seen.
//!
//! A scrolled frame comes out exactly as the one before, moved, only if every
//! place in it is the old one plus whole pixels, to the last bit. Sums of
//! logical pixels never are. On this grid they are, and both comparing frames
//! and drawing them use it.
use crate::core::{Point, Rectangle, Size, Transformation};

/// Steps of a pixel. tiny-skia counts in 256ths.
const STEPS: f32 = 64.0;
/// Nothing further out is told apart. Up to it an `f32` holds every step.
const FAR: f32 = 131_072.0;

/// Never away from zero, which would treat places left of the window unlike
/// those in it.
pub fn settle(value: f32) -> f32 {
    ((value * STEPS + 0.5).floor() / STEPS).clamp(-FAR, FAR)
}

/// The edge of a shape. One that is nearly on a whole pixel is meant to be: far
/// down a long document places are only known to about a tenth of one.
fn settle_edge(value: f32) -> f32 {
    let whole = (value + 0.5).floor();
    // Not a tenth itself, at which layouts put things.
    if (value - whole).abs() < 0.093 {
        whole.clamp(-FAR, FAR)
    } else {
        settle(value)
    }
}

pub fn settle_point(point: Point) -> Point {
    Point::new(settle(point.x), settle(point.y))
}

pub fn settle_rectangle(rectangle: Rectangle) -> Rectangle {
    settle_edges(rectangle, settle)
}

fn settle_edges(rectangle: Rectangle, to: fn(f32) -> f32) -> Rectangle {
    let axis = |start: f32, length: f32| {
        let end = start + length;
        // `Rectangle::INFINITE` ends at no number.
        let end = if end.is_nan() { FAR } else { to(end) };
        let start = if start.is_nan() { -FAR } else { to(start) };
        (start, (end - start).max(0.0))
    };
    let (x, width) = axis(rectangle.x, rectangle.width);
    let (y, height) = axis(rectangle.y, rectangle.height);
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

/// The pixels a clip lets through: those whose middle is in it, as for a mask
/// and on the GPU. On whole pixels it is the same for what lies inside it and
/// for what it cuts.
pub fn settle_clip(clip: Rectangle) -> Rectangle {
    let clip = settle_rectangle(clip);
    let whole = |edge: f32| (edge + 0.5).floor();
    let (x, y) = (whole(clip.x), whole(clip.y));
    Rectangle {
        x,
        y,
        width: whole(clip.x + clip.width) - x,
        height: whole(clip.y + clip.height) - y,
    }
}

/// The size to break a text into lines in. A little more than given, as a
/// text often has exactly the room it needs.
pub fn settle_room(size: Size) -> Size {
    let room = |length: f32| {
        if length.abs() < FAR {
            settle(length) + 1.0 / STEPS
        } else {
            length
        }
    };
    Size::new(room(size.width), room(size.height))
}

/// The pixels a rectangle touches, as far as they are inside `size`.
pub fn pixels(rectangle: Rectangle, size: Size<u32>) -> Option<Rectangle<u32>> {
    // Saturates, and so stays inside.
    let x = (rectangle.x.floor() as u32).min(size.width);
    let y = (rectangle.y.floor() as u32).min(size.height);
    let right = ((rectangle.x + rectangle.width).ceil() as u32).min(size.width);
    let bottom =
        ((rectangle.y + rectangle.height).ceil() as u32).min(size.height);
    (right > x && bottom > y).then(|| Rectangle {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

pub fn whole(rectangle: Rectangle<u32>) -> Rectangle {
    Rectangle {
        x: rectangle.x as f32,
        y: rectangle.y as f32,
        width: rectangle.width as f32,
        height: rectangle.height as f32,
    }
}

/// `quad` in physical pixels.
pub fn quad(
    quad: &crate::core::renderer::Quad,
    transformation: Transformation,
) -> crate::core::renderer::Quad {
    let scale = transformation.scale_factor();
    let mut quad = *quad;
    quad.bounds = settle_edges(quad.bounds * transformation, settle_edge);
    if quad.border.width > 0.0 {
        // Half of it is on the grid too.
        quad.border.width =
            (settle(quad.border.width * scale / 2.0) * 2.0).max(2.0 / STEPS);
    }
    quad.border.radius = quad.border.radius * scale;
    quad.shadow.offset.x = settle(quad.shadow.offset.x * scale);
    quad.shadow.offset.y = settle(quad.shadow.offset.y * scale);
    quad.shadow.blur_radius *= scale;
    quad
}
