//! SVG pictures drawn as vectors. Text is left out: reading fonts to lay it
//! out would cost far more than the picture, and PowerPoint icons are paths.
//! Masks, filters, patterns and spread modes other than pad are not drawn; see
//! `Walker::group` and `Walker::fill`.

use usvg::tiny_skia_path::{self, PathSegment};

use crate::pdf::{Canvas, Pdf};
use crate::types::{
    Affine, Cap, Color, Gradient, GradientKind, Join, Paint, Path, Point, Rect, Segment, Stroke,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_DEPTH: u32 = 24;
const MAX_NESTING: usize = 64;
const MAX_NODES: usize = 100_000;
const MAX_POINTS: usize = 2_000_000;
const MAX_SIZE: f32 = 20_000.0;
/// SVG lengths are pixels at 96 to the inch; the page is in points.
const POINTS_PER_PIXEL: f32 = 0.75;

/// Whether `bytes` start like an SVG document.
pub(crate) fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(2048)];
    head.windows(4).any(|window| window == b"<svg") && head.contains(&b'<')
}

/// How deep the elements nest, counted from the tags alone. The parser
/// recurses, so a file nested thousands deep must not reach it.
fn nesting(bytes: &[u8]) -> usize {
    let (mut depth, mut deepest, mut at) = (0usize, 0usize, 0usize);
    while let Some(offset) = bytes[at..].iter().position(|&byte| byte == b'<') {
        at += offset + 1;
        match bytes.get(at) {
            Some(b'/') => depth = depth.saturating_sub(1),
            Some(b'?' | b'!') | None => {}
            Some(_) => {
                let end = bytes[at..].iter().position(|&byte| byte == b'>');
                let empty = end.is_some_and(|end| end > 0 && bytes[at + end - 1] == b'/');
                if !empty {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
            }
        }
    }
    deepest
}

/// The picture as a drawing, `None` when it cannot be read.
pub(crate) fn draw(pdf: &mut Pdf, key: &str, bytes: &[u8]) -> Option<Canvas> {
    if bytes.len() > MAX_BYTES || nesting(bytes) > MAX_NESTING {
        return None;
    }
    // The default options hold no fonts, which is what keeps this fast.
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let (width, height) = (size.width(), size.height());
    if !(width.is_finite() && height.is_finite()) || width > MAX_SIZE || height > MAX_SIZE {
        return None;
    }
    let mut canvas = Canvas::form(
        (width * POINTS_PER_PIXEL).max(0.5),
        (height * POINTS_PER_PIXEL).max(0.5),
    );
    canvas.transform(Affine::scale(POINTS_PER_PIXEL, POINTS_PER_PIXEL));
    let mut walker = Walker {
        pdf,
        key,
        images: 0,
        nodes: 0,
        points: 0,
    };
    walker.group(&mut canvas, tree.root(), 1.0, 0);
    canvas.painted().then_some(canvas)
}

struct Walker<'a> {
    pdf: &'a mut Pdf,
    key: &'a str,
    images: usize,
    nodes: usize,
    points: usize,
}

fn affine(transform: tiny_skia_path::Transform) -> Affine {
    Affine([
        transform.sx,
        transform.ky,
        transform.kx,
        transform.sy,
        transform.tx,
        transform.ty,
    ])
}

fn is_identity(transform: tiny_skia_path::Transform) -> bool {
    transform == tiny_skia_path::Transform::identity()
}

fn point(p: tiny_skia_path::Point) -> Point {
    Point { x: p.x, y: p.y }
}

fn color(paint: usvg::Color, opacity: f32) -> Color {
    let channel = |value: u8| f32::from(value) / 255.0;
    Color {
        red: channel(paint.red),
        green: channel(paint.green),
        blue: channel(paint.blue),
        alpha: opacity,
    }
}

fn gradient(base: &usvg::BaseGradient, kind: GradientKind, opacity: f32) -> Gradient {
    // Spread modes other than pad are drawn as pad.
    let stops = base
        .stops()
        .iter()
        .map(|stop| {
            let alpha = stop.opacity().get() * opacity;
            (stop.offset().get(), color(stop.color(), alpha))
        })
        .collect();
    Gradient { stops, kind }
}

impl Walker<'_> {
    /// Masks and filters are skipped: the content is drawn as if they were
    /// not there. A group's opacity is passed to what is inside it, which
    /// matches unless its children overlap.
    fn group(&mut self, canvas: &mut Canvas, group: &usvg::Group, opacity: f32, depth: u32) {
        if depth > MAX_DEPTH || self.nodes > MAX_NODES || self.points > MAX_POINTS {
            return;
        }
        let opacity = opacity * group.opacity().get();
        if opacity <= 0.0 {
            return;
        }
        canvas.save();
        if !is_identity(group.transform()) {
            canvas.transform(affine(group.transform()));
        }
        if let Some(clip) = group.clip_path() {
            self.clip(canvas, clip, 0);
        }
        for node in group.children() {
            self.nodes += 1;
            match node {
                usvg::Node::Group(inner) => self.group(canvas, inner, opacity, depth + 1),
                usvg::Node::Path(path) => self.path(canvas, path, opacity),
                usvg::Node::Image(image) => self.image(canvas, image, opacity, depth),
                usvg::Node::Text(text) => self.group(canvas, text.flattened(), opacity, depth + 1),
            }
        }
        canvas.restore();
    }

    fn clip(&mut self, canvas: &mut Canvas, clip: &usvg::ClipPath, depth: u32) {
        if depth > 8 {
            return;
        }
        if let Some(inner) = clip.clip_path() {
            self.clip(canvas, inner, depth + 1);
        }
        let mut shape = Vec::new();
        let mut even_odd = None;
        self.clip_shapes(
            clip.root(),
            affine(clip.transform()),
            &mut shape,
            &mut even_odd,
            0,
        );
        canvas.clip_rule(&Path(shape), even_odd.unwrap_or(false));
    }

    fn clip_shapes(
        &mut self,
        group: &usvg::Group,
        matrix: Affine,
        out: &mut Vec<Segment>,
        even_odd: &mut Option<bool>,
        depth: u32,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        for node in group.children() {
            match node {
                usvg::Node::Group(inner) => {
                    let inner_matrix = affine(inner.transform()).then(matrix);
                    self.clip_shapes(inner, inner_matrix, out, even_odd, depth + 1);
                }
                usvg::Node::Path(path) if path.is_visible() => {
                    let rule = path
                        .fill()
                        .is_some_and(|fill| fill.rule() == usvg::FillRule::EvenOdd);
                    even_odd.get_or_insert(rule);
                    self.segments(path.data(), Some(matrix), out);
                }
                _ => {}
            }
        }
    }

    fn segments(
        &mut self,
        data: &tiny_skia_path::Path,
        matrix: Option<Affine>,
        out: &mut Vec<Segment>,
    ) {
        let place = |p: tiny_skia_path::Point| {
            let p = point(p);
            matrix.map_or(p, |matrix| matrix.apply(p))
        };
        let mut current = Point::default();
        for segment in data.segments() {
            self.points += 1;
            if self.points > MAX_POINTS {
                return;
            }
            match segment {
                PathSegment::MoveTo(p) => {
                    current = place(p);
                    out.push(Segment::Move(current));
                }
                PathSegment::LineTo(p) => {
                    current = place(p);
                    out.push(Segment::Line(current));
                }
                PathSegment::QuadTo(control, end) => {
                    let (control, end) = (place(control), place(end));
                    let third = |from: Point, to: Point| Point {
                        x: from.x + (to.x - from.x) * 2.0 / 3.0,
                        y: from.y + (to.y - from.y) * 2.0 / 3.0,
                    };
                    out.push(Segment::Curve(
                        third(current, control),
                        third(end, control),
                        end,
                    ));
                    current = end;
                }
                PathSegment::CubicTo(a, b, end) => {
                    current = place(end);
                    out.push(Segment::Curve(place(a), place(b), current));
                }
                PathSegment::Close => out.push(Segment::Close),
            }
        }
    }

    fn path(&mut self, canvas: &mut Canvas, path: &usvg::Path, opacity: f32) {
        if !path.is_visible() {
            return;
        }
        let mut shape = Vec::new();
        self.segments(path.data(), None, &mut shape);
        let shape = Path(shape);
        let stroke_first = path.paint_order() == usvg::PaintOrder::StrokeAndFill;
        if stroke_first {
            self.stroke(canvas, path, &shape, opacity);
        }
        if let Some(fill) = path.fill() {
            self.fill(canvas, &shape, fill, opacity);
        }
        if !stroke_first {
            self.stroke(canvas, path, &shape, opacity);
        }
    }

    /// Patterns are not drawn.
    fn fill(&mut self, canvas: &mut Canvas, shape: &Path, fill: &usvg::Fill, opacity: f32) {
        let opacity = opacity * fill.opacity().get();
        let even_odd = fill.rule() == usvg::FillRule::EvenOdd;
        match fill.paint() {
            usvg::Paint::Color(paint) => {
                canvas.fill(shape, &Paint::Solid(color(*paint, opacity)), even_odd);
            }
            usvg::Paint::LinearGradient(linear) => {
                let kind = GradientKind::Linear {
                    from: Point {
                        x: linear.x1(),
                        y: linear.y1(),
                    },
                    to: Point {
                        x: linear.x2(),
                        y: linear.y2(),
                    },
                };
                let paint = gradient(linear, kind, opacity);
                canvas.fill_shaded(shape, &paint, even_odd, affine(linear.transform()));
            }
            usvg::Paint::RadialGradient(radial) => {
                // The focal point is taken to be the center.
                let kind = GradientKind::Radial {
                    center: Point {
                        x: radial.cx(),
                        y: radial.cy(),
                    },
                    radius: radial.r().get(),
                };
                let paint = gradient(radial, kind, opacity);
                canvas.fill_shaded(shape, &paint, even_odd, affine(radial.transform()));
            }
            usvg::Paint::Pattern(_) => {}
        }
    }

    fn stroke(&mut self, canvas: &mut Canvas, path: &usvg::Path, shape: &Path, opacity: f32) {
        let Some(stroke) = path.stroke() else {
            return;
        };
        let opacity = opacity * stroke.opacity().get();
        let line = |paint| Stroke {
            width: stroke.width().get(),
            paint,
            cap: match stroke.linecap() {
                usvg::LineCap::Butt => Cap::Butt,
                usvg::LineCap::Round => Cap::Round,
                usvg::LineCap::Square => Cap::Square,
            },
            join: match stroke.linejoin() {
                usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => Join::Miter,
                usvg::LineJoin::Round => Join::Round,
                usvg::LineJoin::Bevel => Join::Bevel,
            },
            dash: stroke.dasharray().map(<[f32]>::to_vec).unwrap_or_default(),
        };
        match stroke.paint() {
            usvg::Paint::Color(paint) => {
                canvas.stroke(shape, &line(Paint::Solid(color(*paint, opacity))));
            }
            usvg::Paint::LinearGradient(linear) => {
                let kind = GradientKind::Linear {
                    from: Point {
                        x: linear.x1(),
                        y: linear.y1(),
                    },
                    to: Point {
                        x: linear.x2(),
                        y: linear.y2(),
                    },
                };
                let paint = Paint::Gradient(gradient(linear, kind, opacity));
                canvas.stroke_shaded(shape, &line(paint), Some(affine(linear.transform())));
            }
            usvg::Paint::RadialGradient(radial) => {
                let kind = GradientKind::Radial {
                    center: Point {
                        x: radial.cx(),
                        y: radial.cy(),
                    },
                    radius: radial.r().get(),
                };
                let paint = Paint::Gradient(gradient(radial, kind, opacity));
                canvas.stroke_shaded(shape, &line(paint), Some(affine(radial.transform())));
            }
            usvg::Paint::Pattern(_) => {}
        }
    }

    fn image(&mut self, canvas: &mut Canvas, image: &usvg::Image, opacity: f32, depth: u32) {
        if !image.is_visible() {
            return;
        }
        let size = image.size();
        let (width, height) = (size.width(), size.height());
        match image.kind() {
            usvg::ImageKind::JPEG(data)
            | usvg::ImageKind::PNG(data)
            | usvg::ImageKind::GIF(data) => {
                self.images += 1;
                let key = format!("{}#{}", self.key, self.images);
                if let Some(picture) = self.pdf.picture(&key, data) {
                    canvas.picture(
                        picture,
                        Rect {
                            x: 0.0,
                            y: 0.0,
                            width,
                            height,
                        },
                        opacity,
                    );
                }
            }
            usvg::ImageKind::SVG(tree) => {
                let inner = tree.size();
                canvas.save();
                canvas.transform(Affine::scale(
                    width / inner.width().max(f32::MIN_POSITIVE),
                    height / inner.height().max(f32::MIN_POSITIVE),
                ));
                self.group(canvas, tree.root(), opacity, depth + 1);
                canvas.restore();
            }
            usvg::ImageKind::WEBP(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(svg: &str) -> Option<String> {
        let mut pdf = Pdf::new();
        let canvas = draw(&mut pdf, "/media/a.svg", svg.as_bytes())?;
        let picture = pdf.add_form(canvas);
        let mut page = pdf.page(100.0, 100.0);
        page.picture(
            picture,
            Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            1.0,
        );
        pdf.finish_page(page, &[]);
        Some(String::from_utf8_lossy(&pdf.finish(false)).into_owned())
    }

    #[test]
    fn shapes_become_a_form_that_pictures_can_place() {
        let file = render(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20" viewBox="0 0 40 20">
            <rect x="0" y="0" width="40" height="20" fill="#ff0000" fill-opacity="0.5"/>
            <circle cx="10" cy="10" r="5" fill="none" stroke="#00f" stroke-width="2" stroke-dasharray="2 1"/>
            </svg>"##,
        )
        .expect("svg");
        assert!(file.contains("/Subtype /Form /BBox [0 0 30 15]"));
        assert!(file.contains("/Matrix [0.03333333333333333 0 0 -0.06666666666666667 0 1]"));
        assert!(file.contains("1 0 0 rg"));
        assert!(file.contains("[2 1] 0 d"));
        assert!(file.contains("/Im3 Do"));
    }

    #[test]
    fn gradients_and_clips_are_carried() {
        let file = render(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
            <defs><linearGradient id="g"><stop offset="0" stop-color="#f00"/><stop offset="1" stop-color="#00f" stop-opacity="0.2"/></linearGradient>
            <clipPath id="c"><rect width="10" height="20"/></clipPath></defs>
            <rect width="20" height="20" fill="url(#g)" clip-path="url(#c)"/></svg>"##,
        )
        .expect("svg");
        assert!(file.contains("/ShadingType 2"));
        assert!(file.contains("/S /Luminosity"));
        assert!(file.contains("W n"));
    }

    #[test]
    fn what_is_not_an_svg_or_is_broken_gives_nothing() {
        assert!(render("<svg").is_none());
        assert!(
            render("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"0\" height=\"0\"/>")
                .is_none()
        );
        assert!(!looks_like_svg(b"\x89PNG"));
        assert!(looks_like_svg(b"<?xml version=\"1.0\"?><svg/>"));
    }

    #[test]
    fn deep_nesting_stops_at_the_limit() {
        let nested = |levels: usize| {
            let mut svg =
                String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">"#);
            svg.push_str(&"<g opacity=\"0.99\">".repeat(levels));
            svg.push_str(r#"<rect width="10" height="10"/>"#);
            svg.push_str(&"</g>".repeat(levels));
            svg.push_str("</svg>");
            svg
        };
        assert!(render(&nested(10)).is_some());
        // Past the walker's depth it draws what it reached, which is nothing.
        let _ = render(&nested(40));
        assert!(render(&nested(500)).is_none());
    }
}
