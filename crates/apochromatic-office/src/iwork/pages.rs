//! Flows the text of a Pages document over its pages.
//!
//! Only where each page starts is kept. A page is laid out again when it is
//! drawn, so a long document costs little memory, and its pages can be
//! counted a few milliseconds at a time.

use std::cell::Cell;
use std::sync::Arc;

use apochromatic_iwork::model::{
    self, Align, Break, Columns, Content, Drawable, Frame, Margin, OBJECT, Pages, ParaStyle,
    Section, Start, Story, Table, WrapKind,
};

use super::draw::{self, Painter};
use super::table::Grid;
use super::text::Set;
use crate::text::layout::set::{Place, Setting, Step};
use crate::text::lines::Span;
use crate::types::{Affine, Color, Rect};

pub const MAX_PAGES: usize = 100_000;
/// Objects may fill this many pages before the text goes on.
const MAX_STUCK: usize = 50;
const MAX_OUTLINE: usize = 20_000;
/// Room above the first footnote and between them.
const NOTE_GAP: f32 = 8.0;

/// Where a page starts.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cursor {
    paragraph: usize,
    place: Place,
    /// The first row of a table that goes on.
    row: u32,
    /// The break before the paragraph was made already.
    broken: bool,
    section: usize,
    /// Counted from the start of the section.
    in_section: usize,
    /// The number printed on the page.
    number: u32,
    /// An empty page, so that a section starts on the right side.
    blank: bool,
}

/// A heading, how deep it is, and the page it is on.
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub page: usize,
}

/// A document and the pages found so far.
pub struct Flow {
    pages: Pages,
    starts: Vec<Cursor>,
    pub done: bool,
    pub outline: Vec<Heading>,
}

struct Rows<'s> {
    table: &'s Table,
    grid: Grid,
    rows: std::ops::Range<u32>,
    at: (f32, f32),
    header: bool,
    name: bool,
}

struct Obstacle {
    area: Rect,
    kind: WrapKind,
}

#[derive(Default)]
struct Sheet<'s> {
    lines: Vec<Set>,
    tables: Vec<Rows<'s>>,
    notes: Vec<usize>,
    /// Objects that hang on the text of the page.
    objects: Vec<(&'s Drawable, Frame)>,
}

enum End {
    Full,
    Page,
    Column,
    Section(usize),
    Done,
}

/// One column being filled.
struct Column {
    x: f32,
    width: f32,
    top: f32,
    bottom: f32,
}

/// A line of the column being filled, and what it takes to undo it.
struct Trace {
    paragraph: usize,
    before: Place,
    lines: usize,
    notes: usize,
}

fn band_height(painter: &mut Painter<'_, '_>, band: &model::Band, width: f32) -> f32 {
    let mut tallest = 0.0f32;
    for story in band.iter().filter(|story| !story.is_blank()) {
        tallest = tallest.max(painter.story_height(story, width));
    }
    tallest
}

/// The one object a paragraph consists of, if it is a table.
fn lone_table(paragraph: &model::Paragraph) -> Option<&Table> {
    let blank = |c: char| c == OBJECT || c.is_whitespace();
    if paragraph.inlines.is_empty() || !paragraph.text.chars().all(blank) {
        return None;
    }
    let mut found = None;
    for inline in &paragraph.inlines {
        match inline {
            model::Inline::Floating { .. } => {}
            model::Inline::Object(object) if found.is_none() => match &object.content {
                Content::Table(table) => found = Some(&**table),
                _ => return None,
            },
            _ => return None,
        }
    }
    found
}

impl Flow {
    pub fn new(mut pages: Pages) -> Self {
        if let Some(body) = pages.body.as_mut().filter(|_| pages.endnotes) {
            let notes = std::mem::take(&mut body.footnotes);
            body.paragraphs
                .extend(notes.into_iter().flat_map(|note| note.paragraphs));
        }
        if pages.sections.is_empty() {
            pages.sections.push(Section::default());
        }
        let first = Cursor {
            number: pages.sections[0].number.unwrap_or(1),
            broken: true,
            ..Cursor::default()
        };
        let done = pages.body.is_none();
        Self {
            pages,
            starts: vec![first],
            done,
            outline: Vec::new(),
        }
    }

    pub fn size(&self) -> (f32, f32) {
        (self.pages.width, self.pages.height)
    }

    pub fn count(&self) -> usize {
        if !self.done {
            return self.starts.len();
        }
        let last = self.pages.floating.iter().map(|(page, ..)| page + 1).max();
        self.starts.len().max(last.unwrap_or(0).min(MAX_PAGES))
    }

    /// The number printed on a page, where it is not its position.
    pub fn label(&self, page: usize) -> Option<String> {
        let cursor = self.starts.get(page)?;
        let shown = self.section(cursor).numbering.write(cursor.number);
        (shown != (page + 1).to_string()).then_some(shown)
    }

    fn section(&self, cursor: &Cursor) -> &Section {
        let last = self.pages.sections.len() - 1;
        &self.pages.sections[cursor.section.min(last)]
    }

    fn margin(&self, cursor: &Cursor) -> &Margin {
        let section = self.section(cursor);
        if section.first_differs && cursor.in_section == 0 {
            &section.pages[0]
        } else if section.sides_differ && cursor.number.is_multiple_of(2) {
            &section.pages[1]
        } else {
            &section.pages[2]
        }
    }

    /// Lays out the last page known to find where the next one starts.
    pub fn grow(&mut self, painter: &mut Painter<'_, '_>) {
        let page = self.starts.len() - 1;
        let start = self.starts[page];
        let (_, next) = self.lay(painter, page, start);
        match next {
            Some(next) if !self.is_stuck(&next) && self.starts.len() < MAX_PAGES => {
                self.note_headings(start.paragraph, &next, page);
                self.starts.push(next);
            }
            _ => {
                self.note_headings(start.paragraph, &Cursor::default(), page);
                self.done = true;
            }
        }
    }

    /// Whether many pages in a row had no room for any text.
    fn is_stuck(&self, next: &Cursor) -> bool {
        let at = |cursor: &Cursor| (cursor.paragraph, cursor.place, cursor.row, cursor.section);
        let last = self.starts.iter().rev().take(MAX_STUCK);
        last.filter(|start| at(start) == at(next)).count() == MAX_STUCK
    }

    /// Lists the headings that start between two pages.
    fn note_headings(&mut self, from: usize, next: &Cursor, page: usize) {
        let Some(body) = &self.pages.body else {
            return;
        };
        let end = match next.paragraph {
            0 => body.paragraphs.len(),
            at if next.place == Place::default() => at,
            at => at + 1,
        };
        let known = usize::from(self.starts[page].place != Place::default());
        for paragraph in body.paragraphs.iter().take(end).skip(from + known) {
            if paragraph.style.outline == 0 || self.outline.len() >= MAX_OUTLINE {
                continue;
            }
            let text: String = paragraph.text.chars().filter(|c| *c != OBJECT).collect();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if !text.is_empty() {
                self.outline.push(Heading {
                    level: paragraph.style.outline,
                    text,
                    page,
                });
            }
        }
    }

    fn lay<'s>(
        &'s self,
        painter: &mut Painter<'_, '_>,
        page: usize,
        start: Cursor,
    ) -> (Sheet<'s>, Option<Cursor>) {
        let mut sheet = Sheet::default();
        let Some(body) = &self.pages.body else {
            return (sheet, None);
        };
        painter.number = start.number;
        painter.numbering = self.section(&start).numbering;
        if start.blank {
            let next = Cursor {
                blank: false,
                in_section: 0,
                number: start.number.saturating_add(1),
                ..start
            };
            return (sheet, Some(next));
        }
        let [left, top, right, bottom] = self.pages.margins;
        let width = (self.pages.width - left - right).max(10.0);
        let margin = self.margin(&start);
        // A tall header or footer pushes the text away.
        let head = band_height(painter, &margin.header, width);
        let foot = band_height(painter, &margin.footer, width);
        let top = top.max(if head > 0.0 {
            self.pages.header + head
        } else {
            0.0
        });
        let low = bottom.max(if foot > 0.0 {
            self.pages.footer + foot
        } else {
            0.0
        });
        let bottom = (self.pages.height - low).max(top + 20.0);

        let mut obstacles: Vec<Obstacle> = self
            .pages
            .floating
            .iter()
            .filter(|(at, ..)| *at == page)
            .filter_map(|(_, _, object)| obstacle(object, &object.frame))
            .chain(margin.items.iter().filter_map(|o| obstacle(o, &o.frame)))
            .collect();

        let Columns { count, gap } = self.pages.columns;
        let count = count.clamp(1, 20);
        let wide = ((width - gap * (count - 1) as f32) / count as f32).max(5.0);
        let mut cursor = start;
        let mut end = End::Done;
        for index in 0..count {
            let column = Column {
                x: left + index as f32 * (wide + gap),
                width: wide,
                top,
                bottom,
            };
            end = self.fill(
                painter,
                body,
                &mut cursor,
                &column,
                &mut sheet,
                &mut obstacles,
            );
            if !matches!(end, End::Full | End::Column) {
                break;
            }
        }
        let next = Cursor {
            in_section: start.in_section + 1,
            number: start.number.saturating_add(1),
            ..cursor
        };
        let next = match end {
            End::Done => return (sheet, None),
            End::Full | End::Column | End::Page => next,
            End::Section(section) => {
                let mut next = Cursor {
                    section,
                    in_section: 0,
                    ..next
                };
                let begun = self.section(&next);
                if let Some(number) = begun.number {
                    next.number = number;
                }
                let odd = !next.number.is_multiple_of(2);
                let wrong = match begun.start {
                    Start::Next => false,
                    Start::Right => !odd,
                    Start::Left => odd,
                };
                if wrong && begun.number.is_none() {
                    next.blank = true;
                }
                next
            }
        };
        (sheet, Some(next))
    }

    /// Fills one column from `cursor`, which ends up where the next goes on.
    fn fill<'s>(
        &'s self,
        painter: &mut Painter<'_, '_>,
        body: &'s Story,
        cursor: &mut Cursor,
        column: &Column,
        sheet: &mut Sheet<'s>,
        obstacles: &mut Vec<Obstacle>,
    ) -> End {
        let mut y = column.top;
        let mut after = 0.0f32;
        let mut trace: Vec<Trace> = Vec::new();
        let tables = sheet.tables.len();
        // What the notes on the page so far take from the bottom.
        let mut reserve = self.notes_height(painter, body, &sheet.notes, column.width);
        while let Some(paragraph) = body.paragraphs.get(cursor.paragraph) {
            let style: &ParaStyle = &paragraph.style;
            let begins = cursor.place == Place::default() && cursor.row == 0;
            if begins && !cursor.broken {
                cursor.broken = true;
                match paragraph.before {
                    Break::Section(0) | Break::None if style.page_break && y > column.top => {
                        return End::Page;
                    }
                    Break::Section(0) | Break::None => {}
                    Break::Column => return End::Column,
                    Break::Page => return End::Page,
                    Break::Section(section) => return End::Section(section),
                }
            }
            if begins && y > column.top {
                y += after.max(style.before);
            }
            after = style.after;

            let ready = painter.ready(paragraph, 1.0);
            if begins {
                for (object, page_x, page_y) in &ready.floating {
                    let mut frame = object.frame;
                    let seen = draw::seen(object);
                    frame.x += if *page_x { 0.0 } else { column.x } - seen.x;
                    frame.y += if *page_y { 0.0 } else { y } - seen.y;
                    obstacles.extend(obstacle(object, &frame));
                    sheet.objects.push((object, frame));
                }
            }
            if let Some(table) = lone_table(paragraph) {
                // A table is not set beside an object but below it.
                let wide = Column {
                    width: column.width.min(table.widths.iter().sum()),
                    ..*column
                };
                let tall = table.heights.iter().sum::<f32>().clamp(10.0, 200.0);
                for _ in 0..obstacles.len() {
                    match blocked(obstacles, &wide, y, tall) {
                        Some(below) => y = below,
                        None => break,
                    }
                }
                let align = paragraph.style.align;
                match self.flow_table(painter, (table, align), cursor, column, (y, reserve), sheet)
                {
                    Some(end) => y = end,
                    None => return End::Full,
                }
                *cursor = next_paragraph(cursor);
                continue;
            }

            let mut setting = Setting::new(
                &painter.render,
                &ready.para,
                ready.label,
                ready.pitch,
                column.width,
            );
            setting.place = cursor.place;
            loop {
                let before = setting.place;
                let at = Cell::new(y);
                let mut room = |height: f32| spans(obstacles, column, at.get(), height);
                let line = match setting.next(&painter.render, &mut room) {
                    Step::Done => break,
                    Step::Line(line) => line,
                    Step::Narrow => {
                        // Below the next thing that ends.
                        let next = obstacles
                            .iter()
                            .map(|o| o.area.y + o.area.height)
                            .filter(|end| *end > y + 0.01)
                            .fold(f32::INFINITY, f32::min);
                        if next < column.bottom {
                            y = next;
                            continue;
                        }
                        cursor.place = before;
                        return End::Full;
                    }
                };
                let notes: Vec<usize> = ready
                    .notes
                    .iter()
                    .filter(|(at, _)| line.text.contains(at) && !self.pages.endnotes)
                    .map(|(_, note)| *note)
                    .filter(|note| !sheet.notes.contains(note))
                    .collect();
                let more = if notes.is_empty() {
                    0.0
                } else {
                    let mut all = sheet.notes.clone();
                    all.extend(&notes);
                    self.notes_height(painter, body, &all, column.width) - reserve
                };
                let empty = trace.is_empty() && sheet.tables.len() == tables;
                if y + line.height > column.bottom - reserve - more + 0.5 && !empty {
                    cursor.place = before;
                    self.settle(body, cursor, &setting, &mut trace, sheet);
                    return End::Full;
                }
                trace.push(Trace {
                    paragraph: cursor.paragraph,
                    before,
                    lines: sheet.lines.len(),
                    notes: sheet.notes.len(),
                });
                sheet.notes.extend(notes);
                reserve += more;
                let height = line.height;
                sheet.lines.push(Set {
                    paragraph: cursor.paragraph,
                    x: column.x,
                    y,
                    width: column.width,
                    line,
                    last: setting.is_done(),
                });
                y += height;
            }
            *cursor = next_paragraph(cursor);
        }
        End::Done
    }

    /// Moves lines that should not stand alone on to the next column.
    fn settle(
        &self,
        body: &Story,
        cursor: &mut Cursor,
        setting: &Setting<'_>,
        trace: &mut Vec<Trace>,
        sheet: &mut Sheet<'_>,
    ) {
        let here = |trace: &[Trace], paragraph: usize| {
            trace
                .iter()
                .rev()
                .take_while(|line| line.paragraph == paragraph)
                .count()
        };
        let mut drop = 0;
        let own = here(trace, cursor.paragraph);
        let style = &body.paragraphs[cursor.paragraph].style;
        let from_start = own > 0 && trace[trace.len() - own].before == Place::default();
        if own > 0 && from_start && style.keep_lines && own < trace.len() {
            drop = own;
        } else if own > 0 && style.widows {
            if own == 1 && from_start {
                drop = 1;
            } else if setting.is_done() {
                // The last line would be alone.
                drop = if own == 2 && from_start { 2 } else { 1 };
            }
        }
        // A heading stays with what follows it.
        if drop == own {
            let mut paragraph = cursor.paragraph;
            while drop < trace.len()
                && paragraph > 0
                && body.paragraphs[paragraph - 1].style.keep_next
            {
                paragraph -= 1;
                let lines = here(&trace[..trace.len() - drop], paragraph);
                if lines == 0 {
                    break;
                }
                drop += lines;
            }
        }
        if drop == 0 || drop >= trace.len() {
            return;
        }
        let first = &trace[trace.len() - drop];
        *cursor = Cursor {
            paragraph: first.paragraph,
            place: first.before,
            row: 0,
            broken: true,
            ..*cursor
        };
        sheet.lines.truncate(first.lines);
        sheet.notes.truncate(first.notes);
        trace.truncate(trace.len() - drop);
    }

    /// Places the rows of a table that fit. `None` when it goes on in the
    /// next column, `cursor` saying from which row.
    fn flow_table<'s>(
        &'s self,
        painter: &mut Painter<'_, '_>,
        (table, align): (&'s Table, Align),
        cursor: &mut Cursor,
        column: &Column,
        (y, reserve): (f32, f32),
        sheet: &mut Sheet<'s>,
    ) -> Option<f32> {
        let grid = painter.grid(table, 0.0);
        let wide = grid.columns.last().copied().unwrap_or(0.0);
        let x = column.x
            + match align {
                Align::Center => (column.width - wide) / 2.0,
                Align::Right => column.width - wide,
                _ => 0.0,
            };
        let first = cursor.row;
        let name = first == 0 && table.shows_name && !table.name.is_empty();
        let mut top = y;
        if name {
            top += painter.name_height(table);
        }
        let header = first > 0 && table.header_rows > 0 && first >= table.header_rows;
        if header {
            top += grid.rows[table.header_rows as usize];
        }
        let from = grid.rows.get(first as usize).copied().unwrap_or(0.0);
        let bottom = column.bottom - reserve;
        let mut end = first;
        while end < table.rows() && top + grid.rows[end as usize + 1] - from <= bottom + 0.5 {
            end += 1;
        }
        let nothing = end == first || (end <= table.header_rows && end < table.rows());
        if nothing && y > column.top {
            return None;
        }
        let end = if nothing {
            (first + 1).min(table.rows())
        } else {
            end
        };
        let tall = grid.rows[end as usize] - from;
        sheet.tables.push(Rows {
            table,
            grid,
            rows: first..end,
            at: (x, y),
            header,
            name,
        });
        if end < table.rows() {
            cursor.row = end;
            return None;
        }
        Some(top + tall)
    }

    fn notes_height(
        &self,
        painter: &mut Painter<'_, '_>,
        body: &Story,
        notes: &[usize],
        width: f32,
    ) -> f32 {
        if notes.is_empty() {
            return 0.0;
        }
        let tall: f32 = notes
            .iter()
            .filter_map(|note| body.footnotes.get(*note))
            .map(|note| painter.story_height(note, width))
            .sum();
        tall + NOTE_GAP * 2.0
    }

    /// Draws a page; only those counted so far can be drawn.
    pub fn draw(&self, painter: &mut Painter<'_, '_>, page: usize) {
        let last = self.starts.len() - 1;
        // Pages after the text hold only objects.
        let past = page.saturating_sub(last);
        let mut start = self.starts[page.min(last)];
        start.number = start.number.saturating_add(past as u32);
        start.in_section += past;
        painter.number = start.number;
        painter.numbering = self.section(&start).numbering;
        let sheet = if past == 0 {
            self.lay(painter, page, start).0
        } else {
            Sheet::default()
        };
        if start.blank {
            return;
        }
        let margin = self.margin(&start);
        painter.items(&margin.items);
        let floating = self.pages.floating.iter().filter(|(at, ..)| *at == page);
        for (_, _, object) in floating.clone().filter(|(_, behind, _)| *behind) {
            painter.object(object);
        }
        self.bands(painter, margin);
        if let Some(body) = &self.pages.body {
            painter.lines(body, sheet.lines, (0.0, 0.0), 1.0);
            for rows in &sheet.tables {
                draw_rows(painter, rows);
            }
            self.notes(painter, body, &sheet.notes, margin);
        }
        for (object, frame) in sheet.objects {
            painter.placed(object, &frame);
        }
        for (_, _, object) in floating.filter(|(_, behind, _)| !*behind) {
            painter.object(object);
        }
    }

    fn bands(&self, painter: &mut Painter<'_, '_>, margin: &Margin) {
        let [left, _, right, _] = self.pages.margins;
        let width = (self.pages.width - left - right).max(10.0);
        for (band, top) in [(&margin.header, true), (&margin.footer, false)] {
            // One text alone has the whole width.
            let alone = band.iter().skip(1).all(Story::is_blank);
            let part = if alone { width } else { width / 3.0 };
            for (index, story) in band.iter().enumerate() {
                if story.is_blank() {
                    continue;
                }
                let mut story = std::borrow::Cow::Borrowed(story);
                if index > 0 {
                    for paragraph in &mut story.to_mut().paragraphs {
                        if matches!(paragraph.style.align, Align::Natural | Align::Left) {
                            let align = if index == 1 {
                                Align::Center
                            } else {
                                Align::Right
                            };
                            Arc::make_mut(&mut paragraph.style).align = align;
                        }
                    }
                }
                let room = (part, f32::INFINITY);
                let (lines, tall) = painter.set(&story, room, &Columns::default(), 1.0);
                let y = if top {
                    self.pages.header
                } else {
                    self.pages.height - self.pages.footer - tall
                };
                painter.lines(&story, lines, (left + part * index as f32, y), 1.0);
            }
        }
    }

    fn notes(&self, painter: &mut Painter<'_, '_>, body: &Story, notes: &[usize], margin: &Margin) {
        if notes.is_empty() {
            return;
        }
        let [left, _, right, bottom] = self.pages.margins;
        let width = (self.pages.width - left - right).max(10.0);
        let foot = band_height(painter, &margin.footer, width);
        let low = bottom.max(if foot > 0.0 {
            self.pages.footer + foot
        } else {
            0.0
        });
        let tall = self.notes_height(painter, body, notes, width);
        let mut y = self.pages.height - low - tall + NOTE_GAP;
        let rule = model::Stroke {
            color: model::Color::grey(0.4),
            width: 0.5,
            cap: model::Cap::Butt,
            join: model::Join::Miter,
            dash: Vec::new(),
        };
        painter.rule((left, y), (left + width / 5.0, y), &rule);
        y += NOTE_GAP;
        for note in notes.iter().filter_map(|note| body.footnotes.get(*note)) {
            let room = (width, f32::INFINITY);
            let (lines, tall) = painter.set(note, room, &Columns::default(), 1.0);
            painter.lines(note, lines, (left, y), 1.0);
            y += tall;
        }
    }
}

fn next_paragraph(cursor: &Cursor) -> Cursor {
    Cursor {
        paragraph: cursor.paragraph + 1,
        place: Place::default(),
        row: 0,
        broken: false,
        ..*cursor
    }
}

fn draw_rows(painter: &mut Painter<'_, '_>, rows: &Rows<'_>) {
    let (x, mut y) = rows.at;
    if rows.name {
        let mut tall = 0.0;
        painter.within(Affine::translate(x, y), |painter| {
            tall = painter.table_name(rows.table);
        });
        y += tall;
    }
    if rows.header {
        let header = 0..rows.table.header_rows;
        painter.rows(rows.table, &rows.grid, header, (x, y));
        y += rows.grid.rows[rows.table.header_rows as usize];
    }
    painter.rows(rows.table, &rows.grid, rows.rows.clone(), (x, y));
}

/// The area text keeps out of for an object in this frame.
fn obstacle(object: &Drawable, frame: &Frame) -> Option<Obstacle> {
    let wrap = object.wrap?;
    let (width, height) = draw::extent(object);
    let seen = draw::seen(object);
    let margin = wrap.margin.clamp(0.0, 1000.0);
    let area = Rect {
        x: frame.x + seen.x + (seen.width - width) / 2.0 - margin,
        y: frame.y + seen.y + (seen.height - height) / 2.0 - margin,
        width: width + 2.0 * margin,
        height: height + 2.0 * margin,
    };
    let finite = [area.x, area.y, area.width, area.height];
    finite.iter().all(|v| v.is_finite()).then_some(Obstacle {
        area,
        kind: wrap.kind,
    })
}

/// The end of what is in the way of something this tall at `y`.
fn blocked(obstacles: &[Obstacle], column: &Column, y: f32, height: f32) -> Option<f32> {
    obstacles
        .iter()
        .map(|obstacle| obstacle.area)
        .filter(|area| area.y < y + height && area.y + area.height > y + 0.01)
        .filter(|area| area.x < column.x + column.width && area.x + area.width > column.x)
        .map(|area| area.y + area.height)
        .reduce(f32::max)
}

/// Where in a column a line at `y` may run.
fn spans(obstacles: &[Obstacle], column: &Column, y: f32, height: f32) -> Vec<Span> {
    let mut free = vec![(0.0f32, column.width)];
    for obstacle in obstacles {
        let area = obstacle.area;
        if area.y >= y + height || area.y + area.height <= y + 0.01 {
            continue;
        }
        let (from, to) = (area.x - column.x, area.x + area.width - column.x);
        if to <= 0.0 || from >= column.width {
            continue;
        }
        if obstacle.kind == WrapKind::Above {
            return Vec::new();
        }
        free = free
            .into_iter()
            .flat_map(|(start, end)| [(start, end.min(from)), (start.max(to), end)])
            .filter(|(start, end)| end - start > 1.0)
            .collect();
    }
    free.into_iter()
        .map(|(start, end)| Span { start, end })
        .collect()
}

/// Kept in one place, for text that says a page is only a preview.
pub const QUIET: Color = Color::rgb(0.35, 0.35, 0.35);
