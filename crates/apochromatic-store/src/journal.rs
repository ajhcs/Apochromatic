//! Notes each save over a file on Windows, from before the new contents are
//! written until they are in place. For a moment nothing has the file's name
//! then. If the app or the computer stops meanwhile, the note says which files
//! to put back, finish with or remove.
//!
//! The app that saves holds its note open and shares it with nobody, so a
//! note that opens belongs to a save that ended early. A note names a file
//! and the numbers in the names beside it, never other names, so whatever it
//! says, nothing but such files can be moved or removed.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::atomic::{Step, checksum, parent, patiently, temp_number};
use crate::private::check_folder;
use crate::swap::{Names, OTHER, Version, move_free, set_aside, swap, without_writers};

/// Under the app's data.
const FOLDER: &str = "saving";
/// Of how sums are made here. The library may change its part of that too,
/// which [`probe`] shows.
const FORMAT: u32 = 1;
/// For edits that were being saved when their file had become another.
const RECOVERED: &str = "recovered";
/// More than any path needs.
const LONGEST: u64 = 256 * 1024;

#[derive(Serialize, Deserialize)]
struct Note {
    format: u32,
    probe: String,
    path: String,
    process: u32,
    numbers: [u32; 4],
    known: Contents,
    ours: Contents,
    /// The app went on without this save, but could not remove its contents.
    #[serde(default)]
    refused: bool,
}

#[derive(Serialize, Deserialize)]
struct Contents {
    size: u64,
    /// TOML has no numbers this large.
    sum: String,
}

impl Contents {
    fn of(version: Version) -> Self {
        Self {
            size: version.size,
            sum: format!("{:016x}", version.sum),
        }
    }

    fn version(&self) -> Option<Version> {
        Some(Version {
            size: self.size,
            sum: u64::from_str_radix(&self.sum, 16).ok()?,
        })
    }
}

/// Tells whether sums in a note can be compared with ones made now.
fn probe() -> String {
    format!("{:016x}", checksum(b"The same contents have the same sum."))
}

#[cfg(test)]
fn folder() -> Option<PathBuf> {
    Some(tests::folder())
}

#[cfg(not(test))]
fn folder() -> Option<PathBuf> {
    crate::paths::data_dir().map(|data| data.join(FOLDER))
}

fn open(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    options.share_mode(0).open(path)
}

/// The note of an exchange under way.
pub(crate) struct Entry {
    file: File,
    path: PathBuf,
    names: Names,
    note: Note,
}

impl Entry {
    /// On disk once this returns.
    pub fn new(path: &Path, names: &Names, known: Version, ours: Version) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        let note = Note {
            format: FORMAT,
            probe: probe(),
            path: path.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_owned(),
            process: names.process,
            numbers: names.numbers,
            known: Contents::of(known),
            ours: Contents::of(ours),
            refused: false,
        };
        let folder = folder().ok_or(io::ErrorKind::NotFound)?;
        fs::create_dir_all(&folder)?;
        check_folder(&folder)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        // An earlier process may have had this number and left a note.
        let (file, path) = (0..100)
            .find_map(|_| {
                let name = format!("{}-{}.toml", names.process, temp_number());
                let path = folder.join(name);
                match open(&mut options, &path) {
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => None,
                    file => Some(file.map(|file| (file, path))),
                }
            })
            .ok_or(io::ErrorKind::AlreadyExists)??;
        let entry = Self {
            file,
            path,
            names: names.clone(),
            note,
        };
        if let Err(error) = entry.write() {
            entry.remove();
            return Err(error);
        }
        Ok(entry)
    }

    fn write(&self) -> io::Result<()> {
        let note = toml::to_string(&self.note).map_err(io::Error::other)?;
        let mut file = &self.file;
        file.set_len(0)?;
        file.rewind()?;
        file.write_all(note.as_bytes())?;
        file.sync_all()
    }

    /// After the exchange. If that had to leave a file under a name nobody
    /// would look for, the note stays for the next [`recover`].
    pub fn finish(mut self) {
        let Names {
            new,
            old,
            out,
            older,
            ..
        } = &self.names;
        // The edits may be saved otherwise by then, or given up.
        self.note.refused = is_file(new);
        if self.note.refused && self.write().is_err() {
            // Better a file left there than a save nobody wants any more.
            self.remove();
        } else if ![new, old, out, older].into_iter().any(|file| is_file(file)) {
            self.remove();
        }
    }

    fn remove(self) {
        drop(self.file);
        remove(&self.path);
    }
}

fn remove(note: &Path) {
    let _ = patiently(|| fs::remove_file(note));
}

/// A file itself, not a link to one.
fn is_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// What became of a save that had ended early.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recovered {
    /// The file has what was being saved.
    pub finished: bool,
    /// Versions that are not in place are here.
    pub aside: Vec<PathBuf>,
}

static RECOVERED_NOW: Mutex<Vec<(PathBuf, Recovered)>> = Mutex::new(Vec::new());

/// What [`recover`] did to `path` since this was last asked.
pub fn recovered(path: &Path) -> Option<Recovered> {
    let mut all = RECOVERED_NOW.lock().unwrap_or_else(|e| e.into_inner());
    let at = all.iter().position(|(done, _)| same(done, path))?;
    Some(all.remove(at).1)
}

fn same(a: &Path, b: &Path) -> bool {
    let name = |path: &Path| {
        let path = std::path::absolute(path).unwrap_or_default();
        path.to_string_lossy().to_lowercase()
    };
    name(a) == name(b)
}

/// Finishes or undoes saves that ended early: all, or those of one file that
/// is about to be opened. That waits a moment for a save under way. What
/// cannot be reached now stays for the next time.
pub fn recover(only: Option<&Path>) {
    if let Some(folder) = folder() {
        recover_in(&folder, only, &mut |_| {});
    }
}

fn recover_in(folder: &Path, only: Option<&Path>, at: &mut dyn FnMut(Step)) {
    if check_folder(folder).is_err() {
        return;
    }
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let place = entry.path();
        if !is_entry(&entry.file_name()) || !is_file(&place) {
            continue;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let file = if only.is_some() {
            patiently(|| open(&mut options, &place))
        } else {
            open(&mut options, &place)
        };
        let mut text = String::new();
        let Ok(file) = file else { continue };
        if (&file).take(LONGEST).read_to_string(&mut text).is_err() {
            continue;
        }
        let Some(save) = Save::of(&text) else {
            continue;
        };
        if only.is_some_and(|only| !same(only, &save.path)) {
            continue;
        }
        let mut done = Recovered::default();
        let ended = save.end(&mut done, at);
        if done != Recovered::default() {
            let mut all = RECOVERED_NOW.lock().unwrap_or_else(|e| e.into_inner());
            all.push((save.path, done));
        }
        if ended.is_ok() {
            drop(file);
            remove(&place);
        }
    }
}

fn is_entry(name: &std::ffi::OsStr) -> bool {
    let numbers = (name.to_str())
        .and_then(|name| name.strip_suffix(".toml"))
        .and_then(|name| name.split_once('-'));
    let is_number = |text: &str| text.parse::<u32>().is_ok_and(|n| n.to_string() == text);
    numbers.is_some_and(|(process, count)| is_number(process) && is_number(count))
}

/// What takes the name first if nothing has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum What {
    /// Of another program, or not known.
    Other,
    Ours,
    Known,
    /// New contents that are not whole, or of a refused save. They never take
    /// the name.
    Unfit,
}

/// A save that ended early.
struct Save {
    path: PathBuf,
    names: Names,
    /// Known and ours, if sums still mean the same.
    versions: Option<(Version, Version)>,
    refused: bool,
}

impl Save {
    fn of(text: &str) -> Option<Self> {
        let note: Note = toml::from_str(text).ok()?;
        let path = PathBuf::from(&note.path);
        let plain = path.components().all(|part| match part {
            Component::Prefix(prefix) => !matches!(prefix.kind(), Prefix::DeviceNS(_)),
            Component::RootDir => true,
            Component::Normal(name) => !name.to_string_lossy().contains([':', '/', '\0']),
            Component::CurDir | Component::ParentDir => false,
        });
        if !path.is_absolute() || !plain || path.file_name().is_none() {
            return None;
        }
        let mut versions = note.known.version().zip(note.ours.version());
        if note.format != FORMAT || note.probe != probe() {
            versions = None;
        }
        Some(Self {
            names: Names::of(&path, note.process, note.numbers),
            path,
            versions,
            refused: note.refused,
        })
    }

    /// Nothing if there is no such file. What is in links and folders does
    /// not matter.
    fn look(&self, file: &Path) -> io::Result<Option<What>> {
        match fs::symlink_metadata(file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
            Ok(metadata) if !metadata.is_file() => return Ok(Some(What::Other)),
            Ok(_) => {}
        }
        let Some((known, ours)) = self.versions else {
            return Ok(Some(What::Other));
        };
        let is = |version: Version| version.found_in(file).map(|found| found.is_some());
        Ok(Some(if is(ours)? {
            What::Ours
        } else if is(known)? {
            What::Known
        } else {
            What::Other
        }))
    }

    /// Fails if something could not be reached or is in use. Trying again
    /// goes on from there, as it does after a crash in here.
    fn end(&self, done: &mut Recovered, at: &mut dyn FnMut(Step)) -> io::Result<()> {
        let (path, names) = (&self.path, &self.names);
        // Nothing is missing just because its drive is.
        fs::read_dir(parent(path))?;
        let mut place = self.look(path)?;
        let mut left = Vec::new();
        // The latest version of others first.
        for file in [&names.out, &names.older, &names.old, &names.new] {
            if let Some(mut what) = self.look(file)?
                && is_file(file)
            {
                // Only the app writes under this name.
                let part = what == What::Other && self.versions.is_some();
                if file == &names.new && (part || self.refused) {
                    what = What::Unfit;
                }
                left.push((file, what));
            }
        }
        if place.is_none()
            && let Some(first) = (0..left.len()).min_by_key(|&index| left[index].1)
            && left[first].1 != What::Unfit
        {
            let (file, what) = left.remove(first);
            move_free(file, path)?;
            at(Step::Moved);
            place = Some(what);
            done.finished = self.is_ours(file, what);
        }
        let mut unsaved = None;
        for (file, what) in left {
            match (what, place, self.versions) {
                (What::Ours, Some(What::Known), _) if unsaved.is_none() => {
                    unsaved = Some(file);
                    continue;
                }
                (What::Known, _, Some((version, _)))
                | (What::Ours, Some(What::Ours), Some((_, version))) => {
                    version.remove_from(file)?;
                }
                (What::Unfit, _, Some((_, whole))) if fs::metadata(file)?.len() < whole.size => {
                    patiently(|| fs::remove_file(file))?;
                }
                _ => {
                    let ours = self.is_ours(file, what);
                    self.set_aside(file, if ours { RECOVERED } else { OTHER }, done)?;
                }
            }
            at(Step::Moved);
        }
        if let Some((new, (known, _))) = unsaved.zip(self.versions) {
            // Not `exchange`, which gives up the new contents if another
            // version comes in between. Nothing else has them here.
            let old = if *new == names.old {
                &names.out
            } else {
                &names.old
            };
            without_writers(path)?;
            swap(new, path, old, at)?;
            at(Step::Moved);
            done.finished = true;
            if !known.remove_from(old)? {
                self.set_aside(old, OTHER, done)?;
            }
            at(Step::Moved);
        }
        fs::read_dir(parent(path))?;
        let all = [&names.new, &names.old, &names.out, &names.older];
        if all.into_iter().any(|file| is_file(file)) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        Ok(())
    }

    /// If sums do not say so, the name does.
    fn is_ours(&self, file: &Path, what: What) -> bool {
        matches!(what, What::Ours | What::Unfit)
            || self.versions.is_none() && file == self.names.new
    }

    fn set_aside(&self, file: &Path, what: &str, done: &mut Recovered) -> io::Result<()> {
        let name = set_aside(file, &self.path, what);
        if name == file {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        done.aside.push(name);
        Ok(())
    }
}

#[cfg(test)]
#[path = "journal_test.rs"]
pub(crate) mod tests;
