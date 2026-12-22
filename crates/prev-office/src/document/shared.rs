//! What every page of a document needs and nothing changes: the body text,
//! styles, numbering, theme, settings, headers, footers and notes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use prev_fonts::{Face, FontBook, Style};

use super::body::{Env, blocks};
use super::model::Block;
use super::numbering::Numbering;
use super::props::{Name, PartKind, PartWhich, SectPr, parse_sectpr};
use super::styles::Styles;
use super::theme::Theme;
use super::xml::{Event, Reader};
use crate::package::{Package, Relations};
use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct Settings {
    pub default_tab: f32,
    pub even_odd: bool,
    pub compat_mode: u32,
    /// How footnotes and endnotes are numbered.
    pub note_format: [Name; 2],
    pub note_restart_each_page: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_tab: 36.0,
            even_odd: false,
            compat_mode: 12,
            note_format: [Arc::from("decimal"), Arc::from("lowerRoman")],
            note_restart_each_page: false,
        }
    }
}

impl Settings {
    pub fn note_formats(&self) -> [&str; 2] {
        [&self.note_format[0], &self.note_format[1]]
    }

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
                    "evenAndOddHeaders" => settings.even_odd = tag.on("val"),
                    "compatSetting" => {
                        if tag.attr("name").as_deref() == Some("compatibilityMode") {
                            settings.compat_mode = tag.int("val").unwrap_or(12).clamp(0, 99) as u32;
                        }
                    }
                    "numFmt" => {
                        if let (Some(kind), Some(v)) = (notes, tag.attr("val")) {
                            settings.note_format[kind] = Arc::from(v.as_ref());
                        }
                    }
                    "numRestart" if notes == Some(0) => {
                        settings.note_restart_each_page =
                            tag.attr("val").as_deref() == Some("eachPage");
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

/// A header, footer or notes part with its relationships.
pub struct PartText {
    pub text: Arc<str>,
    pub rels: Arc<Relations>,
}

/// The faces a document has asked for.
pub struct Fonts {
    book: Arc<FontBook>,
    cache: Mutex<HashMap<String, [Option<Arc<Face>>; 4]>>,
}

impl Fonts {
    fn new(book: Arc<FontBook>) -> Self {
        Self {
            book,
            cache: Mutex::default(),
        }
    }

    pub fn face(&self, family: &str, bold: bool, italic: bool) -> Arc<Face> {
        let slot = usize::from(bold) | usize::from(italic) << 1;
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(face) = cache.get(family).and_then(|row| row[slot].clone()) {
            return face;
        }
        drop(cache);
        let face = self.book.closest(family, Style { bold, italic });
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.entry(family.to_string()).or_default()[slot] = Some(face.clone());
        face
    }

    /// A face with `character`, `like` when it has it.
    pub fn covering(&self, character: char, like: &Arc<Face>) -> Arc<Face> {
        if like.has(character) {
            return like.clone();
        }
        self.book
            .with_character(character, like)
            .unwrap_or_else(|| like.clone())
    }
}

#[derive(Default)]
struct Scan {
    at: usize,
    found: Vec<SectPr>,
    done: bool,
}

/// A notes part and where each note starts in it.
type Notes = (Option<Arc<PartText>>, HashMap<i64, NoteAt>);

/// A note's place in its part.
#[derive(Clone, Copy)]
struct NoteAt {
    start: usize,
}

pub struct Shared {
    pub package: Arc<Package>,
    pub text: Arc<str>,
    pub rels: Arc<Relations>,
    pub styles: Styles,
    pub numbering: Numbering,
    pub theme: Theme,
    pub settings: Settings,
    pub fonts: Fonts,
    pub stated_pages: Option<u32>,
    scan: Mutex<Scan>,
    parts: Mutex<HashMap<String, Option<Arc<PartText>>>>,
    footnotes: OnceLock<Notes>,
    endnotes: OnceLock<Notes>,
    heights: Mutex<HashMap<(i64, bool, u32), f32>>,
    widths: Mutex<HashMap<(usize, u32), Arc<Vec<f32>>>>,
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
        let theme = kind("theme")
            .and_then(|part| package.text(&part))
            .map(|text| Theme::parse(&text))
            .unwrap_or_default();
        let styles = kind("styles")
            .and_then(|part| package.text(&part))
            .map(|text| Styles::parse(&text, &theme))
            .unwrap_or_default();
        let numbering = kind("numbering")
            .and_then(|part| package.text(&part))
            .map(|text| Numbering::parse(&text, &theme))
            .unwrap_or_default();
        let settings = kind("settings")
            .and_then(|part| package.text(&part))
            .map(|text| Settings::parse(&text))
            .unwrap_or_default();
        let stated_pages = package.text("docProps/app.xml").and_then(|text| {
            let at = text.find("<Pages>")? + 7;
            let end = text[at..].find('<')?;
            text[at..at + end].trim().parse().ok()
        });
        Ok(Self {
            package,
            text,
            rels,
            styles,
            numbering,
            theme,
            settings,
            fonts: Fonts::new(book),
            stated_pages,
            scan: Mutex::default(),
            parts: Mutex::default(),
            footnotes: OnceLock::new(),
            endnotes: OnceLock::new(),
            heights: Mutex::default(),
            widths: Mutex::default(),
        })
    }

    /// The properties of section `index`, found by reading ahead only as far
    /// as needed. The last section's are at the end of the body.
    pub fn section(&self, index: usize) -> SectPr {
        let mut scan = self.scan.lock().unwrap_or_else(PoisonError::into_inner);
        while scan.found.len() <= index && !scan.done {
            let from = scan.at;
            match self.text[from..].find("<w:sectPr") {
                Some(offset) => {
                    let at = from + offset;
                    let mut reader = Reader::from(&self.text, at);
                    let _ = reader.next();
                    let props = parse_sectpr(&mut reader);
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
        let loaded = self.package.text(&name).map(|text| {
            Arc::new(PartText {
                text,
                rels: self.package.relations(&name),
            })
        });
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
                return self.part(id, &self.rels);
            }
        }
        None
    }

    fn notes(&self, end: bool) -> &Notes {
        let cell = if end { &self.endnotes } else { &self.footnotes };
        cell.get_or_init(|| {
            let wanted = if end { "endnotes" } else { "footnotes" };
            let Some(name) = self.rels.of_kind(wanted).map(str::to_string) else {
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
            let part = Arc::new(PartText {
                text,
                rels: self.package.relations(&name),
            });
            (Some(part), index)
        })
    }

    /// The blocks of a header or footer part.
    pub fn part_blocks(&self, part: &PartText, env_base: &Env<'_>) -> Vec<Block> {
        let env = Env {
            styles: env_base.styles,
            numbering: env_base.numbering,
            theme: env_base.theme,
            rels: &part.rels,
            cell: None,
            depth: 0,
        };
        let mut reader = Reader::new(&part.text);
        blocks(&mut reader, &env)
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
    pub fn widths_cached(&self, key: (usize, u32)) -> Option<Arc<Vec<f32>>> {
        let widths = self.widths.lock().unwrap_or_else(PoisonError::into_inner);
        widths.get(&key).cloned()
    }

    pub fn widths_store(&self, key: (usize, u32), found: Arc<Vec<f32>>) {
        let mut widths = self.widths.lock().unwrap_or_else(PoisonError::into_inner);
        if widths.len() < 100_000 {
            widths.insert(key, found);
        }
    }

    /// The paragraphs of a footnote or endnote.
    pub fn note(&self, id: i64, end: bool, env_base: &Env<'_>) -> Option<Vec<Block>> {
        let (part, index) = self.notes(end);
        let part = part.as_ref()?;
        let at = index.get(&id)?;
        let mut reader = Reader::from(&part.text, at.start);
        let _ = reader.next();
        let env = Env {
            styles: env_base.styles,
            numbering: env_base.numbering,
            theme: env_base.theme,
            rels: &part.rels,
            cell: None,
            depth: 0,
        };
        Some(blocks(&mut reader, &env))
    }
}
