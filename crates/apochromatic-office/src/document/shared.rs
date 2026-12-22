//! What every page of a document needs and nothing changes: the body text,
//! styles, numbering, theme, settings, headers, footers and notes.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use apochromatic_fonts::{Face, FontBook, Style};

use super::body::{Env, blocks};
use super::drawing::Drawing;
use super::model::Block;
use super::numbering::Numbering;
use super::props::{NoteNumbers, PartKind, PartWhich, SectPr, parse_sectpr};
use super::styles::Styles;
use super::vml;
use super::xml::{Event, Reader};
use crate::color::{Palette, hex};
use crate::package::{self, Node, Package, Relations, attr_ns, children};
use crate::slide::{EmbeddedFont, EmbeddedFonts, Fonts};
use crate::types::Color;
use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct Settings {
    pub default_tab: f32,
    pub even_odd: bool,
    pub compat_mode: u32,
    /// How footnotes and endnotes are numbered.
    pub notes: [NoteNumbers; 2],
    /// The languages whose fonts of the theme East Asian text and complex
    /// scripts take.
    pub languages: [String; 2],
    /// Pages show the document's background colour.
    pub background: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_tab: 36.0,
            even_odd: false,
            compat_mode: 12,
            notes: Default::default(),
            languages: Default::default(),
            background: false,
        }
    }
}

impl Settings {
    fn parse(text: &str) -> Self {
        let mut settings = Settings::default();
        let mut reader = Reader::new(text);
        let mut notes = None::<usize>;
        loop {
            match reader.next() {
                Event::Start(tag) => match tag.local() {
                    "footnotePr" => notes = Some(0),
                    "endnotePr" => notes = Some(1),
                    _ => {}
                },
                Event::Empty(tag) => match tag.local() {
                    "defaultTabStop" => {
                        if let Some(v) = tag.num("val").filter(|v| *v > 0.0) {
                            settings.default_tab = v / 20.0;
                        }
                    }
                    "themeFontLang" => {
                        settings.languages = ["eastAsia", "bidi"]
                            .map(|key| tag.attr(key).unwrap_or_default().trim().to_string());
                    }
                    "evenAndOddHeaders" => settings.even_odd = tag.on("val"),
                    "compatSetting" => {
                        if tag.attr("name").as_deref() == Some("compatibilityMode") {
                            settings.compat_mode = tag.int("val").unwrap_or(12).clamp(0, 99) as u32;
                        }
                    }
                    "displayBackgroundShape" => settings.background = tag.on("val"),
                    "numFmt" | "numStart" | "numRestart" => {
                        if let Some(kind) = notes {
                            settings.notes[kind].apply(&tag);
                        }
                    }
                    _ => {}
                },
                Event::End(name) => {
                    if name.ends_with("notePr") {
                        notes = None;
                    }
                }
                Event::Eof => return settings,
                Event::Text(_) => {}
            }
        }
    }
}

/// The body, a header, a footer or the notes, with its relationships.
#[derive(Debug)]
pub struct PartText {
    pub text: Arc<str>,
    pub rels: Arc<Relations>,
    /// The namespaces its root element declares.
    namespaces: OnceLock<String>,
}

impl PartText {
    pub fn new(text: Arc<str>, rels: Arc<Relations>) -> Self {
        Self {
            text,
            rels,
            namespaces: OnceLock::new(),
        }
    }

    /// The element between two places as a document of its own, inside a root
    /// that declares the names it uses, and where in it the element starts.
    pub fn element(&self, start: usize, end: usize) -> (String, usize) {
        let source = self.text.get(start..end).unwrap_or("");
        let known = self.namespaces.get_or_init(|| declared(&self.text));
        let mut out = format!("<part {known}");
        for prefix in prefixes(source) {
            if !known.contains(&format!("xmlns:{prefix}=")) {
                let _ = write!(out, " xmlns:{prefix}=\"urn:{prefix}/relationships\"");
            }
        }
        out.push('>');
        let offset = out.len();
        out.push_str(source);
        out.push_str("</part>");
        (out, offset)
    }
}

/// The namespace declarations of the root element.
fn declared(text: &str) -> String {
    let mut reader = Reader::new(text);
    loop {
        match reader.next() {
            Event::Start(tag) => return tag.declarations(),
            Event::Eof => return String::new(),
            _ => {}
        }
    }
}

/// Every name in `text` that has a colon after it, which takes in all the
/// prefixes; what is not one does no harm.
fn prefixes(text: &str) -> Vec<&str> {
    let mut found: Vec<&str> = Vec::new();
    for (at, _) in text.match_indices(':') {
        let name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let head = &text[..at];
        let start = head
            .char_indices()
            .rev()
            .take_while(|(_, c)| name(*c))
            .last()
            .map_or(at, |(start, _)| start);
        let prefix = &head[start..];
        let usable = prefix.starts_with(|c: char| c.is_ascii_alphabetic())
            && !prefix.to_ascii_lowercase().starts_with("xml");
        if usable && prefix.len() < 32 && !found.contains(&prefix) && found.len() < 64 {
            found.push(prefix);
        }
    }
    found
}

/// What stands in for each font of the table when it is not installed: the
/// other name it gives, then the common font of its kind, as Word has it.
fn stand_ins(package: &Package, part: &str) -> HashMap<String, Vec<String>> {
    let mut found = HashMap::new();
    let text = package.text(part);
    let Some(document) = text.as_deref().and_then(package::parse) else {
        return found;
    };
    for font in children(document.root_element(), "font").take(2_000) {
        let named = |node: Node<'_>, key: &str| {
            let found = node.attributes().find(|a| a.name() == key)?;
            Some(found.value().to_string())
        };
        let value = |name: &str| named(package::child(font, name)?, "val");
        let Some(name) = named(font, "name") else {
            continue;
        };
        let mut names: Vec<String> = value("altName")
            .unwrap_or_default()
            .split([',', ';'])
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect();
        names.extend(common_font(
            value("family").as_deref(),
            value("panose1").as_deref(),
            value("pitch").as_deref(),
        ));
        if !names.is_empty() {
            found.insert(name.to_lowercase(), names);
        }
    }
    found
}

/// The font everyone has of the kind a font table states.
fn common_font(family: Option<&str>, panose: Option<&str>, pitch: Option<&str>) -> Option<String> {
    let digit = |at: usize| u8::from_str_radix(panose?.get(at..at + 2)?, 16).ok();
    let name = match (family, digit(0), digit(2)) {
        (Some("modern"), ..) if pitch == Some("fixed") => "Courier New",
        (Some("roman"), ..) | (Some("auto") | None, Some(2), Some(2..=10)) => "Times New Roman",
        (Some("swiss"), ..) | (Some("auto") | None, Some(2), Some(11..=15)) => "Arial",
        _ => return None,
    };
    Some(name.to_string())
}

/// The fonts saved in the document, from its font table.
fn embedded_fonts(package: &Package, part: &str) -> EmbeddedFonts {
    let mut found = EmbeddedFonts::new();
    let Some(text) = package.text(part).filter(|text| text.contains(":embed")) else {
        return found;
    };
    let relations = package.relations(part);
    let Some(document) = package::parse(&text) else {
        return found;
    };
    for font in children(document.root_element(), "font") {
        let value = |name: &str| {
            font.attributes()
                .find(|a| a.name() == name)
                .map(|a| a.value())
        };
        let Some(name) = value("name") else { continue };
        let kinds = [
            "embedRegular",
            "embedBold",
            "embedItalic",
            "embedBoldItalic",
        ];
        let files = kinds.map(|kind| {
            let node = package::child(font, kind)?;
            let key = node.attributes().find(|a| a.name() == "fontKey")?.value();
            Some(EmbeddedFont {
                part: relations.part(attr_ns(node, "id")?)?.to_string(),
                key: font_key(key),
            })
        });
        if files.iter().any(Option::is_some) {
            found.insert(name.to_lowercase(), files);
        }
    }
    found
}

/// The bytes a font file is mixed with: its GUID read from the end.
fn font_key(guid: &str) -> Option<[u8; 16]> {
    let digits: Vec<u8> = guid
        .chars()
        .filter_map(|c| c.to_digit(16))
        .map(|digit| digit as u8)
        .collect();
    let mut key: [u8; 16] = digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[high, low]| high << 4 | low)
        .collect::<Vec<u8>>()
        .try_into()
        .ok()?;
    key.reverse();
    Some(key)
}

#[derive(Default)]
struct Scan {
    at: usize,
    found: Vec<SectPr>,
    done: bool,
}

/// A notes part and where each note starts in it.
type Notes = (Option<Arc<PartText>>, HashMap<i64, NoteAt>);

/// Where a table's rows start, whether that is in the endnotes, and the width
/// of the column it is in.
type TableKey = (usize, bool, u32);

/// A note's place in its part.
#[derive(Clone, Copy)]
struct NoteAt {
    start: usize,
}

pub struct Shared {
    pub package: Arc<Package>,
    pub body: Arc<PartText>,
    pub styles: Styles,
    pub numbering: Numbering,
    pub theme: Palette,
    /// The text of the theme part, for the effects that shapes name.
    pub theme_part: Option<Arc<str>>,
    /// The colour of every page.
    pub background: Option<Color>,
    /// The shades or the picture over that colour.
    pub background_fill: Option<Arc<Drawing>>,
    pub settings: Settings,
    pub fonts: Fonts,
    pub stated_pages: Option<u32>,
    scan: Mutex<Scan>,
    parts: Mutex<HashMap<String, Option<Arc<PartText>>>>,
    footnotes: OnceLock<Notes>,
    endnotes: OnceLock<Notes>,
    endnote_order: OnceLock<Vec<(i64, u32)>>,
    heights: Mutex<HashMap<(i64, bool, u32), f32>>,
    widths: Mutex<HashMap<TableKey, Arc<Vec<f32>>>>,
}

impl Shared {
    pub fn open(package: Arc<Package>, book: Arc<FontBook>) -> Result<Self> {
        let main = package
            .relations("")
            .of_kind("officeDocument")
            .map_or_else(|| "word/document.xml".to_string(), str::to_string);
        let text = package
            .text(&main)
            .ok_or_else(|| Error::Invalid("the file has no document part".into()))?;
        if !text.contains("<w:body") && !text.contains(":body") && !text.contains("<body") {
            return Err(Error::Invalid("the document part has no body".into()));
        }
        let rels = package.relations(&main);
        let kind = |name: &str| rels.of_kind(name).map(str::to_string);
        let settings = kind("settings")
            .and_then(|part| package.text(&part))
            .map(|text| Settings::parse(&text))
            .unwrap_or_default();
        let theme_part = kind("theme").and_then(|part| package.text(&part));
        let theme = theme_part
            .as_deref()
            .and_then(package::parse)
            .map(|document| {
                let [east, complex] = &settings.languages;
                let root = document.root_element();
                Palette::from_theme(root).with_languages(root, east, complex)
            })
            .unwrap_or_default();
        let styles = kind("styles")
            .and_then(|part| package.text(&part))
            .map(|text| Styles::parse(&text, &theme))
            .unwrap_or_default();
        let numbering = kind("numbering")
            .and_then(|part| package.text(&part))
            .map(|text| Numbering::parse(&text, &theme))
            .unwrap_or_default();
        let font_table = kind("fontTable");
        let embedded = font_table
            .as_deref()
            .map(|part| embedded_fonts(&package, part))
            .unwrap_or_default();
        let stand_ins = font_table
            .as_deref()
            .map(|part| stand_ins(&package, part))
            .unwrap_or_default();
        let background = settings.background.then(|| background_of(&text)).flatten();
        let stated_pages = package.text("docProps/app.xml").and_then(|text| {
            let at = text.find("<Pages>")? + 7;
            let end = text[at..].find('<')?;
            text[at..at + end].trim().parse().ok()
        });
        let body = Arc::new(PartText::new(text, rels));
        let background_fill = settings
            .background
            .then(|| {
                let head = &body.text[..body.text.find("<w:body")?];
                let start = head.find("<w:background")?;
                let end = head.find("</w:background>")? + "</w:background>".len();
                vml::background(&body, start, end).map(Arc::new)
            })
            .flatten();
        Ok(Self {
            fonts: Fonts::new(book, package.clone(), embedded).with_stand_ins(stand_ins),
            package,
            body,
            styles,
            numbering,
            theme,
            theme_part,
            background,
            background_fill,
            settings,
            stated_pages,
            scan: Mutex::default(),
            parts: Mutex::default(),
            footnotes: OnceLock::new(),
            endnotes: OnceLock::new(),
            endnote_order: OnceLock::new(),
            heights: Mutex::default(),
            widths: Mutex::default(),
        })
    }

    pub fn face(&self, family: &str, bold: bool, italic: bool) -> Arc<Face> {
        self.fonts.face(family, Style { bold, italic })
    }

    /// The properties of section `index`, found by reading ahead only as far
    /// as needed. The last section's are at the end of the body.
    pub fn section(&self, index: usize) -> SectPr {
        let mut scan = self.scan.lock().unwrap_or_else(PoisonError::into_inner);
        while scan.found.len() <= index && !scan.done {
            let from = scan.at;
            match self.body.text[from..].find("<w:sectPr") {
                Some(offset) => {
                    let at = from + offset;
                    let mut reader = Reader::from(&self.body.text, at);
                    let props = match reader.next() {
                        Event::Start(_) => parse_sectpr(&mut reader, &self.theme),
                        _ => SectPr::default(),
                    };
                    scan.at = reader.position();
                    scan.found.push(props);
                }
                None => scan.done = true,
            }
        }
        scan.found
            .get(index)
            .or(scan.found.last())
            .cloned()
            .unwrap_or_default()
    }

    /// A header or footer part named by a section's relationship id.
    pub fn part(&self, id: &str, rels: &Relations) -> Option<Arc<PartText>> {
        let name = rels.part(id)?.to_string();
        let mut parts = self.parts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = parts.get(&name) {
            return found.clone();
        }
        let loaded = self
            .package
            .text(&name)
            .map(|text| Arc::new(PartText::new(text, self.package.relations(&name))));
        parts.insert(name, loaded.clone());
        loaded
    }

    /// The header or footer a section shows on a page, taking what an
    /// earlier section says where it says nothing.
    pub fn header_footer(
        &self,
        sections: &[SectPr],
        index: usize,
        kind: PartKind,
        which: PartWhich,
    ) -> Option<Arc<PartText>> {
        for section in sections.iter().take(index + 1).rev() {
            if let Some((_, _, id)) = section
                .parts
                .iter()
                .find(|(k, w, _)| *k == kind && *w == which)
            {
                return self.part(id, &self.body.rels);
            }
        }
        None
    }

    fn notes(&self, end: bool) -> &Notes {
        let cell = if end { &self.endnotes } else { &self.footnotes };
        cell.get_or_init(|| {
            let wanted = if end { "endnotes" } else { "footnotes" };
            let Some(name) = self.body.rels.of_kind(wanted).map(str::to_string) else {
                return (None, HashMap::new());
            };
            let Some(text) = self.package.text(&name) else {
                return (None, HashMap::new());
            };
            let tag = if end { "<w:endnote " } else { "<w:footnote " };
            let mut index = HashMap::new();
            let mut from = 0;
            while let Some(found) = text[from..].find(tag) {
                let start = from + found;
                let mut reader = Reader::from(&text, start);
                if let Event::Start(open) = reader.next()
                    && let Some(id) = open.int("id")
                {
                    index.insert(id, NoteAt { start });
                }
                from = start + tag.len();
                if index.len() > 200_000 {
                    break;
                }
            }
            let part = Arc::new(PartText::new(text, self.package.relations(&name)));
            (Some(part), index)
        })
    }

    /// The part that holds the endnotes and where the text of the `n`th one
    /// in the body starts in it, with the number it has: 0 when its author
    /// typed the mark.
    pub fn endnote(&self, n: usize) -> Option<(&Arc<PartText>, usize, u32)> {
        let (part, index) = self.notes(true);
        let part = part.as_ref()?;
        let order = self
            .endnote_order
            .get_or_init(|| endnote_order(&self.body.text));
        let (id, number) = order.get(n)?;
        let mut reader = Reader::from(&part.text, index.get(id)?.start);
        matches!(reader.next(), Event::Start(_)).then(|| (part, reader.position(), *number))
    }

    /// The blocks of a header or footer part.
    pub fn part_blocks(&self, part: &Arc<PartText>, env: &Env<'_>) -> Vec<Block> {
        blocks(&mut Reader::new(&part.text), &env.of_part(part))
    }

    pub fn note_height_cached(&self, key: (i64, bool, u32)) -> Option<f32> {
        let heights = self.heights.lock().unwrap_or_else(PoisonError::into_inner);
        heights.get(&key).copied()
    }

    pub fn note_height_store(&self, key: (i64, bool, u32), height: f32) {
        let mut heights = self.heights.lock().unwrap_or_else(PoisonError::into_inner);
        if heights.len() < 100_000 {
            heights.insert(key, height);
        }
    }

    /// The column widths found for the table at a place in the text, in a
    /// column of text of some width.
    pub fn widths_cached(&self, key: TableKey) -> Option<Arc<Vec<f32>>> {
        let widths = self.widths.lock().unwrap_or_else(PoisonError::into_inner);
        widths.get(&key).cloned()
    }

    pub fn widths_store(&self, key: TableKey, found: Arc<Vec<f32>>) {
        let mut widths = self.widths.lock().unwrap_or_else(PoisonError::into_inner);
        if widths.len() < 100_000 {
            widths.insert(key, found);
        }
    }

    /// The paragraphs of a footnote or endnote.
    pub fn note(&self, id: i64, end: bool, env: &Env<'_>) -> Option<Vec<Block>> {
        let (part, index) = self.notes(end);
        let part = part.as_ref()?;
        let at = index.get(&id)?;
        let mut reader = Reader::from(&part.text, at.start);
        match reader.next() {
            Event::Start(_) => Some(blocks(&mut reader, &env.of_part(part))),
            _ => Some(Vec::new()),
        }
    }
}

/// The colour of `w:background`, which stands before the body.
fn background_of(text: &str) -> Option<Color> {
    let mut reader = Reader::new(text);
    loop {
        match reader.next() {
            Event::Start(tag) | Event::Empty(tag) if tag.local() == "background" => {
                return tag.attr("color").and_then(|text| hex(&text));
            }
            Event::Start(tag) if tag.local() == "body" => return None,
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// The ids of the endnotes in the order the body refers to them.
fn endnote_order(text: &str) -> Vec<(i64, u32)> {
    let mut found = Vec::new();
    let mut number = 0;
    let mut from = 0;
    while let Some(at) = text[from..].find("<w:endnoteReference ") {
        let mut reader = Reader::from(text, from + at);
        if let Event::Start(tag) | Event::Empty(tag) = reader.next()
            && let Some(id) = tag.int("id")
        {
            let custom = tag.attr("customMarkFollows").is_some() && tag.on("customMarkFollows");
            number += u32::from(!custom);
            found.push((id, if custom { 0 } else { number }));
        }
        from = reader.position();
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_font_gives_way_to_the_common_one_of_its_kind() {
        let font = |family, panose| common_font(Some(family), Some(panose), Some("variable"));
        assert_eq!(font("swiss", "").as_deref(), Some("Arial"));
        let serif = font("auto", "02020603050405020304");
        assert_eq!(serif.as_deref(), Some("Times New Roman"));
        assert_eq!(font("auto", "00000000000000000000"), None);
        assert_eq!(font("script", "0é"), None);
    }

    #[test]
    fn a_font_key_is_its_guid_from_the_end() {
        let key = font_key("{1DFC2C9C-0B1F-4F8A-9D77-0123456789AB}").unwrap();
        assert_eq!(key[0], 0xAB);
        assert_eq!(key[15], 0x1D);
        assert!(font_key("{12}").is_none());
    }

    #[test]
    fn an_element_is_read_with_the_names_its_part_declares() {
        let text = r#"<w:a xmlns:w="urn:w" other="1"><w:b x:id="7">t</w:b></w:a>"#;
        let part = PartText::new(Arc::from(text), Arc::default());
        let start = text.find("<w:b").unwrap();
        let (xml, offset) = part.element(start, start + 21);
        assert_eq!(&xml[offset..offset + 4], "<w:b");
        let document = package::parse(&xml).unwrap();
        let node = document.root_element().first_element_child().unwrap();
        assert_eq!(attr_ns(node, "id"), Some("7"));
    }
}
