//! MOBI, AZW and AZW3: the books of Mobipocket and Kindle. The old kind is
//! one long page whose links lead to bytes of it; the new kind (KF8) is an
//! EPUB cut into fragments. A file may hold both, and then the new one is
//! shown. MuPDF reads only some of the old kind.

use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use super::markup::{AT, Place, Target};
use super::mobi_index::{Packing, Records, Table, table, text, u16_at, u32_at};
use super::tokens::{Token, Tokens, attributes, decode, tidy, words};
use super::{About, Entry, MAX_ENTRIES, Result, Shelf, charset, invalid, open, outside, pack};
use crate::engine::{Document, Error};

const MAX_LINKS: usize = 500_000;
const NONE: usize = 0xffff_ffff;

/// Opens `path` as a MOBI book, or returns `None` when it is not one.
pub(crate) fn open_mobi(
    path: &Path,
    head: &[u8],
) -> crate::engine::Result<Option<Box<dyn Document>>> {
    if head.get(60..68) != Some(b"BOOKMOBI") {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
    open(|| take_apart(bytes)).map(Some)
}

struct Header {
    /// The record it is in, which the others are counted from.
    base: usize,
    packing: Packing,
    utf8: bool,
    version: usize,
    protected: bool,
    title: String,
    author: String,
    subject: String,
    date: String,
    language: String,
    right_to_left: bool,
    /// The first picture, among all records.
    pictures: usize,
    cover: Option<usize>,
    contents: Option<usize>,
    /// Where the new kind begins in a file with both.
    boundary: Option<usize>,
    flows: Option<usize>,
    fragments: Option<usize>,
    skeletons: Option<usize>,
}

fn read(bytes: &[u8], utf8: bool) -> String {
    charset::decode_as(bytes, if utf8 { "utf-8" } else { "windows-1252" })
}

impl Header {
    fn read(records: &Records, base: usize) -> Option<Self> {
        let record = records.get(base)?;
        if record.get(16..20) != Some(b"MOBI") {
            return None;
        }
        let length = u32_at(record, 20)?;
        // Fields after the end of a short header are other data.
        let field = |at: usize| {
            (at + 4 <= length.saturating_add(16))
                .then(|| u32_at(record, at))
                .flatten()
                .filter(|value| *value != NONE)
        };
        let utf8 = field(28) == Some(65001);
        let mut header = Self {
            base,
            packing: Packing {
                method: u16_at(record, 0)?,
                records: u16_at(record, 8)?,
                flags: field(240).unwrap_or(0),
                codes: field(112).unwrap_or(0),
                code_records: field(116).unwrap_or(0),
            },
            utf8,
            version: field(36).unwrap_or(0),
            protected: u16_at(record, 12)? != 0,
            title: String::new(),
            author: String::new(),
            subject: String::new(),
            date: String::new(),
            language: String::new(),
            right_to_left: false,
            pictures: field(108).unwrap_or(NONE),
            cover: None,
            contents: field(244),
            boundary: None,
            flows: field(192),
            fragments: field(248),
            skeletons: field(252),
        };
        if let (Some(at), Some(size)) = (field(84), field(88))
            && let Some(title) = at.checked_add(size).and_then(|end| record.get(at..end))
        {
            header.title = tidy(&decode(&read(title, utf8)));
        }
        if field(128).is_some_and(|flags| flags & 0x40 != 0) {
            header.read_more(record.get(length + 16..).unwrap_or(&[]));
        }
        Some(header)
    }

    /// The records after the header that say more about the book.
    fn read_more(&mut self, bytes: &[u8]) -> Option<()> {
        if !bytes.starts_with(b"EXTH") {
            return None;
        }
        let mut at = 12;
        for _ in 0..u32_at(bytes, 8)?.min(10_000) {
            let (kind, length) = (u32_at(bytes, at)?, u32_at(bytes, at + 4)?);
            let end = at.checked_add(length.max(8))?;
            let data = bytes.get(at + 8..end)?;
            let text = || tidy(&decode(&read(data, self.utf8)));
            let number = || u32_at(data, 0).filter(|value| *value != NONE);
            match kind {
                100 => {
                    if !self.author.is_empty() {
                        self.author.push_str(", ");
                    }
                    self.author = format!("{}{}", self.author, text());
                }
                105 if self.subject.is_empty() => self.subject = text(),
                106 => self.date = text(),
                121 => self.boundary = number(),
                201 => self.cover = number(),
                503 => self.title = text(),
                524 => self.language = text(),
                527 => self.right_to_left = data == b"rtl",
                _ => {}
            }
            at = end;
        }
        Some(())
    }
}

struct Mobi {
    records: Records,
    parts: Vec<Rc<str>>,
    pictures: usize,
    /// The parts of the text a new book keeps outside its chapters: style
    /// sheets and drawings.
    flows: Vec<Vec<u8>>,
    /// Where the text at each byte of an old book is, by its anchor.
    old: bool,
    /// The part each place of a new book is in.
    places: BTreeMap<String, usize>,
    /// The number of the cover's picture.
    cover: Option<usize>,
}

pub(super) fn take_apart(bytes: Vec<u8>) -> Result<(Box<dyn Shelf>, About)> {
    let damaged = || invalid("the book is damaged: its text cannot be read");
    let records = Records::new(bytes).ok_or_else(damaged)?;
    let first = Header::read(&records, 0).ok_or_else(damaged)?;
    if first.protected {
        return Err(invalid("the book is protected against copying"));
    }
    let second = first
        .boundary
        .and_then(|boundary| Header::read(&records, boundary))
        .filter(|header| header.version >= 8);
    let mut header = first;
    let mut made = None;
    if let Some(second) = second {
        made = new_book(&records, &second);
        if made.is_some() {
            header = Header {
                pictures: header.pictures,
                cover: second.cover.or(header.cover),
                ..second
            };
        }
    } else if header.version >= 8 {
        made = new_book(&records, &header);
    }
    let old = made.is_none();
    let made = match made {
        Some(made) => made,
        None => old_book(&records, &header).ok_or_else(damaged)?,
    };

    let mut about = About {
        format: if old { "MOBI" } else { "Kindle" },
        language: header.language,
        contents: made.contents,
        novel: !old,
        right_to_left: header.right_to_left,
        ..About::default()
    };
    about.properties.title = header.title;
    about.properties.author = header.author;
    about.properties.keywords = header.subject;
    about.properties.created = header.date;

    let mut book = Mobi {
        records,
        parts: made.parts,
        pictures: header.pictures,
        flows: made.flows,
        old,
        places: made.places,
        cover: header.cover.and_then(|cover| cover.checked_add(1)),
    };
    // The cover is kept apart from the text, which may show it too.
    if let Some(cover) = book.cover
        && book.picture(cover).is_some()
    {
        let start: String = book.parts[0].chars().take(3000).collect();
        if !start.contains("<img") && !start.contains("<image") {
            let picture =
                format!("<div align=\"center\"><img recindex=\"{cover}\"/></div><mbp:pagebreak/>");
            let text = &book.parts[0];
            // In the same part, so links into the book stay as they are.
            let at = super::markup::head(text).offset;
            book.parts[0] = format!("{}{picture}{}", &text[..at], &text[at..]).into();
        }
    }
    Ok((Box::new(book), about))
}

struct Made {
    parts: Vec<Rc<str>>,
    flows: Vec<Vec<u8>>,
    contents: Vec<Entry>,
    places: BTreeMap<String, usize>,
}

/// The start of the tag a byte is in, or the byte, so that nothing put
/// there breaks a tag or a character.
fn before_tag(text: &[u8], at: usize) -> usize {
    let mut at = at.min(text.len());
    let near = &text[at.saturating_sub(2000)..at];
    if let Some(open) = near.iter().rposition(|byte| *byte == b'<')
        && !near[open..].contains(&b'>')
    {
        return at - (near.len() - open);
    }
    while at > 0 && text.get(at).is_some_and(|byte| byte & 0xc0 == 0x80) {
        at -= 1;
    }
    at
}

/// Puts an anchor before each of the places.
fn with_anchors(text: &[u8], places: &BTreeMap<usize, Vec<String>>) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + places.len() * 32);
    let mut done = 0;
    for (at, names) in places {
        let at = before_tag(text, *at).max(done);
        out.extend(&text[done..at]);
        done = at;
        for name in names {
            out.extend(format!("<{AT} n=\"{name}\"/>").as_bytes());
        }
    }
    out.extend(&text[done..]);
    out
}

fn find(text: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let first = *needle.first()?;
    let mut at = from;
    loop {
        at += text.get(at..)?.iter().position(|byte| *byte == first)?;
        if text.get(at..)?.starts_with(needle) {
            return Some(at);
        }
        at += 1;
    }
}

fn old_book(records: &Records, header: &Header) -> Option<Made> {
    let raw = text(records, header.base, &header.packing)?;
    let mut contents = header
        .contents
        .and_then(|first| table(records, header.base.checked_add(first)?))
        .map(|table| {
            entries(&table, header.utf8, |row| {
                Some(place_at(0, row.value(1, 0)?))
            })
        })
        .unwrap_or_default();
    if contents.is_empty() {
        contents = listed_contents(&raw, header.utf8);
    }

    // Every byte something leads to.
    let mut places: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut at = 0;
    while let Some(found) = find(&raw, b"filepos=", at) {
        at = found + 8;
        if let Some(place) = digits(&raw[at..])
            && places.len() < MAX_LINKS
        {
            places.insert(place, vec![place.to_string()]);
        }
    }
    let mut listed: Vec<&Entry> = contents.iter().collect();
    while let Some(entry) = listed.pop() {
        if let Some(id) = entry.place.as_ref().and_then(|place| place.id.as_ref())
            && let Ok(place) = id.parse()
        {
            places.insert(place, vec![id.to_string()]);
        }
        listed.extend(&entry.children);
    }
    places.retain(|place, _| *place < raw.len());
    let text = read(&with_anchors(&raw, &places), header.utf8);
    if text.trim().is_empty() {
        return None;
    }
    Some(Made {
        parts: vec![text.into()],
        flows: Vec::new(),
        contents,
        places: BTreeMap::new(),
    })
}

fn digits(bytes: &[u8]) -> Option<usize> {
    let bytes = bytes
        .strip_prefix(b"\"")
        .or_else(|| bytes.strip_prefix(b"'"))
        .unwrap_or(bytes);
    let count = bytes
        .iter()
        .take(12)
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    std::str::from_utf8(&bytes[..count]).ok()?.parse().ok()
}

fn place_at(part: usize, at: usize) -> Place {
    Place {
        part,
        id: Some(at.to_string().into()),
    }
}

/// The links of the page the file calls its table of contents.
fn listed_contents(raw: &[u8], utf8: bool) -> Vec<Entry> {
    let start = read(&raw[..raw.len().min(20_000)], utf8);
    let at = Tokens::new(&start, 0).take(2000).find_map(|token| {
        let Token::Start {
            name,
            attributes: list,
            ..
        } = token
        else {
            return None;
        };
        let list = attributes(list);
        let value = |wanted| {
            list.iter()
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value.as_str())
        };
        (name == "reference" && value("type") == Some("toc"))
            .then(|| value("filepos")?.parse::<usize>().ok())
            .flatten()
    });
    let Some(page) = at.and_then(|at| raw.get(before_tag(raw, at)..)) else {
        return Vec::new();
    };
    let end = find(page, b"pagebreak", 0).unwrap_or(page.len());
    let page = read(&page[..end.min(4 << 20)], utf8);
    let mut entries = Vec::new();
    let mut rest = page.as_str();
    while let Some(at) = rest.find("<a ")
        && entries.len() < MAX_ENTRIES
    {
        rest = &rest[at..];
        let mut tokens = Tokens::new(rest, 0);
        let Some(Token::Start {
            attributes: list, ..
        }) = tokens.next()
        else {
            break;
        };
        let place = attributes(list)
            .into_iter()
            .find(|(name, _)| name == "filepos")
            .and_then(|(_, value)| value.parse().ok());
        rest = &rest[tokens.at..];
        let label = &rest[..rest.find("</a").unwrap_or(rest.len())];
        let title = words(label);
        if let Some(place) = place
            && !title.is_empty()
        {
            entries.push(Entry {
                title,
                place: Some(place_at(0, place)),
                children: Vec::new(),
            });
        }
    }
    entries
}

/// The contents from their table, whose rows give their depth.
fn entries(
    table: &Table,
    utf8: bool,
    place: impl Fn(&super::mobi_index::Row) -> Option<Place>,
) -> Vec<Entry> {
    struct Item {
        entry: Entry,
        parent: Option<usize>,
    }
    let mut items: Vec<Item> = table
        .rows
        .iter()
        .take(MAX_ENTRIES)
        .enumerate()
        .map(|(index, row)| {
            let label = row.value(3, 0).and_then(|at| table.labels.get(&at));
            Item {
                entry: Entry {
                    title: label
                        .map(|label| tidy(&decode(&read(label, utf8))))
                        .unwrap_or_default(),
                    place: place(row),
                    children: Vec::new(),
                },
                // Rows come by depth, so a parent is before its children.
                parent: row.value(21, 0).filter(|parent| *parent < index),
            }
        })
        .collect();
    let mut top = Vec::new();
    while let Some(mut item) = items.pop() {
        item.entry.children.reverse();
        match item.parent {
            Some(parent) => items[parent].entry.children.push(item.entry),
            None => top.push(item.entry),
        }
    }
    top.reverse();
    top
}

/// Numbers in the addresses of new books have 32 digits.
fn base32(text: &str) -> Option<usize> {
    let mut value: usize = 0;
    for c in text.chars() {
        let digit = c.to_digit(32)?;
        value = value.checked_mul(32)?.checked_add(digit as usize)?;
    }
    (!text.is_empty()).then_some(value)
}

/// `kindle:pos:fid:0001:off:0000000012` as a fragment and a byte in it.
fn position(address: &str) -> Option<(usize, usize)> {
    let (fragment, rest) = address
        .trim()
        .strip_prefix("kindle:pos:fid:")?
        .split_once(":off:")?;
    let digits = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    Some((base32(fragment)?, base32(&rest[..digits])?))
}

fn anchor(fragment: usize, at: usize) -> String {
    format!("{fragment}-{at}")
}

fn new_book(records: &Records, header: &Header) -> Option<Made> {
    let raw = text(records, header.base, &header.packing)?;
    let record = |first: Option<usize>| header.base.checked_add(first?);

    // Chapters are the first flow of the text; the others belong to them.
    let mut flows: Vec<(usize, usize)> = Vec::new();
    if let Some(list) = record(header.flows).and_then(|index| records.get(index))
        && list.starts_with(b"FDST")
    {
        for index in 0..u32_at(list, 8)?.min(10_000) {
            let at = 12 + index * 8;
            let (Some(start), Some(end)) = (u32_at(list, at), u32_at(list, at + 4)) else {
                break;
            };
            flows.push((start.min(raw.len()), end.min(raw.len())));
        }
    }
    let skeletons = table(records, record(header.skeletons)?)?;
    let fragments = record(header.fragments)
        .and_then(|first| table(records, first))
        .unwrap_or(Table {
            rows: Vec::new(),
            labels: Default::default(),
        });

    let contents = record(header.contents)
        .and_then(|first| table(records, first))
        .map(|table| {
            entries(&table, header.utf8, |row| {
                let name = anchor(row.value(6, 0)?, row.value(6, 1).unwrap_or(0));
                Some(Place {
                    part: 0,
                    id: Some(name.into()),
                })
            })
        })
        .unwrap_or_default();

    // The bytes of each fragment that something leads to.
    let mut wanted: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut count = 0;
    let mut want = |fragment: usize, at: usize| {
        count += 1;
        if count < MAX_LINKS {
            wanted.entry(fragment).or_default().push(at);
        }
    };
    let mut at = 0;
    while let Some(found) = find(&raw, b"kindle:pos:fid:", at) {
        at = found + 15;
        let address = String::from_utf8_lossy(&raw[found..raw.len().min(found + 60)]);
        if let Some((fragment, at)) = position(&address) {
            want(fragment, at);
        }
    }
    let mut listed: Vec<&Entry> = contents.iter().collect();
    while let Some(entry) = listed.pop() {
        if let Some(id) = entry.place.as_ref().and_then(|place| place.id.as_ref())
            && let Some((fragment, at)) = id.split_once('-')
            && let (Ok(fragment), Ok(at)) = (fragment.parse(), at.parse())
        {
            want(fragment, at);
        }
        listed.extend(&entry.children);
    }

    let mut parts: Vec<Rc<str>> = Vec::new();
    let mut places = BTreeMap::new();
    let mut next = 0;
    for skeleton in &skeletons.rows {
        let count = skeleton.value(1, 0).unwrap_or(0);
        let start = skeleton.value(6, 0)?;
        let length = skeleton.value(6, 1)?;
        let mut done = start.checked_add(length)?;
        let mut chapter = raw.get(start..done)?.to_vec();
        // Where each byte that is led to ends up in the chapter.
        let mut anchors: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let here = fragments.rows.get(next..).unwrap_or(&[]);
        for (index, fragment) in here.iter().enumerate().take(count) {
            let length = fragment.value(6, 1)?;
            let text = raw.get(done..done.checked_add(length)?)?;
            done += length;
            let into = fragment.name.trim().parse::<usize>().ok()?;
            let into = into.saturating_sub(start).min(chapter.len());
            // What lies after it moves along.
            let moved = anchors.split_off(&into);
            anchors.extend(moved.into_iter().map(|(at, names)| (at + length, names)));
            chapter.splice(into..into, text.iter().copied());
            let number = next + index;
            for at in wanted.get(&number).into_iter().flatten() {
                let name = anchor(number, *at);
                places.insert(name.clone(), parts.len());
                let names = anchors.entry(into + (*at).min(length)).or_default();
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        next += count;
        parts.push(read(&with_anchors(&chapter, &anchors), header.utf8).into());
        if parts.len() > 20_000 {
            break;
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut contents = contents;
    settle(&mut contents, &places, 0);
    Some(Made {
        parts,
        flows: flows
            .iter()
            .map(|(start, end)| raw.get(*start..*end).unwrap_or(&[]).to_vec())
            .collect(),
        contents,
        places,
    })
}

/// Fills in the part each entry leads to.
fn settle(entries: &mut [Entry], places: &BTreeMap<String, usize>, depth: usize) {
    for entry in entries {
        if let Some(place) = &mut entry.place
            && let Some(part) = place.id.as_ref().and_then(|id| places.get(&**id))
        {
            place.part = *part;
        }
        if depth < 32 {
            settle(&mut entry.children, places, depth + 1);
        }
    }
}

impl Mobi {
    /// A picture by its number, from 1.
    fn picture(&self, number: usize) -> Option<&[u8]> {
        let index = self.pictures.checked_add(number)?.checked_sub(1)?;
        (index < self.records.len())
            .then(|| self.records.get(index))
            .flatten()
    }
}

impl Shelf for Mobi {
    fn parts(&self) -> usize {
        self.parts.len()
    }

    fn text(&self, part: usize) -> Rc<str> {
        self.parts.get(part).cloned().unwrap_or_default()
    }

    fn resource(&self, _base: &str, address: &str) -> Option<(String, Rc<[u8]>)> {
        let address = address.trim();
        let number = |text: &str| {
            let end = text.find('?').unwrap_or(text.len());
            base32(&text[..end])
        };
        let bytes = if let Some(flow) = address.strip_prefix("kindle:flow:") {
            let flow = self.flows.get(number(flow)?)?;
            // A drawing that only frames a picture stands for it.
            if let Some(at) = find(flow, b"kindle:embed:", 0)
                && flow.windows(4).take(2000).any(|part| part == b"<svg")
            {
                let rest = &flow[at + 13..flow.len().min(at + 40)];
                let digits = rest
                    .iter()
                    .take_while(|byte| byte.is_ascii_alphanumeric())
                    .count();
                self.picture(base32(std::str::from_utf8(&rest[..digits]).ok()?)?)?
            } else {
                flow
            }
        } else if let Some(embedded) = address.strip_prefix("kindle:embed:") {
            self.picture(number(embedded)?)?
        } else {
            self.picture(address.parse().ok()?)?
        };
        Some((String::new(), bytes.into()))
    }

    fn target(&self, part: usize, address: &str) -> Option<Target> {
        if let Some((fragment, at)) = position(address) {
            let name = anchor(fragment, at);
            return Some(Target::Place(Place {
                part: *self.places.get(&name)?,
                id: Some(name.into()),
            }));
        }
        if self.old
            && let Ok(at) = address.trim().parse::<usize>()
        {
            return Some(Target::Place(place_at(0, at)));
        }
        if let Some(id) = address.trim().strip_prefix('#') {
            return Some(Target::Place(Place {
                part,
                id: Some(pack::percent_decode(id).into()),
            }));
        }
        outside(address)
    }

    fn mobi(&self) -> bool {
        self.old
    }

    fn is_cover(&self, _part: usize, _name: &str, bytes: &[u8]) -> bool {
        self.cover.and_then(|cover| self.picture(cover)) == Some(bytes)
    }
}
