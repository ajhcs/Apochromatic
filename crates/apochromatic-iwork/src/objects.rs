//! The objects of a document by their number. Each `.iwa` file holds some,
//! and is unpacked when one of them is first wanted.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::package::Package;
use crate::snappy;
use crate::wire::{Msg, varint};

const MAX_OBJECTS: usize = 20_000_000;
/// The most all files together may unpack to.
const MAX_TOTAL: usize = 1 << 30;

/// An object: its type, and its message in its unpacked file.
#[derive(Clone)]
pub struct Object {
    pub kind: u32,
    data: Arc<Vec<u8>>,
    range: Range<usize>,
}

impl Object {
    pub fn msg(&self) -> Msg<'_> {
        Msg(self.data.get(self.range.clone()).unwrap_or_default())
    }
}

#[derive(Default)]
struct Loaded {
    objects: HashMap<u64, Object>,
    /// Files not unpacked yet.
    waiting: Vec<String>,
    total: usize,
}

pub struct Objects {
    pub package: Arc<Package>,
    loaded: Mutex<Loaded>,
    /// The file of each object that other files use.
    places: HashMap<u64, Arc<str>>,
    /// File names of pictures and other data, by their number.
    data: HashMap<u64, String>,
}

/// Walks the objects of an unpacked file. The first message of an object is
/// the object; others are changes some other version would want.
fn scan(data: &Arc<Vec<u8>>, mut found: impl FnMut(u64, Object)) {
    let mut rest = data.as_slice();
    while !rest.is_empty() {
        let Some(length) = varint(&mut rest).and_then(|n| usize::try_from(n).ok()) else {
            return;
        };
        let Some((header, after)) = rest.split_at_checked(length) else {
            return;
        };
        let header = Msg(header);
        let mut at = data.len() - after.len();
        let mut first = None;
        for info in header.all(2) {
            let size = info.int(3).and_then(|n| usize::try_from(n).ok());
            let Some(end) = size.and_then(|size| at.checked_add(size)) else {
                return;
            };
            if end > data.len() {
                return;
            }
            first.get_or_insert((info.small(1).unwrap_or(0), at..end));
            at = end;
        }
        if let (Some(id), Some((kind, range))) = (header.int(1), first) {
            let data = Arc::clone(data);
            found(id, Object { kind, data, range });
        }
        rest = &data[at..];
    }
}

impl Objects {
    pub fn open(package: Arc<Package>) -> Self {
        let mut waiting: Vec<String> = package
            .names()
            .filter(|name| name.starts_with("Index/") && name.ends_with(".iwa"))
            .map(str::to_owned)
            .collect();
        // The files of tables, which are many, come last.
        waiting.sort_by_cached_key(|name| (name.matches('/').count(), name.clone()));
        let mut this = Self {
            package,
            loaded: Mutex::new(Loaded {
                waiting,
                ..Loaded::default()
            }),
            places: HashMap::new(),
            data: HashMap::new(),
        };
        this.read_places();
        this
    }

    fn lock(&self) -> MutexGuard<'_, Loaded> {
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `Metadata.iwa` lists every file with the objects it uses from others.
    fn read_places(&mut self) {
        self.load("Index/Metadata.iwa");
        let found = self
            .lock()
            .objects
            .values()
            .find(|object| object.kind == 11006)
            .cloned();
        let Some(metadata) = found else {
            return;
        };
        let metadata = metadata.msg();
        for component in metadata.all(3) {
            let name = component.text(3).or_else(|| component.text(2));
            if let (Some(id), Some(name)) = (component.int(1), name) {
                self.places.insert(id, format!("Index/{name}.iwa").into());
            }
        }
        let files = self.places.clone();
        for used in metadata.all(3).flat_map(|component| component.all(6)) {
            if let (Some(place), Some(object)) = (used.int(1), used.int(2))
                && let Some(file) = files.get(&place)
            {
                self.places.insert(object, Arc::clone(file));
            }
        }
        for item in metadata.all(4) {
            if let (Some(id), Some(name)) = (item.int(1), item.text(4).or_else(|| item.text(3))) {
                self.data.insert(id, name.to_owned());
            }
        }
    }

    fn load(&self, file: &str) {
        let mut loaded = self.lock();
        let Some(at) = loaded.waiting.iter().position(|name| name == file) else {
            return;
        };
        loaded.waiting.remove(at);
        if loaded.total > MAX_TOTAL {
            return;
        }
        let Some(packed) = self.package.bytes(file) else {
            return;
        };
        let data = Arc::new(snappy::unpack(&packed));
        loaded.total += data.len();
        scan(&data, |id, object| {
            if loaded.objects.len() < MAX_OBJECTS {
                loaded.objects.entry(id).or_insert(object);
            }
        });
    }

    fn known(&self, id: u64) -> Option<Object> {
        self.lock().objects.get(&id).cloned()
    }

    /// The object numbered `id`. One that no list places is looked for in
    /// the files not read yet.
    pub fn get(&self, id: u64) -> Option<Object> {
        if let Some(object) = self.known(id) {
            return Some(object);
        }
        if let Some(file) = self.places.get(&id) {
            self.load(file);
        }
        loop {
            if let Some(object) = self.known(id) {
                return Some(object);
            }
            let file = self.lock().waiting.first().cloned()?;
            self.load(&file);
        }
    }

    /// Like [`Objects::get`], for an object of one of these types.
    pub fn of(&self, id: Option<u64>, kinds: &[u32]) -> Option<Object> {
        self.get(id?).filter(|object| kinds.contains(&object.kind))
    }

    /// The name in the package of the data numbered `id`.
    pub fn data_name(&self, id: u64) -> Option<String> {
        let name = self.data.get(&id)?;
        let path = format!("Data/{name}");
        if self.package.has(&path) {
            return Some(path);
        }
        // Some versions put the number before the end of the name.
        let mark = format!("-{id}.");
        self.package
            .names()
            .find(|entry| entry.starts_with("Data/") && entry.contains(&mark))
            .map(str::to_owned)
    }
}
