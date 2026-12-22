//! reStructuredText read into the blocks the window draws, by the rules of the docutils specification, with the
//! directives and roles that Sphinx adds. docutils' tests and rust-rst (MIT or Apache-2.0) showed the corner cases.
//!
//! Nothing here fails: what is not understood shows as it is written.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use super::page::{
    self, Align, Bullet, CODE, Cell, Column, DEEPEST, Definition, EMPHASIS, Item, Look, Page,
    Piece, Pieces, Row, STRONG, Text, Tone, script, slug,
};

/// Files included in files, no deeper than this.
const INCLUDES: usize = 8;
/// How much text includes and substitutions may add to a document.
const ADDED: usize = 8 * 1024 * 1024;
/// The largest table drawn as a table, in characters.
const LARGEST_GRID: usize = 4_000_000;

pub fn parse(text: &str, path: &Path) -> Page {
    let mut reader = Reader {
        folder: path.parent().unwrap_or(Path::new("")).to_owned(),
        ..Reader::default()
    };
    let text = expanded(text);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    reader.look_ahead(&lines);
    let items = reader.blocks(&lines, 0);
    Page::linked(items, slug)
}

/// The text with its tabs as spaces to every eighth column, as the indents are counted.
fn expanded(text: &str) -> Cow<'_, str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !text.contains(['\t', '\u{b}', '\u{c}']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut column = 0;
    for character in text.chars() {
        match character {
            '\t' => {
                let width = 8 - column % 8;
                out.extend(std::iter::repeat_n(' ', width));
                column += width;
            }
            '\u{b}' | '\u{c}' => {
                out.push(' ');
                column += 1;
            }
            '\n' => {
                out.push('\n');
                column = 0;
            }
            other => {
                out.push(other);
                column += 1;
            }
        }
    }
    Cow::Owned(out)
}

/// What a name stands for.
#[derive(Debug, Clone)]
enum Target {
    /// An address, or `#name` for a place in the document.
    Address(String),
    /// Another name.
    Name(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Arabic,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
}

/// How a numbered item is marked: `(a)`, `a)` or `a.`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marks {
    Parens,
    Paren,
    Period,
}

#[derive(Default)]
struct Reader {
    folder: PathBuf,
    including: usize,
    added: usize,
    targets: HashMap<String, Target>,
    /// Targets without a name, in order, and how many references took one.
    anonymous: Vec<String>,
    anonymous_used: usize,
    /// The titles of the sections labels stand before.
    titles: HashMap<String, String>,
    substitutions: HashMap<String, Piece>,
    /// Custom roles, and the role each is based on.
    roles: HashMap<String, String>,
    default_role: Option<String>,
    language: Option<String>,
    /// The underlines of the section levels so far, and whether each has a line above too.
    levels: Vec<(char, bool)>,
    /// Names for the next text.
    anchors: Vec<Box<str>>,
    /// The numbers automatic footnotes have, in order: with their names, for references and for the notes.
    numbered: Vec<(Option<String>, u32)>,
    references: VecDeque<u32>,
    notes: VecDeque<u32>,
    symbols: (usize, usize),
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

/// The lines from the start of `lines` that are blank or indented by at least `least`, without blank ones at the end.
fn indented(lines: &[&str], least: usize) -> usize {
    let mut end = 0;
    for (index, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        if indent_of(line) < least {
            break;
        }
        end = index + 1;
    }
    end
}

/// `lines` without the indent they share.
fn dedented<'a>(lines: &[&'a str]) -> Vec<&'a str> {
    let least = lines
        .iter()
        .filter(|line| !line.is_empty())
        .map(|line| indent_of(line))
        .min()
        .unwrap_or(0);
    cut(lines, least)
}

fn cut<'a>(lines: &[&'a str], indent: usize) -> Vec<&'a str> {
    lines
        .iter()
        .map(|line| line.get(indent.min(indent_of(line))..).unwrap_or(""))
        .collect()
}

fn trimmed<'l, 'a>(mut lines: &'l [&'a str]) -> &'l [&'a str] {
    while let [first, rest @ ..] = lines
        && first.is_empty()
    {
        lines = rest;
    }
    while let [rest @ .., last] = lines
        && last.is_empty()
    {
        lines = rest;
    }
    lines
}

/// The character `line` repeats, if it is punctuation and nothing else.
fn adornment(line: &str) -> Option<char> {
    let first = line.chars().next()?;
    (first.is_ascii_punctuation() && line.chars().all(|character| character == first))
        .then_some(first)
}

fn width(line: &str) -> usize {
    line.chars().count()
}

/// Whether `under` is the underline of the title `title`.
fn underlines(title: &str, under: &str) -> bool {
    adornment(under).is_some()
        && !title.is_empty()
        && !title.starts_with(' ')
        && under.len() >= width(title).min(4)
        && !(under.len() < 4 && matches!(under, "::" | ".." | "--" | "..."))
}

/// The marker of a bulleted item at the start of `line`, with the width to its text.
fn bullet(line: &str) -> Option<(char, usize)> {
    let marker = line.chars().next()?;
    if !matches!(
        marker,
        '*' | '+' | '-' | '\u{2022}' | '\u{2023}' | '\u{2043}'
    ) {
        return None;
    }
    let rest = &line[marker.len_utf8()..];
    if rest.is_empty() {
        return Some((marker, marker.len_utf8() + 1));
    }
    let spaces = indent_of(rest);
    (spaces > 0).then_some((marker, marker.len_utf8() + spaces))
}

fn roman(text: &str) -> Option<u32> {
    let digit = |letter: u8| {
        Some(match letter.to_ascii_lowercase() {
            b'i' => 1,
            b'v' => 5,
            b'x' => 10,
            b'l' => 50,
            b'c' => 100,
            b'd' => 500,
            b'm' => 1000,
            _ => return None,
        })
    };
    if text.is_empty() || text.len() > 15 {
        return None;
    }
    let digits: Vec<u32> = text.bytes().map(digit).collect::<Option<_>>()?;
    let mut total = 0;
    for (index, digit) in digits.iter().enumerate() {
        if digits.get(index + 1).is_some_and(|next| next > digit) {
            total -= *digit as i64;
        } else {
            total += *digit as i64;
        }
    }
    let total = u32::try_from(total).ok()?;
    // Only numbers written the one right way are numbers, and not words like "mix".
    (to_roman(total) == text.to_ascii_lowercase()).then_some(total)
}

pub fn to_roman(mut number: u32) -> String {
    const PARTS: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    number = number.min(4999);
    for (value, letters) in PARTS {
        while number >= value {
            out.push_str(letters);
            number -= value;
        }
    }
    out
}

/// The number at the start of a numbered item.
#[derive(Debug, Clone, Copy)]
struct Number {
    marks: Marks,
    /// None for `#`, which goes on from the last.
    value: Option<(Style, u32)>,
    /// It could be a Roman number or a letter.
    letter: Option<(Style, u32)>,
    width: usize,
}

fn number(line: &str) -> Option<Number> {
    let (open, rest) = match line.strip_prefix('(') {
        Some(rest) => (true, rest),
        None => (false, line),
    };
    let end =
        rest.find(|character: char| !character.is_ascii_alphanumeric() && character != '#')?;
    let label = &rest[..end];
    let marks = match (open, rest.as_bytes()[end]) {
        (true, b')') => Marks::Parens,
        (false, b')') => Marks::Paren,
        (false, b'.') => Marks::Period,
        _ => return None,
    };
    let after = &rest[end + 1..];
    let spaces = indent_of(after);
    if !after.is_empty() && spaces == 0 {
        return None;
    }
    let width = usize::from(open) + end + 1 + spaces.max(1);
    let mut letter = None;
    let value = if label == "#" {
        None
    } else if label.bytes().all(|byte| byte.is_ascii_digit()) {
        Some((Style::Arabic, label.parse().ok()?))
    } else {
        let upper = label.bytes().all(|byte| byte.is_ascii_uppercase());
        if !upper && !label.bytes().all(|byte| byte.is_ascii_lowercase()) {
            return None;
        }
        if let [only] = label.as_bytes() {
            let place = u32::from(only.to_ascii_lowercase() - b'a') + 1;
            letter = Some(if upper {
                (Style::UpperAlpha, place)
            } else {
                (Style::LowerAlpha, place)
            });
        }
        let roman = roman(label).map(|value| {
            if upper {
                (Style::UpperRoman, value)
            } else {
                (Style::LowerRoman, value)
            }
        });
        // One letter begins a Roman list only as an I.
        Some(match (roman, letter) {
            (Some(roman), Some(letter)) if roman.1 != 1 => letter,
            (Some(roman), _) => roman,
            (None, letter) => letter?,
        })
    };
    Some(Number {
        marks,
        value,
        letter,
        width,
    })
}

fn label(style: Style, value: u32, marks: Marks) -> String {
    let text = match style {
        Style::Arabic => value.to_string(),
        Style::LowerAlpha | Style::UpperAlpha => {
            let letter = char::from(b'a' + (value.saturating_sub(1) % 26) as u8);
            letter.to_string()
        }
        Style::LowerRoman | Style::UpperRoman => to_roman(value),
    };
    let text = match style {
        Style::UpperAlpha | Style::UpperRoman => text.to_uppercase(),
        _ => text,
    };
    match marks {
        Marks::Parens => format!("({text})"),
        Marks::Paren => format!("{text})"),
        Marks::Period => format!("{text}."),
    }
}

/// The name and the rest of a line that starts a field, as in `:Author: Somebody`.
fn field(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix(':')?;
    if rest.starts_with([' ', ':']) {
        return None;
    }
    let mut from = 0;
    loop {
        let at = from + rest.get(from..)?.find(':')?;
        let after = &rest[at + 1..];
        if (after.is_empty() || after.starts_with(' ')) && !rest[..at].ends_with('\\') {
            return Some((&rest[..at], after.trim_start()));
        }
        // A role, not a field.
        if after.starts_with('`') {
            return None;
        }
        from = at + 1;
    }
}

/// The options and the description of a line that starts an entry of an option list.
fn option(line: &str) -> Option<(&str, &str)> {
    let (options, description) = match line.find("  ") {
        Some(at) => (&line[..at], line[at..].trim_start()),
        None => (line, ""),
    };
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'?';
    let valid = options.split(", ").all(|option| {
        let mut words = option.split([' ', '=']);
        let name = words.next().unwrap_or("");
        let one = |byte: Option<&u8>| byte.is_some_and(|byte| plain(*byte));
        let bytes = name.as_bytes();
        let named = match bytes {
            [b'-', b'-', rest @ ..] => {
                one(rest.first()) && rest.iter().all(|byte| plain(*byte) || b"-_".contains(byte))
            }
            [b'-', rest @ ..] => one(rest.first()) && rest.iter().all(|byte| plain(*byte)),
            [b'/', rest @ ..] => rest.len() <= 2 && one(rest.first()),
            _ => false,
        };
        let argument = words.next();
        named
            && words.next().is_none()
            && argument.is_none_or(|word| {
                word.starts_with(|first: char| first.is_ascii_alphabetic() || first == '<')
            })
    });
    valid.then_some((options, description))
}

fn is_grid_border(line: &str) -> bool {
    line.len() >= 3
        && line.starts_with('+')
        && line.ends_with('+')
        && line.bytes().all(|byte| b"+-=".contains(&byte))
}

fn is_simple_border(line: &str) -> bool {
    line.starts_with('=') && line.contains(" =") && line.bytes().all(|byte| b"= ".contains(&byte))
}

/// A name as references and targets compare it.
fn normal(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase().replace('\\', "")
}

/// What an explicit markup block starting `.. name:: rest` gives, if it is a directive.
fn directive(text: &str) -> Option<(&str, &str)> {
    let at = text.find("::")?;
    let name = text[..at].trim_end();
    let valid = !name.is_empty()
        && name.starts_with(|first: char| first.is_alphanumeric())
        && name
            .chars()
            .all(|character| character.is_alphanumeric() || "-_+.:".contains(character));
    let after = &text[at + 2..];
    (valid && (after.is_empty() || after.starts_with(' '))).then_some((name, after.trim()))
}

/// The name and the address of a target written `_name: address`.
fn target(text: &str) -> Option<(String, &str)> {
    let rest = text.strip_prefix('_')?;
    if let Some(rest) = rest.strip_prefix('`') {
        let end = rest.find("`:")?;
        return Some((normal(&rest[..end]), rest[end + 2..].trim()));
    }
    let mut from = 0;
    loop {
        let at = from + rest.get(from..)?.find(':')?;
        let after = &rest[at + 1..];
        if !rest[..at].ends_with('\\') && (after.is_empty() || after.starts_with(' ')) {
            return Some((normal(&rest[..at]), after.trim()));
        }
        from = at + 1;
    }
}

/// What an address in a target or a reference points to: it may be a name with `_` after it.
fn pointed(address: &str) -> Target {
    let joined: String = address.split_whitespace().collect();
    if let Some(name) = address.trim().strip_suffix('_')
        && !name.ends_with(['\\', '_'])
        && !address.contains("://")
    {
        return Target::Name(normal(name.trim_matches('`')));
    }
    Target::Address(joined.replace("\\", ""))
}

struct Directive<'a> {
    name: String,
    /// What follows the name, over as many lines as it takes.
    arguments: Vec<&'a str>,
    options: Vec<(&'a str, String)>,
    content: Vec<&'a str>,
}

impl Directive<'_> {
    fn option(&self, name: &str) -> Option<&str> {
        let found = self.options.iter().find(|(option, _)| *option == name);
        found.map(|(_, value)| value.as_str())
    }

    fn argument(&self) -> String {
        self.arguments.join(" ").trim().to_owned()
    }

    /// The arguments and content as one, for directives that take either.
    fn all(&self) -> Vec<&str> {
        let mut all = self.arguments.clone();
        if !all.is_empty() && !self.content.is_empty() {
            all.push("");
        }
        all.extend(&self.content);
        all
    }
}

/// Splits the lines of a directive after its name.
fn split<'a>(name: &str, first: &'a str, body: &[&'a str]) -> Directive<'a> {
    let mut arguments: Vec<&str> = Vec::new();
    if !first.is_empty() {
        arguments.push(first);
    }
    let mut options: Vec<(&str, String)> = Vec::new();
    let mut at = 0;
    while let Some(line) = body.get(at)
        && !line.is_empty()
    {
        match field(line) {
            Some((name, value)) => options.push((name, value.to_owned())),
            None if options.is_empty() => arguments.push(line.trim_start()),
            None => {
                if let Some((_, value)) = options.last_mut() {
                    value.push(' ');
                    value.push_str(line.trim());
                }
            }
        }
        at += 1;
    }
    Directive {
        name: name.to_lowercase(),
        arguments,
        options,
        content: trimmed(&body[at..]).to_vec(),
    }
}

/// Lines of code as a block.
fn code<'a>(language: Option<&str>, lines: impl IntoIterator<Item = &'a str>) -> Item {
    Item::CodeBlock {
        language: language
            .filter(|language| !matches!(*language, "" | "none" | "text"))
            .map(Into::into),
        lines: lines.into_iter().map(Text::plain).collect(),
    }
}

impl Reader {
    /// Notes the names that text may use before they are given a meaning.
    fn look_ahead(&mut self, lines: &[&str]) {
        let mut labels: Vec<String> = Vec::new();
        let mut taken = HashSet::new();
        let mut automatic: Vec<Option<String>> = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let text = line.trim_start();
            let below = |at: usize| lines.get(at).copied().unwrap_or("");
            if let Some(address) = text.strip_prefix("__ ") {
                self.anonymous.push(address.trim().to_owned());
                continue;
            }
            let Some(explicit) = text.strip_prefix(".. ").map(str::trim_start) else {
                if text.is_empty() || labels.is_empty() {
                    continue;
                }
                let title = if underlines(line, below(index + 1)) {
                    Some(*line)
                } else {
                    // The title may have a line over it as well.
                    (adornment(line).is_some() && adornment(below(index + 2)).is_some())
                        .then(|| below(index + 1).trim())
                };
                for label in labels.drain(..) {
                    if let Some(title) = title {
                        self.titles.insert(label, title.to_owned());
                    }
                }
                continue;
            };
            if let Some(address) = explicit.strip_prefix("__:") {
                self.anonymous.push(address.trim().to_owned());
            } else if let Some((name, address)) = target(explicit) {
                let mut address = address.to_owned();
                // An address may go on over more lines.
                let indent = indent_of(line);
                for more in lines[index + 1..].iter().take(20) {
                    if more.is_empty() || indent_of(more) <= indent {
                        break;
                    }
                    address.push(' ');
                    address.push_str(more.trim());
                }
                if address.is_empty() {
                    labels.push(name);
                } else {
                    self.targets.insert(name, pointed(&address));
                }
            } else if let Some(rest) = explicit.strip_prefix('[')
                && let Some(end) = rest.find(']')
            {
                match rest[..end].strip_prefix('#') {
                    Some(name) => {
                        automatic.push((!name.is_empty()).then(|| normal(name)));
                    }
                    None => {
                        if let Ok(number) = rest[..end].parse::<u32>() {
                            taken.insert(number);
                        }
                    }
                }
            } else if let Some(rest) = explicit.strip_prefix('|')
                && let Some(end) = rest.find("| ")
                && let Some((kind, value)) = directive(rest[end + 2..].trim_start())
            {
                let mut value = value.to_owned();
                let mut options = HashMap::new();
                let indent = indent_of(line);
                for more in lines[index + 1..].iter().take(50) {
                    if more.is_empty() || indent_of(more) <= indent {
                        break;
                    }
                    match field(more.trim()) {
                        Some((name, given)) => {
                            options.insert(name.to_owned(), given.to_owned());
                        }
                        None => {
                            value.push(' ');
                            value.push_str(more.trim());
                        }
                    }
                }
                self.substitute(&rest[..end], kind, &value, &options);
            }
        }
        let mut next = 1;
        for name in automatic {
            while taken.contains(&next) {
                next += 1;
            }
            self.notes.push_back(next);
            if name.is_none() {
                self.references.push_back(next);
            }
            self.numbered.push((name, next));
            next += 1;
        }
    }

    fn substitute(
        &mut self,
        name: &str,
        kind: &str,
        value: &str,
        options: &HashMap<String, String>,
    ) {
        let piece = match kind {
            // A picture can't sit in a line, so its description does, going to where the picture would.
            "image" => {
                let shown = options.get("alt").map_or(name, String::as_str);
                let goes = options.get("target").map_or(value, String::as_str);
                Piece::new(shown).link(goes.trim())
            }
            "unicode" => Piece::new(unicode(value)),
            "date" => Piece::new(name),
            _ => {
                let pieces = self.inline(value, 0);
                match <[Piece; 1]>::try_from(pieces) {
                    Ok([piece]) => piece,
                    Err(pieces) => {
                        let text: String = pieces.iter().map(|piece| &*piece.text).collect();
                        Piece::new(text)
                    }
                }
            }
        };
        self.substitutions.insert(normal(name), piece);
    }

    fn text(&mut self, pieces: Vec<Piece>) -> Text {
        Text {
            anchors: (!self.anchors.is_empty())
                .then(|| std::mem::take(&mut self.anchors).into_boxed_slice()),
            ..Text::new(pieces)
        }
    }

    fn inline_text(&mut self, text: &str, look: Look) -> Text {
        let pieces = self.inline(text, look);
        self.text(pieces)
    }

    fn anchor(&mut self, name: &str) {
        let name = slug(&normal(name));
        if !name.is_empty() {
            self.anchors.push(name.into());
        }
    }

    fn blocks(&mut self, lines: &[&str], depth: usize) -> Vec<Item> {
        if depth >= DEEPEST {
            let lines = trimmed(lines);
            return if lines.is_empty() {
                Vec::new()
            } else {
                vec![code(None, lines.iter().copied())]
            };
        }
        let mut items = Vec::new();
        let mut at = 0;
        while at < lines.len() {
            if lines[at].is_empty() {
                at += 1;
                continue;
            }
            let apart = at == 0
                || lines[at - 1].is_empty()
                || matches!(items.last(), Some(Item::Heading(..)));
            let taken = self.block(&lines[at..], apart, depth, &mut items);
            at += taken.max(1);
        }
        items
    }

    /// Reads the block `lines` starts with, and returns how many lines it took.
    fn block(
        &mut self,
        lines: &[&str],
        after_blank: bool,
        depth: usize,
        items: &mut Vec<Item>,
    ) -> usize {
        let line = lines[0];
        let below = |at: usize| lines.get(at).copied().unwrap_or("");
        let indent = indent_of(line);
        if indent > 0 {
            let count = indented(lines, indent);
            let quoted = self.blocks(&cut(&lines[..count], indent), depth + 1);
            // The fields at the top of a document may be indented.
            match &quoted[..] {
                [Item::Definitions(_)] => items.extend(quoted),
                [] => {}
                _ => items.push(Item::Quote(quoted)),
            }
            return count;
        }
        if let Some(mark) = adornment(line) {
            let title = below(1).trim();
            if !title.is_empty()
                && adornment(below(2)) == Some(mark)
                && adornment(title).is_none()
                && below(2).len() == line.len()
                && line.len() >= width(title).min(4)
                && line.len() > 1
            {
                self.heading(title, mark, true, items);
                return 3;
            }
            if line.len() >= 4 && after_blank && below(1).is_empty() {
                items.push(Item::Rule(0));
                return 1;
            }
        }
        if underlines(line, below(1)) && after_blank {
            let mark = below(1).chars().next().unwrap_or('=');
            self.heading(line, mark, false, items);
            return 2;
        }
        if line == ".." || line.starts_with(".. ") {
            return self.explicit(lines, depth, items);
        }
        if line.starts_with("__ ") {
            return 1;
        }
        if line.starts_with(">>> ") {
            let count = lines.iter().take_while(|line| !line.is_empty()).count();
            items.push(code(Some("python"), lines[..count].iter().copied()));
            return count;
        }
        if is_grid_border(line) {
            let count = lines
                .iter()
                .take_while(|line| line.starts_with(['+', '|']))
                .count();
            match self.grid_table(&lines[..count], depth) {
                Some(table) => items.push(table),
                None => items.push(code(None, lines[..count].iter().copied())),
            }
            return count;
        }
        if is_simple_border(line)
            && let Some((table, count)) = self.simple_table(lines, depth)
        {
            items.push(table);
            return count;
        }
        if let Some((marker, _)) = bullet(line) {
            let mut bullets = Vec::new();
            let mut at = 0;
            while let Some((_, width)) = bullet(below(at)).filter(|(another, _)| *another == marker)
            {
                let count = 1 + indented(&lines[at + 1..], marker.len_utf8() + 1);
                bullets.push(Bullet::new(self.nested(
                    &lines[at..at + count],
                    width,
                    depth,
                )));
                at += count;
                at += blanks(&lines[at..], |next| {
                    bullet(next).is_some_and(|(another, _)| another == marker)
                });
            }
            items.push(Item::List {
                start: None,
                bullets,
            });
            return at;
        }
        if let Some(first) = number(line)
            && (below(1).is_empty() || indent_of(below(1)) > 0 || number(below(1)).is_some())
        {
            return self.numbered_list(lines, first, depth, items);
        }
        if field(line).is_some() {
            let mut entries = Vec::new();
            let mut at = 0;
            while let Some((name, rest)) = field(below(at)) {
                let count = 1 + indented(&lines[at + 1..], 1);
                let mut term = self.inline(name, STRONG);
                term.push(Piece::new(": ").look(STRONG));
                let mut body = vec![rest];
                body.extend(dedented(&lines[at + 1..at + count]));
                let mut held = self.blocks(&body, depth + 1);
                // The first paragraph goes beside the name.
                if let Some(Item::Paragraph(text)) = held.first_mut() {
                    term.extend(std::mem::take(&mut text.pieces));
                    held.remove(0);
                }
                entries.push(Definition {
                    terms: vec![self.text(term)],
                    items: held,
                });
                at += count;
                at += blanks(&lines[at..], |next| field(next).is_some());
            }
            items.push(Item::Definitions(entries));
            return at;
        }
        if option(line).is_some()
            && (option(line).is_some_and(|(_, text)| !text.is_empty()) || indent_of(below(1)) > 0)
        {
            let mut entries = Vec::new();
            let mut at = 0;
            while let Some((options, rest)) = option(below(at)) {
                let count = 1 + indented(&lines[at + 1..], 1);
                let mut body = vec![rest];
                body.extend(dedented(&lines[at + 1..at + count]));
                entries.push(Definition {
                    terms: vec![self.text(vec![Piece::new(options).look(CODE)])],
                    items: self.blocks(&body, depth + 1),
                });
                at += count;
                at += blanks(&lines[at..], |next| option(next).is_some());
            }
            items.push(Item::Definitions(entries));
            return at;
        }
        if line == "|" || line.starts_with("| ") {
            return self.line_block(lines, items);
        }
        if indent_of(below(1)) > 0 && !line.ends_with("::") {
            let mut entries = Vec::new();
            let mut at = 0;
            loop {
                let term = below(at);
                let starts = !term.is_empty()
                    && indent_of(term) == 0
                    && indent_of(below(at + 1)) > 0
                    && !term.starts_with(".. ")
                    && !term.ends_with("::")
                    && bullet(term).is_none()
                    && field(term).is_none();
                if !starts {
                    break;
                }
                let count = 1 + indented(&lines[at + 1..], 1);
                let mut classed = term.split(" : ");
                let mut pieces = self.inline(classed.next().unwrap_or(""), STRONG);
                for class in classed {
                    pieces.push(Piece::new(" : "));
                    pieces.extend(self.inline(class, EMPHASIS));
                }
                let terms = vec![self.text(pieces)];
                let body = dedented(&lines[at + 1..at + count]);
                entries.push(Definition {
                    terms,
                    items: self.blocks(&body, depth + 1),
                });
                at += count;
                at += blanks(&lines[at..], |next| indent_of(next) == 0);
                if at >= lines.len() {
                    break;
                }
            }
            if !entries.is_empty() {
                items.push(Item::Definitions(entries));
                // Blank lines before what follows are not the list's.
                return at;
            }
        }
        self.paragraph(lines, items)
    }

    /// The text after a marker `width` wide, with the lines under it.
    fn nested(&mut self, lines: &[&str], width: usize, depth: usize) -> Vec<Item> {
        let mut body = vec![lines[0].get(width..).unwrap_or("")];
        // Lines under it that are indented less, or more, still are its own.
        let rest = &lines[1..];
        let own = rest
            .iter()
            .filter(|line| !line.is_empty())
            .map(|line| indent_of(line))
            .min()
            .unwrap_or(width);
        body.extend(cut(rest, own.min(width)));
        self.blocks(&body, depth + 1)
    }

    fn heading(&mut self, title: &str, mark: char, over: bool, items: &mut Vec<Item>) {
        let style = (mark, over);
        let level = match self.levels.iter().position(|known| *known == style) {
            Some(level) => level,
            None => {
                self.levels.push(style);
                self.levels.len() - 1
            }
        };
        self.anchor(title);
        let text = self.inline_text(title, 0);
        items.push(Item::Heading((level + 1).min(6) as u8, text));
    }

    fn numbered_list(
        &mut self,
        lines: &[&str],
        first: Number,
        depth: usize,
        items: &mut Vec<Item>,
    ) -> usize {
        let (style, start) = first.value.unwrap_or((Style::Arabic, 1));
        let plain = style == Style::Arabic && first.marks == Marks::Period;
        let mut value = start;
        let mut bullets = Vec::new();
        let mut at = 0;
        let follows = |line: &str, value: u32| {
            number(line).filter(|next| {
                next.marks == first.marks
                    && (next.value.is_none()
                        || next.value == Some((style, value))
                        || next.letter == Some((style, value))
                        || (matches!(style, Style::LowerRoman | Style::UpperRoman)
                            && line.trim_start_matches('(').starts_with(
                                label(style, value, Marks::Period).trim_end_matches('.'),
                            )))
            })
        };
        while let Some(line) = lines.get(at)
            && let Some(next) = follows(line, value)
        {
            let count = 1 + indented(&lines[at + 1..], 2);
            bullets.push(Bullet {
                marker: (!plain).then(|| label(style, value, first.marks).into()),
                ..Bullet::new(self.nested(&lines[at..at + count], next.width, depth))
            });
            value = value.saturating_add(1);
            at += count;
            at += blanks(&lines[at..], |line| follows(line, value).is_some());
        }
        items.push(Item::List {
            start: plain.then_some(u64::from(start)),
            bullets,
        });
        at
    }

    fn line_block(&mut self, lines: &[&str], items: &mut Vec<Item>) -> usize {
        let mut pieces = Pieces::default();
        let mut at = 0;
        while let Some(line) = lines.get(at)
            && let Some(text) = line.strip_prefix('|')
            && (text.is_empty() || text.starts_with(' '))
        {
            at += 1;
            let mut joined = text.trim().to_owned();
            while let Some(more) = lines.get(at)
                && more.starts_with(' ')
            {
                joined.push(' ');
                joined.push_str(more.trim());
                at += 1;
            }
            if at > 1 {
                pieces.push("\n", 0, None);
            }
            let indent = indent_of(text).saturating_sub(1).min(80);
            pieces.push(&"\u{a0}".repeat(indent), 0, None);
            for piece in self.inline(&joined, 0) {
                pieces.add(piece);
            }
        }
        let text = self.text(pieces.done());
        items.push(Item::Paragraph(text));
        at
    }

    fn paragraph(&mut self, lines: &[&str], items: &mut Vec<Item>) -> usize {
        let mut count = 1;
        while let Some(line) = lines.get(count)
            && !line.is_empty()
            && indent_of(line) == 0
        {
            count += 1;
        }
        let mut text = lines[..count].join(" ");
        let literal = text.ends_with("::") && !text.ends_with("\\::");
        if literal {
            text.truncate(text.len() - 2);
            if text.ends_with([' ', '\n']) || text.is_empty() {
                text.truncate(text.trim_end().len());
            } else {
                text.push(':');
            }
        }
        if !text.is_empty() {
            let text = self.inline_text(&page::single_spaced(&text), 0);
            items.push(Item::Paragraph(text));
        }
        if !literal {
            return count;
        }
        let rest = &lines[count..];
        let blank = rest.iter().take_while(|line| line.is_empty()).count();
        let mut taken = indented(rest, 1);
        if taken == 0
            && let Some(first) = rest.get(blank)
            && first.starts_with(|first: char| first.is_ascii_punctuation())
        {
            // Quoted lines need no indent.
            let mark = first.chars().next();
            taken = blank
                + rest[blank..]
                    .iter()
                    .take_while(|line| line.chars().next() == mark)
                    .count();
        }
        if taken > 0 {
            let body = dedented(&rest[..taken]);
            items.push(code(
                self.language.as_deref(),
                trimmed(&body).iter().copied(),
            ));
        }
        count + taken
    }

    /// A block that begins with two dots: a directive, a target, a footnote or a comment.
    fn explicit(&mut self, lines: &[&str], depth: usize, items: &mut Vec<Item>) -> usize {
        let first = lines[0].get(3..).unwrap_or("").trim_start();
        if first.is_empty() && lines.get(1).is_none_or(|line| line.is_empty()) {
            // An empty comment takes in nothing.
            return 1;
        }
        let count = 1 + indented(&lines[1..], 1);
        let body = dedented(&lines[1..count]);
        if first.starts_with("__:") || first.starts_with('|') {
            return count;
        }
        if let Some((name, address)) = target(first) {
            if address.is_empty() && body.is_empty() {
                self.anchor(&name);
            }
            return count;
        }
        if let Some(rest) = first.strip_prefix('[')
            && let Some(end) = rest.find(']')
            && !rest[..end].contains(char::is_whitespace)
        {
            let label = self.note_label(&rest[..end]);
            self.anchor(&format!("note {label}"));
            let mut content = vec![rest[end + 1..].trim()];
            content.extend(body);
            let mut note = self.blocks(&content, depth + 1);
            if note.is_empty() {
                note.push(Item::Paragraph(self.text(Vec::new())));
            }
            let bullet = Bullet {
                marker: Some(format!("[{label}]").into()),
                ..Bullet::new(note)
            };
            match items.last_mut() {
                // Notes one after the other are one list.
                Some(Item::List {
                    start: Some(0),
                    bullets,
                }) => bullets.push(bullet),
                _ => items.push(Item::List {
                    start: Some(0),
                    bullets: vec![bullet],
                }),
            }
            return count;
        }
        if let Some((name, rest)) = directive(first) {
            let directive = split(name, rest, &body);
            self.directive(directive, depth, items);
        }
        count
    }

    fn note_label(&mut self, label: &str) -> String {
        const SYMBOLS: [&str; 6] = ["*", "\u{2020}", "\u{2021}", "\u{a7}", "\u{b6}", "#"];
        if label == "*" {
            let at = self.symbols.0;
            self.symbols.0 += 1;
            return SYMBOLS[at % 6].repeat((at / 6 + 1).min(9));
        }
        if label.starts_with('#') {
            return self
                .notes
                .pop_front()
                .map_or_else(|| label.to_owned(), |number| number.to_string());
        }
        label.to_owned()
    }

    fn directive(&mut self, directive: Directive<'_>, depth: usize, items: &mut Vec<Item>) {
        let full = directive.name.clone();
        let name = full.rsplit(':').next().unwrap_or(&full);
        let argument = directive.argument();
        match name {
            "attention" | "caution" | "danger" | "error" | "warning" => {
                self.note(
                    Tone::Warning,
                    &title_case(name),
                    &directive.all(),
                    depth,
                    items,
                );
            }
            "note" | "important" | "todo" => {
                self.note(
                    Tone::Note,
                    &title_case(name),
                    &directive.all(),
                    depth,
                    items,
                );
            }
            "hint" | "tip" => {
                self.note(Tone::Tip, &title_case(name), &directive.all(), depth, items);
            }
            "seealso" => self.note(Tone::Note, "See also", &directive.all(), depth, items),
            "impl-detail" => {
                self.note(
                    Tone::Plain,
                    "Implementation detail",
                    &directive.all(),
                    depth,
                    items,
                );
            }
            "admonition" | "topic" | "sidebar" => {
                self.note(Tone::Plain, &argument, &directive.content, depth, items);
            }
            "versionadded" | "versionchanged" | "deprecated" | "versionremoved"
            | "deprecated-removed" => {
                self.version(name, &directive, depth, items);
            }
            "code" | "code-block" | "sourcecode" => {
                if let Some(caption) = directive.option("caption") {
                    let text = self.inline_text(caption, 0);
                    items.push(Item::Caption(text));
                }
                let language = if argument.is_empty() {
                    self.language.clone()
                } else {
                    Some(argument)
                };
                items.push(code(language.as_deref(), directive.content));
            }
            "highlight" => self.language = (!argument.is_empty()).then_some(argument),
            "doctest" | "testcode" | "testsetup" | "testcleanup" => {
                // `:hide:` hides it from readers.
                if directive.option("hide").is_none() && !name.ends_with("up") {
                    items.push(code(Some("python"), directive.content));
                }
            }
            "testoutput" | "productionlist" | "prompt" => {
                let mut lines = directive.all();
                lines.retain(|line| !line.is_empty() || name != "productionlist");
                items.push(code(None, lines));
            }
            "math" => {
                let lines = directive.all();
                items.push(code(Some("latex"), trimmed(&lines).iter().copied()));
            }
            "raw" => items.push(code(Some(&argument), directive.content)),
            "parsed-literal" => {
                let lines = directive.all();
                let lines = lines
                    .iter()
                    .map(|line| {
                        let indent = indent_of(line);
                        let mut pieces = Pieces::default();
                        pieces.push(&line[..indent], 0, None);
                        for piece in self.inline(&line[indent..], 0) {
                            pieces.add(piece);
                        }
                        self.text(pieces.done())
                    })
                    .collect();
                items.push(Item::CodeBlock {
                    language: None,
                    lines,
                });
            }
            "image" | "figure" => {
                let url: String = directive.arguments.concat().split_whitespace().collect();
                let shown = directive.option("alt").unwrap_or(&url).to_owned();
                let link = directive
                    .option("target")
                    .map(|target| self.address(target));
                let mut piece = Piece::new(shown);
                piece.link = link.map(Into::into);
                let alt = self.text(vec![piece]);
                items.push(Item::Image { url, alt, index: 0 });
                if name == "figure" {
                    let mut held = self.blocks(&directive.content, depth + 1);
                    if let Some(Item::Paragraph(caption)) = held.first_mut() {
                        let caption = std::mem::take(caption);
                        held[0] = Item::Caption(caption);
                    }
                    items.extend(held);
                }
            }
            "include" | "literalinclude" => {
                self.include(name, &directive, &argument, depth, items);
            }
            "rubric" | "centered" => {
                let text = self.inline_text(&argument, STRONG);
                items.push(Item::Paragraph(text));
            }
            "toctree" => {
                let mut bullets = Vec::new();
                for entry in directive.content.iter().filter(|line| !line.is_empty()) {
                    let (title, page) = titled(entry);
                    let link = if page.contains("://") || page == "self" {
                        page.to_owned()
                    } else {
                        format!("{}.rst", page.trim_start_matches('/'))
                    };
                    let text = self.text(vec![Piece::new(title.unwrap_or(page)).link(link)]);
                    bullets.push(Bullet::new(vec![Item::Paragraph(text)]));
                }
                if !bullets.is_empty() {
                    items.push(Item::List {
                        start: None,
                        bullets,
                    });
                }
            }
            "default-role" => self.default_role = (!argument.is_empty()).then_some(argument),
            "role" => {
                let (role, base) = match argument.split_once('(') {
                    Some((role, base)) => (role, base.trim_end_matches(')')),
                    None => (argument.as_str(), "inline"),
                };
                self.roles
                    .insert(role.trim().to_lowercase(), base.trim().to_lowercase());
            }
            // These set the page up, or list what the table of contents beside the document has.
            "contents" | "sectnum" | "section-numbering" | "index" | "meta" | "currentmodule"
            | "tabularcolumns" | "title" | "date" => {}
            "module" if directive.content.is_empty() => self.anchor(&argument),
            // How what follows looks, where it does not describe a class of a program.
            "class"
                if directive.content.is_empty()
                    && !argument.contains(['(', '.'])
                    && !argument.contains(char::is_uppercase) => {}
            "container" | "compound" | "only" | "header" | "footer" | "ifconfig" | "glossary"
            | "class"
                if name != "class"
                    || (!directive.content.is_empty()
                        && !argument.contains('(')
                        && depth == 0
                        && argument.contains(' ')) =>
            {
                let content = if matches!(name, "compound" | "header" | "footer") {
                    directive.all()
                } else {
                    directive.content
                };
                let held = self.blocks(&content, depth + 1);
                items.extend(held);
            }
            "epigraph" | "highlights" | "pull-quote" => {
                let held = self.blocks(&directive.all(), depth + 1);
                items.push(Item::Quote(held));
            }
            "table" => {
                self.caption(&argument, items);
                let held = self.blocks(&directive.content, depth + 1);
                items.extend(held);
            }
            "csv-table" => {
                self.caption(&argument, items);
                let table = self.csv_table(&directive, depth);
                items.push(table);
            }
            "list-table" => {
                self.caption(&argument, items);
                let table = self.list_table(&directive, depth);
                items.extend(table);
            }
            // The description of something in a program, or a directive not known, which shows what it holds.
            _ => {
                let described = matches!(
                    name,
                    "function"
                        | "method"
                        | "attribute"
                        | "data"
                        | "describe"
                        | "object"
                        | "property"
                        | "module"
                        | "option"
                        | "cmdoption"
                        | "program"
                        | "envvar"
                        | "opcode"
                        | "macro"
                        | "member"
                        | "var"
                        | "confval"
                        | "coroutinefunction"
                        | "coroutinemethod"
                        | "decorator"
                        | "decoratormethod"
                        | "function-group"
                );
                let kind = (!described).then(|| {
                    let known = matches!(
                        name,
                        "class"
                            | "exception"
                            | "classmethod"
                            | "staticmethod"
                            | "abstractmethod"
                            | "type"
                            | "struct"
                            | "union"
                            | "enum"
                            | "enumerator"
                    );
                    if known {
                        format!("{name} ")
                    } else {
                        format!("{full}: ")
                    }
                });
                let mut signatures = directive.arguments.clone();
                if signatures.is_empty() {
                    signatures.push("");
                }
                let terms = signatures
                    .iter()
                    .map(|signature| {
                        let name = signature.split(['(', ' ', '[']).next().unwrap_or("");
                        if described || kind.as_deref().is_some_and(|kind| !kind.ends_with(": ")) {
                            self.anchor(name);
                        }
                        let mut pieces = Vec::new();
                        if let Some(kind) = &kind {
                            pieces.push(Piece::new(kind.as_str()).look(EMPHASIS));
                        }
                        let plain = signature.replace('\\', "");
                        if !plain.is_empty() {
                            pieces.push(Piece::new(plain).look(CODE | STRONG));
                        }
                        self.text(pieces)
                    })
                    .collect();
                let held = self.blocks(&directive.content, depth + 1);
                items.push(Item::Definitions(vec![Definition { terms, items: held }]));
            }
        }
    }

    fn caption(&mut self, title: &str, items: &mut Vec<Item>) {
        if !title.is_empty() {
            let text = self.inline_text(title, 0);
            items.push(Item::Caption(text));
        }
    }

    fn note(
        &mut self,
        tone: Tone,
        title: &str,
        content: &[&str],
        depth: usize,
        items: &mut Vec<Item>,
    ) {
        let mut held = Vec::new();
        if !title.is_empty() {
            let text = self.inline_text(title, STRONG);
            held.push(Item::Paragraph(text));
        }
        held.extend(self.blocks(content, depth + 1));
        items.push(Item::Note { tone, items: held });
    }

    /// What changed in a version, which starts the first paragraph of its description.
    fn version(
        &mut self,
        name: &str,
        directive: &Directive<'_>,
        depth: usize,
        items: &mut Vec<Item>,
    ) {
        let argument = directive.argument();
        let (version, mut rest) = match argument.split_once(' ') {
            Some((version, rest)) => (version.to_owned(), rest.to_owned()),
            None => (argument.clone(), String::new()),
        };
        let mut said = match name {
            "versionadded" => format!("Added in version {version}"),
            "versionchanged" => format!("Changed in version {version}"),
            "versionremoved" => format!("Removed in version {version}"),
            "deprecated-removed" => {
                let (removed, more) = rest.split_once(' ').unwrap_or((&rest, ""));
                let said = format!("Deprecated since version {version}, removed in {removed}");
                rest = more.to_owned();
                said
            }
            _ => format!("Deprecated since version {version}"),
        };
        let mut lines = vec![rest.as_str()];
        lines.extend(&directive.content);
        let mut held = self.blocks(&lines, depth + 1);
        said.push_str(if held.is_empty() { "." } else { ": " });
        let mut pieces = vec![Piece::new(said).look(EMPHASIS)];
        if let Some(Item::Paragraph(text)) = held.first_mut() {
            pieces.extend(std::mem::take(&mut text.pieces));
            held.remove(0);
        }
        let text = self.text(pieces);
        items.push(Item::Paragraph(text));
        items.extend(held);
    }

    /// Another file's text in place of the directive, if it is in the document's folder.
    fn include(
        &mut self,
        name: &str,
        directive: &Directive<'_>,
        file: &str,
        depth: usize,
        items: &mut Vec<Item>,
    ) {
        let room = ADDED.saturating_sub(self.added);
        let read = (self.including < INCLUDES)
            .then(|| page::read_within(&self.folder, file, room))
            .flatten();
        let Some(text) = read else {
            // Not here, so what would have been is named.
            items.push(Item::Caption(Text::new(vec![
                Piece::new(format!(".. {name}:: {file}")).look(CODE),
            ])));
            return;
        };
        self.added += text.len();
        let text = expanded(&text);
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        let language = directive
            .option("code")
            .or_else(|| directive.option("language"));
        if name == "literalinclude" || language.is_some() || directive.option("literal").is_some() {
            items.push(code(language, lines));
            return;
        }
        self.including += 1;
        self.look_ahead(&lines);
        items.extend(self.blocks(&lines, depth + 1));
        self.including -= 1;
    }

    fn grid_table(&mut self, lines: &[&str], depth: usize) -> Option<Item> {
        let grid: Vec<Vec<char>> = lines.iter().map(|line| line.chars().collect()).collect();
        let (tall, wide) = (grid.len(), grid[0].len());
        if tall < 3 || tall.saturating_mul(wide) > LARGEST_GRID {
            return None;
        }
        if grid.iter().any(|line| line.len() != wide) {
            return None;
        }
        // Where each line's characters are, to cut cells from it.
        let places: Vec<Vec<usize>> = lines
            .iter()
            .map(|line| {
                let starts = line.char_indices().map(|(at, _)| at);
                starts.chain([line.len()]).collect()
            })
            .collect();
        let head = (1..tall - 1).find(|row| {
            let line = &grid[*row];
            line[0] == '+' && line.iter().all(|mark| matches!(mark, '+' | '='))
        });
        let across = |mark: char| matches!(mark, '-' | '=' | '+');
        let down = |mark: char| matches!(mark, '|' | '+');
        // Each cell from its top left corner, found from the corners of those before.
        let mut corners = VecDeque::from([(0, 0)]);
        let mut seen = HashSet::from([(0, 0)]);
        let mut cells = Vec::new();
        let mut steps = 0_usize;
        while let Some((top, left)) = corners.pop_front() {
            if top + 1 >= tall || left + 1 >= wide || grid[top][left] != '+' {
                continue;
            }
            let mut found = None;
            'right: for right in left + 1..wide {
                steps += 1;
                if !across(grid[top][right]) {
                    break;
                }
                if grid[top][right] != '+' {
                    continue;
                }
                for (bottom, row) in grid.iter().enumerate().skip(top + 1) {
                    steps += 1;
                    if !down(row[right]) || !down(row[left]) {
                        break;
                    }
                    if row[right] == '+' && row[left] == '+' {
                        steps += right - left;
                        if row[left..=right].iter().all(|mark| across(*mark)) {
                            found = Some((bottom, right));
                            break 'right;
                        }
                    }
                }
                if steps > 40 * LARGEST_GRID {
                    return None;
                }
            }
            let Some((bottom, right)) = found else {
                continue;
            };
            cells.push((top, left, bottom, right));
            for corner in [(top, right), (bottom, left)] {
                if seen.insert(corner) {
                    corners.push_back(corner);
                }
            }
        }
        // The cells must fill the table, or it is not one.
        let area: usize = cells
            .iter()
            .map(|(top, left, bottom, right)| (bottom - top) * (right - left))
            .sum();
        if area != (tall - 1) * (wide - 1) {
            return None;
        }
        let mut tops: Vec<usize> = cells.iter().map(|cell| cell.0).collect();
        let mut lefts: Vec<usize> = cells.iter().map(|cell| cell.1).collect();
        for sides in [&mut tops, &mut lefts] {
            sides.sort_unstable();
            sides.dedup();
        }
        if lefts.len() > page::MOST_COLUMNS || tops.len().saturating_mul(lefts.len()) > LARGEST_GRID
        {
            return None;
        }
        cells.sort_unstable();
        let mut rows: Vec<Row> = Vec::new();
        let mut cells = cells.into_iter().peekable();
        // The columns still taken by a cell from a row above, and until which row.
        let mut taken = vec![0; lefts.len()];
        for top in &tops {
            let header = head.is_some_and(|head| *top < head);
            let mut row = Row {
                header,
                ..Row::default()
            };
            let mut column = 0;
            while column < lefts.len() {
                if let Some(cell) = cells.next_if(|cell| cell.0 == *top && cell.1 == lefts[column])
                {
                    let (_, left, bottom, right) = cell;
                    let span = lefts[column..].iter().take_while(|at| **at < right).count();
                    let text: Vec<&str> = (top + 1..bottom)
                        .map(|line| {
                            lines[line][places[line][left + 1]..places[line][right]].trim_end()
                        })
                        .collect();
                    let mut held = self.blocks(&dedented(&text), depth + 1);
                    if header {
                        page::embolden(&mut held);
                    }
                    row.cells.push(Cell { items: held, span });
                    taken[column..column + span].fill(bottom);
                    column += span;
                } else if taken[column] > *top {
                    row.cells.push(Cell::new(Vec::new()));
                    column += 1;
                } else {
                    return None;
                }
            }
            rows.push(row);
        }
        let total = wide as f32;
        let columns = lefts
            .iter()
            .enumerate()
            .map(|(index, left)| {
                let end = lefts.get(index + 1).copied().unwrap_or(wide - 1);
                Column {
                    share: Some((end - left) as f32 / total),
                    ..Column::default()
                }
            })
            .collect();
        Some(Item::Table { columns, rows })
    }

    /// A table drawn with only lines of `=`, and how many lines it takes.
    fn simple_table(&mut self, lines: &[&str], depth: usize) -> Option<(Item, usize)> {
        let border = lines[0];
        let segments = |line: &str| -> Vec<(usize, usize)> {
            let mut found = Vec::new();
            let mut start = None;
            for (at, byte) in line.bytes().chain(*b" ").enumerate() {
                match (byte, start) {
                    (b' ', Some(from)) => {
                        found.push((from, at));
                        start = None;
                    }
                    (b' ', None) | (_, Some(_)) => {}
                    (_, None) => start = Some(at),
                }
            }
            found
        };
        let columns = segments(border);
        if columns.len() > page::MOST_COLUMNS {
            return None;
        }
        // It ends with a border that has a blank line after it.
        let borders: Vec<usize> = lines
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, line)| is_simple_border(line))
            .scan(false, |ended, (at, _)| {
                if *ended {
                    return None;
                }
                *ended = lines.get(at + 1).is_none_or(|line| line.is_empty());
                Some(at)
            })
            .collect();
        let last = *borders.last()?;
        let head = (borders.len() > 1).then(|| borders[0]);
        let mut rows = Vec::new();
        let mut group: Vec<&str> = Vec::new();
        let mut at = 1;
        while at <= last {
            let line = lines[at];
            let ruled = !line.is_empty()
                && line.starts_with('-')
                && line.bytes().all(|byte| b"- ".contains(&byte));
            let edge = is_simple_border(line);
            // A line with text in the first column starts a row.
            let starts = edge
                || ruled
                || line.is_empty()
                || column_of(line, columns[0].0, columns.get(1).map(|next| next.0))
                    .trim()
                    .chars()
                    .next()
                    .is_some();
            if starts && !group.is_empty() {
                let spans = if ruled {
                    segments(line)
                } else {
                    columns.clone()
                };
                let header = head.is_some_and(|head| at <= head);
                rows.push(self.simple_row(&group, &columns, &spans, header, depth));
                group.clear();
            }
            if !edge && !ruled && !line.is_empty() {
                group.push(line);
            }
            at += 1;
        }
        let total: usize = columns.iter().map(|(start, end)| end - start).sum();
        let columns = columns
            .iter()
            .map(|(start, end)| Column {
                share: Some((end - start) as f32 / total.max(1) as f32),
                ..Column::default()
            })
            .collect();
        Some((Item::Table { columns, rows }, last + 1))
    }

    fn simple_row(
        &mut self,
        lines: &[&str],
        columns: &[(usize, usize)],
        spans: &[(usize, usize)],
        header: bool,
        depth: usize,
    ) -> Row {
        let mut cells = Vec::new();
        for (index, (start, _)) in spans.iter().enumerate() {
            let next = spans.get(index + 1).map(|next| next.0);
            let span = columns
                .iter()
                .filter(|(at, _)| at >= start && next.is_none_or(|next| *at < next))
                .count();
            let text: Vec<&str> = lines
                .iter()
                .map(|line| column_of(line, *start, next).trim_end())
                .collect();
            // A backslash alone keeps an empty first cell.
            let empty = text.iter().all(|line| line.is_empty() || *line == "\\");
            let mut held = if empty {
                Vec::new()
            } else {
                self.blocks(&dedented(&text), depth + 1)
            };
            if header {
                page::embolden(&mut held);
            }
            cells.push(Cell {
                items: held,
                span: span.max(1),
            });
        }
        Row { cells, header }
    }

    fn csv_table(&mut self, directive: &Directive<'_>, depth: usize) -> Item {
        let delimiter = match directive.option("delim") {
            Some("tab") => '\t',
            Some("space") => ' ',
            Some(other) => other.chars().next().unwrap_or(','),
            None => ',',
        };
        let room = ADDED.saturating_sub(self.added);
        let file = directive
            .option("file")
            .and_then(|file| page::read_within(&self.folder, file, room));
        self.added += file.as_ref().map_or(0, String::len);
        let text = file.unwrap_or_else(|| directive.content.join("\n"));
        let mut records = page::separated(&text, delimiter);
        let mut heads = directive
            .option("header-rows")
            .and_then(|count| count.parse().ok())
            .unwrap_or(0);
        if let Some(header) = directive.option("header") {
            records.splice(0..0, page::separated(header, delimiter));
            heads += 1;
        }
        let rows = records
            .iter()
            .enumerate()
            .map(|(index, record)| {
                let cells = record
                    .iter()
                    .map(|cell| {
                        let lines: Vec<&str> = cell.lines().map(str::trim_end).collect();
                        let mut held = self.blocks(&dedented(&lines), depth + 1);
                        if index < heads {
                            page::embolden(&mut held);
                        }
                        Cell::new(held)
                    })
                    .collect();
                Row {
                    cells,
                    header: index < heads,
                }
            })
            .collect();
        Item::Table {
            columns: shares(directive.option("widths")),
            rows,
        }
    }

    fn list_table(&mut self, directive: &Directive<'_>, depth: usize) -> Vec<Item> {
        let heads: usize = directive
            .option("header-rows")
            .and_then(|count| count.parse().ok())
            .unwrap_or(0);
        let held = self.blocks(&directive.content, depth + 1);
        let is_rows = |bullets: &[Bullet]| {
            bullets
                .iter()
                .all(|bullet| matches!(&bullet.items[..], [Item::List { .. }]))
        };
        if !matches!(&held[..], [Item::List { bullets, .. }] if is_rows(bullets)) {
            return held;
        }
        let rows = held
            .into_iter()
            .flat_map(|item| match item {
                Item::List { bullets, .. } => bullets,
                _ => Vec::new(),
            })
            .enumerate()
            .map(|(index, row)| {
                let cells = row.items.into_iter().flat_map(|item| match item {
                    Item::List { bullets, .. } => bullets,
                    _ => Vec::new(),
                });
                Row {
                    cells: cells
                        .map(|mut cell| {
                            if index < heads {
                                page::embolden(&mut cell.items);
                            }
                            Cell::new(cell.items)
                        })
                        .collect(),
                    header: index < heads,
                }
            })
            .collect();
        vec![Item::Table {
            columns: shares(directive.option("widths")),
            rows,
        }]
    }

    /// The address a reference's target is at.
    fn address(&self, target: &str) -> String {
        match pointed(target) {
            Target::Address(address) => address,
            Target::Name(name) => self.resolved(&name),
        }
    }

    /// Where `name` goes: an address, or else a place in the document of that name.
    fn resolved(&self, name: &str) -> String {
        let mut name = name;
        for _ in 0..8 {
            match self.targets.get(name) {
                Some(Target::Address(address)) => return address.clone(),
                Some(Target::Name(other)) => name = other,
                None => break,
            }
        }
        format!("#{}", slug(name))
    }

    /// The marked up `text` of a paragraph in pieces, each with `look` too.
    fn inline(&mut self, text: &str, look: Look) -> Vec<Piece> {
        let mut out = Pieces::default();
        let bytes = text.as_bytes();
        let mut at = 0;
        // Plain text not yet put out.
        let mut plain = String::new();
        // Marks known to have no end in the rest of the text.
        let mut endless = [false; 5];
        while at < bytes.len() {
            let rest = &text[at..];
            let before = text[..at].chars().next_back();
            let byte = bytes[at];
            if byte == b'\\' {
                let mut after = rest[1..].chars();
                match after.next() {
                    Some(character) if character.is_whitespace() => {}
                    Some(character) => plain.push(character),
                    None => plain.push('\\'),
                }
                at = text.len() - after.as_str().len();
                continue;
            }
            let opens = |width: usize| opens(before, rest[width..].chars().next());
            let mut found: Option<(usize, Vec<Piece>)> = None;
            match byte {
                b'*' if rest.starts_with("**") && opens(2) && !endless[0] => {
                    match closing(text, at + 2, "**", true) {
                        Some(end) => {
                            let shown = unescaped(&text[at + 2..end]);
                            found = Some((end + 2, vec![Piece::new(shown).look(STRONG)]));
                        }
                        None => endless[0] = true,
                    }
                }
                b'*' if !rest.starts_with("**") && opens(1) && !endless[1] => {
                    match closing(text, at + 1, "*", true) {
                        Some(end) => {
                            let shown = unescaped(&text[at + 1..end]);
                            found = Some((end + 1, vec![Piece::new(shown).look(EMPHASIS)]));
                        }
                        None => endless[1] = true,
                    }
                }
                b'`' if rest.starts_with("``") && opens(2) && !endless[2] => {
                    match closing(text, at + 2, "``", false) {
                        Some(end) => {
                            let shown = &text[at + 2..end];
                            found = Some((end + 2, vec![Piece::new(shown).look(CODE)]));
                        }
                        None => endless[2] = true,
                    }
                }
                b'`' if !rest.starts_with("``") && opens(1) && !endless[3] => {
                    match closing(text, at + 1, "`", true) {
                        Some(end) => found = Some(self.interpreted(text, at + 1, end, None)),
                        None => endless[3] = true,
                    }
                }
                b':' if opens(1) && !endless[3] => {
                    let name = rest[1..].find(":`").filter(|end| {
                        *end < 60
                            && rest[1..end + 1].bytes().all(|byte| {
                                byte.is_ascii_alphanumeric() || b"-_+.:".contains(&byte)
                            })
                    });
                    if let Some(end) = name {
                        let role = &rest[1..end + 1];
                        let start = at + end + 3;
                        if let Some(end) = closing(text, start, "`", true) {
                            found = Some((end + 1, self.role(role, &text[start..end])));
                        }
                    }
                }
                b'_' if rest.starts_with("_`") && opens(2) && !endless[3] => {
                    match closing(text, at + 2, "`", true) {
                        Some(end) => {
                            let shown = unescaped(&text[at + 2..end]);
                            self.anchor(&shown);
                            found = Some((end + 1, vec![Piece::new(shown)]));
                        }
                        None => endless[3] = true,
                    }
                }
                b'|' if opens(1) && !endless[4] => match closing(text, at + 1, "|", true) {
                    Some(end) => {
                        let name = normal(&text[at + 1..end]);
                        if let Some(piece) = self.substitutions.get(&name)
                            && self.added + piece.text.len() < ADDED
                        {
                            let mut piece = piece.clone();
                            self.added += piece.text.len();
                            let after = &text[end + 1..];
                            let marks = after.bytes().take(2).take_while(|byte| *byte == b'_');
                            let marks = marks.count();
                            if marks == 1 {
                                piece.link = Some(self.resolved(&name).into());
                            }
                            found = Some((end + 1 + marks, vec![piece]));
                        }
                    }
                    None => endless[4] = true,
                },
                b'[' if opens(1) => {
                    let end = rest.bytes().take(100).position(|byte| byte == b']');
                    if let Some(end) = end
                        && rest[end + 1..].starts_with('_')
                        && closes(rest[end + 2..].chars().next())
                        && !rest[1..end].contains(char::is_whitespace)
                    {
                        let label = self.reference_label(&rest[1..end]);
                        let link = format!("#{}", slug(&format!("note {label}")));
                        let shown = format!("[{label}]");
                        found = Some((at + end + 2, vec![Piece::new(shown).link(link)]));
                    }
                }
                _ if byte.is_ascii_alphanumeric()
                    && before.is_none_or(|before| !before.is_alphanumeric()) =>
                {
                    if let Some(length) = page::address(rest) {
                        let shown = &rest[..length];
                        let link = if shown.contains(':') {
                            shown.to_owned()
                        } else {
                            format!("mailto:{shown}")
                        };
                        found = Some((at + length, vec![Piece::new(shown).link(link)]));
                    } else {
                        // A word, which may be a reference with `_` after it.
                        let mut end = 0;
                        let word = rest.as_bytes();
                        while let Some(byte) = word.get(end) {
                            let inner = b"-_.:+".contains(byte)
                                && word.get(end + 1).is_some_and(u8::is_ascii_alphanumeric);
                            if !byte.is_ascii_alphanumeric() && !inner {
                                break;
                            }
                            end += 1;
                        }
                        let marks = word[end..].iter().take_while(|byte| **byte == b'_').count();
                        if (1..=2).contains(&marks)
                            && opens(1)
                            && closes(rest[end + marks..].chars().next())
                        {
                            let name = &rest[..end];
                            let link = if marks == 2 {
                                self.next_anonymous()
                            } else {
                                Some(self.resolved(&normal(name)))
                            };
                            let mut piece = Piece::new(name);
                            piece.link = link.map(Into::into);
                            found = Some((at + end + marks, vec![piece]));
                        } else if end > 0 {
                            plain.push_str(&rest[..end]);
                            at += end;
                            continue;
                        }
                    }
                }
                _ => {}
            }
            match found {
                Some((end, pieces)) if end > at => {
                    out.push(&plain, look, None);
                    plain.clear();
                    for piece in pieces {
                        out.add(piece.look(look));
                    }
                    at = end;
                }
                _ => {
                    // Marks that open nothing are read over as one.
                    let run = if matches!(byte, b'*' | b'`') {
                        rest.bytes().take_while(|next| *next == byte).count()
                    } else {
                        rest.chars().next().map_or(1, char::len_utf8)
                    };
                    plain.push_str(&rest[..run]);
                    at += run;
                }
            }
        }
        out.push(&plain, look, None);
        out.done()
    }

    fn next_anonymous(&mut self) -> Option<String> {
        let address = self.anonymous.get(self.anonymous_used)?;
        self.anonymous_used += 1;
        Some(self.address(address))
    }

    fn reference_label(&mut self, label: &str) -> String {
        const SYMBOLS: [&str; 6] = ["*", "\u{2020}", "\u{2021}", "\u{a7}", "\u{b6}", "#"];
        if label == "*" {
            let at = self.symbols.1;
            self.symbols.1 += 1;
            return SYMBOLS[at % 6].repeat((at / 6 + 1).min(9));
        }
        let number = match label.strip_prefix('#') {
            Some("") => self.references.pop_front(),
            Some(name) => {
                let name = Some(normal(name));
                let known = self.numbered.iter().find(|(known, _)| *known == name);
                known.map(|(_, number)| *number)
            }
            None => None,
        };
        number.map_or_else(|| label.to_owned(), |number| number.to_string())
    }

    /// Text in single backquotes from `start` to `end`: a reference if `_` follows, or text in a role.
    fn interpreted(
        &mut self,
        text: &str,
        start: usize,
        end: usize,
        role: Option<&str>,
    ) -> (usize, Vec<Piece>) {
        let content = &text[start..end];
        let after = &text[end + 1..];
        if let Some(rest) = after.strip_prefix(':')
            && let Some(length) = rest.bytes().take(60).position(|byte| byte == b':')
            && length > 0
            && rest[..length]
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_+.".contains(&byte))
        {
            return (end + length + 3, self.role(&rest[..length], content));
        }
        let marks = after.bytes().take_while(|byte| *byte == b'_').count();
        if (1..=2).contains(&marks) {
            let (title, target) = titled(content);
            let (shown, link) = match title {
                Some(title) => (title, Some(self.address(target))),
                None if content.starts_with('<') => (target, Some(self.address(target))),
                None if marks == 2 => (content, self.next_anonymous()),
                None => (content, Some(self.resolved(&normal(content)))),
            };
            let mut piece = Piece::new(unescaped(shown));
            piece.link = link.map(Into::into);
            return (end + 1 + marks, vec![piece]);
        }
        let role = role
            .map(str::to_owned)
            .or_else(|| self.default_role.clone())
            .unwrap_or_else(|| "title-reference".to_owned());
        (end + 1, self.role(&role, content))
    }

    fn role(&self, role: &str, content: &str) -> Vec<Piece> {
        let role = role.to_lowercase();
        let mut name = role.as_str();
        for _ in 0..8 {
            match self.roles.get(name) {
                Some(base) => name = base,
                None => break,
            }
        }
        let name = name.rsplit(':').next().unwrap_or(name);
        let raw = content;
        let content = unescaped(content);
        let (title, target) = titled(&content);
        let named = title.unwrap_or(target);
        let one = |piece| vec![piece];
        match name {
            "emphasis" | "title-reference" | "title" | "t" | "dfn" | "cite" => {
                one(Piece::new(&*content).look(EMPHASIS))
            }
            "strong" | "guilabel" | "menuselection" => {
                one(Piece::new(content.replace("-->", "\u{2023}").replace('&', "")).look(STRONG))
            }
            "inline" | "abbr" | "abbreviation" | "ac" | "acronym" => one(Piece::new(&*content)),
            "sub" | "subscript" => one(Piece::new(script(&content, false))),
            "sup" | "superscript" => one(Piece::new(script(&content, true))),
            "math" | "raw" | "code" | "literal" => one(Piece::new(raw).look(CODE)),
            "ref" | "numref" => {
                let label = normal(target);
                let shown = match title {
                    Some(title) => title.to_owned(),
                    None => self
                        .titles
                        .get(&label)
                        .map_or_else(|| target.to_owned(), |title| plain_title(title)),
                };
                one(Piece::new(shown).link(format!("#{}", slug(&label))))
            }
            "term" => one(Piece::new(named).link(format!("#{}", slug(&normal(target))))),
            "doc" => one(Piece::new(named).link(format!("{}.rst", target.trim_start_matches('/')))),
            "pep" | "pep-reference" | "rfc" | "rfc-reference" => {
                let (number, _) = target.split_once('#').unwrap_or((target, ""));
                let pep = name.starts_with("pep");
                let link = if pep {
                    format!("https://peps.python.org/pep-{number:0>4}/")
                } else {
                    format!("https://www.rfc-editor.org/rfc/rfc{number}")
                };
                let kind = if pep { "PEP" } else { "RFC" };
                let shown = match title {
                    Some(title) => title.to_owned(),
                    None => format!("{kind} {target}"),
                };
                one(Piece::new(shown).link(link))
            }
            // The name of something in a program, or a role not known.
            _ => {
                let mut target = target;
                let mut shown = named.to_owned();
                if title.is_none() {
                    if let Some(hidden) = target.strip_prefix('!') {
                        shown = hidden.to_owned();
                        target = "";
                    } else if let Some(long) = target.strip_prefix('~') {
                        shown = long.rsplit('.').next().unwrap_or(long).to_owned();
                        target = long;
                    }
                    if matches!(name, "func" | "meth") && !shown.ends_with(')') {
                        shown.push_str("()");
                    }
                }
                let piece = Piece::new(shown).look(CODE);
                let linked = matches!(
                    name,
                    "func"
                        | "meth"
                        | "class"
                        | "mod"
                        | "attr"
                        | "exc"
                        | "data"
                        | "const"
                        | "obj"
                        | "member"
                        | "envvar"
                        | "option"
                );
                one(if linked && !target.is_empty() {
                    let place = target.trim_end_matches("()").trim_start_matches('.');
                    piece.link(format!("#{}", slug(&normal(place))))
                } else {
                    piece
                })
            }
        }
    }
}

/// How many blank lines `lines` starts with, if `goes_on` says the line after them goes on with the list.
fn blanks(lines: &[&str], goes_on: impl Fn(&str) -> bool) -> usize {
    let count = lines.iter().take_while(|line| line.is_empty()).count();
    match lines.get(count) {
        Some(line) if goes_on(line) => count,
        _ => 0,
    }
}

/// The part of `line` from column `start` to column `end`, counted in characters.
fn column_of(line: &str, start: usize, end: Option<usize>) -> &str {
    let byte = |column: usize| {
        line.char_indices()
            .nth(column)
            .map_or(line.len(), |(at, _)| at)
    };
    let from = byte(start);
    let to = end.map_or(line.len(), byte);
    &line[from..to.max(from)]
}

fn shares(widths: Option<&str>) -> Vec<Column> {
    widths
        .unwrap_or("")
        .split([',', ' '])
        .filter_map(|width| width.trim().parse::<f32>().ok())
        .filter(|width| *width > 0.0 && width.is_finite())
        .take(page::MOST_COLUMNS)
        .map(|width| Column {
            align: Align::Left,
            share: Some(width),
            ..Column::default()
        })
        .collect()
}

/// `text <target>` in its two parts, or the target alone.
fn titled(content: &str) -> (Option<&str>, &str) {
    if let Some(inner) = content.trim_end().strip_suffix('>')
        && !inner.ends_with('\\')
        && let Some(open) = inner.rfind('<')
        && !inner[..open].ends_with('\\')
    {
        let title = inner[..open].trim();
        return ((!title.is_empty()).then_some(title), &inner[open + 1..]);
    }
    (None, content)
}

/// A title without its marks.
fn plain_title(title: &str) -> String {
    let mut out = String::new();
    let mut rest = title;
    while let Some(at) = rest.find(['`', '*', ':', '\\']) {
        out.push_str(&rest[..at]);
        let mark = &rest[at..];
        // A role's name goes with its marks.
        let role = mark
            .strip_prefix(':')
            .and_then(|name| name.find(":`").filter(|end| !name[..*end].contains(' ')));
        rest = match role {
            Some(end) => &mark[end + 3..],
            None if mark.starts_with(':') => {
                out.push(':');
                &mark[1..]
            }
            None => &mark[1..],
        };
    }
    out.push_str(rest);
    out.replace('!', "")
}

fn title_case(name: &str) -> String {
    let mut letters = name.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// The text without the backslashes that keep marks from meaning anything.
fn unescaped(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            out.push(letter);
            continue;
        }
        match letters.next() {
            Some(next) if next.is_whitespace() => {}
            Some(next) => out.push(next),
            None => out.push('\\'),
        }
    }
    Cow::Owned(out)
}

/// The characters a `unicode` directive names by their numbers.
fn unicode(value: &str) -> String {
    let value = value.split(" .. ").next().unwrap_or("");
    value
        .split_whitespace()
        .map(|word| {
            let digits = ["0x", "U+", "u+", "\\x", "\\u", "x", "&#x"]
                .iter()
                .find_map(|prefix| word.strip_prefix(prefix))
                .map(|digits| u32::from_str_radix(digits.trim_end_matches(';'), 16).ok())
                .unwrap_or_else(|| word.parse().ok());
            match digits.and_then(char::from_u32) {
                Some(character) => character.to_string(),
                None => word.to_owned(),
            }
        })
        .collect()
}

/// Whether a mark after `before` and in front of `next` may open anything.
fn opens(before: Option<char>, next: Option<char>) -> bool {
    let Some(next) = next.filter(|next| !next.is_whitespace()) else {
        return false;
    };
    let Some(before) = before else {
        return true;
    };
    // A mark in quotes or brackets by itself is only that.
    let quoted = matches!(
        (before, next),
        ('"', '"') | ('\'', '\'') | ('(', ')') | ('[', ']') | ('{', '}') | ('<', '>')
    );
    !quoted
        && (before.is_whitespace()
            || "-:/'\"<([{".contains(before)
            || (!before.is_ascii() && !before.is_alphanumeric()))
}

/// Whether what follows the end of marked text may.
fn closes(next: Option<char>) -> bool {
    next.is_none_or(|next| {
        next.is_whitespace()
            || "'\")]}>-/\\:.,;!?".contains(next)
            || (!next.is_ascii() && !next.is_alphanumeric())
    })
}

/// Where the text from `start` ends in `mark`; with `escapes`, a backslash keeps a mark from ending it.
fn closing(text: &str, start: usize, mark: &str, escapes: bool) -> Option<usize> {
    let mut from = start;
    loop {
        let at = from + text.get(from..)?.find(mark)?;
        let before = text[..at].chars().next_back();
        let after = &text[at + mark.len()..];
        let escaped = escapes && {
            let slashes = text[start..at]
                .bytes()
                .rev()
                .take_while(|byte| *byte == b'\\');
            slashes.count() % 2 == 1
        };
        // A backquote may have `_` or a role after it, and a bar `_`.
        let ends = closes(after.chars().next())
            || (mark == "`" && after.starts_with(['_', ':']))
            || (mark == "|" && after.starts_with('_'));
        let filled = at > start && before.is_some_and(|before| !before.is_whitespace());
        if filled && !escaped && ends {
            return Some(at);
        }
        from = at + 1;
        while !text.is_char_boundary(from) {
            from += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::page::outline_of as shown;
    use super::*;

    fn read(text: &str) -> String {
        shown(&parse(text, Path::new("test.rst")).items)
    }

    #[test]
    fn reads_the_blocks_of_a_document() {
        let text = "Title\n=====\nPart\n----\n\nText *a* **b** ``c``::\n\n  code\n    more\n\n\
                    * one\n* two\n\n  still two\n\n#. first\n#. second\n\nterm : kind\n  meaning\n";
        assert_eq!(
            read(text),
            "h1 Title\nh2 Part\np Text /a/ *b* `c`:\ncode code|  more\n\
             ul[p one][p two;p still two]\nol1[p first][p second]\ndl{*term* : /kind/: p meaning}"
        );
    }

    #[test]
    fn numbers_lists_as_they_are_marked() {
        assert_eq!(
            read("(2) two\n(3) three\n\n    iv. four\n    v.  five\n"),
            "ol[(2) p two][(3) p three;ol[iv. p four][v. p five]]"
        );
        // A sentence that starts with a letter and a period is not a list.
        assert_eq!(
            read("A. Einstein was\na physicist."),
            "p A. Einstein was a physicist."
        );
    }

    #[test]
    fn links_go_where_their_targets_say() {
        let text = "See `here`_, `there <http://a.b/>`_, one__ and Intro_.\n\n\
                    .. _here: http://x.y/\n__ http://z/\n\nIntro\n=====\n\nx nowhere_ y";
        assert_eq!(
            read(text),
            "p See [here](http://x.y/), [there](http://a.b/), [one](http://z/) and [Intro](#intro).\n\
             h1 Intro\np x nowhere y"
        );
    }

    #[test]
    fn tables_keep_their_spans() {
        let grid = "+-----+---+\n| a   | b |\n+==+==+===+\n| c| d| e |\n|  +--+---+\n|  | f    |\n+--+------+\n";
        assert_eq!(read(grid), "table\n # *a*<2> | *b*\n c | d | e\n  | f<2>");
        let simple = "=====  =====\nA and B\n------------\na      b\n=====  =====\n1      2\n       3\n=====  =====\n";
        assert_eq!(
            read(simple),
            "table\n # *A and B*<2>\n # *a* | *b*\n 1 | 2 3"
        );
    }

    #[test]
    fn directives_show_what_they_hold() {
        let text = ".. note:: Mind\n   this.\n\n.. foo:: bar\n   :x: y\n\n   Text.\n\n\
                    .. class:: Thing(a)\n\n   A thing.\n\n.. comment\n\n:class:`~a.Thing` :pep:`8`";
        assert_eq!(
            read(text),
            "note[p *Note*;p Mind this.]\ndl{/foo: /*`bar`*: p Text.}\n\
             dl{/class /*`Thing(a)`*: p A thing.}\n\
             p `Thing` [PEP 8](https://peps.python.org/pep-0008/)"
        );
    }

    #[test]
    fn footnotes_are_numbered() {
        assert_eq!(
            read("a [#]_ b [1]_ c [#x]_\n\n.. [1] One\n.. [#] Two\n.. [#x] Three"),
            "p a [[2]](#note-2) b [[1]](#note-1) c [[3]](#note-3)\n\
             ol0[[1] p One][[2] p Two][[3] p Three]"
        );
    }

    #[test]
    fn substitutions_and_roles() {
        let text =
            ".. |v| replace:: 1.2\n.. role:: x(sup)\n\n|v| x\\ :x:`2` H\\ :sub:`2`\\ O |none|";
        assert_eq!(read(text), "p 1.2 x² H₂O |none|");
    }

    #[test]
    fn includes_stay_in_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let inner = folder.path().join("docs");
        std::fs::create_dir(&inner).unwrap();
        std::fs::write(folder.path().join("secret.txt"), "secret").unwrap();
        std::fs::write(inner.join("part.txt"), "Part\n\n.. include:: part.txt\n").unwrap();
        let read = |text: &str| shown(&parse(text, &inner.join("a.rst")).items);
        assert_eq!(
            read(".. include:: ../secret.txt"),
            "cap `.. include:: ../secret.txt`"
        );
        // One that includes itself ends.
        let own = read(".. include:: part.txt");
        assert_eq!(own.matches("p Part").count(), INCLUDES);
    }

    #[test]
    fn any_text_is_read() {
        let text = "T\n=\n\n* a\n\n  - b *c* `d <e>`_ :f:`g` |h| [1]_\n\n+--+--+\n| a| b|\n+--+--+\n\n\
                    ===  ===\na    é\n===  ===\n\n.. csv-table:: x\n   :header: a,b\n\n   \"1\",\"2\n\n\
                    .. |h| image:: é.png\n.. [1] n\n(i) x\n(ii) y\n\n--opt=x  é\n\n| l\n|   m\n";
        page::mangled(text, |text| {
            parse(text, Path::new("a.rst"));
        });
        // Nesting, however deep, and marks that never end.
        for piece in ["* ", "(1) ", ":a: ", "   ", ".. note:: "] {
            parse(&piece.repeat(20_000), Path::new("a.rst"));
        }
        let steps: String = (0..3000)
            .map(|at| format!("{}* a\n\n", "  ".repeat(at)))
            .collect();
        parse(&steps, Path::new("a.rst"));
        for piece in ["*a ", "`a ", "**a", ":a:`b ", "|a ", "[a ", "a_ ", "``a"] {
            parse(&piece.repeat(100_000), Path::new("a.rst"));
        }
        parse(&"+-".repeat(50_000), Path::new("a.rst"));
        parse(&"+-+-+-+-+\n| | | | |\n".repeat(20_000), Path::new("a.rst"));
    }
}
