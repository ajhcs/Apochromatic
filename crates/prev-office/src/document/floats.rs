//! What stands out of the text and has text around it: anchored drawings,
//! framed paragraphs, large first letters and floating tables.

use super::body::{TopItem, next_block, next_top};
use super::drawing::Drawing;
use super::flow::{Engine, Forced, Placed};
use super::frag::{Ctx, Frag, gap};
use super::marks::{Item, Mark, shift_all};
use super::model::*;
use super::props::{BreakKind, Drop, Frame};
use super::text::{Line, Shaped};
use super::xml::Reader;
use crate::types::Rect;

/// The most drawings of a page that text above their anchors goes around.
const MAX_EARLY: usize = 40;

/// The least height worth starting a long floating table in: about two lines.
const LEAST_PART: f32 = 36.0;

/// A drawing at a fixed place that text above its anchor goes around.
#[derive(Debug, Clone)]
pub(super) struct Early {
    pub rect: Rect,
    pub around: Vec<Excl>,
    /// Where its paragraph starts in the text.
    pub at: usize,
}

/// A column narrower than this beside an object holds no text.
const NARROWEST: f32 = 24.0;
/// Text goes on both sides of an object only where each is this wide.
const NARROW_SIDE: f32 = 72.0;
/// A floating table of more cells is placed in the text, page by page.
const MAX_CELLS: usize = 2_000;

/// An area text keeps out of.
#[derive(Debug, Clone, Copy)]
pub(super) struct Excl {
    pub rect: Rect,
    pub wrap: Wrap,
}

impl Excl {
    /// `rect` with the distance text keeps from it: top, left, bottom, right.
    pub fn around(rect: Rect, wrap: Wrap, distance: [f32; 4]) -> Option<Self> {
        let [top, left, bottom, right] = distance;
        let rect = Rect {
            x: rect.x - left,
            y: rect.y - top,
            width: rect.width + left + right,
            height: rect.height + top + bottom,
        };
        (wrap != Wrap::None).then_some(Self { rect, wrap })
    }

    fn bottom(&self) -> f32 {
        self.rect.y + self.rect.height
    }

    /// Whether it reaches between two heights.
    fn meets(&self, top: f32, bottom: f32) -> bool {
        bottom > self.rect.y && top < self.bottom()
    }
}

/// The free spans of the column at `y` for a line `height` tall, and the `y`
/// the line goes at when objects push it down. There is more than one where
/// text runs on both sides of an object.
fn free_spans(floats: &[Excl], col: (f32, f32), mut y: f32, height: f32) -> (Vec<(f32, f32)>, f32) {
    for _ in 0..=floats.len() {
        let here = || floats.iter().filter(|float| float.meets(y, y + height));
        let mut free = vec![col];
        for float in here() {
            let (left, right) = (float.rect.x, float.rect.x + float.rect.width);
            if float.wrap == Wrap::TopBottom {
                free.clear();
            }
            free = free
                .into_iter()
                .flat_map(|(a, b)| [(a, left.min(b)), (right.max(a), b)])
                .filter(|(a, b)| b > a)
                .collect();
        }
        let wide = |(a, b): &(f32, f32), least: f32| b - a >= least.min(col.1 - col.0);
        if here().all(|float| float.wrap == Wrap::Square) {
            let sides: Vec<_> = free
                .iter()
                .copied()
                .filter(|s| wide(s, NARROW_SIDE))
                .collect();
            if sides.len() > 1 {
                return (sides, y);
            }
        }
        let widest = free
            .into_iter()
            .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
        match widest {
            Some(span) if wide(&span, NARROWEST) => return (vec![span], y),
            // No room beside the object: below it.
            _ => y = here().map(Excl::bottom).fold(f32::MAX, f32::min),
        }
    }
    (vec![col], y)
}

/// Finds the room for one line after another beside what floats.
#[derive(Default)]
pub(super) struct Beside {
    /// The spans still free beside the last line, where they are, how tall
    /// that line is and how far down it reaches.
    rest: Vec<(f32, f32)>,
    at: f32,
    fit: f32,
    low: f32,
}

impl Beside {
    /// The next line of `shaped` in the room that `floats` leave it from `y`
    /// on, where it goes and where the one after it starts. How far down the
    /// line reaches decides which objects are beside it, and what is beside
    /// it decides its text: the height of the line before is a first guess.
    pub fn next(
        &mut self,
        floats: &[Excl],
        shaped: &mut Shaped<'_>,
        col: (f32, f32),
        y: f32,
        emit: bool,
    ) -> Option<(Line, f32, f32)> {
        if floats.is_empty() {
            let line = shaped.next_line(0.0, col.1 - col.0, emit)?;
            let low = y + line.height;
            return Some((line, y, low));
        }
        let start = shaped.mark();
        if !self.rest.is_empty() {
            // On the other side of the object, unless it does not fit there.
            let (left, right) = self.rest.remove(0);
            let line = shaped.next_line(left - col.0, right - col.0, emit)?;
            if line.fit <= self.fit + 0.5 {
                self.low = self.low.max(self.at + line.height);
                return Some((line, self.at, self.low));
            }
            shaped.rewind(start);
            self.rest.clear();
        }
        let mut reach = if self.fit > 0.0 { self.fit } else { 12.0 };
        for turn in 0.. {
            let (mut spans, at) = free_spans(floats, col, y, reach);
            let (left, right) = spans.remove(0);
            let line = shaped.next_line(left - col.0, right - col.0, emit)?;
            let (settled, there) = free_spans(floats, col, y, line.fit);
            let same = settled.first() == Some(&(left, right)) && there == at;
            if same || turn >= 3 {
                *self = Self {
                    rest: spans,
                    at,
                    fit: line.fit,
                    low: at + line.height,
                };
                return Some((line, at, self.low));
            }
            reach = line.fit;
            shaped.rewind(start);
        }
        None
    }
}

/// The paragraphs of a frame, laid out.
pub(super) struct Framed {
    pub frag: Frag,
    pub size: (f32, f32),
}

impl Engine<'_> {
    /// Where something `size` large goes on the page, given its places across
    /// and down, the column it is in and the top of its paragraph.
    pub(super) fn anchored(
        &self,
        h: (Relative, Place),
        v: (Relative, Place),
        size: (f32, f32),
        column: (f32, f32),
        para_top: f32,
    ) -> Rect {
        let pg = &self.pg;
        let (left, right) = (pg.sect.left + pg.sect.gutter, pg.width - pg.sect.right);
        let foot = pg.height - pg.sect.bottom;
        let odd = self.st.number % 2 != 0;
        let across = match h.0 {
            Relative::Page => (0.0, pg.width),
            Relative::Margin => (left, right),
            Relative::LeftMargin => (0.0, left),
            Relative::RightMargin => (right, pg.width),
            Relative::InsideMargin if odd => (0.0, left),
            Relative::InsideMargin => (right, pg.width),
            Relative::OutsideMargin if odd => (right, pg.width),
            Relative::OutsideMargin => (0.0, left),
            _ => column,
        };
        let down = match v.0 {
            Relative::Page => (0.0, pg.height),
            Relative::Margin => (pg.sect.top, foot),
            Relative::TopMargin => (0.0, pg.sect.top),
            Relative::BottomMargin => (foot, pg.height),
            _ => (para_top, para_top + size.1),
        };
        let along = |(from, to): (f32, f32), place: Place, size: f32| match place {
            Place::Offset(offset) => from + offset,
            Place::Center => (from + to - size) / 2.0,
            Place::End | Place::Bottom => to - size,
            Place::Outside if odd => to - size,
            Place::Inside if !odd => to - size,
            _ => from,
        };
        Rect {
            x: along(across, h.1, size.0),
            y: along(down, v.1, size.1),
            width: size.0,
            height: size.1,
        }
    }

    /// Lays out the paragraphs of one frame, as wide as it says or as its
    /// text is.
    pub(super) fn frame_box(
        &self,
        paras: &[Para],
        frame: &Frame,
        room: f32,
        ctx: &mut Ctx<'_>,
    ) -> Framed {
        let blocks: Vec<Block> = paras
            .iter()
            .map(|para| {
                let mut para = para.clone();
                let mut props = (*para.props).clone();
                props.frame = None;
                para.props = props.into();
                Block::Para(para)
            })
            .collect();
        // A little more, so that adding up does not break the widest line.
        let width = frame
            .width
            .unwrap_or_else(|| (self.extents(&blocks, None, ctx).1 + 0.1).min(room));
        let frag = self.frag(&blocks, width, ctx);
        let height = if frame.exact {
            frame.height
        } else {
            frag.height.max(frame.height)
        };
        Framed {
            frag,
            size: (width, height),
        }
    }

    /// Places a paragraph with a frame, and those after it in the same one,
    /// for the text to go around.
    pub(super) fn place_frame(&mut self, first: Para, frame: &Frame) -> Placed {
        let mut paras = vec![first];
        let mut after = self.reader.position();
        while paras.len() < 200 {
            match next_block(&mut self.reader, &self.env) {
                Some(Block::Para(para)) if para.props.frame.as_ref() == Some(frame) => {
                    paras.push(para);
                    after = self.reader.position();
                }
                next => {
                    self.reader = Reader::from(self.text(), after);
                    return self.put_frame(&paras, frame, next.as_ref());
                }
            }
        }
        self.put_frame(&paras, frame, None)
    }

    fn put_frame(&mut self, paras: &[Para], frame: &Frame, next: Option<&Block>) -> Placed {
        let column = self.pg.cols[self.pg.col];
        let mut ctx = self.ctx(self.emit);
        ctx.counters = self.st.counters.clone();
        let made = self.frame_box(paras, frame, column.1 - column.0, &mut ctx);
        // It stands by the paragraph that follows.
        let space = match next {
            Some(Block::Para(para)) if !self.pg.at_top => gap(self.pg.prev.as_ref(), &para.props),
            _ => 0.0,
        };
        let top = self.pg.y + space;
        let mut rect = self.anchored(frame.h, frame.v, made.size, column, top);
        match frame.drop {
            Some(Drop::Text) => (rect.x, rect.y) = (column.0, top),
            Some(Drop::Margin) => {
                (rect.x, rect.y) = (column.0 - rect.width - frame.distance[3], top);
            }
            None => {}
        }
        if self.no_room(&rect, frame) {
            return Placed::Break {
                resume: 0,
                row: None,
                any: false,
                forced: Forced::No,
            };
        }
        let wrap = match (frame.drop, frame.wraps) {
            (Some(Drop::Margin), _) => Wrap::None,
            (_, true) => Wrap::Square,
            _ => Wrap::TopBottom,
        };
        let mut around = rect;
        if frame.drop.is_some() {
            // The line under a large letter starts at its foot.
            around.height = (around.height - 1.0).max(0.0);
        }
        self.st.counters = ctx.counters.clone();
        for para in paras {
            self.record_para(para, rect.y);
        }
        self.put_float(made.frag, rect, Excl::around(around, wrap, frame.distance));
        Placed::Done
    }

    /// Whether something placed by its paragraph is too low for this page and
    /// would do better on the next.
    fn no_room(&self, rect: &Rect, frame: &Frame) -> bool {
        frame.v.0 == Relative::Paragraph
            && !self.pg.at_top
            && rect.y + rect.height > self.limit() + 0.5
            && rect.height <= self.pg.bottom - self.pg.body_top
    }

    fn put_float(&mut self, frag: Frag, rect: Rect, around: Option<Excl>) {
        for note in &frag.notes {
            self.add_note(*note);
        }
        let mut items = frag.items;
        shift_all(&mut items, rect.x, rect.y);
        self.pg.items.extend(items);
        self.pg.floats.extend(around);
    }

    /// Places a floating table for text to go around. `None` when it is too
    /// long for that and goes into the text; the reader is then where it was.
    pub(super) fn place_floating(&mut self, frame: &Frame, at: usize) -> Option<Placed> {
        let rows_start = self.reader.position();
        self.reader = Reader::from(self.text(), at);
        let placed = self.put_table(frame);
        if placed.is_none() {
            self.reader = Reader::from(self.text(), rows_start);
        }
        placed
    }

    fn put_table(&mut self, frame: &Frame) -> Option<Placed> {
        let Some(Block::Table(table)) = next_block(&mut self.reader, &self.env) else {
            return None;
        };
        if table.rows.iter().map(|row| row.cells.len()).sum::<usize>() > MAX_CELLS {
            return None;
        }
        let column = self.pg.cols[self.pg.col];
        let mut ctx = self.ctx(self.emit);
        ctx.counters = self.st.counters.clone();
        let mut frag = Frag::default();
        let mut height = 0.0;
        let (left, width) = self.frag_table(
            &table,
            column.1 - column.0,
            &mut ctx,
            &mut frag,
            &mut height,
        );
        let space = self.pg.prev.as_ref().map_or(0.0, |prev| prev.space());
        let rect = self.anchored(frame.h, frame.v, (width, height), column, self.pg.y + space);
        if height > self.pg.bottom - self.pg.body_top {
            // It starts where the author put it if there is room for a part.
            let top = rect.y - space;
            if self.limit() - top > LEAST_PART {
                self.pg.y = self.pg.y.max(top);
            }
            return None;
        }
        if self.no_room(&rect, frame) {
            // A table whose first rows still fit is split like any other.
            let left = self.limit() - rect.y;
            if frag.cuts.iter().any(|cut| *cut > 1.0 && *cut <= left) {
                // It starts where the whole one would.
                self.pg.y = self.pg.y.max(rect.y - space);
                return None;
            }
            return Some(Placed::Break {
                resume: 0,
                row: None,
                any: false,
                forced: Forced::No,
            });
        }
        shift_all(&mut frag.items, -left, 0.0);
        self.st.counters = ctx.counters.clone();
        self.put_float(frag, rect, Excl::around(rect, Wrap::Square, frame.distance));
        Some(Placed::Done)
    }

    /// Notes the drawings of a paragraph whose first line is at `top` that
    /// stand at a fixed place beside or over the text above it: that text goes
    /// around them too, so the page is laid out again.
    pub(super) fn note_early(&mut self, para: &Para, from: u32, places: &[Rect], top: f32) {
        let floats = para.floats_from(from);
        let anchored = floats.filter_map(|float| float.drawing.anchor);
        for (anchor, rect) in anchored.zip(places) {
            let fixed = !matches!(anchor.v.0, Relative::Paragraph | Relative::Line);
            let above = rect.y < top - 1.0 && rect.y + rect.height > self.pg.body_top + 1.0;
            let text = top > self.pg.body_top + 1.0;
            let around = Excl::around(*rect, anchor.wrap, anchor.distance);
            let full = self.early.len() + self.seen_early.len() >= MAX_EARLY;
            if !(fixed && above && text) || full || around.is_none() {
                continue;
            }
            let known = self.early.iter().chain(&self.seen_early);
            if known.into_iter().any(|early| early.rect == *rect) {
                continue;
            }
            self.seen_early.push(Early {
                rect: *rect,
                around: around.into_iter().collect(),
                at: self.para_at,
            });
        }
    }

    /// How large a drawing is here: some take a share of the page.
    pub(super) fn drawing_size(&self, drawing: &Drawing) -> (f32, f32) {
        let pg = &self.pg;
        let (left, right) = (pg.sect.left + pg.sect.gutter, pg.sect.right);
        let (top, bottom) = (pg.sect.top, pg.sect.bottom);
        let odd = self.st.number % 2 != 0;
        let across = |relative| match relative {
            Relative::Page => pg.width,
            Relative::LeftMargin => left,
            Relative::RightMargin => right,
            Relative::InsideMargin => [right, left][usize::from(odd)],
            Relative::OutsideMargin => [left, right][usize::from(odd)],
            _ => pg.width - left - right,
        };
        let down = |relative| match relative {
            Relative::Page => pg.height,
            Relative::TopMargin | Relative::InsideMargin => top,
            Relative::BottomMargin | Relative::OutsideMargin => bottom,
            _ => pg.height - top - bottom,
        };
        let [wide, tall] = drawing.share;
        (
            wide.map_or(drawing.width, |(of, share)| across(of) * share),
            tall.map_or(drawing.height, |(of, share)| down(of) * share),
        )
    }

    /// Takes room for the drawings of a paragraph whose anchors are on this
    /// page when its text goes on at `from` and `top`, and says where they go.
    pub(super) fn anchor_drawings(&mut self, para: &Para, from: u32, top: f32) -> Vec<Rect> {
        let column = self.pg.cols[self.pg.col];
        let mut found = Vec::new();
        for float in para.floats_from(from) {
            let drawing = &float.drawing;
            let Some(anchor) = &drawing.anchor else {
                continue;
            };
            let size = self.drawing_size(drawing);
            let mut rect = self.anchored(anchor.h, anchor.v, size, column, top);
            if self.sh.settings.compat_mode >= 15
                && anchor.wrap != Wrap::None
                && matches!(anchor.v.0, Relative::Paragraph | Relative::Line)
            {
                // It stays below the top margin (f-office's params.rs,
                // `MARGIN_KEEPING_MODE`).
                rect.y = rect.y.max(self.pg.sect.top);
            }
            let known = self.early.iter().any(|early| early.rect == rect);
            if !known {
                self.pg
                    .floats
                    .extend(Excl::around(rect, anchor.wrap, anchor.distance));
            }
            found.push(rect);
        }
        found
    }

    pub(super) fn draw_anchored(&mut self, para: &Para, from: u32, places: &[Rect]) {
        let ctx = self.ctx(true);
        let anchored = para
            .floats_from(from)
            .filter(|f| f.drawing.anchor.is_some());
        for (float, rect) in anchored.zip(places) {
            let mut items = [Item {
                top: rect.y,
                bottom: rect.y + rect.height,
                mark: Mark::Drawing {
                    drawing: float.drawing.clone(),
                    rect: *rect,
                    text: Vec::new(),
                },
            }];
            self.fill_drawings(&mut items, &ctx);
            let anchor = float.drawing.anchor;
            let (level, behind) = anchor.map_or((0, false), |a| (a.level, a.behind));
            let placed = items.into_iter().map(|item| (level, behind, item));
            self.pg.placed.extend(placed);
        }
    }

    /// Whether anything but the end follows where the reader is.
    pub(super) fn more_follows(&self) -> bool {
        let mut probe = Reader::from(self.text(), self.reader.position());
        next_top(&mut probe, &self.env).is_some()
    }

    /// Whether an empty paragraph follows that only ends its section, before
    /// one that starts a page of its own: it needs no page.
    pub(super) fn section_ends_next(&mut self) -> bool {
        let mut probe = Reader::from(self.text(), self.reader.position());
        matches!(
            next_top(&mut probe, &self.env),
            Some(TopItem::Block(Block::Para(para))) if para.only_ends_section()
        ) && self.section_props(self.st.section as usize + 1).kind != BreakKind::Continuous
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, y: f32, width: f32, height: f32, wrap: Wrap) -> Excl {
        let rect = Rect {
            x,
            y,
            width,
            height,
        };
        Excl { rect, wrap }
    }

    #[test]
    fn text_runs_on_both_sides_where_there_is_room() {
        let both = [at(90.0, 10.0, 20.0, 30.0, Wrap::Square)];
        let sides = vec![(0.0, 90.0), (110.0, 200.0)];
        assert_eq!(free_spans(&both, (0.0, 200.0), 12.0, 10.0), (sides, 12.0));
        let one = [at(90.0, 10.0, 20.0, 30.0, Wrap::OneSide)];
        assert_eq!(free_spans(&one, (0.0, 200.0), 12.0, 10.0).0.len(), 1);
    }

    #[test]
    fn text_takes_the_wider_side_of_an_object() {
        let floats = [at(60.0, 10.0, 20.0, 30.0, Wrap::Square)];
        assert_eq!(
            free_spans(&floats, (0.0, 200.0), 12.0, 10.0),
            (vec![(80.0, 200.0)], 12.0)
        );
        assert_eq!(
            free_spans(&floats, (0.0, 200.0), 50.0, 10.0),
            (vec![(0.0, 200.0)], 50.0)
        );
    }

    #[test]
    fn text_goes_below_what_leaves_no_room() {
        let floats = [
            at(0.0, 10.0, 190.0, 30.0, Wrap::Square),
            at(0.0, 40.0, 50.0, 10.0, Wrap::TopBottom),
        ];
        assert_eq!(
            free_spans(&floats, (0.0, 200.0), 12.0, 10.0),
            (vec![(0.0, 200.0)], 50.0)
        );
    }
}
