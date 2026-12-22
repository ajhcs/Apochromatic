//! The archive a document is. Files from 2013 on hold `Index/*.iwa`, or an
//! `Index.zip` with them; older ones hold one large `index.xml`. All of it
//! may sit in a folder named after the document.

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use std::sync::{Mutex, MutexGuard, PoisonError};

use zip::ZipArchive;

use crate::{Error, Result};

const MAX_ENTRIES: usize = 60_000;
const MAX_PART: u64 = 512 << 20;

pub trait Source: Read + Seek + Send {}
impl<T: Read + Seek + Send> Source for T {}

pub struct Package {
    outer: Mutex<ZipArchive<Box<dyn Source>>>,
    inner: Option<Mutex<ZipArchive<Cursor<Vec<u8>>>>>,
    /// Names without the document's folder, to whether they are in the
    /// inner archive and where.
    names: HashMap<String, (bool, usize)>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read<R: Read + Seek>(archive: &mut ZipArchive<R>, index: usize) -> Option<Vec<u8>> {
    let entry = archive.by_index(index).ok()?;
    let mut bytes = Vec::with_capacity(entry.size().min(16 << 20) as usize);
    // What a damaged entry still gave is worth having.
    let _ = entry.take(MAX_PART).read_to_end(&mut bytes);
    (!bytes.is_empty()).then_some(bytes)
}

fn names_of<R: Read + Seek>(archive: &ZipArchive<R>) -> Vec<(String, usize)> {
    (0..archive.len().min(MAX_ENTRIES))
        .filter_map(|index| {
            let name = archive.name_for_index(index)?.ok()?.replace('\\', "/");
            (!name.ends_with('/')).then_some((name, index))
        })
        .collect()
}

/// The parts that make a ZIP archive one of these documents.
const ROOTS: [&str; 6] = [
    "Index.zip",
    "Index/Document.iwa",
    "index.xml",
    "index.apxl",
    "index.xml.gz",
    "index.apxl.gz",
];

impl Package {
    pub fn open(source: Box<dyn Source>) -> Result<Self> {
        let mut outer = ZipArchive::new(source)
            .map_err(|_| Error::Damaged("the file is not a readable archive".into()))?;
        let mut listed = names_of(&outer);
        let folder = listed.iter().find_map(|(name, _)| {
            let (folder, rest) = name.split_once('/')?;
            ROOTS.contains(&rest).then(|| format!("{folder}/"))
        });
        if let Some(folder) = folder {
            for (name, _) in &mut listed {
                if let Some(rest) = name.strip_prefix(&folder) {
                    *name = rest.to_owned();
                }
            }
        }
        let mut names: HashMap<String, (bool, usize)> = listed
            .into_iter()
            .map(|(name, index)| (name, (false, index)))
            .collect();
        let mut inner = None;
        if let Some((_, index)) = names.get("Index.zip")
            && let Some(bytes) = read(&mut outer, *index)
            && let Ok(archive) = ZipArchive::new(Cursor::new(bytes))
        {
            for (name, index) in names_of(&archive) {
                let name = name
                    .find("Index/")
                    .map_or_else(|| format!("Index/{name}"), |at| name[at..].to_owned());
                names.insert(name, (true, index));
            }
            inner = Some(Mutex::new(archive));
        }
        Ok(Self {
            outer: Mutex::new(outer),
            inner,
            names,
        })
    }

    pub fn has(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.keys().map(String::as_str)
    }

    /// Whether the archive is one of these documents and not any other.
    pub fn is_document(&self) -> bool {
        ROOTS.iter().any(|name| self.has(name)) || self.is_encrypted()
    }

    pub fn bytes(&self, name: &str) -> Option<Vec<u8>> {
        let (inside, index) = *self.names.get(name)?;
        match &self.inner {
            Some(inner) if inside => read(&mut lock(inner), index),
            _ => read(&mut lock(&self.outer), index),
        }
    }

    /// Files with a password carry a check of it beside the scrambled parts.
    pub fn is_encrypted(&self) -> bool {
        self.names().any(|name| {
            let name = name.rsplit('/').next().unwrap_or_default();
            name.starts_with(".iwpv")
        })
    }

    /// The picture of the first pages that Apple's programs save, the best
    /// first.
    pub fn preview(&self) -> Option<&'static str> {
        [
            "QuickLook/Preview.pdf",
            "preview.jpg",
            "QuickLook/Thumbnail.jpg",
            "preview-web.jpg",
        ]
        .into_iter()
        .find(|name| self.has(name))
    }
}
