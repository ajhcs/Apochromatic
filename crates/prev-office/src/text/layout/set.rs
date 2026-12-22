//! Sets one line at a time, each asking what room there is for it, for text
//! that flows around objects and from page to page. Lines are as tall as
//! their fonts say, as in Apple's programs and most others.

use std::ops::Range;
use std::sync::Arc;

use prev_fonts::Face;

use super::{
    Align, Faces, Flow, Frame, Kind, Layouter, Mark, ParaIn, Piece, Placed, RunStyle, Segment,
    effective_size, items, style_at,
};
use crate::slide::Render;
use crate::text::lines::{self, Span, Tabs};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pitch {
    /// Times the font's own.
    Lines(f32),
    AtLeast(f32),
    Exactly(f32),
    AtMost(f32),
    /// Added between lines.
    Between(f32),
}

/// What stands before the first line of a paragraph in a list.
pub struct Label {
    pub text: String,
    pub style: RunStyle,
    /// How far above the baseline, in points.
    pub raise: f32,
    /// Where it and the text start, from the left of the room.
    pub at: f32,
    pub text_at: f32,
}

pub struct Line {
    /// From the left of the room and the top of the line.
    pub marks: Vec<Mark>,
    /// Which of the paragraph's objects are in it, and where across.
    pub objects: Vec<(usize, f32)>,
    pub height: f32,
    pub baseline: f32,
    /// The bytes of the paragraph's text it has.
    pub text: Range<usize>,
    pub first: bool,
}

pub enum Step {
    Line(Line),
    /// The room was too narrow for the next word.
    Narrow,
    Done,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Place {
    segment: usize,
    unit: usize,
    started: bool,
}

pub struct Setting<'a> {
    para: &'a ParaIn,
    label: Option<Label>,
    pitch: Pitch,
    width: f32,
    /// Where each piece between line breaks starts, and what is in it.
    segments: Vec<(usize, Segment<'a>)>,
    tabs: Tabs,
    faces: Faces,
    /// Where setting goes on; it may be put back.
    pub place: Place,
}

/// Above and below the baseline, and the room between lines.
#[derive(Debug, Clone, Copy, Default)]
struct Extent {
    ascent: f32,
    descent: f32,
    gap: f32,
}

/// Ascent, descent and line gap of fonts that come with a Mac and seldom with
/// another computer, as shares of the size.
const MISSING: &[(&str, f32, f32, f32)] = &[
    ("HelveticaNeue", 0.952, 0.213, 0.028),
    ("Helvetica", 0.77, 0.23, 0.15),
    ("GillSans", 0.918, 0.23, 0.0),
    ("AvenirNext", 1.0, 0.366, 0.0),
    ("Avenir", 1.0, 0.366, 0.0),
    ("Futura", 1.039, 0.26, 0.0),
    ("Baskerville", 0.898, 0.248, 0.0),
    ("HoeflerText", 0.721, 0.279, 0.0),
];

impl Extent {
    /// Of `face`, unless it stands in for a font whose lines are known to be
    /// taller or lower.
    fn of(face: &Face, run: &RunStyle, size: f32) -> Self {
        let wanted = run.latin.as_deref().unwrap_or("");
        let base = wanted.split('-').next().unwrap_or("").replace(' ', "");
        let known = MISSING.iter().find(|(name, ..)| *name == base);
        let (ascent, descent, gap) = match known {
            Some((_, ascent, descent, gap)) if face.family.replace(' ', "") != base => {
                (*ascent, *descent, *gap)
            }
            _ => (face.ascent, face.descent, face.line_gap),
        };
        Self {
            ascent: ascent * size,
            descent: descent * size,
            gap: gap * size,
        }
    }

    fn join(&mut self, other: Self) {
        self.ascent = self.ascent.max(other.ascent);
        self.descent = self.descent.max(other.descent);
        self.gap = self.gap.max(other.gap);
    }

    /// The line's height and where its baseline is in it.
    fn place(self, pitch: Pitch) -> (f32, f32) {
        let own = self.ascent + self.descent + self.gap;
        let height = match pitch {
            Pitch::Lines(times) => own * times,
            Pitch::AtLeast(least) => own.max(least),
            Pitch::Exactly(points) => points,
            Pitch::AtMost(most) => own.min(most),
            Pitch::Between(more) => own + more,
        }
        .max(0.1);
        // More or less room goes above the letters, but for room between.
        let baseline = match pitch {
            Pitch::Between(_) => self.ascent,
            _ => (height - self.descent - self.gap).max(0.0),
        };
        (height, baseline)
    }
}

const FLOW: Flow = Flow {
    width: 0.0,
    height: 0.0,
    wrap: true,
    columns: 1,
    gap: 0.0,
    stacked: false,
    edge_spacing: false,
    emit: true,
};

impl<'a> Setting<'a> {
    pub fn new(
        render: &Render<'_>,
        para: &'a ParaIn,
        label: Option<Label>,
        pitch: Pitch,
        width: f32,
    ) -> Self {
        let mut faces = Faces::default();
        faces.reset(para.styles.len());
        let mut segments = Vec::new();
        let mut start = 0;
        loop {
            let end = para.text[start..]
                .find('\n')
                .map_or(para.text.len(), |at| start + at);
            segments.push((start, items(render, para, &mut faces, start..end)));
            if end >= para.text.len() {
                break;
            }
            start = end + 1;
        }
        Self {
            para,
            label,
            pitch,
            width,
            segments,
            tabs: Tabs::new(&para.style.tabs, para.style.default_tab),
            faces,
            place: Place::default(),
        }
    }

    /// The width of the longest line if nothing wraps.
    pub fn natural_width(&self) -> f32 {
        let start = self.edges(true).start;
        self.segments
            .iter()
            .map(|(_, segment)| {
                let widths = lines::widths(&segment.units, start, &self.tabs, false);
                widths.iter().sum::<f32>()
            })
            .fold(0.0, f32::max)
            + start
            + self.para.style.mar_r
    }

    pub fn is_done(&self) -> bool {
        self.place.segment >= self.segments.len()
    }

    /// Where lines start and end when nothing is in the way.
    fn edges(&self, first: bool) -> Span {
        let style = &self.para.style;
        let start = match &self.label {
            Some(label) => label.text_at,
            None if first => style.mar_l + style.indent,
            None => style.mar_l,
        };
        if style.rtl {
            Span {
                start: style.mar_r,
                end: self.width - start,
            }
        } else {
            Span {
                start,
                end: self.width - style.mar_r,
            }
        }
    }

    fn extent(&mut self, render: &Render<'_>, at: usize, range: &Range<usize>) -> Extent {
        let (start, segment) = &self.segments[at];
        let mut extent = Extent::default();
        let mut found = false;
        let mut last = usize::MAX;
        for index in range.clone() {
            let info = &segment.infos[index];
            let item = &segment.items[info.item];
            if let Some((_, _, height)) = self.para.object_at(start + info.start) {
                extent.ascent = extent.ascent.max(height);
                found = true;
            }
            if info.item == last {
                continue;
            }
            last = info.item;
            if let Some(face) = &item.face {
                let run = &self.para.styles[style_at(self.para, start + info.start)];
                extent.join(Extent::of(face, run, item.size));
                found = true;
            }
        }
        if !found {
            let index = style_at(self.para, *start);
            let run = &self.para.styles[index];
            let face = self.faces.get(render, run, index, Kind::Latin);
            extent = Extent::of(&face, run, effective_size(run, false));
        }
        extent
    }

    /// Sets the next line. `room` says between which places a line this
    /// tall may run, from left to right.
    pub fn next(&mut self, render: &Render<'_>, room: &mut dyn FnMut(f32) -> Vec<Span>) -> Step {
        let Some((_, segment)) = self.segments.get(self.place.segment) else {
            return Step::Done;
        };
        let at = self.place.segment;
        let count = segment.units.len();
        let from = self.place.unit;
        let first = !self.place.started;
        let edges = self.edges(first);
        let mut extent = self.extent(render, at, &(from..(from + 1).min(count)));
        let mut parts: Vec<(Span, Range<usize>)> = Vec::new();
        for _ in 0..4 {
            let (height, _) = extent.place(self.pitch);
            parts.clear();
            let units = &self.segments[at].1.units;
            let mut unit = from;
            for span in room(height) {
                let limited = Span {
                    start: span.start.max(edges.start),
                    end: span.end.min(edges.end),
                };
                let whole = limited.start <= edges.start && limited.end >= edges.end;
                if !whole && limited.end - limited.start < 18.0 {
                    continue;
                }
                if count == 0 {
                    parts.push((limited, 0..0));
                    break;
                }
                let end = lines::fit(units, unit, limited, &self.tabs, from > 0 && unit == from);
                let end = end.max(unit + 1);
                // Beside an object, words are not cut.
                if !whole && end < count && !units[end - 1].allow_break {
                    continue;
                }
                parts.push((limited, unit..end));
                unit = end;
                if unit >= count {
                    break;
                }
            }
            let Some(last) = parts.last() else {
                return Step::Narrow;
            };
            let needed = self.extent(render, at, &(from..last.1.end));
            let taller = needed.place(self.pitch).0 > height + 0.01;
            extent = needed;
            if !taller {
                break;
            }
        }
        let end = parts.last().map_or(from, |part| part.1.end);
        let ends = end >= count;
        let line = self.emit(render, &parts, extent, first, ends);
        self.place = if ends {
            Place {
                segment: at + 1,
                unit: 0,
                started: true,
            }
        } else {
            Place {
                segment: at,
                unit: end,
                started: true,
            }
        };
        Step::Line(line)
    }

    fn emit(
        &mut self,
        render: &Render<'_>,
        parts: &[(Span, Range<usize>)],
        extent: Extent,
        first: bool,
        ends: bool,
    ) -> Line {
        let (height, baseline) = extent.place(self.pitch);
        let layouter = Layouter {
            render,
            flow: &FLOW,
        };
        let (start, segment) = &self.segments[self.place.segment];
        let frame = Frame {
            x: 0.0,
            top: 0.0,
            height,
            baseline,
        };
        let mut marks = Vec::new();
        let mut objects = Vec::new();
        for (index, (span, range)) in parts.iter().enumerate() {
            let last = ends && index + 1 == parts.len();
            let wrapped = index == 0 && self.place.unit > 0;
            let (origin, widths) =
                self.aligned(&segment.units[range.clone()], *span, wrapped, last);
            let placed = Placed {
                widths: &widths,
                base: range.start,
            };
            let pieces: Vec<Piece> = layouter.pieces(segment, range, &widths);
            let levels: Vec<u8> = pieces.iter().map(|piece| piece.level).collect();
            let mut x = origin;
            for index in lines::visual_order(&levels) {
                let piece = &pieces[index];
                layouter.piece(self.para, segment, piece, &placed, x, &frame, &mut marks);
                let at = start + segment.infos[piece.units.start].start;
                if let Some((number, _, _)) = self.para.object_at(at) {
                    objects.push((number, x));
                }
                x += piece.width;
            }
        }
        if first && let Some(label) = self.label.as_mut() {
            set_label(
                render,
                label,
                self.para.style.rtl,
                self.width,
                baseline,
                &mut marks,
            );
        }
        let byte = |unit: usize| {
            let infos = &segment.infos;
            start
                + infos
                    .get(unit)
                    .map_or(segment.text.len(), |info| info.start)
        };
        let from = parts.first().map_or(0, |part| part.1.start);
        let to = parts.last().map_or(0, |part| part.1.end);
        Line {
            marks,
            objects,
            height,
            baseline,
            text: byte(from)..byte(to),
            first,
        }
    }

    /// Where the units of a line start, and how wide each is, once aligned.
    fn aligned(
        &self,
        units: &[lines::Unit],
        span: Span,
        wrapped: bool,
        last: bool,
    ) -> (f32, Vec<f32>) {
        let style = &self.para.style;
        let mut widths = lines::widths(units, span.start, &self.tabs, wrapped);
        if units.is_empty() {
            return (span.start, widths);
        }
        let (count, hanging) = lines::hanging(units, &widths);
        let available = span.end - span.start;
        let visible = widths.iter().sum::<f32>() - hanging;
        let spare = available - visible;
        if style.align == Align::Justify && !last && spare > 0.0 && spare.is_finite() {
            // Only what follows the last tab can stretch.
            let from = units
                .iter()
                .rposition(|unit| unit.tab)
                .map_or(0, |at| at + 1);
            let spaces: Vec<usize> = (from..units.len() - count.min(units.len() - from))
                .filter(|index| units[*index].hang)
                .collect();
            let extra = spare / spaces.len().max(1) as f32;
            for index in &spaces {
                widths[*index] += extra;
            }
            if !spaces.is_empty() {
                let start = if style.rtl {
                    span.start - hanging
                } else {
                    span.start
                };
                return (start, widths);
            }
        }
        let start = match style.align {
            Align::Center => span.start + spare / 2.0,
            Align::Right => span.end - visible,
            Align::Justify | Align::Distribute if style.rtl => span.end - visible,
            _ => span.start,
        };
        let start = if start.is_finite() { start } else { span.start };
        (if style.rtl { start - hanging } else { start }, widths)
    }
}

impl ParaIn {
    /// The object that stands at this byte of the text: its number, width
    /// and height.
    fn object_at(&self, at: usize) -> Option<(usize, f32, f32)> {
        let number = self.objects.binary_search_by_key(&at, |o| o.0).ok()?;
        let (_, width, height) = self.objects[number];
        Some((number, width, height))
    }
}

fn label_face(render: &Render<'_>, label: &Label) -> Arc<Face> {
    let style = prev_fonts::Style {
        bold: label.style.bold,
        italic: label.style.italic,
    };
    let own = render
        .fonts
        .face(label.style.latin.as_deref().unwrap_or(""), style);
    match label.text.chars().next() {
        Some(first) => render.fonts.with_character(first, &own),
        None => own,
    }
}

/// Moves the text of a list's paragraph clear of a label that is wider than
/// its place.
pub fn fit_label(render: &Render<'_>, label: &mut Label) {
    let size = label.style.size;
    let glyphs = label_face(render, label).shape(&label.text, false);
    let width = glyphs.iter().map(|glyph| glyph.advance).sum::<f32>() * size;
    if width.is_finite() && !label.text.is_empty() {
        label.text_at = label.text_at.max(label.at + width);
    }
}

fn set_label(
    render: &Render<'_>,
    label: &Label,
    rtl: bool,
    room: f32,
    baseline: f32,
    marks: &mut Vec<Mark>,
) {
    if label.text.is_empty() {
        return;
    }
    let face = label_face(render, label);
    let size = label.style.size;
    let glyphs = face.shape(&label.text, false);
    let width = glyphs.iter().map(|glyph| glyph.advance).sum::<f32>() * size;
    marks.push(Mark::Glyphs {
        face,
        size,
        x: if rtl {
            room - label.at - width
        } else {
            label.at
        },
        y: baseline - label.raise,
        glyphs,
        text: label.text.clone(),
        color: label.style.color,
        outline: None,
    });
}
