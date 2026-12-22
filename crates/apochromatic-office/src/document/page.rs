//! A page around its text: its size and columns, headers and footers that
//! push the text, borders, the notes at its foot.

use std::rc::Rc;

use super::flow::{Engine, Pg, UNKNOWN};
use super::frag::{Previous, Texts, border_marks};
use super::marks::{Item, Mark, shift_all};
use super::model::NoteRef;
use super::numbering::number_text;
use super::props::{LineRestart, Name, PageBorders, PartKind, PartWhich, SectPr};
use crate::types::{Color, Rect};

/// The length of the rule above notes.
pub(super) const NOTE_RULE: f32 = 144.0;
/// Distance of line numbers from the text where the file states none.
const NUMBER_GAP: f32 = 18.0;
const NUMBER_GAP_COLUMNS: f32 = 9.0;

/// A footnote on the page.
pub(super) struct NoteSlot {
    pub id: i64,
    pub number: u32,
    pub height: f32,
}

/// The columns of a section in the text area from `left`, `width` wide.
fn columns(sect: &SectPr, left: f32, width: f32) -> Vec<(f32, f32)> {
    let count = sect.columns.max(1) as usize;
    let mut found = Vec::with_capacity(count);
    if sect.equal || sect.column_list.len() < count {
        let gap = sect.column_space;
        let each = ((width - gap * (count as f32 - 1.0)) / count as f32).max(10.0);
        for n in 0..count {
            let x = left + n as f32 * (each + gap);
            found.push((x, x + each));
        }
    } else {
        let mut x = left;
        for column in sect.column_list.iter().take(count) {
            found.push((x, x + column.width.max(10.0)));
            x += column.width + column.space;
        }
    }
    if sect.rtl {
        found.reverse();
    }
    found
}

/// The left edge and the width of a section's text.
fn text_area(sect: &SectPr) -> (f32, f32) {
    let left = sect.left + sect.gutter;
    (left, (sect.width - left - sect.right).max(36.0))
}

impl Engine<'_> {
    pub(super) fn begin_page(&mut self) {
        let index = self.st.section as usize;
        let sect = self.section_props(index);
        if self.st.section_start {
            if let Some(start) = sect.page_start {
                self.st.number = i64::from(start);
            }
            self.begin_section(&sect);
        }
        if sect
            .line_numbers
            .is_some_and(|n| n.restart == LineRestart::Page)
        {
            self.st.lines = 0;
        }
        let total = |count: Option<usize>| count.map_or(UNKNOWN.into(), |n| n.to_string());
        let number = self.st.number.clamp(0, i64::from(u32::MAX)) as u32;
        self.texts = Texts {
            page: number_text(sect.page_format.as_deref().unwrap_or("decimal"), number),
            pages: total(self.total.map(|total| total.pages)),
            section: (index + 1).to_string(),
            section_pages: total(self.total.map(|total| total.section)),
            asked: Rc::default(),
        };
        self.pg = Pg::new(sect);
        self.page_background();
        self.headers(index);
        self.pg.headers = self.pg.back.len();
    }

    /// Counters that start again with a section.
    pub(super) fn begin_section(&mut self, sect: &SectPr) {
        let numbers = &sect.notes[0];
        let first = self.st.section == 0 && self.st.notes[0] == 0;
        if numbers.restart.as_deref() == Some("eachSect") || first {
            self.st.notes[0] = self.notes_before();
        }
        if sect
            .line_numbers
            .is_some_and(|n| n.restart == LineRestart::Section)
        {
            self.st.lines = 0;
        }
    }

    /// The number before that of the first footnote.
    fn notes_before(&self) -> u32 {
        let start = self.pg.sect.notes[0]
            .start
            .or(self.sh.settings.notes[0].start);
        start.map_or(0, |start| start.saturating_sub(1))
    }

    /// The footnotes counted when a page starts after this one.
    pub(super) fn notes_on_next(&self) -> u32 {
        let own = self.pg.sect.notes[0].restart.as_deref();
        let restart = own.or(self.sh.settings.notes[0].restart.as_deref());
        if restart == Some("eachPage") {
            self.notes_before()
        } else {
            self.st.notes[0]
        }
    }

    fn page_background(&mut self) {
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: self.pg.width,
            height: self.pg.height,
        };
        if let Some(color) = self.sh.background.filter(|_| self.emit) {
            self.pg.back.push(Item {
                top: 0.0,
                bottom: rect.height,
                mark: Mark::Rect { rect, color },
            });
        }
        if let Some(drawing) = self.sh.background_fill.as_ref().filter(|_| self.emit) {
            self.pg.back.push(Item {
                top: 0.0,
                bottom: rect.height,
                mark: Mark::Drawing {
                    drawing: drawing.clone(),
                    rect,
                    text: Vec::new(),
                },
            });
        }
        if let Some(borders) = self.pg.sect.page_borders.filter(|_| self.emit) {
            let shown = if self.st.section_start {
                borders.first
            } else {
                borders.others
            };
            if shown {
                self.page_borders(&borders);
            }
        }
    }

    fn page_borders(&mut self, borders: &PageBorders) {
        let (left, width) = text_area(&self.pg.sect);
        let space = borders
            .sides
            .map(|side| side.map_or(0.0, |border| border.space + border.width / 2.0));
        let (x0, y0, x1, y1) = if borders.from_edge {
            (
                space[1],
                space[0],
                self.pg.width - space[3],
                self.pg.height - space[2],
            )
        } else {
            (
                left - space[1],
                self.pg.sect.top - space[0],
                left + width + space[3],
                self.pg.height - self.pg.sect.bottom + space[2],
            )
        };
        let ends = [
            ((x0, y0), (x1, y0)),
            ((x0, y0), (x0, y1)),
            ((x0, y1), (x1, y1)),
            ((x1, y0), (x1, y1)),
        ];
        for (side, (from, to)) in borders.sides.iter().zip(ends) {
            if let Some(border) = side {
                border_marks(border, from, to, y0, y1, &mut self.pg.back);
            }
        }
    }

    /// Draws the header and footer, and finds the room they leave the text.
    fn headers(&mut self, index: usize) {
        let sect = self.pg.sect.clone();
        let which = if sect.title_page && self.st.section_start {
            PartWhich::First
        } else if self.sh.settings.even_odd && self.st.number % 2 == 0 {
            PartWhich::Even
        } else {
            PartWhich::Default
        };
        let sections: Vec<SectPr> = (0..=index).map(|i| self.section_props(i)).collect();
        let (left, width) = text_area(&sect);
        let mut top = sect.top;
        let mut bottom = self.pg.height - sect.bottom;
        for kind in [PartKind::Header, PartKind::Footer] {
            let Some(part) = self.sh.header_footer(&sections, index, kind, which) else {
                continue;
            };
            let blocks = self.sh.part_blocks(&part, &self.env);
            let mut ctx = self.ctx(self.emit && kind == PartKind::Header);
            ctx.origin = Some((left, sect.header));
            let mut frag = self.frag(&blocks, width, &mut ctx);
            let y = match kind {
                PartKind::Header => {
                    if !sect.holds[0] {
                        top = top.max(sect.header + frag.height);
                    }
                    sect.header
                }
                PartKind::Footer => {
                    // It stands on its foot, so its height comes first.
                    let y = self.pg.height - sect.footer - frag.height;
                    if !sect.holds[1] {
                        bottom = bottom.min(y);
                    }
                    if self.emit {
                        ctx = self.ctx(true);
                        ctx.origin = Some((left, y));
                        frag = self.frag(&blocks, width, &mut ctx);
                    }
                    y
                }
            };
            shift_all(&mut frag.items, left, y);
            self.pg.back.extend(frag.items);
        }
        self.pg.body_top = top;
        self.pg.bottom = bottom.max(top + 20.0);
        self.pg.cols = columns(&sect, left, width);
        self.pg.start_columns(top);
        self.pg.at_top = true;
    }

    /// Goes on with the next section on the same page.
    pub(super) fn begin_continuous(&mut self, next: SectPr) {
        self.close_box();
        self.column_rules();
        self.begin_section(&next);
        let (left, width) = text_area(&next);
        self.pg.cols = columns(&next, left, width);
        self.pg.sect = next;
        self.pg.start_columns(self.pg.low);
        // The other columns start level with the text of the first.
        self.pg.col_top += self.pg.prev.as_ref().map_or(0.0, Previous::space);
        self.pg.at_top = false;
    }

    pub(super) fn finish_page(&mut self) {
        self.close_box();
        self.column_rules();
        self.pg.placed.sort_by_key(|(level, _, _)| *level);
        for (_, behind, item) in std::mem::take(&mut self.pg.placed) {
            if behind {
                self.pg.back.push(item);
            } else {
                self.pg.items.push(item);
            }
        }
        self.align_down();
        if !self.pg.notes.is_empty() && self.emit {
            self.draw_notes();
        }
    }

    /// Moves the text of a page that is centered or stands at the foot.
    fn align_down(&mut self) {
        let room = self.pg.bottom - self.pg.notes_h - self.pg.low;
        let shift = match self.pg.sect.vertical_align {
            1 => room / 2.0,
            2 => room,
            _ => return,
        };
        if shift > 0.0 {
            shift_all(&mut self.pg.items, 0.0, shift);
            let headers = self.pg.headers;
            shift_all(&mut self.pg.back[headers..], 0.0, shift);
            for (_, y) in &mut self.pg.bookmarks {
                *y += shift;
            }
        }
    }

    fn draw_notes(&mut self) {
        let left = self.pg.cols[0]
            .0
            .min(self.pg.cols[self.pg.cols.len() - 1].0);
        let width = self.text_width();
        let mut y = self.pg.bottom - self.pg.notes_h;
        self.separator(left, y, width.min(NOTE_RULE));
        y += self.sep();
        for slot in std::mem::take(&mut self.pg.notes) {
            let Some(blocks) = self.sh.note(slot.id, false, &self.env) else {
                continue;
            };
            let mut ctx = self.ctx(true);
            ctx.note_mark = self.note_mark(false, slot.number);
            let mut items = self.frag(&blocks, width, &mut ctx).items;
            shift_all(&mut items, left, y);
            self.pg.items.extend(items);
            y += slot.height;
        }
    }

    /// The rule that sets notes apart, in the middle of its line.
    pub(super) fn separator(&mut self, x: f32, y: f32, width: f32) {
        let rect = Rect {
            x,
            y: y + self.sep() / 2.0,
            width,
            height: 0.5,
        };
        self.pg.items.push(Item {
            top: rect.y,
            bottom: rect.y + 0.5,
            mark: Mark::Rect {
                rect,
                color: Color::BLACK,
            },
        });
    }

    /// The lines between the columns of the section that ends here.
    fn column_rules(&mut self) {
        if !self.emit || !self.pg.sect.separator {
            return;
        }
        let (top, bottom) = (self.pg.col_top, self.pg.low);
        for pair in self.pg.cols.windows(2) {
            let x = (pair[0].1.min(pair[1].1) + pair[0].0.max(pair[1].0)) / 2.0;
            self.pg.items.push(Item {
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

    /// Counts a line of text, and draws its number beside it.
    pub(super) fn number_line(&mut self, column: (f32, f32), top: f32, height: f32) {
        let Some(numbers) = self.pg.sect.line_numbers else {
            return;
        };
        self.st.lines += 1;
        let number = self.st.lines + numbers.start;
        if !self.emit || !number.is_multiple_of(numbers.every) {
            return;
        }
        let flat = self.sh.styles.paragraph(None);
        let size = flat.rpr.size.unwrap_or(10.0);
        let family = flat.rpr.fonts[0].as_deref().unwrap_or("Times New Roman");
        let face = self.sh.face(family, false, false);
        let text = number.to_string();
        let glyphs = face.shape_plain(&text, false);
        let width = glyphs.iter().map(|g| g.advance).sum::<f32>() * size;
        let usual = if self.pg.cols.len() > 1 {
            NUMBER_GAP_COLUMNS
        } else {
            NUMBER_GAP
        };
        let bottom = top + height;
        self.pg.items.push(Item {
            top,
            bottom,
            mark: Mark::Glyphs {
                x: column.0 - numbers.distance.unwrap_or(usual) - width,
                y: bottom - (face.descent + face.line_gap) * size,
                face,
                size,
                glyphs,
                text,
                color: Color::BLACK,
            },
        });
    }

    /// Room for the line that sets the notes apart: a single line of the
    /// default paragraph font, with the rule in its middle.
    pub(super) fn sep(&self) -> f32 {
        let flat = self.sh.styles.paragraph(None);
        flat.rpr.size.unwrap_or(10.0) * 1.17
    }

    /// How footnotes and endnotes are numbered here.
    pub(super) fn note_formats(&self) -> [Name; 2] {
        ["decimal", "lowerRoman"].map(|usual| {
            let kind = usize::from(usual != "decimal");
            let own = self.pg.sect.notes[kind].format.clone();
            own.or_else(|| self.sh.settings.notes[kind].format.clone())
                .unwrap_or_else(|| Name::from(usual))
        })
    }

    /// The mark of note `number`, as its reference and its own text show it.
    pub(super) fn note_mark(&self, end: bool, number: u32) -> String {
        number_text(&self.note_formats()[usize::from(end)], number)
    }

    fn note_height(&self, id: i64, number: u32) -> f32 {
        let width = self.text_width();
        let key = (id, false, width.to_bits());
        if let Some(found) = self.sh.note_height_cached(key) {
            return found;
        }
        let Some(blocks) = self.sh.note(id, false, &self.env) else {
            return 0.0;
        };
        let mut ctx = self.ctx(false);
        ctx.note_mark = self.note_mark(false, number);
        let made = self.frag(&blocks, width, &mut ctx);
        let height = made.height + made.tail;
        self.sh.note_height_store(key, height);
        height
    }

    /// Counts a note and makes room for it at the foot of the page. An
    /// endnote takes none: it is shown where the text ends.
    pub(super) fn add_note(&mut self, note: NoteRef) {
        if !note.custom {
            self.st.notes[usize::from(note.end)] += 1;
        }
        if note.end {
            return;
        }
        let number = self.st.notes[0];
        let height = self.note_height(note.id, number);
        if self.pg.notes.is_empty() {
            self.pg.notes_h += self.sep();
        }
        self.pg.notes_h += height;
        self.pg.notes.push(NoteSlot {
            id: note.id,
            number,
            height,
        });
    }

    /// The room `notes` need at the foot of the page.
    pub(super) fn notes_height_of<'n>(&self, notes: impl Iterator<Item = &'n NoteRef>) -> f32 {
        let mut number = self.st.notes[0];
        let mut total = 0.0;
        for note in notes.filter(|note| !note.end) {
            number += 1;
            if total == 0.0 && self.pg.notes.is_empty() {
                total += self.sep();
            }
            total += self.note_height(note.id, number);
        }
        total
    }

    /// The width of all the columns together.
    pub(super) fn text_width(&self) -> f32 {
        let left = self.pg.cols.iter().map(|c| c.0).fold(f32::MAX, f32::min);
        let right = self.pg.cols.iter().map(|c| c.1).fold(f32::MIN, f32::max);
        right - left
    }
}
