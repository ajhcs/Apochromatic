//! Headings, lists, quotes and code blocks, changed through the marks that start a paragraph's lines.

use std::ops::Range;

use iced::widget::markdown;

use super::inline::{Change, EMPTY, escape_line};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Bullet,
    Numbered,
    Task,
}

/// What holds a paragraph or line of code.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kind {
    /// Its level, if it is a heading.
    pub heading: Option<u8>,
    /// The innermost list it is in.
    pub list: Option<List>,
    pub quote: bool,
    pub code: bool,
    pub table: bool,
    /// A horizontal rule or a picture, which formats pass over.
    pub whole: bool,
}

/// What the format bar makes paragraphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A heading of this level, or with none, body text.
    Heading(Option<u8>),
    List(List),
    Quote,
    Code,
}

/// A paragraph or line of code a format changes.
#[derive(Debug, Clone)]
pub struct Part {
    /// Its Markdown from its first mark to its last.
    pub bounds: Range<usize>,
    pub kind: Kind,
    /// Its text as it shows.
    pub text: String,
}

/// What each paragraph and line of code is, in the order `inline::leaves` lists them.
pub fn kinds(items: &[markdown::Item]) -> Vec<Kind> {
    fn walk(items: &[markdown::Item], within: Kind, out: &mut Vec<Kind>) {
        for item in items {
            match item {
                markdown::Item::Heading(level, _) => {
                    let level = match level {
                        markdown::HeadingLevel::H1 => 1,
                        markdown::HeadingLevel::H2 => 2,
                        markdown::HeadingLevel::H3 => 3,
                        markdown::HeadingLevel::H4 => 4,
                        markdown::HeadingLevel::H5 => 5,
                        markdown::HeadingLevel::H6 => 6,
                    };
                    out.push(Kind {
                        heading: Some(level),
                        ..within
                    });
                }
                markdown::Item::Paragraph(_) => out.push(within),
                markdown::Item::CodeBlock { lines, .. } => {
                    out.extend(lines.iter().map(|_| Kind {
                        code: true,
                        ..within
                    }));
                }
                markdown::Item::List { start, bullets } => {
                    for bullet in bullets {
                        let list = match bullet {
                            markdown::Bullet::Task { .. } => List::Task,
                            markdown::Bullet::Point { .. } if start.is_some() => List::Numbered,
                            markdown::Bullet::Point { .. } => List::Bullet,
                        };
                        let (markdown::Bullet::Point { items }
                        | markdown::Bullet::Task { items, .. }) = bullet;
                        let within = Kind {
                            list: Some(list),
                            ..within
                        };
                        walk(items, within, out);
                    }
                }
                markdown::Item::Quote(items) => {
                    let within = Kind {
                        quote: true,
                        ..within
                    };
                    walk(items, within, out);
                }
                markdown::Item::Table { columns, rows } => {
                    let cell = Kind {
                        table: true,
                        ..within
                    };
                    for column in columns {
                        walk(&column.header, cell, out);
                    }
                    for row in rows {
                        for items in row.cells() {
                            walk(items, cell, out);
                        }
                    }
                }
                markdown::Item::Rule | markdown::Item::Image { .. } => out.push(Kind {
                    whole: true,
                    ..within
                }),
            }
        }
    }
    let mut out = Vec::new();
    walk(items, Kind::default(), &mut out);
    out
}

/// The kinds a format changes: never rules, and code blocks only where it is a code block.
fn changed(kinds: &[Kind], format: Format) -> impl Iterator<Item = &Kind> {
    kinds
        .iter()
        .filter(move |kind| !kind.whole && (format == Format::Code || !kind.code))
}

/// Whether all of `kinds` already are `format`, so the bar shows it lit and takes it off.
pub fn all(kinds: &[Kind], format: Format) -> bool {
    let mut kinds = changed(kinds, format).peekable();
    kinds.peek().is_some()
        && kinds.all(|kind| match format {
            Format::Heading(level) => kind.heading == level,
            Format::List(list) => kind.list == Some(list),
            Format::Quote => kind.quote,
            Format::Code => kind.code,
        })
}

/// Whether the bar can make `kinds` into `format`: never table cells, and lines of code only back into paragraphs.
/// Rules, and code blocks selected with text, stay as they are.
pub fn allowed(kinds: &[Kind], format: Format) -> bool {
    let kinds: Vec<&Kind> = changed(kinds, format).collect();
    let code = kinds.iter().filter(|kind| kind.code).count();
    !kinds.is_empty()
        && !kinds.iter().any(|kind| kind.table)
        && (format != Format::Code || code == 0 || code == kinds.len())
}

/// Whether `format` passes over a paragraph of `kind`, splitting the paragraphs it changes in runs.
pub fn passes(kind: Kind, format: Format) -> bool {
    kind.whole || (kind.code && format != Format::Code)
}

/// Makes `parts`, paragraphs one after another, into `format`, or with `on` false takes it off them.
pub fn change(markdown: &str, parts: &[Part], format: Format, on: bool) -> Option<Change> {
    let first = parts.first()?;
    let placed = parts.iter().all(|part| !part.bounds.is_empty());
    if !placed && !(format == Format::Code && !on) {
        return None;
    }
    let start = line_start(markdown, first.bounds.start);
    let end = part_end(markdown, parts.last()?);
    let text = match format {
        Format::Code if on => return code_on(markdown, parts),
        Format::Code => return code_off(markdown, parts),
        Format::Quote => quote(&markdown[start..end], on),
        // A heading level is picked from a menu, so it is never taken off.
        Format::Heading(level) => heading(markdown, parts, level),
        Format::List(list) => return list_change(markdown, parts, list, on),
    };
    (text != markdown[start..end]).then(|| Change {
        caret: start + text.len(),
        range: start..end,
        text,
        leaf: None,
    })
}

/// Makes or takes off list items, numbering the ordered lists the change touches.
fn list_change(markdown: &str, parts: &[Part], list: List, on: bool) -> Option<Change> {
    let (widened, parts) = if on {
        widen(markdown, parts, list)
    } else {
        (markdown.to_owned(), parts.to_vec())
    };
    let start = line_start(&widened, parts.first()?.bounds.start);
    let end = part_end(&widened, parts.last()?);
    let text = if on {
        list_on(&widened, &parts, list)
    } else {
        list_off(&widened, &parts)
    };
    let caret = start + text.len();
    let restart = numbered_item(&widened, end + 1);
    let mut changed = widened.clone();
    changed.replace_range(start..end, &text);
    // An item numbered other than 1 can't start a list straight after text, which would take it in.
    if let Some(number) = restart {
        changed.replace_range(number.start + caret - end..number.end + caret - end, "1");
    }
    let edits = renumber(&changed, start..caret);
    let caret = moved_by(&edits, caret);
    let changed = edited(&changed, edits);
    diff(markdown, &changed, caret)
}

/// The one change that makes `markdown` into `changed`, with the caret at byte `caret` of `changed`.
pub fn diff(markdown: &str, changed: &str, caret: usize) -> Option<Change> {
    if changed == markdown {
        return None;
    }
    let same = |left: &str, right: &str| {
        left.bytes()
            .zip(right.bytes())
            .take_while(|(a, b)| a == b)
            .count()
    };
    let mut before = same(markdown, changed);
    while !markdown.is_char_boundary(before) || !changed.is_char_boundary(before) {
        before -= 1;
    }
    let room = markdown.len().min(changed.len()) - before;
    let mut after = markdown
        .bytes()
        .rev()
        .zip(changed.bytes().rev())
        .take(room)
        .take_while(|(a, b)| a == b)
        .count();
    while !markdown.is_char_boundary(markdown.len() - after) {
        after -= 1;
    }
    Some(Change {
        caret,
        range: before..markdown.len() - after,
        text: changed[before..changed.len() - after].to_owned(),
        leaf: None,
    })
}

/// Makes `changes`, which don't overlap, as one change, with the caret where change `keep` puts it.
pub fn combine(markdown: &str, changes: &[Change], keep: usize) -> Option<Change> {
    let kept = changes.get(keep)?;
    let mut sorted: Vec<&Change> = changes.iter().collect();
    sorted.sort_by_key(|change| std::cmp::Reverse(change.range.start));
    if sorted
        .windows(2)
        .any(|pair| pair[1].range.end > pair[0].range.start)
    {
        return None;
    }
    let mut changed = markdown.to_owned();
    for change in &sorted {
        changed.replace_range(change.range.clone(), &change.text);
    }
    let caret = changes
        .iter()
        .filter(|change| change.range.end <= kept.range.start && !std::ptr::eq(*change, kept))
        .fold(kept.caret, |caret, change| {
            caret + change.text.len() - change.range.len()
        });
    diff(markdown, &changed, caret)
}

/// Where each horizontal rule is written, in order.
pub fn rules(markdown: &str) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, Parser};
    Parser::new_ext(markdown, options())
        .into_offset_iter()
        .filter_map(|(event, range)| matches!(event, Event::Rule).then_some(range))
        .collect()
}

/// Where each picture is written, `![description](address)`.
pub fn pictures(markdown: &str) -> Vec<Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag};
    Parser::new_ext(markdown, options())
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::Image { .. })).then_some(range)
        })
        .collect()
}

/// A picture as written: what it shows in words, where it is, and its title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picture {
    pub description: String,
    pub address: String,
    pub title: String,
}

impl Picture {
    /// The picture written at `range`.
    pub fn read(markdown: &str, range: &Range<usize>) -> Option<Self> {
        use pulldown_cmark::{Event, Parser, Tag, TagEnd};
        let mut events = Parser::new_ext(markdown, options()).into_offset_iter();
        let mut picture = events.find_map(|(event, at)| match event {
            Event::Start(Tag::Image {
                dest_url, title, ..
            }) if at == *range => Some(Self {
                description: String::new(),
                address: dest_url.into_string(),
                title: title.into_string(),
            }),
            _ => None,
        })?;
        let mut depth = 0;
        for (event, _) in events {
            match event {
                Event::Start(Tag::Image { .. }) => depth += 1,
                Event::End(TagEnd::Image) if depth == 0 => break,
                Event::End(TagEnd::Image) => depth -= 1,
                Event::Text(text) | Event::Code(text) => picture.description.push_str(&text),
                Event::SoftBreak | Event::HardBreak => picture.description.push(' '),
                _ => {}
            }
        }
        Some(picture)
    }

    pub fn write(&self) -> String {
        let mut description = String::new();
        for letter in self.description.chars() {
            if matches!(letter, '\\' | '[' | ']') {
                description.push('\\');
            }
            description.push(letter);
        }
        let plain = !self.address.is_empty()
            && !self
                .address
                .chars()
                .any(|letter| letter.is_whitespace() || matches!(letter, '(' | ')' | '<' | '>'));
        let address = if plain {
            self.address.clone()
        } else {
            format!("<{}>", self.address.replace('<', "%3C").replace('>', "%3E"))
        };
        let title = if self.title.is_empty() {
            String::new()
        } else {
            format!(
                " \"{}\"",
                self.title.replace('\\', "\\\\").replace('"', "\\\"")
            )
        };
        format!("![{description}]({address}{title})")
    }
}

/// Where each task list item's box is written, `[ ]` or `[x]`, and whether it is checked.
pub fn tasks(markdown: &str) -> Vec<(Range<usize>, bool)> {
    use pulldown_cmark::{Event, Parser};
    Parser::new_ext(markdown, options())
        .into_offset_iter()
        .filter_map(|(event, range)| match event {
            Event::TaskListMarker(done) => Some((range, done)),
            _ => None,
        })
        .collect()
}

/// Where the code block holding byte `at` is written, from its first fence to its last.
pub fn code_block_at(markdown: &str, at: usize) -> Option<Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag};
    Parser::new_ext(markdown, options())
        .into_offset_iter()
        .find_map(|(event, range)| {
            (matches!(event, Event::Start(Tag::CodeBlock(_))) && range.contains(&at))
                .then_some(range)
        })
}

/// Puts `inserted` in the place of the picture written at `range`, taking out the picture's line when nothing else is
/// written on it, and otherwise the picture alone, with a link that holds only it and one of the spaces around it.
pub fn replace_picture(markdown: &str, range: Range<usize>, inserted: &str) -> Option<Change> {
    use pulldown_cmark::{Event, Parser, Tag};
    let mut cut = Parser::new_ext(markdown, options())
        .into_offset_iter()
        .find_map(|(event, link)| {
            let only = matches!(event, Event::Start(Tag::Link { .. }))
                && link.start + 1 == range.start
                && markdown[range.end..].starts_with("](");
            only.then_some(link)
        })
        .unwrap_or(range);
    let line = line_start(markdown, cut.start);
    let before = markdown.get(line..cut.start)?;
    let after = markdown.get(cut.end..line_end(markdown, cut.end))?;
    let leading = lead(before).rest.trim().is_empty();
    if leading && after.trim().is_empty() {
        return replace_lines(markdown, cut, inserted);
    }
    if inserted.is_empty() {
        if before.ends_with(' ') && (after.starts_with(' ') || after.trim().is_empty()) {
            cut.start -= 1;
        } else if leading && after.starts_with(' ') {
            cut.end += 1;
        }
    }
    Some(Change {
        caret: cut.start + inserted.len(),
        range: cut,
        text: inserted.to_owned(),
        leaf: None,
    })
}

/// Where the table holding byte `at` is written, from its first row to its last.
pub fn table_at(markdown: &str, at: usize) -> Option<Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag};
    Parser::new_ext(markdown, options())
        .into_offset_iter()
        .find_map(|(event, range)| {
            (matches!(event, Event::Start(Tag::Table(_))) && range.contains(&at)).then_some(range)
        })
}

/// Replaces the lines from byte `range.start`'s to byte `range.end`'s, rules and code blocks, with `inserted` as a
/// paragraph of its own, keeping the paragraphs around them apart.
pub fn replace_lines(markdown: &str, range: Range<usize>, inserted: &str) -> Option<Change> {
    let mut start = line_start(markdown, range.start);
    let last = range.end.saturating_sub(1).max(range.start);
    let mut end = (line_end(markdown, last) + 1).min(markdown.len());
    let outer = container(&markdown[start..range.start]);
    let blank = |at: usize| {
        let line = &markdown[line_start(markdown, at)..line_end(markdown, at)];
        line.trim_matches([' ', '\t', '>', '\r']).is_empty()
    };
    let above = start > 0 && !blank(start - 1);
    let below = end < markdown.len() && !blank(end);
    let gap = format!("{}\n", outer.trim_end());
    let mut text = String::new();
    let mut typed = None;
    if inserted.is_empty() {
        if above && below {
            text.push_str(&gap);
        } else if !above && !below {
            // The blank lines on one side go too, or two runs of them would meet.
            if start > 0 {
                while start > 0 && blank(start - 1) {
                    start = line_start(markdown, start - 1);
                }
            } else {
                while end < markdown.len() && blank(end) {
                    end = (line_end(markdown, end) + 1).min(markdown.len());
                }
            }
        }
    } else {
        if above {
            text.push_str(&gap);
        }
        text.push_str(outer);
        text.push_str(&escape_line(inserted));
        typed = Some(start + text.len());
        text.push('\n');
        if below {
            text.push_str(&gap);
        }
    }
    if end == markdown.len() && !markdown.ends_with('\n') && text.ends_with('\n') {
        text.pop();
    }
    Some(Change {
        caret: typed.unwrap_or(start),
        range: start..end,
        text,
        leaf: None,
    })
}

/// Moves what each selected item holds past its first line by how much wider or narrower its new marker is.
fn widen(markdown: &str, parts: &[Part], list: List) -> (String, Vec<Part>) {
    use pulldown_cmark::{Event, Parser, Tag};
    let width = if list == List::Numbered { 3 } else { 2 };
    let items: Vec<Range<usize>> = Parser::new_ext(markdown, options())
        .into_offset_iter()
        .filter_map(|(event, range)| matches!(event, Event::Start(Tag::Item)).then_some(range))
        .collect();
    let mut edits = Vec::new();
    for part in parts {
        let line = line_start(markdown, part.bounds.start);
        let lead = lead(&markdown[line..part.bounds.start]);
        let at = line + lead.outer.len();
        if let Some(item) = items
            .iter()
            .find(|item| item.start == at && !lead.marker.is_empty())
        {
            edits.extend(moved(markdown, item, content_width(lead.marker), width));
        }
    }
    let parts = parts
        .iter()
        .map(|part| Part {
            bounds: moved_by(&edits, part.bounds.start)..moved_by(&edits, part.bounds.end),
            ..part.clone()
        })
        .collect();
    (edited(markdown, edits), parts)
}

/// Where `at` ends up once `edits` are made.
fn moved_by(edits: &[(Range<usize>, String)], at: usize) -> usize {
    edits
        .iter()
        .filter(|(range, _)| range.start < at)
        .fold(at, |at, (range, text)| at + text.len() - range.len())
}

/// `markdown` with `edits`, which don't overlap, made.
fn edited(markdown: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    let mut out = markdown.to_owned();
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    for (range, text) in edits {
        out.replace_range(range, &text);
    }
    out
}

/// How far an item's text starts from its marker, given the line from the marker on.
fn content_width(line: &str) -> usize {
    let marker = line.find([' ', '\t']).unwrap_or(line.len());
    let spaces = line[marker..].len() - line[marker..].trim_start_matches([' ', '\t']).len();
    // Past four spaces, the text is indented code a space after the marker.
    marker + if spaces > 4 { 1 } else { spaces.max(1) }
}

/// The edits that move an item's lines after its first from text `from` past the marker to `to` past it.
fn moved(
    markdown: &str,
    item: &Range<usize>,
    from: usize,
    to: usize,
) -> Vec<(Range<usize>, String)> {
    let mut edits = Vec::new();
    if from == to {
        return edits;
    }
    let column = item.start - line_start(markdown, item.start);
    let mut line = line_end(markdown, item.start) + 1;
    while line < item.end.min(markdown.len()) {
        let text = &markdown[line..line_end(markdown, line)];
        let prefix = text.get(..column).unwrap_or("x");
        let indent = text.get(column..column + from).unwrap_or("x");
        // Lazy lines, under less than the item's indent, stay where they are.
        if prefix.chars().all(|character| " \t>".contains(character))
            && indent.bytes().all(|byte| byte == b' ')
        {
            let at = line + column;
            if to > from {
                edits.push((at..at, " ".repeat(to - from)));
            } else {
                edits.push((at..at + from - to, String::new()));
            }
        }
        line += text.len() + 1;
    }
    edits
}

/// Numbers the ordered lists a change touches: one begun before it counts on from its first number, and one starting in or just after it counts from 1.
fn renumber(markdown: &str, changed: Range<usize>) -> Vec<(Range<usize>, String)> {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    // Each open list's first number, its place and its items.
    let mut open: Vec<(Option<u64>, usize, Vec<Range<usize>>)> = Vec::new();
    let mut edits = Vec::new();
    for (event, range) in Parser::new_ext(markdown, options()).into_offset_iter() {
        match event {
            Event::Start(Tag::List(first)) => open.push((first, range.start, Vec::new())),
            Event::Start(Tag::Item) => {
                if let Some((_, _, items)) = open.last_mut() {
                    items.push(range);
                }
            }
            Event::End(TagEnd::List(_)) => {
                let Some((Some(first), at, items)) = open.pop() else {
                    continue;
                };
                let between = markdown.get(changed.end..at).unwrap_or("x");
                let follows = between
                    .chars()
                    .all(|character| character.is_whitespace() || character == '>');
                let touched = items.iter().any(|item| changed.contains(&item.start));
                if !touched && !follows {
                    continue;
                }
                let first = if at < changed.start { first } else { 1 };
                for (number, item) in (first..).zip(&items) {
                    edits.extend(numbered(markdown, item, number));
                }
            }
            _ => {}
        }
    }
    edits
}

/// The number of the ordered item on the line starting at `line`, when it isn't 1.
fn numbered_item(markdown: &str, line: usize) -> Option<Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag};
    let text = markdown.get(line..line_end(markdown, line.min(markdown.len())))?;
    let at = line + text.len() - text.trim_start_matches([' ', '\t', '>']).len();
    let digits = markdown[at..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    if digits == 0 || &markdown[at..at + digits] == "1" {
        return None;
    }
    Parser::new_ext(markdown, options())
        .into_offset_iter()
        .any(|(event, range)| matches!(event, Event::Start(Tag::Item)) && range.start == at)
        .then_some(at..at + digits)
}

/// The edits that number an item `number`, moving its later lines along when the number's width changes.
fn numbered(markdown: &str, item: &Range<usize>, number: u64) -> Vec<(Range<usize>, String)> {
    let digits = markdown[item.start..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    let number = number.to_string();
    if digits == 0 || markdown[item.start..item.start + digits] == number {
        return Vec::new();
    }
    let from = content_width(&markdown[item.start..line_end(markdown, item.start)]);
    let to = from + number.len() - digits;
    let mut edits = moved(markdown, item, from, to);
    edits.push((item.start..item.start + digits, number));
    edits
}

/// The options iced's Markdown parses with.
pub fn options() -> pulldown_cmark::Options {
    use pulldown_cmark::Options;
    Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
        | Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
}

pub fn line_start(markdown: &str, at: usize) -> usize {
    markdown[..at].rfind('\n').map_or(0, |index| index + 1)
}

pub fn line_end(markdown: &str, at: usize) -> usize {
    markdown[at..]
        .find('\n')
        .map_or(markdown.len(), |index| at + index)
}

/// The quote marks and indentation that start a line.
fn container(line: &str) -> &str {
    let rest = line.trim_start_matches([' ', '\t', '>']);
    &line[..line.len() - rest.len()]
}

/// The quote marks that start a line, with the space after the last.
fn quotes(line: &str) -> &str {
    let lead = container(line);
    match lead.rfind('>') {
        Some(at) if lead[at + 1..].starts_with([' ', '\t']) => &lead[..at + 2],
        Some(at) => &lead[..at + 1],
        None => "",
    }
}

fn blank(line: &str) -> bool {
    line.trim_matches([' ', '\t', '>', '\r']).is_empty()
}

/// Whether what is between two parts holds a blank line, which keeps them apart.
fn gapped(between: &str) -> bool {
    between.len() > 1 && between[1..between.len() - 1].split('\n').any(blank)
}

/// What starts a paragraph's first line, as written.
struct Lead<'a> {
    /// Quote marks and indentation.
    outer: &'a str,
    /// A list marker with the spaces after it and any task box.
    marker: &'a str,
    /// Heading marks with the spaces after them.
    heading: &'a str,
    /// Anything else before the text, such as a backslash.
    rest: &'a str,
}

fn lead(prefix: &str) -> Lead<'_> {
    let outer = container(prefix);
    let rest = &prefix[outer.len()..];
    let digits = rest.len()
        - rest
            .trim_start_matches(|character: char| character.is_ascii_digit())
            .len();
    let width = match rest.chars().next() {
        Some('-' | '*' | '+') => 1,
        _ if digits > 0 && rest[digits..].starts_with(['.', ')']) => digits + 1,
        _ => 0,
    };
    let mut marker = 0;
    if width > 0 && (rest.len() == width || rest[width..].starts_with([' ', '\t'])) {
        marker = rest.len() - rest[width..].trim_start_matches([' ', '\t']).len();
        if let Some(task) = ["[ ] ", "[x] ", "[X] "]
            .iter()
            .find(|task| rest[marker..].starts_with(**task))
        {
            marker += task.len();
        }
    }
    let after = &rest[marker..];
    let hashes = after.len() - after.trim_start_matches('#').len();
    let heading = if hashes > 0 {
        after.len() - after[hashes..].trim_start_matches([' ', '\t']).len()
    } else {
        0
    };
    Lead {
        outer,
        marker: &rest[..marker],
        heading: &after[..heading],
        rest: &after[heading..],
    }
}

/// A heading underlined with `=` or `-` on the line after it.
fn setext(markdown: &str, part: &Part) -> bool {
    let line = line_start(markdown, part.bounds.start);
    part.kind.heading.is_some() && lead(&markdown[line..part.bounds.start]).heading.is_empty()
}

/// Where the part's last line ends, its underline taken in.
fn part_end(markdown: &str, part: &Part) -> usize {
    let end = line_end(markdown, part.bounds.end);
    if setext(markdown, part) && end < markdown.len() {
        line_end(markdown, end + 1)
    } else {
        end
    }
}

/// A part's lines after its first line's lead, as written, and its underline if it has one.
fn body<'a>(markdown: &'a str, part: &Part) -> (Vec<&'a str>, bool) {
    let text = &markdown[part.bounds.start..line_end(markdown, part.bounds.end)];
    (text.split('\n').collect(), setext(markdown, part))
}

/// What goes between two parts, or before the first: the Markdown from the last part's end to this one's line.
fn between<'a>(markdown: &'a str, parts: &[Part], index: usize) -> &'a str {
    let line = line_start(markdown, parts[index].bounds.start);
    let from = index
        .checked_sub(1)
        .map_or(line, |before| part_end(markdown, &parts[before]));
    &markdown[from..line]
}

/// The line before byte `at`'s line, and the one after `end`'s, are text a paragraph would run on into.
fn neighbors(markdown: &str, start: usize, end: usize) -> (bool, bool) {
    let before = start > 0 && {
        let line = line_start(markdown, start - 1);
        !blank(&markdown[line..start - 1])
    };
    let after = end < markdown.len() && {
        let line = &markdown[end + 1..line_end(markdown, end + 1)];
        !blank(line)
    };
    (before, after)
}

/// A line without the spaces or backslash that end it with a line break.
fn unbroken(line: &str) -> &str {
    let line = line.trim_end();
    let slashes = line.len() - line.trim_end_matches('\\').len();
    if slashes % 2 == 1 {
        line[..line.len() - 1].trim_end()
    } else {
        line
    }
}

/// Where a backslash keeps a line of Markdown from starting a list, quote, rule or code block.
fn opens_block(line: &str) -> Option<usize> {
    let spaced = |rest: &str| rest.is_empty() || rest.starts_with([' ', '\t']);
    let digits = line.len()
        - line
            .trim_start_matches(|character: char| character.is_ascii_digit())
            .len();
    let marks: String = line
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let rule = marks.len() >= 3
        && ["-", "*", "_"].iter().any(|mark| {
            marks
                .chars()
                .all(|character| character.to_string() == *mark)
        });
    if line.starts_with('>')
        || line.starts_with("```")
        || line.starts_with("~~~")
        || rule
        || (line.starts_with(['-', '+', '*']) && spaced(&line[1..]))
    {
        Some(0)
    } else if (1..10).contains(&digits)
        && line[digits..].starts_with(['.', ')'])
        && spaced(&line[digits + 1..])
    {
        Some(digits)
    } else {
        None
    }
}

fn quote(region: &str, on: bool) -> String {
    let lines = region.split('\n').map(|line| {
        let indent = line.len() - line.trim_start_matches(' ').len();
        let quoted = indent <= 3 && line[indent..].starts_with('>');
        match (on, quoted) {
            (true, true) => line.to_owned(),
            (true, false) if blank(line) => ">".to_owned(),
            (true, false) => format!("> {line}"),
            (false, true) => {
                let rest = &line[indent + 1..];
                rest.strip_prefix([' ', '\t']).unwrap_or(rest).to_owned()
            }
            (false, false) => line.to_owned(),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn heading(markdown: &str, parts: &[Part], level: Option<u8>) -> String {
    let start = line_start(markdown, parts[0].bounds.start);
    let end = part_end(markdown, &parts[parts.len() - 1]);
    let (before, after) = neighbors(markdown, start, end);
    let mut out = String::new();
    let mut parted_before = false;
    let mut gap = "";
    for (index, part) in parts.iter().enumerate() {
        let line = line_start(markdown, part.bounds.start);
        let lead = lead(&markdown[line..part.bounds.start]);
        let (lines, _) = body(markdown, part);
        let was = part.kind.heading.is_some();
        gap = quotes(lead.outer).trim_end();
        // Body text that was a heading needs a blank line from the text beside it.
        let parted = level.is_none() && was && lead.marker.is_empty();
        let between = between(markdown, parts, index);
        if index == 0 {
            if parted && before {
                out.push_str(gap);
                out.push('\n');
            }
        } else if (parted || parted_before) && !gapped(between) {
            out.push('\n');
            out.push_str(gap);
            out.push('\n');
        } else {
            out.push_str(between);
        }
        parted_before = parted;
        let first = if lead.heading.is_empty() {
            lines[0]
        } else {
            // An ATX heading's closing hashes go with its marks.
            let trimmed = lines[0].trim_end();
            let open = trimmed.trim_end_matches('#');
            if open.len() < trimmed.len() && (open.is_empty() || open.ends_with([' ', '\t'])) {
                open.trim_end()
            } else {
                trimmed
            }
        };
        match level {
            Some(level) => {
                // A heading is one line, so the paragraph's lines and breaks join with spaces.
                let mut joined = vec![first];
                joined.extend(
                    lines[1..]
                        .iter()
                        .map(|line| line[container(line).len()..].trim_start()),
                );
                let last = joined.len() - 1;
                let text: Vec<&str> = joined
                    .iter()
                    .enumerate()
                    .map(|(at, line)| {
                        if at == last {
                            line.trim_end()
                        } else {
                            unbroken(line)
                        }
                    })
                    .collect();
                let text = text.join(" ");
                out.push_str(lead.outer);
                out.push_str(lead.marker);
                out.push_str(&"#".repeat(usize::from(level)));
                out.push(' ');
                out.push_str(lead.rest);
                out.push_str(&text);
            }
            None if !was => out.push_str(&markdown[line..line_end(markdown, part.bounds.end)]),
            None => {
                out.push_str(lead.outer);
                out.push_str(lead.marker);
                out.push_str(lead.rest);
                if lead.rest.is_empty()
                    && let Some(at) = opens_block(first)
                {
                    out.push_str(&first[..at]);
                    out.push('\\');
                    out.push_str(&first[at..]);
                } else {
                    out.push_str(first);
                }
                for line in &lines[1..] {
                    out.push('\n');
                    out.push_str(line);
                }
            }
        }
    }
    if parted_before && after {
        out.push('\n');
        out.push_str(gap);
    }
    out
}

fn list_on(markdown: &str, parts: &[Part], list: List) -> String {
    let mut out = String::new();
    for (index, part) in parts.iter().enumerate() {
        let line = line_start(markdown, part.bounds.start);
        let lead = lead(&markdown[line..part.bounds.start]);
        let (lines, underlined) = body(markdown, part);
        let between = between(markdown, parts, index);
        let marked = !lead.marker.is_empty();
        // A paragraph further on in a list item stays as it is.
        if part.kind.list.is_some() && !marked {
            out.push_str(between);
            out.push_str(&markdown[line..part_end(markdown, part)]);
            continue;
        }
        let bullet = lead
            .marker
            .chars()
            .next()
            .filter(|character| "-*+".contains(*character))
            .unwrap_or('-');
        let marker = match list {
            List::Bullet => format!("{bullet} "),
            List::Numbered => "1. ".to_owned(),
            List::Task => format!("{bullet} [ ] "),
        };
        // Paragraphs made items one after another make one list.
        if !marked && index > 0 && between.split('\n').all(blank) {
            out.push('\n');
        } else {
            out.push_str(between);
        }
        out.push_str(lead.outer);
        out.push_str(&marker);
        if underlined {
            let level = part.kind.heading.unwrap_or(1);
            out.push_str(&"#".repeat(usize::from(level)));
            out.push(' ');
            out.push_str(lead.rest);
            let joined: Vec<&str> = lines
                .iter()
                .map(|line| line[container(line).len()..].trim())
                .collect();
            out.push_str(&joined.join(" "));
            continue;
        }
        out.push_str(lead.heading);
        out.push_str(lead.rest);
        out.push_str(lines[0]);
        for continued in &lines[1..] {
            out.push('\n');
            let lead = container(continued);
            out.push_str(lead);
            if !marked {
                out.push_str(&" ".repeat(marker.len()));
            }
            out.push_str(&continued[lead.len()..]);
        }
    }
    out
}

fn list_off(markdown: &str, parts: &[Part]) -> String {
    let start = line_start(markdown, parts[0].bounds.start);
    let end = part_end(markdown, &parts[parts.len() - 1]);
    let (before, after) = neighbors(markdown, start, end);
    let mut out = String::new();
    let mut gap = "";
    for (index, part) in parts.iter().enumerate() {
        let line = line_start(markdown, part.bounds.start);
        let lead = lead(&markdown[line..part.bounds.start]);
        let (lines, underlined) = body(markdown, part);
        gap = quotes(lead.outer).trim_end();
        let between = between(markdown, parts, index);
        // Items made paragraphs need blank lines around them, or they would run together.
        if index == 0 {
            if before {
                out.push_str(gap);
                out.push('\n');
            }
        } else if gapped(between) {
            out.push_str(between);
        } else {
            out.push('\n');
            out.push_str(gap);
            out.push('\n');
        }
        out.push_str(lead.outer);
        out.push_str(lead.heading);
        out.push_str(lead.rest);
        out.push_str(lines[0]);
        for continued in &lines[1..] {
            out.push('\n');
            out.push_str(continued);
        }
        if underlined {
            let end = line_end(markdown, part.bounds.end);
            out.push_str(&markdown[end..part_end(markdown, part)]);
        }
    }
    if after {
        out.push('\n');
        out.push_str(gap);
    }
    out
}

/// The fence for code holding `lines`: longer than any run of backticks in them.
fn fence(lines: &[&str]) -> String {
    let longest = lines
        .iter()
        .map(|line| {
            line.split(|character| character != '`')
                .map(str::len)
                .max()
                .unwrap_or(0)
        })
        .max()
        .unwrap_or(0);
    "`".repeat((longest + 1).max(3))
}

fn shown(part: &Part) -> &str {
    if part.text == EMPTY { "" } else { &part.text }
}

fn code_on(markdown: &str, parts: &[Part]) -> Option<Change> {
    let first = &parts[0];
    let start = line_start(markdown, first.bounds.start);
    let end = part_end(markdown, &parts[parts.len() - 1]);
    let quoted = quotes(&markdown[start..first.bounds.start]);
    let lines: Vec<&str> = parts
        .iter()
        .flat_map(|part| shown(part).split('\n'))
        .collect();
    let fence = fence(&lines);
    let mut text = format!("{quoted}{fence}");
    let caret = start + text.len() + 1 + quoted.len();
    for line in &lines {
        text.push('\n');
        text.push_str(quoted);
        text.push_str(line);
    }
    text.push('\n');
    text.push_str(quoted);
    text.push_str(&fence);
    Some(Change {
        range: start..end,
        text,
        caret,
        leaf: None,
    })
}

/// The code block around Markdown byte `at`, and whether it has fences.
fn code_block(markdown: &str, at: usize) -> Option<(Range<usize>, bool)> {
    use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag};
    Parser::new_ext(markdown, options())
        .into_offset_iter()
        .find_map(|(event, range)| match event {
            Event::Start(Tag::CodeBlock(kind)) if range.start <= at && at < range.end => {
                Some((range, matches!(kind, CodeBlockKind::Fenced(_))))
            }
            _ => None,
        })
}

fn code_off(markdown: &str, parts: &[Part]) -> Option<Change> {
    // A line with text says where the block is, as an empty line's place isn't kept.
    let (known, part) = parts
        .iter()
        .enumerate()
        .find(|(_, part)| part.bounds.start < part.bounds.end)?;
    let (range, fenced) = code_block(markdown, part.bounds.start)?;
    let start = line_start(markdown, range.start);
    let last = markdown[..range.end].trim_end_matches(['\n', '\r']).len();
    let end = line_end(markdown, last.max(start));
    let block: Vec<&str> = markdown[start..end].split('\n').collect();
    // What starts the block's first line, a list marker perhaps, and what starts the lines after it.
    let first_lead = if fenced {
        &block[0][..block[0].find(['`', '~'])?]
    } else {
        quotes(block[0])
    };
    let lead: String = first_lead
        .chars()
        .map(|character| {
            if character == '>' || character.is_whitespace() {
                character
            } else {
                ' '
            }
        })
        .collect();
    let gap = quotes(&lead).trim_end();
    let (fences, inside) = if fenced {
        let opening = &block[0][first_lead.len()..];
        let mark = opening.chars().next()?;
        let length = opening.len() - opening.trim_start_matches(mark).len();
        let closed = block.len() > 1 && {
            let line = block[block.len() - 1];
            let line = line[container(line).len()..].trim_end();
            line.len() >= length && line.chars().all(|character| character == mark)
        };
        let close = if closed {
            block[block.len() - 1].to_owned()
        } else {
            format!("{lead}{}", &opening[..length])
        };
        let inside = 1..block.len() - usize::from(closed);
        (Some((format!("{lead}{opening}"), close)), inside)
    } else {
        (None, 0..block.len())
    };
    let at = markdown[start..line_start(markdown, part.bounds.start)]
        .matches('\n')
        .count();
    let first = at.checked_sub(known)?;
    if first < inside.start {
        return None;
    }
    let selected = first..(first + parts.len()).min(inside.end);
    // Lines left either side of the selection stay code, in blocks of their own.
    let keep = |out: &mut Vec<String>, lines: &[&str]| {
        if let Some((open, close)) = &fences {
            out.push(open.clone());
            out.extend(lines.iter().map(|line| (*line).to_owned()));
            out.push(close.clone());
        } else {
            out.extend(lines.iter().map(|line| (*line).to_owned()));
        }
    };
    let (before, after) = neighbors(markdown, start, end);
    let mut out: Vec<String> = Vec::new();
    if before {
        out.push(gap.to_owned());
    }
    let opened = out.len();
    if selected.start > inside.start {
        keep(&mut out, &block[inside.start..selected.start]);
    }
    let mut caret = None;
    for part in parts.iter().take(inside.end.saturating_sub(first)) {
        let text = shown(part).trim();
        if text.is_empty() {
            continue;
        }
        if out.len() > opened {
            out.push(gap.to_owned());
        }
        caret.get_or_insert(out.len());
        out.push(format!("{lead}{}", escape_line(text)));
    }
    if selected.end < inside.end {
        if out.len() > opened {
            out.push(gap.to_owned());
        }
        keep(&mut out, &block[selected.end..inside.end]);
    }
    // The first line keeps what started the block's, so an item stays an item.
    if let Some(line) = out.get_mut(opened) {
        line.replace_range(..lead.len(), first_lead);
    }
    if after {
        out.push(gap.to_owned());
    }
    let caret = caret.map_or(start, |line| {
        let lead = if line == opened { first_lead } else { &lead };
        start + out[..line].iter().map(|line| line.len() + 1).sum::<usize>() + lead.len()
    });
    Some(Change {
        range: start..end,
        text: out.join("\n"),
        caret,
        leaf: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::markdown::inline::{Leaf, leaves};

    #[test]
    fn pictures_go_alone_from_text() {
        let gone = |markdown: &str| {
            let range = pictures(markdown)[0].clone();
            let change = replace_picture(markdown, range, "").unwrap();
            let mut changed = markdown.to_owned();
            changed.replace_range(change.range, &change.text);
            changed
        };
        assert_eq!(gone("See ![x](a.png) here.\n"), "See here.\n");
        assert_eq!(gone("See ![x](a.png)\n"), "See\n");
        assert_eq!(gone("- ![x](a.png) here\n"), "- here\n");
        assert_eq!(gone("A\n\n![x](a.png)\n\nB\n"), "A\n\nB\n");
        assert_eq!(
            gone("Go [![x](a.svg)](https://a.example) now\n"),
            "Go now\n"
        );
        assert_eq!(
            gone("| ![x](a.png) | b |\n|---|---|\n"),
            "| | b |\n|---|---|\n"
        );
    }

    #[test]
    fn pictures_are_read_and_written() {
        let markdown = "Intro\n\n![A [small] cat](images/cat.png \"Title\")\n\n![](<my pic.png>)\n";
        let found = pictures(markdown);
        assert_eq!(found.len(), 2);
        let first = Picture::read(markdown, &found[0]).unwrap();
        assert_eq!(
            first,
            Picture {
                description: "A [small] cat".into(),
                address: "images/cat.png".into(),
                title: "Title".into(),
            }
        );
        assert_eq!(
            first.write(),
            "![A \\[small\\] cat](images/cat.png \"Title\")"
        );
        let second = Picture::read(markdown, &found[1]).unwrap();
        assert_eq!(second.address, "my pic.png");
        assert_eq!(second.write(), "![](<my pic.png>)");
        assert_eq!(
            Picture {
                description: "Say \"hi\"".into(),
                address: String::new(),
                title: "a \"b\"".into(),
            }
            .write(),
            "![Say \"hi\"](<> \"a \\\"b\\\"\")"
        );
    }

    fn parts(markdown: &str, from: usize, to: usize) -> Vec<Part> {
        let items: Vec<markdown::Item> = markdown::parse(markdown).collect();
        let kinds = kinds(&items);
        let found = leaves(&items);
        assert!(
            to < found.len(),
            "{markdown:?} has {} paragraphs",
            found.len()
        );
        found[from..=to]
            .iter()
            .zip(&kinds[from..=to])
            .map(|((text, place), kind)| {
                let leaf = match text {
                    Some(text) => Leaf::new(markdown, &text.sources(), *place),
                    None => Leaf::whole(0..0, false),
                };
                Part {
                    bounds: leaf.bounds(markdown),
                    kind: *kind,
                    text: leaf.text,
                }
            })
            .collect()
    }

    /// The Markdown after making paragraphs `from` to `to` into `format`, or taking it off.
    fn made(markdown: &str, from: usize, to: usize, format: Format, on: bool) -> String {
        let mut text = markdown.to_owned();
        if let Some(change) = change(markdown, &parts(markdown, from, to), format, on) {
            text.replace_range(change.range, &change.text);
        }
        text
    }

    fn kinds_of(markdown: &str) -> Vec<Kind> {
        let items: Vec<markdown::Item> = markdown::parse(markdown).collect();
        kinds(&items)
    }

    #[test]
    fn headings_take_and_give_up_their_marks() {
        let heading = |level| Format::Heading(Some(level));
        assert_eq!(
            made("Some text\n\nMore\n", 0, 0, heading(2), true),
            "## Some text\n\nMore\n"
        );
        assert_eq!(
            made("One\ntwo  \nthree\\\nfour\n", 0, 0, heading(1), true),
            "# One two three four\n"
        );
        assert_eq!(made("> Quoted\n", 0, 0, heading(2), true), "> ## Quoted\n");
        assert_eq!(made("- Item\n", 0, 0, heading(1), true), "- # Item\n");
        assert_eq!(made("# Title #\n", 0, 0, heading(3), true), "### Title\n");
        assert_eq!(
            made("Title\n=====\n\nText\n", 0, 0, heading(3), true),
            "### Title\n\nText\n"
        );
        let body = Format::Heading(None);
        assert_eq!(
            made("# Title #\nText below\n", 0, 0, body, true),
            "Title\n\nText below\n"
        );
        assert_eq!(
            made("Before\n# Title\nAfter\n", 1, 1, body, true),
            "Before\n\nTitle\n\nAfter\n"
        );
        assert_eq!(
            made("Title\n---\nText\n", 0, 0, body, true),
            "Title\n\nText\n"
        );
        assert_eq!(made("# A\n# B\n", 0, 1, body, true), "A\n\nB\n");
        assert_eq!(made("- # Item\n", 0, 0, body, true), "- Item\n");
        assert_eq!(
            made("> # Quoted\n> text\n", 0, 0, body, true),
            "> Quoted\n>\n> text\n"
        );
        // Body text that would read as a list or a rule keeps showing as typed.
        assert_eq!(made("# 1. Intro\n", 0, 0, body, true), "1\\. Intro\n");
        assert_eq!(made("# - point\n", 0, 0, body, true), "\\- point\n");
        assert_eq!(made("## ***\n", 0, 0, body, true), "\\***\n");
        assert_eq!(
            kinds_of(&made("# 1. Intro\n", 0, 0, body, true)),
            [Kind::default()]
        );
        // Body text made body text again is left alone.
        assert!(change("Text\n", &parts("Text\n", 0, 0), body, true).is_none());
    }

    #[test]
    fn lists_are_made_changed_and_taken_off() {
        let three = "One\n\nTwo\n\nThree\n";
        let list = |list| Format::List(list);
        assert_eq!(
            made(three, 0, 2, list(List::Bullet), true),
            "- One\n- Two\n- Three\n"
        );
        assert_eq!(
            made(three, 0, 2, list(List::Numbered), true),
            "1. One\n2. Two\n3. Three\n"
        );
        assert_eq!(
            made(three, 0, 2, list(List::Task), true),
            "- [ ] One\n- [ ] Two\n- [ ] Three\n"
        );
        assert_eq!(
            made("One\ntwo\n", 0, 0, list(List::Bullet), true),
            "- One\n  two\n"
        );
        assert_eq!(
            made("# Head\n", 0, 0, list(List::Bullet), true),
            "- # Head\n"
        );
        assert_eq!(
            made("Head\n===\n", 0, 0, list(List::Bullet), true),
            "- # Head\n"
        );
        assert_eq!(
            made("- a\n- b\n", 0, 1, list(List::Numbered), true),
            "1. a\n2. b\n"
        );
        assert_eq!(made("* a\n", 0, 0, list(List::Task), true), "* [ ] a\n");
        assert_eq!(made("- [x] a\n", 0, 0, list(List::Bullet), true), "- a\n");
        assert_eq!(
            made("> a\n>\n> b\n", 0, 1, list(List::Bullet), true),
            "> - a\n> - b\n"
        );
        for (list, kind) in [
            (List::Bullet, List::Bullet),
            (List::Numbered, List::Numbered),
            (List::Task, List::Task),
        ] {
            let kinds = kinds_of(&made(three, 0, 2, Format::List(list), true));
            assert!(all(&kinds, Format::List(kind)), "{list:?}");
        }
        let off = list(List::Bullet);
        assert_eq!(made("- a\n- b\n", 0, 1, off, false), "a\n\nb\n");
        assert_eq!(
            made("- a\n- b\n- c\n", 1, 1, off, false),
            "- a\n\nb\n\n- c\n"
        );
        assert_eq!(made("1. a\n2. b\n", 0, 0, off, false), "a\n\n1. b\n");
        assert_eq!(made("- [ ] a\n", 0, 0, off, false), "a\n");
        assert_eq!(made("> - a\n> - b\n", 0, 1, off, false), "> a\n>\n> b\n");
        assert_eq!(made("- a\n  - b\n", 1, 1, off, false), "- a\n\n  b\n");
        assert_eq!(made("- # a\n", 0, 0, off, false), "# a\n");
        assert_eq!(made("- a\n  more\n", 0, 0, off, false), "a\n  more\n");
    }

    #[test]
    fn numbered_lists_count_on() {
        let numbers = Format::List(List::Numbered);
        let bullets = Format::List(List::Bullet);
        let mut text = "- a\n- b\n- c\n".to_owned();
        for item in 0..3 {
            text = made(&text, item, item, numbers, true);
        }
        assert_eq!(text, "1. a\n2. b\n3. c\n");
        assert_eq!(
            made("- a\n1. b\n2. c\n", 0, 0, numbers, true),
            "1. a\n2. b\n3. c\n"
        );
        assert_eq!(
            made("> 1. a\n> - b\n", 1, 1, numbers, true),
            "> 1. a\n> 2. b\n"
        );
        let split = made("1. a\n2. b\n3. c\n", 1, 1, bullets, true);
        assert_eq!(split, "1. a\n- b\n1. c\n");
        assert_eq!(kinds_of(&split).len(), 3);
        assert_eq!(
            made("1. a\n2. b\n3. c\n", 0, 0, bullets, true),
            "- a\n1. b\n2. c\n"
        );
        assert_eq!(
            made("Text\n2024. was a year\n", 0, 0, bullets, true),
            "- Text\n  2024. was a year\n"
        );
        let nine: String = (1..=9)
            .map(|number| format!("{number}. {number}\n"))
            .collect();
        let ten = made(&format!("{nine}- j\n  more\n"), 9, 9, numbers, true);
        assert_eq!(ten, format!("{nine}10. j\n    more\n"));
        let off = made(&ten, 0, 0, numbers, false);
        assert!(off.starts_with("1\n\n1. 2\n"), "{off:?}");
        assert!(off.ends_with("\n9. j\n   more\n"), "{off:?}");
        let nested = "- a\n  - b\n\n  more\n- c\n";
        let numbered = made(nested, 0, 3, numbers, true);
        assert_eq!(numbered, "1. a\n   1. b\n\n   more\n2. c\n");
        assert_eq!(depths(&numbered), [1, 2, 1]);
        assert_eq!(
            made(nested, 0, 0, numbers, true),
            "1. a\n   - b\n\n   more\n- c\n"
        );
        assert_eq!(
            made(&numbered, 0, 3, bullets, true),
            "- a\n  - b\n\n  more\n- c\n"
        );
    }

    /// How deep each item of `markdown` is in lists.
    fn depths(markdown: &str) -> Vec<usize> {
        use pulldown_cmark::{Event, Parser, Tag, TagEnd};
        let mut depth = 0;
        let mut found = Vec::new();
        for event in Parser::new_ext(markdown, options()) {
            match event {
                Event::Start(Tag::List(_)) => depth += 1,
                Event::End(TagEnd::List(_)) => depth -= 1,
                Event::Start(Tag::Item) => found.push(depth),
                _ => {}
            }
        }
        found
    }

    #[test]
    fn quotes_wrap_paragraphs_and_let_go_of_them() {
        assert_eq!(made("a\n\nb\n", 0, 1, Format::Quote, true), "> a\n>\n> b\n");
        assert_eq!(
            made("- a\n- b\n", 0, 1, Format::Quote, true),
            "> - a\n> - b\n"
        );
        assert_eq!(
            made("> a\n>\n> b\n", 0, 1, Format::Quote, false),
            "a\n\nb\n"
        );
        let middle = made("> a\n>\n> b\n>\n> c\n", 1, 1, Format::Quote, false);
        assert_eq!(middle, "> a\n>\nb\n>\n> c\n");
        let quoted: Vec<bool> = kinds_of(&middle).iter().map(|kind| kind.quote).collect();
        assert_eq!(quoted, [true, false, true]);
        // Paragraphs partly quoted are quoted whole.
        assert_eq!(
            made("> a\n\nb\n", 0, 1, Format::Quote, true),
            "> a\n>\n> b\n"
        );
    }

    #[test]
    fn code_blocks_hold_paragraphs_and_give_them_back() {
        assert_eq!(
            made("a\n\nb\n", 0, 1, Format::Code, true),
            "```\na\nb\n```\n"
        );
        assert_eq!(
            made("> a\n", 0, 0, Format::Code, true),
            "> ```\n> a\n> ```\n"
        );
        assert_eq!(
            made("Some `code`\n", 0, 0, Format::Code, true),
            "```\nSome code\n```\n"
        );
        assert_eq!(fence(&["a ``` b", "``"]), "````");
        assert_eq!(
            made("```\na\nb\n```\n", 0, 1, Format::Code, false),
            "a\n\nb\n"
        );
        assert_eq!(
            made("```rust\na\n\nb\n```\n", 0, 2, Format::Code, false),
            "a\n\nb\n"
        );
        assert_eq!(
            made("```\na\nb\nc\n```\n", 1, 1, Format::Code, false),
            "```\na\n```\n\nb\n\n```\nc\n```\n"
        );
        assert_eq!(
            made("```\n# not *this*\n```\n", 0, 0, Format::Code, false),
            "\\# not \\*this\\*\n"
        );
        assert_eq!(
            made("> ```\n> a\n> ```\n", 0, 0, Format::Code, false),
            "> a\n"
        );
        assert_eq!(
            made("Text\n```\na\n```\nMore\n", 1, 1, Format::Code, false),
            "Text\n\na\n\nMore\n"
        );
        assert_eq!(
            made("- ```\n  a\n  ```\n", 0, 0, Format::Code, false),
            "- a\n"
        );
        // What was made a code block reads back as one, line for line.
        let block = made("One\n\nTwo\n", 0, 1, Format::Code, true);
        assert!(all(&kinds_of(&block), Format::Code));
        assert_eq!(made(&block, 0, 1, Format::Code, false), "One\n\nTwo\n");
    }

    #[test]
    fn formats_say_what_they_can_change() {
        let kinds = kinds_of("# A\n\n- b\n\n> c\n\n```\nd\n```\n\n| x |\n|---|\n| y |\n");
        assert_eq!(kinds[0].heading, Some(1));
        assert_eq!(kinds[1].list, Some(List::Bullet));
        assert!(kinds[2].quote && kinds[3].code && kinds[4].table && kinds[5].table);
        assert!(all(&kinds[..1], Format::Heading(Some(1))));
        assert!(all(&kinds[1..3], Format::Heading(None)));
        assert!(!all(&kinds[3..4], Format::Heading(None)));
        assert!(allowed(&kinds[..3], Format::Quote));
        // A code block selected with text stays as it is.
        assert!(allowed(&kinds[2..4], Format::Quote));
        assert!(!allowed(&kinds[3..4], Format::Quote));
        assert!(allowed(&kinds[3..4], Format::Code));
        assert!(!allowed(&kinds[2..4], Format::Code));
        assert!(!allowed(&kinds[4..], Format::List(List::Bullet)));
        assert!(!allowed(&[], Format::Quote));
    }

    fn replaced(markdown: &str, range: Range<usize>, inserted: &str) -> String {
        let change = replace_lines(markdown, range, inserted).expect("a change");
        let mut text = markdown.to_owned();
        text.replace_range(change.range, &change.text);
        text
    }

    #[test]
    fn task_boxes_are_found_in_order() {
        let markdown = "- [ ] one\n- [x] two\n  - [X] nested\n\n> - [ ] quoted\n";
        let boxes: Vec<(&str, bool)> = tasks(markdown)
            .into_iter()
            .map(|(range, done)| (&markdown[range], done))
            .collect();
        assert_eq!(
            boxes,
            vec![("[ ]", false), ("[x]", true), ("[X]", true), ("[ ]", false)]
        );
    }

    #[test]
    fn rules_and_code_blocks_go_whole() {
        let rule = |markdown: &str, inserted: &str| {
            replaced(markdown, rules(markdown)[0].clone(), inserted)
        };
        assert_eq!(rule("A\n\n---\n\nB\n", ""), "A\n\nB\n");
        // A paragraph on each side stays apart.
        assert_eq!(rule("A\n***\nB\n", ""), "A\n\nB\n");
        assert_eq!(rule("---\n\nB\n", ""), "B\n");
        assert_eq!(rule("A\n\n---\n", ""), "A\n");
        assert_eq!(rule("A\n\n---", ""), "A\n");
        assert_eq!(rule("> A\n>\n> ---\n>\n> B\n", ""), "> A\n>\n> B\n");
        // Typing takes its place as a paragraph of its own.
        assert_eq!(rule("A\n\n---\n\nB\n", "x"), "A\n\nx\n\nB\n");
        assert_eq!(rule("A\n***\nB\n", "# x"), "A\n\n\\# x\n\nB\n");
        assert_eq!(rule("> ---\n", "x"), "> x\n");
        let markdown = "A\n\n```\ncode\n```\n\nB\n";
        let block = code_block_at(markdown, markdown.find("code").expect("code")).expect("a block");
        assert_eq!(&markdown[block.clone()], "```\ncode\n```");
        assert_eq!(replaced(markdown, block, ""), "A\n\nB\n");
        assert_eq!(code_block_at(markdown, 0), None);
    }

    #[test]
    fn formats_pass_over_rules() {
        let markdown = "A\n\n---\n\n> B\n>\n> ***\n\n- c\n";
        let items: Vec<markdown::Item> = markdown::parse(markdown).collect();
        let kinds = kinds(&items);
        assert_eq!(kinds.len(), leaves(&items).len());
        assert_eq!(rules(markdown).len(), 2);
        assert!(kinds[1].whole && kinds[3].whole && kinds[3].quote);
        assert!(allowed(&kinds[..3], Format::Quote));
        assert!(!allowed(&kinds[1..2], Format::Quote));
        assert!(all(&kinds[2..4], Format::Quote));
        assert!(passes(kinds[1], Format::Quote) && !passes(kinds[0], Format::Quote));
    }

    #[test]
    fn changes_made_together_are_one() {
        let markdown = "One two\n\nThree\n";
        let first = Change {
            range: 0..3,
            text: "1".to_owned(),
            caret: 1,
            leaf: None,
        };
        let second = Change {
            range: 9..14,
            text: "3".to_owned(),
            caret: 10,
            leaf: None,
        };
        let both = combine(markdown, &[first, second], 1).expect("a change");
        let mut text = markdown.to_owned();
        text.replace_range(both.range.clone(), &both.text);
        assert_eq!(text, "1 two\n\n3\n");
        assert_eq!(both.caret, 8);
    }
}
