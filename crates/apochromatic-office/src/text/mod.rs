//! Lays out the text of a shape or a table cell: styles inherited from the
//! layout and master, bullets, wrapping, alignment and both directions.

mod bullets;
pub(crate) mod layout;
pub(crate) mod lines;
mod read;
pub(crate) mod style;
mod warp;

use std::rc::Rc;
use std::sync::Arc;

pub use layout::WrapPiece;

use crate::document::marks::shift_all;
use crate::document::render::equation;
use crate::package::{Node, child, flag, number};
use crate::pdf::GlyphRun;
use crate::slide::{Link, Render};
use crate::types::{Affine, Color, EMU, Paint, Path, Point, Rect, Segment};
use layout::{Flow, Laid, Mark, ParaIn};
use style::{Align, BulletKind, Caps, ParaStyle, RunStyle, Spacing, Underline};

/// Where text sits between the top and bottom of its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Top,
    Middle,
    Bottom,
}

/// Text to lay out, with where its styles come from.
pub struct Body<'a> {
    /// The `p:txBody` or `a:txBody`.
    pub node: Node<'a>,
    /// `a:bodyPr` elements it inherits, most general first, without its own.
    pub properties: Vec<Node<'a>>,
    /// Elements holding `a:lvl1pPr` to `a:lvl9pPr`, most general first,
    /// without the body's own `a:lstStyle`.
    pub lists: Vec<Node<'a>>,
    /// From the shape's or table's style, under everything in `lists` that
    /// the shape states itself.
    pub color: Option<Color>,
    pub typeface: Option<String>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    /// The size where nothing states one, in points.
    pub size: f32,
    /// Left, top, right and bottom insets in points, for table cells.
    /// Replaces what `a:bodyPr` says.
    pub insets: Option<[f32; 4]>,
    /// Replaces the anchor `a:bodyPr` says.
    pub anchor: Option<Anchor>,
}

/// How `vert` turns text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Horizontal,
    Clockwise,
    Counterclockwise,
    Stacked,
}

/// What `a:bodyPr` says, with what it leaves open filled in.
#[derive(Debug, Clone)]
struct Props {
    insets: [f32; 4],
    anchor: Anchor,
    center: bool,
    wrap: bool,
    direction: Direction,
    columns: u32,
    gap: f32,
    rotation: f32,
    scale: f32,
    reduction: f32,
    edge_spacing: bool,
    /// The shape of WordArt.
    warp: Option<Arc<warp::Warp>>,
}

impl Props {
    fn read(body: &Body<'_>) -> Self {
        let mut props = Self {
            insets: [7.2, 3.6, 7.2, 3.6],
            anchor: Anchor::Top,
            center: false,
            wrap: true,
            direction: Direction::Horizontal,
            columns: 1,
            gap: 0.0,
            rotation: 0.0,
            scale: 1.0,
            reduction: 0.0,
            edge_spacing: false,
            warp: None,
        };
        let own = child(body.node, "bodyPr");
        for node in body.properties.iter().copied().chain(own) {
            props.apply(node);
        }
        if let Some(insets) = body.insets {
            props.insets = insets;
        }
        if let Some(anchor) = body.anchor {
            props.anchor = anchor;
        }
        props
    }

    fn apply(&mut self, node: Node<'_>) {
        for (slot, name) in self.insets.iter_mut().zip(["lIns", "tIns", "rIns", "bIns"]) {
            if let Some(value) = number(node, name) {
                *slot = value / EMU;
            }
        }
        match node.attribute("anchor") {
            Some("t") => self.anchor = Anchor::Top,
            Some("ctr" | "dist" | "just") => self.anchor = Anchor::Middle,
            Some("b") => self.anchor = Anchor::Bottom,
            _ => {}
        }
        self.edge_spacing = flag(node, "spcFirstLastPara").unwrap_or(self.edge_spacing);
        self.center = flag(node, "anchorCtr").unwrap_or(self.center);
        if let Some(wrap) = node.attribute("wrap") {
            self.wrap = wrap != "none";
        }
        match node.attribute("vert") {
            Some("horz") => self.direction = Direction::Horizontal,
            Some("vert" | "eaVert" | "mongolianVert") => self.direction = Direction::Clockwise,
            Some("vert270") => self.direction = Direction::Counterclockwise,
            Some("wordArtVert" | "wordArtVertRtl") => self.direction = Direction::Stacked,
            _ => {}
        }
        if let Some(count) = number(node, "numCol") {
            self.columns = count.clamp(1.0, 16.0) as u32;
        }
        if let Some(gap) = number(node, "spcCol") {
            self.gap = gap / EMU;
        }
        if let Some(rotation) = number(node, "rot") {
            self.rotation = rotation / 60_000.0;
        }
        if let Some(preset) = child(node, "prstTxWarp") {
            let old = flag(node, "fromWordArt") == Some(true);
            self.warp = warp::Warp::read(preset, old).map(Arc::new);
        }
        if let Some(fit) = child(node, "normAutofit") {
            self.scale = number(fit, "fontScale").map_or(1.0, |v| (v / 100_000.0).clamp(0.05, 1.0));
            self.reduction =
                number(fit, "lnSpcReduction").map_or(0.0, |v| (v / 100_000.0).clamp(0.0, 0.8));
        } else if child(node, "noAutofit").is_some() || child(node, "spAutoFit").is_some() {
            self.scale = 1.0;
            self.reduction = 0.0;
        }
    }

    /// `width` is that of the text's area.
    fn settings(&self, width: f32) -> read::Settings {
        let columns = self.columns.max(1) as f32;
        read::Settings {
            width: if self.wrap {
                (width - (columns - 1.0) * self.gap) / columns
            } else {
                f32::INFINITY
            },
            scale: self.scale,
            reduction: self.reduction,
            stacked: self.direction == Direction::Stacked,
        }
    }
}

/// Where the text area sits and how its own coordinates map onto the page.
struct Plan {
    width: f32,
    height: f32,
    /// From the text area's coordinates to the page's, before the text is
    /// moved for its anchor.
    matrix: Affine,
}

fn plan(props: &Props, area: Rect) -> Plan {
    let [left, top, right, bottom] = props.insets;
    let inner = Rect {
        x: area.x + left,
        y: area.y + top,
        width: (area.width - left - right).max(0.0),
        height: (area.height - top - bottom).max(0.0),
    };
    let (width, height, matrix) = match props.direction {
        Direction::Clockwise => (
            inner.height,
            inner.width,
            Affine([0.0, 1.0, -1.0, 0.0, inner.x + inner.width, inner.y]),
        ),
        Direction::Counterclockwise => (
            inner.height,
            inner.width,
            Affine([0.0, -1.0, 1.0, 0.0, inner.x, inner.y + inner.height]),
        ),
        _ => (
            inner.width,
            inner.height,
            Affine::translate(inner.x, inner.y),
        ),
    };
    let matrix = if props.rotation.abs() > 0.001 {
        let center = Point {
            x: area.x + area.width / 2.0,
            y: area.y + area.height / 2.0,
        };
        matrix
            .then(Affine::translate(-center.x, -center.y))
            .then(Affine::rotate(props.rotation))
            .then(Affine::translate(center.x, center.y))
    } else {
        matrix
    };
    Plan {
        width,
        height,
        matrix,
    }
}

fn flow(props: &Props, plan: &Plan, emit: bool) -> Flow {
    Flow {
        width: plan.width,
        height: plan.height,
        wrap: props.wrap,
        columns: props.columns,
        gap: props.gap,
        stacked: props.direction == Direction::Stacked,
        edge_spacing: props.edge_spacing,
        emit,
    }
}

/// Draws `body` in `area`, the shape's text rectangle, before insets.
pub fn draw(render: &mut Render<'_>, body: &Body<'_>, area: Rect) {
    let props = Props::read(body);
    let plan = plan(&props, area);
    let paragraphs = read::paragraphs(render, body, &props.settings(plan.width));
    if paragraphs.is_empty() {
        return;
    }
    if let Some(warp) = &props.warp {
        // Warped text is stretched to its box and never wraps.
        let flow = Flow {
            wrap: false,
            columns: 1,
            ..flow(&props, &plan, true)
        };
        let laid = layout::run(render, &paragraphs, &flow);
        let align = paragraphs[0].style.align;
        warp::draw(render, warp, laid, align, &plan);
        return;
    }
    let laid = layout::run(render, &paragraphs, &flow(&props, &plan, true));
    let shift_y = if props.columns > 1 {
        0.0
    } else {
        anchor_shift(props.anchor, plan.height, laid.height)
    };
    let shift_x = if props.center {
        (plan.width - (laid.right - laid.left)) / 2.0 - laid.left
    } else {
        0.0
    };
    let matrix = Affine::translate(shift_x, shift_y).then(plan.matrix);
    paint(render, laid, matrix);
}

/// How far down text `text` tall moves in a box `room` tall.
fn anchor_shift(anchor: Anchor, room: f32, text: f32) -> f32 {
    match anchor {
        Anchor::Top => 0.0,
        Anchor::Middle => (room - text) / 2.0,
        Anchor::Bottom => room - text,
    }
}

pub(crate) fn paint(render: &mut Render<'_>, laid: Laid, matrix: Affine) {
    let plain = matrix.0[..4] == [1.0, 0.0, 0.0, 1.0];
    let (dx, dy) = if plain {
        (matrix.0[4], matrix.0[5])
    } else {
        (0.0, 0.0)
    };
    if !plain {
        render.canvas.save();
        render.canvas.transform(matrix);
    }
    let mut marks = laid.marks.into_iter().peekable();
    while let Some(mark) = marks.next() {
        match mark {
            Mark::Glyphs {
                fancy: Some(ref fill),
                ref y,
                ..
            } => {
                let (fill, line) = (Rc::clone(fill), *y);
                let mut runs = vec![mark];
                while let Some(more) = marks.next_if(|next| same_line(next, &fill, line)) {
                    runs.push(more);
                }
                paint_letters(render, &runs, &fill, (dx, dy));
            }
            Mark::Glyphs {
                face,
                size,
                x,
                y,
                glyphs,
                text,
                color,
                outline,
                ..
            } => draw_glyphs(
                render,
                &face,
                size,
                (x + dx, y + dy),
                &glyphs,
                &text,
                color,
                outline,
            ),
            Mark::Picture { rect, id, color } => {
                let rect = Rect {
                    x: rect.x + dx,
                    y: rect.y + dy,
                    ..rect
                };
                draw_bullet_picture(render, &id, rect, color);
            }
            Mark::Fill { rect, color } => {
                let rect = Rect {
                    x: rect.x + dx,
                    y: rect.y + dy,
                    ..rect
                };
                render
                    .canvas
                    .fill(&Path::rect(rect), &Paint::Solid(color), false);
            }
            Mark::Equation(mut items) => {
                shift_all(&mut items, dx, dy);
                equation(render.canvas, &items);
            }
            Mark::Link { rect, target } => {
                let area = bounds(matrix, rect);
                render.links.push(Link { area, target });
            }
        }
    }
    if !plain {
        render.canvas.restore();
    }
}

/// Whether `mark` is letters on the line at `line` with the same fill, so
/// that the fill runs on over them.
fn same_line(mark: &Mark, fill: &Rc<str>, line: f32) -> bool {
    matches!(mark, Mark::Glyphs { fancy: Some(other), y, .. } if other == fill && *y == line)
}

/// Paints `fill` once over all the letters of `marks`, seen through them.
fn paint_letters(render: &mut Render<'_>, marks: &[Mark], fill: &str, (dx, dy): (f32, f32)) {
    let mut runs = Vec::new();
    let mut line = None;
    let mut area: Option<[f32; 4]> = None;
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
            ..
        } = mark
        else {
            continue;
        };
        let (x, y) = (x + dx, y + dy);
        let width: f32 = glyphs.iter().map(|glyph| glyph.advance * size).sum();
        let own = [
            x,
            y - face.ascent * size,
            x + width,
            y + face.descent * size,
        ];
        area = Some(area.map_or(own, |all| {
            [
                all[0].min(own[0]),
                all[1].min(own[1]),
                all[2].max(own[2]),
                all[3].max(own[3]),
            ]
        }));
        line = line
            .or(*outline)
            .or(face.fake_bold.then_some((*color, size / 35.0)));
        runs.push(GlyphRun {
            face,
            size: *size,
            x,
            y,
            glyphs,
            text,
        });
    }
    let Some([left, top, right, bottom]) = area else {
        return;
    };
    let area = Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    };
    render.canvas.save();
    render.canvas.clip_glyphs(&runs, line);
    crate::slide::paint_area(render, fill, area);
    render.canvas.restore();
}

/// Draws letters, with an outline if the run has one.
#[allow(clippy::too_many_arguments)]
fn draw_glyphs(
    render: &mut Render<'_>,
    face: &std::sync::Arc<apochromatic_fonts::Face>,
    size: f32,
    at: (f32, f32),
    glyphs: &[apochromatic_fonts::Glyph],
    text: &str,
    color: Color,
    outline: Option<(Color, f32)>,
) {
    match outline {
        Some((line, width)) => {
            let fill = (color.alpha > 0.0).then_some(color);
            render
                .canvas
                .outlined_glyphs(face, size, at.0, at.1, glyphs, text, fill, line, width);
        }
        None if color.alpha > 0.0 => {
            render
                .canvas
                .glyphs(face, size, at.0, at.1, glyphs, text, color);
        }
        None => {}
    }
}

/// Draws a picture bullet, or a dot where the picture cannot be found.
fn draw_bullet_picture(render: &mut Render<'_>, id: &str, rect: Rect, color: Color) {
    if let Some(picture) = render.picture_by_id(id)
        && picture.width > 0
        && picture.height > 0
    {
        let ratio = picture.width as f32 / picture.height as f32;
        let (width, height) = if ratio >= 1.0 {
            (rect.width, rect.width / ratio)
        } else {
            (rect.height * ratio, rect.height)
        };
        let into = Rect {
            x: rect.x,
            y: rect.y + (rect.height - height) / 2.0,
            width,
            height,
        };
        render.canvas.picture(picture, into, 1.0);
        return;
    }
    let radius = rect.width.min(rect.height) * 0.2;
    let (cx, cy) = (rect.x + rect.width / 2.0, rect.y + rect.height * 0.55);
    render
        .canvas
        .fill(&dot(cx, cy, radius), &Paint::Solid(color), false);
}

/// A circle as four curves.
fn dot(cx: f32, cy: f32, r: f32) -> Path {
    const K: f32 = 0.552_284_8;
    let at = |x, y| Point {
        x: cx + x * r,
        y: cy + y * r,
    };
    Path(vec![
        Segment::Move(at(1.0, 0.0)),
        Segment::Curve(at(1.0, K), at(K, 1.0), at(0.0, 1.0)),
        Segment::Curve(at(-K, 1.0), at(-1.0, K), at(-1.0, 0.0)),
        Segment::Curve(at(-1.0, -K), at(-K, -1.0), at(0.0, -1.0)),
        Segment::Curve(at(K, -1.0), at(1.0, -K), at(1.0, 0.0)),
        Segment::Close,
    ])
}

/// The box around `rect` once `matrix` has moved it.
fn bounds(matrix: Affine, rect: Rect) -> Rect {
    let corners = [
        (rect.x, rect.y),
        (rect.x + rect.width, rect.y),
        (rect.x, rect.y + rect.height),
        (rect.x + rect.width, rect.y + rect.height),
    ]
    .map(|(x, y)| matrix.apply(Point { x, y }));
    let low = |value: fn(&Point) -> f32| corners.iter().map(value).fold(f32::INFINITY, f32::min);
    let high =
        |value: fn(&Point) -> f32| corners.iter().map(value).fold(f32::NEG_INFINITY, f32::max);
    Rect {
        x: low(|p| p.x),
        y: low(|p| p.y),
        width: high(|p| p.x) - low(|p| p.x),
        height: high(|p| p.y) - low(|p| p.y),
    }
}

/// How tall `body` is at `width`, with its insets, for a table row.
pub fn height(render: &Render<'_>, body: &Body<'_>, width: f32) -> f32 {
    let props = Props::read(body);
    let [left, top, right, bottom] = props.insets;
    let inner = (width - left - right).max(0.0);
    let paragraphs = read::paragraphs(render, body, &props.settings(inner));
    if paragraphs.is_empty() {
        return top + bottom;
    }
    let inner = Flow {
        width: inner,
        height: f32::INFINITY,
        wrap: props.wrap,
        columns: 1,
        gap: 0.0,
        stacked: false,
        edge_spacing: props.edge_spacing,
        emit: false,
    };
    layout::run(render, &paragraphs, &inner).height + top + bottom
}

/// The pieces of every paragraph of `body`, by its line breaks.
pub fn pieces(render: &Render<'_>, body: &Body<'_>) -> Vec<Vec<Vec<WrapPiece>>> {
    let props = Props::read(body);
    read::paragraphs(render, body, &props.settings(f32::INFINITY))
        .iter()
        .map(|paragraph| layout::pieces(render, paragraph))
        .collect()
}

/// One line of plain text, as a paragraph.
fn line_of(text: &str, typeface: &str, size: f32, bold: bool, color: Color) -> ParaIn {
    let style = RunStyle {
        size,
        bold,
        italic: false,
        underline: Underline::None,
        strike: false,
        caps: Caps::None,
        baseline: 0.0,
        spacing: 0.0,
        latin: Some(typeface.into()),
        ea: None,
        cs: None,
        sym: None,
        color,
        visible: true,
        highlight: None,
        link: None,
        fancy: None,
        outline: None,
    };
    let paragraph = style::ParaProps::default().resolve(0.0);
    ParaIn {
        text: text.replace('\n', " "),
        spans: vec![(0, text.len(), 0)],
        styles: vec![style],
        style: ParaStyle {
            align: Align::Left,
            bullet: BulletKind::None,
            line: Spacing::Percent(1.0),
            ..paragraph
        },
        level: 0,
        end_style: 0,
        objects: Vec::new(),
        equations: Vec::new(),
        exact: false,
    }
}

fn label_flow() -> Flow {
    Flow {
        width: f32::INFINITY,
        height: f32::INFINITY,
        wrap: false,
        columns: 1,
        gap: 0.0,
        stacked: false,
        edge_spacing: false,
        emit: true,
    }
}

/// Draws one line of `text`, for chart labels. `anchor` is 0 to put `x` at
/// its start, 0.5 at its middle and 1 at its end; `y` is the baseline.
#[allow(clippy::too_many_arguments)]
pub fn label(
    render: &mut Render<'_>,
    text: &str,
    typeface: &str,
    size: f32,
    bold: bool,
    color: Color,
    x: f32,
    y: f32,
    anchor: f32,
) {
    if text.is_empty() {
        return;
    }
    let paragraph = line_of(text, typeface, size, bold, color);
    let laid = layout::run(render, &[paragraph], &label_flow());
    let width = laid.right - laid.left;
    let matrix = Affine::translate(x - laid.left - width * anchor, y - laid.baseline);
    paint(render, laid, matrix);
}

/// How wide `label` draws `text`.
pub fn label_width(render: &Render<'_>, text: &str, typeface: &str, size: f32, bold: bool) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let paragraph = line_of(text, typeface, size, bold, Color::BLACK);
    let mut flow = label_flow();
    flow.emit = false;
    let laid = layout::run(render, &[paragraph], &flow);
    laid.right - laid.left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(xml: &str) -> Props {
        let doc = roxmltree::Document::parse(xml).unwrap();
        let body = Body {
            node: doc.root_element(),
            properties: Vec::new(),
            lists: Vec::new(),
            color: None,
            typeface: None,
            bold: None,
            italic: None,
            size: 18.0,
            insets: None,
            anchor: None,
        };
        Props::read(&body)
    }

    #[test]
    fn the_edge_spacing_flag_defaults_off() {
        let off = read(r#"<txBody><bodyPr anchor="ctr"/></txBody>"#);
        assert!(!off.edge_spacing);
        let off = read(r#"<txBody><bodyPr spcFirstLastPara="0"/></txBody>"#);
        assert!(!off.edge_spacing);
        let on = read(r#"<txBody><bodyPr spcFirstLastPara="1"/></txBody>"#);
        assert!(on.edge_spacing);
    }

    #[test]
    fn anchors_place_the_text_height_that_layout_reports() {
        // Ten points of text; with the flag off a trailing 4 points of
        // spacing is not part of it, so the centre is the text's own.
        let text = 10.0;
        assert_eq!(anchor_shift(Anchor::Top, 50.0, text), 0.0);
        assert_eq!(anchor_shift(Anchor::Middle, 50.0, text), 20.0);
        assert_eq!(anchor_shift(Anchor::Bottom, 50.0, text), 40.0);
        let counted = text + 4.0;
        assert_eq!(anchor_shift(Anchor::Middle, 50.0, counted), 18.0);
        assert_eq!(anchor_shift(Anchor::Bottom, 50.0, counted), 36.0);
    }
}
