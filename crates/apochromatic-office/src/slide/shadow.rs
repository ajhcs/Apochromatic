//! Soft shadows as one small blurred image: the silhouette is rasterized at
//! a few pixels per blur radius, blurred with three box passes (close to a
//! Gaussian) and placed as a colored picture whose alpha is the blur. The
//! viewer's scaling does the rest, so the cost does not depend on the blur.

use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};
use tiny_skia as sk;

use super::paint::Shadow;
use crate::pdf::{Canvas, Pdf, Picture};
use crate::types::{Affine, Cap, Color, Join, Paint, Path, Point, Rect, Segment, Stroke};

/// Pixels in the image across the blur's standard deviation, when the size
/// cap allows it.
const SIGMA_PIXELS: f32 = 5.0;
/// The longest side of the image, and its most pixels.
const MAX_SIDE: f32 = 768.0;
const MAX_PIXELS: f32 = 400_000.0;
/// Below this deviation in points the edge is sharp enough to be vector.
const SHARP: f32 = 0.25;

/// The images made so far on a slide, by what they are of, so that equal
/// shadows share one.
pub type Made = HashMap<String, Picture>;

/// Draws `shadow` of `paths`, which the canvas takes in the shape's own
/// frame. With `outline` set the silhouette is the paths stroked that wide,
/// for a shape that has a line and no fill.
pub fn draw(
    canvas: &mut Canvas,
    pdf: &mut Pdf,
    made: &mut Made,
    paths: &[&Path],
    outline: Option<f32>,
    shadow: &Shadow,
) {
    if shadow.color.alpha <= 0.004 || paths.is_empty() {
        return;
    }
    let mapped: Vec<Path> = {
        let Some(anchor) = bounds(paths.iter().copied()).map(|found| shadow.anchor(found)) else {
            return;
        };
        let scale = Affine::translate(-anchor.x, -anchor.y)
            .then(Affine::scale(shadow.sx, shadow.sy))
            .then(Affine::translate(anchor.x, anchor.y));
        paths.iter().map(|path| mapped_by(path, scale)).collect()
    };
    let sigma = shadow.blur / 2.0;
    canvas.save();
    canvas.transform(Affine::translate(shadow.dx, shadow.dy));
    if sigma.is_nan()
        || sigma < SHARP
        || !place_image(canvas, pdf, made, &mapped, outline, shadow, sigma)
    {
        vector(canvas, &mapped, outline, shadow.color);
    }
    canvas.restore();
}

fn vector(canvas: &mut Canvas, paths: &[Path], outline: Option<f32>, color: Color) {
    for path in paths {
        match outline {
            None => canvas.fill(path, &Paint::Solid(color), false),
            Some(width) => canvas.stroke(
                path,
                &Stroke {
                    width,
                    paint: Paint::Solid(color),
                    cap: Cap::Butt,
                    join: Join::Miter,
                    dash: Vec::new(),
                },
            ),
        }
    }
}

/// Puts the blurred image under the shape; false when it cannot be made.
fn place_image(
    canvas: &mut Canvas,
    pdf: &mut Pdf,
    made: &mut Made,
    paths: &[Path],
    outline: Option<f32>,
    shadow: &Shadow,
    sigma: f32,
) -> bool {
    let edge = outline.map_or(Edge::Filled, Edge::Line);
    match image(pdf, made, paths, edge, shadow.color, sigma) {
        Some((picture, area)) => {
            canvas.picture(picture, area, 1.0);
            true
        }
        None => false,
    }
}

/// Lets everything drawn until the canvas is restored fade out toward the
/// edges of `paths` over `radius`.
pub fn soften(canvas: &mut Canvas, pdf: &mut Pdf, made: &mut Made, paths: &[&Path], radius: f32) {
    if let Some((picture, area)) = soft(pdf, made, paths, Color::WHITE, radius) {
        canvas.mask(picture, area);
    }
}

/// Fills `paths` with one color that fades out toward their edges over
/// `radius`, which takes no mask.
pub fn fill_softly(
    canvas: &mut Canvas,
    pdf: &mut Pdf,
    made: &mut Made,
    paths: &[&Path],
    color: Color,
    radius: f32,
) {
    if let Some((picture, area)) = soft(pdf, made, paths, color, radius) {
        canvas.picture(picture, area, 1.0);
    }
}

fn soft(
    pdf: &mut Pdf,
    made: &mut Made,
    paths: &[&Path],
    color: Color,
    radius: f32,
) -> Option<(Picture, Rect)> {
    let paths: Vec<Path> = paths.iter().map(|path| (*path).clone()).collect();
    // Half gone about `radius` inside the edge, as PowerPoint shows it; the
    // middle of a small shape stays.
    let found = bounds(paths.iter())?;
    let radius = radius.min(found.width.min(found.height) / 5.0);
    image(pdf, made, &paths, Edge::Within, color, radius)
}

/// What the blurred picture shows of the paths.
#[derive(Clone, Copy)]
enum Edge {
    /// Their inside, the blur reaching out as far as in.
    Filled,
    /// The paths stroked this wide.
    Line(f32),
    /// Their inside, the blur only reaching in.
    Within,
}

/// The blurred picture of `paths`, and where it goes.
fn image(
    pdf: &mut Pdf,
    made: &mut Made,
    paths: &[Path],
    edge: Edge,
    color: Color,
    sigma: f32,
) -> Option<(Picture, Rect)> {
    let outline = match edge {
        Edge::Line(width) => Some(width),
        Edge::Filled | Edge::Within => None,
    };
    let within = matches!(edge, Edge::Within);
    let margin = outline.map_or(0.0, |width| width.max(0.0) * 0.75) + 3.0 * sigma;
    let found = bounds(paths.iter())?;
    let area = Rect {
        x: found.x - margin,
        y: found.y - margin,
        width: found.width + 2.0 * margin,
        height: found.height + 2.0 * margin,
    };
    if !(area.width > 0.0 && area.height > 0.0 && area.width.is_finite() && area.height.is_finite())
    {
        return None;
    }
    let fit = (MAX_SIDE / area.width)
        .min(MAX_SIDE / area.height)
        .min((MAX_PIXELS / (area.width * area.height)).sqrt());
    let scale = (SIGMA_PIXELS / sigma).min(fit);
    let width = (area.width * scale).ceil().max(1.0) as u32;
    let height = (area.height * scale).ceil().max(1.0) as u32;

    let mut key = DefaultHasher::new();
    for path in paths {
        for point in points(path) {
            ((point.x * 16.0).round() as i64).hash(&mut key);
            ((point.y * 16.0).round() as i64).hash(&mut key);
        }
        0u8.hash(&mut key);
    }
    for value in [
        sigma,
        scale,
        outline.unwrap_or(if within { -2.0 } else { -1.0 }),
        color.red,
        color.green,
        color.blue,
        color.alpha,
    ] {
        ((value * 256.0).round() as i64).hash(&mut key);
    }
    let name = format!("shadow:{:016x}", key.finish());
    let picture = match made.get(&name) {
        Some(known) => *known,
        None => {
            let picture = silhouette(paths, outline, area, scale, width, height)
                .map(|coverage| blur(coverage, width as usize, height as usize, sigma * scale))
                .map(|blurred| if within { inner(blurred) } else { blurred })
                .and_then(|blurred| encode(&blurred, width, height, color))
                .and_then(|png| pdf.picture(&name, &png))?;
            made.insert(name, picture);
            picture
        }
    };
    Some((picture, area))
}

/// How much of each pixel the shape covers, 0 to 1.
fn silhouette(
    paths: &[Path],
    outline: Option<f32>,
    area: Rect,
    scale: f32,
    width: u32,
    height: u32,
) -> Option<Vec<f32>> {
    let mut pixmap = sk::Pixmap::new(width, height)?;
    let to_pixels = |point: Point| ((point.x - area.x) * scale, (point.y - area.y) * scale);
    let mut paint = sk::Paint::default();
    paint.set_color_rgba8(0, 0, 0, 255);
    paint.anti_alias = true;
    for path in paths {
        let mut builder = sk::PathBuilder::new();
        for segment in &path.0 {
            match *segment {
                Segment::Move(at) => {
                    let (x, y) = to_pixels(at);
                    builder.move_to(x, y);
                }
                Segment::Line(at) => {
                    let (x, y) = to_pixels(at);
                    builder.line_to(x, y);
                }
                Segment::Curve(a, b, end) => {
                    let (a, b, end) = (to_pixels(a), to_pixels(b), to_pixels(end));
                    builder.cubic_to(a.0, a.1, b.0, b.1, end.0, end.1);
                }
                Segment::Close => builder.close(),
            }
        }
        let Some(shape) = builder.finish() else {
            continue;
        };
        match outline {
            None => pixmap.fill_path(
                &shape,
                &paint,
                sk::FillRule::Winding,
                sk::Transform::identity(),
                None,
            ),
            Some(line) => {
                let stroke = sk::Stroke {
                    width: (line * scale).max(1.0),
                    ..sk::Stroke::default()
                };
                pixmap.stroke_path(&shape, &paint, &stroke, sk::Transform::identity(), None);
            }
        }
    }
    Some(
        pixmap
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| f32::from(pixel[3]) / 255.0)
            .collect(),
    )
}

/// Keeps the inner half of a blurred edge: nothing at the edge itself, where
/// the blur is half way, and all of it where the blur ends.
fn inner(mut values: Vec<f32>) -> Vec<f32> {
    for value in &mut values {
        *value = (*value * 2.0 - 1.0).max(0.0);
    }
    values
}

/// Three box passes each way, which come close to a Gaussian of `sigma`
/// pixels. Past the edges there is nothing.
fn blur(mut values: Vec<f32>, width: usize, height: usize, sigma: f32) -> Vec<f32> {
    if sigma.is_nan() || sigma < 0.4 || width == 0 || height == 0 {
        return values;
    }
    let ideal = (4.0 * sigma * sigma + 1.0).sqrt();
    let radius = (((ideal - 1.0) / 2.0).round().max(0.0) as usize).min(width.max(height));
    let mut scratch = vec![0.0f32; values.len()];
    for _ in 0..3 {
        for row in 0..height {
            let line = &mut values[row * width..(row + 1) * width];
            box_pass(line, &mut scratch[..width], radius);
        }
        let mut column = vec![0.0f32; height];
        let mut out = vec![0.0f32; height];
        for x in 0..width {
            for y in 0..height {
                column[y] = values[y * width + x];
            }
            box_pass(&mut column, &mut out, radius);
            for y in 0..height {
                values[y * width + x] = column[y];
            }
        }
    }
    values
}

/// One running-sum box blur of half width `radius`, in place.
fn box_pass(line: &mut [f32], scratch: &mut [f32], radius: usize) {
    let length = line.len();
    let size = (2 * radius + 1) as f32;
    let mut sum: f32 = line[..(radius + 1).min(length)].iter().sum();
    for at in 0..length {
        scratch[at] = sum / size;
        if at + radius + 1 < length {
            sum += line[at + radius + 1];
        }
        if at >= radius {
            sum -= line[at - radius];
        }
    }
    line.copy_from_slice(&scratch[..length]);
}

fn encode(alpha: &[f32], width: u32, height: u32, color: Color) -> Option<Vec<u8>> {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (red, green, blue) = (byte(color.red), byte(color.green), byte(color.blue));
    let mut rgba = Vec::with_capacity(alpha.len() * 4);
    for value in alpha {
        rgba.extend_from_slice(&[red, green, blue, byte(value * color.alpha)]);
    }
    let mut out = Vec::new();
    PngEncoder::new(&mut out)
        .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
        .ok()?;
    Some(out)
}

fn points(path: &Path) -> impl Iterator<Item = Point> + '_ {
    path.0.iter().flat_map(|segment| match *segment {
        Segment::Move(a) | Segment::Line(a) => vec![a],
        Segment::Curve(a, b, c) => vec![a, b, c],
        Segment::Close => Vec::new(),
    })
}

fn bounds<'p>(paths: impl Iterator<Item = &'p Path>) -> Option<Rect> {
    let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for point in paths.flat_map(points) {
        if !(point.x.is_finite() && point.y.is_finite()) {
            continue;
        }
        left = left.min(point.x);
        right = right.max(point.x);
        top = top.min(point.y);
        bottom = bottom.max(point.y);
    }
    (left <= right && top <= bottom).then_some(Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

fn mapped_by(path: &Path, transform: Affine) -> Path {
    Path(
        path.0
            .iter()
            .map(|segment| match *segment {
                Segment::Move(a) => Segment::Move(transform.apply(a)),
                Segment::Line(a) => Segment::Line(transform.apply(a)),
                Segment::Curve(a, b, c) => {
                    Segment::Curve(transform.apply(a), transform.apply(b), transform.apply(c))
                }
                Segment::Close => Segment::Close,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurring_spreads_without_gaining_or_losing_much() {
        let (width, height) = (41, 41);
        let mut values = vec![0.0; width * height];
        values[20 * width + 20] = 1.0;
        let blurred = blur(values, width, height, 3.0);
        let total: f32 = blurred.iter().sum();
        assert!((total - 1.0).abs() < 1e-3);
        let middle = blurred[20 * width + 20];
        assert!(middle < 0.1 && middle > blurred[20 * width + 26]);
        // Symmetric about the middle.
        assert!((blurred[20 * width + 23] - blurred[20 * width + 17]).abs() < 1e-6);
    }

    #[test]
    fn a_big_shape_is_solid_inside_and_fades_at_its_edge() {
        let square = Path::rect(Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        });
        let area = Rect {
            x: -20.0,
            y: -20.0,
            width: 140.0,
            height: 140.0,
        };
        let scale = 1.0;
        let coverage = silhouette(&[square], None, area, scale, 140, 140).unwrap();
        let blurred = blur(coverage, 140, 140, 5.0);
        let at = |x: usize, y: usize| blurred[y * 140 + x];
        assert!(at(70, 70) > 0.999);
        assert!((at(20, 70) - 0.5).abs() < 0.05);
        assert!(at(2, 70) < 0.02 && at(0, 0) < 0.001);
    }

    #[test]
    fn soft_edges_only_reach_inward() {
        let faded = inner(vec![0.0, 0.5, 0.75, 1.0]);
        assert_eq!(faded, vec![0.0, 0.0, 0.5, 1.0]);
    }

    #[test]
    fn the_image_is_one_png_with_the_color_and_a_soft_alpha() {
        let png = encode(
            &[0.0, 0.5, 1.0, 1.0],
            2,
            2,
            Color {
                alpha: 0.5,
                ..Color::BLACK
            },
        )
        .unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.get_pixel(1, 0)[3], 64);
        assert_eq!(decoded.get_pixel(0, 1)[3], 128);
    }
}
