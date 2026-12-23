//! Turns styled paragraphs into lines of glyphs: items of one style, face
//! and direction are shaped once, broken over their clusters and placed.

pub mod set;

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use apochromatic_fonts::{Face, Glyph, Style};
use unicode_bidi::{Level, ParagraphBidiInfo};

use super::bullets::{self, Counters};
use super::lines::{self, Span, Tabs, Unit};
use super::style::{
    Align, BulletKind, BulletSize, Caps, HyperRef, ParaStyle, RunStyle, Spacing, Underline,
};
use crate::document::marks::{self as equation, shift_all};
use crate::document::math;
use crate::package::Related;
use crate::slide::{Render, Target};
use crate::types::{Color, Rect};

/// Starts the action of a link that holds its address itself.
pub const ADDRESS: &str = "address:";

/// A paragraph with its styles settled.
pub struct ParaIn {
    /// Its text; a line break is a `\n`.
    pub text: String,
    /// Byte ranges of `text` and the index of their style in `styles`.
    pub spans: Vec<(usize, usize, usize)>,
    pub styles: Vec<RunStyle>,
    pub style: ParaStyle,
    pub level: usize,
    /// The style of an empty line.
    pub end_style: usize,
    /// Objects that stand in the text like letters: where, in bytes, and how
    /// wide and tall. In order.
    pub objects: Vec<(usize, f32, f32)>,
    /// Equations that stand in the text like letters: where, in bytes. In
    /// order.
    pub equations: Vec<(usize, math::Set)>,
    /// Letters are as wide as the font says, not on PowerPoint's grid.
    pub exact: bool,
}

/// The room text flows into.
pub struct Flow {
    pub width: f32,
    pub height: f32,
    pub wrap: bool,
    pub columns: u32,
    pub gap: f32,
    /// One character to a line.
    pub stacked: bool,
    /// Space before the first paragraph and after the last counts
    /// (`spcFirstLastPara`).
    pub edge_spacing: bool,
    /// Whether to make marks; heights alone are cheaper.
    pub emit: bool,
}

/// Something to draw, from the top left of the text area.
pub enum Mark {
    Glyphs {
        face: Arc<Face>,
        size: f32,
        x: f32,
        y: f32,
        glyphs: Vec<Glyph>,
        text: String,
        color: Color,
        /// A gradient, pattern or picture in place of the color, as its XML.
        fancy: Option<Rc<str>>,
        /// Color and width of an outline around the letters.
        outline: Option<(Color, f32)>,
    },
    /// A picture bullet by the id of its relationship, with a dot to draw
    /// in `color` where the picture cannot be found.
    Picture {
        rect: Rect,
        id: String,
        color: Color,
    },
    Fill {
        rect: Rect,
        color: Color,
    },
    Equation(Vec<equation::Item>),
    Link {
        rect: Rect,
        target: Target,
    },
}

pub struct Laid {
    pub marks: Vec<Mark>,
    pub height: f32,
    /// Horizontal extent of the lines.
    pub left: f32,
    pub right: f32,
    /// Where the first baseline is.
    pub baseline: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Latin = 0,
    East = 1,
    Complex = 2,
    Symbol = 3,
}

fn kind_of(character: char, style: &RunStyle) -> Kind {
    let code = u32::from(character);
    if style.sym.is_some() && (0xF000..=0xF0FF).contains(&code) {
        Kind::Symbol
    } else if matches!(code, 0x1100..=0x11FF | 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
    {
        Kind::East
    } else if matches!(code, 0x0590..=0x0DFF | 0x0E00..=0x0EFF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
    {
        Kind::Complex
    } else {
        Kind::Latin
    }
}

/// Characters that take the face of the text before them.
fn sticky(character: char) -> bool {
    (character.is_whitespace() && character != '\t')
        || matches!(u32::from(character), 0x0300..=0x036F | 0x200B..=0x200F | 0xFE00..=0xFE0F)
}

/// Upper case, when that is one character of the same length, so clusters
/// still point into the original text.
fn upper(character: char) -> char {
    let mut mapped = character.to_uppercase();
    match (mapped.next(), mapped.next()) {
        (Some(one), None) if one.len_utf8() == character.len_utf8() => one,
        _ => character,
    }
}

fn effective_size(style: &RunStyle, small: bool) -> f32 {
    let mut size = style.size;
    if style.baseline != 0.0 {
        size *= 2.0 / 3.0;
    }
    if small {
        size *= 0.8;
    }
    size
}

/// Faces by style and script, found when first needed. The lookups are kept
/// for one layout, so a family or a character is asked about once.
#[derive(Default)]
struct Faces {
    cache: Vec<[Option<Arc<Face>>; 4]>,
    /// By family, then bold and italic.
    named: HashMap<String, [Option<Arc<Face>>; 4]>,
    /// What shows a character, by the face asked first.
    covering: HashMap<(u64, char), Arc<Face>>,
}

impl Faces {
    /// Starts a paragraph with `styles` styles.
    fn reset(&mut self, styles: usize) {
        self.cache.clear();
        self.cache.resize(styles, [None, None, None, None]);
    }

    /// A face that shows `character`, `primary` if it can.
    fn covering(&mut self, render: &Render<'_>, character: char, primary: Arc<Face>) -> Arc<Face> {
        let key = (primary.id, character);
        if let Some(face) = self.covering.get(&key) {
            return face.clone();
        }
        let face = if primary.has(character) {
            primary
        } else {
            render.fonts.with_character(character, &primary)
        };
        self.covering.insert(key, face.clone());
        face
    }

    fn get(
        &mut self,
        render: &Render<'_>,
        style: &RunStyle,
        index: usize,
        kind: Kind,
    ) -> Arc<Face> {
        if let Some(face) = self
            .cache
            .get(index)
            .and_then(|row| row[kind as usize].as_ref())
        {
            return face.clone();
        }
        let name = match kind {
            Kind::Latin => style.latin.as_deref(),
            Kind::East => style.ea.as_deref().or(Some("+mn-ea")),
            Kind::Complex => style.cs.as_deref().or(Some("+mn-cs")),
            Kind::Symbol => style.sym.as_deref().or(style.latin.as_deref()),
        };
        let palette = &render.palette;
        let mut family = palette.typeface(name.unwrap_or("+mn-lt"));
        if family.is_empty() {
            family = palette.typeface("+mn-lt");
        }
        let slot = usize::from(style.bold) | usize::from(style.italic) << 1;
        let known = self.named.get(family).and_then(|row| row[slot].clone());
        let face = known.unwrap_or_else(|| {
            let face = render.fonts.face(
                family,
                Style {
                    bold: style.bold,
                    italic: style.italic,
                },
            );
            self.named.entry(family.to_string()).or_default()[slot] = Some(face.clone());
            face
        });
        if let Some(row) = self.cache.get_mut(index) {
            row[kind as usize] = Some(face.clone());
        }
        face
    }
}

/// What shaping one item gave, and where it sits in the segment.
struct Item {
    start: usize,
    style: usize,
    level: u8,
    size: f32,
    face: Option<Arc<Face>>,
    glyphs: Vec<Glyph>,
    /// Which of the paragraph's equations it is.
    equation: Option<usize>,
}

/// A cluster of an item.
struct Info {
    item: usize,
    glyphs: Range<usize>,
    start: usize,
    end: usize,
}

/// Glyphs that stand for the same characters.
#[derive(Debug, PartialEq, Eq)]
pub struct Cluster {
    pub glyphs: Range<usize>,
    pub start: usize,
    pub end: usize,
}

/// Groups shaped glyphs into clusters, in the order of the text.
pub fn clusters(glyphs: &[Glyph], length: usize, right_to_left: bool) -> Vec<Cluster> {
    let mut groups: Vec<(Range<usize>, usize)> = Vec::new();
    for (index, glyph) in glyphs.iter().enumerate() {
        let start = (glyph.cluster as usize).min(length);
        match groups.last_mut() {
            Some((range, cluster)) if *cluster == start => range.end = index + 1,
            _ => groups.push((index..index + 1, start)),
        }
    }
    let mut out: Vec<Cluster> = groups
        .iter()
        .enumerate()
        .map(|(index, (range, start))| {
            let end = if right_to_left {
                index
                    .checked_sub(1)
                    .map_or(length, |before| groups[before].1)
            } else {
                groups.get(index + 1).map_or(length, |after| after.1)
            };
            Cluster {
                glyphs: range.clone(),
                start: *start,
                end: end.max(*start),
            }
        })
        .collect();
    if right_to_left {
        out.reverse();
    }
    out
}

struct Segment<'a> {
    text: &'a str,
    items: Vec<Item>,
    units: Vec<Unit>,
    infos: Vec<Info>,
}

/// The characters of an item being collected.
struct Open {
    start: usize,
    text: String,
    style: usize,
    level: u8,
    small: bool,
    face: Arc<Face>,
}

struct Builder<'b, 'd, 'a> {
    render: &'b Render<'d>,
    para: &'a ParaIn,
    faces: &'b mut Faces,
    segment: Segment<'a>,
}

impl Builder<'_, '_, '_> {
    fn close(&mut self, open: Open) {
        let style = &self.para.styles[open.style];
        let size = effective_size(style, open.small);
        let rtl = open.level % 2 == 1;
        let mut glyphs = open.face.shape(&open.text, rtl);
        for glyph in glyphs.iter_mut().filter(|glyph| glyph.advance > 0.0) {
            let advance = glyph.advance + style.spacing / size;
            glyph.advance = if self.para.exact {
                advance
            } else {
                on_grid(advance, size)
            };
        }
        let item = self.segment.items.len();
        for cluster in clusters(&glyphs, open.text.len(), rtl) {
            let first = open
                .text
                .get(cluster.start..)
                .and_then(|rest| rest.chars().next());
            let width = glyphs[cluster.glyphs.clone()]
                .iter()
                .map(|glyph| glyph.advance)
                .sum::<f32>()
                * size;
            self.segment.units.push(Unit {
                width: if width.is_finite() { width } else { 0.0 },
                hang: first.is_some_and(|c| c.is_whitespace() && c != '\u{a0}'),
                tab: false,
                allow_break: false,
            });
            self.segment.infos.push(Info {
                item,
                glyphs: cluster.glyphs,
                start: open.start + cluster.start,
                end: open.start + cluster.end,
            });
        }
        self.segment.items.push(Item {
            start: open.start,
            style: open.style,
            level: open.level,
            size,
            face: Some(open.face),
            glyphs,
            equation: None,
        });
    }

    /// A tab, or an object `width` wide.
    fn tab(&mut self, at: Range<usize>, style: usize, level: u8, width: Option<f32>) {
        self.thing(at, style, level, width, None);
    }

    fn thing(
        &mut self,
        at: Range<usize>,
        style: usize,
        level: u8,
        width: Option<f32>,
        equation: Option<usize>,
    ) {
        let item = self.segment.items.len();
        self.segment.items.push(Item {
            start: at.start,
            style,
            level,
            size: self.para.styles[style].size,
            face: None,
            glyphs: Vec::new(),
            equation,
        });
        self.segment.units.push(Unit {
            width: width.unwrap_or(0.0),
            hang: false,
            tab: width.is_none(),
            allow_break: false,
        });
        self.segment.infos.push(Info {
            item,
            glyphs: 0..0,
            start: at.start,
            end: at.end,
        });
    }

    fn face_for(&mut self, character: char, style: usize) -> Arc<Face> {
        let run = &self.para.styles[style];
        let primary = self
            .faces
            .get(self.render, run, style, kind_of(character, run));
        self.faces.covering(self.render, character, primary)
    }
}

/// Bidi levels of the characters of `text`, by byte, when they are not all
/// the paragraph's own.
fn levels(text: &str, rtl: bool) -> Option<Vec<Level>> {
    let needs = rtl || text.chars().any(|c| u32::from(c) >= 0x0590);
    if !needs {
        return None;
    }
    let base = if rtl { Level::rtl() } else { Level::ltr() };
    Some(ParagraphBidiInfo::new(text, Some(base)).levels)
}

fn items<'a>(
    render: &Render<'_>,
    para: &'a ParaIn,
    faces: &mut Faces,
    range: Range<usize>,
) -> Segment<'a> {
    let text = &para.text[range.clone()];
    let mut builder = Builder {
        render,
        para,
        faces,
        segment: Segment {
            text,
            items: Vec::new(),
            units: Vec::new(),
            infos: Vec::new(),
        },
    };
    let bidi = levels(text, para.style.rtl);
    let base_level = u8::from(para.style.rtl);
    let mut span = para.spans.partition_point(|span| span.1 <= range.start);
    let mut open: Option<Open> = None;
    for (offset, character) in text.char_indices() {
        let absolute = range.start + offset;
        while para.spans.get(span).is_some_and(|s| s.1 <= absolute) {
            span += 1;
        }
        let style = para.spans.get(span).map_or(para.end_style, |s| s.2);
        let level = bidi
            .as_ref()
            .and_then(|levels| levels.get(offset))
            .map_or(base_level, Level::number);
        let object = para
            .objects
            .binary_search_by_key(&absolute, |object| object.0)
            .ok()
            .map(|index| para.objects[index].1);
        let equation = para
            .equations
            .binary_search_by_key(&absolute, |equation| equation.0)
            .ok();
        if let Some(index) = equation {
            if let Some(done) = open.take() {
                builder.close(done);
            }
            let range = offset..offset + character.len_utf8();
            let width = para.equations[index].1.width;
            builder.thing(range, style, level, Some(width), equation);
            continue;
        }
        if character == '\t' || object.is_some() {
            if let Some(done) = open.take() {
                builder.close(done);
            }
            let range = offset..offset + character.len_utf8();
            builder.tab(range, style, level, object);
            continue;
        }
        let run = &para.styles[style];
        let small = run.caps == Caps::Small && character.is_lowercase();
        let same = open
            .as_ref()
            .is_some_and(|o| o.style == style && o.level == level && o.small == small);
        let face = match &open {
            Some(o) if same && sticky(character) => o.face.clone(),
            _ => builder.face_for(character, style),
        };
        if same && open.as_ref().is_some_and(|o| o.face.id == face.id) {
            if let Some(o) = open.as_mut() {
                o.text.push(mapped(character, run, small));
            }
            continue;
        }
        if let Some(done) = open.take() {
            builder.close(done);
        }
        open = Some(Open {
            start: offset,
            text: mapped(character, run, small).to_string(),
            style,
            level,
            small,
            face,
        });
    }
    if let Some(done) = open.take() {
        builder.close(done);
    }
    let mut segment = builder.segment;
    mark_breaks(&mut segment);
    segment
}

fn mapped(character: char, style: &RunStyle, small: bool) -> char {
    if style.caps == Caps::All || small {
        upper(character)
    } else {
        character
    }
}

fn mark_breaks(segment: &mut Segment<'_>) {
    let mut opportunities = unicode_linebreak::linebreaks(segment.text).map(|(at, _)| at);
    let mut next = opportunities.next();
    for (unit, info) in segment.units.iter_mut().zip(&segment.infos) {
        while next.is_some_and(|at| at < info.end) {
            next = opportunities.next();
        }
        unit.allow_break = next == Some(info.end);
    }
}

/// A bullet ready to draw.
struct Bullet {
    face: Arc<Face>,
    size: f32,
    glyphs: Vec<Glyph>,
    text: String,
    color: Color,
    width: f32,
    /// The relationship id of a picture to draw instead of the glyphs.
    picture: Option<String>,
}

struct Geometry {
    /// Where lines may start and end, for aligning: first line, then others.
    first: Span,
    rest: Span,
    /// The same for breaking.
    first_break: Span,
    rest_break: Span,
    tabs: Tabs,
    bullet_x: f32,
}

struct State {
    marks: Vec<Mark>,
    y: f32,
    column: u32,
    max_y: f32,
    left: f32,
    right: f32,
    baseline: Option<f32>,
    counters: Counters,
    faces: Faces,
}

pub fn run(render: &Render<'_>, paras: &[ParaIn], flow: &Flow) -> Laid {
    let mut state = State {
        marks: Vec::new(),
        y: 0.0,
        column: 0,
        max_y: 0.0,
        left: f32::INFINITY,
        right: f32::NEG_INFINITY,
        baseline: None,
        counters: Counters::default(),
        faces: Faces::default(),
    };
    for (index, para) in paras.iter().enumerate() {
        let last = index + 1 == paras.len();
        Layouter { render, flow }.paragraph(para, &mut state, index == 0, last);
    }
    state.max_y = state.max_y.max(state.y);
    Laid {
        marks: state.marks,
        height: state.max_y,
        left: if state.left.is_finite() {
            state.left
        } else {
            0.0
        },
        right: if state.right.is_finite() {
            state.right
        } else {
            0.0
        },
        baseline: state.baseline.unwrap_or(0.0),
    }
}

/// A piece of a paragraph that wraps as one, for callers that try many sizes.
#[derive(Debug, Clone, Copy)]
pub struct WrapPiece {
    /// In points at `size`.
    pub width: f32,
    pub size: f32,
    /// A space, which may hang past the end of a line.
    pub hang: bool,
    pub allow_break: bool,
}

/// The pieces of each stretch of a paragraph between its line breaks.
pub fn pieces(render: &Render<'_>, para: &ParaIn) -> Vec<Vec<WrapPiece>> {
    let mut faces = Faces::default();
    faces.reset(para.styles.len());
    let mut start = 0;
    let mut out = Vec::new();
    for part in para.text.split('\n') {
        let segment = items(render, para, &mut faces, start..start + part.len());
        start += part.len() + 1;
        out.push(
            segment
                .units
                .iter()
                .zip(&segment.infos)
                .map(|(unit, info)| WrapPiece {
                    width: unit.width,
                    size: segment.items.get(info.item).map_or(0.0, |item| item.size),
                    hang: unit.hang,
                    allow_break: unit.allow_break,
                })
                .collect(),
        );
    }
    out
}

struct Layouter<'a, 'd> {
    render: &'a Render<'d>,
    flow: &'a Flow,
}

fn amount(spacing: Spacing, size: f32) -> f32 {
    match spacing {
        Spacing::Percent(share) => share * size,
        Spacing::Points(points) => points,
    }
}

/// Space before a paragraph; the first one has none unless the body asks.
fn spacing_before(edge: bool, first: bool, space: f32) -> f32 {
    if first && !edge { 0.0 } else { space.max(0.0) }
}

/// Space after a paragraph; the last one has none unless the body asks.
fn spacing_after(edge: bool, last: bool, space: f32) -> f32 {
    if last && !edge { 0.0 } else { space.max(0.0) }
}

/// Where text starts after a bullet `width` wide. With a hanging indent it
/// starts at the left margin, or at the next tab stop if the bullet does not
/// fit in the hang. Without one it follows the bullet at once.
fn text_start(mar_l: f32, indent: f32, width: f32, tabs: &Tabs) -> f32 {
    if indent >= 0.0 {
        mar_l + indent + width
    } else if indent + width > 0.0 {
        tabs.next(mar_l + indent + width).0
    } else {
        mar_l
    }
}

/// An advance, in ems, rounded to an eighth of a point as PowerPoint
/// measures it before it breaks lines (rule measured by the Oxi project,
/// https://github.com/Ryujiyasu/oxi).
fn on_grid(advance: f32, size: f32) -> f32 {
    if size <= 0.0 || !advance.is_finite() {
        return advance;
    }
    (advance * size * 8.0).round() / 8.0 / size
}

/// A bullet is one character; a second one in the file is ignored.
fn first_cluster(text: &str) -> String {
    let mut out = String::new();
    for (index, character) in text.chars().enumerate() {
        if index > 0 && !sticky(character) {
            break;
        }
        out.push(character);
    }
    out
}

fn style_at(para: &ParaIn, position: usize) -> usize {
    para.spans
        .iter()
        .rev()
        .find(|span| span.0 <= position)
        .map_or(para.end_style, |span| span.2)
}

/// How tall a line is and where its baseline sits in it.
///
/// PowerPoint sets a line 1.2 times its size tall whatever the font, times
/// the spacing, and uses the font only to place the baseline: the share
/// `ascent / (ascent + descent)` of the 1.2 box lies above it, except that
/// the descent below the baseline is at least a quarter of the box and, when
/// spacing opens the line, a quarter more for each extra line. The rules were
/// measured by the Oxi project, https://github.com/Ryujiyasu/oxi.
fn line_box(size: f32, share: f32, spacing: Spacing) -> (f32, f32) {
    let pitch = size * 1.2;
    let (height, multiple) = match spacing {
        Spacing::Percent(share) => (pitch * share, share),
        Spacing::Points(points) if pitch > 0.0 => (points, points / pitch),
        Spacing::Points(points) => (points, 1.0),
    };
    let natural = pitch * (1.0 - share);
    let quarter = 0.25 * pitch;
    let descent = if multiple <= 1.0 {
        (natural + quarter * (multiple - 1.0)).max(natural.min(quarter * multiple))
    } else {
        natural.max(quarter) + quarter * (multiple - 1.0)
    };
    (height.max(0.0), (height - descent).max(0.0))
}

/// The share of its line height a face keeps above the baseline.
fn ascent_share(face: &Face) -> f32 {
    let total = face.ascent + face.descent;
    if total > 0.0 {
        face.ascent / total
    } else {
        0.8
    }
}

impl Layouter<'_, '_> {
    fn column_width(&self) -> f32 {
        let columns = self.flow.columns.max(1) as f32;
        ((self.flow.width - (columns - 1.0) * self.flow.gap) / columns).max(0.0)
    }

    fn paragraph(&self, para: &ParaIn, state: &mut State, first: bool, last: bool) {
        let style = &para.style;
        state.counters.enter(para.level);
        let lead = para.styles[style_at(para, 0)].size;
        state.y += spacing_before(self.flow.edge_spacing, first, amount(style.before, lead));
        let mut faces = std::mem::take(&mut state.faces);
        faces.reset(para.styles.len());
        let bullet = self.bullet(para, &mut faces, &mut state.counters);
        let geometry = self.geometry(para, bullet.as_ref());
        let mut bullet = bullet;
        let mut start = 0;
        let mut first_line = true;
        loop {
            let end = para.text[start..]
                .find('\n')
                .map_or(para.text.len(), |at| start + at);
            let last = end >= para.text.len();
            let segment = items(self.render, para, &mut faces, start..end);
            let mut context = Context {
                faces: &mut faces,
                geometry: &geometry,
                first_line: &mut first_line,
                bullet: &mut bullet,
            };
            self.segment(para, &segment, state, &mut context, last);
            if last {
                break;
            }
            start = end + 1;
        }
        state.faces = faces;
        state.y += spacing_after(self.flow.edge_spacing, last, amount(style.after, lead));
    }

    fn geometry(&self, para: &ParaIn, bullet: Option<&Bullet>) -> Geometry {
        let style = &para.style;
        let width = self.column_width();
        let mut stops = style.tabs.clone();
        if style.indent < 0.0 && style.mar_l > 0.0 {
            // The hanging indent is a tab stop for the first line.
            stops.push((style.mar_l, super::style::TabKind::Left));
        }
        let tabs = Tabs::new(&stops, style.default_tab);
        // A hanging indent larger than the margin cannot reach left of the box.
        let lead = if style.indent < 0.0 {
            style.mar_l.max(-style.indent)
        } else {
            style.mar_l
        };
        let bullet_at = lead + style.indent;
        let text_at = match bullet {
            Some(bullet) => text_start(lead, style.indent, bullet.width, &tabs),
            None => bullet_at,
        };
        let (first, rest, bullet_x) = if style.rtl {
            (
                Span {
                    start: style.mar_r,
                    end: width - text_at,
                },
                Span {
                    start: style.mar_r,
                    end: width - style.mar_l,
                },
                width - bullet_at - bullet.map_or(0.0, |b| b.width),
            )
        } else {
            (
                Span {
                    start: text_at,
                    end: width - style.mar_r,
                },
                Span {
                    start: style.mar_l,
                    end: width - style.mar_r,
                },
                bullet_at,
            )
        };
        let breaking = |span: Span| match (self.flow.wrap, self.flow.stacked) {
            (_, true) => Span {
                start: span.start,
                end: span.start,
            },
            (true, _) => span,
            (false, _) => Span {
                start: span.start,
                end: f32::INFINITY,
            },
        };
        Geometry {
            first,
            rest,
            first_break: breaking(first),
            rest_break: breaking(rest),
            tabs,
            bullet_x,
        }
    }

    fn bullet(&self, para: &ParaIn, faces: &mut Faces, counters: &mut Counters) -> Option<Bullet> {
        let style = &para.style;
        let empty = para.text.chars().all(|c| c == '\n');
        let mut picture = None;
        let text = match &style.bullet {
            _ if empty => return None,
            BulletKind::Char(text) => {
                counters.interrupt(para.level);
                first_cluster(text)
            }
            BulletKind::Auto(scheme, start) => {
                let number = counters.next(para.level, scheme, *start);
                bullets::number_text(scheme, number)
            }
            BulletKind::Picture(id) => {
                counters.interrupt(para.level);
                picture = Some(id.clone()).filter(|id| !id.is_empty());
                "\u{2022}".to_string()
            }
            BulletKind::None => {
                counters.interrupt(para.level);
                return None;
            }
        };
        let index = style_at(para, 0);
        let run = &para.styles[index];
        let own = faces.get(self.render, run, index, Kind::Latin);
        let (text, face) = self.bullet_face(style, text, own);
        let first = text.chars().next()?;
        let face = if face.has(first) {
            face
        } else {
            self.render.fonts.with_character(first, &face)
        };
        let size = match style.bullet_size {
            BulletSize::Follow => run.size,
            BulletSize::Percent(share) => run.size * share,
            BulletSize::Points(points) => points,
        }
        .clamp(0.5, 1000.0);
        let glyphs = face.shape(&text, false);
        let mut width = glyphs.iter().map(|glyph| glyph.advance).sum::<f32>() * size;
        if picture.is_some() {
            // A picture bullet is a square a little smaller than the letters.
            width = size * 0.7;
        }
        Some(Bullet {
            face,
            size,
            glyphs,
            text,
            color: style.bullet_color.unwrap_or(run.color),
            width: if width.is_finite() { width } else { 0.0 },
            picture,
        })
    }

    /// The text and face of a bullet, with symbol fonts that are not
    /// installed replaced by Unicode look-alikes.
    fn bullet_face(&self, style: &ParaStyle, text: String, own: Arc<Face>) -> (String, Arc<Face>) {
        let Some(name) = style.bullet_font.as_deref() else {
            return (text, own);
        };
        let family = self.render.palette.typeface(name);
        let face = self.render.fonts.face(family, Style::default());
        let installed = face.family.eq_ignore_ascii_case(family);
        if !bullets::is_symbol_font(family) {
            return (text, face);
        }
        if installed && face.symbol {
            let private = |c: char| match u32::from(c) {
                code @ 0x20..=0xFF => char::from_u32(0xF000 + code).unwrap_or(c),
                _ => c,
            };
            return (text.chars().map(private).collect(), face);
        }
        let mapped = text
            .chars()
            .map(|c| bullets::symbol_to_unicode(family, c).unwrap_or('\u{2022}'))
            .collect();
        (mapped, own)
    }

    fn segment(
        &self,
        para: &ParaIn,
        segment: &Segment<'_>,
        state: &mut State,
        context: &mut Context<'_>,
        last_segment: bool,
    ) {
        let geometry = context.geometry;
        let mut lines = lines::break_units(
            &segment.units,
            geometry.first_break,
            geometry.rest_break,
            &geometry.tabs,
        );
        if lines.is_empty() {
            lines.push(0..0);
        }
        let count = lines.len();
        let _ = last_segment;
        for (index, range) in lines.into_iter().enumerate() {
            let line = Line {
                range,
                first: *context.first_line,
                wrapped: index > 0,
                last: index + 1 == count,
            };
            *context.first_line = false;
            let bullet = context.bullet.take();
            self.line(para, segment, state, context, &line, bullet);
        }
    }
}

struct Line {
    range: Range<usize>,
    /// The first line of the paragraph.
    first: bool,
    /// Not the first line of its segment.
    wrapped: bool,
    /// The last before a line break or the paragraph's end.
    last: bool,
}

/// What lines of one paragraph share.
struct Context<'a> {
    faces: &'a mut Faces,
    geometry: &'a Geometry,
    first_line: &'a mut bool,
    bullet: &'a mut Option<Bullet>,
}

/// A run of units of one item on a line.
struct Piece {
    item: usize,
    units: Range<usize>,
    level: u8,
    width: f32,
}

impl Layouter<'_, '_> {
    fn line(
        &self,
        para: &ParaIn,
        segment: &Segment<'_>,
        state: &mut State,
        context: &mut Context<'_>,
        line: &Line,
        bullet: Option<Bullet>,
    ) {
        let geometry = context.geometry;
        let style = &para.style;
        let units = &segment.units[line.range.clone()];
        let span = if line.first {
            geometry.first
        } else {
            geometry.rest
        };
        let mut widths = lines::widths(units, span.start, &geometry.tabs, line.wrapped);
        let (hanging_count, hanging) = if widths.is_empty() {
            (0, 0.0)
        } else {
            lines::hanging(units, &widths)
        };
        let available = span.end - span.start;
        let mut visible = widths.iter().sum::<f32>() - hanging;
        let justify = match style.align {
            Align::Justify => !line.last,
            Align::Distribute => true,
            _ => false,
        };
        if justify && available.is_finite() && available > visible {
            let spaces: Vec<usize> = units[..units.len() - hanging_count]
                .iter()
                .enumerate()
                .filter(|(_, unit)| unit.hang)
                .map(|(index, _)| index)
                .collect();
            if !spaces.is_empty() {
                let extra = (available - visible) / spaces.len() as f32;
                for index in spaces {
                    widths[index] += extra;
                }
                visible = available;
            }
        }
        let pieces = self.pieces(segment, &line.range, &widths);
        // The tallest letters set the line, and their face places the baseline.
        // A bullet does not count, however large: boxes PowerPoint sized to
        // their text leave no room for one.
        let mut tallest: Option<(f32, f32)> = None;
        let mut consider = |size: f32, face: &Face| {
            if tallest.is_none_or(|(best, _)| size > best) {
                tallest = Some((size, ascent_share(face)));
            }
        };
        for piece in &pieces {
            let item = &segment.items[piece.item];
            if let Some(face) = &item.face {
                consider(item.size, face);
            }
        }
        if tallest.is_none() {
            let position = segment
                .infos
                .get(line.range.start)
                .map_or(0, |info| info.start);
            let (size, share) = self.empty_metrics(para, position, context.faces);
            tallest = Some((size, share));
        }
        let (size, share) = tallest.unwrap_or((0.0, 0.8));
        let (mut height, mut baseline) = line_box(size, share, style.line);
        if !matches!(style.line, Spacing::Points(_)) {
            // An equation taller than the line makes room for itself.
            let below = height - baseline;
            let sets = pieces.iter().filter_map(|piece| {
                let index = segment.items[piece.item].equation?;
                Some(&para.equations.get(index)?.1)
            });
            let (up, down) = sets.fold((baseline, below), |(up, down), set| {
                (up.max(set.ascent), down.max(set.descent))
            });
            (height, baseline) = (up + down, up);
        }
        let column_width = self.column_width();
        if self.flow.columns > 1
            && state.y > 0.0
            && state.y + height > self.flow.height
            && state.column + 1 < self.flow.columns
        {
            state.max_y = state.max_y.max(state.y);
            state.column += 1;
            state.y = 0.0;
        }
        let column_x = if state.column == 0 {
            0.0
        } else {
            state.column as f32 * (column_width + self.flow.gap)
        };
        let top = state.y;
        state.baseline.get_or_insert(top + baseline);
        let start = match style.align {
            _ if justify && visible >= available => span.start,
            Align::Center => span.start + (available - visible) / 2.0,
            Align::Right => span.end - visible,
            // A line that is not stretched starts at the start side.
            Align::Justify | Align::Distribute if style.rtl => span.end - visible,
            _ => span.start,
        };
        let start = if start.is_finite() { start } else { span.start };
        let origin = if style.rtl { start - hanging } else { start };
        state.left = state.left.min(column_x + start);
        state.right = state.right.max(column_x + start + visible);
        if self.flow.emit {
            let frame = Frame {
                x: column_x,
                top,
                height,
                baseline: top + baseline,
            };
            if let (Some(bullet), true) = (&bullet, line.first) {
                // Without a hanging indent the bullet is part of the line.
                // With one it keeps its distance from the text, so centred
                // and right-aligned lines take it along.
                let at = if style.rtl {
                    geometry.bullet_x + (start + visible - span.end)
                } else if style.indent >= 0.0 {
                    origin - bullet.width
                } else {
                    geometry.bullet_x + (start - span.start)
                };
                emit_bullet(bullet, &frame, column_x + at, &mut state.marks);
            }
            let placed = Placed {
                widths: &widths,
                base: line.range.start,
            };
            self.emit(
                para,
                segment,
                &pieces,
                &placed,
                origin,
                &frame,
                &mut state.marks,
            );
        }
        state.y += height;
        state.max_y = state.max_y.max(state.y);
    }

    fn empty_metrics(&self, para: &ParaIn, position: usize, faces: &mut Faces) -> (f32, f32) {
        let index = style_at(para, position);
        let run = &para.styles[index];
        let face = faces.get(self.render, run, index, Kind::Latin);
        (effective_size(run, false), ascent_share(&face))
    }

    fn pieces(&self, segment: &Segment<'_>, range: &Range<usize>, widths: &[f32]) -> Vec<Piece> {
        let mut pieces: Vec<Piece> = Vec::new();
        for (offset, index) in range.clone().enumerate() {
            let item = segment.infos[index].item;
            let width = widths[offset];
            match pieces.last_mut() {
                Some(piece) if piece.item == item => {
                    piece.units.end = index + 1;
                    piece.width += width;
                }
                _ => pieces.push(Piece {
                    item,
                    units: index..index + 1,
                    level: segment.items[item].level,
                    width,
                }),
            }
        }
        pieces
    }

    #[allow(clippy::too_many_arguments)]
    fn emit(
        &self,
        para: &ParaIn,
        segment: &Segment<'_>,
        pieces: &[Piece],
        placed: &Placed<'_>,
        origin: f32,
        frame: &Frame,
        marks: &mut Vec<Mark>,
    ) {
        let levels: Vec<u8> = pieces.iter().map(|piece| piece.level).collect();
        let mut x = frame.x + origin;
        for index in lines::visual_order(&levels) {
            let piece = &pieces[index];
            self.piece(para, segment, piece, placed, x, frame, marks);
            x += piece.width;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn piece(
        &self,
        para: &ParaIn,
        segment: &Segment<'_>,
        piece: &Piece,
        placed: &Placed<'_>,
        x: f32,
        frame: &Frame,
        marks: &mut Vec<Mark>,
    ) {
        let item = &segment.items[piece.item];
        let style = &para.styles[item.style];
        let area = Rect {
            x,
            y: frame.top,
            width: piece.width,
            height: frame.height,
        };
        if let Some(color) = style.highlight {
            marks.push(Mark::Fill { rect: area, color });
        }
        if let Some(face) = &item.face {
            self.glyph_mark(segment, piece, placed, item, face, x, frame, style, marks);
        }
        if let Some((_, set)) = item.equation.and_then(|index| para.equations.get(index)) {
            let mut items = set.items.clone();
            shift_all(&mut items, x, frame.baseline);
            marks.push(Mark::Equation(items));
        }
        if let Some(link) = &style.link
            && let Some(target) = link_target(self.render, link)
        {
            marks.push(Mark::Link { rect: area, target });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph_mark(
        &self,
        segment: &Segment<'_>,
        piece: &Piece,
        placed: &Placed<'_>,
        item: &Item,
        face: &Arc<Face>,
        x: f32,
        frame: &Frame,
        style: &RunStyle,
        marks: &mut Vec<Mark>,
    ) {
        let rtl = item.level % 2 == 1;
        let first = &segment.infos[piece.units.start];
        let last = &segment.infos[piece.units.end - 1];
        let (from, to) = (first.start, last.end);
        let rebase = (from - item.start) as u32;
        let mut glyphs = Vec::new();
        let mut order: Vec<usize> = piece.units.clone().collect();
        if rtl {
            order.reverse();
        }
        for unit in order {
            let info = &segment.infos[unit];
            let Some(source) = item.glyphs.get(info.glyphs.clone()) else {
                continue;
            };
            let natural: f32 = source.iter().map(|glyph| glyph.advance).sum::<f32>() * item.size;
            let wanted = placed
                .widths
                .get(unit - placed.base)
                .copied()
                .unwrap_or(natural);
            for glyph in source {
                glyphs.push(Glyph {
                    cluster: glyph.cluster.saturating_sub(rebase),
                    ..*glyph
                });
            }
            let extra = wanted - natural;
            if extra > 0.01
                && let Some(glyph) = glyphs.last_mut()
            {
                glyph.advance += extra / item.size;
            }
        }
        let baseline = frame.baseline - style.baseline * style.size;
        let width = piece.width;
        let thickness = (item.size / 16.0).max(0.5);
        let lines = |marks: &mut Vec<Mark>, offset: f32, count: u32, thick: f32| {
            for index in 0..count {
                let y = baseline + offset + index as f32 * thick * 2.0;
                let rect = Rect {
                    x,
                    y: y - thick / 2.0,
                    width,
                    height: thick,
                };
                marks.push(Mark::Fill {
                    rect,
                    color: style.color,
                });
            }
        };
        if (style.visible || style.outline.is_some()) && !glyphs.is_empty() {
            marks.push(Mark::Glyphs {
                face: face.clone(),
                size: item.size,
                x,
                y: baseline,
                glyphs,
                text: segment.text.get(from..to).unwrap_or_default().to_string(),
                color: if style.visible {
                    style.color
                } else {
                    Color {
                        alpha: 0.0,
                        ..style.color
                    }
                },
                fancy: style.fancy.clone(),
                outline: style.outline,
            });
        }
        if !style.visible {
            return;
        }
        match style.underline {
            Underline::None => {}
            Underline::Single => lines(marks, item.size * 0.12, 1, thickness),
            Underline::Double => lines(marks, item.size * 0.1, 2, thickness),
            Underline::Heavy => lines(marks, item.size * 0.12, 1, thickness * 2.0),
        }
        if style.strike {
            lines(marks, -item.size * 0.3, 1, thickness);
        }
    }
}

/// A line's vertical place.
struct Frame {
    x: f32,
    top: f32,
    height: f32,
    baseline: f32,
}

/// The widths units have on their line, which may be more than their
/// glyphs': justified spaces.
struct Placed<'a> {
    widths: &'a [f32],
    base: usize,
}

fn emit_bullet(bullet: &Bullet, frame: &Frame, x: f32, marks: &mut Vec<Mark>) {
    if let Some(id) = &bullet.picture {
        let rect = Rect {
            x,
            y: frame.baseline - bullet.size * 0.35 - bullet.width / 2.0,
            width: bullet.width,
            height: bullet.width,
        };
        marks.push(Mark::Picture {
            rect,
            id: id.clone(),
            color: bullet.color,
        });
        return;
    }
    marks.push(Mark::Glyphs {
        face: bullet.face.clone(),
        size: bullet.size,
        x,
        y: frame.baseline,
        glyphs: bullet.glyphs.clone(),
        text: bullet.text.clone(),
        color: bullet.color,
        fancy: None,
        outline: None,
    });
}

fn link_target(render: &Render<'_>, link: &HyperRef) -> Option<Target> {
    if let Some(address) = link.action.strip_prefix(ADDRESS) {
        return Some(Target::Address(address.to_string()));
    }
    if let Some(jump) = link.action.strip_prefix("ppaction://hlinkshowjump?jump=") {
        return match jump {
            "nextslide" => Some(Target::Slide(render.number)),
            "previousslide" => render.number.checked_sub(2).map(Target::Slide),
            "firstslide" => Some(Target::Slide(0)),
            "lastslide" => render.slides.len().checked_sub(1).map(Target::Slide),
            _ => None,
        };
    }
    if link.id.is_empty() {
        return None;
    }
    match render.relations.get(&link.id)? {
        Related::External(address) => Some(Target::Address(address.clone())),
        Related::Part(part) => render.slides.get(part).map(|&index| Target::Slide(index)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(cluster: u32) -> Glyph {
        Glyph {
            id: 1,
            cluster,
            advance: 0.5,
            x: 0.0,
            y: 0.0,
        }
    }

    #[test]
    fn clusters_follow_the_text_in_either_direction() {
        let glyphs: Vec<Glyph> = [0, 1, 1, 3].map(glyph).to_vec();
        let found = clusters(&glyphs, 4, false);
        assert_eq!(
            found,
            [
                Cluster {
                    glyphs: 0..1,
                    start: 0,
                    end: 1
                },
                Cluster {
                    glyphs: 1..3,
                    start: 1,
                    end: 3
                },
                Cluster {
                    glyphs: 3..4,
                    start: 3,
                    end: 4
                },
            ]
        );
        // Right to left shaping lists the last characters first.
        let glyphs: Vec<Glyph> = [3, 1, 1, 0].map(glyph).to_vec();
        let found = clusters(&glyphs, 4, true);
        assert_eq!(
            found[0],
            Cluster {
                glyphs: 3..4,
                start: 0,
                end: 1
            }
        );
        assert_eq!(
            found[1],
            Cluster {
                glyphs: 1..3,
                start: 1,
                end: 3
            }
        );
        assert_eq!(
            found[2],
            Cluster {
                glyphs: 0..1,
                start: 3,
                end: 4
            }
        );
    }

    #[test]
    fn text_follows_a_bullet_without_a_hanging_indent() {
        let tabs = Tabs::new(&[], 72.0);
        assert_eq!(text_start(20.0, 0.0, 6.0, &tabs), 26.0);
        assert_eq!(text_start(20.0, -20.0, 6.0, &tabs), 20.0);
        // A bullet wider than the hang moves the text to the next stop.
        assert_eq!(text_start(20.0, -4.0, 6.0, &tabs), 72.0);
    }

    #[test]
    fn trailing_punctuation_follows_the_paragraph_direction() {
        let text = " \u{641}\u{64a} \u{643}\u{646}\u{62a}: ";
        let found = levels(text, false).unwrap();
        let at = |i: usize| found[i].number();
        let colon = text.find(':').unwrap();
        assert_eq!(at(0), 0);
        assert_eq!(at(2), 1);
        assert_eq!(at(colon), 0);
    }

    #[test]
    fn a_bullet_is_one_character() {
        assert_eq!(first_cluster("\u{2022}\u{2022}"), "\u{2022}");
        assert_eq!(first_cluster("e\u{301}x"), "e\u{301}");
    }

    #[test]
    fn edge_spacing_only_counts_when_asked() {
        assert_eq!(spacing_before(false, true, 6.0), 0.0);
        assert_eq!(spacing_before(true, true, 6.0), 6.0);
        assert_eq!(spacing_before(false, false, 6.0), 6.0);
        assert_eq!(spacing_after(false, true, 6.0), 0.0);
        assert_eq!(spacing_after(true, true, 6.0), 6.0);
        assert_eq!(spacing_after(false, false, 6.0), 6.0);
        assert_eq!(spacing_after(true, false, -2.0), 0.0);
    }

    #[test]
    fn upper_case_never_changes_the_length() {
        assert_eq!(upper('a'), 'A');
        assert_eq!(upper('ß'), 'ß');
    }

    #[test]
    fn advances_sit_on_an_eighth_of_a_point() {
        let wide = on_grid(0.5237, 10.0);
        assert!((wide * 10.0 * 8.0 - (wide * 10.0 * 8.0).round()).abs() < 1e-3);
        assert!(on_grid(f32::NAN, 10.0).is_nan());
        assert_eq!(on_grid(0.5, 0.0), 0.5);
    }

    #[test]
    fn line_boxes_are_one_and_a_fifth_times_the_size() {
        // Arial-like split: 0.905 above the baseline.
        let (height, baseline) = line_box(10.0, 0.905, Spacing::Percent(1.0));
        assert!((height - 12.0).abs() < 1e-4 && (baseline - 10.86).abs() < 1e-3);
        // The font changes only the baseline, not the height.
        let (tall, _) = line_box(10.0, 0.7, Spacing::Percent(1.0));
        assert_eq!(tall, height);
        let (height, _) = line_box(10.0, 0.905, Spacing::Percent(0.8));
        assert!((height - 9.6).abs() < 1e-4);
        let (height, baseline) = line_box(10.0, 0.8, Spacing::Points(24.0));
        assert!(height == 24.0 && baseline < height);
    }

    #[test]
    fn scripts_choose_their_typeface_kind() {
        let style = RunStyle {
            size: 18.0,
            bold: false,
            italic: false,
            underline: Underline::None,
            strike: false,
            caps: Caps::None,
            baseline: 0.0,
            spacing: 0.0,
            latin: None,
            ea: None,
            cs: None,
            sym: Some("Wingdings".into()),
            color: Color::BLACK,
            visible: true,
            highlight: None,
            link: None,
            fancy: None,
            outline: None,
        };
        assert!(kind_of('a', &style) == Kind::Latin);
        assert!(kind_of('漢', &style) == Kind::East);
        assert!(kind_of('ש', &style) == Kind::Complex);
        assert!(kind_of('\u{F0A7}', &style) == Kind::Symbol);
    }
}
