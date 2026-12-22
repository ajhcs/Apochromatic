//! The blocks of a document as widgets, made as they come near the view.

use std::collections::HashMap;
use std::rc::Rc;

use iced::widget::markdown::{Settings, Style, Uri};
use iced::widget::{Column, Row, column, container, image, rich_text, scrollable, space, text};
use iced::{Center, Element, Fill, Length, Padding, Theme, alignment, padding};

use super::lazy::{self, Eye};
use super::page::{self, Align, Bullet, Definition, Item, Text, Tone, first_leaf};
use super::{
    Formats, Inline, LinkEdit, Message, PICTURE, Picture, PictureBar, TableBar, code, edited_spans,
    find, format_bar, framed, go_button, leaf, picture_bar, rule, table_bar,
};
use crate::ui::{self, style};

/// The height of a line against its text's size, as iced has it.
const LINE: f32 = 1.3;
/// How wide a letter is against its size, on average.
const LETTER: f32 = 0.5;
const MONOSPACE_LETTER: f32 = 0.6;

pub struct Viewer<'a> {
    pub eye: Rc<Eye>,
    pub settings: Settings,
    pub inline: Option<&'a Inline>,
    pub caret: iced::Color,
    pub selection: iced::Color,
    pub images: &'a HashMap<String, Picture>,
    pub finder: find::Finder<'a>,
    pub highlights: &'a code::Highlights,
    pub dark: bool,
    pub zoom: f32,
    /// What the format bar shows over the selection, while it does.
    pub formats: Option<Formats>,
    pub link_id: iced::widget::Id,
    /// How many task list items the document has.
    pub tasks: usize,
    pub editable: bool,
    /// The bar of the table the caret is in.
    pub table: Option<TableBar>,
    /// The bar of the selected picture.
    pub picture: Option<PictureBar>,
    /// The leaves that are always made: the one edited, and the one being gone to.
    pub kept: Vec<usize>,
    /// The leaf a link or the table of contents goes to.
    pub goal: Option<usize>,
}

/// The number of the child that holds leaf `wanted`, of `count` whose first leaves `first` gives, if they have any.
fn holder(count: usize, wanted: usize, first: impl Fn(usize) -> Option<usize>) -> Option<usize> {
    let (mut low, mut high) = (0, count);
    let mut found = None;
    while low < high {
        let middle = (low + high) / 2;
        // A child without leaves goes with the next that has some.
        let known = (middle..high).find_map(|index| Some((index, first(index)?)));
        match known {
            Some((index, leaf)) if leaf <= wanted => {
                found = Some(index);
                low = index + 1;
            }
            _ => high = middle,
        }
    }
    found
}

/// How wide `text` is at `size`, near enough to give a table's column its width.
fn width_of(text: &str, size: f32) -> f32 {
    let letters: f32 = text
        .chars()
        .map(|character| match character {
            'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.29,
            ' ' | 'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '-' | '"' | '/' => 0.38,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.92,
            'A'..='Z' | '&' | '+' | '<' | '>' | '=' | '~' => 0.7,
            '0'..='9' | 'a'..='z' => 0.58,
            '\u{0}'..='\u{10ff}' => 0.62,
            _ => 1.0,
        })
        .sum();
    letters * size
}

/// The width a cell's blocks would take without wrapping, and that of their longest word.
fn widths(items: &[Item], settings: &Settings, pictures: &HashMap<String, Picture>) -> (f32, f32) {
    let size = settings.text_size.0;
    let (mut natural, mut least) = (0.0_f32, 0.0_f32);
    for item in items {
        match item {
            Item::Heading(_, text) | Item::Paragraph(text) | Item::Caption(text) => {
                // Bold text and code run a little wider.
                let size = size * 1.1;
                let code = text.pieces.iter().any(|piece| piece.look & page::CODE != 0);
                let width_of = |text: &str| {
                    let fixed = if code {
                        text.chars().count() as f32 * MONOSPACE_LETTER
                    } else {
                        0.0
                    };
                    width_of(text, size).max(fixed * size)
                };
                for line in text.shown().split('\n') {
                    natural = natural.max(width_of(line));
                    let words = line.split_whitespace().map(width_of);
                    least = least.max(words.fold(0.0, f32::max));
                }
            }
            Item::CodeBlock { lines, .. } => {
                let longest = lines.iter().map(Text::len).max().unwrap_or(0) as f32;
                let code = settings.code_size.0;
                natural = natural.max(longest * code * MONOSPACE_LETTER + code * 3.0);
                least = least.max(size * 8.0);
            }
            Item::Image { url, .. } => {
                let width = pictures
                    .get(url)
                    .map_or(size * 8.0, |picture| picture.width * size / 16.0);
                natural = natural.max(width);
                least = least.max(width.min(size * 8.0));
            }
            Item::Rule(_) => {}
            nested => {
                for items in inside(nested) {
                    let (wide, narrow) = widths(items, settings, pictures);
                    natural = natural.max(wide + size * 3.0);
                    least = least.max(narrow + size * 3.0);
                }
            }
        }
    }
    (natural, least.min(natural))
}

/// The lists of blocks that `item` holds.
fn inside(item: &Item) -> Vec<&[Item]> {
    match item {
        Item::List { bullets, .. } => bullets
            .iter()
            .map(|bullet| bullet.items.as_slice())
            .collect(),
        Item::Quote(items) | Item::Note { items, .. } => vec![items],
        Item::Definitions(entries) => entries.iter().map(|entry| entry.items.as_slice()).collect(),
        Item::Table { columns, rows } => {
            let header = columns.iter().map(|column| column.header.as_slice());
            let cells = rows.iter().flat_map(|row| &row.cells);
            header
                .chain(cells.map(|cell| cell.items.as_slice()))
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Column widths that fit in `room` where they can: each as wide as its text, or wrapped where there is less.
fn fitted(wanted: &[(f32, f32)], room: f32) -> Vec<f32> {
    let natural: f32 = wanted.iter().map(|(natural, _)| natural).sum();
    if natural <= room {
        return wanted.iter().map(|(natural, _)| *natural).collect();
    }
    // Columns narrower than an equal share of what is left stay as they are, and the others share the rest.
    let mut widths: Vec<Option<f32>> = vec![None; wanted.len()];
    let mut left = room;
    loop {
        let open = widths.iter().filter(|width| width.is_none()).count();
        if open == 0 {
            break;
        }
        let share = left / open as f32;
        let mut settled = false;
        for (width, (natural, least)) in widths.iter_mut().zip(wanted) {
            if width.is_none() && (*natural <= share || *least > share) {
                let taken = if *natural <= share { *natural } else { *least };
                *width = Some(taken);
                left = (left - taken).max(0.0);
                settled = true;
            }
        }
        if !settled {
            for width in &mut widths {
                width.get_or_insert(share);
            }
            break;
        }
    }
    widths.into_iter().flatten().collect()
}

/// A table's column widths, worked out once for the width there is.
struct Grid {
    widths: Vec<f32>,
    /// Beside each cell's text.
    pad: f32,
}

impl Grid {
    /// The width of the text in `span` columns from `column` on.
    fn width(&self, column: usize, span: usize) -> f32 {
        let end = column.saturating_add(span).min(self.widths.len());
        let columns = self.widths.get(column..end).unwrap_or_default();
        let between = (2.0 * self.pad + 1.0) * columns.len().saturating_sub(1) as f32;
        columns.iter().sum::<f32>() + between
    }
}

impl<'a> Viewer<'a> {
    /// All of the document.
    pub fn document(self: Rc<Self>, items: &'a [Item]) -> Element<'a, Message> {
        let settings = self.settings;
        self.column(settings, items).outermost().into()
    }

    /// Blocks one under the other.
    fn column(self: &Rc<Self>, settings: Settings, items: &'a [Item]) -> lazy::Column<'a, Message> {
        let viewer = Rc::clone(self);
        lazy::Column::new(
            Rc::clone(&self.eye),
            items.len(),
            move |index, width| guess(&items[index], &settings, width),
            move |index, _| viewer.item(settings, &items[index], index == 0),
        )
        .spacing(settings.spacing.0)
        .size(settings.text_size)
        .keep(self.keep(items.len(), |index| first_leaf(&items[index])))
    }

    /// The children, of `count`, that hold leaves to be kept.
    fn keep(&self, count: usize, first: impl Fn(usize) -> Option<usize>) -> Vec<usize> {
        self.kept
            .iter()
            .filter_map(|leaf| holder(count, *leaf, &first))
            .collect()
    }

    fn item(
        self: &Rc<Self>,
        settings: Settings,
        item: &'a Item,
        first: bool,
    ) -> Element<'a, Message> {
        match item {
            Item::Heading(level, text) => {
                let top = if first {
                    0.0
                } else {
                    settings.text_size.0 / 2.0
                };
                container(self.text(settings, text, heading_size(&settings, *level)))
                    .padding(padding::top(top))
                    .into()
            }
            Item::Paragraph(text) => self.text(settings, text, settings.text_size),
            Item::Caption(text) => container(self.text(settings, text, settings.text_size * 0.875))
                .style(|theme: &Theme| container::Style {
                    text_color: Some(ui::Scheme::of(theme).on_surface_variant),
                    ..container::Style::default()
                })
                .into(),
            Item::CodeBlock { language, lines } => {
                self.code_block(settings, language.as_deref(), lines)
            }
            Item::List { start, bullets } => self.list(settings, *start, bullets),
            Item::Quote(items) => self.quote(settings, items),
            Item::Note { tone, items } => self.note(settings, *tone, items),
            Item::Definitions(entries) => self.definitions(settings, entries),
            Item::Rule(index) => self.rule(settings, *index as usize),
            Item::Image { url, alt, index } => self.image(settings, url, alt, *index as usize),
            Item::Table { columns, rows } => self.table(settings, columns, rows),
        }
    }

    fn text(&self, settings: Settings, text: &Text, size: iced::Pixels) -> Element<'a, Message> {
        self.text_in(text, text.spans(&settings.style), size, None)
    }

    /// A leaf's text with its matches marked or, with `code`, a line of code in that font.
    fn text_in(
        &self,
        paragraph: &Text,
        spans: find::Spans,
        size: iced::Pixels,
        code: Option<iced::Font>,
    ) -> Element<'a, Message> {
        let index = (self.editable && paragraph.placed).then_some(paragraph.index as usize);
        let editing = self.inline.filter(|inline| Some(inline.index) == index);
        let spans = match (editing, code) {
            // A line of code keeps its colors while it reads as they were worked out for.
            (Some(inline), Some(_)) => {
                let shown: String = spans.iter().map(|span| span.text.as_ref()).collect();
                if shown == inline.leaf.text {
                    spans
                } else {
                    vec![text::Span::new(inline.leaf.text.clone())]
                }
            }
            (Some(inline), None) => edited_spans(&spans, &inline.leaf),
            (None, _) => spans,
        };
        let length = spans.iter().map(|span| span.text.len()).sum();
        let (spans, current) = self.finder.mark(paragraph.index, spans);
        let linked = spans.iter().any(|span| span.link.is_some());
        let mut text = leaf::leaf(spans, size, Message::LinkClicked);
        // A press in a paragraph edits it, so its links are followed with a button.
        if linked && index.is_some() {
            text = text.go(go_button());
        }
        match code {
            Some(font) => text = text.font(font).wide(),
            None => text = text.font(self.settings.style.font),
        }
        // An empty cell is as wide as its column, so it can be clicked.
        if length == 0 && paragraph.place.table {
            text = text.fill();
        }
        match (index, editing) {
            (_, Some(inline)) => {
                let session = inline.session;
                text = text.editing(leaf::Editing {
                    caret: inline.caret,
                    anchor: inline.anchor,
                    arrive: inline.arrive,
                    session,
                    caret_color: self.caret,
                    selection_color: self.selection,
                    reach: inline.reach.map(|(other, _)| other > inline.index),
                    on_edit: Box::new(move |edit| Message::Inline(session, edit)),
                });
                if let Some(formats) = &self.formats {
                    text = text.bar(format_bar(session, formats, self.link_id.clone()));
                    if formats.linking.is_some() {
                        text = text.bar_keys(move || Message::Link(session, LinkEdit::Cancel));
                    }
                }
            }
            (Some(index), None) => {
                text = text.on_press(move |offset| Message::Press(index, offset));
                if let Some(inline) = self.inline {
                    if let Some((range, through)) = inline.part(index, length) {
                        text = text.selected(range, through, self.selection);
                    }
                    if inline.dragging {
                        let session = inline.session;
                        text = text.sweeping(index > inline.index, move |offset| {
                            Message::Sweep(session, index, offset)
                        });
                    }
                }
            }
            (None, None) => {}
        }
        if current || self.goal == Some(paragraph.index as usize) {
            find::goal(text)
        } else {
            text.into()
        }
    }

    fn quote(self: &Rc<Self>, settings: Settings, items: &'a [Item]) -> Element<'a, Message> {
        let body = self.column(settings, items);
        let bar = iced::widget::rule::vertical(4);
        // A quote that reads right to left has its bar on the right.
        let quote = if reads_right_to_left(items) {
            iced::widget::row![container(body).width(Fill), bar]
        } else {
            iced::widget::row![bar, body]
        };
        quote
            .height(Length::Shrink)
            .spacing(settings.spacing.0)
            .into()
    }

    /// A box with an edge in the color of what it is for.
    fn note(
        self: &Rc<Self>,
        settings: Settings,
        tone: Tone,
        items: &'a [Item],
    ) -> Element<'a, Message> {
        let room = settings.spacing.0;
        let edge = container(space())
            .width(4)
            .height(Fill)
            .style(move |theme: &Theme| {
                let scheme = ui::Scheme::of(theme);
                let color = match tone {
                    Tone::Plain => scheme.outline_variant,
                    Tone::Note => scheme.primary,
                    Tone::Tip => scheme.tertiary,
                    Tone::Warning => scheme.error,
                };
                container::Style {
                    background: Some(color.into()),
                    border: iced::border::rounded(2),
                    ..container::Style::default()
                }
            });
        let body = self.column(compact(settings), items);
        container(
            iced::widget::row![edge, body]
                .height(Length::Shrink)
                .spacing(room),
        )
        .width(Fill)
        .padding(Padding {
            right: room,
            ..Padding::new(room * 0.75)
        })
        .style(style::code_block)
        .into()
    }

    fn definitions(
        self: &Rc<Self>,
        settings: Settings,
        entries: &'a [Definition],
    ) -> Element<'a, Message> {
        let viewer = Rc::clone(self);
        let inner = compact(settings);
        let indent = settings.text_size.0 * 1.75;
        lazy::Column::new(
            Rc::clone(&self.eye),
            entries.len(),
            move |index, width| {
                let entry = &entries[index];
                let terms = entry.terms.iter();
                let terms: f32 = terms
                    .map(|term| lines(term.len(), settings.text_size.0, width))
                    .sum();
                terms + guess_all(&entry.items, &inner, width - indent)
            },
            move |index, _| {
                let entry = &entries[index];
                let terms = entry.terms.iter();
                let terms = terms.map(|term| viewer.text(settings, term, settings.text_size));
                let mut column = Column::with_children(terms).spacing(settings.spacing.0 * 0.3);
                if !entry.items.is_empty() {
                    let body = viewer.column(inner, &entry.items);
                    column = column.push(container(body).padding(padding::left(indent)));
                }
                column.into()
            },
        )
        .spacing(settings.spacing.0 * 0.75)
        .size(settings.text_size)
        .keep(self.keep(entries.len(), |index| {
            let entry = &entries[index];
            match entry.terms.first() {
                Some(term) => Some(term.index as usize),
                None => entry.items.iter().find_map(first_leaf),
            }
        }))
        .into()
    }

    fn list(
        self: &Rc<Self>,
        settings: Settings,
        start: Option<u64>,
        bullets: &'a [Bullet],
    ) -> Element<'a, Message> {
        let size = settings.text_size;
        // Wide enough for the widest marker.
        let written = bullets
            .iter()
            .filter_map(|bullet| bullet.marker.as_deref())
            .map(|marker| width_of(marker, size.0))
            .fold(0.0, f32::max);
        let own = match start {
            Some(start) => {
                let digits = start.saturating_add(bullets.len() as u64).max(1).ilog10() + 1;
                size.0 * ((digits as f32 / 2.0).ceil() + 1.0)
            }
            None => size.0 * 0.5,
        };
        let marker = own.max(written.min(size.0 * 12.0));
        let viewer = Rc::clone(self);
        let inner = compact(settings);
        let list = lazy::Column::new(
            Rc::clone(&self.eye),
            bullets.len(),
            move |index, width| {
                let room = width - marker - settings.spacing.0;
                guess_all(&bullets[index].items, &inner, room)
            },
            move |index, _| {
                let number = start.map(|start| start.saturating_add(index as u64));
                viewer.bullet(settings, &bullets[index], number, marker)
            },
        )
        .spacing(settings.spacing.0 * 0.75)
        .size(size)
        .keep(self.keep(bullets.len(), |index| {
            bullets[index].items.iter().find_map(first_leaf)
        }));
        match start {
            Some(_) => list.into(),
            None => container(list).padding([0.0, settings.spacing.0]).into(),
        }
    }

    /// A list item, with its marker on the side its text starts from.
    fn bullet(
        self: &Rc<Self>,
        settings: Settings,
        bullet: &'a Bullet,
        number: Option<u64>,
        width: f32,
    ) -> Element<'a, Message> {
        let right_to_left = reads_right_to_left(&bullet.items);
        let marker = match (bullet.task, &bullet.marker, number) {
            (_, Some(marker), _) => label(settings, marker.to_string(), right_to_left, width),
            (Some((done, nth)), None, _) => {
                // A box that can't be ticked still looks like one that can.
                let mut check =
                    iced::widget::checkbox(done)
                        .size(settings.text_size)
                        .style(|theme, status| {
                            use iced::widget::checkbox::Status;
                            let status = match status {
                                Status::Disabled { is_checked } => Status::Active { is_checked },
                                other => other,
                            };
                            style::checkbox(theme, status)
                        });
                if self.editable {
                    let count = self.tasks;
                    check = check.on_toggle(move |_| Message::ToggleTask(nth as usize, count));
                }
                on_first_line(settings, check)
            }
            (None, None, Some(number)) => {
                // A number before right to left text shows its full stop on its left.
                let number = if right_to_left {
                    format!(".{number}")
                } else {
                    format!("{number}.")
                };
                label(settings, number, right_to_left, width)
            }
            (None, None, None) => {
                let diameter = (settings.text_size.0 * 0.3).round().max(4.0);
                let dot = container(space()).width(diameter).height(diameter).style(
                    move |theme: &Theme| container::Style {
                        background: Some(ui::Scheme::of(theme).on_surface.into()),
                        border: iced::border::rounded(diameter / 2.0),
                        ..container::Style::default()
                    },
                );
                on_first_line(settings, container(dot).center_x(width))
            }
        };
        let content = self.column(compact(settings), &bullet.items);
        if right_to_left {
            iced::widget::row![container(content).width(Fill), marker]
        } else {
            iced::widget::row![marker, content]
        }
        .spacing(settings.spacing)
        .into()
    }

    fn code_block(
        self: &Rc<Self>,
        settings: Settings,
        language: Option<&'a str>,
        code: &'a [Text],
    ) -> Element<'a, Message> {
        let font = settings.style.code_block_font;
        let shown = code
            .iter()
            .map(|line| line.pieces.first().map_or("", |piece| &*piece.text));
        // Text with marks of its own in it is not colored by its language.
        let marked = code.iter().any(|line| line.pieces.len() > 1);
        let colors = if marked {
            None
        } else {
            let wait = self.eye.sees_all();
            self.highlights.of(language, shown, self.dark, wait)
        };
        let longest = code.iter().map(Text::len).max().unwrap_or(0) as f32;
        let size = settings.code_size;
        let first = code.first().map_or(0, |line| line.index as usize);
        let kept = self.kept.iter().filter_map(|leaf| leaf.checked_sub(first));
        let kept = kept.filter(|line| *line < code.len()).collect();
        let viewer = Rc::clone(self);
        // The document's own lines, never mirrored, each edited as a paragraph is.
        let lines = lazy::Column::new(
            Rc::clone(&self.eye),
            code.len(),
            move |_, _| size.0 * LINE,
            move |number, _| {
                let line = &code[number];
                let colored = colors
                    .as_ref()
                    .and_then(|colors| colors.spans(number, &line.shown()));
                let spans = colored.unwrap_or_else(|| {
                    line.spans(&Style {
                        font,
                        ..settings.style
                    })
                });
                viewer.text_in(line, spans, size, Some(font))
            },
        )
        .size(size)
        .keep(kept)
        // Lines not made yet count too, so the block doesn't grow wider as it is scrolled.
        .shrink(if code.len() > 50 {
            longest * size.0 * MONOSPACE_LETTER
        } else {
            0.0
        });
        let bar = scrollable::Scrollbar::default()
            .width(size / 2)
            .scroller_width(size / 2);
        container(
            // As wide as the block, so a press beside a short line reaches it.
            scrollable(container(lines).padding(size))
                .direction(scrollable::Direction::Horizontal(bar))
                .width(Fill),
        )
        .width(Fill)
        .padding(size / 4)
        .style(style::code_block)
        .into()
    }

    fn rule(&self, settings: Settings, index: usize) -> Element<'a, Message> {
        let line = iced::widget::rule::horizontal(2);
        if !self.editable {
            return line.into();
        }
        let mut line = rule::Rule::new(line, settings.spacing.0 / 2.0)
            .on_pick(move || Message::PickWhole(index));
        if let Some(inline) = self.inline {
            let session = inline.session;
            if inline.part(index, 0).is_some() {
                line = line.selected(self.selection);
            }
            if inline.index == index {
                line = line.editing(session, move |edit| Message::Inline(session, edit));
            } else if inline.dragging && !inline.leaf.place.table {
                line = line.sweeping(move || Message::Sweep(session, index, 0));
            }
        }
        line.into()
    }

    fn image(
        &self,
        settings: Settings,
        url: &'a Uri,
        alt: &Text,
        index: usize,
    ) -> Element<'a, Message> {
        let drawn = self.picture_drawn(settings, url, alt);
        if !self.editable {
            return if self.goal == Some(index) {
                find::goal(drawn)
            } else {
                drawn
            };
        }
        let mut whole = rule::Rule::new(drawn, 0.0)
            .over()
            .on_pick(move || Message::PickWhole(index));
        let mut bar = None;
        if let Some(inline) = self.inline {
            let session = inline.session;
            if inline.part(index, 0).is_some() {
                whole = whole.selected(self.selection);
            }
            if inline.index == index {
                whole = whole.editing(session, move |edit| Message::Inline(session, edit));
                bar = self.picture.clone().map(picture_bar);
            } else if inline.dragging && !inline.leaf.place.table {
                whole = whole.sweeping(move || Message::Sweep(session, index, 0));
            }
        }
        framed::Framed::new(whole, bar).into()
    }

    /// A picture as it is drawn, or its description while it isn't loaded.
    fn picture_drawn(&self, settings: Settings, url: &'a Uri, alt: &Text) -> Element<'a, Message> {
        match self.images.get(url) {
            // At its own size, grown with the text, and no wider than the page.
            Some(picture) => container(
                image(picture.handle.clone())
                    .content_fit(iced::ContentFit::ScaleDown)
                    .width(Fill),
            )
            .id(PICTURE)
            .max_width(picture.width * self.zoom)
            .into(),
            None => {
                container(rich_text(alt.spans(&settings.style)).on_link_click(Message::LinkClicked))
                    .padding(settings.spacing.0)
                    .into()
            }
        }
    }

    /// A table with lines between its cells, a border, and a tinted header.
    fn table(
        self: &Rc<Self>,
        settings: Settings,
        columns: &'a [page::Column],
        rows: &'a [page::Row],
    ) -> Element<'a, Message> {
        let viewer = Rc::clone(self);
        // Its columns depend on the width there is, which is known as it is laid out.
        let drawn = lazy::Column::new(
            Rc::clone(&self.eye),
            1,
            move |_, width| guess_table(columns, rows, &settings, width),
            move |_, width| viewer.grid(settings, columns, rows, width),
        )
        .size(settings.text_size)
        .keep(if self.kept.is_empty() {
            Vec::new()
        } else {
            vec![0]
        });
        if !self.editable {
            return drawn.into();
        }
        // Framed even without its bar, so the cells keep their state as the caret comes and goes.
        let holds = self.inline.is_some_and(|inline| {
            let header = columns.iter().map(|column| &column.header);
            let cells = rows.iter().flat_map(|row| &row.cells);
            let mut leaves = header
                .chain(cells.map(|cell| &cell.items))
                .filter(|_| inline.leaf.place.table)
                .filter_map(|items| items.iter().find_map(first_leaf));
            let first = leaves.next();
            let last = leaves.next_back().or(first);
            first
                .zip(last)
                .is_some_and(|(first, last)| (first..=last).contains(&inline.index))
        });
        let bar = self
            .table
            .filter(|_| holds && self.formats.is_none())
            .map(table_bar);
        framed::Framed::new(drawn, bar).into()
    }

    fn grid(
        self: &Rc<Self>,
        settings: Settings,
        columns: &'a [page::Column],
        rows: &'a [page::Row],
        room: f32,
    ) -> Element<'a, Message> {
        let grid = Rc::new(measure(columns, rows, &settings, self.images, room));
        // A table may have no header.
        let skip = usize::from(columns.iter().any(|column| !column.header.is_empty()));
        let count = rows.len() + skip;
        let total = grid.width(0, grid.widths.len()) + 2.0 * grid.pad;
        let viewer = Rc::clone(self);
        let guessed = Rc::clone(&grid);
        let inner = compact(settings);
        let body = lazy::Column::new(
            Rc::clone(&self.eye),
            count,
            move |index, _| match index.checked_sub(skip) {
                None => settings.text_size.0 * LINE + settings.spacing.0,
                Some(row) => guess_row(&rows[row], &guessed, &inner, settings.spacing.0),
            },
            move |index, _| {
                let header = match index.checked_sub(skip) {
                    None => true,
                    Some(row) => rows[row].header,
                };
                let cells: Vec<(&'a [Item], usize)> = match index.checked_sub(skip) {
                    None => columns
                        .iter()
                        .map(|column| (column.header.as_slice(), 1))
                        .collect(),
                    Some(row) => rows[row]
                        .cells
                        .iter()
                        .map(|cell| (cell.items.as_slice(), cell.span.max(1)))
                        .collect(),
                };
                let mut drawn = Row::new().align_y(Center);
                let mut at = 0;
                for (items, span) in cells {
                    if at >= grid.widths.len() {
                        break;
                    }
                    if at > 0 {
                        drawn = drawn.push(container(space()).width(1).height(Fill).style(line));
                    }
                    let align = columns.get(at).map_or(Align::Left, |column| column.align);
                    let width = grid.width(at, span) + 2.0 * grid.pad;
                    drawn = drawn.push(viewer.cell(settings, items, align, width, grid.pad));
                    at = at.saturating_add(span);
                }
                let under = (index + 1 < count)
                    .then(|| container(space()).height(1).width(total).style(line));
                // Said last, as the lines between the cells make the row as high as it can be.
                let drawn = container(drawn.height(Length::Shrink));
                let drawn =
                    drawn
                        .width(total)
                        .height(Length::Shrink)
                        .style(move |theme: &Theme| {
                            if !header {
                                return container::Style::default();
                            }
                            let corner = if index == 0 {
                                ui::shape::SMALL - 1.0
                            } else {
                                0.0
                            };
                            container::Style {
                                background: Some(
                                    ui::Scheme::of(theme).surface_container_high.into(),
                                ),
                                border: iced::border::rounded(iced::border::top(corner)),
                                ..container::Style::default()
                            }
                        });
                column![drawn].push(under).into()
            },
        )
        .size(settings.text_size)
        .shrink(total)
        .keep(self.keep(count, |index| {
            let mut cells: Box<dyn Iterator<Item = &Vec<Item>>> = match index.checked_sub(skip) {
                None => Box::new(columns.iter().map(|column| &column.header)),
                Some(row) => Box::new(rows[row].cells.iter().map(|cell| &cell.items)),
            };
            cells.find_map(|items| items.iter().find_map(first_leaf))
        }));
        let framed = container(body)
            .padding(1)
            .style(|theme: &Theme| container::Style {
                border: iced::Border {
                    color: line_color(theme),
                    width: 1.0,
                    radius: ui::shape::SMALL.into(),
                },
                ..container::Style::default()
            });
        if total + 2.0 <= room {
            return framed.into();
        }
        scrollable(framed)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::default(),
            ))
            .spacing(settings.spacing.0 / 2.0)
            .into()
    }

    fn cell(
        self: &Rc<Self>,
        settings: Settings,
        items: &'a [Item],
        align: Align,
        width: f32,
        pad: f32,
    ) -> Element<'a, Message> {
        // Text whose letters sit high in its lines goes down by as much, to look centered in its cell.
        let room = settings.spacing.0 / 2.0;
        let middle = ui::source_editor::fonts::letters_middle(settings.style.font);
        let lift = -middle * settings.text_size.0;
        let content: Element<'a, Message> = match items {
            [item @ Item::Paragraph(_)] => self.item(settings, item, true),
            items => self.column(compact(settings), items).into(),
        };
        container(content)
            .width(width)
            .padding(Padding {
                top: (room + lift).max(0.0),
                bottom: (room - lift).max(0.0),
                left: pad,
                right: pad,
            })
            .align_x(match align {
                Align::Left => alignment::Horizontal::Left,
                Align::Center => alignment::Horizontal::Center,
                Align::Right => alignment::Horizontal::Right,
            })
            .into()
    }
}

/// A number or letter before a list item, on the baseline of its text.
fn label<'a>(
    settings: Settings,
    label: String,
    right_to_left: bool,
    width: f32,
) -> Element<'a, Message> {
    text(label)
        .size(settings.text_size)
        .font(settings.style.font)
        .shaping(text::Shaping::Advanced)
        .align_x(if right_to_left {
            alignment::Horizontal::Left
        } else {
            alignment::Horizontal::Right
        })
        .width(width)
        .into()
}

/// `marker` beside the first line of a list item, its middle level with the middle of the line's letters.
fn on_first_line<'a>(
    settings: Settings,
    marker: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let line = text::LineHeight::default().to_absolute(settings.text_size);
    let middle = ui::source_editor::fonts::letters_middle(settings.style.font);
    let shift = 2.0 * middle * settings.text_size.0;
    container(marker)
        .center_y(line)
        .padding(Padding {
            top: shift.max(0.0),
            bottom: (-shift).max(0.0),
            ..Padding::ZERO
        })
        .into()
}

fn line_color(theme: &Theme) -> iced::Color {
    ui::faded(ui::Scheme::of(theme).outline_variant, 0.5)
}

fn line(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(line_color(theme).into()),
        ..container::Style::default()
    }
}

/// Settings for blocks inside another, which stand closer together.
fn compact(settings: Settings) -> Settings {
    Settings {
        spacing: settings.spacing * 0.6,
        ..settings
    }
}

fn heading_size(settings: &Settings, level: u8) -> iced::Pixels {
    match level {
        0 | 1 => settings.h1_size,
        2 => settings.h2_size,
        3 => settings.h3_size,
        4 => settings.h4_size,
        5 => settings.h5_size,
        _ => settings.h6_size,
    }
}

/// Whether the text of `items` starts in a right to left script.
fn reads_right_to_left(items: &[Item]) -> bool {
    let first = items.iter().find_map(first_text);
    first.is_some_and(|text| ui::dir::text_direction(&text.shown()) == Some(true))
}

fn first_text(item: &Item) -> Option<&Text> {
    match item {
        Item::Heading(_, text) | Item::Paragraph(text) | Item::Caption(text) => Some(text),
        Item::CodeBlock { lines, .. } => lines.first(),
        Item::Definitions(entries) => entries.first()?.terms.first(),
        Item::Rule(_) | Item::Image { .. } => None,
        nested => inside(nested)
            .into_iter()
            .find_map(|items| items.iter().find_map(first_text)),
    }
}

fn measure(
    columns: &[page::Column],
    rows: &[page::Row],
    settings: &Settings,
    pictures: &HashMap<String, Picture>,
    room: f32,
) -> Grid {
    let count = rows
        .iter()
        .map(|row| row.cells.iter().map(|cell| cell.span.max(1)).sum())
        .max()
        .unwrap_or(0)
        .max(columns.len())
        .clamp(1, page::MOST_COLUMNS);
    let least = settings.text_size.0 * 1.5;
    let mut wanted = vec![(least, least); count];
    let mut widen = |at: usize, items: &[Item]| {
        if let Some(column) = wanted.get_mut(at) {
            let (natural, narrow) = widths(items, settings, pictures);
            // A little more than its text, so a word doesn't wrap for the width of a hair.
            column.0 = column.0.max(natural + 4.0);
            column.1 = column.1.max(narrow + 4.0);
        }
    };
    for (at, column) in columns.iter().enumerate() {
        widen(at, &column.header);
    }
    // The first rows say enough of a very long table.
    for row in rows.iter().take(1000) {
        let mut at: usize = 0;
        for cell in &row.cells {
            if cell.span <= 1 {
                widen(at, &cell.items);
            }
            at = at.saturating_add(cell.span.max(1));
        }
    }
    let pad = settings.spacing.0;
    let room = (room - 2.0 - (2.0 * pad + 1.0) * count as f32).max(least);
    let natural: f32 = wanted.iter().map(|(natural, _)| natural).sum();
    let shares: f32 = columns.iter().filter_map(|column| column.share).sum();
    // The widths the file gives matter once the text has to wrap.
    let widths = if natural > room && shares > 0.0 && columns.len() == count {
        wanted
            .iter()
            .zip(columns)
            .map(|((_, narrow), column)| (room * column.share.unwrap_or(0.0) / shares).max(*narrow))
            .collect()
    } else {
        fitted(&wanted, room)
    };
    Grid { widths, pad }
}

/// The height of `length` bytes of text wrapped at `width`.
fn lines(length: usize, size: f32, width: f32) -> f32 {
    let lines = (length as f32 * size * LETTER / width.max(size)).ceil();
    lines.max(1.0) * size * LINE
}

fn guess_all(items: &[Item], settings: &Settings, width: f32) -> f32 {
    let heights: f32 = items.iter().map(|item| guess(item, settings, width)).sum();
    heights + settings.spacing.0 * items.len().saturating_sub(1) as f32
}

/// About how tall `item` is, for the scrollbar until it is laid out.
fn guess(item: &Item, settings: &Settings, width: f32) -> f32 {
    let size = settings.text_size.0;
    let spacing = settings.spacing.0;
    match item {
        Item::Heading(level, title) => {
            lines(title.len(), heading_size(settings, *level).0, width) + size / 2.0
        }
        Item::Paragraph(paragraph) => lines(paragraph.len(), size, width),
        Item::Caption(caption) => lines(caption.len(), size * 0.875, width),
        Item::CodeBlock { lines, .. } => settings.code_size.0 * (LINE * lines.len() as f32 + 2.5),
        Item::List { start, bullets } => {
            let indent = match start {
                Some(_) => size * 2.0 + spacing,
                None => size * 0.5 + spacing * 3.0,
            };
            let inner = compact(*settings);
            let heights: f32 = bullets
                .iter()
                .map(|bullet| guess_all(&bullet.items, &inner, width - indent))
                .sum();
            heights + spacing * 0.75 * bullets.len().saturating_sub(1) as f32
        }
        Item::Quote(items) => guess_all(items, settings, width - spacing - 4.0),
        Item::Note { items, .. } => {
            guess_all(items, &compact(*settings), width - spacing * 2.75 - 4.0) + spacing * 1.5
        }
        Item::Definitions(entries) => {
            let inner = compact(*settings);
            let heights: f32 = entries
                .iter()
                .map(|entry| {
                    let terms: f32 = entry
                        .terms
                        .iter()
                        .map(|term| lines(term.len(), size, width))
                        .sum();
                    terms + guess_all(&entry.items, &inner, width - size * 1.75)
                })
                .sum();
            heights + spacing * 0.75 * entries.len().saturating_sub(1) as f32
        }
        Item::Rule(_) => 2.0,
        Item::Image { .. } => size * 10.0,
        Item::Table { columns, rows } => guess_table(columns, rows, settings, width),
    }
}

fn guess_table(
    columns: &[page::Column],
    rows: &[page::Row],
    settings: &Settings,
    width: f32,
) -> f32 {
    let count = columns.len().max(1) as f32;
    let one = settings.text_size.0 * LINE;
    let room = (width / count - 2.0 * settings.spacing.0).max(settings.text_size.0 * 4.0);
    let inner = compact(*settings);
    let heights: f32 = rows
        .iter()
        .map(|row| {
            let cells = row.cells.iter();
            cells
                .map(|cell| guess_all(&cell.items, &inner, room))
                .fold(one, f32::max)
        })
        .sum();
    heights + (rows.len() + 1) as f32 * (settings.spacing.0 + 1.0) + one
}

fn guess_row(row: &page::Row, grid: &Grid, inner: &Settings, spacing: f32) -> f32 {
    let mut at: usize = 0;
    let mut height = inner.text_size.0 * LINE;
    for cell in &row.cells {
        let span = cell.span.max(1);
        height = height.max(guess_all(&cell.items, inner, grid.width(at, span)));
        at = at.saturating_add(span);
    }
    height + spacing + 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_block_a_leaf_is_in() {
        let firsts = [Some(0), Some(3), None, Some(4), Some(9), None];
        let holder = |leaf| holder(firsts.len(), leaf, |index| firsts[index]);
        assert_eq!(
            [0, 2, 3, 5, 9, 30].map(holder),
            [Some(0), Some(0), Some(1), Some(3), Some(4), Some(4)]
        );
    }

    #[test]
    fn columns_share_the_width_there_is() {
        assert_eq!(fitted(&[(10.0, 5.0), (20.0, 5.0)], 100.0), [10.0, 20.0]);
        assert_eq!(fitted(&[(10.0, 5.0), (900.0, 50.0)], 100.0), [10.0, 90.0]);
        // Words that don't fit make the table wider than the page.
        let wide = fitted(&[(300.0, 80.0), (300.0, 80.0)], 100.0);
        assert!(wide.iter().all(|width| *width >= 80.0));
    }
}
