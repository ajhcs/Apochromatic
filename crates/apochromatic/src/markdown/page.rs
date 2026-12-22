//! The blocks a document is drawn from, whichever language it was written in, and how they are numbered.
//!
//! A paragraph, line of code, rule or picture is a leaf, and its number among them says which one is edited, searched
//! or scrolled to.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use iced::widget::markdown::{Style, Uri};
use iced::widget::text::Span;
use iced::{Font, font};

use super::inline::Place;

/// Blocks nested deeper than this are drawn as if they were not, so no file can exhaust the stack.
pub const DEEPEST: usize = 24;

/// A table is no wider than this, whatever the file says.
pub const MOST_COLUMNS: usize = 1000;

/// How a piece of text looks, as a set of these.
pub type Look = u8;
pub const STRONG: Look = 1;
pub const EMPHASIS: Look = 2;
pub const STRUCK: Look = 4;
pub const CODE: Look = 8;
pub const UNDERLINED: Look = 16;
pub const MARKED: Look = 32;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Piece {
    pub text: Box<str>,
    pub look: Look,
    pub link: Option<Arc<str>>,
    /// The bytes of the file the text came from.
    pub source: Range<u32>,
}

impl Piece {
    pub fn new(text: impl Into<Box<str>>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    pub fn look(mut self, look: Look) -> Self {
        self.look |= look;
        self
    }

    pub fn link(mut self, link: impl Into<Arc<str>>) -> Self {
        self.link = Some(link.into());
        self
    }
}

/// The text of one leaf.
#[derive(Debug, Clone, Default)]
pub struct Text {
    pub pieces: Box<[Piece]>,
    /// The names links reach it by.
    pub anchors: Option<Box<[Box<str>]>>,
    /// Its number among the document's leaves.
    pub index: u32,
    pub place: Place,
    /// The pieces say where they are in the file, so the text can be edited where it shows.
    pub placed: bool,
}

/// A piece of a [`Text`] as the editing of paragraphs reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub text: String,
    pub range: Range<usize>,
    pub strong: bool,
    pub emphasis: bool,
    pub strikethrough: bool,
    pub code: bool,
    pub link: Option<Uri>,
}

impl Text {
    pub fn new(pieces: Vec<Piece>) -> Self {
        Self {
            pieces: pieces.into(),
            ..Self::default()
        }
    }

    pub fn plain(text: impl Into<Box<str>>) -> Self {
        Self::new(vec![Piece::new(text)])
    }

    /// The bytes of the file the text came from, from its first piece to its last.
    pub fn range(&self) -> Option<Range<usize>> {
        let (first, last) = (self.pieces.first()?, self.pieces.last()?);
        self.placed
            .then_some(first.source.start as usize..last.source.end as usize)
    }

    /// The text in pieces, each with the bytes it came from.
    pub fn sources(&self) -> Vec<Source> {
        if !self.placed {
            return Vec::new();
        }
        self.pieces
            .iter()
            .map(|piece| Source {
                text: piece.text.to_string(),
                range: piece.source.start as usize..piece.source.end as usize,
                strong: piece.look & STRONG != 0,
                emphasis: piece.look & EMPHASIS != 0,
                strikethrough: piece.look & STRUCK != 0,
                code: piece.look & CODE != 0,
                link: piece.link.as_deref().map(str::to_owned),
            })
            .collect()
    }

    pub fn shown(&self) -> Cow<'_, str> {
        match &*self.pieces {
            [piece] => Cow::Borrowed(&piece.text),
            pieces => Cow::Owned(pieces.iter().map(|piece| &*piece.text).collect()),
        }
    }

    pub fn len(&self) -> usize {
        self.pieces.iter().map(|piece| piece.text.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.iter().all(|piece| piece.text.is_empty())
    }

    /// The pieces as they are drawn.
    pub fn spans(&self, style: &Style) -> Vec<Span<'static, Uri>> {
        self.pieces
            .iter()
            .map(|piece| {
                let has = |look| piece.look & look != 0;
                let span = Span::new(piece.text.to_string())
                    .strikethrough(has(STRUCK))
                    .underline(has(UNDERLINED));
                let span = if has(CODE) {
                    span.font(style.inline_code_font)
                        .color(style.inline_code_color)
                        .background(style.inline_code_highlight.background)
                        .border(style.inline_code_highlight.border)
                        .padding(style.inline_code_padding)
                } else {
                    let span = span.font(Font {
                        weight: if has(STRONG) {
                            font::Weight::Bold
                        } else {
                            style.font.weight
                        },
                        style: if has(EMPHASIS) {
                            font::Style::Italic
                        } else {
                            style.font.style
                        },
                        ..style.font
                    });
                    if has(MARKED) {
                        span.background(style.inline_code_highlight.background)
                            .border(style.inline_code_highlight.border)
                    } else {
                        span
                    }
                };
                match &piece.link {
                    Some(link) => span
                        .color(style.link_color)
                        .underline(true)
                        .link(link.to_string()),
                    None => span,
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub enum Item {
    /// Of a level from 1 to 6.
    Heading(u8, Text),
    Paragraph(Text),
    /// A small line of text that belongs to the block next to it, such as a table's title.
    Caption(Text),
    CodeBlock {
        language: Option<Box<str>>,
        lines: Vec<Text>,
    },
    List {
        /// The first number, if it is numbered.
        start: Option<u64>,
        bullets: Vec<Bullet>,
    },
    Image {
        url: Uri,
        alt: Text,
        index: u32,
    },
    Quote(Vec<Item>),
    /// A horizontal rule, with its number among the leaves.
    Rule(u32),
    Table {
        columns: Vec<Column>,
        rows: Vec<Row>,
    },
    Definitions(Vec<Definition>),
    /// Text set apart in a box, such as a warning.
    Note {
        tone: Tone,
        items: Vec<Item>,
    },
}

/// What a note is for, which gives its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Note,
    Tip,
    Warning,
}

#[derive(Debug, Clone, Default)]
pub struct Bullet {
    pub items: Vec<Item>,
    /// A task, with whether it is done and its number among the document's tasks.
    pub task: Option<(bool, u32)>,
    /// Stands before the item in place of its dot or number.
    pub marker: Option<Box<str>>,
}

impl Bullet {
    pub fn new(items: Vec<Item>) -> Self {
        Self {
            items,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone)]
pub struct Definition {
    pub terms: Vec<Text>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Default)]
pub struct Column {
    pub header: Vec<Item>,
    pub align: Align,
    /// Its share of the width, where the file gives one.
    pub share: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// It heads the columns, or sums them up below.
    pub header: bool,
}

#[derive(Debug, Clone)]
pub struct Cell {
    pub items: Vec<Item>,
    /// How many columns it takes up.
    pub span: usize,
}

impl Cell {
    pub fn new(items: Vec<Item>) -> Self {
        Self { items, span: 1 }
    }
}

/// A line of the table of contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub level: u8,
    pub title: String,
    /// The leaf it goes to; for a file shown as its source, the line.
    pub at: usize,
}

/// A document ready to draw.
#[derive(Debug, Clone, Default)]
pub struct Page {
    pub items: Vec<Item>,
    /// How many leaves it has.
    pub leaves: usize,
    /// How many task list items it has.
    pub tasks: usize,
    pub outline: Vec<Entry>,
    /// The leaf each name goes to.
    pub anchors: HashMap<Box<str>, usize>,
    pub pictures: Vec<Uri>,
}

impl Page {
    /// Numbers the leaves of `items` and lists the headings, named by `slug` for links to them.
    pub fn new(mut items: Vec<Item>, slug: fn(&str) -> String) -> Self {
        let mut numbering = Numbering {
            page: Page::default(),
            slug,
        };
        numbering.walk(&mut items, false);
        let mut page = numbering.page;
        page.items = items;
        page
    }

    /// The same, for a document whose links to places in it may lead nowhere, which are only text then.
    pub fn linked(items: Vec<Item>, slug: fn(&str) -> String) -> Self {
        let mut page = Self::new(items, slug);
        let anchors = &page.anchors;
        each_text(&mut page.items, &mut |text| {
            for piece in &mut text.pieces {
                let place = piece
                    .link
                    .as_deref()
                    .and_then(|link| link.strip_prefix('#'));
                if place.is_some_and(|place| !anchors.contains_key(place)) {
                    piece.link = None;
                }
            }
        });
        page
    }
}

/// Changes the text of every leaf in `items`.
fn each_text(items: &mut [Item], change: &mut impl FnMut(&mut Text)) {
    for item in items {
        match item {
            Item::Heading(_, text) | Item::Paragraph(text) | Item::Caption(text) => change(text),
            Item::CodeBlock { lines, .. } => lines.iter_mut().for_each(&mut *change),
            Item::List { bullets, .. } => {
                for bullet in bullets {
                    each_text(&mut bullet.items, change);
                }
            }
            Item::Quote(items) | Item::Note { items, .. } => each_text(items, change),
            Item::Table { columns, rows } => {
                for column in columns {
                    each_text(&mut column.header, change);
                }
                for cell in rows.iter_mut().flat_map(|row| &mut row.cells) {
                    each_text(&mut cell.items, change);
                }
            }
            Item::Definitions(entries) => {
                for entry in entries {
                    entry.terms.iter_mut().for_each(&mut *change);
                    each_text(&mut entry.items, change);
                }
            }
            Item::Image { alt, .. } => change(alt),
            Item::Rule(_) => {}
        }
    }
}

/// Makes the text of a table's header bold.
pub fn embolden(items: &mut [Item]) {
    each_text(items, &mut |text| {
        for piece in &mut text.pieces {
            piece.look |= STRONG;
        }
    });
}

/// Pieces put together from left to right, those that look the same as one.
#[derive(Debug, Default)]
pub struct Pieces(Vec<Piece>);

impl Pieces {
    pub fn push(&mut self, text: &str, look: Look, link: Option<Arc<str>>) {
        if !text.is_empty() {
            self.add(Piece {
                look,
                link,
                ..Piece::new(text)
            });
        }
    }

    pub fn add(&mut self, piece: Piece) {
        match self.0.last_mut() {
            Some(last) if last.look == piece.look && last.link == piece.link => {
                let mut text = std::mem::take(&mut last.text).into_string();
                text.push_str(&piece.text);
                last.text = text.into();
            }
            _ => self.0.push(piece),
        }
    }

    pub fn done(self) -> Vec<Piece> {
        self.0
    }
}

/// `text` with one space where there are more, as they mean no more in a paragraph.
pub fn single_spaced(text: &str) -> Cow<'_, str> {
    if !text.contains("  ") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        if letter != ' ' || !out.ends_with(' ') {
            out.push(letter);
        }
    }
    Cow::Owned(out)
}

/// Raised or, without `up`, lowered text, in the characters there are for it.
pub fn script(text: &str, up: bool) -> String {
    const PLAIN: &str = "0123456789+-=()n";
    const RAISED: &str = "\u{2070}\u{b9}\u{b2}\u{b3}\u{2074}\u{2075}\u{2076}\u{2077}\u{2078}\u{2079}\u{207a}\u{207b}\u{207c}\u{207d}\u{207e}\u{207f}";
    const LOWERED: &str = "\u{2080}\u{2081}\u{2082}\u{2083}\u{2084}\u{2085}\u{2086}\u{2087}\u{2088}\u{2089}\u{208a}\u{208b}\u{208c}\u{208d}\u{208e}\u{2099}";
    let set = if up { RAISED } else { LOWERED };
    let changed: Option<String> = text
        .chars()
        .map(|character| {
            let at = PLAIN.find(character)?;
            set.chars().nth(at)
        })
        .collect();
    let mark = if up { '^' } else { '_' };
    match changed {
        Some(changed) => changed,
        // As ordinals and trademarks are commonly read without a mark.
        None if up
            && matches!(
                text,
                "st" | "nd" | "rd" | "th" | "TM" | "(R)" | "\u{2122}" | "\u{ae}"
            ) =>
        {
            text.to_owned()
        }
        None if text.chars().all(char::is_alphanumeric) => format!("{mark}{text}"),
        None => format!("{mark}({text})"),
    }
}

/// The records of a table written with `delimiter` between its cells, which may be in quotes.
pub fn separated(text: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' if quoted && letters.next_if_eq(&'"').is_some() => cell.push('"'),
            '"' if quoted => quoted = false,
            _ if quoted => cell.push(letter),
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            '\n' => {
                record.push(std::mem::take(&mut cell));
                records.push(std::mem::take(&mut record));
            }
            _ if letter == delimiter => {
                if record.len() < MOST_COLUMNS {
                    record.push(std::mem::take(&mut cell));
                }
            }
            _ => cell.push(letter),
        }
    }
    if !cell.is_empty() || !record.is_empty() {
        record.push(cell);
        records.push(record);
    }
    records.retain(|record| record.iter().any(|cell| !cell.trim().is_empty()));
    records
}

/// The text of the file `reference` names, if it is in `folder` and no larger than `room`.
pub fn read_within(folder: &Path, reference: &str, room: usize) -> Option<String> {
    let path = within(folder, reference)?;
    let metadata = std::fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > room as u64 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// How long the web or mail address `text` starts with is, if it does with one.
pub fn address(text: &str) -> Option<usize> {
    let web = ["https://", "http://", "ftp://", "mailto:", "irc://"]
        .iter()
        .find(|scheme| text.starts_with(**scheme));
    if let Some(scheme) = web {
        let end = text
            .find(|letter: char| {
                letter.is_whitespace() || letter.is_control() || "<>\"`|".contains(letter)
            })
            .unwrap_or(text.len());
        let mut address = &text[..end];
        // What ends a sentence or closes a bracket around it is not a part.
        while let Some(last) = address.chars().next_back()
            && (".,;:!?'*_".contains(last)
                || (last == ')' && !address.contains('('))
                || (last == ']' && !address.contains('['))
                || last == '}')
        {
            address = &address[..address.len() - last.len_utf8()];
        }
        return (address.len() > scheme.len()).then_some(address.len());
    }
    let part = |byte: &u8| byte.is_ascii_alphanumeric() || b"._-+".contains(byte);
    let bytes = text.as_bytes();
    let name = bytes.iter().take(65).take_while(|byte| part(byte)).count();
    if name == 0 || bytes.get(name) != Some(&b'@') {
        return None;
    }
    let host = &text[name + 1..];
    let end = host.bytes().take(255).take_while(|byte| part(byte)).count();
    let host = host[..end].trim_end_matches(['.', '-', '_', '+']);
    (host.contains('.') && !host.contains("..")).then_some(name + 1 + host.len())
}

struct Numbering {
    page: Page,
    slug: fn(&str) -> String,
}

impl Numbering {
    fn next(&mut self) -> usize {
        self.page.leaves += 1;
        self.page.leaves - 1
    }

    fn text(&mut self, text: &mut Text, place: Place) -> usize {
        let index = self.next();
        text.index = small(index);
        text.place = place;
        for name in text.anchors.take().into_iter().flatten() {
            self.page.anchors.entry(name).or_insert(index);
        }
        index
    }

    fn walk(&mut self, items: &mut [Item], table: bool) {
        let place = Place {
            table,
            ..Place::default()
        };
        for item in items {
            match item {
                Item::Heading(level, text) => {
                    let index = self.text(text, place);
                    let title = text.shown().trim().to_owned();
                    let name = (self.slug)(&title);
                    let mut unique = name.clone();
                    let mut count = 1;
                    // As GitHub names headings with the same title.
                    while self.page.anchors.contains_key(unique.as_str()) && count < 100 {
                        unique = format!("{name}-{count}");
                        count += 1;
                    }
                    self.page.anchors.entry(unique.into()).or_insert(index);
                    if !title.is_empty() {
                        self.page.outline.push(Entry {
                            level: *level,
                            title,
                            at: index,
                        });
                    }
                }
                Item::Paragraph(text) | Item::Caption(text) => {
                    self.text(text, place);
                }
                Item::CodeBlock { lines, .. } => {
                    for line in lines {
                        self.text(
                            line,
                            Place {
                                code: true,
                                ..place
                            },
                        );
                    }
                }
                Item::List { bullets, .. } => {
                    for bullet in bullets {
                        if let Some((_, number)) = &mut bullet.task {
                            *number = small(self.page.tasks);
                            self.page.tasks += 1;
                        }
                        self.walk(&mut bullet.items, table);
                    }
                }
                Item::Quote(items) | Item::Note { items, .. } => self.walk(items, table),
                Item::Table { columns, rows } => {
                    for column in columns {
                        self.walk(&mut column.header, true);
                    }
                    for cell in rows.iter_mut().flat_map(|row| &mut row.cells) {
                        self.walk(&mut cell.items, true);
                    }
                }
                Item::Definitions(entries) => {
                    for entry in entries {
                        for term in &mut entry.terms {
                            self.text(term, place);
                        }
                        self.walk(&mut entry.items, table);
                    }
                }
                Item::Rule(index) => *index = small(self.next()),
                Item::Image { url, index, alt } => {
                    let number = self.next();
                    *index = small(number);
                    for name in alt.anchors.take().into_iter().flatten() {
                        self.page.anchors.entry(name).or_insert(number);
                    }
                    self.page.pictures.push(url.clone());
                }
            }
        }
    }
}

/// A leaf as `leaves` lists it.
#[derive(Debug, Clone, Copy)]
pub enum Leaf<'a> {
    Text(&'a Text),
    Rule,
    Image,
}

/// Calls `see` with every leaf of `items`, in order, with where each sits.
pub fn each_leaf<'a>(items: &'a [Item], table: bool, see: &mut impl FnMut(Leaf<'a>, Place)) {
    let place = Place {
        table,
        ..Place::default()
    };
    for item in items {
        match item {
            Item::Heading(_, text) | Item::Paragraph(text) | Item::Caption(text) => {
                see(Leaf::Text(text), place)
            }
            Item::CodeBlock { lines, .. } => {
                for line in lines {
                    see(
                        Leaf::Text(line),
                        Place {
                            code: true,
                            ..place
                        },
                    );
                }
            }
            Item::List { bullets, .. } => {
                for bullet in bullets {
                    each_leaf(&bullet.items, table, see);
                }
            }
            Item::Quote(items) | Item::Note { items, .. } => each_leaf(items, table, see),
            Item::Table { columns, rows } => {
                for column in columns {
                    each_leaf(&column.header, true, see);
                }
                for cell in rows.iter().flat_map(|row| &row.cells) {
                    each_leaf(&cell.items, true, see);
                }
            }
            Item::Definitions(entries) => {
                for entry in entries {
                    for term in &entry.terms {
                        see(Leaf::Text(term), place);
                    }
                    each_leaf(&entry.items, table, see);
                }
            }
            Item::Rule(_) => see(
                Leaf::Rule,
                Place {
                    whole: true,
                    ..place
                },
            ),
            Item::Image { .. } => see(
                Leaf::Image,
                Place {
                    whole: true,
                    picture: true,
                    ..place
                },
            ),
        }
    }
}

/// The number of the first leaf in `item`, if it has any.
pub fn first_leaf(item: &Item) -> Option<usize> {
    match item {
        Item::Heading(_, text) | Item::Paragraph(text) | Item::Caption(text) => {
            Some(text.index as usize)
        }
        Item::CodeBlock { lines, .. } => lines.first().map(|line| line.index as usize),
        Item::List { bullets, .. } => bullets
            .iter()
            .find_map(|bullet| bullet.items.iter().find_map(first_leaf)),
        Item::Quote(items) | Item::Note { items, .. } => items.iter().find_map(first_leaf),
        Item::Table { columns, rows } => columns
            .iter()
            .map(|column| &column.header)
            .chain(
                rows.iter()
                    .flat_map(|row| &row.cells)
                    .map(|cell| &cell.items),
            )
            .find_map(|cell| cell.iter().find_map(first_leaf)),
        Item::Definitions(entries) => entries.iter().find_map(|entry| {
            entry
                .terms
                .first()
                .map(|term| term.index as usize)
                .or_else(|| entry.items.iter().find_map(first_leaf))
        }),
        Item::Rule(index) | Item::Image { index, .. } => Some(*index as usize),
    }
}

/// The file `reference` names, if it is in the folder `base` or below it.
pub fn within(base: &Path, reference: &str) -> Option<PathBuf> {
    let reference = Path::new(reference);
    let plain = |part| {
        matches!(
            part,
            Component::Normal(_) | Component::CurDir | Component::ParentDir
        )
    };
    if !reference.components().all(plain) {
        return None;
    }
    let base = if base.as_os_str().is_empty() {
        Path::new(".")
    } else {
        base
    };
    // Links to elsewhere are followed before looking.
    let path = base.join(reference).canonicalize().ok()?;
    path.starts_with(base.canonicalize().ok()?).then_some(path)
}

/// Files are far smaller than this holds.
pub fn small(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// A heading's name in links to it, as GitHub makes it.
pub fn slug(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .filter_map(|character| match character {
            ' ' => Some('-'),
            '-' | '_' => Some(character),
            _ => character.is_alphanumeric().then_some(character),
        })
        .collect()
}

/// The blocks in short, for tests: the kind of each and its text, with marks for how it looks.
#[cfg(test)]
pub fn outline_of(items: &[Item]) -> String {
    fn text(text: &Text) -> String {
        let shown = text.pieces.iter().map(|piece| {
            let mut shown = piece.text.to_string();
            for (look, mark) in [
                (CODE, "`"),
                (STRONG, "*"),
                (EMPHASIS, "/"),
                (STRUCK, "~"),
                (UNDERLINED, "_"),
                (MARKED, "#"),
            ] {
                if piece.look & look != 0 {
                    shown = format!("{mark}{shown}{mark}");
                }
            }
            match &piece.link {
                Some(link) => format!("[{shown}]({link})"),
                None => shown,
            }
        });
        shown.collect()
    }
    fn all(items: &[Item]) -> String {
        let shown: Vec<String> = items.iter().map(one).collect();
        shown.join(";")
    }
    fn one(item: &Item) -> String {
        match item {
            Item::Heading(level, title) => format!("h{level} {}", text(title)),
            Item::Paragraph(paragraph) => format!("p {}", text(paragraph)),
            Item::Caption(caption) => format!("cap {}", text(caption)),
            Item::CodeBlock { language, lines } => {
                let lines: Vec<String> = lines.iter().map(text).collect();
                let language = language.as_ref().map(|name| format!(":{name}"));
                format!("code{} {}", language.unwrap_or_default(), lines.join("|"))
            }
            Item::List { start, bullets } => {
                let marked = bullets.iter().any(|bullet| bullet.marker.is_some());
                let mut shown = match start {
                    Some(start) => format!("ol{start}"),
                    None if marked => "ol".to_owned(),
                    None => "ul".to_owned(),
                };
                for bullet in bullets {
                    let marker = match (&bullet.marker, bullet.task) {
                        (Some(marker), _) => format!("{marker} "),
                        (None, Some((done, _))) => format!("{} ", if done { "[x]" } else { "[ ]" }),
                        (None, None) => String::new(),
                    };
                    shown += &format!("[{marker}{}]", all(&bullet.items));
                }
                shown
            }
            Item::Image { url, .. } => format!("img {url}"),
            Item::Quote(items) => format!("quote[{}]", all(items)),
            Item::Rule(_) => "hr".to_owned(),
            Item::Table { rows, .. } => {
                let mut shown = "table".to_owned();
                for row in rows {
                    let cells: Vec<String> = row
                        .cells
                        .iter()
                        .map(|cell| {
                            let items = all(&cell.items);
                            let items = items.strip_prefix("p ").unwrap_or(&items);
                            match cell.span {
                                1 => items.to_owned(),
                                span => format!("{items}<{span}>"),
                            }
                        })
                        .collect();
                    shown += if row.header { "\n # " } else { "\n " };
                    shown += &cells.join(" | ");
                }
                shown
            }
            Item::Definitions(entries) => {
                let entries: Vec<String> = entries
                    .iter()
                    .map(|entry| {
                        let terms: Vec<String> = entry.terms.iter().map(text).collect();
                        format!("{}: {}", terms.join(", "), all(&entry.items))
                    })
                    .collect();
                format!("dl{{{}}}", entries.join("|"))
            }
            Item::Note { items, .. } => format!("note[{}]", all(items)),
        }
    }
    let shown: Vec<String> = items.iter().map(one).collect();
    shown.join("\n")
}

/// Hands `read` the text cut anywhere, and with characters changed.
#[cfg(test)]
pub fn mangled(text: &str, mut read: impl FnMut(&str)) {
    for (at, letter) in text.char_indices() {
        read(&text[..at]);
        read(&text[at..]);
        let others = ["", "\n", " ", "\u{e9}", "|", "*", "`", "[", "="];
        for other in [others[at % 9], others[at / 9 % 9]] {
            read(&format!(
                "{}{other}{}",
                &text[..at],
                &text[at + letter.len_utf8()..]
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_end_before_punctuation() {
        assert_eq!(
            address("https://a.b/c_(d)). x"),
            Some("https://a.b/c_(d))".len())
        );
        assert_eq!(address("http://a.b/c). x"), Some("http://a.b/c".len()));
        assert_eq!(address("http://"), None);
        assert_eq!(address("me@a.org."), Some("me@a.org".len()));
        assert_eq!(address("me@here"), None);
    }

    #[test]
    fn records_keep_quoted_cells_whole() {
        assert_eq!(
            separated("a,\"b, \"\"c\"\"\nd\"\n\n1,", ','),
            vec![vec!["a", "b, \"c\"\nd"], vec!["1", ""]]
        );
    }
}
