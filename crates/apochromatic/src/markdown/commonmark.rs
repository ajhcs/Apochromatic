//! Markdown read into the blocks the window draws. The rules for what a paragraph takes in follow iced's own Markdown
//! parser, which this replaces: that one copied the rest of the file for every block.

use std::mem;
use std::ops::Range;
use std::sync::Arc;

use pulldown_cmark::{Alignment, CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};

use super::page::{
    Align, Bullet, CODE, Cell, Column, DEEPEST, EMPHASIS, Item, Look, Piece, Row, STRONG, STRUCK,
    Text, small,
};

pub fn options() -> Options {
    Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
}

enum Scope {
    List {
        start: Option<u64>,
        bullets: Vec<Bullet>,
    },
    Quote(Vec<Item>),
    Table {
        alignment: Vec<Alignment>,
        columns: Vec<Column>,
        rows: Vec<Row>,
        current: Vec<Item>,
    },
}

#[derive(Default)]
struct Reader<'a> {
    markdown: &'a str,
    items: Vec<Item>,
    stack: Vec<Scope>,
    /// Blocks begun inside the deepest that is kept, which are not.
    skipped: usize,
    pieces: Vec<Piece>,
    look: Look,
    link: Option<Arc<str>>,
    image: Option<String>,
    metadata: bool,
    code: Option<(Option<Box<str>>, Vec<Text>, bool)>,
    /// The heading being read, and whether a picture broke it.
    heading: Option<u8>,
    pictured: bool,
    /// Just past a picture, where the next text's leading spaces don't show.
    after_image: bool,
}

pub fn parse(markdown: &str) -> Vec<Item> {
    let mut reader = Reader {
        markdown,
        ..Reader::default()
    };
    for (event, source) in Parser::new_ext(markdown, options()).into_offset_iter() {
        reader.read(event, source);
    }
    reader.items.shrink_to_fit();
    reader.items
}

impl Reader<'_> {
    fn produce(&mut self, item: Item) {
        match self.stack.last_mut() {
            Some(Scope::List { bullets, .. }) => {
                if let Some(bullet) = bullets.last_mut() {
                    bullet.items.push(item);
                }
            }
            Some(Scope::Quote(items)) => items.push(item),
            Some(Scope::Table { current, .. }) => current.push(item),
            None => self.items.push(item),
        }
    }

    fn text(&mut self) -> Text {
        Text {
            placed: true,
            ..Text::new(mem::take(&mut self.pieces))
        }
    }

    /// Ends the paragraph being read, if it has any text.
    fn paragraph(&mut self) {
        if !self.pieces.is_empty() {
            let text = self.text();
            self.produce(Item::Paragraph(text));
        }
    }

    fn push(&mut self, text: CowStr<'_>, look: Look, source: Range<usize>) {
        self.pieces.push(Piece {
            text: text.into_string().into(),
            look: self.look | look,
            link: self.link.clone(),
            source: small(source.start)..small(source.end),
        });
    }

    /// An empty paragraph where the text of an empty item or cell would start.
    fn push_empty(&mut self, at: usize) {
        self.pieces.push(Piece {
            source: small(at)..small(at),
            ..Piece::default()
        });
    }

    fn begin(&mut self, scope: Scope) {
        self.paragraph();
        if self.stack.len() < DEEPEST {
            self.stack.push(scope);
        } else {
            self.skipped += 1;
        }
    }

    /// The block that ends, unless it was one not kept.
    fn end(&mut self) -> Option<Scope> {
        if self.skipped > 0 {
            self.skipped -= 1;
            return None;
        }
        self.stack.pop()
    }

    fn read(&mut self, event: Event<'_>, source: Range<usize>) {
        if self.metadata {
            if matches!(event, Event::End(TagEnd::MetadataBlock(_))) {
                self.metadata = false;
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.finish(tag, source),
            Event::Text(text) => match &mut self.code {
                Some(_) => self.code_text(&text, source),
                None => self.plain_text(text, source),
            },
            Event::Code(code) => {
                self.after_image = false;
                self.push(code, CODE, source);
            }
            Event::SoftBreak | Event::HardBreak if self.after_image => {}
            Event::SoftBreak => self.push(CowStr::Borrowed(" "), 0, source),
            Event::HardBreak => self.push(CowStr::Borrowed("\n"), 0, source),
            Event::Rule => self.produce(Item::Rule(0)),
            Event::TaskListMarker(done) if self.skipped == 0 => {
                if let Some(Scope::List { bullets, .. }) = self.stack.last_mut()
                    && let Some(bullet) = bullets.last_mut()
                {
                    bullet.task = Some((done, 0));
                }
            }
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Heading { level, .. } => self.heading = Some(level as u8),
            Tag::Strong => self.look |= STRONG,
            Tag::Emphasis => self.look |= EMPHASIS,
            Tag::Strikethrough => self.look |= STRUCK,
            Tag::Link { dest_url, .. } => self.link = Some(Arc::from(&*dest_url)),
            Tag::Image { dest_url, .. } => {
                self.image = Some(dest_url.into_string());
                // A picture can't sit in a line, so the text before it shows above it.
                let text = self.text();
                if text.pieces.iter().all(|piece| piece.text.trim().is_empty()) {
                    return;
                }
                let item = match self.heading {
                    Some(level) => {
                        self.pictured = true;
                        Item::Heading(level, text)
                    }
                    None => Item::Paragraph(text),
                };
                self.produce(item);
            }
            Tag::List(start) => self.begin(Scope::List {
                start,
                bullets: Vec::new(),
            }),
            Tag::Item if self.skipped == 0 => {
                if let Some(Scope::List { bullets, .. }) = self.stack.last_mut() {
                    bullets.push(Bullet::default());
                }
            }
            Tag::BlockQuote(_) => self.begin(Scope::Quote(Vec::new())),
            Tag::CodeBlock(kind) => {
                self.paragraph();
                self.code = Some(match kind {
                    CodeBlockKind::Fenced(language) => (
                        (!language.is_empty()).then(|| language.into_string().into()),
                        Vec::new(),
                        true,
                    ),
                    // Its indent would have to be kept up in every line typed, so it is only shown.
                    CodeBlockKind::Indented => (None, Vec::new(), false),
                });
            }
            Tag::MetadataBlock(_) => self.metadata = true,
            Tag::Table(alignment) => self.begin(Scope::Table {
                columns: Vec::with_capacity(alignment.len()),
                alignment,
                rows: Vec::new(),
                current: Vec::new(),
            }),
            Tag::TableHead => self.look |= STRONG,
            Tag::TableRow if self.skipped == 0 => {
                if let Some(Scope::Table { rows, .. }) = self.stack.last_mut() {
                    rows.push(Row::default());
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self, tag: TagEnd, source: Range<usize>) {
        match tag {
            TagEnd::Heading(level) => {
                self.heading = None;
                self.after_image = false;
                // Nothing after a picture that ends the heading.
                if mem::take(&mut self.pictured) && self.pieces.is_empty() {
                    return;
                }
                let text = self.text();
                self.produce(Item::Heading(level as u8, text));
            }
            TagEnd::Strong => self.look &= !STRONG,
            TagEnd::Emphasis => self.look &= !EMPHASIS,
            TagEnd::Strikethrough => self.look &= !STRUCK,
            TagEnd::Link => self.link = None,
            TagEnd::Paragraph => {
                self.after_image = false;
                self.paragraph();
            }
            TagEnd::Item => {
                self.after_image = false;
                if self.pieces.is_empty()
                    && self.skipped == 0
                    && let Some(Scope::List { bullets, .. }) = self.stack.last()
                    && bullets.last().is_some_and(|bullet| bullet.items.is_empty())
                {
                    let item = &self.markdown[source.clone()];
                    let line = item.find('\n').unwrap_or(item.len());
                    self.push_empty(source.start + item[..line].trim_end_matches('\r').len());
                }
                self.paragraph();
                // Most hold one block, where a list makes room for four.
                if let Some(Scope::List { bullets, .. }) = self.stack.last_mut()
                    && let Some(bullet) = bullets.last_mut()
                {
                    bullet.items.shrink_to_fit();
                }
            }
            TagEnd::List(_) => {
                if let Some(Scope::List { start, mut bullets }) = self.end() {
                    bullets.shrink_to_fit();
                    self.produce(Item::List { start, bullets });
                }
            }
            TagEnd::BlockQuote(_) => {
                self.paragraph();
                if let Some(Scope::Quote(items)) = self.end() {
                    self.produce(Item::Quote(items));
                }
            }
            TagEnd::Image => {
                if let Some(url) = self.image.take() {
                    self.after_image = true;
                    let alt = self.text();
                    self.produce(Item::Image { url, alt, index: 0 });
                }
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut lines, _)) = self.code.take() {
                    lines.shrink_to_fit();
                    self.produce(Item::CodeBlock { language, lines });
                }
            }
            TagEnd::Table => {
                if let Some(Scope::Table { columns, rows, .. }) = self.end() {
                    self.produce(Item::Table { columns, rows });
                }
            }
            TagEnd::TableHead => self.look &= !STRONG,
            TagEnd::TableCell => self.cell(source),
            TagEnd::TableRow => {
                if let Some(Scope::Table { rows, .. }) = self.stack.last_mut()
                    && let Some(row) = rows.last_mut()
                {
                    row.cells.shrink_to_fit();
                }
            }
            _ => {}
        }
    }

    fn cell(&mut self, source: Range<usize>) {
        self.after_image = false;
        // An empty cell gets an empty paragraph where its text would go, past the space after its bar. A cell the row
        // leaves out has nowhere to go.
        let cell = &self.markdown[source.clone()];
        let left_out = source.is_empty() && self.markdown[..source.start].ends_with('\n');
        if self.pieces.is_empty() && !left_out && cell.trim().is_empty() && self.skipped == 0 {
            self.push_empty(source.start + usize::from(!cell.is_empty()));
        }
        self.paragraph();
        if self.skipped > 0 {
            return;
        }
        if let Some(Scope::Table {
            alignment,
            columns,
            rows,
            current,
        }) = self.stack.last_mut()
        {
            let mut items = mem::take(current);
            items.shrink_to_fit();
            if let Some(align) = alignment.get(columns.len()) {
                columns.push(Column {
                    header: items,
                    align: match align {
                        Alignment::None | Alignment::Left => Align::Left,
                        Alignment::Center => Align::Center,
                        Alignment::Right => Align::Right,
                    },
                    share: None,
                });
            } else if let Some(row) = rows.last_mut() {
                row.cells.push(Cell::new(items));
            }
        }
    }

    fn code_text(&mut self, text: &str, source: Range<usize>) {
        // Where each line is in the Markdown, if the text is as written there.
        let as_written = self.markdown.get(source.clone()) == Some(text);
        let Some((_, lines, fenced)) = &mut self.code else {
            return;
        };
        let mut offset = source.start;
        for line in text.split_inclusive('\n') {
            let shown = line.trim_end_matches(['\n', '\r']);
            lines.push(Text {
                placed: as_written && *fenced,
                ..Text::new(vec![Piece {
                    text: shown.into(),
                    source: small(offset)..small(offset + shown.len()),
                    ..Piece::default()
                }])
            });
            offset += line.len();
        }
    }

    fn plain_text(&mut self, text: CowStr<'_>, mut source: Range<usize>) {
        if mem::take(&mut self.after_image) {
            let trimmed = text.trim_start();
            if trimmed.is_empty() {
                self.after_image = true;
                return;
            }
            if self.markdown.get(source.clone()) == Some(&*text) {
                source.start += text.len() - trimmed.len();
                let trimmed = trimmed.to_owned();
                self.push(trimmed.into(), 0, source);
                return;
            }
        }
        self.push(text, 0, source);
    }
}
