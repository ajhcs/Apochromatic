//! The parts of an Office file: a ZIP archive of XML, with relationships
//! between them. Sizes are bounded, so a hostile file cannot exhaust memory.

use std::sync::Arc;

use crate::Result;

pub type Node<'a> = roxmltree::Node<'a, 'a>;

pub struct Package {}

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
pub struct Relations {}

impl Relations {
    pub fn get(&self, _id: &str) -> Option<&Related> {
        todo!()
    }

    /// The first part whose relationship type ends with `kind`, such as
    /// "slideLayout".
    pub fn of_kind(&self, _kind: &str) -> Option<&str> {
        todo!()
    }
}

impl Package {
    pub fn open(_bytes: Vec<u8>) -> Result<Self> {
        todo!()
    }

    pub fn bytes(&self, _part: &str) -> Option<Arc<[u8]>> {
        todo!()
    }

    /// An XML part, kept once read: masters are used by every slide.
    pub fn text(&self, _part: &str) -> Option<Arc<str>> {
        todo!()
    }

    pub fn relations(&self, _part: &str) -> Arc<Relations> {
        todo!()
    }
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

/// An attribute by local name, read as a number.
pub fn number(node: Node<'_>, name: &str) -> Option<f32> {
    node.attribute(name)?.trim().parse().ok()
}

/// An on or off attribute.
pub fn flag(node: Node<'_>, name: &str) -> Option<bool> {
    Some(matches!(node.attribute(name)?, "1" | "true" | "on"))
}
