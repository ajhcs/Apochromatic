//! FictionBook: one XML file with the text, its notes and its pictures.
//! It is written out as HTML, so it is cut and laid out as other books are.

use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use roxmltree::Node;

use super::epub::{all_text, child, parse};
use super::markup::{Place, Target};
use super::tokens::escape;
use super::{About, Entry, Result, Shelf, charset, invalid, open, outside, pack};
use crate::engine::{Document, Error};

const MAX_FILE: u64 = 128 << 20;
/// Deeper sections and lines are left out.
const MAX_DEPTH: usize = 80;

const STYLE: &str = "<style>\
    p{margin:0;text-indent:1.3em;text-align:justify}\
    .title{margin:1.5em 0 1em 0;page-break-after:avoid}\
    .title p{font-size:1.4em;font-weight:bold;text-align:center;text-indent:0}\
    .inner .title p{font-size:1.15em}\
    .subtitle{margin:1em 0;font-weight:bold;text-align:center;text-indent:0}\
    .title+p{text-indent:0}\
    .epigraph{margin:0 0 1em 30%;font-size:0.92em}\
    .cite,.poem{margin:0.8em 1.6em}\
    .stanza{margin:0.7em 0}\
    .v{text-indent:0;text-align:left}\
    .by{text-align:right;font-style:italic;text-indent:0}\
    .cover,.picture{text-align:center}\
    .picture{margin:0.8em 0}\
    .chapter{page-break-before:always}\
    .gap{padding-top:1em}\
    .note{font-size:0.75em;vertical-align:super}\
    </style>";

/// Opens `path` as a FictionBook, or returns `None` when it is not one.
pub(crate) fn open_fb2(
    path: &Path,
    head: &[u8],
) -> crate::engine::Result<Option<Box<dyn Document>>> {
    let named = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("fb2"));
    if !named && !charset::decode(head).contains("<FictionBook") {
        return Ok(None);
    }
    let failed = |error: std::io::Error| Error::Open(error.to_string());
    if std::fs::metadata(path).map_err(failed)?.len() > MAX_FILE {
        return Err(Error::Open("the book is too long".into()));
    }
    let bytes = std::fs::read(path).map_err(failed)?;
    open(|| take_apart(&bytes)).map(Some)
}

struct Fb2 {
    text: Rc<str>,
    pictures: HashMap<String, Rc<[u8]>>,
    cover: Option<String>,
}

fn address<'a>(node: Node<'a, '_>) -> &'a str {
    node.attributes()
        .find(|attribute| attribute.name() == "href")
        .map_or("", |attribute| attribute.value())
}

struct Writer {
    out: String,
    contents: Vec<Entry>,
    /// Sections given an id for the table of contents.
    named: usize,
}

impl Writer {
    fn attribute(&mut self, name: &str, value: &str) {
        self.out.push_str(&format!(" {name}=\""));
        escape(value, &mut self.out);
        self.out.push('"');
    }

    fn open(&mut self, tag: &str, class: &str, node: Node<'_, '_>) {
        self.out.push('<');
        self.out.push_str(tag);
        if !class.is_empty() {
            self.attribute("class", class);
        }
        for name in ["id", "align", "valign", "colspan", "rowspan"] {
            if let Some(value) = node.attribute(name) {
                self.attribute(name, value);
            }
        }
        self.out.push('>');
    }

    fn inside(&mut self, node: Node<'_, '_>, depth: usize) {
        for child in node.children() {
            self.node(child, depth + 1);
        }
    }

    fn node(&mut self, node: Node<'_, '_>, depth: usize) {
        if node.is_text() {
            escape(node.text().unwrap_or(""), &mut self.out);
            return;
        }
        if !node.is_element() || depth > MAX_DEPTH {
            return;
        }
        let (tag, class) = match node.tag_name().name() {
            name @ ("p" | "sub" | "sup" | "code" | "table" | "tr" | "td" | "th") => (name, ""),
            name @ ("title" | "epigraph" | "cite" | "poem" | "stanza") => ("div", name),
            name @ ("subtitle" | "v") => ("p", name),
            "text-author" | "date" => ("p", "by"),
            "emphasis" => ("i", ""),
            "strong" => ("b", ""),
            "strikethrough" => ("s", ""),
            "empty-line" => {
                self.out.push_str("<div class=\"gap\"></div>");
                return;
            }
            "image" => {
                self.picture(node);
                return;
            }
            "a" => {
                self.out.push_str("<a");
                self.attribute("href", address(node));
                if node.attribute("type") == Some("note") {
                    self.attribute("class", "note");
                }
                self.out.push('>');
                self.inside(node, depth);
                self.out.push_str("</a>");
                return;
            }
            "section" => {
                self.section(node, depth);
                return;
            }
            _ => {
                self.inside(node, depth);
                return;
            }
        };
        self.open(tag, class, node);
        self.inside(node, depth);
        self.out.push_str(&format!("</{tag}>"));
    }

    fn picture(&mut self, node: Node<'_, '_>) {
        let in_line = node
            .parent()
            .is_some_and(|parent| matches!(parent.tag_name().name(), "p" | "v" | "td" | "th"));
        let (tag, class) = if in_line {
            ("span", "")
        } else {
            ("div", "picture")
        };
        self.open(tag, class, node);
        self.out.push_str("<img");
        self.attribute("src", address(node));
        self.attribute("alt", node.attribute("alt").unwrap_or(""));
        self.out.push_str(&format!("/></{tag}>"));
    }

    fn section(&mut self, node: Node<'_, '_>, depth: usize) {
        let around = |name: &str| {
            node.ancestors()
                .skip(1)
                .find(|parent| parent.tag_name().name() == name)
        };
        let notes = around("body").is_some_and(|body| body.has_attribute("name"));
        let title = child(node, "title").map(all_text).unwrap_or_default();
        let listed = !title.is_empty() && !notes;
        let class = match around("section") {
            Some(_) => "inner",
            None if listed => "chapter",
            None => "",
        };
        let before = std::mem::take(&mut self.contents);
        let mut id = None;
        if listed {
            self.named += 1;
            let name = format!("apo-s{}", self.named);
            // Before the section, whose own id notes and links use.
            self.out
                .push_str(&format!("<{} n=\"{name}\"/>", super::markup::AT));
            id = Some(name.into());
        }
        self.open("div", class, node);
        self.inside(node, depth);
        self.out.push_str("</div>");
        let within = std::mem::replace(&mut self.contents, before);
        if listed {
            self.contents.push(Entry {
                title,
                place: Some(Place { part: 0, id }),
                children: within,
            });
        } else {
            self.contents.extend(within);
        }
    }
}

fn person(node: Node<'_, '_>) -> String {
    let names: Vec<String> = ["first-name", "middle-name", "last-name"]
        .iter()
        .filter_map(|name| child(node, name))
        .map(all_text)
        .filter(|name| !name.is_empty())
        .collect();
    if names.is_empty() {
        return child(node, "nickname").map(all_text).unwrap_or_default();
    }
    names.join(" ")
}

pub(super) fn take_apart(bytes: &[u8]) -> Result<(Box<dyn Shelf>, About)> {
    let text = charset::decode(bytes);
    let xml = parse(&text).map_err(|error| invalid(format!("the book is damaged: {error}")))?;
    let root = xml.root_element();
    if root.tag_name().name() != "FictionBook" {
        return Err(invalid("the file is not a FictionBook"));
    }
    let mut about = About {
        format: "FictionBook",
        ..About::default()
    };
    let mut writer = Writer {
        out: format!("<html><head>{STYLE}</head><body>"),
        contents: Vec::new(),
        named: 0,
    };
    let mut front = None;
    let info = child(root, "description").and_then(|node| child(node, "title-info"));
    if let Some(info) = info {
        let text = |name| child(info, name).map(all_text).unwrap_or_default();
        let authors: Vec<String> = info
            .children()
            .filter(|node| node.tag_name().name() == "author")
            .take(20)
            .map(person)
            .collect();
        about.properties.title = text("book-title");
        about.properties.author = authors.join(", ");
        about.properties.keywords = text("keywords");
        about.properties.created = child(info, "date")
            .and_then(|date| date.attribute("value"))
            .unwrap_or("")
            .to_owned();
        about.language = text("lang");
        if let Some(cover) = child(info, "coverpage") {
            front = child(cover, "image").map(|image| address(image).to_owned());
            writer.out.push_str("<div class=\"cover\">");
            writer.inside(cover, 0);
            writer.out.push_str("</div>");
        }
    }
    let bodies = || {
        root.children()
            .filter(|node| node.tag_name().name() == "body")
    };
    for body in bodies() {
        // The text begins after the cover, and the notes after the text.
        writer.open("div", "chapter", body);
        writer.inside(body, 0);
        writer.out.push_str("</div>");
    }
    writer.out.push_str("</body></html>");
    about.contents = writer.contents;

    let mut pictures = HashMap::new();
    for binary in root.children() {
        if binary.tag_name().name() == "binary"
            && let Some(id) = binary.attribute("id")
        {
            let data = pack::base64(binary.text().unwrap_or(""));
            pictures.insert(id.to_owned(), data.into());
        }
    }
    let book = Fb2 {
        text: writer.out.into(),
        pictures,
        cover: front.and_then(|name| Some(name.trim().strip_prefix('#')?.to_owned())),
    };
    Ok((Box::new(book), about))
}

impl Shelf for Fb2 {
    fn parts(&self) -> usize {
        1
    }

    fn text(&self, _part: usize) -> Rc<str> {
        Rc::clone(&self.text)
    }

    fn resource(&self, _base: &str, address: &str) -> Option<(String, Rc<[u8]>)> {
        let name = address.trim().strip_prefix('#')?;
        let bytes = self.pictures.get(name)?;
        Some((name.to_owned(), Rc::clone(bytes)))
    }

    fn target(&self, _part: usize, address: &str) -> Option<Target> {
        match address.trim().strip_prefix('#') {
            Some(id) => Some(Target::Place(Place {
                part: 0,
                id: Some(id.into()),
            })),
            None => outside(address),
        }
    }

    fn is_cover(&self, _part: usize, name: &str, _bytes: &[u8]) -> bool {
        self.cover.as_deref() == Some(name)
    }
}
