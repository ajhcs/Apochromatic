//! The parts of an Office file: a ZIP archive of XML, with relationships
//! between them. Sizes are bounded, so a hostile file cannot exhaust memory.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use zip::ZipArchive;

use crate::document::xml::deeper_than;
use crate::{Error, Result};

pub type Node<'a> = roxmltree::Node<'a, 'a>;

const MAX_ENTRIES: usize = 20_000;
const MAX_PART: u64 = 256 << 20;
const MAX_TOTAL: u64 = 1 << 30;
const OLE_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// The largest derived part that is kept.
const MAX_DERIVED: usize = 8 << 20;

pub struct Package {
    archive: Mutex<ZipArchive<Cursor<Vec<u8>>>>,
    /// Lowercase part name to its index in the archive.
    names: HashMap<String, usize>,
    /// Bytes actually read, by part, so reading a part twice counts once.
    expanded: Mutex<HashMap<usize, u64>>,
    texts: Mutex<HashMap<String, Option<Arc<str>>>>,
    relations: Mutex<HashMap<String, Arc<Relations>>>,
    /// Things made from parts, such as recolored pictures, kept for the
    /// slides that come after.
    derived: Mutex<HashMap<String, Option<Arc<Vec<u8>>>>>,
}

/// Where a relationship leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Related {
    /// A part name, resolved, without a leading slash.
    Part(String),
    /// An address outside the file.
    External(String),
}

/// A part's relationships by id.
#[derive(Debug, Clone, Default)]
pub struct Relations {
    items: Vec<(String, String, Related)>,
}

impl Relations {
    pub fn get(&self, id: &str) -> Option<&Related> {
        self.items
            .iter()
            .find(|(item, _, _)| item == id)
            .map(|(_, _, related)| related)
    }

    /// The part a relationship id leads to.
    pub fn part(&self, id: &str) -> Option<&str> {
        match self.get(id)? {
            Related::Part(part) => Some(part),
            Related::External(_) => None,
        }
    }

    /// The first part whose relationship type ends with `kind`, such as
    /// "slideLayout".
    pub fn of_kind(&self, kind: &str) -> Option<&str> {
        self.items
            .iter()
            .find_map(|(_, found, related)| match related {
                Related::Part(part) if found.ends_with(kind) => Some(part.as_str()),
                _ => None,
            })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Package {
    pub fn open(bytes: Vec<u8>) -> Result<Self> {
        if bytes.starts_with(&OLE_MAGIC) {
            return Err(if has_encrypted_package(&bytes) {
                Error::Encrypted
            } else {
                Error::Invalid("an old binary Office file, which is not read".into())
            });
        }
        let mut archive = ZipArchive::new(Cursor::new(bytes))
            .map_err(|error| Error::Invalid(format!("not a ZIP archive: {error}")))?;
        if archive.len() > MAX_ENTRIES {
            return Err(Error::Invalid("the archive has too many parts".into()));
        }
        let mut names = HashMap::with_capacity(archive.len());
        let mut declared = 0u64;
        for index in 0..archive.len() {
            let Ok(entry) = archive.by_index_raw(index) else {
                continue;
            };
            if entry.is_dir() {
                continue;
            }
            declared = declared.saturating_add(entry.size());
            let Ok(name) = entry.name() else {
                continue;
            };
            names.entry(normalize(&name)).or_insert(index);
        }
        if declared > MAX_TOTAL {
            return Err(Error::Invalid("the archive expands to too much".into()));
        }
        Ok(Self {
            archive: Mutex::new(archive),
            names,
            expanded: Mutex::default(),
            texts: Mutex::default(),
            relations: Mutex::default(),
            derived: Mutex::default(),
        })
    }

    fn find(&self, part: &str) -> Option<usize> {
        let key = normalize(part);
        if let Some(&index) = self.names.get(&key) {
            return Some(index);
        }
        let decoded = percent_decode(&key);
        if decoded != key {
            return self.names.get(&decoded).copied();
        }
        None
    }

    pub fn bytes(&self, part: &str) -> Option<Arc<[u8]>> {
        let index = self.find(part)?;
        let mut archive = lock(&self.archive);
        let entry = archive.by_index(index).ok()?;
        if entry.size() > MAX_PART {
            return None;
        }
        let mut data = Vec::with_capacity(entry.size().min(1 << 24) as usize);
        entry.take(MAX_PART + 1).read_to_end(&mut data).ok()?;
        drop(archive);
        let length = data.len() as u64;
        if length > MAX_PART {
            return None;
        }
        let mut expanded = lock(&self.expanded);
        expanded.insert(index, length);
        let total: u64 = expanded.values().sum();
        (total <= MAX_TOTAL).then(|| Arc::from(data))
    }

    /// An XML part, kept once read: masters are used by every slide.
    pub fn text(&self, part: &str) -> Option<Arc<str>> {
        self.read_text(part, true)
    }

    /// Use an already loaded part if possible. Reading titles should not
    /// keep the expanded XML of every slide for the lifetime of the deck.
    pub fn peek_text(&self, part: &str) -> Option<Arc<str>> {
        self.read_text(part, false)
    }

    fn read_text(&self, part: &str, keep: bool) -> Option<Arc<str>> {
        let key = normalize(part);
        if let Some(found) = lock(&self.texts).get(&key) {
            return found.clone();
        }
        let text = self.bytes(part).map(|bytes| decode_text(&bytes));
        if keep {
            lock(&self.texts).insert(key, text.clone());
        }
        text
    }

    /// Bytes made from the file's parts, made once under `key`.
    pub fn derived(
        &self,
        key: &str,
        make: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Arc<Vec<u8>>> {
        if let Some(found) = lock(&self.derived).get(key) {
            return found.clone();
        }
        let made = make().map(Arc::new);
        let keep = made.clone().filter(|bytes| bytes.len() <= MAX_DERIVED);
        lock(&self.derived).insert(key.to_string(), keep);
        made
    }

    pub fn relations(&self, part: &str) -> Arc<Relations> {
        let key = normalize(part);
        if let Some(found) = lock(&self.relations).get(&key) {
            return found.clone();
        }
        let (folder, file) = key.rsplit_once('/').unwrap_or(("", &key));
        let path = if folder.is_empty() {
            format!("_rels/{file}.rels")
        } else {
            format!("{folder}/_rels/{file}.rels")
        };
        let relations = Arc::new(
            self.text(&path)
                .map(|text| parse_relations(&text, folder))
                .unwrap_or_default(),
        );
        lock(&self.relations).insert(key, relations.clone());
        relations
    }
}

fn has_encrypted_package(bytes: &[u8]) -> bool {
    let needle: Vec<u8> = "EncryptedPackage"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    bytes.windows(needle.len()).any(|window| window == needle)
}

/// Names compare without case, slashes of either kind, or a leading slash.
fn normalize(name: &str) -> String {
    name.trim_start_matches(['/', '\\'])
        .replace('\\', "/")
        .to_lowercase()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |digit: u8| (digit as char).to_digit(16);
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (
                bytes.get(at + 1).and_then(|&digit| hex(digit)),
                bytes.get(at + 2).and_then(|&digit| hex(digit)),
            )
        {
            out.push((high * 16 + low) as u8);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Joins a relationship target onto the folder of the part it is in.
pub fn resolve(folder: &str, target: &str) -> String {
    let target = target.trim().replace('\\', "/");
    let joined = if let Some(absolute) = target.strip_prefix('/') {
        absolute.to_string()
    } else if folder.is_empty() {
        target
    } else {
        format!("{folder}/{target}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for piece in joined.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    percent_decode(&parts.join("/"))
}

fn parse_relations(text: &str, folder: &str) -> Relations {
    let Some(document) = parse(text) else {
        return Relations::default();
    };
    let items = document
        .root_element()
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "Relationship")
        .filter_map(|node| {
            let id = node.attribute("Id")?.to_string();
            let kind = node.attribute("Type").unwrap_or_default().to_string();
            let target = node.attribute("Target")?;
            let related = if node.attribute("TargetMode") == Some("External") {
                Related::External(target.to_string())
            } else {
                Related::Part(resolve(folder, target))
            };
            Some((id, kind, related))
        })
        .collect();
    Relations { items }
}

/// Text from an XML part's bytes, in UTF-8 or UTF-16, without a byte order
/// mark.
pub fn decode_text(bytes: &[u8]) -> Arc<str> {
    let utf16 = |data: &[u8], little: bool| -> Arc<str> {
        let units: Vec<u16> = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                if little {
                    u16::from_le_bytes(*pair)
                } else {
                    u16::from_be_bytes(*pair)
                }
            })
            .collect();
        Arc::from(String::from_utf16_lossy(&units))
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => Arc::from(String::from_utf8_lossy(rest)),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        [b'<', 0, ..] => utf16(bytes, true),
        [0, b'<', ..] => utf16(bytes, false),
        _ => Arc::from(String::from_utf8_lossy(bytes)),
    }
}

/// Elements deeper inside each other than this are not read: the parser goes
/// down with them, and a file made for it would exhaust the stack.
const MAX_NESTING: usize = 200;

/// Parses XML without entity tricks.
pub fn parse(text: &str) -> Option<roxmltree::Document<'_>> {
    if deeper_than(text, MAX_NESTING) {
        return None;
    }
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 4_000_000,
    };
    roxmltree::Document::parse_with_options(text, options).ok()
}

/// Whether the ZIP directory says this is a presentation, reading no parts
/// but the small ones that name it.
pub fn is_presentation(bytes: &[u8]) -> bool {
    recognize(bytes, "ppt/presentation.xml", is_presentation_type)
}

/// Whether the ZIP directory says this is a Word document.
pub fn is_document(bytes: &[u8]) -> bool {
    recognize(bytes, "word/document.xml", is_document_type)
}

fn is_document_type(kind: &str) -> bool {
    let kind = kind.to_ascii_lowercase();
    kind.contains("wordprocessingml") || kind.starts_with("application/vnd.ms-word.")
}

fn recognize(bytes: &[u8], default_main: &str, is_type: fn(&str) -> bool) -> bool {
    if !bytes.starts_with(b"PK") {
        return false;
    }
    let Ok(mut archive) = ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    if archive.len() > MAX_ENTRIES {
        return false;
    }
    let mut names: HashMap<String, usize> = HashMap::new();
    for index in 0..archive.len() {
        if let Ok(entry) = archive.by_index_raw(index)
            && let Ok(name) = entry.name()
        {
            names.entry(normalize(&name)).or_insert(index);
        }
    }
    let mut read = |name: &str| -> Option<String> {
        let index = *names.get(name)?;
        let entry = archive.by_index(index).ok()?;
        let mut data = Vec::new();
        entry.take(1 << 20).read_to_end(&mut data).ok()?;
        Some(decode_text(&data).to_string())
    };
    let main = read("_rels/.rels")
        .and_then(|text| {
            parse_relations(&text, "")
                .of_kind("officeDocument")
                .map(str::to_string)
        })
        .unwrap_or_else(|| default_main.to_string());
    if !names.contains_key(&normalize(&main)) {
        return false;
    }
    match read("[content_types].xml") {
        Some(types) => {
            let wanted = normalize(&main);
            parse(&types).is_some_and(|document| {
                document.root_element().children().any(|node| {
                    node.attribute("PartName")
                        .is_some_and(|name| normalize(name) == wanted)
                        && node.attribute("ContentType").is_some_and(is_type)
                })
            })
        }
        None => main.ends_with(default_main.rsplit('/').next().unwrap_or(default_main)),
    }
}

/// Decks, slide shows and templates. Those with macros have content types of
/// their own that do not mention PresentationML.
fn is_presentation_type(kind: &str) -> bool {
    let kind = kind.to_ascii_lowercase();
    kind.contains("presentationml") || kind.starts_with("application/vnd.ms-powerpoint.")
}

/// The first child element with this local name.
pub fn child<'a>(node: Node<'a>, name: &str) -> Option<Node<'a>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

/// Child elements with this local name.
pub fn children<'a>(node: Node<'a>, name: &'static str) -> impl Iterator<Item = Node<'a>> {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

/// An attribute by local name, read as a number. Files of the strict kind
/// write shares as `15%`, which others count in thousandths of a percent.
pub fn number(node: Node<'_>, name: &str) -> Option<f32> {
    let value = node.attribute(name)?.trim();
    match value.strip_suffix('%') {
        Some(share) => share.parse::<f32>().ok().map(|share| share * 1000.0),
        None => value.parse().ok(),
    }
}

/// An on or off attribute.
pub fn flag(node: Node<'_>, name: &str) -> Option<bool> {
    Some(matches!(node.attribute(name)?, "1" | "true" | "on"))
}

/// An attribute of a namespace the prefix names, such as `r:embed`.
pub fn attr_ns<'a>(node: Node<'a>, local: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| {
            attribute.name() == local
                && attribute
                    .namespace()
                    .is_some_and(|space| space.ends_with("/relationships"))
        })
        .map(|attribute| attribute.value())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A package with nothing but its main part, of this content type.
    fn package_of(kind: &str) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let types = format!(
            r#"<Types><Override PartName="/ppt/presentation.xml" ContentType="{kind}"/></Types>"#
        );
        for (name, text) in [
            ("[Content_Types].xml", types.as_str()),
            ("ppt/presentation.xml", "<p/>"),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn peeking_reuses_loaded_parts_without_retaining_new_ones() {
        let package = Package::open(package_of("unused")).unwrap();
        let part = "ppt/presentation.xml";
        assert_eq!(package.peek_text(part).as_deref(), Some("<p/>"));
        assert!(lock(&package.texts).is_empty());
        let held = package.text(part).unwrap();
        assert!(Arc::ptr_eq(&held, &package.peek_text(part).unwrap()));
        assert_eq!(lock(&package.expanded).len(), 1);
    }

    #[test]
    fn decks_with_macros_are_presentations_too() {
        let open = "application/vnd.openxmlformats-officedocument.presentationml";
        let macros = "application/vnd.ms-powerpoint";
        for kind in ["presentation", "slideshow", "template"] {
            assert!(is_presentation(&package_of(&format!(
                "{open}.{kind}.main+xml"
            ))));
            let kind = format!("{macros}.{kind}.macroEnabled.main+xml");
            assert!(is_presentation(&package_of(&kind)), "{kind}");
        }
        let sheet = "application/vnd.ms-excel.sheet.macroEnabled.main+xml";
        assert!(!is_presentation(&package_of(sheet)));
    }

    #[test]
    fn targets_resolve_against_the_folder() {
        assert_eq!(
            resolve("ppt/slides", "../media/a%20b.png"),
            "ppt/media/a b.png"
        );
        assert_eq!(
            resolve("ppt/slides", "/ppt/theme/theme1.xml"),
            "ppt/theme/theme1.xml"
        );
        assert_eq!(resolve("", "ppt/presentation.xml"), "ppt/presentation.xml");
        assert_eq!(resolve("a", "../../../x"), "x");
    }

    #[test]
    fn text_decodes_byte_order_marks() {
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend("<a/>".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(&*decode_text(&utf16), "<a/>");
        assert_eq!(&*decode_text(b"\xEF\xBB\xBF<a/>"), "<a/>");
    }

    #[test]
    fn encrypted_files_are_told_apart() {
        let mut ole = OLE_MAGIC.to_vec();
        ole.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(Package::open(ole).err(), Some(Error::Encrypted));
        assert!(matches!(
            Package::open(b"nonsense".to_vec()),
            Err(Error::Invalid(_))
        ));
    }

    #[test]
    fn relations_find_kinds() {
        let xml = r#"<Relationships xmlns="x"><Relationship Id="rId1" Type="http://a/slideLayout" Target="../slideLayouts/l1.xml"/><Relationship Id="rId2" Type="http://a/hyperlink" Target="http://x" TargetMode="External"/></Relationships>"#;
        let relations = parse_relations(xml, "ppt/slides");
        assert_eq!(
            relations.of_kind("slideLayout"),
            Some("ppt/slideLayouts/l1.xml")
        );
        assert_eq!(
            relations.get("rId2"),
            Some(&Related::External("http://x".into()))
        );
        assert_eq!(relations.part("rId2"), None);
    }
}
