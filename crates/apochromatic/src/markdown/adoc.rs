//! AsciiDoc read into the blocks the window draws, by the rules Asciidoctor documents. asciidoc-parser and
//! asciidoc-html5 (both MIT or Apache-2.0) showed the corner cases.
//!
//! Nothing here fails: what is not understood shows as it is written.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::page::{
    self, Align, Bullet, CODE, Cell, Column, DEEPEST, Definition, EMPHASIS, Item, Look, MARKED,
    Page, Piece, Pieces, Row, STRONG, STRUCK, Text, Tone, UNDERLINED, script,
};

/// Files included in files, no deeper than this.
const INCLUDES: usize = 8;
/// How much text includes, attributes and repeated cells may add to a document.
const ADDED: usize = 8 * 1024 * 1024;
/// The longest value an attribute keeps, as values are made of others.
const LONGEST_VALUE: usize = 16 * 1024;
/// Marks within marks in a line of text, no deeper than this.
const INLINE_DEEPEST: usize = 8;
/// Starts a line that stands for a file not included.
const MISSING: char = '\u{1}';

pub fn parse(text: &str, path: &Path) -> Page {
    let mut attributes = HashMap::new();
    for name in ["asciidoctor", "backend-html5", "basebackend-html5"] {
        attributes.insert(name.to_owned(), String::new());
    }
    attributes.insert("backend".to_owned(), "html5".to_owned());
    if let Some(name) = path.file_stem() {
        attributes.insert("docname".to_owned(), name.to_string_lossy().into_owned());
    }
    let mut reader = Reader {
        folder: path.parent().unwrap_or(Path::new("")).to_owned(),
        attributes: attributes.clone(),
        ..Reader::default()
    };
    let mut lines = Vec::new();
    reader.prepare(
        Cow::Borrowed(text.strip_prefix('\u{feff}').unwrap_or(text)),
        &mut Vec::new(),
        &mut lines,
    );
    let lines: Vec<&str> = lines.iter().map(|line| &**line).collect();
    // The attributes are set again as the text is read, each from its place on.
    reader.attributes = attributes;
    reader.look_ahead(&lines);
    let start = reader.header(&lines);
    let mut items = std::mem::take(&mut reader.head);
    items.extend(reader.blocks(&lines[start..], 0));
    items.extend(reader.notes());
    Page::linked(items, section_id)
}

/// The name a section gets from its title.
fn section_id(title: &str) -> String {
    identifier(title, "_", "_")
}

fn identifier(title: &str, prefix: &str, separator: &str) -> String {
    let mut out = String::from(prefix);
    let mut gap = false;
    for letter in title.to_lowercase().chars() {
        if letter.is_alphanumeric() || letter == '_' {
            if gap && out.len() > prefix.len() {
                out.push_str(separator);
            }
            gap = false;
            out.push(letter);
        } else if matches!(letter, ' ' | '.' | '-') {
            gap = true;
        }
    }
    out
}

/// What the lines in brackets over a block say about it.
#[derive(Debug, Clone, Default)]
struct Attributes {
    positional: Vec<String>,
    named: HashMap<String, String>,
    options: Vec<String>,
    roles: Vec<String>,
    title: Option<String>,
}

impl Attributes {
    fn style(&self) -> &str {
        self.positional.first().map_or("", String::as_str)
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.named.get(name).map(String::as_str)
    }

    fn has(&self, option: &str) -> bool {
        self.options.iter().any(|known| known == option)
    }

    /// Reads the text between the brackets; the name it gives the block comes back.
    fn read(&mut self, text: &str) -> Option<String> {
        let mut id = None;
        for (index, (name, value)) in listed(text).into_iter().enumerate() {
            if let Some(name) = name {
                match name.as_str() {
                    "id" => id = Some(value),
                    "options" | "opts" => {
                        let options = value.split(',').map(|option| option.trim().to_owned());
                        self.options.extend(options);
                    }
                    "role" => self.roles.extend(value.split(' ').map(str::to_owned)),
                    _ => {
                        self.named.insert(name, value);
                    }
                }
                continue;
            }
            if index > 0 || !value.contains(['#', '.', '%']) || value.contains(' ') {
                if self.positional.len() <= index {
                    self.positional.resize(index + 1, String::new());
                }
                if !value.is_empty() {
                    self.positional[index] = value;
                }
                continue;
            }
            // `style#id.role%option` in short.
            let mut rest = value.as_str();
            let mut kind = ' ';
            loop {
                let end = rest.find(['#', '.', '%']).unwrap_or(rest.len());
                let part = &rest[..end];
                match kind {
                    ' ' if !part.is_empty() => {
                        self.positional
                            .resize(self.positional.len().max(1), String::new());
                        self.positional[0] = part.to_owned();
                    }
                    '#' => id = Some(part.to_owned()),
                    '.' => self.roles.push(part.to_owned()),
                    '%' => self.options.push(part.to_owned()),
                    _ => {}
                }
                let Some(mark) = rest[end..].chars().next() else {
                    break;
                };
                kind = mark;
                rest = &rest[end + 1..];
            }
        }
        id.filter(|id| !id.is_empty())
    }
}

/// A list of attributes, `a,b="c, d",e=f`, each with its name if it has one.
fn listed(text: &str) -> Vec<(Option<String>, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while out.len() < 100 {
        rest = rest.trim_start();
        let name = rest
            .find(|letter: char| !(letter.is_alphanumeric() || matches!(letter, '-' | '_')))
            .filter(|end| *end > 0 && rest[*end..].trim_start().starts_with('='));
        let mut value = rest;
        let name = name.map(|end| {
            value = rest[end..].trim_start()[1..].trim_start();
            rest[..end].to_owned()
        });
        let quote = value
            .chars()
            .next()
            .filter(|mark| matches!(mark, '"' | '\''));
        let quoted = quote.and_then(|quote| {
            let inner = &value[1..];
            let mut from = 0;
            loop {
                let end = from + inner[from..].find(quote)?;
                if !inner[..end].ends_with('\\') {
                    let text = inner[..end].replace(&format!("\\{quote}"), &quote.to_string());
                    return Some((text, &inner[end + 1..]));
                }
                from = end + 1;
            }
        });
        let (value, after) = match quoted {
            Some(quoted) => quoted,
            None => {
                let end = value.find(',').unwrap_or(value.len());
                (value[..end].trim_end().to_owned(), &value[end..])
            }
        };
        out.push((name, value));
        match after.find(',') {
            Some(at) => rest = &after[at + 1..],
            None => break,
        }
    }
    out
}

/// The mark of a list item.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Mark {
    /// Its character and how many of them.
    Bullet(char, usize),
    Dots(usize),
    Arabic,
    Alpha(bool),
    Roman(bool),
    Callout,
    Term(&'static str),
}

struct Marked<'a> {
    mark: Mark,
    /// The number written.
    number: Option<u32>,
    /// The term, of a description.
    term: &'a str,
    text: &'a str,
}

fn marked(line: &str) -> Option<Marked<'_>> {
    let text = line.trim_start();
    let first = text.chars().next()?;
    let spaced = |rest: &'_ str| rest.starts_with([' ', '\t']) && !rest.trim().is_empty();
    let item = |mark, number, rest: &'static str| Marked {
        mark,
        number,
        term: "",
        text: rest,
    };
    // `item` only gives the shape; the text is put in here.
    let found = |mark, number, at: usize| Marked {
        text: text[at..].trim_start(),
        ..item(mark, number, "")
    };
    match first {
        '*' | '-' | '\u{2022}' => {
            let count = text.chars().take_while(|letter| *letter == first).count();
            let end = count * first.len_utf8();
            if spaced(&text[end..]) && (first == '*' || count == 1) {
                return Some(found(Mark::Bullet(first, count), None, end));
            }
        }
        '.' => {
            let count = text.bytes().take_while(|byte| *byte == b'.').count();
            if count <= 5 && spaced(&text[count..]) {
                return Some(found(Mark::Dots(count), None, count));
            }
        }
        '<' => {
            if let Some(end) = text.find('>')
                && spaced(&text[end + 1..])
                && (&text[1..end] == "." || text[1..end].parse::<u32>().is_ok())
            {
                let number = text[1..end].parse().ok();
                return Some(found(Mark::Callout, number, end + 1));
            }
        }
        _ if first.is_ascii_alphanumeric() => {
            let end = text.bytes().take_while(u8::is_ascii_alphanumeric).count();
            let label = &text[..end];
            let after = &text[end..];
            if after.starts_with('.') && spaced(&after[1..]) {
                if let Ok(number) = label.parse() {
                    return Some(found(Mark::Arabic, Some(number), end + 1));
                }
                if end == 1 && first.is_ascii_alphabetic() {
                    return Some(found(Mark::Alpha(first.is_ascii_uppercase()), None, 2));
                }
            }
            if after.starts_with(')')
                && spaced(&after[1..])
                && label.bytes().all(|byte| b"ivxIVX".contains(&byte))
            {
                return Some(found(
                    Mark::Roman(first.is_ascii_uppercase()),
                    None,
                    end + 1,
                ));
            }
        }
        _ => {}
    }
    // A term, up to two or more colons that end a word.
    if text.starts_with("//") {
        return None;
    }
    let bytes = text.as_bytes();
    let mut at = 1;
    while at + 1 < bytes.len() {
        let mark = bytes[at];
        if (mark == b':' || mark == b';') && bytes[at + 1] == mark {
            let count = bytes[at..].iter().take_while(|byte| **byte == mark).count();
            let end = at + count;
            let mark = match (mark, count) {
                (b':', 2) => Some("::"),
                (b':', 3) => Some(":::"),
                (b':', 4) => Some("::::"),
                (b';', 2) => Some(";;"),
                _ => None,
            };
            if let Some(mark) = mark
                && (end == bytes.len() || matches!(bytes[end], b' ' | b'\t'))
            {
                return Some(Marked {
                    mark: Mark::Term(mark),
                    number: None,
                    term: text[..at].trim_end(),
                    text: text[end..].trim_start(),
                });
            }
            at = end;
        } else {
            at += 1;
        }
    }
    None
}

/// What a line of repeated characters begins and ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fence {
    Comment,
    Listing,
    Literal,
    Example,
    Sidebar,
    Quote,
    Pass,
    Open,
    Table,
}

fn fence(line: &str) -> Option<Fence> {
    let first = *line.as_bytes().first()?;
    match line {
        "--" => return Some(Fence::Open),
        "|===" | ",===" | ":===" | "!===" => return Some(Fence::Table),
        _ if line.starts_with("```") && !line[3..].contains(['`', ' ']) => {
            return Some(Fence::Listing);
        }
        _ => {}
    }
    if matches!(first, b'|' | b',' | b':' | b'!') {
        let rest = &line[1..];
        return (rest.len() > 3 && rest.bytes().all(|byte| byte == b'=')).then_some(Fence::Table);
    }
    if line.len() < 4 || line.bytes().any(|byte| byte != first) {
        return None;
    }
    Some(match first {
        b'/' => Fence::Comment,
        b'-' => Fence::Listing,
        b'.' => Fence::Literal,
        b'=' => Fence::Example,
        b'*' => Fence::Sidebar,
        b'_' => Fence::Quote,
        b'+' => Fence::Pass,
        _ => return None,
    })
}

/// The level and the title of a heading written in one line.
fn heading(line: &str) -> Option<(usize, &str)> {
    let mark = line
        .chars()
        .next()
        .filter(|mark| matches!(mark, '=' | '#'))?;
    let count = line.chars().take_while(|letter| *letter == mark).count();
    let rest = &line[count..];
    if count > 6 || !rest.starts_with([' ', '\t']) || rest.trim().is_empty() {
        return None;
    }
    let title = rest.trim();
    // The marks may stand after it as well.
    let closed = title
        .strip_suffix(&line[..count])
        .filter(|title| title.ends_with(' '));
    Some((count, closed.map_or(title, str::trim_end)))
}

/// The level of a title from the line under it.
fn underline(title: &str, under: &str) -> Option<usize> {
    let mark = under.chars().next()?;
    let level = "=-~^+".find(mark)? + 1;
    let width = title.chars().count();
    let fits = under.len() >= 3
        && under.len().abs_diff(width) <= 1
        && under.chars().all(|letter| letter == mark)
        && title.chars().any(char::is_alphanumeric)
        && !title.starts_with([' ', '\t', '.', '['])
        && marked(title).is_none();
    fits.then_some(level)
}

/// The name and value of a line that sets an attribute, or no value where it takes it away.
fn entry(line: &str) -> Option<(String, Option<&str>)> {
    let rest = line.strip_prefix(':')?;
    let end = rest.find(':')?;
    let name = &rest[..end];
    let value = &rest[end + 1..];
    if !value.is_empty() && !value.starts_with([' ', '\t']) {
        return None;
    }
    let plain = name.trim_start_matches('!').trim_end_matches('!');
    let valid = plain.starts_with(|first: char| first.is_alphanumeric() || first == '_')
        && plain
            .chars()
            .all(|letter| letter.is_alphanumeric() || matches!(letter, '-' | '_'));
    valid.then(|| {
        let value = (plain.len() == name.len()).then(|| value.trim());
        (plain.to_lowercase(), value)
    })
}

/// The name, target and attributes of a macro that is a block, `name::target[attributes]`.
fn block_macro(line: &str) -> Option<(&str, &str, &str)> {
    let inner = line.strip_suffix(']')?;
    let at = inner.find("::")?;
    let open = at + inner[at..].find('[')?;
    let name = &inner[..at];
    let target = &inner[at + 2..open];
    let valid = name.starts_with(|first: char| first.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        && !target.starts_with(' ');
    valid.then_some((name, target, &inner[open + 1..]))
}

/// A line in brackets that says something about the block after it.
fn is_attribute_line(line: &str) -> bool {
    line.len() > 2
        && line.starts_with('[')
        && line.ends_with(']')
        && !line.starts_with("[[[")
        && !line.starts_with("[ ")
}

fn is_title(line: &str) -> bool {
    line.len() > 1 && line.starts_with('.') && !line[1..].starts_with(['.', ' ', '\t'])
}

fn is_comment(line: &str) -> bool {
    line.starts_with("//") && !line.starts_with("///")
}

fn is_rule(line: &str) -> bool {
    matches!(line, "'''" | "---" | "- - -" | "***" | "* * *")
        || (line.len() > 3 && line.bytes().all(|byte| byte == b'\''))
}

/// Whether a paragraph ends before `line`.
fn interrupts(line: &str) -> bool {
    line.is_empty()
        || line.starts_with(MISSING)
        || fence(line).is_some()
        || (is_attribute_line(line) && !line.contains("]["))
}

fn code(language: Option<&str>, lines: Vec<Text>) -> Item {
    Item::CodeBlock {
        language: language
            .filter(|language| !matches!(*language, "" | "text" | "none"))
            .map(Into::into),
        lines,
    }
}

#[derive(Default)]
struct Reader {
    folder: PathBuf,
    including: usize,
    added: usize,
    attributes: HashMap<String, String>,
    /// What the document's header shows.
    head: Vec<Item>,
    /// Names for the next text.
    anchors: Vec<Box<str>>,
    /// What links to a name show, and the names by their titles.
    titles: HashMap<String, String>,
    names: HashMap<String, String>,
    footnotes: Vec<(Option<String>, Vec<Piece>)>,
    counters: HashMap<String, i64>,
}

impl Reader {
    /// The lines of `text` that hold for this document, with the files it includes.
    fn prepare<'a>(
        &mut self,
        text: Cow<'a, str>,
        skipping: &mut Vec<bool>,
        out: &mut Vec<Cow<'a, str>>,
    ) {
        match text {
            Cow::Borrowed(text) => {
                for line in text.lines() {
                    self.prepare_line(Cow::Borrowed(line.trim_end()), skipping, out);
                }
            }
            Cow::Owned(text) => {
                for line in text.lines() {
                    self.prepare_line(Cow::Owned(line.trim_end().to_owned()), skipping, out);
                }
            }
        }
    }

    fn prepare_line<'a>(
        &mut self,
        line: Cow<'a, str>,
        skipping: &mut Vec<bool>,
        out: &mut Vec<Cow<'a, str>>,
    ) {
        let skipped = skipping.last().copied().unwrap_or(false);
        if let Some((name, target, content)) = block_macro(&line) {
            match name {
                "ifdef" | "ifndef" => {
                    let known = |name: &str| self.attributes.contains_key(&name.to_lowercase());
                    let any = target.split(',').any(known);
                    let holds = if target.contains('+') {
                        target.split('+').all(known)
                    } else {
                        any
                    };
                    let holds = holds == (name == "ifdef");
                    if content.is_empty() {
                        skipping.push(skipped || !holds);
                    } else if holds && !skipped {
                        self.keep(Cow::Owned(content.to_owned()), out);
                    }
                    return;
                }
                "ifeval" => {
                    let holds = skipped || self.holds(content);
                    skipping.push(skipped || !holds);
                    return;
                }
                "endif" => {
                    skipping.pop();
                    return;
                }
                "include" if !skipped => {
                    let target = self.expand(target).into_owned();
                    self.include(&target, content, out);
                    return;
                }
                _ => {}
            }
        }
        if !skipped {
            self.keep(line, out);
        }
    }

    fn keep<'a>(&mut self, line: Cow<'a, str>, out: &mut Vec<Cow<'a, str>>) {
        if let Some((name, value)) = entry(&line) {
            self.set(name, value);
        }
        for name in ["include", "ifdef", "ifndef", "ifeval", "endif"] {
            // Escaped, it shows as it is.
            if let Some(rest) = line.strip_prefix('\\')
                && rest.starts_with(name)
            {
                out.push(Cow::Owned(rest.to_owned()));
                return;
            }
        }
        out.push(line);
    }

    fn include<'a>(&mut self, target: &str, attributes: &str, out: &mut Vec<Cow<'a, str>>) {
        let room = ADDED.saturating_sub(self.added);
        let read = (self.including < INCLUDES)
            .then(|| page::read_within(&self.folder, target, room))
            .flatten();
        let mut given = Attributes::default();
        given.read(attributes);
        let Some(text) = read else {
            if !given.has("optional") {
                out.push(Cow::Owned(format!(
                    "{MISSING}include::{target}[{attributes}]"
                )));
            }
            return;
        };
        self.added += text.len();
        let text = chosen(&text, &given);
        let offset = given.get("leveloffset").map(str::to_owned);
        let before = self.attributes.get("leveloffset").cloned();
        if let Some(offset) = &offset {
            out.push(Cow::Owned(format!(":leveloffset: {offset}")));
        }
        self.including += 1;
        // Conditions begun in a file end in it.
        self.prepare(Cow::Owned(text), &mut Vec::new(), out);
        self.including -= 1;
        if offset.is_some() {
            out.push(Cow::Owned(match before {
                Some(before) => format!(":leveloffset: {before}"),
                None => ":leveloffset!:".to_owned(),
            }));
        }
    }

    /// Whether a comparison such as `"{name}" == "value"` holds.
    fn holds(&mut self, comparison: &str) -> bool {
        let comparison = self.expand(comparison).into_owned();
        for operator in ["==", "!=", "<=", ">=", "<", ">"] {
            let Some((left, right)) = comparison.split_once(operator) else {
                continue;
            };
            let plain = |side: &str| side.trim().trim_matches(['"', '\'']).to_owned();
            let (left, right) = (plain(left), plain(right));
            let order = match (left.parse::<f64>(), right.parse::<f64>()) {
                (Ok(left), Ok(right)) => left.partial_cmp(&right),
                _ => Some(left.cmp(&right)),
            };
            return order.is_some_and(|order| match operator {
                "==" => order.is_eq(),
                "!=" => order.is_ne(),
                "<=" => order.is_le(),
                ">=" => order.is_ge(),
                "<" => order.is_lt(),
                _ => order.is_gt(),
            });
        }
        false
    }

    fn set(&mut self, name: String, value: Option<&str>) {
        let Some(value) = value else {
            self.attributes.remove(&name);
            return;
        };
        let mut value = self.expand(value).into_owned();
        if let Some(inner) = value.strip_prefix("pass:")
            && let Some(open) = inner.find('[')
            && let Some(inner) = inner[open + 1..].strip_suffix(']')
        {
            value = inner.to_owned();
        }
        value.truncate(value.floor_char_boundary(LONGEST_VALUE));
        if name == "leveloffset"
            && value.starts_with(['+', '-'])
            && let Ok(by) = value.parse::<i32>()
        {
            let before: i32 = self
                .attributes
                .get("leveloffset")
                .and_then(|before| before.parse().ok())
                .unwrap_or(0);
            value = before.saturating_add(by).to_string();
        }
        self.attributes.insert(name, value);
    }

    /// `text` with the attributes it names in braces put in.
    fn expand<'t>(&mut self, text: &'t str) -> Cow<'t, str> {
        if !text.contains('{') {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find(['{', '+']) {
            out.push_str(&rest[..at]);
            let here = &rest[at..];
            if here.starts_with('+') {
                // Text between pluses stays as it is.
                let marks = here
                    .bytes()
                    .take(3)
                    .take_while(|byte| *byte == b'+')
                    .count();
                let mark = &here[..marks];
                let word = out.ends_with(char::is_alphanumeric);
                let end = here[marks..]
                    .find(mark)
                    .filter(|end| *end > 0 && *end < 500 && (marks > 1 || !word));
                let taken = end.map_or(marks, |end| end + 2 * marks);
                out.push_str(&here[..taken]);
                rest = &here[taken..];
                continue;
            }
            let name = here[1..].bytes().take(100).position(|byte| byte == b'}');
            let value = name.and_then(|end| {
                let name = &here[1..=end];
                self.value(name).map(|value| (end + 2, value))
            });
            match value {
                Some((_, _)) if out.ends_with('\\') => {
                    out.pop();
                    out.push('{');
                    rest = &here[1..];
                }
                Some((taken, value)) if self.added + value.len() <= ADDED => {
                    self.added += value.len();
                    out.push_str(&value);
                    rest = &here[taken..];
                }
                _ => {
                    out.push('{');
                    rest = &here[1..];
                }
            }
        }
        out.push_str(rest);
        Cow::Owned(out)
    }

    fn value(&mut self, name: &str) -> Option<String> {
        if let Some(value) = self.attributes.get(&name.to_lowercase()) {
            return Some(value.clone());
        }
        for (kind, shown) in [("counter:", true), ("counter2:", false)] {
            if let Some(counter) = name.strip_prefix(kind) {
                let (name, first) = counter.split_once(':').unwrap_or((counter, "1"));
                let count = match self.counters.get(name) {
                    Some(count) => count.saturating_add(1),
                    None => first.parse().unwrap_or(1),
                };
                self.counters.insert(name.to_owned(), count);
                return Some(if shown {
                    count.to_string()
                } else {
                    String::new()
                });
            }
        }
        if let Some(set) = name.strip_prefix("set:") {
            let (name, value) = set.split_once(':').unwrap_or((set, ""));
            self.set(name.to_lowercase(), Some(value));
            return Some(String::new());
        }
        Some(
            match name {
                "empty" | "blank" => "",
                "sp" => " ",
                "nbsp" => "\u{a0}",
                "zwsp" => "\u{200b}",
                "wj" => "\u{2060}",
                "apos" => "'",
                "quot" => "\"",
                "lsquo" => "\u{2018}",
                "rsquo" => "\u{2019}",
                "ldquo" => "\u{201c}",
                "rdquo" => "\u{201d}",
                "deg" => "\u{b0}",
                // Marks written this way are never marks.
                "plus" => "&#43;",
                "brvbar" => "\u{a6}",
                "vbar" => "|",
                "amp" => "&",
                "lt" => "&lt;",
                "gt" => "&gt;",
                "startsb" => "&#91;",
                "endsb" => "&#93;",
                "caret" => "&#94;",
                "asterisk" => "&#42;",
                "tilde" => "&#126;",
                "backslash" => "&#92;",
                "backtick" => "&#96;",
                "two-colons" => "::",
                "two-semicolons" => ";;",
                "cpp" | "cxx" => "C&#43;&#43;",
                "pp" => "&#43;&#43;",
                _ => return None,
            }
            .to_owned(),
        )
    }

    /// Notes the names of sections and blocks, so links before them show their titles.
    fn look_ahead(&mut self, lines: &[&str]) {
        let mut id: Option<String> = None;
        for (at, line) in lines.iter().enumerate() {
            let below = lines.get(at + 1).copied().unwrap_or("");
            if is_attribute_line(line) {
                if let Some((name, title)) = anchor(line) {
                    match title {
                        Some(title) => {
                            self.titles.insert(name.to_owned(), title.to_owned());
                        }
                        None => id = Some(name.to_owned()),
                    }
                } else if let Some(name) = line
                    .contains(['#', '='])
                    .then(|| Attributes::default().read(&line[1..line.len() - 1]))
                {
                    id = name.or(id);
                }
                continue;
            }
            let title = heading(line)
                .map(|(_, title)| title)
                .or_else(|| underline(line, below).map(|_| *line))
                .or_else(|| (id.is_some() && is_title(line)).then(|| &line[1..]));
            if let Some(title) = title {
                let name = id.take().unwrap_or_else(|| self.identifier(title));
                self.names
                    .entry(title.to_owned())
                    .or_insert_with(|| name.clone());
                self.titles.entry(name).or_insert_with(|| title.to_owned());
            } else if !line.is_empty() && !is_comment(line) {
                id = None;
            }
        }
    }

    fn identifier(&self, title: &str) -> String {
        let prefix = self.attributes.get("idprefix").map_or("_", String::as_str);
        let separator = self
            .attributes
            .get("idseparator")
            .map_or("_", String::as_str);
        identifier(title, prefix, separator)
    }

    /// Reads the document's title and what comes with it, and returns how many lines that is.
    fn header(&mut self, lines: &[&str]) -> usize {
        let mut at = 0;
        let mut setting = None;
        while let Some(line) = lines.get(at)
            && (line.is_empty() || is_comment(line) || entry(line).is_some())
        {
            let taken = self.entry(&lines[at..]).unwrap_or(1);
            at += taken;
            setting = Some(at);
        }
        let Some(line) = lines.get(at) else {
            return at;
        };
        let title = match heading(line) {
            Some((1, title)) => Some((title, 1)),
            Some(_) => None,
            None => {
                let below = lines.get(at + 1).copied().unwrap_or("");
                (underline(line, below) == Some(1)).then_some((*line, 2))
            }
        };
        let Some((title, taken)) = title else {
            return setting.unwrap_or(0);
        };
        at += taken;
        let title = title.to_owned();
        self.set("doctitle".to_owned(), Some(&title));
        let mut shown = Vec::new();
        while let Some(line) = lines.get(at)
            && !line.is_empty()
        {
            if let Some(taken) = self.entry(&lines[at..]) {
                at += taken;
                continue;
            }
            at += 1;
            if is_comment(line) {
                continue;
            }
            if shown.len() < 2 && !interrupts(line) {
                if shown.is_empty() {
                    let author = line.split(" <").next().unwrap_or("").replace('_', " ");
                    self.set("author".to_owned(), Some(author.trim()));
                } else {
                    let version = line.split(',').next().unwrap_or("").trim_start_matches('v');
                    self.set("revnumber".to_owned(), Some(version));
                }
                shown.push(line.replace("; ", ", "));
            } else {
                at -= 1;
                break;
            }
        }
        self.section(&title, 1);
        if !shown.is_empty() {
            let text = self.inline_text(&shown.join("\n"), 0);
            self.head.push(Item::Caption(text));
        }
        at
    }

    /// Takes in an attribute set at the start of `lines`, and returns how many lines it is.
    fn entry(&mut self, lines: &[&str]) -> Option<usize> {
        let (name, value) = entry(lines.first()?)?;
        let Some(value) = value else {
            self.set(name, None);
            return Some(1);
        };
        let mut value = value.to_owned();
        let mut taken = 1;
        while let Some(more) = value.strip_suffix('\\')
            && more.ends_with([' ', '+'])
            && let Some(line) = lines.get(taken)
        {
            value.truncate(more.trim_end().len());
            value.push(' ');
            value.push_str(line.trim());
            taken += 1;
        }
        self.set(name, Some(&value));
        Some(taken)
    }

    fn section(&mut self, title: &str, level: usize) {
        let item = self.heading(title, level);
        self.head.push(item);
    }

    fn heading(&mut self, title: &str, level: usize) -> Item {
        let title = self.expand(title).into_owned();
        let name = self.identifier(&title);
        self.anchors.push(name.into());
        let text = self.inline_text(&title, 0);
        Item::Heading(level.clamp(1, 6) as u8, text)
    }

    /// The footnotes, listed at the end.
    fn notes(&mut self) -> Vec<Item> {
        if self.footnotes.is_empty() {
            return Vec::new();
        }
        let notes = std::mem::take(&mut self.footnotes);
        let bullets = notes
            .into_iter()
            .enumerate()
            .map(|(index, (_, pieces))| Bullet {
                marker: Some(format!("[{}]", index + 1).into()),
                ..Bullet::new(vec![Item::Paragraph(Text {
                    anchors: Some([format!("_footnote_{}", index + 1).into()].into()),
                    ..Text::new(pieces)
                })])
            })
            .collect();
        vec![
            Item::Rule(0),
            Item::List {
                start: None,
                bullets,
            },
        ]
    }

    fn text(&mut self, pieces: Vec<Piece>) -> Text {
        Text {
            anchors: (!self.anchors.is_empty())
                .then(|| std::mem::take(&mut self.anchors).into_boxed_slice()),
            ..Text::new(pieces)
        }
    }

    fn inline_text(&mut self, text: &str, look: Look) -> Text {
        let mut pieces = self.line(text, look);
        // The space after a name put before the text.
        if let Some(first) = pieces.first_mut()
            && first.text.starts_with(' ')
        {
            first.text = first.text.trim_start().into();
        }
        self.text(pieces)
    }

    fn blocks(&mut self, lines: &[&str], depth: usize) -> Vec<Item> {
        let mut items = Vec::new();
        if depth >= DEEPEST {
            let lines: Vec<Text> = lines.iter().map(|line| Text::plain(*line)).collect();
            if !lines.is_empty() {
                items.push(code(None, lines));
            }
            return items;
        }
        let mut at = 0;
        while at < lines.len() {
            if lines[at].is_empty() {
                at += 1;
                continue;
            }
            at += self.block(&lines[at..], depth, false, &mut items).max(1);
        }
        items
    }

    /// Reads the block `lines` starts with, and returns how many lines it took. In a list, `+` ends paragraphs.
    fn block(
        &mut self,
        lines: &[&str],
        depth: usize,
        listed: bool,
        items: &mut Vec<Item>,
    ) -> usize {
        let mut attributes = Attributes::default();
        let mut at = 0;
        // What comes before the block and is about it.
        loop {
            let Some(line) = lines.get(at) else {
                return at;
            };
            if line.is_empty() || is_comment(line) {
                at += 1;
            } else if fence(line) == Some(Fence::Comment) {
                at += 1 + fenced(&lines[at + 1..], line).1;
            } else if let Some(taken) = self.entry(&lines[at..]) {
                at += taken;
            } else if let Some((name, _)) = anchor(line) {
                self.anchors.push(name.into());
                at += 1;
            } else if is_attribute_line(line) {
                let inner = self.expand(&line[1..line.len() - 1]).into_owned();
                if let Some(id) = attributes.read(&inner) {
                    self.anchors.push(id.into());
                }
                at += 1;
            } else if is_title(line) {
                attributes.title = Some(line[1..].to_owned());
                at += 1;
            } else {
                break;
            }
        }
        let line = lines[at];
        let below = lines.get(at + 1).copied().unwrap_or("");
        if let Some(missing) = line.strip_prefix(MISSING) {
            items.push(Item::Caption(Text::new(vec![
                Piece::new(missing).look(CODE),
            ])));
            return at + 1;
        }
        let offset: i64 = self
            .attributes
            .get("leveloffset")
            .and_then(|offset| offset.parse().ok())
            .unwrap_or(0);
        let shifted = |level: usize| (level as i64).saturating_add(offset).clamp(1, 6) as usize;
        if let Some((level, title)) = heading(line) {
            let item = self.heading(title, shifted(level));
            items.push(item);
            return at + 1;
        }
        if !listed && let Some(level) = underline(line, below) {
            let item = self.heading(line, shifted(level));
            items.push(item);
            return at + 2;
        }
        if let Some(kind) = fence(line) {
            let (end, taken) = fenced(&lines[at + 1..], line);
            let content = &lines[at + 1..at + 1 + end];
            if let Some(language) = line.strip_prefix("```")
                && !language.is_empty()
            {
                attributes.positional = vec!["source".to_owned(), language.to_owned()];
            }
            self.fenced(kind, line, content, &attributes, depth, items);
            return at + 1 + taken;
        }
        if is_rule(line) {
            items.push(Item::Rule(0));
            return at + 1;
        }
        if line == "<<<" {
            return at + 1;
        }
        if let Some((name, target, given)) = block_macro(line)
            && marked(line).is_none()
        {
            self.block_macro(line, name, target, given, &attributes, items);
            return at + 1;
        }
        if marked(line).is_some() {
            self.title(&attributes, items);
            let (item, end) = self.list(lines, at, &mut Vec::new(), &attributes, depth);
            items.push(item);
            return end;
        }
        let mut end = at + 1;
        while let Some(line) = lines.get(end)
            && !interrupts(line)
            && !(listed && (*line == "+" || marked(line).is_some()))
        {
            end += 1;
        }
        let content: Vec<&str> = lines[at..end]
            .iter()
            .copied()
            .filter(|line| !is_comment(line))
            .collect();
        self.paragraph(&content, &attributes, depth, items);
        end
    }

    fn title(&mut self, attributes: &Attributes, items: &mut Vec<Item>) {
        if let Some(title) = &attributes.title {
            let text = self.inline_text(title, STRONG);
            items.push(Item::Caption(text));
        }
    }

    fn paragraph(
        &mut self,
        lines: &[&str],
        attributes: &Attributes,
        depth: usize,
        items: &mut Vec<Item>,
    ) {
        let Some(first) = lines.first() else {
            return;
        };
        let style = attributes.style();
        let kind = match style {
            "source" | "listing" => Some(Fence::Listing),
            "literal" => Some(Fence::Literal),
            "quote" | "verse" => Some(Fence::Quote),
            "pass" | "stem" | "latexmath" | "asciimath" => Some(Fence::Pass),
            "example" => Some(Fence::Example),
            "sidebar" => Some(Fence::Sidebar),
            _ if tone(style).is_some() => Some(Fence::Example),
            _ if first.starts_with([' ', '\t']) && style != "normal" => Some(Fence::Literal),
            _ => None,
        };
        if let Some(kind) = kind {
            let plain = Attributes {
                positional: vec![style.to_owned()],
                ..Attributes::default()
            };
            // The same words again on a block inside mean nothing.
            let again = matches!(kind, Fence::Example | Fence::Sidebar | Fence::Quote);
            if again && depth > 0 && plain.style().is_empty() {
                return;
            }
            self.fenced(kind, "", lines, attributes, depth, items);
            return;
        }
        for (name, tone) in TONES {
            if let Some(text) = first
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix(": "))
            {
                let mut lines = lines.to_vec();
                lines[0] = text;
                let mut held = Vec::new();
                self.title(attributes, &mut held);
                self.label(name, &mut held);
                let text = self.joined(&lines, attributes);
                let text = self.inline_text(&text, 0);
                held.push(Item::Paragraph(text));
                items.push(Item::Note { tone, items: held });
                return;
            }
        }
        // Quoted text with who said it under it.
        if lines.len() > 1
            && first.starts_with('"')
            && let Some(said) = lines[lines.len() - 1].strip_prefix("-- ")
            && lines[lines.len() - 2].ends_with('"')
        {
            let text = self.joined(&lines[..lines.len() - 1], attributes);
            let text = self.inline_text(text.trim_matches('"'), 0);
            let said = self.inline_text(&format!("\u{2014} {said}"), 0);
            items.push(Item::Quote(vec![
                Item::Paragraph(text),
                Item::Caption(said),
            ]));
            return;
        }
        if lines.iter().all(|line| line.starts_with('>')) {
            let inner: Vec<&str> = lines.iter().map(|line| line[1..].trim_start()).collect();
            let held = self.blocks(&inner, depth + 1);
            items.push(Item::Quote(held));
            return;
        }
        self.title(attributes, items);
        let text = self.joined(lines, attributes);
        let text = self.inline_text(&text, 0);
        if !text.is_empty() || text.anchors.is_some() {
            items.push(Item::Paragraph(text));
        }
    }

    /// The lines of a paragraph as one text, where only breaks that were asked for are left.
    fn joined(&mut self, lines: &[&str], attributes: &Attributes) -> String {
        let hard = attributes.has("hardbreaks") || self.attributes.contains_key("hardbreaks");
        let mut out = String::new();
        for (index, line) in lines.iter().enumerate() {
            let line = if index == 0 { line } else { line.trim_start() };
            match line.strip_suffix(" +") {
                Some(line) if index + 1 < lines.len() => {
                    out.push_str(line.trim_end());
                    out.push('\n');
                }
                _ => {
                    out.push_str(line);
                    if index + 1 < lines.len() {
                        out.push(if hard { '\n' } else { ' ' });
                    }
                }
            }
        }
        page::single_spaced(&out).into_owned()
    }

    fn label(&mut self, name: &str, items: &mut Vec<Item>) {
        let mut letters = name.chars();
        let first: String = letters.next().into_iter().collect();
        let name = first + &letters.as_str().to_lowercase();
        items.push(Item::Paragraph(Text::new(vec![
            Piece::new(name).look(STRONG),
        ])));
    }

    /// Reads what is between two lines `fence`, or a paragraph in the style of such a block.
    fn fenced(
        &mut self,
        kind: Fence,
        fence: &str,
        content: &[&str],
        attributes: &Attributes,
        depth: usize,
        items: &mut Vec<Item>,
    ) {
        let style = attributes.style();
        // The style may make another block of it.
        let kind = match (kind, style) {
            (Fence::Table | Fence::Comment, _) => kind,
            (_, "source" | "listing") => Fence::Listing,
            (_, "literal") => Fence::Literal,
            (_, "stem" | "latexmath" | "asciimath" | "pass") => Fence::Pass,
            (Fence::Open, "quote" | "verse") => Fence::Quote,
            (Fence::Open, "sidebar" | "abstract") => Fence::Sidebar,
            (Fence::Open, _) if tone(style).is_some() || style == "example" => Fence::Example,
            _ => kind,
        };
        match kind {
            Fence::Comment => {}
            Fence::Table => {
                self.title(attributes, items);
                let table = self.table(fence, content, attributes, depth);
                items.extend(table);
            }
            Fence::Listing | Fence::Literal => {
                self.title(attributes, items);
                let item = self.listing(content, attributes);
                items.push(item);
            }
            Fence::Pass => {
                let language = match style {
                    "stem" | "latexmath" => Some("latex"),
                    "asciimath" => None,
                    _ => Some("html"),
                };
                self.title(attributes, items);
                items.push(code(
                    language,
                    content
                        .iter()
                        .map(|line| Text::plain(shown(line)))
                        .collect(),
                ));
            }
            Fence::Quote => {
                self.title(attributes, items);
                let mut held = if style == "verse" {
                    let text = self.inline_text(&content.join("\n"), 0);
                    vec![Item::Paragraph(text)]
                } else {
                    self.held(content, fence, attributes, depth)
                };
                let said: Vec<&str> = attributes
                    .positional
                    .iter()
                    .skip(1)
                    .map(String::as_str)
                    .chain(
                        ["attribution", "citetitle"]
                            .iter()
                            .filter_map(|name| attributes.get(name)),
                    )
                    .filter(|said| !said.is_empty())
                    .collect();
                if !said.is_empty() {
                    let said = self.inline_text(&format!("\u{2014} {}", said.join(", ")), 0);
                    held.push(Item::Caption(said));
                }
                items.push(Item::Quote(held));
            }
            Fence::Example | Fence::Sidebar | Fence::Open => {
                let tone = tone(style);
                if tone.is_none() && kind == Fence::Open {
                    self.title(attributes, items);
                    let held = self.held(content, fence, attributes, depth);
                    items.extend(held);
                    return;
                }
                let mut held = Vec::new();
                self.title(attributes, &mut held);
                if tone.is_some() {
                    self.label(style, &mut held);
                }
                held.extend(self.held(content, fence, attributes, depth));
                items.push(Item::Note {
                    tone: tone.unwrap_or(Tone::Plain),
                    items: held,
                });
            }
        }
    }

    /// The blocks in a block, or the text of a paragraph drawn as one.
    fn held(
        &mut self,
        content: &[&str],
        fence: &str,
        attributes: &Attributes,
        depth: usize,
    ) -> Vec<Item> {
        if !fence.is_empty() {
            return self.blocks(content, depth + 1);
        }
        let plain = Attributes {
            options: attributes.options.clone(),
            ..Attributes::default()
        };
        let text = self.joined(content, &plain);
        let text = self.inline_text(&text, 0);
        vec![Item::Paragraph(text)]
    }

    fn listing(&mut self, content: &[&str], attributes: &Attributes) -> Item {
        let language = match attributes.style() {
            "source" => attributes
                .positional
                .get(1)
                .map(String::as_str)
                .or_else(|| attributes.get("language"))
                .map(str::to_owned)
                .or_else(|| self.attributes.get("source-language").cloned()),
            _ => None,
        };
        let subs = attributes.get("subs").unwrap_or("").to_owned();
        let quotes = ["quotes", "normal", "macros"]
            .iter()
            .any(|sub| subs.contains(sub))
            && !subs.contains("-quotes");
        let expands = subs.contains("attributes") || subs == "normal";
        // The indent all lines share goes only from paragraphs that are literal for it.
        let literal = attributes.style().is_empty()
            && content
                .first()
                .is_some_and(|line| line.starts_with([' ', '\t']));
        let indent = if literal {
            content
                .iter()
                .filter(|line| !line.is_empty())
                .map(|line| line.len() - line.trim_start_matches(' ').len())
                .min()
                .unwrap_or(0)
        } else {
            0
        };
        let lines = content
            .iter()
            .map(|line| {
                let line = shown(line.get(indent..).unwrap_or(""));
                let line = callouts(line);
                if quotes {
                    let width = line.len() - line.trim_start().len();
                    let mut pieces = Pieces::default();
                    pieces.push(&line[..width], 0, None);
                    for piece in self.line(&line[width..], 0) {
                        pieces.add(piece);
                    }
                    return Text::new(pieces.done());
                }
                let line = if expands {
                    Cow::Owned(self.expand(&line).into_owned())
                } else {
                    line
                };
                Text::plain(line.replace('\t', "    "))
            })
            .collect();
        code(language.as_deref(), lines)
    }

    fn block_macro(
        &mut self,
        line: &str,
        name: &str,
        target: &str,
        given: &str,
        attributes: &Attributes,
        items: &mut Vec<Item>,
    ) {
        match name {
            "image" | "video" | "audio" => {
                let target = self.expand(target).into_owned();
                let given = self.expand(given).into_owned();
                let mut all = Attributes::default();
                if let Some(id) = all.read(&given) {
                    self.anchors.push(id.into());
                }
                let url = self.picture(&target);
                let shown = match all.get("alt") {
                    Some(alt) => alt,
                    None if name == "image" && !all.style().is_empty() => all.style(),
                    None => &target,
                };
                let mut piece = Piece::new(shown);
                if name != "image" {
                    piece = piece.link(url.clone());
                } else if let Some(link) = all.get("link") {
                    piece = piece.link(link);
                }
                let alt = self.text(vec![piece]);
                items.push(if name == "image" {
                    Item::Image { url, alt, index: 0 }
                } else {
                    Item::Paragraph(alt)
                });
                let title = attributes.title.as_deref().or_else(|| all.get("title"));
                if let Some(title) = title.map(str::to_owned) {
                    let text = self.inline_text(&title, 0);
                    items.push(Item::Caption(text));
                }
            }
            // The table of contents shows beside the document.
            "toc" => {}
            _ => items.push(Item::Caption(Text::new(vec![Piece::new(line).look(CODE)]))),
        }
    }

    fn picture(&self, target: &str) -> String {
        match self.attributes.get("imagesdir") {
            Some(folder)
                if !folder.is_empty() && !target.contains("://") && !target.starts_with('/') =>
            {
                format!("{}/{target}", folder.trim_end_matches('/'))
            }
            _ => target.to_owned(),
        }
    }

    /// Reads the list that starts at line `start`, in items of the lists `parents` mark, and returns where it ends.
    fn list(
        &mut self,
        lines: &[&str],
        start: usize,
        parents: &mut Vec<Mark>,
        attributes: &Attributes,
        depth: usize,
    ) -> (Item, usize) {
        let mut at = start;
        let mark = marked(lines[start]).map_or(Mark::Bullet('*', 1), |item| item.mark);
        parents.push(mark.clone());
        let mut bullets: Vec<Bullet> = Vec::new();
        let mut entries: Vec<Definition> = Vec::new();
        let mut first = attributes.get("start").and_then(|start| start.parse().ok());
        let mut callout = 0;
        while let Some(line) = lines.get(at)
            && let Some(item) = marked(line)
            && item.mark == mark
        {
            first = first.or(item.number);
            let mut task = None;
            let mut text = item.text;
            if matches!(mark, Mark::Bullet(..)) {
                for (box_, done) in [("[ ] ", false), ("[x] ", true), ("[*] ", true)] {
                    if let Some(rest) = text.strip_prefix(box_) {
                        (task, text) = (Some((done, 0)), rest);
                        break;
                    }
                }
            }
            let term = matches!(mark, Mark::Term(_)).then(|| {
                let term = self.expand(item.term).into_owned();
                self.inline_text(&term, STRONG)
            });
            at += 1;
            let mut held = Vec::new();
            at = self.item(lines, at, text, term.is_some(), parents, depth, &mut held);
            match term {
                Some(term) => match entries.last_mut() {
                    // Terms one after the other are described together.
                    Some(last) if last.items.is_empty() => {
                        last.terms.push(term);
                        last.items = held;
                    }
                    _ => entries.push(Definition {
                        terms: vec![term],
                        items: held,
                    }),
                },
                None => {
                    callout = item.number.unwrap_or(callout + 1);
                    let marker = (mark == Mark::Callout).then(|| format!("({callout})").into());
                    bullets.push(Bullet {
                        items: held,
                        task,
                        marker,
                    });
                }
            }
            // Blank lines, and comments, may stand between items.
            let next = after_blanks(lines, at);
            if lines
                .get(next)
                .and_then(|line| marked(line))
                .is_some_and(|item| item.mark == mark)
            {
                at = next;
            }
        }
        parents.pop();
        if matches!(mark, Mark::Term(_)) {
            return (Item::Definitions(entries), at);
        }
        let style = match (attributes.style(), &mark) {
            (style @ ("arabic" | "loweralpha" | "upperalpha" | "lowerroman" | "upperroman"), _) => {
                style
            }
            (_, Mark::Dots(2) | Mark::Alpha(false)) => "loweralpha",
            (_, Mark::Dots(3) | Mark::Roman(false)) => "lowerroman",
            (_, Mark::Dots(4) | Mark::Alpha(true)) => "upperalpha",
            (_, Mark::Dots(5) | Mark::Roman(true)) => "upperroman",
            _ => "arabic",
        };
        let first: u32 = first.unwrap_or(1);
        let start = match mark {
            Mark::Bullet(..) | Mark::Callout => None,
            _ if style == "arabic" => Some(u64::from(first)),
            _ => {
                for (index, bullet) in (first..).zip(&mut bullets) {
                    let label = match style {
                        "loweralpha" | "upperalpha" => {
                            char::from(b'a' + (index.saturating_sub(1) % 26) as u8).to_string()
                        }
                        _ => super::rst::to_roman(index),
                    };
                    let label = if style.starts_with("upper") {
                        label.to_uppercase()
                    } else {
                        label
                    };
                    bullet.marker = Some(format!("{label}.").into());
                }
                None
            }
        };
        (Item::List { start, bullets }, at)
    }

    /// Reads what belongs to a list item from line `at` on, after its first line's `text`, and returns where it ends.
    #[expect(clippy::too_many_arguments, reason = "the state of the list it is in")]
    fn item(
        &mut self,
        lines: &[&str],
        mut at: usize,
        text: &str,
        described: bool,
        parents: &mut Vec<Mark>,
        depth: usize,
        held: &mut Vec<Item>,
    ) -> usize {
        let goes_on = |line: &str| {
            !interrupts(line) && line != "+" && marked(line).is_none() && !is_title(line)
        };
        let mut own: Vec<&str> = Vec::new();
        if !text.is_empty() {
            own.push(text);
        } else if described {
            // What describes a term may come after a blank line.
            let next = after_blanks(lines, at);
            if lines.get(next).is_some_and(|line| goes_on(line)) {
                at = next;
            }
        }
        while let Some(line) = lines.get(at)
            && goes_on(line)
            && (!own.is_empty() || described)
        {
            if !is_comment(line) {
                own.push(line.trim_start());
            }
            at += 1;
        }
        if !own.is_empty() {
            let text = self.joined(&own, &Attributes::default());
            let text = self.inline_text(&text, 0);
            held.push(Item::Paragraph(text));
        }
        loop {
            let next = after_blanks(lines, at);
            let Some(line) = lines.get(next) else {
                return at;
            };
            if *line == "+" {
                // After a blank line it goes on with the list this one is in.
                if next > at && parents.len() > 1 {
                    return next;
                }
                let begin = after_blanks(lines, next + 1);
                if begin >= lines.len() {
                    return lines.len();
                }
                if depth + parents.len() >= DEEPEST {
                    return next + 1;
                }
                let taken = self.block(&lines[begin..], depth + 1, true, held);
                at = begin + taken.max(1);
                continue;
            }
            // Attributes may stand over a list in this one.
            let mut over = next;
            while let Some(line) = lines.get(over)
                && (is_attribute_line(line) || is_title(line))
            {
                over += 1;
            }
            match lines.get(over).and_then(|line| marked(line)) {
                Some(item)
                    if !parents.contains(&item.mark)
                        && item.mark != Mark::Callout
                        && depth + parents.len() < DEEPEST =>
                {
                    let mut attributes = Attributes::default();
                    for line in &lines[next..over] {
                        if let Some(title) = line.strip_prefix('.') {
                            attributes.title = Some(title.to_owned());
                        } else if let Some((name, _)) = anchor(line) {
                            self.anchors.push(name.into());
                        } else if let Some(id) = attributes.read(&line[1..line.len() - 1]) {
                            self.anchors.push(id.into());
                        }
                    }
                    self.title(&attributes, held);
                    let (list, end) = self.list(lines, over, parents, &attributes, depth);
                    held.push(list);
                    at = end.max(over + 1);
                }
                Some(_) => return at,
                // An indented paragraph is the item's own.
                None if next > at && over == next && line.starts_with([' ', '\t']) => {
                    let mut end = next + 1;
                    while lines.get(end).is_some_and(|line| goes_on(line)) {
                        end += 1;
                    }
                    let item = self.listing(&lines[next..end], &Attributes::default());
                    held.push(item);
                    at = end;
                }
                None => return at,
            }
        }
    }

    fn table(
        &mut self,
        fence: &str,
        content: &[&str],
        attributes: &Attributes,
        depth: usize,
    ) -> Option<Item> {
        let specs = specs(attributes.get("cols").unwrap_or(""));
        let format = match (attributes.get("format"), fence.chars().next()) {
            (Some(format), _) => format,
            (None, Some(',')) => "csv",
            (None, Some(':')) => "dsv",
            _ => "psv",
        };
        let separator = attributes.get("separator").and_then(|given| {
            if given == "\\t" {
                Some('\t')
            } else {
                given.chars().next()
            }
        });
        let blank = content
            .iter()
            .position(|line| !line.is_empty())
            .unwrap_or(0);
        let content = &content[blank..];
        // The first line is the header if a blank line sets it apart.
        let implied = blank == 0
            && content.len() > 1
            && content[1].is_empty()
            && !attributes.has("noheader")
            && !content[0].is_empty();
        let text: Vec<&str> = content.iter().map(|line| shown(line)).collect();
        let text = text.join("\n");
        let (cells, first) = match format {
            "csv" | "tsv" | "dsv" => {
                let separator = separator.unwrap_or(match format {
                    "tsv" => '\t',
                    "dsv" => ':',
                    _ => ',',
                });
                let records = page::separated(&text, separator);
                let wide = records.first().map_or(0, Vec::len);
                let cells = records.into_iter().flat_map(|mut record| {
                    record.resize(wide, String::new());
                    record.into_iter().map(|text| Written {
                        text: text.trim().to_owned(),
                        ..Written::default()
                    })
                });
                (cells.collect(), wide)
            }
            _ => {
                let nested = if fence.starts_with('!') { '!' } else { '|' };
                self.written(&text, separator.unwrap_or(nested))
            }
        };
        let wide = if specs.is_empty() { first } else { specs.len() };
        if wide == 0 {
            return None;
        }
        let wide = wide.min(page::MOST_COLUMNS);
        let header = implied || attributes.has("header");
        let mut rows: Vec<Row> = Vec::new();
        // For how many more rows a cell above takes up each column.
        let mut taken = vec![0_usize; wide];
        let mut row = Row {
            header,
            ..Row::default()
        };
        let mut column = 0;
        let mut started = false;
        for cell in cells {
            started = true;
            while column < wide && taken[column] > 0 {
                taken[column] -= 1;
                row.cells.push(Cell::new(Vec::new()));
                column += 1;
            }
            if column >= wide {
                rows.push(std::mem::take(&mut row));
                column = 0;
                while column < wide && taken[column] > 0 {
                    taken[column] -= 1;
                    row.cells.push(Cell::new(Vec::new()));
                    column += 1;
                }
                if column >= wide {
                    continue;
                }
            }
            let span = cell.span.clamp(1, wide - column);
            let spec = specs.get(column);
            let style = if row.header {
                'h'
            } else {
                cell.style
                    .or(spec.and_then(|spec| spec.style))
                    .unwrap_or('d')
            };
            let items = self.cell(&cell.text, style, depth);
            row.cells.push(Cell { items, span });
            taken[column..column + span].fill(cell.down.max(1) - 1);
            column += span;
            if column >= wide {
                rows.push(std::mem::take(&mut row));
                column = 0;
            }
        }
        if started && !row.cells.is_empty() {
            rows.push(row);
        }
        if attributes.has("footer")
            && let Some(last) = rows.last_mut()
        {
            last.header = true;
        }
        let given = specs.iter().any(|spec| spec.share != 1.0);
        let columns = (0..wide)
            .map(|index| {
                let spec = specs.get(index);
                Column {
                    align: spec.map_or(Align::Left, |spec| spec.align),
                    share: spec.filter(|_| given).map(|spec| spec.share),
                    ..Column::default()
                }
            })
            .collect();
        Some(Item::Table { columns, rows })
    }

    fn cell(&mut self, text: &str, style: char, depth: usize) -> Vec<Item> {
        if text.trim().is_empty() {
            return Vec::new();
        }
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        match style {
            'a' => self.blocks(&lines, depth + 1),
            'l' => vec![code(
                None,
                lines.iter().map(|line| Text::plain(*line)).collect(),
            )],
            _ => {
                let look = match style {
                    'h' | 's' => STRONG,
                    'e' => EMPHASIS,
                    'm' => CODE,
                    _ => 0,
                };
                lines
                    .split(|line| line.is_empty())
                    .filter(|lines| !lines.is_empty())
                    .map(|lines| {
                        let text = self.joined(lines, &Attributes::default());
                        Item::Paragraph(self.inline_text(text.trim(), look))
                    })
                    .collect()
            }
        }
    }

    /// The cells of a table's `text`, each behind a `separator`, and how many the first line has.
    fn written(&mut self, text: &str, separator: char) -> (Vec<Written>, usize) {
        let mut cells: Vec<Written> = Vec::new();
        let mut spec = Written::default();
        let mut repeat = 1;
        let mut begun = false;
        let mut current = String::new();
        let mut line = 0;
        // The line each cell starts on.
        let mut first = 0;
        let mut start_line = 0;
        let mut rest = text;
        loop {
            let at = rest.find([separator, '\n']);
            let end = at.unwrap_or(rest.len());
            current.push_str(&rest[..end]);
            let found = rest[end..].chars().next();
            if found == Some('\n') {
                current.push('\n');
                line += 1;
                rest = &rest[end + 1..];
                continue;
            }
            if found.is_some() && current.ends_with('\\') {
                current.pop();
                current.push(separator);
                rest = &rest[end + separator.len_utf8()..];
                continue;
            }
            // What stands right before a separator is about the cell after it.
            let mut next = (Written::default(), 1);
            if found.is_some() {
                let word = current.rfind(char::is_whitespace).map_or(0, |at| {
                    at + current[at..].chars().next().map_or(1, char::len_utf8)
                });
                if let Some(read) = cell_spec(&current[word..]) {
                    current.truncate(word);
                    next = read;
                }
            }
            if begun {
                spec.text = std::mem::take(&mut current)
                    .trim_matches('\n')
                    .trim_end()
                    .to_owned();
                for _ in 0..repeat {
                    if self.added + spec.text.len() > ADDED {
                        break;
                    }
                    if repeat > 1 {
                        self.added += spec.text.len() + 100;
                    }
                    if start_line == 0 {
                        first += spec.span.max(1);
                    }
                    cells.push(spec.clone());
                }
            }
            current.clear();
            (spec, repeat) = next;
            start_line = line;
            begun = true;
            if found.is_none() {
                break;
            }
            rest = &rest[end + separator.len_utf8()..];
        }
        (cells, first)
    }

    /// The marked up `text` in pieces, with the attributes it names.
    fn line(&mut self, text: &str, look: Look) -> Vec<Piece> {
        let text = self.expand(text).into_owned();
        let mut out = Pieces::default();
        self.inline(&text, look, None, 0, &mut out);
        out.done()
    }

    fn inline(
        &mut self,
        text: &str,
        look: Look,
        link: Option<&Arc<str>>,
        depth: usize,
        out: &mut Pieces,
    ) {
        if depth > INLINE_DEEPEST {
            out.push(text, look, link.cloned());
            return;
        }
        let bytes = text.as_bytes();
        let mut plain = String::new();
        let mut at = 0;
        // Marks known to have no end in the rest of the text.
        let mut endless: Vec<&str> = Vec::new();
        while at < bytes.len() {
            let rest = &text[at..];
            let byte = bytes[at];
            let before = text[..at].chars().next_back();
            let word_before =
                before.is_some_and(|before| before.is_alphanumeric() || before == '_');
            if byte == b'\\' {
                let next = rest[1..].chars().next();
                let (taken, shown) = match next {
                    // Before a mark that means nothing where it is, the backslash is one itself.
                    Some(mark)
                        if "*_`#^~+<[({'&".contains(mark)
                            || ["...", "--", "->", "=>", "::", "\"`"]
                                .iter()
                                .any(|marks| rest[1..].starts_with(marks)) =>
                    {
                        // A pair of marks is escaped as one.
                        let run = rest[1..]
                            .chars()
                            .take_while(|letter| *letter == mark)
                            .count();
                        (
                            1 + run * mark.len_utf8(),
                            &rest[1..1 + run * mark.len_utf8()],
                        )
                    }
                    Some(letter) if letter.is_ascii_alphabetic() => {
                        let word = &rest[1..];
                        let end = word.find(char::is_whitespace).unwrap_or(word.len());
                        let end = if word[..end].contains([':', '@']) {
                            end
                        } else {
                            0
                        };
                        if end > 0 {
                            (1 + end, &word[..end])
                        } else {
                            (1, "\\")
                        }
                    }
                    _ => (1, "\\"),
                };
                plain.push_str(shown);
                at += taken;
                continue;
            }
            // Marks around text.
            let formatted = match byte {
                b'*' | b'_' | b'`' | b'#' => {
                    let double = &["**", "__", "``", "##"][mark_at(byte)];
                    let single = &double[..1];
                    let new = [STRONG, EMPHASIS, CODE, MARKED][mark_at(byte)];
                    let mut found = None;
                    if rest.starts_with(double) && !endless.contains(double) {
                        match rest[2..].find(double).filter(|end| *end > 0) {
                            Some(end) => {
                                // A third mark belongs to the text inside.
                                let extra = rest[2 + end + 2..].starts_with(single);
                                let end = end + usize::from(extra && rest[2..].starts_with(single));
                                found = Some((2, 2 + end, 4 + end));
                            }
                            None => endless.push(double),
                        }
                    }
                    if found.is_none()
                        && !endless.contains(&single)
                        && !word_before
                        && !matches!(before, Some(';' | '}'))
                        && rest[1..]
                            .chars()
                            .next()
                            .is_some_and(|next| !next.is_whitespace())
                    {
                        match closing(rest, single) {
                            Some(end) => found = Some((1, end, end + 1)),
                            None => endless.push(single),
                        }
                    }
                    found.map(|(start, end, taken)| (start, end, taken, new))
                }
                _ => None,
            };
            if let Some((start, end, taken, new)) = formatted {
                out.push(&plain, look, link.cloned());
                plain.clear();
                self.inline(&rest[start..end], look | new, link, depth + 1, out);
                at += taken;
                continue;
            }
            let mut piece: Option<(usize, Piece)> = None;
            match byte {
                b'+' => {
                    let marks = rest
                        .bytes()
                        .take(3)
                        .take_while(|byte| *byte == b'+')
                        .count();
                    let mark = &"+++"[..marks];
                    if !endless.contains(&mark) {
                        let end = if marks == 1 {
                            if word_before {
                                None
                            } else {
                                closing(rest, mark).map(|end| end - 1)
                            }
                        } else {
                            rest[marks..].find(mark)
                        };
                        match end.filter(|end| *end > 0) {
                            Some(end) => {
                                let shown = &rest[marks..marks + end];
                                piece = Some((end + 2 * marks, Piece::new(shown)));
                            }
                            None if !(marks == 1 && word_before) => {
                                endless.push(["+", "++", "+++"][marks - 1])
                            }
                            None => {}
                        }
                    }
                }
                b'^' | b'~' => {
                    let mark = if byte == b'^' { "^" } else { "~" };
                    if !endless.contains(&mark) {
                        match rest[1..].find(mark) {
                            Some(end)
                                if end > 0 && !rest[1..=end].contains(char::is_whitespace) =>
                            {
                                let inner = &rest[1..=end];
                                let mut held = Pieces::default();
                                self.inline(inner, 0, None, depth + 1, &mut held);
                                let shown: String =
                                    held.done().iter().map(|piece| &*piece.text).collect();
                                piece = Some((end + 2, Piece::new(script(&shown, byte == b'^'))));
                            }
                            Some(_) => {}
                            None => endless.push(mark),
                        }
                    }
                }
                b'"' | b'\'' if rest[1..].starts_with('`') && !word_before => {
                    let (end, open, close) = if byte == b'"' {
                        ("`\"", "\u{201c}", "\u{201d}")
                    } else {
                        ("`'", "\u{2018}", "\u{2019}")
                    };
                    if !endless.contains(&end) {
                        match rest[2..].find(end) {
                            Some(length) if length > 0 => {
                                plain.push_str(open);
                                out.push(&plain, look, link.cloned());
                                plain.clear();
                                self.inline(&rest[2..2 + length], look, link, depth + 1, out);
                                plain.push_str(close);
                                at += length + 4;
                                continue;
                            }
                            Some(_) => {}
                            None => endless.push(end),
                        }
                    }
                }
                b'\''
                    if word_before
                        && rest[1..].starts_with(char::is_alphanumeric)
                        && look & CODE == 0 =>
                {
                    plain.push('\u{2019}');
                    at += 1;
                    continue;
                }
                b'[' if rest.starts_with("[[") => {
                    if let Some(end) = rest.bytes().take(300).position(|byte| byte == b']')
                        && rest[end..].starts_with("]]")
                    {
                        let reference = rest.starts_with("[[[") && rest[end..].starts_with("]]]");
                        let inner = rest[2..end].trim_start_matches('[');
                        let (name, title) = inner.split_once(',').unwrap_or((inner, inner));
                        self.anchors.push(name.trim().into());
                        at += end + if reference { 3 } else { 2 };
                        if reference {
                            plain.push_str(&format!("[{}]", title.trim()));
                        }
                        continue;
                    }
                }
                b'[' => {
                    // Words in brackets before marked text say how it looks.
                    if let Some(end) = rest.bytes().take(100).position(|byte| byte == b']')
                        && rest[end + 1..].starts_with(['#', '*', '_', '`'])
                        && !rest[1..end].contains(['[', '\n'])
                    {
                        let after = &rest[end + 1..];
                        let mark = &after[..1];
                        let double = after[1..].starts_with(mark);
                        let width = if double { 2 } else { 1 };
                        let length = if double {
                            after[2..].find(&after[..2]).map(|at| at + 2)
                        } else if word_before {
                            None
                        } else {
                            closing(after, mark)
                        };
                        let words = &rest[1..end];
                        let role = if words.contains("line-through") {
                            STRUCK
                        } else if words.contains("underline") {
                            UNDERLINED
                        } else {
                            0
                        };
                        let new = match mark {
                            "#" => role,
                            "*" => STRONG | role,
                            "_" => EMPHASIS | role,
                            _ => CODE | role,
                        };
                        if let Some(length) = length.filter(|length| *length > width) {
                            out.push(&plain, look, link.cloned());
                            plain.clear();
                            self.inline(&after[width..length], look | new, link, depth + 1, out);
                            at += end + 1 + length + width;
                            continue;
                        }
                    }
                }
                b'<' if rest.starts_with("<<") && !endless.contains(&">>") => {
                    match rest.find(">>") {
                        Some(end) if end > 2 && !rest[2..].starts_with([' ', '<']) => {
                            let inner = &rest[2..end];
                            let (target, shown) = match inner.split_once(',') {
                                Some((target, shown)) => (target.trim(), shown.trim()),
                                None => (inner.trim(), ""),
                            };
                            let taken = end + 2;
                            self.refer(target, shown, look, depth, &mut plain, out);
                            at += taken;
                            continue;
                        }
                        Some(_) => {}
                        None => endless.push(">>"),
                    }
                }
                b'<' => {
                    if let Some(length) = page::address(&rest[1..])
                        && rest[1 + length..].starts_with('>')
                    {
                        let shown = &rest[1..=length];
                        let link = page_link(shown);
                        piece = Some((length + 2, Piece::new(shown).link(link)));
                    }
                }
                b'&' => {
                    if let Some(end) = rest.bytes().take(12).position(|byte| byte == b';')
                        && let Some(letter) = entity(&rest[1..end])
                    {
                        plain.push(letter);
                        at += end + 1;
                        continue;
                    }
                }
                b'(' if rest.starts_with("((") && !endless.contains(&"))") => match rest.find("))")
                {
                    Some(end) if end > 2 => {
                        // Three brackets are for the index alone.
                        let hidden = rest.starts_with("(((") && rest[end..].starts_with(")))");
                        if hidden {
                            at += end + 3;
                        } else {
                            out.push(&plain, look, link.cloned());
                            plain.clear();
                            self.inline(&rest[2..end], look, link, depth + 1, out);
                            at += end + 2;
                        }
                        continue;
                    }
                    Some(_) => {}
                    None => endless.push("))"),
                },
                _ if byte.is_ascii_alphanumeric() && !word_before => {
                    if let Some(taken) =
                        self.word(rest, look, link, depth, &mut endless, &mut plain, out)
                    {
                        at += taken;
                        continue;
                    }
                }
                _ => {}
            }
            if let Some((taken, piece)) = piece {
                out.push(&plain, look, link.cloned());
                plain.clear();
                let mut piece = piece.look(look);
                piece.link = piece.link.or_else(|| link.cloned());
                out.add(piece);
                at += taken;
                continue;
            }
            if look & CODE == 0
                && let Some((taken, shown)) = replaced(rest, before)
            {
                plain.push_str(shown);
                at += taken;
                continue;
            }
            // Letters go over as words, and marks that open nothing as runs.
            let taken = if byte.is_ascii_alphanumeric() {
                rest.bytes().take_while(u8::is_ascii_alphanumeric).count()
            } else {
                rest.chars().next().map_or(1, char::len_utf8)
            };
            // A footnote, unlike the others, may follow a word at once.
            if let Some(word) = rest[..taken].strip_suffix("footnote")
                && !word.is_empty()
                && rest[taken..].starts_with(':')
            {
                plain.push_str(word);
                at += word.len();
                let rest = &rest[word.len()..];
                let noted = self.word(rest, look, link, depth, &mut endless, &mut plain, out);
                at += noted.unwrap_or_else(|| {
                    plain.push_str("footnote");
                    "footnote".len()
                });
                continue;
            }
            plain.push_str(&rest[..taken]);
            at += taken;
        }
        out.push(&plain, look, link.cloned());
    }

    /// A link to a place, `<<target,shown>>`, which shows the title there if nothing else is said.
    fn refer(
        &mut self,
        target: &str,
        shown: &str,
        look: Look,
        depth: usize,
        plain: &mut String,
        out: &mut Pieces,
    ) {
        out.push(plain, look, None);
        plain.clear();
        let (file, place) = match target.split_once('#') {
            Some((file, place)) => (file, place),
            None if target.ends_with(".adoc") => (target, ""),
            None => ("", target),
        };
        let link = if file.is_empty() {
            let name = match self.names.get(place) {
                Some(name) if !self.titles.contains_key(place) => name,
                _ => place,
            };
            format!("#{name}")
        } else if file.contains('.') {
            file.to_owned()
        } else {
            format!("{file}.adoc")
        };
        let shown = if !shown.is_empty() {
            shown.to_owned()
        } else if let Some(title) = link
            .strip_prefix('#')
            .and_then(|name| self.titles.get(name))
        {
            title.clone()
        } else if file.is_empty() {
            format!("[{place}]")
        } else {
            target.to_owned()
        };
        let shown = self.expand(&shown).into_owned();
        self.inline(&shown, look, Some(&link.into()), depth + 1, out);
    }

    /// Reads an address or a macro that `rest` starts with, and returns how long it is.
    #[expect(clippy::too_many_arguments, reason = "the state of the line it is in")]
    fn word<'t>(
        &mut self,
        rest: &'t str,
        look: Look,
        link: Option<&Arc<str>>,
        depth: usize,
        endless: &mut Vec<&'t str>,
        plain: &mut String,
        out: &mut Pieces,
    ) -> Option<usize> {
        let bytes = rest.as_bytes();
        let end = bytes
            .iter()
            .take(40)
            .take_while(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(byte))
            .count();
        let mut finish = |plain: &mut String, piece: Piece| {
            out.push(plain, look, link.cloned());
            plain.clear();
            let mut piece = piece.look(look);
            piece.link = piece.link.or_else(|| link.cloned());
            out.add(piece);
        };
        if let Some(length) = page::address(rest) {
            let shown = &rest[..length];
            // The text of a link may follow the address, which then goes up to it.
            let web = shown.contains("://") || shown.starts_with("mailto:");
            let to = rest.find(|letter: char| letter.is_whitespace() || "[]<>".contains(letter));
            if web
                && let Some(open) = to.filter(|at| rest[*at..].starts_with('['))
                && let Some(close) = bracketed(&rest[open..])
            {
                let text = link_text(&rest[open + 1..open + close]);
                let address = &rest[..open];
                if text.is_empty() {
                    let shown = address.strip_prefix("mailto:").unwrap_or(address);
                    finish(plain, Piece::new(shown).link(address));
                } else {
                    out.push(plain, look, link.cloned());
                    plain.clear();
                    self.inline(&text, look, Some(&address.into()), depth + 1, out);
                }
                return Some(open + close + 1);
            }
            finish(plain, Piece::new(shown).link(page_link(shown)));
            return Some(length);
        }
        if end == 0 || bytes.get(end) != Some(&b':') || bytes.get(end + 1) == Some(&b':') {
            return None;
        }
        let name = &rest[..end];
        // The caller finds the footnote after the word.
        if name.len() > "footnote".len() && name.ends_with("footnote") {
            return None;
        }
        let after = &rest[end + 1..];
        // `link:++address++[text]` keeps marks in the address from meaning anything.
        let kept = after
            .strip_prefix("++")
            .and_then(|inner| inner.find("++["))
            .map(|length| length + 4);
        let to =
            kept.or_else(|| after.find(|letter: char| letter.is_whitespace() || letter == '['));
        let open = to.filter(|at| after[*at..].starts_with('['));
        let (Some(open), false) = (open, endless.contains(&"]")) else {
            // Names in the Vulkan specification and others like it are written without brackets.
            let kinds = [
                "flink", "slink", "elink", "dlink", "tlink", "reflink", "apiext", "fname", "sname",
                "ename", "dname", "tname", "pname", "ptext", "etext", "ftext", "stext", "basetype",
            ];
            if !kinds.contains(&name) {
                return None;
            }
            let length = after
                .find(|letter: char| !(letter.is_alphanumeric() || letter == '_' || letter == '*'))
                .unwrap_or(after.len());
            if length == 0 {
                return None;
            }
            let shown = &after[..length];
            finish(
                plain,
                Piece::new(shown).look(CODE).link(format!("#{shown}")),
            );
            return Some(end + 1 + length);
        };
        let target = after[..open].trim_matches('+');
        let Some(close) = bracketed(&after[open..]) else {
            endless.push("]");
            return None;
        };
        let inner = after[open + 1..open + close].replace("\\]", "]");
        let taken = end + 1 + open + close + 1;
        match name {
            "link" | "mailto" if !target.is_empty() => {
                let text = link_text(&inner);
                let address = match name {
                    "mailto" => format!("mailto:{target}"),
                    _ => target.replace("%20", " "),
                };
                let shown = if text.is_empty() {
                    target.to_owned()
                } else {
                    text
                };
                out.push(plain, look, link.cloned());
                plain.clear();
                self.inline(&shown, look, Some(&address.into()), depth + 1, out);
            }
            "xref" => self.refer(target, &link_text(&inner), look, depth, plain, out),
            "anchor" => self.anchors.push(target.into()),
            "image" | "icon" => {
                let mut given = Attributes::default();
                given.read(&inner);
                let shown = match given.get("alt") {
                    Some(alt) => alt,
                    None if name == "image" && !given.style().is_empty() => given.style(),
                    None => target,
                };
                if name == "image" {
                    let link = given
                        .get("link")
                        .map_or_else(|| self.picture(target), str::to_owned);
                    finish(plain, Piece::new(shown).link(link));
                } else {
                    finish(plain, Piece::new(format!("[{shown}]")));
                }
            }
            "kbd" | "btn" => {
                let shown = if name == "btn" {
                    format!("[{inner}]")
                } else {
                    inner
                };
                finish(plain, Piece::new(shown).look(CODE));
            }
            "menu" => {
                let mut shown = target.to_owned();
                for part in inner.split('>').filter(|part| !part.trim().is_empty()) {
                    shown.push_str(" \u{203a} ");
                    shown.push_str(part.trim());
                }
                finish(plain, Piece::new(shown).look(STRONG));
            }
            "pass" => {
                if target.contains(['q', 'n']) {
                    out.push(plain, look, link.cloned());
                    plain.clear();
                    self.inline(&inner, look, link, depth + 1, out);
                } else {
                    finish(plain, Piece::new(inner));
                }
            }
            "stem" | "latexmath" | "asciimath" => finish(plain, Piece::new(inner).look(CODE)),
            "footnote" | "footnoteref" => {
                let (id, text) = match name {
                    "footnoteref" => match inner.split_once(',') {
                        Some((id, text)) => (id.trim().to_owned(), text.trim().to_owned()),
                        None => (inner, String::new()),
                    },
                    _ => (target.to_owned(), inner),
                };
                let id = (!id.is_empty()).then_some(id);
                let known = id.as_ref().and_then(|id| {
                    self.footnotes
                        .iter()
                        .position(|(known, _)| known.as_ref() == Some(id))
                });
                let number = match known {
                    Some(at) => at + 1,
                    None => {
                        // Its place is taken before notes in the note take theirs.
                        self.footnotes.push((id, Vec::new()));
                        let at = self.footnotes.len();
                        let mut held = Pieces::default();
                        self.inline(&text, 0, None, depth + 1, &mut held);
                        self.footnotes[at - 1].1 = held.done();
                        at
                    }
                };
                let shown = format!("[{number}]");
                finish(
                    plain,
                    Piece::new(shown).link(format!("#_footnote_{number}")),
                );
            }
            // One not known, such as the links to other manual pages in Git's: its target, and what is in brackets.
            _ if !target.is_empty()
                && name.bytes().all(|byte| byte.is_ascii_lowercase())
                && target
                    .chars()
                    .all(|letter| letter.is_alphanumeric() || "-_./#".contains(letter)) =>
            {
                let shown = if inner.is_empty() {
                    target.to_owned()
                } else if inner.bytes().all(|byte| byte.is_ascii_digit()) {
                    format!("{target}({inner})")
                } else {
                    inner
                };
                finish(plain, Piece::new(shown).look(CODE));
            }
            _ => return None,
        }
        Some(taken)
    }
}

const TONES: [(&str, Tone); 5] = [
    ("NOTE", Tone::Note),
    ("TIP", Tone::Tip),
    ("IMPORTANT", Tone::Note),
    ("WARNING", Tone::Warning),
    ("CAUTION", Tone::Warning),
];

fn tone(style: &str) -> Option<Tone> {
    let found = TONES.iter().find(|(name, _)| *name == style);
    found.map(|(_, tone)| *tone)
}

/// The name, and the text for links to it, in a line `[[name,text]]`.
fn anchor(line: &str) -> Option<(&str, Option<&str>)> {
    let inner = line.strip_prefix("[[")?.strip_suffix("]]")?;
    if inner.contains(['[', ']']) || inner.is_empty() {
        return None;
    }
    Some(match inner.split_once(',') {
        Some((name, text)) => (name.trim(), Some(text.trim())),
        None => (inner, None),
    })
}

/// How many lines there are before the line `end`, and with it.
fn fenced(lines: &[&str], end: &str) -> (usize, usize) {
    let end = if end.starts_with("```") { "```" } else { end };
    match lines.iter().position(|line| *line == end) {
        Some(at) => (at, at + 1),
        None => (lines.len(), lines.len()),
    }
}

/// The line as it was in the file, where one that stands for a missing file has a mark.
fn shown(line: &str) -> &str {
    line.strip_prefix(MISSING).unwrap_or(line)
}

fn after_blanks(lines: &[&str], mut at: usize) -> usize {
    while lines
        .get(at)
        .is_some_and(|line| line.is_empty() || is_comment(line))
    {
        at += 1;
    }
    at
}

/// The lines of an included file that `lines` and `tags` choose.
fn chosen(text: &str, given: &Attributes) -> String {
    let tags: Option<Vec<&str>> = given
        .get("tags")
        .or_else(|| given.get("tag"))
        .map(|tags| tags.split([',', ';']).map(str::trim).collect());
    let ranges: Option<Vec<(usize, usize)>> = given.get("lines").map(|lines| {
        let ranges = lines.split([',', ';']).filter_map(|range| {
            let (from, to) = range.split_once("..").unwrap_or((range, range));
            let from = from.trim().parse().ok()?;
            Some((from, to.trim().parse().unwrap_or(usize::MAX)))
        });
        ranges.take(100).collect()
    });
    let mut open: Vec<&str> = Vec::new();
    let mut out = String::with_capacity(text.len());
    for (number, line) in (1..).zip(text.lines()) {
        let tag = |kind: &str| {
            let at = line.find(kind)? + kind.len();
            let end = line[at..].find("[]")?;
            Some(&line[at..at + end])
        };
        if let Some(name) = tag("end::") {
            open.retain(|known| *known != name);
            continue;
        }
        if let Some(name) = tag("tag::") {
            if open.len() < 100 {
                open.push(name);
            }
            continue;
        }
        let in_tags = tags.as_ref().is_none_or(|tags| {
            tags.iter()
                .any(|tag| matches!(*tag, "*" | "**") || open.contains(tag))
        });
        let in_ranges = ranges.as_ref().is_none_or(|ranges| {
            ranges
                .iter()
                .any(|(from, to)| (*from..=*to).contains(&number))
        });
        if in_tags && in_ranges {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// The numbers in code that a list under it explains, `<1>`, set apart from the code.
fn callouts(line: &str) -> Cow<'_, str> {
    let mut rest = line.trim_end();
    let mut numbers = Vec::new();
    while let Some(inner) = rest.strip_suffix('>')
        && let Some(open) = inner.rfind('<')
        && (inner[open + 1..].parse::<u32>().is_ok() || &inner[open + 1..] == ".")
        && (open == 0 || inner[..open].ends_with([' ', '>']))
    {
        numbers.push(&inner[open + 1..]);
        rest = inner[..open].trim_end();
    }
    if numbers.is_empty() {
        return Cow::Borrowed(line);
    }
    for comment in ["//", "#", "--", ";;"] {
        rest = rest.strip_suffix(comment).unwrap_or(rest).trim_end();
    }
    let mut out = rest.to_owned();
    for number in numbers.iter().rev() {
        out.push_str(&format!("  ({number})"));
    }
    Cow::Owned(out)
}

/// A column as `cols` describes it.
#[derive(Debug, Clone)]
struct Spec {
    align: Align,
    share: f32,
    style: Option<char>,
}

fn specs(cols: &str) -> Vec<Spec> {
    let mut out = Vec::new();
    if cols.trim().is_empty() {
        return out;
    }
    let separator = if cols.contains(';') { ';' } else { ',' };
    for part in cols.split(separator) {
        let part = part.trim();
        let (repeat, part) = match part.split_once('*') {
            Some((repeat, part)) => (repeat.trim().parse().unwrap_or(1), part),
            None => (1, part),
        };
        let digits: String = part
            .chars()
            .filter(|letter| letter.is_ascii_digit())
            .take(6)
            .collect();
        let spec = Spec {
            align: aligned(part),
            share: digits.parse::<f32>().unwrap_or(1.0).max(1.0),
            style: part.chars().next_back().filter(char::is_ascii_lowercase),
        };
        for _ in 0..repeat.min(page::MOST_COLUMNS - out.len()) {
            out.push(spec.clone());
        }
    }
    out
}

/// The alignment across that a specification asks for; one after a dot is up and down.
fn aligned(spec: &str) -> Align {
    let mut before = ' ';
    for letter in spec.chars() {
        if before != '.' {
            match letter {
                '^' => return Align::Center,
                '>' => return Align::Right,
                _ => {}
            }
        }
        before = letter;
    }
    Align::Left
}

/// A table's cell as it is written.
#[derive(Debug, Clone, Default)]
struct Written {
    text: String,
    span: usize,
    down: usize,
    style: Option<char>,
}

/// What stands before a cell's separator, such as `2+^.>s`, and how often the cell is repeated.
fn cell_spec(text: &str) -> Option<(Written, usize)> {
    let digits = text
        .bytes()
        .take_while(|byte| byte.is_ascii_digit() || *byte == b'.')
        .count();
    let mut cell = Written::default();
    let mut repeat = 1;
    let mut rest = text;
    if digits > 0 && text[digits..].starts_with(['+', '*']) {
        let (across, down) = text[..digits]
            .split_once('.')
            .unwrap_or((&text[..digits], ""));
        if text[digits..].starts_with('*') {
            repeat = across.parse::<usize>().ok()?.min(page::MOST_COLUMNS);
        } else {
            cell.span = if across.is_empty() {
                1
            } else {
                across.parse().ok()?
            };
            cell.down = if down.is_empty() {
                1
            } else {
                down.parse().ok()?
            };
        }
        rest = &text[digits + 1..];
    }
    let aligns = rest
        .bytes()
        .take_while(|byte| b"<^>.".contains(byte))
        .count();
    let style = &rest[aligns..];
    let mut letters = style.chars();
    cell.style = letters.next();
    let valid = aligns <= 3
        && letters.next().is_none()
        && cell.style.is_none_or(|style| "adehlmsv".contains(style));
    valid.then_some((cell, repeat))
}

fn mark_at(byte: u8) -> usize {
    match byte {
        b'*' => 0,
        b'_' => 1,
        b'`' => 2,
        _ => 3,
    }
}

/// Where the text after the `mark` that `text` starts with ends in another, which no letter may follow.
fn closing(text: &str, mark: &str) -> Option<usize> {
    let mut from = 1;
    loop {
        let at = from + text.get(from..)?.find(mark)?;
        let before = text[..at].chars().next_back();
        let after = text[at + 1..].chars().next();
        if at > 1
            && before.is_some_and(|before| !before.is_whitespace() && before != '\\')
            && after.is_none_or(|after| !after.is_alphanumeric() && after != '_')
        {
            return Some(at);
        }
        from = at + 1;
    }
}

/// Where the bracket that `text` starts with closes, past others opened in it.
fn bracketed(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut escaped = false;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

/// What a link shows, from what is in its brackets.
fn link_text(inner: &str) -> String {
    let text = if inner.contains('=') {
        let given = Attributes {
            positional: listed(inner)
                .into_iter()
                .filter(|(name, _)| name.is_none())
                .map(|(_, value)| value)
                .collect(),
            ..Attributes::default()
        };
        given.style().to_owned()
    } else {
        let quoted = inner
            .strip_prefix('"')
            .and_then(|inner| inner.strip_suffix('"'));
        quoted.unwrap_or(inner).to_owned()
    };
    text.trim_end_matches('^').trim().to_owned()
}

/// The address a bare address links to.
fn page_link(shown: &str) -> String {
    if shown.contains(':') {
        shown.to_owned()
    } else {
        format!("mailto:{shown}")
    }
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(digits) => u32::from_str_radix(digits, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).filter(|letter| !letter.is_control());
    }
    // The letters of Latin 1 from its 192nd character on.
    const LETTERS: &str = "Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave \
         Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc Uuml Yacute \
         THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc euml igrave iacute icirc \
         iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave uacute ucirc uuml yacute thorn yuml";
    if let Some(at) = LETTERS.split(' ').position(|letter| letter == name) {
        return char::from_u32(192 + at as u32);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '\u{2026}',
        "larr" => '\u{2190}',
        "rarr" => '\u{2192}',
        "deg" => '\u{b0}',
        "euro" => '\u{20ac}',
        _ => return None,
    })
}

/// Characters written with others, as Asciidoctor puts them in.
fn replaced(rest: &str, before: Option<char>) -> Option<(usize, &'static str)> {
    let word = |letter: Option<char>| letter.is_some_and(char::is_alphanumeric);
    match rest.as_bytes()[0] {
        b'(' => [("(C)", "\u{a9}"), ("(R)", "\u{ae}"), ("(TM)", "\u{2122}")]
            .iter()
            .find(|(written, _)| rest.starts_with(written))
            .map(|(written, shown)| (written.len(), *shown)),
        b'-' if rest.starts_with("--") && !rest[2..].starts_with('-') => {
            let after = rest[2..].chars().next();
            if word(before) && word(after) {
                return Some((2, "\u{2014}"));
            }
            let blank =
                |letter: Option<char>| letter.is_none_or(|letter| letter == ' ' || letter == '\n');
            (blank(before) && blank(after)).then_some((2, "\u{2014}"))
        }
        b'-' if rest.starts_with("->") => Some((2, "\u{2192}")),
        b'=' if rest.starts_with("=>") => Some((2, "\u{21d2}")),
        b'<' if rest.starts_with("<-") => Some((2, "\u{2190}")),
        b'<' if rest.starts_with("<=") => Some((2, "\u{21d0}")),
        b'.' if rest.starts_with("...") => Some((3, "\u{2026}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::page::outline_of as shown;
    use super::*;

    fn read(text: &str) -> String {
        shown(&parse(text, Path::new("test.adoc")).items)
    }

    #[test]
    fn reads_the_header_and_sections() {
        let text = "// comment\n= Title\nAda Writer <a@b.org>\n:v: 2\n\nIntro {v} by {author}.\n\n== Part\n\nSub\n~~~\nx";
        assert_eq!(
            read(text),
            "h1 Title\ncap Ada Writer [a@b.org](mailto:a@b.org)\np Intro 2 by Ada Writer.\nh2 Part\nh3 Sub\np x"
        );
    }

    #[test]
    fn formats_text() {
        for (written, expected) in [
            ("*a* _b_ `c` **d**e", "*a* /b/ `c` *d*e"),
            ("*_a_ b*", "/*a*/* b*"),
            ("snake_case_name 2*3*4", "snake_case_name 2*3*4"),
            ("H~2~O x^2^", "H\u{2082}O x\u{b2}"),
            ("+*a*+ `+{x}+` \\*b*", "*a* `{x}` *b*"),
            (
                "\"`q`\" it's a--b ...",
                "\u{201c}q\u{201d} it\u{2019}s a\u{2014}b \u{2026}",
            ),
            ("[.line-through]#old# #new#", "~old~ #new#"),
            (
                "https://a.b[A _b_^], <http://c.d>.",
                "[A ](https://a.b)[/b/](https://a.b), [http://c.d](http://c.d).",
            ),
            (
                "link:a.txt[A,window=_blank] kbd:[Ctrl+T]",
                "[A](a.txt) `Ctrl+T`",
            ),
            ("linkgit:git-add[1] {none}", "`git-add(1)` {none}"),
        ] {
            assert_eq!(read(written), format!("p {expected}"), "{written}");
        }
    }

    #[test]
    fn links_show_the_titles_they_lead_to() {
        assert_eq!(
            read("<<one>> <<Second Part>> <<gone,x>>\n\n[[one]]\n== First\n\n== Second Part"),
            "p [First](#one) [Second Part](#_second_part) x\nh2 First\nh2 Second Part"
        );
    }

    #[test]
    fn lists_nest_and_go_on() {
        assert_eq!(
            read("* a\nmore\n** b\n+\nwith b\n\n+\nwith a\n* [x] c\n\n\n. one\n.. two\n"),
            "ul[p a more;ul[p b;p with b];p with a][[x] p c;ol1[p one;ol[a. p two]]]"
        );
        assert_eq!(
            read("a:: x\nb::\nc::\n  y\n\n  lit\n"),
            "dl{*a*: p x|*b*, *c*: p y;code lit}"
        );
    }

    #[test]
    fn blocks_hold_blocks() {
        let text = "[NOTE]\n====\na\n\n----\nx <1>\n----\n<1> y\n====\n\n[quote, Me]\nwords\n\n.T\n[source,rust]\nfn\n\nTIP: do";
        assert_eq!(
            read(text),
            "note[p *Note*;p a;code x  (1);ol[(1) p y]]\nquote[p words;cap \u{2014} Me]\ncap *T*\ncode:rust fn\nnote[p *Tip*;p do]"
        );
    }

    #[test]
    fn tables_follow_their_specifications() {
        let text = "[cols=\"1,2a\"]\n|===\n|A |B\n\n.2+|x\n|* y\n\n|z \\| w\n2+|both\n|===";
        assert_eq!(
            read(text),
            "table\n # *A* | *B*\n x | ul[p y]\n  | z | w\n both<2>"
        );
        assert_eq!(
            read(",===\na,\"b,c\"\n1,2\n,==="),
            "table\n a | b,c\n 1 | 2"
        );
    }

    #[test]
    fn conditions_choose_the_lines() {
        let text = ":a:\nifdef::a[]\none\nifndef::b,a[]\ntwo\nendif::[]\nendif::a[]\n\nifdef::b[three]\nifeval::[\"{a}\" == \"\"]\nfour\nendif::[]";
        assert_eq!(read(text), "p one\np four");
    }

    #[test]
    fn missing_includes_are_named() {
        assert_eq!(
            read("a\n\ninclude::../b.adoc[]\n"),
            "p a\ncap `include::../b.adoc[]`"
        );
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("b.adoc"), "== B\n\ninclude::b.adoc[]\n").unwrap();
        let page = parse(
            "include::b.adoc[leveloffset=1]",
            &folder.path().join("a.adoc"),
        );
        assert_eq!(shown(&page.items).matches("h3 B").count(), INCLUDES);
    }

    #[test]
    fn footnotes_come_last() {
        assert_eq!(
            read("a footnote:x[See https://a.b[it].] bfootnote:x[]"),
            "p a [[1]](#_footnote_1) b[[1]](#_footnote_1)\nhr\nol[[1] p See [it](https://a.b).]"
        );
    }

    #[test]
    fn any_text_is_read() {
        let text = "= T\nMe\n:x: {y}\\\n\n[#i.r%o,a=\"b\"]\n.t\n* a *b* `c`\n+\n--\n|===\n|a 2+|é\n|===\n--\n. d <<i,j>>\nk:: l\n\n[verse]\n\
                    __x__ footnote:[y]\n\nimage::é.png[a]\n\n----\nz <1>\n----\n<1> q\n\nifdef::x[]\nw\n";
        page::mangled(text, |text| {
            parse(text, Path::new("a.adoc"));
        });
        for piece in ["* ", "====\n", "a:: ", "[a]\n", "|===\n", "--\n", "+\n"] {
            parse(&piece.repeat(20_000), Path::new("a.adoc"));
        }
        let fences: String = (4..2000)
            .map(|width| format!("{}\n", "=".repeat(width)))
            .collect();
        parse(&fences, Path::new("a.adoc"));
        for piece in [
            "*a ", "_a", "`a ", "<<a ", "a:b[ ", "((a ", "[a]#", "+a ", "^a", "{x} ", "\"`a ",
            "**a*",
        ] {
            parse(&piece.repeat(50_000), Path::new("a.adoc"));
        }
        // Attributes made of each other would grow without end.
        let grown: String = (0..60)
            .map(|at| format!(":a{}: {{a{at}}}{{a{at}}}\n", at + 1))
            .collect();
        parse(
            &format!(":a0: xxxxxxxx\n{grown}\n{}", "{a60}".repeat(5000)),
            Path::new("a.adoc"),
        );
        parse(
            &format!("|===\n{}\n|===", "999999*|x ".repeat(1000)),
            Path::new("a.adoc"),
        );
    }
}
