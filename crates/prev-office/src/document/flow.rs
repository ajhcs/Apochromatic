//! The text on its way down the page: where each paragraph and table goes,
//! which lines a page or a column holds, columns made equally long, and the
//! endnotes after the last page of the body.
//!
//! The rules follow ECMA-376 and what f-office (MIT, github.com/f-hq/f-office)
//! recorded of Word for Windows in its quirks.rs: a page that starts because
//! the text ran out drops the first paragraph's space before; the space between
//! two paragraphs is the larger of the one's after and the other's before;
//! automatic spacing is 14 points; the single line height is the taller of
//! the font's header and Windows lines. The code is our own.

use super::body::{Env, TopItem, next_top};
use super::floats::{Beside, Early, Excl};
use super::frag::{Ctx, Previous, Texts, decor, gap};
use super::marks::{Item, shift_all};
use super::model::*;
use super::numbering::Counters;
use super::page::{NOTE_RULE, NoteSlot};
use super::props::{BreakKind, SectPr};
use super::shared::Shared;
use super::text::{Dynamic, Line, LineEnd, ParaGeom, Shaped};
use super::xml::Reader;
use crate::types::Rect;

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
    /// The block the page starts with, in the body or among the endnotes.
    pub offset: usize,
    /// Where in that paragraph's text it starts.
    pub resume: u32,
    pub row: Option<RowAt>,
    /// The endnote the page starts in.
    pub endnote: Option<u32>,
    pub page: u32,
    /// The number shown on the page.
    pub number: i64,
    pub section: u32,
    pub section_start: bool,
    pub counters: Counters,
    /// Footnotes and endnotes counted so far.
    pub notes: [u32; 2],
    /// Numbered lines so far.
    pub lines: u32,
    /// How much of the first paragraph's space before is already taken by the
    /// one above the break; `None` when none of it is kept.
    pub above: Option<f32>,
    /// An empty page, before a section that starts on an even or odd one.
    pub blank: bool,
}

impl Restart {
    pub fn first() -> Self {
        Self {
            offset: 0,
            resume: 0,
            row: None,
            endnote: None,
            page: 0,
            number: 1,
            section: 0,
            section_start: true,
            counters: Counters::default(),
            notes: [0; 2],
            lines: 0,
            above: Some(0.0),
            blank: false,
        }
    }
}

/// How many pages there are, once every page is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Total {
    pub pages: usize,
    /// Those of the section the page is in.
    pub section: usize,
}

/// Stands for a number of pages that is not known yet.
pub(super) const UNKNOWN: &str = "\u{2026}";

pub struct PageOut {
    pub size: (f32, f32),
    pub back: Vec<Item>,
    pub items: Vec<Item>,
    pub next: Option<Restart>,
    pub headings: Vec<(u8, String)>,
    pub bookmarks: Vec<(String, f32)>,
    /// The page shows how many pages there are.
    pub asks_total: bool,
}

/// The page being made.
pub(super) struct Pg {
    pub width: f32,
    pub height: f32,
    pub sect: SectPr,
    pub cols: Vec<(f32, f32)>,
    pub col: usize,
    pub col_top: f32,
    /// How long the columns may be while they are made equally long.
    pub cap: f32,
    pub y: f32,
    /// The lowest any column of the section has come.
    pub low: f32,
    pub bottom: f32,
    pub back: Vec<Item>,
    /// How many of `back` do not belong to the text.
    pub headers: usize,
    pub items: Vec<Item>,
    /// The drawings before and behind the text, with their levels.
    pub placed: Vec<(i64, bool, Item)>,
    pub floats: Vec<Excl>,
    pub notes: Vec<NoteSlot>,
    pub notes_h: f32,
    pub prev: Option<Previous>,
    pub at_top: bool,
    pub headings: Vec<(u8, String)>,
    pub bookmarks: Vec<(String, f32)>,
    pub body_top: f32,
}

impl Pg {
    pub fn new(sect: SectPr) -> Self {
        Self {
            width: sect.width,
            height: sect.height,
            cols: vec![(sect.left, sect.width - sect.right)],
            col: 0,
            col_top: sect.top,
            cap: f32::INFINITY,
            y: sect.top,
            low: sect.top,
            bottom: sect.height - sect.bottom,
            back: Vec::new(),
            headers: 0,
            items: Vec::new(),
            placed: Vec::new(),
            floats: Vec::new(),
            notes: Vec::new(),
            notes_h: 0.0,
            prev: None,
            at_top: true,
            headings: Vec::new(),
            bookmarks: Vec::new(),
            body_top: sect.top,
            sect,
        }
    }

    /// The columns of a section start at `top`.
    pub fn start_columns(&mut self, top: f32) {
        self.col = 0;
        self.col_top = top;
        self.y = top;
        self.low = top;
        self.cap = f32::INFINITY;
    }
}

/// Why the text goes on elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Forced {
    /// There is no more room.
    No,
    /// The author asked for another column, or for another page.
    Column,
    Page,
}

pub(super) enum Placed {
    Done,
    Break {
        resume: u32,
        row: Option<RowAt>,
        /// Whether any of the block went here.
        any: bool,
        forced: Forced,
    },
}

/// Where the text goes on.
#[derive(Clone, Default)]
struct Cursor {
    offset: usize,
    resume: u32,
    row: Option<RowAt>,
}

/// How often a page is laid out again for drawings that text above their
/// anchors goes around.
const MAX_AGAIN: usize = 4;

pub struct Engine<'a> {
    pub sh: &'a Shared,
    pub env: Env<'a>,
    pub emit: bool,
    pub texts: Texts,
    pub(super) total: Option<Total>,
    pub(super) st: Restart,
    pub(super) sections: Vec<SectPr>,
    pub(super) pg: Pg,
    pub(super) reader: Reader<'a>,
    /// The mark the endnote being laid out starts with.
    mark: String,
    section_break: bool,
    balance: Option<Balance>,
    /// Drawings the text of this page goes around from its top on.
    pub(super) early: Vec<Early>,
    /// Such drawings met since, which ask for the page to be laid out again.
    pub(super) seen_early: Vec<Early>,
    /// Where the block being placed starts in the text.
    pub(super) para_at: usize,
    /// Where the page ends, for the drawing there has no room on it.
    stop: Option<usize>,
}

/// A saved place, to go back to when a chain of kept paragraphs cannot stay
/// on one page or columns are tried at another length.
struct Snap {
    offset: usize,
    items: usize,
    back: usize,
    placed: usize,
    floats: usize,
    notes: usize,
    notes_h: f32,
    y: f32,
    low: f32,
    col: usize,
    prev: Option<Previous>,
    at_top: bool,
    st: Restart,
    headings: usize,
    bookmarks: usize,
}

/// The search for the shortest columns that hold a section, which Word makes
/// equally long where the next one goes on below them.
struct Balance {
    start: Snap,
    cursor: Cursor,
    /// A length that is too short, and one that is enough.
    short: f32,
    enough: f32,
    settled: bool,
}

/// Lengths of columns closer than this are the same.
const EVEN: f32 = 2.0;

fn compatible(a: &SectPr, b: &SectPr) -> bool {
    (a.width - b.width).abs() < 1.0 && (a.height - b.height).abs() < 1.0
}

impl<'a> Engine<'a> {
    pub fn new(sh: &'a Shared, emit: bool, total: Option<Total>) -> Self {
        let env = Env {
            styles: &sh.styles,
            numbering: &sh.numbering,
            theme: &sh.theme,
            part: &sh.body,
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
            pg: Pg::new(SectPr::default()),
            reader: Reader::new(&sh.body.text),
            mark: String::new(),
            section_break: false,
            balance: None,
            early: Vec::new(),
            seen_early: Vec::new(),
            para_at: 0,
            stop: None,
        }
    }

    /// The text being laid out: the body's, or that of the endnotes.
    pub(super) fn text(&self) -> &'a str {
        &self.env.part.text
    }

    pub(super) fn in_notes(&self) -> bool {
        self.st.endnote.is_some()
    }

    pub(super) fn section_props(&mut self, index: usize) -> SectPr {
        while self.sections.len() <= index {
            let next = self.sections.len();
            self.sections.push(self.sh.section(next));
        }
        self.sections[index].clone()
    }

    pub(super) fn ctx(&self, emit: bool) -> Ctx<'a> {
        Ctx {
            shared: self.sh,
            emit,
            texts: self.texts.clone(),
            counters: Counters::default(),
            note_base: self.st.notes,
            note_format: self.note_formats(),
            note_mark: self.mark.clone(),
            grid: self.pg.sect.grid_pitch,
            default_tab: self.sh.settings.default_tab,
            depth: 0,
            origin: None,
        }
    }

    /// How far down text may come in this column.
    pub(super) fn limit(&self) -> f32 {
        (self.pg.bottom - self.pg.notes_h).min(self.pg.col_top + self.pg.cap)
    }

    fn snapshot(&self, offset: usize) -> Snap {
        Snap {
            offset,
            items: self.pg.items.len(),
            back: self.pg.back.len(),
            placed: self.pg.placed.len(),
            floats: self.pg.floats.len(),
            notes: self.pg.notes.len(),
            notes_h: self.pg.notes_h,
            y: self.pg.y,
            low: self.pg.low,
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
        self.pg.placed.truncate(snap.placed);
        self.pg.floats.truncate(snap.floats);
        self.pg.notes.truncate(snap.notes);
        self.pg.notes_h = snap.notes_h;
        self.pg.y = snap.y;
        self.pg.low = snap.low;
        self.pg.col = snap.col;
        self.pg.prev = snap.prev.clone();
        self.pg.at_top = snap.at_top;
        self.pg.headings.truncate(snap.headings);
        self.pg.bookmarks.truncate(snap.bookmarks);
        self.st = snap.st.clone();
    }

    /// Lays out the page `start` begins and says where the next one begins.
    pub fn run(&mut self, start: &Restart) -> PageOut {
        self.early.clear();
        self.stop = None;
        let mut out = self.lay_out(start);
        // Drawings change where the text above their anchors goes, and with
        // it which anchors are on the page.
        for _ in 0..MAX_AGAIN {
            if self.seen_early.is_empty() {
                break;
            }
            let found = std::mem::take(&mut self.seen_early);
            self.early.extend(found);
            out = self.lay_out(start);
            let reached = self.pg_end(&out);
            if let Some(lost) = self.early.iter().position(|early| early.at >= reached) {
                // Its anchor has no room beside it: both go on to the next
                // page, and the text above stays as it was.
                self.stop = Some(self.early[lost].at);
                self.early.truncate(lost);
                self.seen_early.clear();
                out = self.lay_out(start);
                self.seen_early.clear();
                break;
            }
        }
        self.seen_early.clear();
        out
    }

    /// Where in the text the page after `page` starts.
    fn pg_end(&self, page: &PageOut) -> usize {
        page.next.as_ref().map_or(usize::MAX, |next| {
            if next.resume > 0 {
                next.offset + 1
            } else {
                next.offset
            }
        })
    }

    fn lay_out(&mut self, start: &Restart) -> PageOut {
        self.st = start.clone();
        self.section_break = false;
        let next = if start.blank {
            self.pg = Pg::new(self.sh.section(start.section as usize));
            Some(Restart {
                page: start.page + 1,
                number: start.number + 1,
                blank: false,
                ..start.clone()
            })
        } else {
            self.begin_page();
            let early = self
                .early
                .iter()
                .flat_map(|early| early.around.iter().cloned());
            self.pg.floats.extend(early);
            if let Some(n) = start.endnote {
                self.open_endnote(n);
                let begins = n == 0 && start.offset == self.reader.position() && start.resume == 0;
                self.endnote_rule(!begins);
            }
            let next = self.fill(Cursor {
                offset: start.offset,
                resume: start.resume,
                row: start.row.clone(),
            });
            self.finish_page();
            next
        };
        let pg = &mut self.pg;
        PageOut {
            size: (pg.width, pg.height),
            back: std::mem::take(&mut pg.back),
            items: std::mem::take(&mut pg.items),
            next,
            headings: std::mem::take(&mut pg.headings),
            bookmarks: std::mem::take(&mut pg.bookmarks),
            asks_total: self.texts.asked.get(),
        }
    }

    /// Puts text on the page from `cursor` on until it is full, and says
    /// where the next page starts.
    fn fill(&mut self, mut cursor: Cursor) -> Option<Restart> {
        self.go_to(&cursor);
        self.watch_columns(&cursor);
        let mut keep: Option<Snap> = None;
        let mut chain = 0;
        loop {
            let at = self.reader.position();
            if self.stop == Some(at) && !self.pg.at_top && cursor.resume == 0 {
                let here = Cursor {
                    offset: at,
                    ..Cursor::default()
                };
                return Some(self.restart_at(here, None));
            }
            self.para_at = at;
            let row_at = cursor.row.take();
            if let Some(row) = &row_at {
                self.reader = Reader::from(self.text(), row.table);
            }
            let Some(item) = next_top(&mut self.reader, &self.env) else {
                keep = None;
                chain = 0;
                self.section_break = false;
                if self.next_endnote() {
                    continue;
                }
                return None;
            };
            if std::mem::take(&mut self.section_break) {
                if let Some(again) = self.even_columns(true) {
                    cursor = again;
                    keep = None;
                    chain = 0;
                    continue;
                }
                if let Some(next) = self.next_section(at) {
                    return Some(next);
                }
                let here = Cursor {
                    offset: at,
                    ..Cursor::default()
                };
                self.watch_columns(&here);
            }
            let before = self.snapshot(at);
            let resume = std::mem::take(&mut cursor.resume);
            let mut keeps = false;
            let placed = match item {
                TopItem::Block(Block::Para(para)) => match para.props.frame {
                    Some(frame) if resume == 0 => self.place_frame(para, &frame),
                    _ => {
                        keeps = para.props.keep_next && chain < 8;
                        let placed = self.place_para(&para, resume);
                        if matches!(placed, Placed::Done) && para.section.is_some() {
                            self.st.section += 1;
                            self.section_break = true;
                            self.st.section_start = false;
                        }
                        placed
                    }
                },
                TopItem::Block(Block::Table(_)) => Placed::Done,
                TopItem::Table(head) => {
                    let floating = head.pr.floating.filter(|_| row_at.is_none());
                    floating
                        .and_then(|frame| self.place_floating(&frame, at))
                        .unwrap_or_else(|| self.place_table(*head, at, row_at))
                }
            };
            let Placed::Break {
                resume,
                row,
                any,
                forced,
            } = placed
            else {
                if keeps {
                    keep.get_or_insert(before);
                    chain += 1;
                } else {
                    keep = None;
                    chain = 0;
                }
                continue;
            };
            chain = 0;
            // Paragraphs kept with this one move with it.
            let kept = keep.take().filter(|snap| !any && !snap.at_top);
            cursor = if let Some(snap) = kept {
                self.restore(&snap);
                Cursor {
                    offset: snap.offset,
                    ..Cursor::default()
                }
            } else {
                // A paragraph that is all here leaves the next page to start
                // with the block after it.
                let whole = any && resume == 0 && row.is_none();
                let offset = if whole { self.reader.position() } else { at };
                Cursor {
                    offset,
                    resume,
                    row,
                }
            };
            if forced != Forced::Page && self.next_column(forced) {
                self.go_to(&cursor);
                continue;
            }
            if let Some(again) = self.even_columns(false) {
                cursor = again;
                continue;
            }
            return Some(self.restart_at(cursor, self.above(forced)));
        }
    }

    fn go_to(&mut self, cursor: &Cursor) {
        self.reader = Reader::from(self.text(), cursor.offset);
    }

    /// What a paragraph after a break keeps of its space before: nothing on a
    /// new page, unless the document is laid out as Word did before 2013 and
    /// its author asked for the page (f-office quirks.rs,
    /// `PageBreakBeforeSpace`).
    fn above(&self, forced: Forced) -> Option<f32> {
        (forced != Forced::No && self.sh.settings.compat_mode < 15).then_some(0.0)
    }

    fn restart_at(&self, cursor: Cursor, above: Option<f32>) -> Restart {
        Restart {
            offset: cursor.offset,
            resume: cursor.resume,
            row: cursor.row,
            page: self.st.page + 1,
            number: self.st.number + 1,
            section_start: false,
            notes: [self.notes_on_next(), self.st.notes[1]],
            above,
            blank: false,
            ..self.st.clone()
        }
    }

    /// Starts the section whose first block is at `at`: on this page, or by
    /// saying how the next page starts.
    fn next_section(&mut self, at: usize) -> Option<Restart> {
        let next = self.section_props(self.st.section as usize);
        let kind = next.kind;
        if kind == BreakKind::Continuous && compatible(&self.pg.sect, &next) {
            self.begin_continuous(next);
            return None;
        }
        let start = next.page_start.map(i64::from);
        if kind == BreakKind::NextColumn && next.columns > 1 && self.next_column(Forced::Column) {
            return None;
        }
        let here = Cursor {
            offset: at,
            ..Cursor::default()
        };
        let last = self.pg.prev.as_ref().map_or(0.0, Previous::space);
        let mut again = self.restart_at(here, Some(last));
        again.section_start = true;
        // The number the section starts with, on the side it asks for.
        let odd = |number: i64| number % 2 != 0;
        let wants = match kind {
            BreakKind::EvenPage => Some(false),
            BreakKind::OddPage => Some(true),
            _ => None,
        };
        if let Some(side) = wants {
            let mut number = start.unwrap_or(again.number);
            if odd(number) != side && start.is_none() {
                number += 1;
            }
            again.blank = odd(number) == odd(self.st.number);
        }
        Some(again)
    }

    fn next_column(&mut self, forced: Forced) -> bool {
        if self.pg.col + 1 >= self.pg.cols.len() {
            return false;
        }
        if forced == Forced::Column {
            // Columns the author broke stay as they are.
            self.balance = None;
            self.pg.cap = f32::INFINITY;
        }
        self.close_box();
        self.pg.col += 1;
        self.pg.y = self.pg.col_top;
        self.pg.at_top = true;
        self.pg.prev = None;
        // Below other text of the page the space stays.
        let low = self.pg.col_top > self.pg.body_top + 0.5;
        self.st.above = if low { Some(0.0) } else { self.above(forced) };
        true
    }

    /// Remembers where the columns of a section start on this page when they
    /// are to be made equally long.
    fn watch_columns(&mut self, cursor: &Cursor) {
        self.balance = None;
        let section = self.st.section as usize;
        let on_page = self.section_props(section + 1).kind == BreakKind::Continuous;
        if self.pg.cols.len() > 1 && on_page && !self.in_notes() {
            self.balance = Some(Balance {
                start: self.snapshot(cursor.offset),
                cursor: cursor.clone(),
                short: 0.0,
                enough: f32::INFINITY,
                settled: false,
            });
        }
    }

    /// Takes note of whether the section fitted its columns, and goes back to
    /// its start when another length is to be tried.
    fn even_columns(&mut self, fitted: bool) -> Option<Cursor> {
        let balance = self.balance.as_mut()?;
        if balance.settled || (!fitted && self.pg.cap.is_infinite()) {
            self.balance = None;
            return None;
        }
        if fitted {
            // What is too tall for a column stands in it all the same, and
            // must not keep the search from closing in.
            balance.enough = (self.pg.low - self.pg.col_top).min(self.pg.cap);
        } else {
            balance.short = self.pg.cap;
        }
        let cap = if balance.enough - balance.short < EVEN {
            balance.settled = true;
            balance.enough + 0.1
        } else {
            (balance.enough + balance.short) / 2.0
        };
        let cursor = balance.cursor.clone();
        let balance = self.balance.take()?;
        self.restore(&balance.start);
        self.balance = Some(balance);
        self.pg.cap = cap;
        self.section_break = false;
        self.go_to(&cursor);
        Some(cursor)
    }

    /// Turns to the endnotes, or from one to the next.
    fn next_endnote(&mut self) -> bool {
        let n = self.st.endnote.map_or(0, |n| n + 1);
        if n == 0 {
            self.balance = None;
            self.pg.cap = f32::INFINITY;
        }
        let found = self.open_endnote(n);
        if found && n == 0 {
            self.endnote_rule(false);
        }
        found
    }

    fn open_endnote(&mut self, n: u32) -> bool {
        let Some((part, start, number)) = self.sh.endnote(n as usize) else {
            return false;
        };
        self.st.endnote = Some(n);
        self.env.part = part;
        self.mark = match number {
            0 => String::new(),
            number => self.note_mark(true, number),
        };
        self.reader = Reader::from(self.text(), start);
        true
    }

    /// The rule above the first endnote, or the longer one above those that go
    /// on from the page before. Where no line fits below it the notes start
    /// on the next page.
    fn endnote_rule(&mut self, goes_on: bool) {
        let mut y = self.pg.y;
        self.close_box();
        if let Some(prev) = self.pg.prev.take() {
            y += prev.space();
        }
        let sep = self.sep();
        if y + 2.0 * sep > self.limit() {
            self.pg.y = self.limit();
            return;
        }
        let (left, right) = self.pg.cols[self.pg.col];
        if self.emit {
            let width = right - left;
            let short = width.min(NOTE_RULE);
            self.separator(left, y, if goes_on { width } else { short });
        }
        self.pg.y = y + sep;
        self.pg.low = self.pg.low.max(self.pg.y);
    }

    pub(super) fn place_para(&mut self, para: &Para, resume: u32) -> Placed {
        let props = &*para.props;
        // An empty paragraph that only carries the end of a section before a
        // continuous one shows nothing, and the spacing carries on (f-office
        // quirks.rs, `ContinuousSectionEnd`).
        if para.only_ends_section() && !self.pg.at_top {
            let next = self.section_props(self.st.section as usize + 1);
            if next.kind == BreakKind::Continuous {
                return Placed::Done;
            }
        }
        if props.page_break_before && resume == 0 && !self.pg.at_top {
            return Placed::Break {
                resume: 0,
                row: None,
                any: false,
                forced: Forced::Page,
            };
        }
        let mut counters = self.st.counters.clone();
        let label = (resume == 0)
            .then(|| self.label_for(para, &mut counters))
            .flatten();
        let col = self.pg.cols[self.pg.col];
        let space = if resume > 0 {
            0.0
        } else if self.pg.at_top {
            let left = |above: f32| (gap(None, props) - above).max(0.0);
            let above = self.st.above.filter(|_| !props.before_auto);
            above.map_or(0.0, left)
        } else {
            gap(self.pg.prev.as_ref(), props)
        };
        let joined = self
            .pg
            .prev
            .as_ref()
            .filter(|_| resume == 0 && !self.pg.at_top)
            .and_then(|prev| prev.joins(props));
        // The foot of a box is left out where the box goes on.
        let mut y = self.pg.y + space - joined.map_or(0.0, |_| border_pad(props, 2));
        let floats = self.pg.floats.len();
        let mut places = Vec::new();
        if resume == 0 {
            y += pad_above(props, joined.is_some());
        }
        if para.starts_at(resume) {
            // Floating objects take room before the lines are broken.
            places = self.anchor_drawings(para, resume, y);
        }
        let formats = self.note_formats();
        let dynamic = Dynamic {
            page: &self.texts.page,
            pages: &self.texts.pages,
            section: &self.texts.section,
            section_pages: &self.texts.section_pages,
            asked: &self.texts.asked,
            note_base: self.st.notes,
            note_format: [&formats[0], &formats[1]],
            note_mark: &self.mark,
        };
        let geom = ParaGeom {
            width: col.1 - col.0,
            default_tab: self.sh.settings.default_tab,
            grid: self.pg.sect.grid_pitch,
        };
        let mut shaped = Shaped::new(self.sh, para, resume, label.as_ref(), &dynamic, &geom);
        let mut flowing = Flowing {
            para,
            resume,
            lines: Vec::new(),
            places,
            counters,
            joined,
        };
        let mut beside = Beside::default();
        loop {
            let lines = &flowing.lines;
            let next = beside.next(&self.pg.floats, &mut shaped, col, y, self.emit);
            let Some((line, at, low)) = next else { break };
            // Notes of the lines before this one are not placed yet.
            let earlier = lines.iter().flat_map(|(line, _)| &line.notes);
            let limit = self.limit() - self.notes_height_of(earlier.chain(&line.notes));
            let alone = lines.is_empty() && self.pg.at_top;
            if !alone && at + line.fit > limit + 0.01 {
                if para.only_ends_section() {
                    // Word makes no page for it alone.
                    self.pg.floats.truncate(floats);
                    return Placed::Done;
                }
                let last = line.end == LineEnd::Last && shaped.done();
                let kept = cut_after(props, lines, last, resume, !self.pg.at_top);
                flowing.lines.truncate(kept);
                let Some((last, _)) = flowing.lines.last() else {
                    self.pg.floats.truncate(floats);
                    return Placed::Break {
                        resume,
                        row: None,
                        any: false,
                        forced: Forced::No,
                    };
                };
                let resume = last.text_end;
                self.commit(flowing);
                return Placed::Break {
                    resume,
                    row: None,
                    any: true,
                    forced: Forced::No,
                };
            }
            y = low;
            let forced = match line.end {
                LineEnd::PageBreak => Forced::Page,
                LineEnd::ColumnBreak => Forced::Column,
                _ => Forced::No,
            };
            let end = line.text_end;
            flowing.lines.push((line, at));
            if forced != Forced::No {
                let more = !shaped.done();
                self.commit(flowing);
                let needless = !more
                    && (para.section.is_some() || !self.more_follows() || self.section_ends_next());
                if needless {
                    return Placed::Done;
                }
                return Placed::Break {
                    resume: if more { end } else { 0 },
                    row: None,
                    any: true,
                    forced,
                };
            }
        }
        self.commit(flowing);
        self.pg.y += border_pad(props, 2);
        Placed::Done
    }

    /// Puts the lines of a paragraph on the page.
    fn commit(&mut self, flowing: Flowing<'_>) {
        let para = flowing.para;
        let col = self.pg.cols[self.pg.col];
        let first_item = self.pg.items.len();
        let top = flowing.lines.first().map_or(self.pg.y, |line| line.1);
        let mut bottom = self.pg.y;
        let ctx = self.ctx(self.emit);
        for (line, y) in flowing.lines {
            bottom = bottom.max(y + line.height);
            if self.emit {
                let mut marks = line.marks;
                shift_all(&mut marks, col.0, y);
                for item in &mut marks {
                    item.top = y;
                    item.bottom = y + line.height;
                }
                self.fill_drawings(&mut marks, &ctx);
                self.pg.items.extend(marks);
            }
            for note in &line.notes {
                self.add_note(*note);
            }
            if para.props.line_numbers {
                self.number_line(col, y, line.height);
            }
        }
        let mut closing = Vec::new();
        if self.emit {
            let ends = (top, bottom);
            let (decor, last) = decor(&para.props, col.0, col.1 - col.0, ends, flowing.joined);
            self.pg.items.splice(first_item..first_item, decor);
            closing = last;
        }
        if flowing.joined.is_none() {
            self.close_box();
        }
        self.st.counters = flowing.counters;
        if flowing.resume == 0 {
            self.record_para(para, top);
        }
        if self.emit && para.starts_at(flowing.resume) {
            self.draw_anchored(para, flowing.resume, &flowing.places);
        }
        if para.starts_at(flowing.resume) && !flowing.places.is_empty() {
            self.note_early(para, flowing.resume, &flowing.places, top);
        }
        self.pg.y = bottom;
        self.pg.low = self.pg.low.max(bottom);
        self.pg.at_top = false;
        self.pg.prev = Some(Previous {
            props: para.props.clone(),
            open: Some(bottom),
            closing,
        });
    }

    /// Ends the box around the last paragraph with its rule.
    pub(super) fn close_box(&mut self) {
        if let Some(prev) = &mut self.pg.prev {
            prev.open = None;
            self.pg.items.append(&mut prev.closing);
        }
    }

    /// Notes the bookmarks and the heading of a paragraph.
    pub(super) fn record_para(&mut self, para: &Para, top: f32) {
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
}

/// A paragraph on its way onto the page.
struct Flowing<'p> {
    para: &'p Para,
    resume: u32,
    lines: Vec<(Line, f32)>,
    /// Where its anchored drawings go.
    places: Vec<Rect>,
    counters: Counters,
    /// Where the text of the paragraph above ends, when both stand in one box.
    joined: Option<f32>,
}

/// How many of `lines` stay on this page when the next one does not fit.
fn cut_after(
    props: &ParaProps,
    lines: &[(Line, f32)],
    next_is_last: bool,
    resume: u32,
    other_content: bool,
) -> usize {
    let n = lines.len();
    if !other_content {
        return n;
    }
    let starts_here = resume == 0;
    if props.keep_lines && starts_here {
        return 0;
    }
    if props.widow {
        if starts_here && n == 1 {
            return 0;
        }
        if next_is_last && n >= 2 {
            return if n > 2 || !starts_here { n - 1 } else { 0 };
        }
    }
    n
}

/// The same above it: in the box of the paragraph above, for the line that
/// stands between the two.
pub(super) fn pad_above(props: &ParaProps, joined: bool) -> f32 {
    border_pad(props, if joined { 4 } else { 0 })
}

/// Room a paragraph's border takes beside its text: the gap and the line.
pub(super) fn border_pad(props: &ParaProps, side: usize) -> f32 {
    props.borders[side]
        .filter(|b| b.visible())
        .map_or(0.0, |b| b.space + b.width)
}
