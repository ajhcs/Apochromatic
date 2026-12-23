//! Draws shapes, pictures, groups and backgrounds.

use apochromatic_iwork::Package;
use apochromatic_iwork::lists::Numbering;
use apochromatic_iwork::model::{self, Content, Drawable, Fill, Frame, Picture, Placing, Shape};

use super::text::Names;
use crate::fills::Fill as Flat;
use crate::pdf;
use crate::slide::paint::{self, End, EndKind, Line, Shadow};
use crate::slide::{Link, Render, Target, shadow};
use crate::text::layout::{Laid, Mark};
use crate::types::{
    Affine, Cap, Color, Gradient, GradientKind, Join, Paint, Path, Point, Rect, Segment, Stroke,
};

/// More copies of a tiled picture than this are not worth their time.
const MAX_TILES: f32 = 60.0;

/// Turns a PDF into a picture file; files of the older programs often have
/// pictures that are PDFs.
pub type Convert = fn(&[u8]) -> Option<Vec<u8>>;

/// Draws parts of one page.
pub struct Painter<'a, 'd> {
    pub render: Render<'d>,
    pub package: &'a Package,
    pub names: Names,
    pub shadows: shadow::Made,
    pub convert: Option<Convert>,
    /// What everything drawn now is multiplied with.
    pub alpha: f32,
    /// Where drawing goes now, to say where links are.
    pub matrix: Affine,
    /// The page's number, how it is written, and how many there are.
    pub number: u32,
    pub numbering: Numbering,
    pub count: usize,
}

pub fn color(from: model::Color) -> Color {
    Color {
        red: from.red,
        green: from.green,
        blue: from.blue,
        alpha: from.alpha,
    }
}

pub fn stroke(from: &model::Stroke, alpha: f32) -> Stroke {
    let mut ink = color(from.color);
    ink.alpha *= alpha;
    Stroke {
        width: from.width,
        paint: Paint::Solid(ink),
        cap: match from.cap {
            model::Cap::Butt => Cap::Butt,
            model::Cap::Round => Cap::Round,
            model::Cap::Square => Cap::Square,
        },
        join: match from.join {
            model::Join::Miter => Join::Miter,
            model::Join::Round => Join::Round,
            model::Join::Bevel => Join::Bevel,
        },
        dash: from.dash.clone(),
    }
}

fn point(from: model::Point) -> Point {
    Point {
        x: from.x,
        y: from.y,
    }
}

/// A path in a frame, mirrored as the frame says.
fn path(segments: &[model::Segment], frame: &Frame) -> Path {
    let at = |from: model::Point| {
        let mut to = point(from);
        if frame.flip_x {
            to.x = frame.width - to.x;
        }
        if frame.flip_y {
            to.y = frame.height - to.y;
        }
        to
    };
    Path(
        segments
            .iter()
            .map(|segment| match *segment {
                model::Segment::Move(to) => Segment::Move(at(to)),
                model::Segment::Line(to) => Segment::Line(at(to)),
                model::Segment::Curve(a, b, to) => Segment::Curve(at(a), at(b), at(to)),
                model::Segment::Close => Segment::Close,
            })
            .collect(),
    )
}

/// What is seen of an object, from the corner of its frame: less for a masked
/// picture, more for a chart.
pub fn seen(object: &Drawable) -> Rect {
    let frame = &object.frame;
    let (width, height) = (frame.width.max(0.0), frame.height.max(0.0));
    match &object.content {
        Content::Picture(Picture {
            mask: Some((mask, _)),
            ..
        }) => Rect {
            x: mask.x,
            y: mask.y,
            width: mask.width.max(0.0),
            height: mask.height.max(0.0),
        },
        Content::Chart(chart) => {
            let [left, up, right, down] = super::chart::around(chart, width, height);
            Rect {
                x: -left,
                y: -up,
                width: width + left + right,
                height: height + up + down,
            }
        }
        _ => Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        },
    }
}

/// The width and height an object takes up, turned as it is.
pub fn extent(object: &Drawable) -> (f32, f32) {
    let frame = &object.frame;
    let Rect { width, height, .. } = seen(object);
    if frame.angle % 180.0 == 0.0 {
        return (width, height);
    }
    let (sin, cos) = frame.angle.to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    (width * cos + height * sin, width * sin + height * cos)
}

fn turned(frame: &Frame) -> Affine {
    let (x, y) = (frame.width / 2.0, frame.height / 2.0);
    let turn = if frame.angle == 0.0 {
        Affine::IDENTITY
    } else {
        Affine::translate(-x, -y)
            .then(Affine::rotate(frame.angle))
            .then(Affine::translate(x, y))
    };
    turn.then(Affine::translate(frame.x, frame.y))
}

fn bounds(matrix: Affine, rect: Rect) -> Rect {
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    let corners = [
        (rect.x, rect.y),
        (right, rect.y),
        (rect.x, bottom),
        (right, bottom),
    ]
    .map(|(x, y)| matrix.apply(Point { x, y }));
    let least = |of: fn(&Point) -> f32| corners.iter().map(of).fold(f32::INFINITY, f32::min);
    let most = |of: fn(&Point) -> f32| corners.iter().map(of).fold(f32::NEG_INFINITY, f32::max);
    let (x, y) = (least(|p| p.x), least(|p| p.y));
    Rect {
        x,
        y,
        width: most(|p| p.x) - x,
        height: most(|p| p.y) - y,
    }
}

fn gradient(from: &model::Gradient, area: Rect, alpha: f32) -> Gradient {
    let stops = from
        .stops
        .iter()
        .map(|(at, ink)| {
            let mut ink = color(*ink);
            ink.alpha *= alpha;
            (*at, ink)
        })
        .collect();
    let middle = Point {
        x: area.x + area.width / 2.0,
        y: area.y + area.height / 2.0,
    };
    let ends = from
        .ends
        .filter(|(_, _, width, height)| *width > 0.0 && *height > 0.0)
        .map(|(start, end, width, height)| {
            let place = |p: model::Point| Point {
                x: area.x + p.x / width * area.width,
                y: area.y + p.y / height * area.height,
            };
            (place(start), place(end))
        });
    let kind = match (from.radial, ends) {
        (true, Some((center, edge))) => GradientKind::Radial {
            center,
            radius: (edge.x - center.x).hypot(edge.y - center.y),
        },
        (true, None) => GradientKind::Radial {
            center: middle,
            radius: area.width.hypot(area.height) / 2.0,
        },
        (false, Some((from, to))) => GradientKind::Linear { from, to },
        (false, None) => {
            let (sin, cos) = from.angle.sin_cos();
            let half = (area.width * cos).abs() / 2.0 + (area.height * sin).abs() / 2.0;
            GradientKind::Linear {
                from: Point {
                    x: middle.x - cos * half,
                    y: middle.y + sin * half,
                },
                to: Point {
                    x: middle.x + cos * half,
                    y: middle.y - sin * half,
                },
            }
        }
    };
    Gradient { stops, kind }
}

fn end(from: model::End) -> End {
    let (kind, width, length) = match from {
        model::End::Triangle => (EndKind::Triangle, 3.5, 3.5),
        model::End::Arrow => (EndKind::Arrow, 3.5, 2.5),
        model::End::Diamond => (EndKind::Diamond, 3.5, 3.5),
        model::End::Circle => (EndKind::Oval, 3.0, 3.0),
    };
    End {
        kind,
        width,
        length,
    }
}

impl Painter<'_, '_> {
    /// Runs `work` with everything drawn moved by `matrix` first.
    pub fn within(&mut self, matrix: Affine, work: impl FnOnce(&mut Self)) {
        if matrix == Affine::IDENTITY {
            return work(self);
        }
        let before = self.matrix;
        self.matrix = matrix.then(before);
        self.render.canvas.save();
        self.render.canvas.transform(matrix);
        work(self);
        self.render.canvas.restore();
        self.matrix = before;
    }

    pub fn marks(&mut self, marks: Vec<Mark>, x: f32, y: f32) {
        let known = self.render.links.len();
        let laid = Laid {
            marks,
            height: 0.0,
            left: 0.0,
            right: 0.0,
            baseline: 0.0,
        };
        crate::text::paint(&mut self.render, laid, Affine::translate(x, y));
        for link in self.render.links.iter_mut().skip(known) {
            link.area = bounds(self.matrix, link.area);
        }
    }

    pub fn load(&mut self, name: &str) -> Option<pdf::Picture> {
        // Pictures are kept by name, so a repeated one is not unpacked again.
        if let Some(known) = self.render.pdf.known_picture(name) {
            return known;
        }
        let mut bytes = self.package.bytes(name)?;
        if bytes.starts_with(b"%PDF") {
            bytes = self.convert.and_then(|convert| convert(&bytes))?;
        }
        self.render
            .pdf
            .picture(name, &bytes)
            .filter(|picture| picture.width > 0 && picture.height > 0)
    }

    /// A picture as large as fits in `area`.
    pub fn picture_within(&mut self, name: &str, area: Rect) {
        let Some(picture) = self.load(name) else {
            return;
        };
        let into = fitted(area, picture, false);
        self.render.canvas.picture(picture, into, self.alpha);
    }

    /// What `fill` does to what is under it in `area`, or `None` when it
    /// paints nothing.
    pub fn flat(&self, area: Rect, fill: &Fill) -> Option<Flat> {
        let paint = match fill {
            Fill::None => return None,
            Fill::Solid(ink) => {
                let mut ink = color(*ink);
                ink.alpha *= self.alpha;
                if ink.alpha <= 0.0 {
                    return None;
                }
                Paint::Solid(ink)
            }
            Fill::Gradient(ramp) => Paint::Gradient(gradient(ramp, area, self.alpha)),
            // It may be clear in places.
            Fill::Picture(_) => {
                return Some(Flat {
                    rect: area,
                    plain: None,
                    opaque: false,
                    batch: 0,
                });
            }
        };
        Some(Flat::new(area, &paint, 0))
    }

    /// Fills a path; `area` is what pictures and gradients spread over.
    pub fn fill(&mut self, path: &Path, area: Rect, fill: &Fill, even_odd: bool) {
        match fill {
            Fill::None => {}
            Fill::Solid(ink) => {
                let mut ink = color(*ink);
                ink.alpha *= self.alpha;
                self.render.canvas.fill(path, &Paint::Solid(ink), even_odd);
            }
            Fill::Gradient(ramp) => {
                let ramp = gradient(ramp, area, self.alpha);
                self.render
                    .canvas
                    .fill(path, &Paint::Gradient(ramp), even_odd);
            }
            Fill::Picture(fill) => {
                let Some(picture) = self.load(&fill.name) else {
                    return;
                };
                let natural = fill
                    .size
                    .unwrap_or((picture.width as f32, picture.height as f32));
                let canvas = &mut *self.render.canvas;
                canvas.save();
                canvas.clip(path);
                match fill.placing {
                    Placing::Stretch => canvas.picture(picture, area, self.alpha),
                    Placing::Cover => {
                        canvas.picture(picture, fitted(area, picture, true), self.alpha);
                    }
                    Placing::Fit => {
                        canvas.picture(picture, fitted(area, picture, false), self.alpha);
                    }
                    Placing::Natural => {
                        let into = Rect {
                            x: area.x + (area.width - natural.0) / 2.0,
                            y: area.y + (area.height - natural.1) / 2.0,
                            width: natural.0,
                            height: natural.1,
                        };
                        canvas.picture(picture, into, self.alpha);
                    }
                    Placing::Tile => {
                        let (width, height) = (natural.0.max(2.0), natural.1.max(2.0));
                        let columns = (area.width / width).ceil().clamp(1.0, MAX_TILES);
                        let rows = (area.height / height).ceil().clamp(1.0, MAX_TILES);
                        for row in 0..rows as u32 {
                            for column in 0..columns as u32 {
                                let into = Rect {
                                    x: area.x + column as f32 * width,
                                    y: area.y + row as f32 * height,
                                    width,
                                    height,
                                };
                                canvas.picture(picture, into, self.alpha);
                            }
                        }
                    }
                }
                if let Some(tint) = fill.tint {
                    let mut tint = color(tint);
                    tint.alpha *= self.alpha;
                    canvas.fill(path, &Paint::Solid(tint), true);
                }
                canvas.restore();
            }
        }
    }

    pub fn items(&mut self, items: &[Drawable]) {
        for item in items {
            self.object(item);
        }
    }

    /// An object that stands in a line, its corner here.
    pub fn inline(&mut self, object: &Drawable, x: f32, y: f32) {
        let (width, height) = extent(object);
        let mut frame = object.frame;
        let seen = seen(object);
        frame.x = x + (width - seen.width) / 2.0 - seen.x;
        frame.y = y + (height - seen.height) / 2.0 - seen.y;
        self.placed(object, &frame);
    }

    pub fn object(&mut self, object: &Drawable) {
        self.placed(object, &object.frame);
    }

    /// Draws an object with this frame instead of its own.
    pub fn placed(&mut self, object: &Drawable, frame: &Frame) {
        let finite = [frame.x, frame.y, frame.width, frame.height, frame.angle]
            .iter()
            .all(|value| value.is_finite());
        if !finite {
            return;
        }
        let before = self.alpha;
        self.alpha *= object.opacity.clamp(0.0, 1.0);
        self.within(turned(frame), |painter| {
            // The shadow falls the same way however the object is turned.
            let shadow = object.shadow.map(|shadow| {
                let turn = Affine::rotate(-frame.angle);
                let to = turn.apply(Point {
                    x: shadow.dx,
                    y: shadow.dy,
                });
                let mut ink = color(shadow.color);
                ink.alpha *= painter.alpha;
                Shadow {
                    color: ink,
                    dx: to.x,
                    dy: to.y,
                    blur: shadow.blur,
                    sx: 1.0,
                    sy: 1.0,
                    align: (0.5, 0.5),
                }
            });
            match &object.content {
                Content::Nothing => {}
                Content::Shape(shape) => painter.shape(shape, frame, shadow),
                Content::Picture(picture) => painter.picture(picture, frame, shadow),
                Content::Group(items) => painter.mirrored(frame, |painter| painter.items(items)),
                Content::Table(table) => painter.table(table, frame.height),
                Content::Chart(chart) => {
                    super::chart::draw(&mut painter.render, chart, frame.width, frame.height);
                }
            }
            if let Some(address) = &object.link {
                let area = Rect {
                    x: 0.0,
                    y: 0.0,
                    width: frame.width,
                    height: frame.height,
                };
                painter.render.links.push(Link {
                    area: bounds(painter.matrix, area),
                    target: Target::Address(address.to_string()),
                });
            }
        });
        self.alpha = before;
    }

    fn mirrored(&mut self, frame: &Frame, work: impl FnOnce(&mut Self)) {
        let side = |flip: bool, length: f32| if flip { (-1.0, length) } else { (1.0, 0.0) };
        let (sx, x) = side(frame.flip_x, frame.width);
        let (sy, y) = side(frame.flip_y, frame.height);
        self.within(Affine::scale(sx, sy).then(Affine::translate(x, y)), work);
    }

    fn shape(&mut self, shape: &Shape, frame: &Frame, shadow: Option<Shadow>) {
        let outline = path(&shape.path, frame);
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: frame.width,
            height: frame.height,
        };
        let filled = shape.fill != Fill::None;
        if let Some(shadow) = shadow
            && (filled || shape.stroke.is_some())
        {
            let line = shape.stroke.as_ref().map(|stroke| stroke.width);
            shadow::draw(
                self.render.canvas,
                self.render.pdf,
                &mut self.shadows,
                &[&outline],
                line.filter(|_| !filled),
                &shadow,
            );
        }
        self.fill(&outline, area, &shape.fill, true);
        if let Some(from) = &shape.stroke {
            let line = Line {
                stroke: stroke(from, self.alpha),
                // A line starts at its tail here, and at its head in Office.
                head: shape.tail.map(end),
                tail: shape.head.map(end),
            };
            let trimmed = paint::trimmed(&outline, &line);
            self.render.canvas.stroke(&trimmed, &line.stroke);
            paint::draw_ends(self.render.canvas, &outline, &line);
        }
        if let Some(text) = &shape.text {
            self.text_box(text, frame.width, frame.height);
        }
    }

    fn picture(&mut self, picture: &Picture, frame: &Frame, shadow: Option<Shadow>) {
        let full = Rect {
            x: 0.0,
            y: 0.0,
            width: frame.width,
            height: frame.height,
        };
        let seen = match &picture.mask {
            Some((mask, segments)) => {
                let place = turned(mask);
                let mut seen = path(segments, mask);
                for segment in &mut seen.0 {
                    *segment = match *segment {
                        Segment::Move(to) => Segment::Move(place.apply(to)),
                        Segment::Line(to) => Segment::Line(place.apply(to)),
                        Segment::Curve(a, b, to) => {
                            Segment::Curve(place.apply(a), place.apply(b), place.apply(to))
                        }
                        Segment::Close => Segment::Close,
                    };
                }
                seen
            }
            None => Path::rect(full),
        };
        let loaded = picture.name.as_deref().and_then(|name| self.load(name));
        self.mirrored(frame, |painter| {
            if let (Some(shadow), true) = (shadow, loaded.is_some()) {
                shadow::draw(
                    painter.render.canvas,
                    painter.render.pdf,
                    &mut painter.shadows,
                    &[&seen],
                    None,
                    &shadow,
                );
            }
            match loaded {
                Some(loaded) => {
                    let canvas = &mut *painter.render.canvas;
                    canvas.save();
                    if picture.mask.is_some() {
                        canvas.clip(&seen);
                    }
                    canvas.picture(loaded, full, painter.alpha);
                    canvas.restore();
                }
                // A picture the file does not hold leaves its place marked.
                None => {
                    let grey = Color {
                        alpha: 0.12 * painter.alpha,
                        ..Color::rgb(0.5, 0.5, 0.5)
                    };
                    painter
                        .render
                        .canvas
                        .fill(&seen, &Paint::Solid(grey), false);
                }
            }
            if let Some(line) = &picture.stroke {
                let line = stroke(line, painter.alpha);
                painter.render.canvas.stroke(&seen, &line);
            }
        });
    }
}

/// Where a picture goes to cover `area`, or to fit inside it, in its middle.
fn fitted(area: Rect, picture: pdf::Picture, cover: bool) -> Rect {
    let (across, down) = (
        area.width / picture.width.max(1) as f32,
        area.height / picture.height.max(1) as f32,
    );
    let scale = if cover {
        across.max(down)
    } else {
        across.min(down)
    };
    let (width, height) = (picture.width as f32 * scale, picture.height as f32 * scale);
    Rect {
        x: area.x + (area.width - width) / 2.0,
        y: area.y + (area.height - height) / 2.0,
        width,
        height,
    }
}

/// Draws a whole slide.
pub fn slide(painter: &mut Painter<'_, '_>, slide: &model::Slide, (width, height): (f32, f32)) {
    let area = Rect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    painter.fill(&Path::rect(area), area, &slide.fill, true);
    painter.items(&slide.items);
}
