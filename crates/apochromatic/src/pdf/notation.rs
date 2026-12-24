//! Native page-space port of Rough Notation's mark layout and stroke order.
//! Adapted from <https://github.com/rough-stuff/rough-notation/blob/668ba82ac89c903d6f59c9351b9b85855da9882c/src/render.ts>,
//! © 2020 Preet Shihn, MIT (see LICENSE-rough-notation.txt).
//!
//! PDF Ink stores polylines. We sample our own seeded curves once in page
//! coordinates so preview, undo, PDF readers and image export share the paths.

use std::f32::consts::TAU;

use apochromatic_pdf::annotation::{Annotation, Kind, Style, new_id};
use apochromatic_pdf::geometry::{Point, Rect};

use super::markup::bounds;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notation {
    Underline,
    Highlight,
    Circle,
    Box,
    StrikeThrough,
    CrossedOff,
    Bracket,
}

impl Notation {
    pub const ALL: [Self; 7] = [
        Self::Underline,
        Self::Highlight,
        Self::Circle,
        Self::Box,
        Self::StrikeThrough,
        Self::CrossedOff,
        Self::Bracket,
    ];

    /// Stable PDF /Subj metadata independent of the current UI language.
    pub fn subject(self) -> &'static str {
        match self {
            Self::Underline => "Rough underline",
            Self::Highlight => "Rough highlight",
            Self::Circle => "Rough circle",
            Self::Box => "Rough box",
            Self::StrikeThrough => "Rough strike-through",
            Self::CrossedOff => "Rough crossed-off",
            Self::Bracket => "Rough brackets",
        }
    }

    pub fn annotation(self, rect: Rect, mut style: Style, seed: u32) -> Annotation {
        style.fill = None;
        style.color.get_or_insert(style.text_color);
        style.line_width = style.line_width.max(0.5);
        if self == Self::Highlight {
            style.line_width = highlight_width(rect);
            style.opacity = style.opacity.min(0.35);
            style.dashed = false;
        }
        let strokes = self.strokes(rect, seed);
        let ink = strokes
            .iter()
            .map(|s| bounds(s))
            .reduce(|a, b| a.union(&b))
            .expect("every notation has ink");
        // Include round caps and joins, even on an exactly horizontal drag.
        let r = style.line_width * 0.5;
        let frame = Rect::new(ink.x0 - r, ink.y0 - r, ink.x1 + r, ink.y1 + r);
        let mut mark = Annotation::new(new_id(), Kind::Ink(strokes), frame);
        mark.style = style;
        mark.subject = Some(self.subject().to_owned());
        mark
    }

    /// What a box, a circle or brackets with ink in `ink` were drawn around:
    /// their strokes keep clear of it, and brackets reach to the lines
    /// above and below.
    pub fn enclosed(self, ink: Rect, line_width: f32) -> Rect {
        let pads = if self == Self::Bracket { 2.0 } else { 1.0 };
        let half = (ink.height() - line_width) * 0.5;
        // The padding follows from the height within, which is what is
        // left of the ink's without it.
        let pad = [3.75, 1.5]
            .into_iter()
            .find(|pad| (padding(half - pads * pad) - pad).abs() < 1e-3)
            .unwrap_or(half * 0.4 / (1.0 + pads * 0.4));
        let by = pads * pad + line_width * 0.5;
        let (x, y) = (by.min(ink.width() * 0.5), by.min(ink.height() * 0.5));
        Rect::new(ink.x0 + x, ink.y0 + y, ink.x1 - x, ink.y1 - y)
    }

    /// Use one seed throughout a drag to keep the pen motion steady.
    pub fn strokes(self, rect: Rect, seed: u32) -> Vec<Vec<Point>> {
        let mut pen = Pen(seed);
        let c = rect.center();
        let w = rect.width().abs().max(1.0) * 0.5;
        let h = rect.height().abs() * 0.5;
        let (left, right) = (c.x - w, c.x + w);
        let (top, bottom) = (c.y - h, c.y + h);
        // Five CSS pixels at 96 dpi, reduced for small text and toolbar icons.
        let pad = padding(h);
        let p = Point::new;
        match self {
            Self::Underline | Self::StrikeThrough | Self::Highlight => {
                let y = if self == Self::Underline {
                    bottom + pad
                } else {
                    c.y
                };
                let (inset, roughness) = if self == Self::Highlight {
                    // PDF Ink has round caps, unlike the original flat SVG highlighter.
                    ((highlight_width(rect) * 0.36).min(w * 0.5), 2.0)
                } else {
                    (0.0, 1.0)
                };
                let a = p(left + inset, y);
                let b = p(right - inset, y);
                vec![pen.path(&[a, b], roughness), pen.path(&[b, a], roughness)]
            }
            Self::Circle => vec![
                pen.ellipse(c, w + pad, h + pad),
                pen.ellipse(c, w + pad, h + pad),
            ],
            Self::Box => {
                let corners = [
                    p(left - pad, top - pad),
                    p(right + pad, top - pad),
                    p(right + pad, bottom + pad),
                    p(left - pad, bottom + pad),
                    p(left - pad, top - pad),
                ];
                vec![pen.path(&corners, 1.0), pen.path(&corners, 1.0)]
            }
            Self::CrossedOff => {
                let dy = h.max(4.0);
                let a = p(left, c.y - dy);
                let b = p(right, c.y + dy);
                let d = p(right, c.y - dy);
                let e = p(left, c.y + dy);
                vec![
                    pen.path(&[a, b], 1.0),
                    pen.path(&[b, a], 1.0),
                    pen.path(&[d, e], 1.0),
                    pen.path(&[e, d], 1.0),
                ]
            }
            Self::Bracket => {
                let reach = pad * 2.0;
                let (y0, y1) = (top - reach, bottom + reach);
                [(left, left - reach), (right, right + reach)]
                    .into_iter()
                    .map(|(x, edge)| pen.path(&[p(x, y0), p(edge, y0), p(edge, y1), p(x, y1)], 1.0))
                    .collect()
            }
        }
    }
}

/// How far ink goes around a rect half as high as `h`.
fn padding(h: f32) -> f32 {
    (h * 0.4).clamp(1.5, 3.75)
}

fn highlight_width(rect: Rect) -> f32 {
    (rect.height().abs() * 0.95).max(8.0)
}

/// Local sequence so neither frame timing nor other marks affect the curves.
struct Pen(u32);

impl Pen {
    fn offset(&mut self, amplitude: f32) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((self.0 >> 8) as f32 / 8_388_608.0 - 1.0) * amplitude
    }

    fn jitter(&mut self, p: Point, amount: f32) -> Point {
        Point::new(p.x + self.offset(amount), p.y + self.offset(amount))
    }

    /// A single bowed cubic per edge with shared corners. Perturbing control
    /// points instead of individual samples keeps the pen line smooth at zoom.
    fn path(&mut self, vertices: &[Point], roughness: f32) -> Vec<Point> {
        let mut path = Vec::with_capacity(1 + 12 * (vertices.len() - 1));
        let mut start = self.jitter(vertices[0], 0.65 * roughness);
        path.push(start);
        for &corner in &vertices[1..] {
            let end = self.jitter(corner, 0.65 * roughness);
            let (dx, dy) = (end.x - start.x, end.y - start.y);
            let length = dx.hypot(dy).max(0.1);
            let spread = (length * 0.045).min(1.6) * roughness;
            let bow = self.offset(spread) / length;
            let mut control = |t: f32| {
                let t = t + self.offset(0.08);
                self.jitter(
                    Point::new(start.x + t * dx - bow * dy, start.y + t * dy + bow * dx),
                    spread * 0.55,
                )
            };
            cubic(&mut path, start, control(0.3), control(0.7), end, 12);
            start = end;
        }
        path
    }

    /// A periodic Catmull–Rom spline through nine perturbed guide points,
    /// converted to cubic Béziers so there is no kink where the ends meet.
    fn ellipse(&mut self, center: Point, rx: f32, ry: f32) -> Vec<Point> {
        const N: usize = 9;
        let phase = self.offset(TAU * 0.5);
        let knots: [Point; N] = std::array::from_fn(|i| {
            let angle = phase + i as f32 * TAU / N as f32;
            Point::new(
                center.x + angle.cos() * (rx + self.offset((rx * 0.1).min(1.8))),
                center.y + angle.sin() * (ry + self.offset((ry * 0.1).min(1.8))),
            )
        });
        let handle = |p: Point, next: Point, prev: Point| {
            Point::new(p.x + (next.x - prev.x) / 6.0, p.y + (next.y - prev.y) / 6.0)
        };
        let mut path = Vec::with_capacity(1 + N * 8);
        path.push(knots[0]);
        for i in 0..N {
            let a = knots[i];
            let b = knots[(i + 1) % N];
            let c1 = handle(a, b, knots[(i + N - 1) % N]);
            let c2 = handle(b, a, knots[(i + 2) % N]);
            cubic(&mut path, a, c1, c2, b, 8);
        }
        path
    }
}

fn cubic(path: &mut Vec<Point>, a: Point, b: Point, c: Point, d: Point, steps: usize) {
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        let sample =
            |a, b, c, d| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
        path.push(Point::new(
            sample(a.x, b.x, c.x, d.x),
            sample(a.y, b.y, c.y, d.y),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_and_rectangle_control_every_path() {
        let rect = Rect::new(23.0, 37.0, 146.0, 56.0);
        for tool in Notation::ALL {
            let strokes = tool.strokes(rect, 71);
            assert_eq!(tool.strokes(rect, 71), strokes);
            assert_ne!(tool.strokes(rect, 72), strokes);
            let backwards = Rect::new(rect.x1, rect.y1, rect.x0, rect.y0);
            assert_eq!(tool.strokes(backwards, 71), strokes);
            assert!(strokes.iter().all(|s| s.len() > 2));
            if tool == Notation::Circle {
                assert!(strokes.iter().all(|s| s.first() == s.last()));
            }
        }
    }

    #[test]
    fn what_was_enclosed_is_known_from_the_ink() {
        for tool in [Notation::Circle, Notation::Box, Notation::Bracket] {
            for height in [2.0, 6.0, 12.0, 18.0, 19.0, 80.0] {
                let rect = Rect::new(25.0, 37.0, 112.0, 37.0 + height);
                let mark = tool.annotation(rect, Style::default(), 3);
                let found = tool.enclosed(mark.rect, mark.style.line_width);
                // Within what the rough line wanders.
                for (a, b) in [
                    (found.x0, rect.x0),
                    (found.y0, rect.y0),
                    (found.y1, rect.y1),
                ] {
                    assert!((a - b).abs() < 2.5, "{tool:?} {height}: {found:?}");
                }
            }
        }
    }

    #[test]
    fn horizontal_marks_have_painted_bounds_and_metadata() {
        let rect = Rect::new(25.0, 37.0, 112.0, 37.0);
        let style = Style::default();
        for tool in Notation::ALL {
            let mark = tool.annotation(rect, style, 0);
            assert_eq!(mark.subject.as_deref(), Some(tool.subject()));
            assert_eq!(mark.style.color, style.color);
            let Kind::Ink(strokes) = mark.kind else {
                panic!("expected Ink")
            };
            let r = mark.style.line_width / 2.0;
            assert!(mark.rect.height() >= 2.0 * r);
            for p in strokes.into_iter().flatten() {
                assert!(mark.rect.contains(Point::new(p.x - r, p.y - r)));
                assert!(mark.rect.contains(Point::new(p.x + r, p.y + r)));
            }
            if tool == Notation::Highlight {
                assert!(mark.style.line_width >= 8.0);
                assert!((0.0..0.5).contains(&mark.style.opacity));
            } else {
                assert_eq!(mark.style.line_width, style.line_width);
                assert_eq!(mark.style.opacity, style.opacity);
            }
        }
    }

    #[test]
    fn all_marks_reopen_as_editable_ink_and_render_on_the_image_layer() {
        use apochromatic_pdf::engine::{Bitmap, Engine};
        use apochromatic_pdf::geometry::{PixelRect, Size};
        use apochromatic_pdf::mupdf_engine::MupdfEngine;

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("blank.pdf");
        let target = dir.path().join("marks.pdf");
        let white = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        };
        let pdf = apochromatic_pdf::image_document(&white, Size::new(200.0, 350.0)).unwrap();
        std::fs::write(&source, pdf).unwrap();
        let mut doc = MupdfEngine.open(&source).unwrap();
        let mut marks = Vec::new();
        for (i, tool) in Notation::ALL.into_iter().enumerate() {
            let y = 50.0 * i as f32;
            let rect = Rect::new(30.0, y + 16.0, 170.0, y + 34.0);
            let mark = tool.annotation(rect, Style::default(), i as u32);
            doc.add_annotation(0, &mark, None).unwrap();
            marks.push(mark);
        }
        std::fs::write(&target, doc.save().unwrap()).unwrap();
        let reopened = MupdfEngine.open(&target).unwrap();
        let saved = reopened.annotations(0).unwrap();
        let layer = reopened.annotation_layer(0).unwrap();
        assert_eq!(saved.len(), marks.len());
        for (i, mark) in marks.iter().enumerate() {
            let read = saved.iter().find(|a| a.id == mark.id).unwrap();
            assert_eq!(read.subject, mark.subject);
            assert!((read.style.opacity - mark.style.opacity).abs() < 0.01);
            assert!((read.style.line_width - mark.style.line_width).abs() < 0.01);
            let (Kind::Ink(before), Kind::Ink(after)) = (&mark.kind, &read.kind) else {
                panic!("expected editable Ink")
            };
            assert_eq!(before.len(), after.len());
            for (a, b) in before.iter().zip(after) {
                assert_eq!(a.len(), b.len());
                for (p, q) in a.iter().zip(b) {
                    assert!((p.x - q.x).hypot(p.y - q.y) < 0.01);
                }
            }
            let row = PixelRect {
                x: 0,
                y: i as i32 * 50,
                width: 200,
                height: 50,
            };
            let rendered = layer.render(1.0, row).unwrap();
            assert!(
                rendered
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|rgba| rgba[3] > 0)
            );
        }
    }
}
