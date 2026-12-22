//! Stub.
use crate::model::{Slide, Table};
use crate::{Document, Error, Package, Result};
use std::sync::Arc;
pub struct Deck {
    pub size: (f32, f32),
}
impl Deck {
    pub fn count(&self) -> usize {
        0
    }
    pub fn title(&self, _: usize) -> Option<String> {
        None
    }
    pub fn slide(&self, _: usize) -> Option<Slide> {
        None
    }
}
pub struct Book;
impl Book {
    pub fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        std::iter::empty()
    }
    pub fn table(&self, _: usize) -> Option<Table> {
        None
    }
}
pub fn root(_: &Package) -> Option<String> {
    None
}
pub fn open(_: &Arc<Package>, _: &str) -> Result<Document> {
    Err(Error::Encrypted)
}
