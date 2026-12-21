//! The page: where each paragraph and table goes, which lines a page holds,
//! headers and footers that push the body, columns, notes at the foot and
//! objects that text flows around.
//!
//! The rules follow ECMA-376 and what f-office (MIT, github.com/f-hq/f-office)
//! recorded of Word for Windows in its quirks.rs: a page that starts because
//! the text ran out drops the first paragraph's space before; the space between
//! two paragraphs is the larger of the one's after and the other's before;
//! automatic spacing is 14 points; the single line height is the taller of
//! the font's header and Windows lines. The code is our own.

use std::sync::Arc;

use super::body::{Env, TopItem, next_top};

use super::frag::{Ctx, Previous, Texts, border_marks, gap};
use super::marks::{Item, Mark, shift_all};
use super::model::*;
use super::numbering::{Counters, number_text};
use super::props::{BreakKind, PartKind, PartWhich, SectPr};
use super::shared::Shared;
use super::text::{Line, LineEnd, NoteRef, Shaped};
use super::xml::Reader;
use crate::types::{Color, Rect};

/// Where a table's rows resume.
#[derive(Debug, Clone, PartialEq)]
pub struct RowAt {
    /// The `w:tbl` start tag.
    pub table: usize,
    /// The first row to lay out.
    pub offset: usize,
    pub index: u32,
    pub band: u32,
    /// How much of that row's height is already on earlier pages.
    pub cut: f32,
}

/// Everything needed to lay out a page again from its start: small, and kept
/// for every page.
#[derive(Debug, Clone, PartialEq)]
pub struct Restart {
    /// The body block the page starts with.
    pub offset: usize,
    /// Where in that paragraph's text it starts.
    pub resume: u32,
    pub row: Option<RowAt>,
    pub page: u32,
    /// The number shown on the page.
    pub number: i64,
    pub section: u32,
    pub section_start: bool,
    pub counters: Counters,
    pub notes: u32,
    /// The page begins at a break the author asked for, so the first
    /// paragraph keeps its space before.
    pub forced: bool,
}

impl Restart {
    pub fn first() -> Self {
        Self {
            offset: 0,
            resume: 0,
            row: None,
            page: 0,
            number: 1,
            section: 0,
            section_start: true,
            counters: Counters::default(),
            notes: 0,
            forced: true,
        }
    }
}

pub struct PageOut {
    pub size: (f32, f32),
    pub back: Vec<Item>,
    pub items: Vec<Item>,
    pub next: Option<Restart>,
    pub headings: Vec<(u8, String)>,
    pub bookmarks: Vec<(String, f32)>,
}

pub(super) struct Excl {
    pub rect: Rect,
    pub wrap: Wrap,
}

pub(super) struct NoteSlot {
    pub id: i64,
    pub end: bool,
    pub number: u32,
    pub height: f32,
}

/// The page being made.
pub(super) struct Pg {
    pub width: f32,
    pub height: f32,
    pub sect: SectPr,
    pub cols: Vec<(f32, f32)>,
    pub col: usize,
    pub col_top: f32,
    pub y: f32,
    pub bottom: f32,
    pub back: Vec<Item>,
    pub items: Vec<Item>,
    pub floats: Vec<Excl>,
    pub notes: Vec<NoteSlot>,
    pub notes_h: f32,
    pub prev: Option<Previous>,
    pub at_top: bool,
    pub headings: Vec<(u8, String)>,
    pub bookmarks: Vec<(String, f32)>,
    pub body_top: f32,
}

pub(super) enum Placed {
    Done,
    Break {
        resume: u32,
        row: Option<RowAt>,
        /// Whether any of the block went on this page.
        any: bool,
        forced: bool,
    },
}

pub struct Engine<'a> {
    pub sh: &'a Shared,
    pub env: Env<'a>,
    pub emit: bool,
    pub texts: Texts,
    pub total: (usize, bool),
    pub(super) st: Restart,
    pub(super) sections: Vec<SectPr>,
    pub(super) pg: Pg,
    pub(super) reader: Reader<'a>,
    pub(super) section_break: bool,
    pub(super) last_end: u32,
}

/// A saved place, to go back to when a chain of kept paragraphs cannot stay
/// on one page.
struct Snap {
    offset: usize,
    items: usize,
    back: usize,
    floats: usize,
    notes: usize,
    notes_h: f32,
    y: f32,
    col: usize,
    prev: Option<Previous>,
    at_top: bool,
    st: Restart,
    headings: usize,
    bookmarks: usize,
}

fn compatible(a: &SectPr, b: &SectPr) -> bool {
    (a.width - b.width).abs() < 1.0 && (a.height - b.height).abs() < 1.0
}

impl<'a> Engine<'a> {
    pub fn new(sh: &'a Shared, emit: bool, total: (usize, bool)) -> Self {
        let env = Env {
            styles: &sh.styles,
            numbering: &sh.numbering,
            theme: &sh.theme,
            rels: &sh.rels,
            cell: None,
            depth: 0,
        };
        Self {
            sh,
            env,
            emit,
            texts: Texts::default(),
            total,
            st: Restart::first(),
            sections: Vec::new(),
            pg: Pg {
                width: 612.0,
                height: 792.0,
                sect: SectPr::default(),
                cols: vec![(72.0, 540.0)],
                col: 0,
                col_top: 72.0,
                y: 72.0,
                bottom: 720.0,
                back: Vec::new(),
                items: Vec::new(),
                floats: Vec::new(),
                notes: Vec::new(),
                notes_h: 0.0,
                prev: None,
                at_top: true,
                headings: Vec::new(),
                bookmarks: Vec::new(),
                body_top: 72.0,
            },
            reader: Reader::new(&sh.text),
            section_break: false,
            last_end: 0,
        }
    }

    pub(super) fn section_props(&mut self, index: usize) -> SectPr {
        while self.sections.len() <= index {
            let next = self.sections.len();
            self.sections.push(self.sh.section(next));
        }
        self.sections[index].clone()
    }

    pub(super) fn ctx(&self, emit: bool) -> Ctx<'a> {
        let sh: &'a Shared = self.sh;
        Ctx {
            shared: sh,
            emit,
            texts: self.texts.clone(),
            counters: Counters::default(),
            note_base: self.st.notes,
            note_format: &sh.settings.note_format,
            note_number: None,
            grid: self.pg.sect.grid_pitch,
            default_tab: sh.settings.default_tab,
            depth: 0,
        }
    }

    fn snapshot(&self, offset: usize) -> Snap {
        Snap {
            offset,
            items: self.pg.items.len(),
            back: self.pg.back.len(),
            floats: self.pg.floats.len(),
            notes: self.pg.notes.len(),
            notes_h: self.pg.notes_h,
            y: self.pg.y,
            col: self.pg.col,
            prev: self.pg.prev.clone(),
            at_top: self.pg.at_top,
            st: self.st.clone(),
            headings: self.pg.headings.len(),
            bookmarks: self.pg.bookmarks.len(),
        }
    }

    fn restore(&mut self, snap: &Snap) {
        self.pg.items.truncate(snap.items);
        self.pg.back.truncate(snap.back);
        self.pg.floats.truncate(snap.floats);
        self.pg.notes.truncate(snap.notes);
        self.pg.notes_h = snap.notes_h;
        self.pg.y = snap.y;
        self.pg.col = snap.col;
        self.pg.prev = snap.prev.clone();
        self.pg.at_top = snap.at_top;
        self.pg.headings.truncate(snap.headings);
        self.pg.bookmarks.truncate(snap.bookmarks);
        self.st = snap.st.clone();
    }

    /// Lays out the page `start` begins and says where the next one begins.
    pub fn run(&mut self, start: &Restart) -> PageOut {
        self.st = start.clone();
        self.texts = Texts {
            page: String::new(),
            pages: String::new(),
            section: String::new(),
            section_pages: String::new(),
        };
        self.begin_page();
        self.reader = Reader::from(&self.sh.text, start.offset);
        let mut resume = start.resume;
        let mut row = start.row.clone();
        let mut keep: Option<Snap> = None;
        let mut chain = 0;
        let next = loop {
            let at = self.reader.position();
            let item = if let Some(row_at) = row.take() {
                self.reader = Reader::from(&self.sh.text, row_at.table);
                match next_top(&mut self.reader, &self.env) {
                    Some(TopItem::Table(head)) => Some(TopItem::Table(head)),
                    _ => None,
                }
                .map(|item| (item, Some(row_at)))
            } else {
                next_top(&mut self.reader, &self.env).map(|item| (item, None))
            };
            let Some((item, row_at)) = item else {
                break None;
            };
            if self.section_break && row_at.is_none() && resume == 0 {
                self.section_break = false;
                let next_index = self.st.section as usize;
                let next = self.section_props(next_index);
                let current = self.pg.sect.clone();
                if next.kind == BreakKind::Continuous && compatible(&current, &next) {
                    self.begin_continuous(&next);
                } else if next.kind == BreakKind::NextColumn && next.columns > 1 {
                    self.next_column_or_page();
                } else {
                    let mut again = self.restart_at(at, 0, None, true);
                    again.section_start = true;
                    break Some(again);
                }
            }
            let placed = match item {
                TopItem::Block(Block::Para(para)) => {
                    let keep_next = para.props.keep_next;
                    let before = self.snapshot(at);
                    let placed = self.place_para(&para, resume);
                    match &placed {
                        Placed::Done => {
                            if keep_next && chain < 8 {
                                if keep.is_none() {
                                    keep = Some(before);
                                }
                                chain += 1;
                            } else {
                                keep = None;
                                chain = 0;
                            }
                            if para.section.is_some() {
                                self.st.section += 1;
                                self.section_break = true;
                                self.st.section_start = false;
                            }
                        }
                        Placed::Break { any: false, .. } => {}
                        _ => {
                            keep = None;
                            chain = 0;
                        }
                    }
                    placed
                }
                TopItem::Block(Block::Table(_)) => Placed::Done,
                TopItem::Table(head) => {
                    keep = None;
                    chain = 0;
                    self.place_table(*head, at, row_at)
                }
            };
            resume = 0;
            match placed {
                Placed::Done => {}
                Placed::Break {
                    resume: at_text,
                    row,
                    any,
                    forced,
                } => {
                    if !any
                        && let Some(snap) = keep.take()
                        && !snap.at_top
                    {
                        self.restore(&snap);
                        break Some(self.restart_at(snap.offset, 0, None, false));
                    }
                    // A paragraph that is all on this page leaves the next
                    // page to start with the block after it.
                    let offset = if any && at_text == 0 && row.is_none() {
                        self.reader.position()
                    } else {
                        at
                    };
                    break Some(self.restart_at(offset, at_text, row, forced));
                }
            }
        };
        self.finish_page();
        let pg = &mut self.pg;
        PageOut {
            size: (pg.width, pg.height),
            back: std::mem::take(&mut pg.back),
            items: std::mem::take(&mut pg.items),
            next,
            headings: std::mem::take(&mut pg.headings),
            bookmarks: std::mem::take(&mut pg.bookmarks),
        }
    }

    fn restart_at(&self, offset: usize, resume: u32, row: Option<RowAt>, forced: bool) -> Restart {
        Restart {
            offset,
            resume,
            row,
            page: self.st.page + 1,
            number: self.st.number + 1,
            section: self.st.section,
            section_start: false,
            counters: self.st.counters.clone(),
            notes: if self.sh.settings.note_restart_each_page {
                0
            } else {
                self.st.notes
            },
            forced,
        }
    }

    // --------------------------------------------------------------- pages

    fn page_text(&self, number: i64, format: Option<&str>) -> String {
        let value = number.clamp(0, i64::from(u32::MAX)) as u32;
        number_text(format.unwrap_or("decimal"), value)
    }

    fn begin_page(&mut self) {
        let section_index = self.st.section as usize;
        let sect = self.section_props(section_index);
        if self.st.section_start
            && let Some(start) = sect.page_start
        {
            self.st.number = i64::from(start);
        }
        let format = sect.page_format.as_deref().map(str::to_string);
        self.texts = Texts {
            page: self.page_text(self.st.number, format.as_deref()),
            pages: self.total.0.to_string(),
            section: (section_index + 1).to_string(),
            section_pages: String::new(),
        };
        let (width, height) = (sect.width, sect.height);
        self.pg = Pg {
            width,
            height,
            sect: sect.clone(),
            cols: Vec::new(),
            col: 0,
            col_top: sect.top,
            y: sect.top,
            bottom: height - sect.bottom,
            back: Vec::new(),
            items: Vec::new(),
            floats: Vec::new(),
            notes: Vec::new(),
            notes_h: 0.0,
            prev: None,
            at_top: true,
            headings: Vec::new(),
            bookmarks: Vec::new(),
            body_top: sect.top,
        };
        let first_of_section = self.st.section_start;
        let which = if sect.title_page && first_of_section {
            PartWhich::First
        } else if self.sh.settings.even_odd && self.st.number % 2 == 0 {
            PartWhich::Even
        } else {
            PartWhich::Default
        };
        let sections: Vec<SectPr> = (0..=section_index).map(|i| self.section_props(i)).collect();
        let text_left = sect.left + sect.gutter;
        let text_width = (width - text_left - sect.right).max(36.0);
        let mut body_top = sect.top;
        if let Some(part) = self
            .sh
            .header_footer(&sections, section_index, PartKind::Header, which)
        {
            let blocks = self.sh.part_blocks(&part, &self.env);
            let top = sect.header;
            let mut ctx = self.ctx(self.emit);
            ctx.counters = Counters::default();
            let frag = self.frag(&blocks, text_width, &mut ctx);
            if self.emit {
                let mut items = frag.items;
                shift_all(&mut items, text_left, top);
                self.pg.back.extend(items);
            }
            body_top = body_top.max(top + frag.height);
        }
        let mut body_bottom = height - sect.bottom;
        if let Some(part) = self
            .sh
            .header_footer(&sections, section_index, PartKind::Footer, which)
        {
            let blocks = self.sh.part_blocks(&part, &self.env);
            let mut ctx = self.ctx(self.emit);
            let frag = self.frag(&blocks, text_width, &mut ctx);
            let top = height - sect.footer - frag.height;
            if self.emit {
                let mut items = frag.items;
                shift_all(&mut items, text_left, top);
                self.pg.back.extend(items);
            }
            body_bottom = body_bottom.min(top);
        }
        self.pg.body_top = body_top;
        self.pg.col_top = body_top;
        self.pg.y = body_top;
        self.pg.bottom = body_bottom.max(body_top + 20.0);
        self.set_columns(&sect, text_left, text_width);
        self.pg.at_top = true;
    }

    fn set_columns(&mut self, sect: &SectPr, left: f32, width: f32) {
        let count = sect.columns.max(1) as usize;
        self.pg.cols.clear();
        if count == 1 {
            self.pg.cols.push((left, left + width));
        } else if sect.equal || sect.column_list.len() < count {
            let gap = sect.column_space;
            let each = ((width - gap * (count as f32 - 1.0)) / count as f32).max(10.0);
            for n in 0..count {
                let x = left + n as f32 * (each + gap);
                self.pg.cols.push((x, x + each));
            }
        } else {
            let mut x = left;
            for column in sect.column_list.iter().take(count) {
                self.pg.cols.push((x, x + column.width));
                x += column.width + column.space;
            }
        }
        if sect.rtl {
            self.pg.cols.reverse();
        }
    }

    fn begin_continuous(&mut self, next: &SectPr) {
        let y = self.pg.y;
        let bottom_notes = self.pg.bottom;
        let left = next.left + next.gutter;
        let width = (next.width - left - next.right).max(36.0);
        self.pg.sect = next.clone();
        self.set_columns(next, left, width);
        self.pg.col = 0;
        self.pg.col_top = y;
        self.pg.y = y;
        self.pg.bottom = bottom_notes;
        self.pg.at_top = false;
    }

    fn next_column_or_page(&mut self) {
        if self.pg.col + 1 < self.pg.cols.len() {
            self.pg.col += 1;
            self.pg.y = self.pg.col_top;
            self.pg.at_top = true;
            self.pg.prev = None;
        }
    }

    fn finish_page(&mut self) {
        if self.pg.notes.is_empty() || !self.emit {
            self.column_rules();
            return;
        }
        let (left, right) = (self.pg.cols[0].0, self.pg.cols[self.pg.cols.len() - 1].1);
        let width = right - left;
        let mut y = self.pg.bottom - self.pg.notes_h;
        let rule = Rect {
            x: left,
            y: y + self.sep() / 2.0,
            width: width / 3.0,
            height: 0.5,
        };
        self.pg.items.push(Item {
            top: rule.y,
            bottom: rule.y + 0.5,
            mark: Mark::Rect {
                rect: rule,
                color: Color::BLACK,
            },
        });
        y += self.sep();
        let slots = std::mem::take(&mut self.pg.notes);
        for slot in &slots {
            let Some(blocks) = self.sh.note(slot.id, slot.end, &self.env) else {
                continue;
            };
            let mut ctx = self.ctx(true);
            ctx.note_number = Some(slot.number);
            ctx.note_base = slot.number.saturating_sub(1);
            let frag = self.frag(&blocks, width, &mut ctx);
            let mut items = frag.items;
            shift_all(&mut items, left, y);
            self.pg.items.extend(items);
            y += slot.height;
        }
        self.column_rules();
    }

    fn column_rules(&mut self) {
        if !self.emit || !self.pg.sect.separator || self.pg.cols.len() < 2 {
            return;
        }
        let (top, bottom) = (self.pg.body_top, self.pg.bottom - self.pg.notes_h);
        for pair in self.pg.cols.windows(2) {
            let x = (pair[0].1 + pair[1].0) / 2.0;
            self.pg.back.push(Item {
                top,
                bottom,
                mark: Mark::Line {
                    from: (x, top),
                    to: (x, bottom),
                    width: 0.5,
                    color: Color::BLACK,
                    dash: 0,
                },
            });
        }
    }

    // -------------------------------------------------------- floating

    /// The free span of the column at `y` for a line `height` tall, and the
    /// `y` the line goes at when objects push it down.
    pub(super) fn free_range(&self, col: (f32, f32), mut y: f32, height: f32) -> (f32, f32, f32) {
        for _ in 0..16 {
            let mut moved = false;
            let (mut left, mut right) = col;
            let mut segments: Vec<(f32, f32)> = vec![(left, right)];
            for excl in &self.pg.floats {
                let r = excl.rect;
                if y + height <= r.y || y >= r.y + r.height {
                    continue;
                }
                if excl.wrap == Wrap::TopBottom {
                    y = r.y + r.height;
                    moved = true;
                    break;
                }
                let mut next = Vec::new();
                for (a, b) in segments.drain(..) {
                    if r.x + r.width <= a || r.x >= b {
                        next.push((a, b));
                        continue;
                    }
                    if r.x > a {
                        next.push((a, r.x));
                    }
                    if r.x + r.width < b {
                        next.push((r.x + r.width, b));
                    }
                }
                segments = next;
            }
            if moved {
                continue;
            }
            let best = segments
                .iter()
                .copied()
                .max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
            match best {
                Some((a, b)) if b - a >= 24.0f32.min(col.1 - col.0) => {
                    left = a;
                    right = b;
                    return (left, right, y);
                }
                _ => {
                    // No room beside the object: below it.
                    let below = self
                        .pg
                        .floats
                        .iter()
                        .filter(|e| y < e.rect.y + e.rect.height && y + height > e.rect.y)
                        .map(|e| e.rect.y + e.rect.height)
                        .fold(y, f32::max);
                    if below <= y {
                        return (col.0, col.1, y);
                    }
                    y = below;
                }
            }
        }
        (col.0, col.1, y)
    }

    fn anchor_rect(
        &self,
        drawing: &Drawing,
        anchor: &Anchor,
        para_top: f32,
        line_top: f32,
    ) -> Rect {
        let pg = &self.pg;
        let (col_l, col_r) = pg.cols[pg.col.min(pg.cols.len() - 1)];
        let margin_l = pg.sect.left + pg.sect.gutter;
        let margin_r = pg.width - pg.sect.right;
        let frame_x = |rel: Relative| -> (f32, f32) {
            match rel {
                Relative::Page => (0.0, pg.width),
                Relative::Margin | Relative::InsideMargin | Relative::OutsideMargin => {
                    (margin_l, margin_r)
                }
                Relative::LeftMargin => (0.0, margin_l),
                Relative::RightMargin => (margin_r, pg.width),
                _ => (col_l, col_r),
            }
        };
        let frame_y = |rel: Relative| -> (f32, f32) {
            match rel {
                Relative::Page => (0.0, pg.height),
                Relative::Margin => (pg.sect.top, pg.height - pg.sect.bottom),
                Relative::TopMargin => (0.0, pg.sect.top),
                Relative::BottomMargin => (pg.height - pg.sect.bottom, pg.height),
                Relative::Line => (line_top, line_top),
                _ => (para_top, para_top),
            }
        };
        let (xl, xr) = frame_x(anchor.h.0);
        let x = match anchor.h.1 {
            Place::Offset(o) => xl + o,
            Place::Start | Place::Inside => xl,
            Place::Center => (xl + xr - drawing.width) / 2.0,
            Place::End | Place::Outside => xr - drawing.width,
            _ => xl,
        };
        let (yt, yb) = frame_y(anchor.v.0);
        let y = match anchor.v.1 {
            Place::Offset(o) => yt + o,
            Place::Top | Place::Start => yt,
            Place::Center => (yt + yb - drawing.height) / 2.0,
            Place::Bottom | Place::End => yb - drawing.height,
            _ => yt,
        };
        Rect {
            x,
            y,
            width: drawing.width,
            height: drawing.height,
        }
    }

    // ------------------------------------------------------ paragraphs

    /// Room for the line that sets the notes apart: a single line of the
    /// default paragraph font, with the rule in its middle.
    pub(super) fn sep(&self) -> f32 {
        let flat = self.sh.styles.paragraph(None);
        flat.rpr.size.unwrap_or(10.0) * 1.17
    }

    pub(super) fn note_height(&self, id: i64, end: bool, number: u32, width: f32) -> f32 {
        let key = (id, end, width.to_bits());
        if let Some(found) = self.sh.note_height_cached(key) {
            return found;
        }
        let Some(blocks) = self.sh.note(id, end, &self.env) else {
            return 0.0;
        };
        let mut ctx = self.ctx(false);
        ctx.note_number = Some(number);
        ctx.note_base = number.saturating_sub(1);
        let made = self.frag(&blocks, width, &mut ctx);
        let height = made.height + made.tail;
        self.sh.note_height_store(key, height);
        height
    }

    fn text_width(&self) -> f32 {
        let cols = &self.pg.cols;
        cols[cols.len() - 1].1 - cols[0].0
    }

    pub(super) fn place_para(&mut self, para: &Para, resume: u32) -> Placed {
        let props = para.props.clone();
        let started_page = self.pg.at_top;
        // An empty paragraph that only carries the end of a section before a
        // continuous one shows nothing, and the spacing carries on (f-office
        // quirks.rs, `ContinuousSectionEnd`).
        if para.section.is_some()
            && para.text.is_empty()
            && para.objects.is_empty()
            && !started_page
        {
            let next = self.section_props(self.st.section as usize + 1);
            if next.kind == BreakKind::Continuous {
                return Placed::Done;
            }
        }
        if props.page_break_before && resume == 0 && !started_page {
            return Placed::Break {
                resume: 0,
                row: None,
                any: false,
                forced: true,
            };
        }
        let mut trial = self.st.counters.clone();
        let label = if resume == 0 {
            self.label_for(para, &mut trial)
        } else {
            None
        };
        let col = self.pg.cols[self.pg.col];
        let col_width = col.1 - col.0;
        let space = if resume > 0 || (self.pg.at_top && !self.st.forced) {
            0.0
        } else if self.pg.at_top {
            gap(None, &props)
        } else {
            gap(self.pg.prev.as_ref(), &props)
        };
        let top_y = self.pg.y
            + space
            + if resume == 0 {
                border_pad(&props, 0)
            } else {
                0.0
            };
        // Floating objects take room before the lines are broken.
        let float_mark = self.pg.floats.len();
        let mut float_marks: Vec<(Rect, usize)> = Vec::new();
        if resume == 0 {
            for (index, float) in para.floats.iter().enumerate() {
                let Some(anchor) = float.drawing.anchor else {
                    continue;
                };
                let rect = self.anchor_rect(&float.drawing, &anchor, top_y, top_y);
                if anchor.wrap != Wrap::None {
                    let d = anchor.distance;
                    self.pg.floats.push(Excl {
                        rect: Rect {
                            x: rect.x - d[1],
                            y: rect.y - d[0],
                            width: rect.width + d[1] + d[3],
                            height: rect.height + d[0] + d[2],
                        },
                        wrap: anchor.wrap,
                    });
                }
                float_marks.push((rect, index));
            }
        }
        let texts_page = self.texts.clone();
        let _ = texts_page;
        let dynamic = super::text::Dynamic {
            page: &self.texts.page,
            pages: &self.texts.pages,
            section: &self.texts.section,
            section_pages: &self.texts.section_pages,
            note_base: self.st.notes,
            note_format: &self.sh.settings.note_format,
            note_number: None,
        };
        let geom = super::text::ParaGeom {
            width: col_width,
            default_tab: self.sh.settings.default_tab,
            grid: self.pg.sect.grid_pitch,
        };
        let mut shaped = Shaped::new(self.sh, para, resume, label.as_ref(), &dynamic, &geom);
        let mut lines: Vec<(Line, f32)> = Vec::new();
        let mut carried: std::collections::VecDeque<Line> = std::collections::VecDeque::new();
        let mut y = top_y;
        let mut col_index = self.pg.col;
        let mut committed_any = false;
        let mut committed_text = resume;
        let mut first_commit = true;
        let mut guard = 0;
        let out = loop {
            guard += 1;
            if guard > 200_000 {
                break Placed::Done;
            }
            let colx = self.pg.cols[col_index];
            let line = match carried.pop_front() {
                Some(line) => Some(line),
                None => {
                    let estimate = lines.last().map_or(12.0, |(l, _)| l.height);
                    let (left, right, ny) = self.free_range(colx, y, estimate);
                    y = ny;
                    shaped.next_line(left - colx.0, right - colx.0, self.emit)
                }
            };
            let Some(line) = line else {
                break Placed::Done;
            };
            let extra_notes = self.notes_height_of(
                &line.notes,
                col_width,
                lines.iter().map(|(l, _)| l.notes.len()).sum::<usize>(),
            );
            let limit = self.pg.bottom - self.pg.notes_h - extra_notes;
            let fits = y + line.height <= limit + 0.01;
            let nothing_here =
                lines.is_empty() && self.pg.at_top && !committed_any && col_index == self.pg.col;
            if fits || nothing_here {
                let top = y;
                y += line.height;
                let last = line.end == LineEnd::Last && shaped.done();
                let forced_break = matches!(line.end, LineEnd::PageBreak | LineEnd::ColumnBreak);
                let end_kind = line.end;
                lines.push((line, top));
                if forced_break {
                    let more = !shaped.done();
                    let n = lines.len();
                    let resume_at = lines[n - 1].0.text_end;
                    self.commit(
                        para,
                        &mut lines,
                        n,
                        col_index,
                        top_y,
                        &float_marks,
                        &mut first_commit,
                        &mut trial,
                        resume,
                    );
                    committed_any = true;
                    committed_text = resume_at;
                    if end_kind == LineEnd::ColumnBreak && col_index + 1 < self.pg.cols.len() {
                        self.pg.col = col_index + 1;
                        col_index += 1;
                        self.pg.y = self.pg.col_top;
                        y = self.pg.y;
                        self.pg.at_top = true;
                        self.pg.prev = None;
                        if more {
                            continue;
                        }
                        break Placed::Done;
                    }
                    if more || self.has_more_blocks() {
                        break Placed::Break {
                            resume: if more { resume_at } else { 0 },
                            row: None,
                            any: true,
                            forced: true,
                        };
                    }
                    break Placed::Done;
                }
                if last {
                    let n = lines.len();
                    self.commit(
                        para,
                        &mut lines,
                        n,
                        col_index,
                        top_y,
                        &float_marks,
                        &mut first_commit,
                        &mut trial,
                        resume,
                    );
                    self.pg.y += border_pad(&props, 2);
                    break Placed::Done;
                }
                continue;
            }
            // The line does not fit: decide how many lines stay.
            let is_last = line.end == LineEnd::Last && shaped.done();
            let other_content = !self.pg.at_top || committed_any || col_index != self.pg.col;
            let keep = self.cut_after(&props, &lines, is_last, resume, other_content);
            let leftover: Vec<Line> = lines.drain(keep..).map(|(l, _)| l).collect();
            if keep > 0 {
                let lines_len = lines.len();
                self.commit(
                    para,
                    &mut lines,
                    lines_len,
                    col_index,
                    top_y,
                    &float_marks,
                    &mut first_commit,
                    &mut trial,
                    resume,
                );
                committed_any = true;
                committed_text = leftover.first().map_or(line.text_end, |_| 0);
            }
            let resume_at = if keep == 0 {
                if committed_any {
                    committed_text
                } else {
                    resume
                }
            } else {
                // The next line starts where the last kept one ended.
                self.last_end
            };
            // Another column, or the next page.
            if col_index + 1 < self.pg.cols.len() {
                col_index += 1;
                self.pg.col = col_index;
                self.pg.y = self.pg.col_top;
                self.pg.at_top = true;
                self.pg.prev = None;
                y = self.pg.col_top;
                carried = leftover.into_iter().collect();
                carried.push_back(line);
                lines.clear();
                continue;
            }
            if keep == 0 && !committed_any {
                self.pg.floats.truncate(float_mark);
            }
            let _ = committed_text;
            break Placed::Break {
                resume: resume_at,
                row: None,
                any: keep > 0 || committed_any,
                forced: false,
            };
        };
        if matches!(out, Placed::Done) {
            self.pg.prev = Some(Previous::of(&props));
            self.pg.at_top = false;
        }
        out
    }

    fn has_more_blocks(&self) -> bool {
        let mut probe = Reader::from(&self.sh.text, self.reader.position());
        loop {
            match probe.next() {
                super::xml::Event::Start(tag) => {
                    return matches!(tag.local(), "p" | "tbl" | "sdt");
                }
                super::xml::Event::Empty(_) | super::xml::Event::Text(_) => {}
                _ => return false,
            }
        }
    }

    fn notes_height_of(&self, notes: &[NoteRef], width: f32, already: usize) -> f32 {
        if notes.is_empty() {
            return 0.0;
        }
        let mut total = if self.pg.notes.is_empty() && already == 0 {
            self.sep()
        } else {
            0.0
        };
        for (n, note) in notes.iter().enumerate() {
            let number = self.st.notes + self.pg.notes.len() as u32 + already as u32 + n as u32 + 1;
            total += self.note_height(note.id, note.end, number, width);
        }
        total
    }

    /// How many of `lines` stay on this page when the next one does not fit.
    fn cut_after(
        &self,
        props: &ParaProps,
        lines: &[(Line, f32)],
        next_is_last: bool,
        resume: u32,
        other_content: bool,
    ) -> usize {
        let n = lines.len();
        if n == 0 {
            return 0;
        }
        if !other_content {
            return n;
        }
        if props.keep_lines && resume == 0 {
            return 0;
        }
        if props.widow {
            let started_here = resume == 0;
            if started_here && n == 1 && !(next_is_last && false) {
                return 0;
            }
            if next_is_last && n >= 2 {
                if n > 2 || !started_here {
                    return n - 1;
                }
                return 0;
            }
        }
        n
    }

    #[allow(clippy::too_many_arguments)]
    fn commit(
        &mut self,
        para: &Para,
        lines: &mut Vec<(Line, f32)>,
        count: usize,
        col_index: usize,
        top_y: f32,
        floats: &[(Rect, usize)],
        first: &mut bool,
        trial: &mut Counters,
        resume: u32,
    ) {
        let col = self.pg.cols[col_index];
        let item_start = self.pg.items.len();
        let mut bottom = self.pg.y;
        let first_top = lines.first().map_or(top_y, |l| l.1);
        let mut last_end = resume;
        for (line, y) in lines.drain(..count) {
            last_end = line.text_end;
            if self.emit {
                let mut marks = line.marks;
                shift_all(&mut marks, col.0, y);
                for item in &mut marks {
                    item.top = y;
                    item.bottom = y + line.height;
                }
                self.pg.items.extend(marks);
            }
            for note in &line.notes {
                let number = self.st.notes + 1;
                let width = self.text_width();
                let height = self.note_height(note.id, note.end, number, width);
                if self.pg.notes.is_empty() {
                    self.pg.notes_h += self.sep();
                }
                self.pg.notes_h += height;
                self.pg.notes.push(NoteSlot {
                    id: note.id,
                    end: note.end,
                    number,
                    height,
                });
                self.st.notes = number;
            }
            bottom = y + line.height;
        }
        self.last_end = last_end;
        if self.emit {
            let width = col.1 - col.0;
            let decor = self.decor(para, col.0, width, first_top, bottom);
            self.pg.items.splice(item_start..item_start, decor);
        }
        if *first {
            *first = false;
            self.st.counters = trial.clone();
            if resume == 0 {
                self.record_para(para, first_top);
                if self.emit {
                    for (rect, index) in floats {
                        let drawing = para.floats[*index].drawing.clone();
                        let behind = drawing.anchor.is_some_and(|a| a.behind);
                        let mut ctx = self.ctx(true);
                        let mut out = Vec::new();
                        self.draw_drawing(&drawing, *rect, &mut ctx, &mut out);
                        if behind {
                            self.pg.back.extend(out);
                        } else {
                            self.pg.items.extend(out);
                        }
                    }
                }
            }
        }
        self.pg.y = bottom;
        self.pg.at_top = false;
        self.pg.prev = Some(Previous::of(&para.props));
    }

    fn record_para(&mut self, para: &Para, top: f32) {
        for (_, name) in &para.bookmarks {
            if self.pg.bookmarks.len() < 100_000 {
                self.pg.bookmarks.push((name.to_string(), top));
            }
        }
        if let Some(level) = para.props.outline {
            let title: String = para
                .text
                .chars()
                .filter(|c| !c.is_control() && *c != OBJECT)
                .take(200)
                .collect();
            let title = title.trim().to_string();
            if !title.is_empty() && self.pg.headings.len() < 100_000 {
                self.pg.headings.push((level, title));
            }
        }
    }

    pub(super) fn decor(
        &self,
        para: &Para,
        x: f32,
        width: f32,
        top: f32,
        bottom: f32,
    ) -> Vec<Item> {
        let props = &para.props;
        let has_border = props.borders[..4].iter().flatten().any(|b| b.visible());
        if props.shade.is_none() && !has_border {
            return Vec::new();
        }
        let left = x + props.ind_start.min(props.ind_start + props.first);
        let right = x + width - props.ind_end;
        let pad = |side: usize| props.borders[side].map_or(0.0, |b| b.space + b.width);
        let (t, b) = (top - pad(0), bottom + pad(2));
        let (l, r) = (left - pad(1), right + pad(3));
        let mut decor = Vec::new();
        if let Some(color) = props.shade {
            decor.push(Item {
                top: t,
                bottom: b,
                mark: Mark::Rect {
                    rect: Rect {
                        x: l,
                        y: t,
                        width: (r - l).max(0.0),
                        height: (b - t).max(0.0),
                    },
                    color,
                },
            });
        }
        let sides = [
            (0, (l, t), (r, t)),
            (2, (l, b), (r, b)),
            (1, (l, t), (l, b)),
            (3, (r, t), (r, b)),
        ];
        for (side, from, to) in sides {
            if let Some(border) = props.borders[side] {
                border_marks(&border, from, to, t, b, &mut decor);
            }
        }
        decor
    }
}

/// Room a paragraph's border takes beside its text: the gap and the line.
pub(super) fn border_pad(props: &ParaProps, side: usize) -> f32 {
    props.borders[side]
        .filter(|b| b.visible())
        .map_or(0.0, |b| b.space + b.width)
}

#[allow(dead_code)]
fn unused(_: Arc<()>) {}
