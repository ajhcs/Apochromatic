//! Marks on a page written into a one page PDF.

use std::sync::Arc;

use super::drawing::{Content, Drawing};
use super::marks::{Item, Mark};
use super::model::Link;
use super::shared::Shared;
use super::vml;
use crate::fills::{Fill, seamless};
use crate::geometry::preset_outline;
use crate::package::{self, Relations};
use crate::pdf::{Canvas, Pdf};
use crate::slide::draw::{self, DrawingJob};
use crate::types::{
    Affine, Cap, Color, Gradient, GradientKind, Join, Paint, Path, Point, Rect, Segment, Stroke,
};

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
    let marks: Vec<&Mark> = back.iter().chain(front).map(|item| &item.mark).collect();
    draw_marks(shared, pdf, canvas, &marks, &mut links);
    links
}

/// Draws marks that lie on each other in this order.
fn draw_marks(
    shared: &Shared,
    pdf: &mut Pdf,
    canvas: &mut Canvas,
    marks: &[&Mark],
    links: &mut Vec<Found>,
) {
    let mut fills = Vec::new();
    let mut places = Vec::new();
    let mut batch = 0;
    for (place, mark) in marks.iter().enumerate() {
        match mark {
            Mark::Rect { rect, color } => {
                if finite(rect) && rect.width > 0.0 && rect.height > 0.0 {
                    fills.push(Fill::new(*rect, &Paint::Solid(*color), batch));
                    places.push(place);
                }
            }
            Mark::Link { .. } => {}
            _ => batch += 1,
        }
    }
    let mut outlines = seamless(&fills).into_iter().peekable();
    for (place, mark) in marks.iter().enumerate() {
        let Mark::Rect { color, .. } = mark else {
            draw_mark(shared, pdf, canvas, mark, links);
            continue;
        };
        if let Some((_, outline)) = outlines.next_if(|(fill, _)| places[*fill] == place) {
            canvas.fill(&outline, &Paint::Solid(*color), false);
        }
    }
}

/// Draws an equation set by [`super::math`].
pub fn equation(canvas: &mut Canvas, items: &[Item]) {
    for item in items {
        match &item.mark {
            Mark::Placed { items, to, .. } if to.0.iter().all(|v| v.is_finite()) => {
                canvas.save();
                canvas.transform(*to);
                equation(canvas, items);
                canvas.restore();
            }
            mark => draw_plain(canvas, mark),
        }
    }
}

/// Draws letters or a line.
fn draw_plain(canvas: &mut Canvas, mark: &Mark) {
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
                if color.alpha > 0.0 {
                    canvas.glyphs(face, *size, *x, *y, glyphs, text, *color);
                } else {
                    canvas.hidden_glyphs(face, *size, (*x, *y), glyphs, text);
                }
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
        _ => {}
    }
}

fn draw_mark(
    shared: &Shared,
    pdf: &mut Pdf,
    canvas: &mut Canvas,
    mark: &Mark,
    links: &mut Vec<Found>,
) {
    match mark {
        Mark::Glyphs { .. } | Mark::Line { .. } => draw_plain(canvas, mark),
        // Drawn with those around it.
        Mark::Rect { .. } => {}
        Mark::Drawing {
            drawing,
            rect,
            text,
        } => {
            if !finite(rect) {
                return;
            }
            draw_drawing(shared, pdf, canvas, drawing, *rect);
            let marks: Vec<&Mark> = text.iter().map(|item| &item.mark).collect();
            draw_marks(shared, pdf, canvas, &marks, links);
            if let Some(target) = &drawing.link {
                links.push(Found {
                    area: *rect,
                    target: target.clone(),
                });
            }
        }
        Mark::Placed { items, to, cut } => {
            if !to.0.iter().all(|v| v.is_finite()) {
                return;
            }
            canvas.save();
            canvas.transform(*to);
            if let Some(cut) = cut {
                canvas.clip(&Path::rect(*cut));
            }
            let first = links.len();
            let marks: Vec<&Mark> = items.iter().map(|item| &item.mark).collect();
            draw_marks(shared, pdf, canvas, &marks, links);
            canvas.restore();
            for link in &mut links[first..] {
                link.area = turned(link.area, *to);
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

fn draw_drawing(
    shared: &Shared,
    pdf: &mut Pdf,
    canvas: &mut Canvas,
    drawing: &Drawing,
    area: Rect,
) {
    let Content::Vml(shapes) = &drawing.content else {
        let (xml, _) = drawing.part.element(drawing.start, drawing.end);
        if let Some(document) = package::parse(&xml) {
            let job = job(shared, drawing.part.rels.clone(), pdf, canvas);
            draw::drawing(job, document.root_element(), area);
        }
        return;
    };
    for shape in shapes {
        let mut rect = shape.rect_in((drawing.width, drawing.height), area);
        if drawing.whole_line {
            rect.width = area.width;
        }
        if finite(&rect) && rect.width >= 0.0 && rect.height >= 0.0 {
            canvas.save();
            canvas.transform(about(rect, shape.rotation, shape.flip));
            draw_vml(shared, pdf, canvas, &shape.kind, rect);
            canvas.restore();
        }
    }
}

fn draw_vml(shared: &Shared, pdf: &mut Pdf, canvas: &mut Canvas, kind: &vml::Kind, rect: Rect) {
    match kind {
        vml::Kind::Picture { part, crop, alpha } => {
            draw_image(shared, pdf, canvas, part, (rect, *crop), *alpha);
        }
        vml::Kind::Outline { form, fill, line } => {
            if let Some(vml::Fill::Picture {
                id,
                tiled,
                rels,
                inks,
            }) = fill
            {
                canvas.save();
                canvas.clip(&whole_path(form, rect));
                draw_filling(shared, pdf, canvas, (id, *tiled, rels, *inks), rect);
                canvas.restore();
            }
            let fill = fill.as_ref().and_then(|fill| paint_of(fill, rect));
            draw_shape(canvas, form, rect, fill.as_ref(), *line);
        }
        vml::Kind::Words {
            text,
            family,
            bold,
            italic,
            color,
        } => {
            // The words are stretched to fill their box from the height of a
            // capital to just below the line.
            let face = shared.face(family, *bold, *italic);
            let glyphs = face.shape_plain(text, false);
            let width: f32 = glyphs.iter().map(|g| g.advance).sum();
            if width <= 0.0 {
                return;
            }
            let deep = text.chars().any(|c| "gjpqy,;()".contains(c));
            let (rise, drop) = (0.72, if deep { 0.22 } else { 0.02 });
            let size = 100.0;
            canvas.transform(
                Affine::scale(
                    rect.width / (width * size),
                    rect.height / ((rise + drop) * size),
                )
                .then(Affine::translate(rect.x, rect.y)),
            );
            canvas.glyphs(&face, size, 0.0, rise * size, &glyphs, text, *color);
        }
    }
}

fn draw_image(
    shared: &Shared,
    pdf: &mut Pdf,
    canvas: &mut Canvas,
    part: &str,
    (rect, crop): (Rect, [f32; 4]),
    alpha: f32,
) {
    let Some(bytes) = shared.package.bytes(part) else {
        return;
    };
    let Some(picture) = pdf.picture(part, &bytes) else {
        return;
    };
    // The visible part is `rect`; the whole picture is larger by the crop.
    let [l, t, r, b] = crop.map(|v| v.clamp(-1.0, 0.95));
    let kept_w = (1.0 - l - r).max(0.05);
    let kept_h = (1.0 - t - b).max(0.05);
    let whole = Rect {
        x: rect.x - l / kept_w * rect.width,
        y: rect.y - t / kept_h * rect.height,
        width: rect.width / kept_w,
        height: rect.height / kept_h,
    };
    if crop != [0.0; 4] {
        canvas.clip(&Path::rect(rect));
    }
    canvas.picture(picture, whole, alpha);
}

/// The paint for a shape that fills `rect`, from its own top left.
fn paint_of(fill: &vml::Fill, rect: Rect) -> Option<Paint> {
    let (stops, kind) = match fill {
        vml::Fill::Plain(color) => return Some(Paint::Solid(*color)),
        vml::Fill::Picture { .. } => return None,
        vml::Fill::Linear(stops, angle) => {
            let (sin, cos) = angle.to_radians().sin_cos();
            let reach = (rect.width * sin).abs() + (rect.height * cos).abs();
            let (x, y) = (sin * reach / 2.0, -cos * reach / 2.0);
            let middle = (rect.width / 2.0, rect.height / 2.0);
            let at = |sign: f32| Point {
                x: middle.0 + x * sign,
                y: middle.1 + y * sign,
            };
            let (from, to) = (at(-1.0), at(1.0));
            (stops, GradientKind::Linear { from, to })
        }
        vml::Fill::Radial(stops) => {
            let center = Point {
                x: rect.width / 2.0,
                y: rect.height / 2.0,
            };
            let radius = center.x.hypot(center.y);
            (stops, GradientKind::Radial { center, radius })
        }
    };
    Some(Paint::Gradient(Gradient {
        stops: stops.clone(),
        kind,
    }))
}

/// The filled parts of a shape in `rect` as one path.
fn whole_path(form: &vml::Form, rect: Rect) -> Path {
    let mut segments = Vec::new();
    match form {
        vml::Form::Preset(name) => {
            let outline = preset_outline(name, &[], rect.width, rect.height);
            for part in outline.parts.into_iter().filter(|part| part.fill.is_some()) {
                segments.extend(part.path.0);
            }
        }
        vml::Form::Own(pieces) => {
            for piece in pieces.iter().filter(|piece| piece.filled) {
                segments.extend(stretched(&piece.path, rect.width, rect.height).0);
            }
        }
    }
    let to = |point: &Point| Point {
        x: point.x + rect.x,
        y: point.y + rect.y,
    };
    moved(&Path(segments), to)
}

/// Fills `rect` with a picture, by the code that does so for DrawingML.
fn draw_filling(
    shared: &Shared,
    pdf: &mut Pdf,
    canvas: &mut Canvas,
    (id, tiled, rels, inks): (&str, bool, &Arc<Relations>, Option<[Color; 2]>),
    rect: Rect,
) {
    if id.contains(['"', '<', '&']) {
        return;
    }
    let byte = |share: f32| (share.clamp(0.0, 1.0) * 255.0).round() as u8;
    let ink = |c: Color| {
        let [r, g, b] = [c.red, c.green, c.blue].map(byte);
        format!(r#"<srgbClr val="{r:02X}{g:02X}{b:02X}"/>"#)
    };
    let inks = inks.map_or(String::new(), |[dark, light]| {
        format!("<duotone>{}{}</duotone>", ink(dark), ink(light))
    });
    let way = if tiled { "tile" } else { "stretch" };
    let xml = format!(
        r#"<d xmlns:r="urn:r/relationships"><graphicData><wsp><spPr><xfrm><off x="0" y="0"/><ext cx="100" cy="100"/></xfrm><prstGeom prst="rect"/><blipFill><blip r:embed="{id}">{inks}</blip><{way}/></blipFill></spPr></wsp></graphicData></d>"#
    );
    if let Some(document) = package::parse(&xml) {
        let job = job(shared, rels.clone(), pdf, canvas);
        draw::drawing(job, document.root_element(), rect);
    }
}

fn job<'a>(
    shared: &'a Shared,
    relations: Arc<Relations>,
    pdf: &'a mut Pdf,
    canvas: &'a mut Canvas,
) -> DrawingJob<'a> {
    DrawingJob {
        package: &shared.package,
        fonts: &shared.fonts,
        palette: &shared.theme,
        theme: shared.theme_part.as_deref(),
        relations,
        pdf,
        canvas,
    }
}

fn draw_shape(
    canvas: &mut Canvas,
    form: &vml::Form,
    rect: Rect,
    fill: Option<&Paint>,
    line: Option<(f32, Color)>,
) {
    canvas.transform(Affine::translate(rect.x, rect.y));
    let mut draw = |path: &Path, filled: bool, ruled: bool| {
        if let (Some(paint), true) = (fill, filled) {
            canvas.fill(path, paint, false);
        }
        if let (Some((width, color)), true) = (line, ruled) {
            canvas.stroke(path, &solid(color, width.clamp(0.1, 50.0), &[]));
        }
    };
    match form {
        vml::Form::Preset(name) => {
            for part in &preset_outline(name, &[], rect.width, rect.height).parts {
                draw(&part.path, part.fill.is_some(), part.stroked);
            }
        }
        vml::Form::Own(pieces) => {
            for piece in pieces {
                let path = stretched(&piece.path, rect.width, rect.height);
                draw(&path, piece.filled, piece.stroked);
            }
        }
    }
}

/// A path in shares of a shape, in points for a shape of this size.
fn stretched(path: &Path, width: f32, height: f32) -> Path {
    moved(path, |point| Point {
        x: point.x * width,
        y: point.y * height,
    })
}

fn moved(path: &Path, at: impl Fn(&Point) -> Point) -> Path {
    let segments = path.0.iter().map(|segment| match segment {
        Segment::Move(to) => Segment::Move(at(to)),
        Segment::Line(to) => Segment::Line(at(to)),
        Segment::Curve(a, b, to) => Segment::Curve(at(a), at(b), at(to)),
        Segment::Close => Segment::Close,
    });
    Path(segments.collect())
}
