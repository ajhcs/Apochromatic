//! WordArt: text bent to one of the named shapes of `a:prstTxWarp`.
//!
//! A shape is a set of paths across the box. Two paths, one above the other,
//! hold the text between them: it is stretched to fill the room. A path on
//! its own is a line the text walks along at its own size. The letters are
//! drawn as outlines, and once more unseen, so the text can still be found.

mod shape;

use std::rc::Rc;
use std::sync::Arc;

use apochromatic_fonts::{Face, Glyph, Stroke as Step};

use super::Plan;
use super::layout::{Laid, Mark};
use super::style::Align;
use crate::package::{Node, children};
use crate::pdf::Canvas;
use crate::slide::Render;
use crate::types::{Affine, Cap, Color, Join, Paint, Path, Point, Rect, Segment, Stroke};
use shape::{Guides, Track};

/// More letters than this are not bent.
const MAX_GLYPHS: usize = 4_000;

#[derive(Debug)]
pub struct Warp {
    name: String,
    adjust: [Option<f32>; 2],
    /// WordArt from before 2007, which is always sized to fill its path.
    fills: bool,
}

impl Warp {
    /// `None` for no shape, or one that is not known.
    pub fn read(node: Node<'_>, old: bool) -> Option<Self> {
        let mut warp = Self {
            name: node.attribute("prst")?.to_string(),
            adjust: [None; 2],
            fills: old,
        };
        let guides = children(node, "avLst").flat_map(|list| children(list, "gd"));
        for guide in guides.take(2) {
            let slot = usize::from(guide.attribute("name") == Some("adj2"));
            warp.adjust[slot] = guide
                .attribute("fmla")
                .and_then(|formula| formula.strip_prefix("val "))
                .and_then(|value| value.trim().parse::<f32>().ok())
                .filter(|value| value.is_finite());
        }
        shape::guides(&warp.name, 1.0, 1.0, warp.adjust).map(|_| warp)
    }
}

/// Letters of one run on one line.
struct Run {
    face: Arc<Face>,
    size: f32,
    x: f32,
    y: f32,
    glyphs: Vec<Glyph>,
    text: String,
    color: Color,
    outline: Option<(Color, f32)>,
    /// A fill that is not one color, as its XML.
    fancy: Option<Rc<str>>,
}

/// Where the letters go: onto the canvas, or first together when one fill
/// runs over all of them.
struct Ink<'c> {
    canvas: &'c mut Canvas,
    held: Vec<(Rc<str>, Path)>,
}

impl Ink<'_> {
    fn fill(&mut self, run: &Run, path: &Path) {
        let Some(fancy) = &run.fancy else {
            if run.color.alpha > 0.0 {
                self.canvas.fill(path, &Paint::Solid(run.color), false);
            }
            return;
        };
        match self.held.iter_mut().find(|(fill, _)| fill == fancy) {
            Some((_, all)) => all.0.extend_from_slice(&path.0),
            None => self.held.push((Rc::clone(fancy), path.clone())),
        }
    }
}

/// A line of text, from its letters.
#[derive(Default)]
struct Line {
    runs: Vec<Run>,
    baseline: f32,
    left: f32,
    right: f32,
    ascent: f32,
    descent: f32,
}

fn lines(marks: Vec<Mark>) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut count = 0;
    for mark in marks {
        let Mark::Glyphs {
            face,
            size,
            x,
            y,
            glyphs,
            text,
            color,
            outline,
            fancy,
        } = mark
        else {
            continue;
        };
        count += glyphs.len();
        if count > MAX_GLYPHS {
            break;
        }
        let width: f32 = glyphs.iter().map(|glyph| glyph.advance * size).sum();
        let same = lines
            .last()
            .is_some_and(|line| (line.baseline - y).abs() < size * 0.5);
        if !same {
            lines.push(Line {
                baseline: y,
                left: f32::INFINITY,
                right: f32::NEG_INFINITY,
                ..Line::default()
            });
        }
        if let Some(line) = lines.last_mut() {
            line.left = line.left.min(x);
            line.right = line.right.max(x + width);
            line.ascent = line.ascent.max(face.ascent * size);
            line.descent = line.descent.max(face.descent * size);
            line.runs.push(Run {
                face,
                size,
                x,
                y,
                glyphs,
                text,
                color,
                outline,
                fancy,
            });
        }
    }
    lines
}

/// Draws laid out text bent to `warp` in the box of `plan`.
pub fn draw(render: &mut Render<'_>, warp: &Warp, laid: Laid, align: Align, plan: &Plan) {
    let usable = |side: f32| side.is_finite() && side > 0.5;
    if !(usable(plan.width) && usable(plan.height)) {
        return;
    }
    let Some(guides) = shape::guides(&warp.name, plan.width, plan.height, warp.adjust) else {
        return;
    };
    let lines = lines(laid.marks);
    render.canvas.save();
    render.canvas.transform(plan.matrix);
    let mut ink = Ink {
        canvas: render.canvas,
        held: Vec::new(),
    };
    match guides {
        Guides::Bands(bands) => {
            for ((top, bottom), group) in bands.iter().zip(dealt(&lines, bands.len())) {
                pour(&mut ink, group, top, bottom);
            }
        }
        Guides::Lines(tracks) => {
            for ((track, below), group) in tracks.iter().zip(dealt(&lines, tracks.len())) {
                let hang = below.then_some(warp.fills);
                walk(&mut ink, group, track, hang, warp.fills, align);
            }
        }
    }
    for (fill, letters) in ink.held {
        let Some(area) = bounds(&letters) else {
            continue;
        };
        render.canvas.save();
        render.canvas.clip(&letters);
        crate::slide::paint_area(render, &fill, area);
        render.canvas.restore();
    }
    render.canvas.restore();
}

/// The box around a path's points.
fn bounds(path: &Path) -> Option<Rect> {
    let points = path.0.iter().flat_map(|segment| match segment {
        Segment::Move(to) | Segment::Line(to) => vec![*to],
        Segment::Curve(a, b, to) => vec![*a, *b, *to],
        Segment::Close => Vec::new(),
    });
    let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for point in points {
        low = [low[0].min(point.x), low[1].min(point.y)];
        high = [high[0].max(point.x), high[1].max(point.y)];
    }
    (low[0] < high[0] && low[1] < high[1]).then(|| Rect {
        x: low[0],
        y: low[1],
        width: high[0] - low[0],
        height: high[1] - low[1],
    })
}

/// The lines in `count` groups, the later ones larger when it does not come
/// out even.
fn dealt<T>(lines: &[T], count: usize) -> Vec<&[T]> {
    let mut rest = lines;
    (0..count)
        .map(|at| {
            let take = if lines.len() <= count {
                rest.len().min(1)
            } else {
                rest.len() / (count - at)
            };
            let (group, after) = rest.split_at(take);
            rest = after;
            group
        })
        .collect()
}

/// Stretches lines to the room between two paths.
fn pour(ink: &mut Ink<'_>, lines: &[Line], top: &Track, bottom: &Track) {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return;
    };
    let left = lines.iter().map(|line| line.left).fold(f32::MAX, f32::min);
    let right = lines.iter().map(|line| line.right).fold(f32::MIN, f32::max);
    let (above, below) = (first.baseline - first.ascent, last.baseline + last.descent);
    let (width, height) = ((right - left).max(0.01), (below - above).max(0.01));
    let (top_length, bottom_length) = (top.length(), bottom.length());
    let bend = |point: Point| {
        let across = (point.x - left) / width;
        let down = (point.y - above) / height;
        let a = top.at(across * top_length).0;
        let b = bottom.at(across * bottom_length).0;
        Point {
            x: a.x + (b.x - a.x) * down,
            y: a.y + (b.y - a.y) * down,
        }
    };
    for run in lines.iter().flat_map(|line| &line.runs) {
        let mut pen = run.x;
        for glyph in &run.glyphs {
            letter(ink, run, glyph, pen, width / 32.0, &bend);
            pen += glyph.advance * run.size;
        }
        let at = |x: f32, y: f32| bend(Point { x, y });
        let middle = (run.x + pen) / 2.0;
        let (foot, head) = (at(middle, run.y), at(middle, run.y - run.size));
        let tall = (foot.x - head.x).hypot(foot.y - head.y);
        unseen(ink.canvas, run, at(run.x, run.y), at(pen, run.y), tall);
    }
}

/// Lets lines follow a path, each letter upright on it, and each line on a
/// way of its own beside the one before. Lines longer than their way are made
/// smaller; `fills` also makes short ones larger. `hang` puts the text below
/// the path, or if true only as far as the last line stands on it.
fn walk(
    ink: &mut Ink<'_>,
    lines: &[Line],
    track: &Track,
    hang: Option<bool>,
    fills: bool,
    align: Align,
) {
    let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
        return;
    };
    let hang = match hang {
        Some(true) => first.baseline - last.baseline,
        Some(false) => first.ascent,
        None => 0.0,
    };
    let most = if fills { f32::MAX } else { 1.0 };
    let drop = |line: &Line| line.baseline - first.baseline + hang;
    let width = |line: &Line| (line.right - line.left).max(0.01);
    let fitting = |scale: f32| {
        let fits = |line: &Line| track.beside(drop(line) * scale).length() / width(line);
        lines.iter().map(fits).fold(most, f32::min)
    };
    // The way of an inner line is shorter the larger the text is.
    let mut scale = lines
        .iter()
        .map(|line| track.length() / width(line))
        .fold(most, f32::min);
    for _ in 0..6 {
        scale = (scale + fitting(scale)) / 2.0;
    }
    if !(scale.is_finite() && scale > 0.0) {
        return;
    }
    for line in lines {
        let way = track.beside(drop(line) * scale);
        let room = way.length() - width(line) * scale;
        let start = match align {
            Align::Center => room / 2.0,
            Align::Right => room,
            _ => 0.0,
        };
        for run in &line.runs {
            let along = |at: f32| start + (at - line.left) * scale;
            let mut pen = run.x;
            for glyph in &run.glyphs {
                let half = glyph.advance * run.size / 2.0;
                let (place, to) = way.at(along(pen + half));
                let turn = Affine([to.x, to.y, -to.y, to.x, place.x, place.y]);
                let put = |point: Point| {
                    turn.apply(Point {
                        x: (point.x - pen - half) * scale,
                        y: (point.y - run.y) * scale,
                    })
                };
                letter(ink, run, glyph, pen, f32::MAX, &put);
                pen += half * 2.0;
            }
            let (from, to) = (way.at(along(run.x)).0, way.at(along(pen)).0);
            unseen(ink.canvas, run, from, to, run.size * scale);
        }
    }
}

/// Puts the text of a run on the line `from` to `to`, `tall` high, unseen.
fn unseen(canvas: &mut Canvas, run: &Run, from: Point, to: Point, tall: f32) {
    let natural: f32 = run
        .glyphs
        .iter()
        .map(|glyph| glyph.advance * run.size)
        .sum();
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx.hypot(dy);
    if !(natural > 0.0 && length > 0.01 && tall > 0.01) {
        return;
    }
    let (across, down) = (length / natural, tall / run.size.max(0.01));
    let (cos, sin) = (dx / length, dy / length);
    canvas.save();
    canvas.transform(Affine([
        cos * across,
        sin * across,
        -sin * down,
        cos * down,
        from.x,
        from.y,
    ]));
    canvas.hidden_glyphs(&run.face, run.size, (0.0, 0.0), &run.glyphs, &run.text);
    canvas.restore();
}

/// Draws one letter whose pen is at `pen`, each point of it moved by `bend`.
/// Straight steps longer than `piece` are cut, so that they can bend.
fn letter(
    ink: &mut Ink<'_>,
    run: &Run,
    glyph: &Glyph,
    pen: f32,
    piece: f32,
    bend: &impl Fn(Point) -> Point,
) {
    let Some(steps) = run.face.outline(glyph.id) else {
        return;
    };
    let slant = if run.face.fake_italic { 0.2126 } else { 0.0 };
    let place = |[x, y]: [f32; 2]| Point {
        x: pen + (glyph.x + x + y * slant) * run.size,
        y: run.y - (glyph.y + y) * run.size,
    };
    let mut segments = Vec::with_capacity(steps.len() * 2);
    let mut at = Point { x: 0.0, y: 0.0 };
    let mut start = at;
    for step in steps {
        match step {
            Step::Move(to) => {
                at = place(to);
                start = at;
                segments.push(Segment::Move(bend(at)));
            }
            Step::Line(to) => {
                let to = place(to);
                straight(&mut segments, at, to, piece, bend);
                at = to;
            }
            Step::Curve(a, b, to) => {
                let to = place(to);
                segments.push(Segment::Curve(bend(place(a)), bend(place(b)), bend(to)));
                at = to;
            }
            Step::Close => {
                straight(&mut segments, at, start, piece, bend);
                at = start;
                segments.push(Segment::Close);
            }
        }
    }
    let path = Path(segments);
    ink.fill(run, &path);
    let bold = run.face.fake_bold.then_some((run.color, run.size / 35.0));
    if let Some((color, width)) = run.outline.or(bold) {
        let stroke = Stroke {
            width,
            paint: Paint::Solid(color),
            cap: Cap::Butt,
            join: Join::Round,
            dash: Vec::new(),
        };
        ink.canvas.stroke(&path, &stroke);
    }
}

fn straight(
    segments: &mut Vec<Segment>,
    from: Point,
    to: Point,
    piece: f32,
    bend: &impl Fn(Point) -> Point,
) {
    let length = (to.x - from.x).hypot(to.y - from.y);
    let count = (length / piece).ceil().clamp(1.0, 32.0) as usize;
    for step in 1..=count {
        let share = step as f32 / count as f32;
        segments.push(Segment::Line(bend(Point {
            x: from.x + (to.x - from.x) * share,
            y: from.y + (to.y - from.y) * share,
        })));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_dealt_to_the_bands_in_order() {
        let sizes = |lines: &[u8], count| -> Vec<usize> {
            dealt(lines, count)
                .iter()
                .map(|group| group.len())
                .collect()
        };
        assert_eq!(sizes(&[1, 2, 3], 1), [3]);
        assert_eq!(sizes(&[1, 2, 3], 2), [1, 2]);
        assert_eq!(sizes(&[1, 2, 3], 3), [1, 1, 1]);
        assert_eq!(sizes(&[1], 3), [1, 0, 0]);
    }

    #[test]
    fn a_shape_and_its_adjustments_are_read() {
        let document = roxmltree::Document::parse(
            r#"<w prst="textWave1"><avLst><gd name="adj1" fmla="val 12500"/><gd name="adj2" fmla="val -5"/></avLst></w>"#,
        )
        .unwrap();
        let warp = Warp::read(document.root_element(), false).unwrap();
        assert_eq!(warp.adjust, [Some(12_500.0), Some(-5.0)]);
        let plain = roxmltree::Document::parse(r#"<w prst="textNoShape"/>"#).unwrap();
        assert!(Warp::read(plain.root_element(), false).is_none());
    }
}
