//! The files of iWork '08 and '09, which keep everything in one XML file.
//!
//! What the elements and attributes mean was learned from the files
//! themselves and from Apple's public notes on the Keynote '09 format.

mod drawables;
mod look;
mod table;
mod text;
mod tree;

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::lists::Numbering;
use crate::model::{
    Band, Break, CharStyle, Columns, Drawable, Fill, Margin, Pages, ParaStyle, Section, Slide,
    Start, Story, Table,
};
use crate::{Document, Error, Package, Result};
use look::Style;
use tree::{El, Tree};

/// No index file is larger; one of 1.3 MB is a usual one.
const MAX_XML: u64 = 512 << 20;
const MAX_SLIDES: usize = 20_000;

type Styles = HashMap<u32, (Arc<ParaStyle>, Arc<CharStyle>)>;

/// An index file, and the package it is from.
struct File {
    tree: Tree,
    package: Arc<Package>,
    /// Paragraph styles worked out before.
    styles: Mutex<Styles>,
}

impl File {
    fn styles(&self) -> MutexGuard<'_, Styles> {
        self.styles.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn at(&self, at: u32) -> Option<El<'_>> {
        self.tree.node(at)
    }
}

pub fn root(package: &Package) -> Option<String> {
    ["index.apxl", "index.xml", "index.apxl.gz", "index.xml.gz"]
        .into_iter()
        .find(|name| package.has(name))
        .map(str::to_owned)
}

pub fn open(package: &Arc<Package>, root: &str) -> Result<Document> {
    let damaged = || Error::Damaged("the document's index is damaged".into());
    let mut bytes = package.bytes(root).ok_or_else(damaged)?;
    if root.ends_with(".gz") {
        let mut plain = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .take(MAX_XML)
            .read_to_end(&mut plain)
            .map_err(|_| damaged())?;
        bytes = plain;
    }
    let xml = String::from_utf8(bytes).map_err(|_| damaged())?;
    let tree = Tree::read(&xml).ok_or_else(damaged)?;
    drop(xml);
    let file = File {
        tree,
        package: Arc::clone(package),
        styles: Mutex::default(),
    };
    match file.tree.root().name() {
        "presentation" => Deck::open(file)
            .map(|deck| Document::Keynote(crate::Deck(crate::AnyDeck::Xml(deck))))
            .ok_or_else(damaged),
        "document" if file.tree.root().child("workspace-array").is_some() => Ok(Document::Numbers(
            crate::Book(crate::AnyBook::Xml(Book::open(file))),
        )),
        "document" => Ok(Document::Pages(Box::new(file.pages()))),
        _ => Err(damaged()),
    }
}

fn own_style(of: El<'_>) -> Style<'_> {
    Style::of(of.child("style-ref"))
}

/// The slides of a presentation, each read when asked for.
pub struct Deck {
    file: File,
    pub size: (f32, f32),
    slides: Vec<u32>,
}

impl Deck {
    fn open(file: File) -> Option<Self> {
        let show = file.tree.root();
        let size = show.child("size").map_or((0.0, 0.0), look::size);
        let slides: Vec<u32> = show
            .child("slide-list")?
            .below()
            .filter(|node| node.name() == "slide")
            .take(MAX_SLIDES)
            .map(|slide| slide.at)
            .collect();
        if slides.is_empty() {
            return None;
        }
        Some(Self {
            file,
            size: if size.0 > 1.0 && size.1 > 1.0 {
                (size.0.min(20_000.0), size.1.min(20_000.0))
            } else {
                (1024.0, 768.0)
            },
            slides,
        })
    }

    pub fn count(&self) -> usize {
        self.slides.len()
    }

    pub fn title(&self, index: usize) -> Option<String> {
        let slide = self.file.at(*self.slides.get(index)?)?;
        let title = slide.child("title-placeholder")?.child("text")?;
        Some(self.file.story(title, 1).plain()).filter(|title| !title.is_empty())
    }

    pub fn slide(&self, index: usize) -> Option<Slide> {
        let slide = self.file.at(*self.slides.get(index)?)?;
        let master = slide.child("master-ref").map(El::follow);

        // A slide's style builds on its master's.
        let fill = own_style(slide)
            .fill("fill")
            .or_else(|| own_style(master?).fill("fill"))
            .unwrap_or(Fill::None);
        let mut items = Vec::new();
        if let Some(master) = master.filter(|master| master.name() == "master-slide") {
            self.items(master, true, &mut items);
        }
        self.items(slide, false, &mut items);
        let shows_number = |of: El<'_>| own_style(of).flag("slideNumberPlaceholderVisibility");
        if shows_number(slide).or_else(|| shows_number(master?)) == Some(true) {
            let number = slide
                .child("slide-number-placeholder")
                .or_else(|| master?.child("slide-number-placeholder"));
            items.extend(number.and_then(|number| self.file.drawable(number, 0)));
        }
        Some(Slide { fill, items })
    }

    /// What is on a slide or master, from back to front. What a master holds
    /// for slides to fill in is not shown.
    fn items(&self, of: El<'_>, master: bool, items: &mut Vec<Drawable>) {
        let layers = of.child("page").and_then(|page| page.child("layers"));
        for layer in layers.into_iter().flat_map(El::children) {
            let Some(drawables) = layer.child("drawables").filter(|_| layer.name() == "layer")
            else {
                continue;
            };
            for item in drawables.children() {
                let name = item.name();
                let fills = item.follow().flag("placeholder") == Some(true);
                if name.starts_with("slide-number")
                    || master && (fills || name.contains("placeholder"))
                {
                    continue;
                }
                items.extend(self.file.drawable(item, 0));
            }
        }
    }
}

/// A table of a spreadsheet, not read yet.
struct Place {
    sheet: String,
    name: String,
    info: u32,
}

pub struct Book {
    file: File,
    tables: Vec<Place>,
}

impl Book {
    fn open(file: File) -> Self {
        let mut tables = Vec::new();
        let sheets = file.tree.root().child("workspace-array");
        for sheet in sheets.into_iter().flat_map(El::children) {
            let title = sheet.attr("workspace-name").unwrap_or("");
            // Other tables further in are patterns for new ones.
            let layers = sheet
                .child("page-info")
                .and_then(|page| page.child("layers"));
            for node in layers.into_iter().flat_map(El::below) {
                if node.name() != "drawables" {
                    continue;
                }
                for info in node.children().map(El::follow) {
                    let model = info.child("tabular-model");
                    let Some(model) = model.filter(|_| info.name() == "tabular-info") else {
                        continue;
                    };
                    tables.push(Place {
                        sheet: title.to_owned(),
                        name: model.attr("name").unwrap_or("").to_owned(),
                        info: info.at,
                    });
                }
            }
        }
        Self { file, tables }
    }

    pub fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        self.tables.iter().map(|t| (&*t.sheet, &*t.name))
    }

    pub fn table(&self, index: usize) -> Option<Table> {
        let info = self.file.at(self.tables.get(index)?.info)?;
        self.file.table(info, 0)
    }
}

impl File {
    /// The text named by an attribute of a page's master.
    fn band(&self, name: &str, lists: &str, entry: &str) -> Band {
        let mut band = Band::default();
        let list = self.tree.root().child(lists);
        let found = list.into_iter().flat_map(El::children).find(|text| {
            !name.is_empty() && text.name() == entry && text.attr("name") == Some(name)
        });
        if let Some(text) = found {
            band[0] = self.story(text, 1);
        }
        band
    }

    /// `which` is First, Even or Odd.
    fn margin(&self, master: Option<El<'_>>, which: &str, items: Vec<Drawable>) -> Margin {
        // A master that names no text has the usual one.
        let name = |part: &str, usual: &str| {
            let name = master.and_then(|master| master.attr(part));
            name.map_or_else(
                || format!("SFWPDefault{which}{usual}Identifier"),
                str::to_owned,
            )
        };
        Margin {
            header: self.band(&name("header", "Header"), "headers", "header"),
            footer: self.band(&name("footer", "Footer"), "footers", "footer"),
            items,
        }
    }

    fn section(&self, section: El<'_>, sheet: Option<usize>, before: Option<&Section>) -> Section {
        let named = section.attr("style").unwrap_or("");
        let style = Style::of(self.tree.style(named, sheet, None));
        let flag = |name: &str| style.flag(name) == Some(true);
        // Objects on every page of a section hang off its style.
        let groups = self
            .tree
            .root()
            .child("drawables")
            .and_then(|d| d.child("masters-group"));
        let group = groups.into_iter().flat_map(El::children).find(|group| {
            let own = group.child("style").and_then(El::first).map(El::follow);
            group.attr("name") == Some(named)
                || own.is_some_and(|own| style.0.first().is_some_and(|s| s.at == own.at))
        });
        let items: Vec<Drawable> = group
            .into_iter()
            .flat_map(El::children)
            .filter(|child| child.name().ends_with("master-group"))
            .flat_map(El::children)
            .take(10_000)
            .filter_map(|item| self.drawable(item, 0))
            .collect();
        let mut pages = ["First", "Even", "Odd"].map(|which| {
            let master = format!("{}PageMaster", which.to_lowercase());
            Arc::new(self.margin(style.get(&master), which, items.clone()))
        });
        let blank = |margin: &Margin| {
            let mut texts = margin.header.iter().chain(&margin.footer);
            margin.items.is_empty() && texts.all(Story::is_blank)
        };
        if let Some(before) = before
            && flag("inheritPreviousHF")
            && pages.iter().all(|margin| blank(margin))
        {
            pages = before.pages.clone();
        }
        Section {
            first_differs: flag("pageMasterFirstPageDifferent"),
            sides_differ: flag("pageMasterLeftRightPagesDifferent"),
            pages,
            start: match style.number("startKind").unwrap_or(0.0) as i32 {
                1 => Start::Right,
                2 => Start::Left,
                _ => Start::Next,
            },
            number: style
                .number("sectionPageNumberStart")
                .filter(|_| flag("sectionPageNumberKind"))
                .map(|number| number.clamp(0.0, 1e6) as u32),
            numbering: Numbering::Decimal,
        }
    }

    fn pages(&self) -> Pages {
        let root = self.tree.root();
        let print = root.child("slprint-info");
        let margins = print.and_then(|print| print.child("page-margins"));
        let length = |of: Option<El<'_>>, name: &str, usual: f32| {
            let value = of.and_then(|of| of.float(name)).unwrap_or(usual);
            value.clamp(0.0, 20_000.0)
        };
        let info = root.child("publication-info");
        let says = |name: &str| {
            let value = info.and_then(|info| info.child(name)?.first()?.number("number"));
            value.unwrap_or(-1.0) as i32
        };
        let storage = root
            .children()
            .find(|child| child.name() == "text-storage" && child.attr("kind") == Some("body"));
        let sheet = storage
            .and_then(|storage| storage.child("stylesheet-ref"))
            .and_then(|sheet| self.tree.sheet_of(sheet.follow().at));
        let mut sections: Vec<Section> = Vec::new();
        let mut columns = Columns::default();
        let body = storage.and_then(|storage| storage.child("text-body"));
        for section in body.into_iter().flat_map(El::children).take(10_000) {
            if section.name() != "section" {
                continue;
            }
            if sections.is_empty()
                && let Some(layout) = section.child("layout").and_then(|l| l.attr("style"))
            {
                columns = text::columns(&Style::of(self.tree.style(layout, sheet, None)));
            }
            let section = self.section(section, sheet, sections.last());
            sections.push(section);
        }
        let mut story = storage.map(|storage| self.story(storage, 0));
        if let Some(first) = story
            .as_mut()
            .and_then(|story| story.paragraphs.first_mut())
            && first.before == Break::None
            && !sections.is_empty()
        {
            first.before = Break::Section(0);
        }
        let mut floating = Vec::new();
        let groups = root.child("drawables").into_iter().flat_map(El::children);
        for group in groups
            .filter(|group| group.name() == "page-group")
            .take(100_000)
        {
            // Pages are counted from one here.
            let page = group.count("page").unwrap_or(1).saturating_sub(1) as usize;
            for item in group.children().take(100_000) {
                if let Some(drawable) = self.drawable(item, 0) {
                    let of = item.follow();
                    let behind = of.flag("behind").or_else(|| of.flag("background"));
                    floating.push((page, behind == Some(true), drawable));
                }
            }
        }
        Pages {
            width: length(print, "page-width", 595.0).max(10.0),
            height: length(print, "page-height", 842.0).max(10.0),
            margins: ["left", "top", "right", "bottom"].map(|side| length(margins, side, 56.0)),
            header: length(margins, "header", 36.0),
            footer: length(margins, "footer", 36.0),
            body: story.filter(|_| says("kSFWPHasBodyProperty") != 0),
            columns,
            sections,
            floating,
            endnotes: says("kSFWPFootnoteKindProperty") > 0,
        }
    }
}
