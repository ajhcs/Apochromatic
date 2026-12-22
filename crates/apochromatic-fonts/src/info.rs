//! What the index keeps about a face, read from its name, OS/2 and cmap tables.

use std::path::{Path, PathBuf};

use rustybuzz::ttf_parser::cmap::Format;
use rustybuzz::ttf_parser::name_id;
use rustybuzz::ttf_parser::{Face, PlatformId, Tag};

use crate::names::normalize;
use crate::subst::{Kind, guess_kind};

/// Most faces a collection is read for, so a damaged header cannot make the
/// scan run long.
const MAX_FACES_PER_FILE: u32 = 512;

/// One face as the index knows it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry {
    pub path: PathBuf,
    /// Place in a collection, 0 for plain fonts.
    pub index: u32,
    /// The name shown for it, such as "Segoe UI".
    pub family: String,
    pub postscript: String,
    /// Normalized family and full names, in every language.
    pub keys: Vec<String>,
    pub weight: u16,
    pub italic: bool,
    pub kind: Kind,
    /// Characters are at U+F000 and up.
    pub symbol: bool,
    /// Which 128 character blocks of Unicode have a character in the font,
    /// a bit each. Lets a search skip faces without opening them.
    pub blocks: Vec<u64>,
}

/// Blocks kept: up to U+2FFFF, which is all of the planes with letters.
const BLOCK_BITS: usize = 1536;

impl Entry {
    /// False when the face surely has no `character`; true when it may.
    pub(crate) fn may_cover(&self, character: char) -> bool {
        let code = character as u32;
        let has = |code: u32| {
            let block = (code >> 7) as usize;
            self.blocks
                .get(block / 64)
                .is_some_and(|word| word >> (block % 64) & 1 == 1)
        };
        if self.symbol && matches!(code, 0x20..=0xFF | 0xF020..=0xF0FF) {
            return has(0xF000 + (code & 0xFF)) || has(code & 0xFF);
        }
        has(code)
    }
}

fn block_summary(face: &Face<'_>) -> Vec<u64> {
    let mut words = vec![0u64; BLOCK_BITS / 64];
    let Some(cmap) = face.tables().cmap else {
        return Vec::new();
    };
    for table in cmap.subtables {
        let readable = table.is_unicode()
            || (table.platform_id == PlatformId::Windows && table.encoding_id == 0);
        if !readable || matches!(table.format, Format::ManyToOneRangeMappings(_)) {
            continue;
        }
        table.codepoints(|code| {
            let block = (code >> 7) as usize;
            if let Some(word) = words.get_mut(block / 64) {
                *word |= 1 << (block % 64);
            }
        });
    }
    while words.last() == Some(&0) {
        words.pop();
    }
    words
}

fn decode(name: &rustybuzz::ttf_parser::name::Name<'_>) -> Option<String> {
    let text = match name.to_string() {
        Some(text) => text,
        None if name.platform_id == PlatformId::Macintosh
            && name.encoding_id == 0
            && name.name.is_ascii() =>
        {
            String::from_utf8_lossy(name.name).into_owned()
        }
        None => return None,
    };
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// True when the font maps characters through a symbol cmap, as Wingdings.
pub(crate) fn has_symbol_cmap(face: &Face<'_>) -> bool {
    face.tables().cmap.is_some_and(|cmap| {
        cmap.subtables
            .into_iter()
            .any(|table| table.platform_id == PlatformId::Windows && table.encoding_id == 0)
    })
}

/// OS/2 family class and the ten PANOSE digits, when present.
fn classification(face: &Face<'_>) -> Option<(u8, [u8; 10])> {
    let table = face.raw_face().table(Tag::from_bytes(b"OS/2"))?;
    let class = *table.get(30)?;
    let panose = table.get(32..42)?.try_into().ok()?;
    Some((class, panose))
}

pub(crate) fn kind_of(face: &Face<'_>, family: &str, symbol: bool) -> Kind {
    let name_kind = guess_kind(family);
    if symbol || name_kind == Kind::Symbol {
        return Kind::Symbol;
    }
    let (class, panose) = classification(face).unwrap_or_default();
    let (family_type, serif_style, proportion) = (panose[0], panose[1], panose[3]);
    if face.is_monospaced() || (family_type == 2 && proportion == 9) {
        return Kind::Mono;
    }
    if class == 10 || family_type == 3 {
        return Kind::Script;
    }
    if family_type == 5 {
        return Kind::Symbol;
    }
    match class {
        1..=5 | 7 => return Kind::Serif,
        8 => return Kind::Sans,
        _ => {}
    }
    if family_type == 2 {
        match serif_style {
            2..=10 => return Kind::Serif,
            11..=15 => return Kind::Sans,
            _ => {}
        }
    }
    name_kind
}

/// Weight on the 100 to 900 scale. A missing or nonsense class is 400.
fn weight_of(face: &Face<'_>) -> u16 {
    match face.weight().to_number() {
        100..=1000 => face.weight().to_number(),
        _ => 400,
    }
}

/// The entry for one face of `data`.
pub(crate) fn entry_for(path: &Path, data: &[u8], index: u32) -> Option<Entry> {
    let face = Face::parse(data, index).ok()?;
    if face.number_of_glyphs() == 0 || face.units_per_em() == 0 {
        return None;
    }
    let mut keys: Vec<String> = Vec::new();
    let mut english: [Option<String>; 2] = [None, None];
    let mut other: [Option<String>; 2] = [None, None];
    let mut postscript = String::new();
    for name in face.names() {
        let Some(text) = decode(&name) else { continue };
        match name.name_id {
            name_id::FAMILY | name_id::TYPOGRAPHIC_FAMILY => {
                let slot = usize::from(name.name_id == name_id::TYPOGRAPHIC_FAMILY);
                let target = if name.language_id == 0x409 || name.language_id == 0 {
                    &mut english[slot]
                } else {
                    &mut other[slot]
                };
                target.get_or_insert_with(|| text.clone());
            }
            name_id::FULL_NAME => {}
            name_id::POST_SCRIPT_NAME => {
                if postscript.is_empty() {
                    postscript = text.clone();
                }
                continue;
            }
            _ => continue,
        }
        let key = normalize(&text);
        if !key.is_empty() && !keys.contains(&key) {
            keys.push(key);
        }
    }
    let [family, typographic] = [0, 1].map(|i| english[i].clone().or_else(|| other[i].clone()));
    let family = typographic.or(family).or_else(|| {
        path.file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
    })?;
    let key = normalize(&family);
    if !key.is_empty() && !keys.contains(&key) {
        keys.push(key);
    }
    if keys.is_empty() {
        return None;
    }
    let symbol = has_symbol_cmap(&face);
    Some(Entry {
        path: path.to_path_buf(),
        index,
        kind: kind_of(&face, &family, symbol),
        family,
        postscript,
        keys,
        weight: weight_of(&face),
        italic: face.is_italic() || face.is_oblique(),
        symbol,
        blocks: block_summary(&face),
    })
}

/// The name of one face, such as "SegoeUI-Bold", or nothing.
pub(crate) fn postscript_name(face: &rustybuzz::ttf_parser::Face<'_>) -> String {
    face.names()
        .into_iter()
        .filter(|name| name.name_id == name_id::POST_SCRIPT_NAME)
        .find_map(|name| decode(&name))
        .unwrap_or_default()
}

/// Every face in a font file.
pub(crate) fn entries_for(path: &Path, data: &[u8]) -> Vec<Entry> {
    let count = rustybuzz::ttf_parser::fonts_in_collection(data)
        .unwrap_or(1)
        .clamp(1, MAX_FACES_PER_FILE);
    (0..count)
        .filter_map(|index| entry_for(path, data, index))
        .collect()
}
