//! Selecting text with the pointer and the keyboard, within a page and
//! across several.
//!
//! Where a selection starts and ends is kept as a place in a page's text,
//! found when the pointer was there, so that zooming, scrolling and pages
//! that load later never move it.

use std::collections::BTreeSet;

use iced::Task;

use super::{PdfMessage, PdfViewer, Request, layout::ViewMode};
use apochromatic_pdf::geometry::Point;
use apochromatic_pdf::reading::{Caret, Hold, PageText, Selection, Step, join_pages};

/// Logical pixels kept between a moved end of the selection and the edge
/// of the view.
const REVEAL_MARGIN: f32 = 24.0;

/// What a selection grows by: letter by letter, or by whole words, lines
/// or paragraphs after two, three or four clicks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Granularity {
    Character,
    Word,
    Line,
    Paragraph,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    /// The start and the end of the page's text.
    Start,
    End,
    /// Near a point; the caret is known once the page's text is.
    At(Point, Option<Caret>),
}

impl Place {
    fn caret(&self, text: &PageText) -> Option<Caret> {
        match self {
            Place::Start => text.all().map(|all| all.start),
            Place::End => text.all().map(|all| all.end),
            Place::At(_, Some(caret)) => Some(*caret),
            Place::At(point, None) => text.caret_at(*point),
        }
    }
}

/// One end of a selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct End {
    pub page: usize,
    pub place: Place,
}

impl End {
    fn at(page: usize, text: &PageText, caret: Caret) -> Self {
        let point = text.caret_rect(caret).center();
        Self {
            page,
            place: Place::At(point, Some(caret)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextSelection {
    /// Where it began, which stays while the other end moves.
    pub anchor: End,
    pub focus: End,
    pub granularity: Granularity,
}

impl TextSelection {
    /// Whether this is only a place, as after a click.
    pub fn is_empty(&self) -> bool {
        self.granularity == Granularity::Character && self.anchor == self.focus
    }

    pub fn pages(&self) -> std::ops::RangeInclusive<usize> {
        self.anchor.page.min(self.focus.page)..=self.anchor.page.max(self.focus.page)
    }
}

/// How a key moves the end of the selection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Extend {
    By(Step),
    /// To the start or the end of the document.
    Document {
        end: bool,
    },
}

/// What selecting has to remember between one event and the next.
#[derive(Debug, Default)]
pub(super) struct Selecting {
    /// Where the pointer last clicked, from which Shift selects.
    clicked: Option<End>,
    /// The line a drag is on, and its page.
    hold: Option<(usize, Hold)>,
    /// How far along the lines a selection goes up or down with the keys,
    /// though some lines on the way are shorter.
    along: Option<f32>,
    /// A key pressed before the text it needs was there.
    waiting: Option<WaitingKey>,
}

#[derive(Debug)]
struct WaitingKey {
    how: Extend,
    /// The page whose text is needed.
    page: usize,
    /// Pages found on the way whose text cannot be read.
    unreadable: BTreeSet<usize>,
}

/// A copy that waits for the text of pages not seen yet.
#[derive(Debug)]
pub(super) struct Copying {
    /// What was selected then, which is copied whatever is selected since.
    pub selection: TextSelection,
    /// Pages whose text cannot be read.
    unreadable: BTreeSet<usize>,
}

impl Selecting {
    /// Forgets places in the text of `page`, which is no longer the same.
    pub fn outdate(&mut self, page: usize) {
        self.hold = None;
        if let Some(clicked) = &mut self.clicked {
            clicked.outdate(page);
        }
    }
}

impl End {
    fn outdate(&mut self, page: usize) {
        if let Place::At(_, caret) = &mut self.place
            && self.page == page
        {
            *caret = None;
        }
    }
}

impl PdfViewer {
    /// The positions of every letter can outweigh the pictures of a long
    /// document. Let them go with their page unless still in use.
    pub(super) fn let_go_of_text(&mut self, nearby: impl Fn(usize) -> bool) {
        // A copy or a mark may still need a previous selection. A key
        // crossing blank pages retries from the same end as each arrives.
        if self.copying.is_some() || self.is_marking() || self.selecting.waiting.is_some() {
            return;
        }
        let selected = self.selection.as_ref().map(TextSelection::pages);
        let clicked = self.selecting.clicked.map(|end| end.page);
        self.texts.retain(|&page, _| {
            let keep = nearby(page)
                || Some(page) == clicked
                || selected.as_ref().is_some_and(|pages| pages.contains(&page));
            if !keep {
                self.texts_requested.remove(&page);
            }
            keep
        });
    }

    /// The text of `page` looks different now.
    pub(super) fn outdate_selection(&mut self, page: usize) {
        self.selecting.outdate(page);
        let copied = self.copying.as_mut().map(|copying| &mut copying.selection);
        for selection in self.selection.iter_mut().chain(copied) {
            selection.anchor.outdate(page);
            selection.focus.outdate(page);
        }
    }

    /// The end of a selection under the pointer, in document space.
    fn end_at(&mut self, x: f32, y: f32) -> Option<End> {
        let (page, point) = self.layout.hit_nearest(x, y)?;
        let hold = self.selecting.hold.take();
        let hold = hold.and_then(|(at, hold)| (at == page).then_some(hold));
        let found = (self.texts.get(&page)).and_then(|text| text.follow(point, hold));
        self.selecting.hold = found.map(|(_, hold)| (page, hold));
        Some(End {
            page,
            place: Place::At(point, found.map(|(caret, _)| caret)),
        })
    }

    /// Remembers a click at `x`, `y`, from which Shift selects.
    pub(super) fn click_at(&mut self, x: f32, y: f32) {
        self.selecting = Selecting::default();
        self.selecting.clicked = self.end_at(x, y);
        self.selecting.hold = None;
    }

    /// Whether a press would extend the selection rather than
    /// begin one.
    pub(super) fn press_extends(&self) -> bool {
        self.shift && (self.selection.is_some() || self.selecting.clicked.is_some())
    }

    pub(super) fn text_press(&mut self, x: f32, y: f32, clicks: u8) -> Task<PdfMessage> {
        self.press = Some((x, y));
        self.dragged = false;
        self.selecting = Selecting {
            clicked: self.selecting.clicked,
            ..Selecting::default()
        };
        let Some(end) = self.end_at(x, y) else {
            return Task::none();
        };
        if clicks == 1
            && self.press_extends()
            && let Some(anchor) =
                (self.selection.map(|selection| selection.anchor)).or(self.selecting.clicked)
        {
            let granularity = self
                .selection
                .map_or(Granularity::Character, |selection| selection.granularity);
            self.selection = Some(TextSelection {
                anchor,
                focus: end,
                granularity,
            });
            // The release keeps it, as after a drag.
            self.dragged = true;
            return Task::none();
        }
        self.selecting.clicked = Some(end);
        // In blank space there is no word to take.
        let near = match (end.place, self.texts.get(&end.page)) {
            (Place::At(point, _), Some(text)) => text.is_near_text(point),
            _ => true,
        };
        let granularity = match clicks {
            2 if near => Granularity::Word,
            3 if near => Granularity::Line,
            4.. if near => Granularity::Paragraph,
            _ => Granularity::Character,
        };
        self.selection = Some(TextSelection {
            anchor: end,
            focus: end,
            granularity,
        });
        Task::none()
    }

    /// Whether the pointer is dragging out a text selection, which scrolls
    /// the view at its edge.
    pub(super) fn drags_text(&self) -> bool {
        self.press.is_some() && self.dragged && self.selection.is_some()
    }

    pub(super) fn text_drag(&mut self, x: f32, y: f32) {
        if let Some((press_x, press_y)) = self.press
            && (x - press_x).abs() + (y - press_y).abs() > 3.0
        {
            self.dragged = true;
        }
        // Only a press that began a selection extends it; one that went
        // on to drag the selection out does not. Nor does a pointer that
        // trembles during a click.
        if self.press.is_none() || !self.dragged || self.selection.is_none() {
            return;
        }
        if let Some(end) = self.end_at(x, y)
            && let Some(selection) = &mut self.selection
        {
            selection.focus = end;
        }
    }

    pub(super) fn text_release(&mut self) {
        self.press = None;
        self.selecting.hold = None;
        if let Some(selection) = self.selection
            && selection.granularity == Granularity::Character
            && !self.dragged
        {
            self.selection = None;
        }
    }

    pub fn is_over_text(&self, x: f32, y: f32) -> bool {
        self.layout.hit(x, y).is_some_and(|(page, point)| {
            self.texts
                .get(&page)
                .is_some_and(|text| text.is_over_text(point))
        })
    }

    /// What one end of the selection takes in: nothing yet, or the word,
    /// line or paragraph around it.
    fn unit(&self, end: &End, granularity: Granularity) -> Option<Selection> {
        let text = self.texts.get(&end.page)?;
        let caret = end.place.caret(text)?;
        Some(match granularity {
            Granularity::Character => Selection::new(caret, caret),
            Granularity::Word => text.word(caret),
            Granularity::Line => text.line(caret),
            Granularity::Paragraph => text.paragraph(caret),
        })
    }

    /// The selected range on `page`, if the selection covers it.
    pub fn page_selection(&self, page: usize) -> Option<Selection> {
        self.selected_on(&self.selection?, page)
    }

    /// The range of `selection` on `page`, if it covers it and the page's
    /// text is there.
    pub(super) fn selected_on(&self, selection: &TextSelection, page: usize) -> Option<Selection> {
        if !selection.pages().contains(&page) {
            return None;
        }
        let all = self.texts.get(&page)?.all()?;
        let on_page = |end: &End| -> Option<Option<Selection>> {
            (end.page == page).then(|| self.unit(end, selection.granularity))
        };
        let range = match (on_page(&selection.anchor), on_page(&selection.focus)) {
            (Some(anchor), Some(focus)) => anchor?.union(&focus?),
            (Some(end), None) | (None, Some(end)) => {
                let end = end?;
                if page == *selection.pages().start() {
                    Selection {
                        end: all.end,
                        ..end
                    }
                } else {
                    Selection {
                        start: all.start,
                        ..end
                    }
                }
            }
            (None, None) => all,
        };
        (!range.is_empty()).then_some(range)
    }

    pub fn select_all(&mut self) {
        self.selection = self.everything();
        self.selecting = Selecting::default();
    }

    pub(super) fn everything(&self) -> Option<TextSelection> {
        Some(TextSelection {
            anchor: End {
                page: 0,
                place: Place::Start,
            },
            focus: End {
                page: self.page_count().saturating_sub(1),
                place: Place::End,
            },
            granularity: Granularity::Character,
        })
    }

    /// Asks for the text of `page`, by way of the page if need be.
    fn load_text(&mut self, page: usize) -> Task<PdfMessage> {
        // The parsed page may be gone again before its text is here.
        if self.texts_requested.contains(&page) {
            return Task::none();
        }
        match self.displays.get(&page).cloned() {
            Some(display) => self.request_text(page, &display),
            // Its text is requested when it arrives, see `DisplayReady`.
            None => self.ensure_display(page),
        }
    }

    /// Asks for the text of every one of `pages`.
    pub(super) fn load_texts(&mut self, pages: &BTreeSet<usize>) -> Task<PdfMessage> {
        Task::batch(pages.iter().map(|page| self.load_text(*page)))
    }

    /// Whether something waits for the text of `page`.
    pub(super) fn text_is_wanted(&self, page: usize) -> bool {
        let copied = self.copying.as_ref().is_some_and(|copying| {
            copying.selection.pages().contains(&page) && !copying.unreadable.contains(&page)
        });
        let key = self.selecting.waiting.as_ref();
        copied
            || key.is_some_and(|key| key.page == page)
            || self.drag_waits_for(page)
            || self.marks_wait_for(page)
    }

    /// The text of `page` came, or never will. Goes on with what waited
    /// for it.
    pub(super) fn text_settled(&mut self, page: usize) -> Task<PdfMessage> {
        if !self.texts.contains_key(&page) {
            // Asking again would go on for ever.
            if let Some(copying) = &mut self.copying {
                copying.unreadable.insert(page);
            }
            self.drag_goes_without(page);
        }
        Task::batch([
            self.extend_waiting(page),
            self.copy_when_read(),
            self.drag_out_when_read(),
            // Last, as marking the selection clears it.
            self.mark_when_read(page),
        ])
    }

    /// The pages of `selection` whose text is not there.
    pub(super) fn unread(&self, selection: &TextSelection) -> BTreeSet<usize> {
        if selection.is_empty() {
            return BTreeSet::new();
        }
        let unread = |page: &usize| !self.texts.contains_key(page);
        selection.pages().filter(unread).collect()
    }

    /// Copies the selection, loading text for pages not yet seen.
    pub fn copy_selection(&mut self) -> Task<PdfMessage> {
        let Some(selection) = self.selection else {
            return Task::none();
        };
        self.copying = Some(Copying {
            selection,
            unreadable: BTreeSet::new(),
        });
        self.copy_when_read()
    }

    /// Takes back a copy that still waits. Returns whether there was one.
    pub fn cancel_copy(&mut self) -> bool {
        self.copying.take().is_some()
    }

    fn copy_when_read(&mut self) -> Task<PdfMessage> {
        let Some(copying) = &self.copying else {
            return Task::none();
        };
        let selection = copying.selection;
        let missing = &self.unread(&selection) - &copying.unreadable;
        if !missing.is_empty() {
            return self.load_texts(&missing);
        }
        self.copying = None;
        match self.take_text(&selection) {
            Some(text) => iced::clipboard::write(text),
            None => Task::none(),
        }
    }

    /// The text of `selection`, to go elsewhere. Names the pages that it
    /// has to leave out.
    pub(super) fn take_text(&mut self, selection: &TextSelection) -> Option<String> {
        let unread = self.unread(selection);
        if !unread.is_empty() {
            let (count, pages) = (unread.len(), self.page_names(&unread));
            self.requests.push(Request::Notice(crate::fl!(
                "pdf-text-left-out",
                count = count,
                pages = pages
            )));
        }
        self.text_of(selection)
    }

    /// The selected text, from the pages whose text is loaded.
    pub fn selected_text(&self) -> Option<String> {
        self.text_of(&self.selection?)
    }

    fn text_of(&self, selection: &TextSelection) -> Option<String> {
        let of_page = |page| {
            let range = self.selected_on(selection, page)?;
            Some(self.texts.get(&page)?.text(range))
        };
        let text = join_pages(selection.pages().filter_map(of_page));
        (!text.is_empty()).then_some(text)
    }

    /// Whether keys with Shift have a selection, or a place to begin one.
    pub fn can_extend(&self) -> bool {
        self.edit.text.is_none()
            && self.edit.selected.is_none()
            && (self.selection.is_some() || self.selecting.clicked.is_some())
    }

    /// Goes on with a key pressed while the text of `page` was missing.
    fn extend_waiting(&mut self, page: usize) -> Task<PdfMessage> {
        let Some(mut key) = self.selecting.waiting.take_if(|key| key.page == page) else {
            return Task::none();
        };
        if !self.texts.contains_key(&page) {
            key.unreadable.insert(page);
        }
        self.extend_past(key.how, key.unreadable)
    }

    /// Moves the end of the selection as a key asks for.
    pub(super) fn extend(&mut self, how: Extend) -> Task<PdfMessage> {
        self.extend_past(how, BTreeSet::new())
    }

    /// The same, passing over the pages known to be `unreadable`.
    fn extend_past(&mut self, how: Extend, unreadable: BTreeSet<usize>) -> Task<PdfMessage> {
        self.selecting.waiting = None;
        let selection = self
            .selection
            .or(self.selecting.clicked.map(|end| TextSelection {
                anchor: end,
                focus: end,
                granularity: Granularity::Character,
            }));
        let Some(selection) = selection else {
            return Task::none();
        };
        let units = (
            self.unit(&selection.anchor, selection.granularity),
            self.unit(&selection.focus, selection.granularity),
        );
        let (Some(anchor), Some(focus)) = units else {
            let mut pages = [selection.anchor.page, selection.focus.page].into_iter();
            return match pages.find(|page| !self.texts.contains_key(page)) {
                Some(page) => self.wait_for_text(page, how, unreadable),
                None => Task::none(),
            };
        };
        // From here on by letters: a word taken with two clicks grows at
        // its end, and its start stays.
        let backward = (selection.focus.page, focus.start) < (selection.anchor.page, anchor.start);
        let (anchor, focus) = if backward {
            (anchor.end, focus.start)
        } else {
            (anchor.start, focus.end)
        };
        let anchor = End::at(
            selection.anchor.page,
            &self.texts[&selection.anchor.page],
            anchor,
        );

        let end = match how {
            Extend::Document { end } => {
                self.selecting.along = None;
                if end {
                    End {
                        page: self.page_count().saturating_sub(1),
                        place: Place::End,
                    }
                } else {
                    End {
                        page: 0,
                        place: Place::Start,
                    }
                }
            }
            Extend::By(step) => match self.step(selection.focus.page, focus, step, &unreadable) {
                Ok(end) => end,
                Err(page) => return self.wait_for_text(page, how, unreadable),
            },
        };
        self.selection = Some(TextSelection {
            anchor,
            focus: end,
            granularity: Granularity::Character,
        });
        self.selecting.clicked = Some(anchor);
        self.reveal(&end)
    }

    fn wait_for_text(
        &mut self,
        page: usize,
        how: Extend,
        unreadable: BTreeSet<usize>,
    ) -> Task<PdfMessage> {
        if unreadable.contains(&page) {
            return Task::none();
        }
        self.selecting.waiting = Some(WaitingKey {
            how,
            page,
            unreadable,
        });
        self.load_text(page)
    }

    /// Where `step` takes `caret` of `page`, or the page whose text is
    /// missing to know.
    fn step(
        &mut self,
        page: usize,
        caret: Caret,
        step: Step,
        unreadable: &BTreeSet<usize>,
    ) -> Result<End, usize> {
        let text = self.texts.get(&page).ok_or(page)?;
        let forward = match step {
            Step::Letter { forward } | Step::Word { forward } | Step::LineEnd { forward } => {
                forward
            }
            Step::Line { down } => down,
        };
        let vertical = matches!(step, Step::Line { .. });
        let along = (self.selecting.along)
            .filter(|_| vertical)
            .unwrap_or_else(|| text.along(caret));
        self.selecting.along = vertical.then_some(along);
        if let Some(caret) = text.step(caret, step, along) {
            return Ok(End::at(page, text, caret));
        }
        // On to the next page with text.
        let mut next = page;
        loop {
            next = match forward {
                true if next + 1 < self.page_count() => next + 1,
                false if next > 0 => next - 1,
                // The edge of the document: up and down go to the end of
                // the line there.
                _ => {
                    let all = text.all().filter(|_| vertical);
                    let edge = all.map_or(caret, |all| if forward { all.end } else { all.start });
                    return Ok(End::at(page, text, edge));
                }
            };
            let text = match self.texts.get(&next) {
                Some(text) => text,
                None if unreadable.contains(&next) => continue,
                None => return Err(next),
            };
            let Some(all) = text.all() else {
                continue;
            };
            let edge = if forward { all.start } else { all.end };
            let caret = match step {
                Step::Line { .. } => text.enter(forward, along).unwrap_or(edge),
                Step::Word { .. } => text.step(edge, step, along).unwrap_or(edge),
                Step::Letter { .. } | Step::LineEnd { .. } => edge,
            };
            return Ok(End::at(next, text, caret));
        }
    }

    /// Scrolls as little as it takes to show an end of the selection.
    fn reveal(&mut self, end: &End) -> Task<PdfMessage> {
        if self.mode != ViewMode::Continuous
            && self
                .layout
                .to_document(end.page, Point::default())
                .is_none()
        {
            self.current = end.page;
            self.relayout();
        }
        let caret = (self.texts.get(&end.page))
            .and_then(|text| Some(text.caret_rect(end.place.caret(text)?)));
        let Some(rect) = caret else {
            // Not loaded: the page will do.
            let bottom = self.info.page_sizes.get(end.page).map(|size| size.height);
            let point = match end.place {
                Place::End => bottom.map(|bottom| Point::new(0.0, bottom)),
                _ => None,
            };
            return self.go_to(end.page, point);
        };
        let corners = (
            (self.layout).to_document(end.page, Point::new(rect.x0, rect.y0)),
            (self.layout).to_document(end.page, Point::new(rect.x1, rect.y1)),
        );
        let (Some((x0, y0)), Some((x1, y1))) = corners else {
            return Task::none();
        };
        let dx = reveal_by((x0, x1), self.view.x, self.view.width);
        let dy = reveal_by((y0, y1), self.view.y, self.view.height);
        if (dx, dy) == (0.0, 0.0) {
            return Task::none();
        }
        self.scroll_to(self.view.x + dx, self.view.y + dy);
        self.schedule()
    }
}

/// How far a view of `length` from `start` has to move to show `span` with
/// some room around it.
fn reveal_by(span: (f32, f32), start: f32, length: f32) -> f32 {
    let room = REVEAL_MARGIN
        .min((length - (span.1 - span.0)) / 2.0)
        .max(0.0);
    let (before, after) = (span.0 - room - start, span.1 + room - (start + length));
    if before < 0.0 { before } else { after.max(0.0) }
}

#[cfg(test)]
pub(in crate::pdf) mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Poll, Waker};
    use std::time::{Duration, Instant};

    use apochromatic_pdf::engine::{Bitmap, Error, PageDisplay};
    use apochromatic_pdf::geometry::{PixelRect, Quad, Rect, Size};
    use iced::futures::StreamExt;
    use iced::futures::stream::BoxStream;
    use iced_runtime::{Action, clipboard};

    use super::super::editing::Outgoing;
    use super::super::tests::{PAGE, viewer};
    use super::*;
    use apochromatic_pdf::text::{TextChar, TextLayout, TextLine};

    /// A page of lines 14 points apart, each letter 6 points wide, that
    /// start at 50, 50.
    pub(in crate::pdf::viewer) fn text(lines: &[&str]) -> Arc<PageText> {
        let lines = lines.iter().enumerate().map(|(row, line)| {
            let top = 50.0 + row as f32 * 14.0;
            let chars: Vec<TextChar> = (line.chars().enumerate())
                .map(|(at, character)| {
                    let left = 50.0 + at as f32 * 6.0;
                    TextChar {
                        character,
                        quad: Rect::new(left, top, left + 6.0, top + 10.0).into(),
                        origin: Point::new(left, top + 8.0),
                        size: 10.0,
                        tall: false,
                    }
                })
                .collect();
            TextLine {
                bounds: Rect::new(50.0, top, 50.0 + 6.0 * chars.len() as f32, top + 10.0),
                chars,
            }
        });
        let layout = TextLayout {
            lines: lines.collect(),
            rules: Vec::new(),
            scanned: false,
        };
        Arc::new(PageText::new(&layout, PAGE))
    }

    pub(in crate::pdf) fn reader(pages: &[&[&str]]) -> PdfViewer {
        let mut viewer = viewer(pages.len());
        for (page, lines) in pages.iter().enumerate() {
            viewer.texts.insert(page, text(lines));
        }
        viewer
    }

    /// Letter `column` of line `row`, in document space.
    pub(in crate::pdf::viewer) fn spot(
        viewer: &PdfViewer,
        page: usize,
        row: usize,
        column: f32,
    ) -> (f32, f32) {
        let point = Point::new(50.0 + column * 6.0, 55.0 + row as f32 * 14.0);
        viewer.layout.to_document(page, point).unwrap()
    }

    pub(in crate::pdf::viewer) fn click(viewer: &mut PdfViewer, at: (f32, f32), clicks: u8) {
        for clicks in 1..=clicks {
            let _ = viewer.update(PdfMessage::Press {
                x: at.0,
                y: at.1,
                clicks,
            });
            let _ = viewer.update(PdfMessage::Release { x: at.0, y: at.1 });
        }
    }

    pub(in crate::pdf::viewer) fn drag(
        viewer: &mut PdfViewer,
        from: (f32, f32),
        to: (f32, f32),
        clicks: u8,
    ) {
        click(viewer, from, clicks - 1);
        let _ = viewer.update(PdfMessage::Press {
            x: from.0,
            y: from.1,
            clicks,
        });
        let _ = viewer.update(PdfMessage::Drag { x: to.0, y: to.1 });
        let _ = viewer.update(PdfMessage::Release { x: to.0, y: to.1 });
    }

    fn extend(viewer: &mut PdfViewer, step: Step) -> String {
        let _ = viewer.update(PdfMessage::Extend(Extend::By(step)));
        selected(viewer)
    }

    pub(in crate::pdf::viewer) fn selected(viewer: &PdfViewer) -> String {
        viewer.selected_text().unwrap_or_default()
    }

    pub(in crate::pdf::viewer) fn notices(viewer: &mut PdfViewer) -> Vec<String> {
        let notice = |request| match request {
            Request::Notice(notice) => Some(notice),
            _ => None,
        };
        viewer
            .take_requests()
            .into_iter()
            .filter_map(notice)
            .collect()
    }

    /// A viewer with its tasks done as the app would do them.
    pub(in crate::pdf::viewer) struct Running {
        pub viewer: PdfViewer,
        tasks: Vec<BoxStream<'static, iced_runtime::Action<PdfMessage>>>,
        /// What went to the clipboard.
        copied: Vec<String>,
    }

    impl Running {
        pub fn new(viewer: PdfViewer) -> Self {
            Self {
                viewer,
                tasks: Vec::new(),
                copied: Vec::new(),
            }
        }

        pub fn start(&mut self, task: Task<PdfMessage>) {
            self.tasks.extend(iced_runtime::task::into_stream(task));
        }

        pub fn update(&mut self, message: PdfMessage) {
            let task = self.viewer.update(message);
            self.start(task);
        }

        pub fn until(&mut self, done: impl Fn(&mut PdfViewer) -> bool) {
            let started = Instant::now();
            while !done(&mut self.viewer) {
                assert!(started.elapsed() < Duration::from_secs(60), "it hangs");
                if self.step() == 0 {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }

        /// Until nothing is left to do.
        fn finish(&mut self) {
            let mut messages = 0;
            while !self.tasks.is_empty() {
                messages += self.step();
                assert!(messages < 100, "it goes on and on");
            }
        }

        /// Takes the messages that are there, and returns how many.
        fn step(&mut self) -> usize {
            let mut context = Context::from_waker(Waker::noop());
            let mut messages = Vec::new();
            let copied = &mut self.copied;
            self.tasks.retain_mut(|stream| {
                loop {
                    match stream.poll_next_unpin(&mut context) {
                        Poll::Ready(Some(Action::Output(message))) => messages.push(message),
                        Poll::Ready(Some(Action::Clipboard(clipboard::Action::Write {
                            contents,
                            ..
                        }))) => copied.push(contents),
                        Poll::Ready(Some(_)) => {}
                        Poll::Ready(None) => return false,
                        Poll::Pending => return true,
                    }
                }
            });
            let count = messages.len();
            for message in messages {
                self.update(message);
            }
            count
        }
    }

    pub(in crate::pdf) const PROSE: &[&str] = &[
        "the first line is one of three and",
        "the second, about as long as it is",
        "ends here.",
    ];

    #[test]
    fn clicks_take_words_lines_and_paragraphs() {
        let mut viewer = reader(&[PROSE]);
        let at = spot(&viewer, 0, 1, 6.0);
        click(&mut viewer, at, 1);
        assert_eq!(viewer.selection, None);
        click(&mut viewer, at, 2);
        assert_eq!(selected(&viewer), "second");
        click(&mut viewer, at, 3);
        assert_eq!(selected(&viewer), PROSE[1]);
        click(&mut viewer, at, 4);
        assert_eq!(selected(&viewer), PROSE.join(" "));
        // Far from any text there is nothing to take.
        let blank = viewer.layout.to_document(0, Point::new(200.0, 500.0));
        click(&mut viewer, blank.unwrap(), 2);
        assert_eq!(viewer.selection, None);
    }

    #[test]
    fn a_drag_after_two_clicks_goes_on_by_words() {
        let mut viewer = reader(&[PROSE]);
        let (from, to) = (spot(&viewer, 0, 1, 6.0), spot(&viewer, 0, 1, 15.0));
        drag(&mut viewer, from, to, 2);
        assert_eq!(selected(&viewer), "second, about");
        // Backwards, the word it began with stays whole.
        let to = spot(&viewer, 0, 0, 30.2);
        drag(&mut viewer, from, to, 2);
        assert_eq!(selected(&viewer), "three and the second");
    }

    #[test]
    fn shift_and_a_click_extend() {
        let mut viewer = reader(&[PROSE]);
        let at = spot(&viewer, 0, 0, 4.0);
        click(&mut viewer, at, 1);
        let _ = viewer.update(PdfMessage::Shift(true));
        let at = spot(&viewer, 0, 0, 9.0);
        click(&mut viewer, at, 1);
        assert_eq!(selected(&viewer), "first");
        // Also from inside the selection, which a plain press would drag
        // out of the document.
        let at = spot(&viewer, 0, 0, 14.0);
        click(&mut viewer, at, 1);
        assert_eq!(selected(&viewer), "first line");
        let at = spot(&viewer, 0, 0, 7.0);
        click(&mut viewer, at, 1);
        assert_eq!(selected(&viewer), "fir");
    }

    #[test]
    fn selections_run_across_pages() {
        let mut viewer = reader(&[&["a sentence that is cut"], &[], &["in two by a page."]]);
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view, (0.0, 0.0)));
        let (from, to) = (spot(&viewer, 0, 0, 2.0), spot(&viewer, 2, 0, 6.0));
        drag(&mut viewer, from, to, 1);
        assert_eq!(selected(&viewer), "sentence that is cut in two");
        viewer.select_all();
        assert_eq!(
            selected(&viewer),
            "a sentence that is cut in two by a page."
        );
    }

    #[test]
    fn keys_move_the_end() {
        let mut viewer = reader(&[&["one two", "a", "three four"], &["five six"]]);
        let at = spot(&viewer, 0, 0, 4.0);
        click(&mut viewer, at, 1);
        let letter = |forward| Step::Letter { forward };
        let word = |forward| Step::Word { forward };
        let line = |down| Step::Line { down };
        assert_eq!(extend(&mut viewer, letter(true)), "t");
        assert_eq!(extend(&mut viewer, word(true)), "two");
        assert_eq!(extend(&mut viewer, Step::LineEnd { forward: false }), "one");
        assert_eq!(extend(&mut viewer, word(true)), "");
        // Past a short line to the same place below it, and back.
        let _ = extend(&mut viewer, letter(true));
        assert_eq!(extend(&mut viewer, line(true)), "two\na");
        assert_eq!(extend(&mut viewer, line(true)), "two\na\nthre");
        assert_eq!(extend(&mut viewer, line(true)), "two\na\nthree four five");
        for _ in 0..3 {
            let _ = extend(&mut viewer, line(false));
        }
        assert_eq!(selected(&viewer), "");
        // At the end of the document nothing more happens.
        for _ in 0..9 {
            let _ = extend(&mut viewer, word(true));
        }
        assert!(selected(&viewer).ends_with("five six"));
        let _ = viewer.update(PdfMessage::Extend(Extend::Document { end: false }));
        assert_eq!(selected(&viewer), "one");
    }

    #[test]
    fn keys_keep_the_word_two_clicks_took() {
        let mut viewer = reader(&[PROSE]);
        let at = spot(&viewer, 0, 0, 6.0);
        click(&mut viewer, at, 2);
        assert_eq!(selected(&viewer), "first");
        assert_eq!(
            extend(&mut viewer, Step::Word { forward: true }),
            "first line"
        );
    }

    #[test]
    fn a_key_crossing_empty_pages_keeps_its_place() {
        let mut viewer = reader(&[PROSE, &[], PROSE]);
        let missing = viewer.texts.remove(&2);
        let at = spot(&viewer, 0, 2, 9.0);
        click(&mut viewer, at, 1);
        viewer.let_go_of_text(|page| page == 1);
        assert!(viewer.texts.contains_key(&0));
        let _ = extend(&mut viewer, Step::Line { down: true });
        assert!(viewer.selecting.waiting.is_some());
        viewer.let_go_of_text(|_| false);
        let _ = viewer.update(PdfMessage::TextReady(2, missing));
        assert!(viewer.selecting.waiting.is_none());
        assert_eq!(viewer.selection.unwrap().focus.page, 2);
    }

    #[test]
    fn keys_wait_for_text_and_scroll_to_the_end() {
        let mut viewer = reader(&[PROSE, PROSE, PROSE]);
        let missing = viewer.texts.remove(&1).unwrap();
        let at = spot(&viewer, 0, 2, 9.0);
        click(&mut viewer, at, 1);
        assert_eq!(extend(&mut viewer, Step::Line { down: true }), "");
        assert!(viewer.selecting.waiting.is_some());
        viewer.take_requests();
        let _ = viewer.update(PdfMessage::TextReady(1, Some(missing)));
        assert!(!viewer.selecting.waiting.is_some());
        assert_eq!(viewer.selection.unwrap().focus.page, 1);
        let (_, y) = spot(&viewer, 1, 0, 0.0);
        assert!(viewer.view.y < y && y < viewer.view.y + viewer.view.height);
    }

    /// A page that was read, but whose text cannot be.
    #[derive(Default)]
    struct Torn(AtomicUsize);

    impl PageDisplay for Torn {
        fn size(&self) -> Size {
            PAGE
        }
        fn render(&self, _: f32, _: PixelRect) -> Result<Bitmap, Error> {
            Err(Error::NoPages)
        }
        fn text(&self) -> Result<TextLayout, Error> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Err(Error::NoPages)
        }
        fn search(&self, _: &str) -> Result<Vec<Quad>, Error> {
            Ok(Vec::new())
        }
    }

    /// Three pages of `PROSE`, the middle one torn.
    fn torn() -> (Running, Arc<Torn>) {
        let mut viewer = reader(&[PROSE, PROSE, PROSE]);
        viewer.texts.remove(&1);
        let page = Arc::new(Torn::default());
        viewer.displays.insert(1, Arc::clone(&page) as _);
        (Running::new(viewer), page)
    }

    /// The answers that leave page 1 without text for good.
    const UNREAD: [PdfMessage; 2] = [
        PdfMessage::TextReady(1, None),
        PdfMessage::DisplayReady(1, None),
    ];

    #[test]
    fn a_copy_leaves_out_a_page_that_cannot_be_read() {
        let (mut running, page) = torn();
        running.viewer.select_all();
        let task = running.viewer.copy_selection();
        running.start(task);
        running.finish();
        assert_eq!(page.0.load(Ordering::Relaxed), 1);
        let prose = PROSE.join(" ");
        assert_eq!(running.copied.len(), 1);
        assert_eq!(running.copied[0].matches(&prose).count(), 2);
        let notices = notices(&mut running.viewer);
        assert!(notices.len() == 1 && notices[0].contains("page 2"));
    }

    #[test]
    fn a_copy_ends_when_the_page_itself_cannot_be_read() {
        for answer in UNREAD {
            let mut running = Running::new(reader(&[PROSE, &[], PROSE]));
            let _ = running.viewer.texts.remove(&1);
            running.viewer.select_all();
            let _ = running.viewer.copy_selection();
            running.update(answer.clone());
            running.finish();
            assert_eq!(running.copied.len(), 1, "{answer:?}");
            assert_eq!(notices(&mut running.viewer).len(), 1, "{answer:?}");
            // What is read later is not copied after all.
            running.viewer.select_all();
            running.update(PdfMessage::TextReady(1, Some(text(PROSE))));
            running.finish();
            assert_eq!(running.copied.len(), 1, "{answer:?}");
        }
    }

    #[test]
    fn a_copy_takes_what_was_selected_when_it_was_asked_for() {
        let mut running = Running::new(reader(&[PROSE, PROSE, PROSE]));
        let missing = running.viewer.texts.remove(&1);
        running.viewer.select_all();
        let _ = running.viewer.copy_selection();
        let (from, to) = (
            spot(&running.viewer, 0, 0, 4.0),
            spot(&running.viewer, 0, 0, 9.0),
        );
        click(&mut running.viewer, from, 1);
        drag(&mut running.viewer, from, to, 1);
        assert_eq!(selected(&running.viewer), "first");
        running.update(PdfMessage::TextReady(1, missing));
        running.finish();
        assert_eq!(running.copied.len(), 1);
        assert_eq!(running.copied[0].matches(PROSE[0]).count(), 3);
        assert_eq!(notices(&mut running.viewer), [""; 0]);
    }

    #[test]
    fn keys_pass_over_a_page_that_cannot_be_read() {
        let (mut running, page) = torn();
        let at = spot(&running.viewer, 0, 2, 9.0);
        click(&mut running.viewer, at, 1);
        let down = PdfMessage::Extend(Extend::By(Step::Line { down: true }));
        running.update(down.clone());
        running.finish();
        assert_eq!(page.0.load(Ordering::Relaxed), 1);
        assert!(!running.viewer.selecting.waiting.is_some());
        assert_eq!(running.viewer.selection.unwrap().focus.page, 2);
        for answer in UNREAD {
            // The last page: the end of the line before is as far as it goes.
            let mut viewer = reader(&[PROSE, PROSE]);
            viewer.texts.remove(&1);
            click(&mut viewer, at, 1);
            let _ = viewer.update(down.clone());
            assert!(viewer.selecting.waiting.is_some());
            let _ = viewer.update(answer.clone());
            assert!(!viewer.selecting.waiting.is_some(), "{answer:?}");
            assert_eq!(viewer.selection.unwrap().focus.page, 0, "{answer:?}");
        }
    }

    /// Presses on selected text and moves the pointer, the button held.
    fn pull(viewer: &mut PdfViewer) -> (f32, f32) {
        let (x, y) = spot(viewer, 0, 0, 2.0);
        let _ = viewer.update(PdfMessage::Press { x, y, clicks: 1 });
        for step in [1.0, 6.0, 12.0] {
            let _ = viewer.update(PdfMessage::Drag { x: x + step, y });
        }
        (x + 12.0, y)
    }

    /// The text of each drag that left the document.
    fn dragged_out(requests: &[Request]) -> Vec<&str> {
        let text = |request| match request {
            &Request::DragOut(Outgoing::Text(ref text)) => Some(text.as_str()),
            _ => None,
        };
        requests.iter().filter_map(text).collect()
    }

    #[test]
    fn text_dragged_out_waits_for_pages_never_seen() {
        let answers = [Some(text(PROSE)), None];
        for (answer, pages) in answers.into_iter().zip([3, 2]) {
            let mut viewer = reader(&[PROSE, PROSE, PROSE]);
            viewer.texts.remove(&1);
            viewer.select_all();
            viewer.take_requests();
            let (x, y) = pull(&mut viewer);
            assert_eq!(dragged_out(&viewer.take_requests()), [""; 0]);
            let _ = viewer.update(PdfMessage::TextReady(1, answer));
            let _ = viewer.update(PdfMessage::Drag { x: x + 9.0, y });
            let requests = viewer.take_requests();
            let out = dragged_out(&requests);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].matches(PROSE[0]).count(), pages);
            let notice = |request: &&Request| matches!(request, Request::Notice(_));
            assert_eq!(requests.iter().filter(notice).count(), 3 - pages);
        }
    }

    #[test]
    fn text_let_go_before_it_was_read_goes_nowhere() {
        let mut viewer = reader(&[PROSE, PROSE]);
        let missing = viewer.texts.remove(&1);
        viewer.select_all();
        viewer.take_requests();
        let (x, y) = pull(&mut viewer);
        let _ = viewer.update(PdfMessage::Release { x, y });
        assert_eq!(notices(&mut viewer).len(), 1);
        // It is still selected, for another try.
        assert!(viewer.selection.is_some());
        let _ = viewer.update(PdfMessage::TextReady(1, missing));
        assert_eq!(dragged_out(&viewer.take_requests()), [""; 0]);
        pull(&mut viewer);
        assert_eq!(dragged_out(&viewer.take_requests()).len(), 1);
    }

    #[test]
    fn a_click_on_selected_text_reads_nothing() {
        let mut viewer = reader(&[PROSE, PROSE]);
        viewer.texts.remove(&1);
        viewer.select_all();
        let at = spot(&viewer, 0, 0, 2.0);
        click(&mut viewer, at, 1);
        assert_eq!(viewer.selection, None);
        assert!(!viewer.displays_requested.contains(&1));
    }

    #[test]
    fn a_changed_page_finds_its_places_again() {
        let mut viewer = reader(&[&["one two three"]]);
        let (from, to) = (spot(&viewer, 0, 0, 4.0), spot(&viewer, 0, 0, 7.0));
        drag(&mut viewer, from, to, 1);
        assert_eq!(selected(&viewer), "two");
        viewer.outdate(0);
        assert_eq!(viewer.page_selection(0), None);
        viewer.texts.insert(0, text(&["one two three"]));
        assert_eq!(selected(&viewer), "two");
    }

    #[test]
    fn a_text_drag_scrolls_at_the_edge() {
        let mut viewer = reader(&[PROSE, PROSE, PROSE]);
        let at = spot(&viewer, 0, 0, 3.0);
        let _ = viewer.update(PdfMessage::Press {
            x: at.0,
            y: at.1,
            clicks: 1,
        });
        assert!(!viewer.edge_scrolls());
        let below = viewer.view.y + viewer.view.height + 20.0;
        let _ = viewer.update(PdfMessage::Drag { x: at.0, y: below });
        assert!(viewer.edge_ticking);
        let before = viewer.view.y;
        let _ = viewer.update(PdfMessage::EdgeScroll);
        assert!(viewer.view.y > before);
        let _ = viewer.update(PdfMessage::Release { x: at.0, y: below });
        assert!(!viewer.edge_scrolls());
    }

    #[test]
    fn revealing_moves_as_little_as_it_can() {
        assert_eq!(reveal_by((40.0, 50.0), 0.0, 100.0), 0.0);
        assert_eq!(reveal_by((95.0, 105.0), 0.0, 100.0), 29.0);
        assert_eq!(reveal_by((-20.0, -10.0), 0.0, 100.0), -44.0);
        assert_eq!(reveal_by((0.0, 100.0), 0.0, 100.0), 0.0);
    }
}
