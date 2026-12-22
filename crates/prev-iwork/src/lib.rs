//! Reads the files of Apple's Keynote, Pages and Numbers into plain values:
//! today's packages of `.iwa` files and the XML of iWork '08 and '09.
//!
//! Nothing is drawn here. Damaged parts are left out instead of failing the
//! whole document.

pub mod format;
mod iwa;
pub mod lists;
pub mod model;
mod objects;
mod package;
mod shapes;
mod snappy;
#[cfg(test)]
mod tests;
mod wire;
mod xml;

use std::fmt;
use std::sync::Arc;

pub use package::{Package, Source};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Encrypted,
    Damaged(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encrypted => f.write_str("the document is password protected"),
            Self::Damaged(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// A document, by the program that made it.
pub enum Document {
    Keynote(Deck),
    Pages(Box<model::Pages>),
    Numbers(Book),
}

pub struct Deck(AnyDeck);

enum AnyDeck {
    Iwa(iwa::Deck),
    Xml(xml::Deck),
}

pub struct Book(AnyBook);

enum AnyBook {
    Iwa(iwa::Book),
    Xml(xml::Book),
}

impl Document {
    pub fn open(package: &Arc<Package>) -> Result<Self> {
        if package.is_encrypted() {
            return Err(Error::Encrypted);
        }
        if let Some(root) = xml::root(package) {
            return xml::open(package, &root);
        }
        let damaged = || Error::Damaged("the document's index is damaged".into());
        let reader = iwa::Reader::open(Arc::clone(package));
        match reader.kind().ok_or_else(damaged)? {
            iwa::Kind::Keynote => iwa::Deck::open(reader)
                .filter(|deck| deck.count() > 0)
                .map(|deck| Self::Keynote(Deck(AnyDeck::Iwa(deck)))),
            iwa::Kind::Pages => reader.pages().map(|pages| Self::Pages(Box::new(pages))),
            iwa::Kind::Numbers => {
                iwa::Book::open(reader).map(|book| Self::Numbers(Book(AnyBook::Iwa(book))))
            }
        }
        .ok_or_else(damaged)
    }
}

impl Deck {
    pub fn count(&self) -> usize {
        match &self.0 {
            AnyDeck::Iwa(deck) => deck.count(),
            AnyDeck::Xml(deck) => deck.count(),
        }
    }

    /// Width and height of every slide, in points.
    pub fn size(&self) -> (f32, f32) {
        match &self.0 {
            AnyDeck::Iwa(deck) => deck.size,
            AnyDeck::Xml(deck) => deck.size,
        }
    }

    pub fn title(&self, index: usize) -> Option<String> {
        match &self.0 {
            AnyDeck::Iwa(deck) => deck.title(index),
            AnyDeck::Xml(deck) => deck.title(index),
        }
    }

    /// A slide with its master, every build done.
    pub fn slide(&self, index: usize) -> Option<model::Slide> {
        match &self.0 {
            AnyDeck::Iwa(deck) => deck.slide(index),
            AnyDeck::Xml(deck) => deck.slide(index),
        }
    }
}

impl Book {
    /// The names of each table's sheet and of the table.
    pub fn names(&self) -> Vec<(String, String)> {
        let own = |(sheet, table): (&str, &str)| (sheet.to_owned(), table.to_owned());
        match &self.0 {
            AnyBook::Iwa(book) => book.names().map(own).collect(),
            AnyBook::Xml(book) => book.names().map(own).collect(),
        }
    }

    pub fn table(&self, index: usize) -> Option<model::Table> {
        match &self.0 {
            AnyBook::Iwa(book) => book.table(index),
            AnyBook::Xml(book) => book.table(index),
        }
    }
}
