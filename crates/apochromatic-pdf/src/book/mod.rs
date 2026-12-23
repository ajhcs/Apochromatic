//! Books and web pages: text without pages of its own, laid out by MuPDF
//! for a page the size of a book's.
//!
//! MuPDF lays out a whole file or chapter at once, a third of a second for
//! a long novel. Here the text is cut into pieces of a few pages (see
//! `markup`), so the first page is there at once and the rest follows
//! while nothing else is asked for. A piece begins with a paragraph that
//! begins on the last page the piece before shows, at the same height, so
//! nothing in the pages tells where one ends.

mod charset;
mod cover;
mod css;
mod epub;
mod fb2;
mod html;
mod markup;
mod mobi;
mod mobi_index;
mod pack;
mod tokens;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use apochromatic_fonts::{Face, Style};
use apochromatic_office::Properties;
use mupdf::{DestinationKind, TextPageFlags};

use crate::engine::{ExportOptions, Form, Growth, Link, LinkTarget, OutlineItem};
use crate::geometry::{Point, Rect};
use crate::made_pages::{MadePage, PageSource, Shown, guard};
use crate::mupdf_engine::document_page_display;
use crate::mupdf_pages;

use markup::{Cursor, Head, Limit, Piece, Place, Sheet, Surroundings, Target};
use pack::Pack;

pub(crate) use epub::open_epub;
pub(crate) use fb2::open_fb2;
pub(crate) use html::open_html;
pub(crate) use mobi::open_mobi;

/// A page of 6 by 9 inches, in points, and its text size.
const PAGE: (f32, f32) = (432.0, 648.0);
const TEXT_SIZE: f32 = 11.0;
/// Last in every style sheet: a file's own margins are for other paper.
const MARGINS: &str = "@page{margin:50pt 46pt 54pt 46pt}";

/// Text in the first piece, so the first page is there soon, and in those
/// after it: a step lays out a dozen pages in a few milliseconds.
const FIRST_PIECE: usize = 6 * 1024;
const PIECE: usize = 64 * 1024;
/// A single table or paragraph longer than this is cut wherever it is.
const LONGEST_PIECE: usize = 256 * 1024;

const KEPT_PIECES: usize = 6;
const KEPT_PARTS: usize = 2;
/// Files a piece carries: pictures and fonts.
const MAX_CARRIED: usize = 96 << 20;
const MAX_CSS: usize = 2 << 20;
const MAX_PAGES: usize = 200_000;
const MAX_PLACES: usize = 1_000_000;
const MAX_ENTRIES: usize = 20_000;

type Result<T> = apochromatic_office::Result<T>;

fn invalid(reason: impl Into<String>) -> apochromatic_office::Error {
    apochromatic_office::Error::Invalid(reason.into())
}

fn engine(error: mupdf::Error) -> apochromatic_office::Error {
    invalid(error.to_string())
}

/// An entry of a table of contents.
#[derive(Debug, Clone, Default, PartialEq)]
struct Entry {
    title: String,
    place: Option<Place>,
    children: Vec<Entry>,
}

/// What a file says about itself.
#[derive(Debug, Clone, Default)]
struct About {
    format: &'static str,
    properties: Properties,
    language: String,
    contents: Vec<Entry>,
    /// Text without a style sheet is set as a novel is.
    novel: bool,
    right_to_left: bool,
}

/// A file taken apart: its texts in reading order, and what they use.
trait Shelf {
    fn parts(&self) -> usize;
    /// The markup of a part.
    fn text(&self, part: usize) -> Rc<str>;
    /// The name of a part, which addresses in it are relative to.
    fn path(&self, _part: usize) -> String {
        String::new()
    }
    /// A picture, style sheet or font of the file by its address, and the
    /// name addresses in it are relative to.
    fn resource(&self, base: &str, address: &str) -> Option<(String, Rc<[u8]>)>;
    fn target(&self, part: usize, address: &str) -> Option<Target>;
    fn mobi(&self) -> bool {
        false
    }
    /// Whether the file says that this picture, the first of the part, is
    /// its cover. `name` is what `resource` calls it.
    fn is_cover(&self, _part: usize, _name: &str, _bytes: &[u8]) -> bool {
        false
    }
}

/// An address outside the file, when it is one to open.
fn outside(address: &str) -> Option<Target> {
    let address = address.trim();
    let (scheme, _) = address.split_once(':')?;
    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto"
    )
    .then(|| Target::Address(address.to_owned()))
}

/// Text of a part with what each of its pieces needs.
struct Part {
    text: Rc<str>,
    head: Head,
    css: String,
    breaks: css::Breaks,
    /// The fonts the style sheets use.
    fonts: Vec<(String, Rc<[u8]>)>,
    run_on: bool,
    novel: bool,
}

/// What the writer of a piece asks for, and the pictures it asked for.
struct Carrier<'a> {
    shelf: &'a dyn Shelf,
    part: usize,
    base: String,
    fonts: &'a Fonts,
    right_to_left: bool,
    breaks: &'a css::Breaks,
    names: HashMap<String, Option<String>>,
    carried: Vec<(String, Rc<[u8]>)>,
    /// What the file calls the first of the pictures.
    first: Option<String>,
    size: usize,
}

impl Surroundings for Carrier<'_> {
    fn picture(&mut self, address: &str) -> Option<String> {
        if address.len() < 4096
            && let Some(known) = self.names.get(address)
        {
            return known.clone();
        }
        let found = if let Some(data) = pack::data_address(address) {
            Some((String::new(), Rc::from(data)))
        } else {
            self.shelf.resource(&self.base, address)
        };
        let name = found.and_then(|(own, bytes): (String, Rc<[u8]>)| {
            let kind = pack::picture_kind(&bytes)?;
            self.size = self.size.checked_add(bytes.len())?;
            if self.size > MAX_CARRIED {
                return None;
            }
            self.first.get_or_insert(own);
            let name = format!("p{}.{kind}", self.carried.len());
            self.carried.push((name.clone(), bytes));
            Some(name)
        });
        if address.len() < 4096 {
            self.names.insert(address.to_owned(), name.clone());
        }
        name
    }

    fn target(&mut self, address: &str) -> Option<Target> {
        self.shelf.target(self.part, address)
    }

    fn sign_font(&mut self, sign: char) -> Option<usize> {
        self.fonts.for_sign(sign)
    }

    fn mobi(&self) -> bool {
        self.shelf.mobi()
    }

    fn right_to_left(&self) -> bool {
        self.right_to_left
    }

    fn page_before(&self, name: &str, list: &[(String, String)]) -> bool {
        let value = |name| markup::value_of(list, &[name]).unwrap_or("");
        self.breaks
            .before(name, value("class"), value("id"), value("style"))
    }
}

/// Where a piece of the text is in the book.
#[derive(Debug, Clone)]
struct Section {
    part: usize,
    cursor: Cursor,
    limit: Limit,
    /// The first page of the book it shows, its first page shown, and how
    /// many it shows.
    first: usize,
    skip: usize,
    count: usize,
}

/// A piece laid out.
struct Laid {
    document: mupdf::Document,
    piece: Piece,
    pages: usize,
    pictures: usize,
    /// The first picture, when the book begins with this piece and the file
    /// calls it the cover.
    cover: Option<Rc<[u8]>>,
}

impl Laid {
    /// The page and the height on it of an element.
    fn find(&self, id: &str) -> Option<(usize, f32)> {
        let uri = format!("{}#{id}", pack::TEXT);
        let found = self.document.resolve_link(&uri).ok()??;
        let top = match found.kind {
            DestinationKind::XYZ { top, .. } => top.unwrap_or(0.0),
            _ => 0.0,
        };
        let page = found.loc.page_number as usize;
        (page < self.pages && top.is_finite()).then_some((page, top))
    }

    /// How a page begins, to tell whether two show the same.
    fn beginning(&self, page: usize) -> String {
        let text = self
            .document
            .load_page(page as i32)
            .and_then(|page| page.to_text_page(TextPageFlags::empty()));
        let Ok(text) = text else {
            return String::new();
        };
        text.blocks()
            .flat_map(|block| {
                block
                    .lines()
                    .flat_map(|line| line.chars().filter_map(|c| c.char()).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            })
            .filter(|c| !c.is_whitespace())
            .take(60)
            .collect()
    }
}

/// The piece to lay out next.
struct Next {
    part: usize,
    cursor: Cursor,
    /// When it goes on on a page already shown: where to begin on a new
    /// page instead, and how that shown page's follower begins.
    otherwise: Option<(Cursor, String)>,
}

pub(crate) struct Book {
    shelf: Box<dyn Shelf>,
    about: About,
    fonts: Fonts,
    sections: Vec<Section>,
    pages: usize,
    next: Option<Next>,
    /// What MuPDF put above a lowered piece on its own the last time,
    /// which makes the first try fit the next time.
    lead: Cell<f32>,
    places: HashMap<Place, (usize, f32)>,
    /// The page that holds only the cover.
    cover: Option<cover::Cover>,
    /// Least recently used first.
    laid: RefCell<Vec<(usize, Rc<Laid>)>>,
    parts: RefCell<Vec<(usize, Rc<Part>)>>,
}

/// The fonts for files that name none, by the names MuPDF asks for them.
struct Fonts {
    /// A serif made for reading at length.
    text: Option<(&'static str, Arc<Face>)>,
    /// Fonts with the signs others are without.
    signs: Vec<(&'static str, Arc<Face>)>,
}

impl Fonts {
    fn find() -> Self {
        const TEXT: &[&str] = &[
            "Charter",
            "Iowan Old Style",
            "Source Serif 4",
            "Source Serif Pro",
            "Georgia",
            "Cambria",
            "Palatino Linotype",
            "Libertinus Serif",
            "Noto Serif",
            "Times New Roman",
            "Liberation Serif",
            "DejaVu Serif",
        ];
        const SIGNS: &[&str] = &[
            "Cambria Math",
            "STIX Two Math",
            "Noto Sans Math",
            "Segoe UI Symbol",
            "Segoe UI Emoji",
            "Apple Symbols",
            "Noto Sans Symbols2",
            "DejaVu Sans",
        ];
        let book = crate::fonts::book();
        let find = |name: &&'static str| Some((*name, book.find(name, Style::default())?));
        Self {
            text: TEXT.iter().find_map(find),
            signs: SIGNS.iter().filter_map(find).collect(),
        }
    }

    fn for_sign(&self, sign: char) -> Option<usize> {
        if self.text.as_ref().is_some_and(|(_, face)| face.has(sign)) {
            return None;
        }
        self.signs.iter().position(|(_, face)| face.has(sign))
    }
}

/// Comes before the file's own style, and so gives way to it.
fn first_style(fonts: &Fonts) -> String {
    let family = fonts
        .text
        .as_ref()
        .map_or("serif".to_owned(), |face| format!("\"{}\",serif", face.0));
    let mut style = format!(
        "body{{margin:0;font-family:{family};line-height:1.35}}\
         a:link{{color:#1f5fa8;text-decoration:none}}\
         center{{display:block;text-align:center}}\
         tt,code,kbd,samp,pre{{font-family:monospace;font-size:0.88em}}\
         pre{{white-space:pre-wrap;line-height:1.25}}\
         pre code,pre samp,pre tt{{font-size:1em}}\
         u{{text-decoration:underline}}\
         s,strike{{text-decoration:line-through}}\
         big{{font-size:1.17em}}\
         dfn{{font-style:italic}}\
         mark{{background-color:#fff2a8}}\
         details,dialog,fieldset,form,legend,noscript,summary,dir{{display:block}}\
         figure{{margin:1em 0}}\
         figcaption{{font-size:0.9em}}\
         table[border] td,table[border] th{{border:1px solid #999}}\
         hr{{border-width:0.5px;border-color:#999;margin:1em 0}}"
    );
    for (index, (name, _)) in fonts.signs.iter().enumerate() {
        style.push_str(&format!("apo-f{index}{{font-family:\"{name}\"}}"));
    }
    style
}

/// How a novel is set, for one that does not say.
const NOVEL: &str = "p{margin:0;text-indent:1.3em;text-align:justify}\
    h1,h2,h3{text-align:center;margin:1.5em 0 1em 0}\
    h1+p,h2+p,h3+p,h4+p,hr+p{text-indent:0}\
    blockquote{margin:0.8em 1.6em}";

const MOBI: &str = "p{margin:0}dl,ol,ul{margin:0}blockquote{margin:0 0 0 1em}";

impl Book {
    /// Lays out the first pages. Fails when the file has no text at all.
    fn open(shelf: Box<dyn Shelf>, about: About) -> Result<Self> {
        let mut book = Self {
            shelf,
            about,
            fonts: Fonts::find(),
            sections: Vec::new(),
            pages: 0,
            next: Some(Next {
                part: 0,
                cursor: Cursor::default(),
                otherwise: None,
            }),
            lead: Cell::new(0.0),
            places: HashMap::new(),
            cover: None,
            laid: RefCell::new(Vec::new()),
            parts: RefCell::new(Vec::new()),
        };
        while book.pages == 0 && book.next.is_some() {
            book.step();
        }
        if book.pages == 0 {
            return Err(invalid("the file has no text"));
        }
        book.cover = book.laid(0).ok().and_then(|laid| {
            let shown = book.sections[0].count;
            cover::Cover::find(&laid.document, shown, laid.cover.clone()?)
        });
        Ok(book)
    }

    fn part(&self, part: usize) -> Rc<Part> {
        let mut parts = self.parts.borrow_mut();
        if let Some(at) = parts.iter().position(|(index, _)| *index == part) {
            let entry = parts.remove(at);
            parts.push(entry);
            return Rc::clone(&parts[parts.len() - 1].1);
        }
        let text = self.shelf.text(part);
        let head = markup::head(&text);
        let mut dress = Dress {
            shelf: self.shelf.as_ref(),
            css: String::new(),
            fonts: Vec::new(),
            size: 0,
            sheets: 0,
        };
        let base = self.shelf.path(part);
        for sheet in &head.sheets {
            match sheet {
                Sheet::Text(text) => dress.add(&base, text, 0),
                Sheet::Address(address) => dress.fetch(&base, address, 0),
            }
        }
        let made = Rc::new(Part {
            run_on: self.shelf.mobi() && markup::runs_on(&text),
            novel: self.about.novel && dress.css.trim().is_empty(),
            breaks: css::Breaks::read(&dress.css),
            css: dress.css,
            fonts: dress.fonts,
            head,
            text,
        });
        parts.push((part, Rc::clone(&made)));
        if parts.len() > KEPT_PARTS {
            parts.remove(0);
        }
        made
    }

    fn lay_out(&self, part: usize, cursor: &Cursor, limit: Limit) -> Result<Laid> {
        let source = self.part(part);
        let right_to_left = if source.head.directed {
            source.head.right_to_left
        } else {
            self.about.right_to_left || reads_right_to_left(&self.about.language)
        };
        let mut carrier = Carrier {
            shelf: self.shelf.as_ref(),
            part,
            base: self.shelf.path(part),
            fonts: &self.fonts,
            right_to_left,
            breaks: &source.breaks,
            names: HashMap::new(),
            carried: Vec::new(),
            first: None,
            size: 0,
        };
        let start = if cursor.offset < source.head.offset {
            Cursor::at(source.head.offset)
        } else {
            cursor.clone()
        };
        let piece = markup::write(&source.text, &start, limit, source.run_on, &mut carrier);

        let mut html = String::with_capacity(piece.body.len() + source.css.len() + 2048);
        html.push_str("<html");
        html.push_str(&source.head.html);
        if !source.head.html.contains(" lang=") && !self.about.language.is_empty() {
            html.push_str(" lang=\"");
            tokens::escape(&self.about.language, &mut html);
            html.push('"');
        }
        html.push_str("><head><style>");
        let mut css = first_style(&self.fonts);
        if self.shelf.mobi() {
            css.push_str(MOBI);
        } else if source.novel {
            css.push_str(NOVEL);
        }
        if right_to_left {
            css.push_str("ul,ol{margin:1em 2em 1em 0;padding:0}");
            // MuPDF indents the wrong end of such lines.
            if source.novel {
                css.push_str("p{text-indent:0;margin:0 0 0.5em 0}");
            }
        }
        css.push_str(&source.css);
        if right_to_left {
            css.push_str("li{list-style-type:none}");
        }
        css.push_str(MARGINS);
        tokens::escape(&css, &mut html);
        html.push_str("</style></head><body");
        html.push_str(&source.head.body);
        if !source.head.directed && right_to_left {
            html.push_str(" dir=\"rtl\"");
        }
        html.push('>');
        html.push_str(&piece.body);
        html.push_str("</body></html>");

        let mut pack = Pack::new(&html);
        let files = source.fonts.iter().chain(&carrier.carried);
        for (name, bytes) in files {
            pack.add(name, bytes);
        }
        crate::fonts::install();
        let mut document =
            mupdf::Document::from_bytes(&pack.finish(), "application/epub+zip").map_err(engine)?;
        document.layout(PAGE.0, PAGE.1, TEXT_SIZE).map_err(engine)?;
        let pages = document.page_count().map_err(engine)?.max(1) as usize;
        let cover = (part == 0 && cursor.offset == 0)
            .then(|| carrier.carried.first().zip(carrier.first.as_ref()))
            .flatten()
            .filter(|((_, bytes), name)| self.shelf.is_cover(part, name, bytes))
            .map(|((_, bytes), _)| Rc::clone(bytes));
        Ok(Laid {
            document,
            piece,
            pages,
            pictures: carrier.carried.len(),
            cover,
        })
    }

    /// Lays out a piece that goes on on a page already shown, so that its
    /// text falls where that page has it. `None` when it does not. Also
    /// returns the space it took above the text.
    fn lay_out_lowered(&self, next: &Next, limit: Limit, follower: &str) -> Option<(Laid, f32)> {
        let wanted = next.cursor.down?;
        let guess = (wanted - self.lead.get()).max(0.0);
        let mut cursor = next.cursor.clone().lowered(Some(guess));
        for _ in 0..3 {
            let laid = self.lay_out(next.part, &cursor, limit).ok()?;
            let (page, height) = laid.find(&laid.piece.marks.first()?.id)?;
            if page == 0 && (height - wanted).abs() < 0.05 {
                let same = laid.pages > 1 && laid.beginning(1) == follower;
                let down = cursor.down?;
                self.lead.set(wanted - down);
                return same.then_some((laid, down));
            }
            let down = cursor.down? + wanted - height - page as f32 * PAGE.1;
            if down < 0.0 {
                return None;
            }
            cursor.down = Some(down);
        }
        None
    }

    /// Lays out one more piece.
    fn step(&mut self) {
        let Some(mut next) = self.next.take() else {
            return;
        };
        if next.part >= self.shelf.parts() || self.pages >= MAX_PAGES {
            return;
        }
        let mut limit = Limit {
            bytes: if self.pages == 0 { FIRST_PIECE } else { PIECE },
            anywhere: false,
        };
        loop {
            let mut down = None;
            let laid = match &next.otherwise {
                None => self.lay_out(next.part, &next.cursor, limit),
                Some((otherwise, follower)) => {
                    let Some((laid, space)) = self.lay_out_lowered(&next, limit, follower) else {
                        // Show the rest of the piece before after all, and
                        // go on after it on a new page.
                        self.show_rest_of_last();
                        next.cursor = otherwise.clone();
                        next.otherwise = None;
                        continue;
                    };
                    down = Some(space);
                    Ok(laid)
                }
            };
            let Ok(laid) = laid else {
                // A piece MuPDF cannot read must not end the book.
                self.skip_part(&next);
                return;
            };
            let skip = usize::from(next.otherwise.is_some());
            let shown = Section {
                part: next.part,
                cursor: next.cursor.clone().lowered(down),
                limit,
                first: self.pages,
                skip,
                count: laid.pages.saturating_sub(skip),
            };
            if let Some(cursor) = &laid.piece.rest {
                let going_on = laid.piece.marks.iter().rev().find_map(|mark| {
                    if mark.cursor.offset <= next.cursor.offset {
                        return None;
                    }
                    let (page, height) = laid.find(&mark.id)?;
                    (page + 1 < laid.pages).then_some((page, height, mark))
                });
                if let Some((page, height, mark)) = going_on.filter(|(page, ..)| *page >= skip) {
                    let lowered = mark.cursor.clone().lowered(Some(height));
                    let after = Next {
                        part: next.part,
                        cursor: lowered,
                        otherwise: Some((cursor.clone(), laid.beginning(page + 1))),
                    };
                    let count = page + 1 - skip;
                    self.show(Section { count, ..shown }, laid);
                    self.next = Some(after);
                    return;
                }
                if !limit.anywhere {
                    if limit.bytes >= LONGEST_PIECE {
                        limit.anywhere = true;
                    } else {
                        limit.bytes *= 4;
                    }
                    continue;
                }
                let after = Next {
                    part: next.part,
                    cursor: cursor.clone(),
                    otherwise: None,
                };
                self.show(shown, laid);
                self.next = Some(after);
                return;
            }
            let after = Next {
                part: next.part + 1,
                cursor: Cursor::default(),
                otherwise: None,
            };
            self.show(shown, laid);
            self.next = Some(after);
            return;
        }
    }

    fn skip_part(&mut self, next: &Next) {
        eprintln!("Apochromatic: part {} cannot be laid out", next.part + 1);
        self.next = Some(Next {
            part: next.part + 1,
            cursor: Cursor::default(),
            otherwise: None,
        });
    }

    /// Adds the pages of a piece to the book.
    fn show(&mut self, section: Section, laid: Laid) {
        if section.cursor.offset == 0 {
            let start = Place {
                part: section.part,
                id: None,
            };
            self.places.entry(start).or_insert((self.pages, 0.0));
        }
        self.pages += section.count;
        self.sections.push(section);
        let index = self.sections.len() - 1;
        self.learn_places(index, &laid);
        self.keep(index, Rc::new(laid));
    }

    fn show_rest_of_last(&mut self) {
        let Some(index) = self.sections.len().checked_sub(1) else {
            return;
        };
        let Ok(laid) = self.laid(index) else {
            return;
        };
        let section = &mut self.sections[index];
        let count = laid.pages.saturating_sub(section.skip);
        self.pages += count.saturating_sub(section.count);
        section.count = section.count.max(count);
        self.learn_places(index, &laid);
    }

    fn learn_places(&mut self, index: usize, laid: &Laid) {
        let section = &self.sections[index];
        for (own, id) in &laid.piece.ids {
            if self.places.len() >= MAX_PLACES {
                return;
            }
            let place = Place {
                part: section.part,
                id: Some(own.as_str().into()),
            };
            if self.places.contains_key(&place) {
                continue;
            }
            if let Some((page, height)) = laid.find(id)
                && page >= section.skip
                && page - section.skip < section.count
            {
                let page = section.first + page - section.skip;
                self.places.insert(place, (page, height));
            }
        }
    }

    fn keep(&self, index: usize, laid: Rc<Laid>) {
        let mut kept = self.laid.borrow_mut();
        kept.push((index, laid));
        if kept.len() > KEPT_PIECES {
            kept.remove(0);
        }
    }

    fn laid(&self, index: usize) -> Result<Rc<Laid>> {
        {
            let mut kept = self.laid.borrow_mut();
            if let Some(at) = kept.iter().position(|(other, _)| *other == index) {
                let entry = kept.remove(at);
                let laid = Rc::clone(&entry.1);
                kept.push(entry);
                return Ok(laid);
            }
        }
        let section = &self.sections[index];
        let laid = Rc::new(self.lay_out(section.part, &section.cursor, section.limit)?);
        self.keep(index, Rc::clone(&laid));
        Ok(laid)
    }

    /// The piece that shows a page, and its page there.
    fn find_page(&self, page: usize) -> Result<(usize, usize)> {
        let index = self
            .sections
            .partition_point(|section| section.first + section.count <= page);
        let section = self
            .sections
            .get(index)
            .ok_or_else(|| invalid("there is no such page"))?;
        Ok((index, section.skip + page - section.first))
    }

    fn place(&self, place: &Place) -> Option<LinkTarget> {
        let found = self.places.get(place).or_else(|| {
            // An id that is not there still says which chapter.
            let start = Place {
                part: place.part,
                id: None,
            };
            self.next
                .is_none()
                .then(|| self.places.get(&start))
                .flatten()
        });
        found.map(|(page, height)| {
            // All of the cover is where its picture was laid out.
            let height = if self.cover_at(*page).is_some() {
                0.0
            } else {
                *height
            };
            LinkTarget::Page {
                index: *page,
                point: Some(Point::new(0.0, (height - 8.0).max(0.0))),
            }
        })
    }

    fn cover_at(&self, page: usize) -> Option<&cover::Cover> {
        self.cover.as_ref().filter(|cover| cover.page == page)
    }

    fn links(&self, laid: &Laid, page: usize) -> Vec<Link> {
        let Ok(links) = laid
            .document
            .load_page(page as i32)
            .and_then(|page| page.links())
        else {
            return Vec::new();
        };
        links
            .filter_map(|link| {
                let number = link.uri.strip_prefix("apo://")?.trim_end_matches('/');
                let target = laid.piece.targets.get(number.parse::<usize>().ok()?)?;
                let target = match target {
                    Target::Place(place) => self.place(place)?,
                    Target::Address(address) => LinkTarget::Uri(address.clone()),
                };
                let bounds = link.bounds;
                Some(Link {
                    bounds: Rect::new(bounds.x0, bounds.y0, bounds.x1, bounds.y1),
                    target,
                })
            })
            .take(5000)
            .collect()
    }

    fn entries(&self, entries: &[Entry], depth: usize, left: &mut usize) -> Vec<OutlineItem> {
        let mut items = Vec::new();
        for entry in entries {
            if *left == 0 || depth > 16 {
                break;
            }
            *left -= 1;
            items.push(OutlineItem {
                title: entry.title.clone(),
                target: entry.place.as_ref().and_then(|place| self.place(place)),
                children: self.entries(&entry.children, depth + 1, left),
            });
        }
        items
    }

    /// Whether nothing shows, as in a page that is all script. Lays out
    /// more of the file until something does.
    fn is_blank(&mut self) -> bool {
        const LOOKED_THROUGH: usize = 40;
        let mut index = 0;
        loop {
            while index < self.sections.len() {
                let shows = self.laid(index).is_ok_and(|laid| {
                    laid.pictures > 0
                        || (0..laid.pages).any(|page| !laid.beginning(page).is_empty())
                });
                if shows {
                    return false;
                }
                index += 1;
            }
            if self.next.is_none() || self.pages > LOOKED_THROUGH {
                return true;
            }
            self.step();
        }
    }
}

fn reads_right_to_left(language: &str) -> bool {
    let first = language.split(['-', '_']).next().unwrap_or("");
    matches!(
        first.to_ascii_lowercase().as_str(),
        "ar" | "he" | "iw" | "fa" | "ur" | "yi" | "ps" | "sd" | "ug" | "dv"
    )
}

/// Gathers the style sheets of a part.
struct Dress<'a> {
    shelf: &'a dyn Shelf,
    css: String,
    fonts: Vec<(String, Rc<[u8]>)>,
    size: usize,
    sheets: usize,
}

impl Dress<'_> {
    fn fetch(&mut self, base: &str, address: &str, depth: usize) {
        self.sheets += 1;
        if self.sheets > 64 {
            return;
        }
        if let Some((name, bytes)) = self.shelf.resource(base, address)
            && bytes.len() <= MAX_CSS
        {
            self.add(&name, &charset::decode(&bytes), depth);
        }
    }

    fn add(&mut self, base: &str, text: &str, depth: usize) {
        if depth < 4 {
            for address in css::imports(text) {
                self.fetch(base, &address, depth + 1);
            }
        }
        if self.css.len() + text.len() > MAX_CSS {
            return;
        }
        let shelf = self.shelf;
        let (fonts, size) = (&mut self.fonts, &mut self.size);
        let cleaned = css::clean(text, &mut |address| {
            let (_, bytes) = shelf.resource(base, address)?;
            if !pack::is_font(&bytes) || *size + bytes.len() > MAX_CARRIED / 4 {
                return None;
            }
            if let Some((name, _)) = fonts.iter().find(|(_, other)| *other == bytes) {
                return Some(name.clone());
            }
            *size += bytes.len();
            let name = format!("f{}.otf", fonts.len());
            fonts.push((name.clone(), bytes));
            Some(name)
        });
        self.css.push_str(&cleaned);
        self.css.push('\n');
    }
}

impl PageSource for Book {
    fn format(&self) -> &str {
        self.about.format
    }

    fn form(&self) -> Form {
        Form::Book
    }

    fn count(&self) -> usize {
        self.pages
    }

    fn size(&self, _page: usize) -> (f32, f32) {
        PAGE
    }

    fn page(&self, page: usize) -> Result<MadePage> {
        Ok(MadePage {
            pdf: self.pdf(&[page])?,
            links: Vec::new(),
            settled: true,
        })
    }

    fn display(&self, page: usize) -> Option<Result<Shown>> {
        let shown = || {
            let cover = self.cover_at(page);
            let (index, page) = self.find_page(page)?;
            let laid = self.laid(index)?;
            let mut links = self.links(&laid, page);
            if let Some(cover) = cover
                && let Ok(display) = cover.display()
            {
                // What the page leads to is on its only picture.
                links.iter_mut().for_each(|link| link.bounds = cover.area);
                return Ok((display, links));
            }
            let display = document_page_display(&laid.document, page)
                .map_err(|error| invalid(error.to_string()))?;
            Ok((display, links))
        };
        Some(shown())
    }

    fn pdf(&self, pages: &[usize]) -> Result<Vec<u8>> {
        let failed = |error: crate::engine::Error| invalid(error.to_string());
        let mut whole = mupdf_pages::Binder::new();
        for page in pages {
            if let Some(cover) = self.cover_at(*page)
                && let Ok(part) = cover.pdf()
            {
                whole.append(&part).map_err(failed)?;
                continue;
            }
            let (index, page) = self.find_page(*page)?;
            let laid = self.laid(index)?;
            // One page at a time: over several, the binding's conversion
            // writes the first into all of them.
            let page = page as i32;
            let part = laid
                .document
                .convert_to_pdf(page, page, 0)
                .map_err(engine)?;
            whole.append(&part).map_err(failed)?;
        }
        mupdf_pages::export(whole.whole(), &ExportOptions::default()).map_err(failed)
    }

    fn properties(&self) -> Properties {
        self.about.properties.clone()
    }

    fn outline(&self) -> Vec<OutlineItem> {
        self.entries(&self.about.contents, 0, &mut { MAX_ENTRIES })
    }

    fn grow(&mut self) -> Growth {
        self.step();
        if self.next.is_some() {
            Growth::More
        } else {
            Growth::Finished
        }
    }
}

/// Opens what `take_apart` makes of the file as a document.
fn open(
    take_apart: impl FnOnce() -> Result<(Box<dyn Shelf>, About)>,
) -> crate::engine::Result<Box<dyn crate::engine::Document>> {
    open_when(take_apart, |_| true)
}

/// Opens the file if `good` finds the book worth showing.
fn open_when(
    take_apart: impl FnOnce() -> Result<(Box<dyn Shelf>, About)>,
    good: impl FnOnce(&mut Book) -> bool,
) -> crate::engine::Result<Box<dyn crate::engine::Document>> {
    let failed = |reason: String| crate::engine::Error::Open(reason);
    let book = guard(|| {
        let (shelf, about) = take_apart()?;
        let mut book = Book::open(shelf, about)?;
        if !good(&mut book) {
            return Err(invalid("the file shows nothing"));
        }
        Ok(book)
    })
    .ok_or_else(|| failed("the file could not be read".into()))?
    .map_err(|error| failed(error.to_string()))?;
    Ok(Box::new(crate::made_pages::MadeDocument::new(book)?))
}

#[cfg(test)]
mod tests;
