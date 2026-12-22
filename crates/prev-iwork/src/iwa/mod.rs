//! Files of 2013 and later: objects as Protocol Buffers messages in
//! compressed `.iwa` files.
//!
//! Apple describes none of it. The numbers of message types and fields here
//! were learned from the definitions gathered in iwork-viewer (Apache-2.0;
//! its notices name numbers-parser, SheetJS and libetonyek as their source)
//! and checked against the files themselves.

mod chart;
mod drawables;
mod keynote;
mod look;
mod numbers;
mod pages;
mod table;
mod text;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

pub use keynote::Deck;
pub use look::end_named;
pub use numbers::Book;

use crate::format::Format;
use crate::model::{CharStyle, ParaStyle};
use crate::objects::Objects;
use crate::package::Package;

type StyleId = Option<u64>;

/// Styles worked out so far, by the number of their object.
#[derive(Default)]
struct Caches {
    paragraphs: HashMap<u64, (Arc<ParaStyle>, Arc<CharStyle>)>,
    /// By paragraph style and character style.
    characters: HashMap<(StyleId, StyleId), Arc<CharStyle>>,
    lists: HashMap<u64, Arc<text::ListStyle>>,
}

/// By the two halves of their UUID.
type CustomFormats = HashMap<(Option<u64>, Option<u64>), Format>;

pub struct Reader {
    objects: Objects,
    caches: Mutex<Caches>,
    custom: OnceLock<CustomFormats>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keynote,
    Pages,
    Numbers,
}

impl Reader {
    pub fn open(package: Arc<Package>) -> Self {
        Self {
            objects: Objects::open(package),
            caches: Mutex::default(),
            custom: OnceLock::new(),
        }
    }

    fn caches(&self) -> MutexGuard<'_, Caches> {
        self.caches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The document is always object 1. Keynote and Numbers use the same
    /// type for it.
    pub fn kind(&self) -> Option<Kind> {
        let document = self.objects.get(1)?;
        match document.kind {
            10000 => Some(Kind::Pages),
            1 if document.msg().get(8).is_some() => Some(Kind::Numbers),
            1 => Some(Kind::Keynote),
            _ => None,
        }
    }
}
