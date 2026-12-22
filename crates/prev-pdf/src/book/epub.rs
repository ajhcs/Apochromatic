//! EPUB: a ZIP file of web pages, with a package file that lists them in
//! reading order.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::Path;
use std::rc::Rc;

use roxmltree::{Document as Xml, Node, ParsingOptions};
use zip::ZipArchive;

use super::markup::{Place, Target, head};
use super::tokens::{Token, Tokens, escape, tidy};
use super::{About, Entry, MAX_ENTRIES, Result, Shelf, charset, invalid, open, outside, pack};
use crate::engine::{Document, Error};

const MAX_FILE: u64 = 64 << 20;
const MAX_PARTS: usize = 20_000;

/// Opens `path` as an EPUB, or returns `None` when it is not one.
pub(crate) fn open_epub(
    path: &Path,
    head: &[u8],
) -> crate::engine::Result<Option<Box<dyn Document>>> {
    if !head.starts_with(b"PK\x03\x04") {
        return Ok(None);
    }
    // The first entry of an EPUB says what it is, but not all have it.
    let named = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("epub"));
    if !named && head.get(30..58) != Some(b"mimetypeapplication/epub+zip") {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
    open(|| take_apart(bytes)).map(Some)
}

struct Epub {
    archive: RefCell<ZipArchive<Cursor<Vec<u8>>>>,
    /// Names as they are, by their lower case.
    names: HashMap<String, String>,
    parts: Vec<String>,
    /// A cover the text does not show, as a part before the others.
    cover: Option<String>,
    /// The picture the file calls its cover, and the part it does.
    picture: Option<String>,
    page: Option<usize>,
}

pub(super) fn parse(text: &str) -> std::result::Result<Xml<'_>, roxmltree::Error> {
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: 4_000_000,
    };
    Xml::parse_with_options(text, options)
}

pub(super) fn named<'a, 'i: 'a>(
    node: Node<'a, 'i>,
    name: &'a str,
) -> impl Iterator<Item = Node<'a, 'i>> {
    node.descendants()
        .filter(move |node| node.is_element() && node.tag_name().name() == name)
}

pub(super) fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

pub(super) fn all_text(node: Node<'_, '_>) -> String {
    let mut out = String::new();
    for text in node.descendants().filter(Node::is_text) {
        out.push_str(text.text().unwrap_or(""));
        if out.len() > 4000 {
            break;
        }
    }
    tidy(&out)
}

pub(super) fn take_apart(bytes: Vec<u8>) -> Result<(Box<dyn Shelf>, About)> {
    let archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| invalid("the book is damaged: its list of files cannot be read"))?;
    let names = archive
        .file_names()
        .filter_map(|name| name.ok())
        .map(|name| (name.to_lowercase(), name.into_owned()))
        .collect();
    let mut book = Epub {
        archive: RefCell::new(archive),
        names,
        parts: Vec::new(),
        cover: None,
        picture: None,
        page: None,
    };
    let package_name = book.package_name()?;
    let package = book
        .read_text(&package_name)
        .ok_or_else(|| invalid("the book is damaged: its contents file is missing"))?;
    let xml = parse(&package)
        .map_err(|_| invalid("the book is damaged: its contents file cannot be read"))?;
    let root = xml.root_element();

    // The files of the book: name and kind by id.
    let mut manifest: HashMap<&str, (String, &str)> = HashMap::new();
    let mut navigation = None;
    let mut cover = None;
    for item in named(root, "item").take(100_000) {
        let (Some(id), Some(address)) = (item.attribute("id"), item.attribute("href")) else {
            continue;
        };
        let Some(name) = pack::join(&package_name, address) else {
            continue;
        };
        let properties = item.attribute("properties").unwrap_or("");
        for property in properties.split_whitespace() {
            match property {
                "nav" => navigation = Some(name.clone()),
                "cover-image" => cover = Some(name.clone()),
                _ => {}
            }
        }
        manifest.insert(id, (name, item.attribute("media-type").unwrap_or("")));
    }

    let spine = named(root, "spine").next();
    for item in spine.iter().flat_map(|spine| spine.children()) {
        if let Some(id) = item.attribute("idref")
            && let Some((name, kind)) = manifest.get(id)
            && !kind.starts_with("image/")
            && book.parts.len() < MAX_PARTS
        {
            book.parts.push(name.clone());
        }
    }
    if book.parts.is_empty() {
        return Err(invalid("the book has no text"));
    }
    if book.is_locked() {
        return Err(invalid("the book is protected against copying"));
    }

    let mut about = About {
        format: "EPUB",
        novel: true,
        ..About::default()
    };
    if let Some(metadata) = child(root, "metadata") {
        describe(metadata, &mut about);
        let old = named(metadata, "meta")
            .find(|node| node.attribute("name") == Some("cover"))
            .and_then(|node| manifest.get(node.attribute("content")?))
            .filter(|(_, kind)| kind.starts_with("image/"));
        cover = cover.or_else(|| old.map(|(name, _)| name.clone()));
    }
    let direction = spine.and_then(|spine| spine.attribute("page-progression-direction"));
    about.right_to_left = direction == Some("rtl") && !reads_down(&about.language);

    let ncx = spine
        .and_then(|spine| manifest.get(spine.attribute("toc")?))
        .or_else(|| {
            manifest
                .values()
                .find(|(_, kind)| *kind == "application/x-dtbncx+xml")
        })
        .map(|(name, _)| name.clone());

    // The cover is put before a text that does not begin with a picture.
    book.picture.clone_from(&cover);
    if !begins_with_picture(&book.read_text(&book.parts[0]).unwrap_or_default()) {
        book.cover = cover;
    }
    book.page = child(root, "guide")
        .and_then(|guide| {
            named(guide, "reference")
                .find(|node| node.attribute("type") == Some("cover"))?
                .attribute("href")
        })
        .and_then(|address| book.place(&package_name, address))
        .map(|place| place.part);
    let navigation = navigation.and_then(|name| book.navigation(&name));
    about.contents = navigation
        .map(|(entries, page)| {
            book.page = page.or(book.page);
            entries
        })
        .filter(|entries| !entries.is_empty())
        .or_else(|| ncx.and_then(|name| book.ncx(&name)))
        .unwrap_or_default();
    Ok((Box::new(book), about))
}

fn begins_with_picture(text: &str) -> bool {
    for token in Tokens::new(text, head(text).offset) {
        match token {
            Token::Text(text) if !text.trim().is_empty() => return false,
            Token::Start {
                name: "img" | "image" | "svg:image",
                ..
            } => return true,
            _ => {}
        }
    }
    false
}

/// Books set in columns turn their pages to the right too, but their lines
/// read from left to right once they are lines.
fn reads_down(language: &str) -> bool {
    ["ja", "zh", "ko"]
        .iter()
        .any(|name| language.starts_with(name))
}

fn describe(metadata: Node<'_, '_>, about: &mut About) {
    let mut authors: Vec<String> = Vec::new();
    let mut subjects: Vec<String> = Vec::new();
    let properties = &mut about.properties;
    for node in metadata.descendants().filter(Node::is_element).take(1000) {
        let text = || all_text(node);
        match node.tag_name().name() {
            "title" if properties.title.is_empty() => properties.title = text(),
            "creator" if authors.len() < 20 => authors.push(text()),
            "subject" if subjects.len() < 40 => subjects.push(text()),
            "language" if about.language.is_empty() => about.language = text(),
            "date" if properties.created.is_empty() => properties.created = text(),
            "meta" if node.attribute("property") == Some("dcterms:modified") => {
                properties.modified = text();
            }
            _ => {}
        }
    }
    properties.author = authors.join(", ");
    properties.keywords = subjects.join(", ");
}

impl Epub {
    fn package_name(&self) -> Result<String> {
        let container = self.read_text("META-INF/container.xml").unwrap_or_default();
        let listed = parse(&container).ok().and_then(|xml| {
            named(xml.root(), "rootfile")
                .next()
                .and_then(|node| node.attribute("full-path"))
                .map(str::to_owned)
        });
        listed
            .or_else(|| {
                self.names
                    .iter()
                    .filter(|(name, _)| name.ends_with(".opf"))
                    .map(|(_, name)| name.clone())
                    .min()
            })
            .ok_or_else(|| invalid("the file is not a book"))
    }

    /// Whether its texts are encrypted. Fonts often are in books that are
    /// not protected, and are done without.
    fn is_locked(&self) -> bool {
        let Some(list) = self.read_text("META-INF/encryption.xml") else {
            return false;
        };
        let Ok(xml) = parse(&list) else {
            return false;
        };
        named(xml.root(), "CipherReference")
            .filter_map(|node| pack::join("", node.attribute("URI")?))
            .any(|name| self.parts.contains(&name))
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        let mut archive = self.archive.borrow_mut();
        let name = match archive.index_for_name(name) {
            Some(_) => name,
            None => self.names.get(&name.to_lowercase())?,
        };
        let entry = archive.by_name(name).ok()?;
        let mut bytes = Vec::new();
        // One damaged at its end still has a start to read.
        let _ = entry.take(MAX_FILE).read_to_end(&mut bytes);
        Some(bytes)
    }

    fn read_text(&self, name: &str) -> Option<String> {
        self.read(name).map(|bytes| charset::decode(&bytes))
    }

    /// The position in the reading order, after a cover of our own.
    fn part_name(&self, part: usize) -> Option<&String> {
        self.parts
            .get(part.checked_sub(usize::from(self.cover.is_some()))?)
    }

    fn place(&self, base: &str, address: &str) -> Option<Place> {
        let name = if address.starts_with('#') {
            base.to_owned()
        } else {
            pack::join(base, address)?
        };
        let part = self
            .parts
            .iter()
            .position(|part| part.eq_ignore_ascii_case(&name))?;
        let id = address
            .split_once('#')
            .map(|(_, id)| pack::percent_decode(id))
            .filter(|id| !id.is_empty());
        Some(Place {
            part: part + usize::from(self.cover.is_some()),
            id: id.map(Into::into),
        })
    }

    /// The contents of an EPUB 3: nested lists in a web page. Its landmarks
    /// may say which part is the cover.
    fn navigation(&self, name: &str) -> Option<(Vec<Entry>, Option<usize>)> {
        let text = self.read_text(name)?;
        let xml = parse(&text).ok()?;
        let is = |node: Node<'_, '_>, kind: &str| {
            node.attributes()
                .any(|attribute| attribute.name() == "type" && attribute.value() == kind)
        };
        let nav = named(xml.root(), "nav")
            .find(|node| is(*node, "toc"))
            .or_else(|| named(xml.root(), "nav").next())?;
        let list = named(nav, "ol").next()?;
        let cover = named(xml.root(), "nav")
            .find(|node| is(*node, "landmarks"))
            .and_then(|marks| named(marks, "a").find(|node| is(*node, "cover")))
            .and_then(|node| self.place(name, node.attribute("href")?))
            .map(|place| place.part);
        Some((self.list(name, list, 0, &mut { MAX_ENTRIES }), cover))
    }

    fn list(&self, base: &str, list: Node<'_, '_>, depth: usize, left: &mut usize) -> Vec<Entry> {
        let mut entries = Vec::new();
        for item in list.children().filter(Node::is_element) {
            if *left == 0 || depth > 12 {
                break;
            }
            *left -= 1;
            let label = child(item, "a").or_else(|| child(item, "span"));
            let inner = child(item, "ol");
            entries.push(Entry {
                title: label.map(all_text).unwrap_or_default(),
                place: label
                    .and_then(|label| label.attribute("href"))
                    .and_then(|address| self.place(base, address)),
                children: inner
                    .map(|list| self.list(base, list, depth + 1, left))
                    .unwrap_or_default(),
            });
        }
        entries
    }

    /// The contents of an EPUB 2.
    fn ncx(&self, name: &str) -> Option<Vec<Entry>> {
        let text = self.read_text(name)?;
        let xml = parse(&text).ok()?;
        let map = named(xml.root(), "navMap").next()?;
        Some(self.points(name, map, 0, &mut { MAX_ENTRIES }))
    }

    fn points(&self, base: &str, map: Node<'_, '_>, depth: usize, left: &mut usize) -> Vec<Entry> {
        let mut entries = Vec::new();
        for point in map.children() {
            if *left == 0 || depth > 12 {
                break;
            }
            if point.tag_name().name() != "navPoint" {
                continue;
            }
            *left -= 1;
            entries.push(Entry {
                title: child(point, "navLabel").map(all_text).unwrap_or_default(),
                place: child(point, "content")
                    .and_then(|content| content.attribute("src"))
                    .and_then(|address| self.place(base, address)),
                children: self.points(base, point, depth + 1, left),
            });
        }
        entries
    }
}

impl Shelf for Epub {
    fn parts(&self) -> usize {
        self.parts.len() + usize::from(self.cover.is_some())
    }

    fn text(&self, part: usize) -> Rc<str> {
        if part == 0
            && let Some(cover) = &self.cover
        {
            // The name is read as an address again.
            let mut address = String::new();
            escape(&cover.replace('%', "%25").replace('#', "%23"), &mut address);
            return format!("<div align=\"center\"><img src=\"/{address}\"/></div>").into();
        }
        self.part_name(part)
            .and_then(|name| self.read_text(name))
            .unwrap_or_default()
            .into()
    }

    fn path(&self, part: usize) -> String {
        self.part_name(part).cloned().unwrap_or_default()
    }

    fn resource(&self, base: &str, address: &str) -> Option<(String, Rc<[u8]>)> {
        let name = pack::join(base, address)?;
        let bytes = self.read(&name)?;
        Some((name, bytes.into()))
    }

    fn target(&self, part: usize, address: &str) -> Option<Target> {
        outside(address).or_else(|| self.place(&self.path(part), address).map(Target::Place))
    }

    fn is_cover(&self, part: usize, name: &str, _bytes: &[u8]) -> bool {
        let named = |cover: &String| cover.eq_ignore_ascii_case(name);
        self.page == Some(part) || self.picture.as_ref().is_some_and(named)
    }
}
