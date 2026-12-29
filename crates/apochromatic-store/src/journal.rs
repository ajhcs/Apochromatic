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
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_TEMPORARY, FILE_BASIC_INFO,
    FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    FileBasicInfo, FileDispositionInfo, SetFileInformationByHandle,
};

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
/// The complete note defaults to keeping a stranded edit separately. Only
/// this exact tail allows a restart to finish a pending save. Shortening
/// it, even by a single byte, leaves a valid note and revokes that right.
const PENDING: &str = "\n# finish-on-restart=1";
/// Put this first so even a short but parseable initial write cannot
/// claim an unrelated file. Only an empty, tagged stub could be ours.
const PREPARING: &str = "# claimed=0\n";
/// The exclusive create lost a race. None of the sibling names is ours.
const UNOWNED: &str = "\n# finish-on-restart=x";

#[derive(Serialize, Deserialize)]
struct Note {
    format: u32,
    probe: String,
    path: String,
    process: u32,
    numbers: [u32; 4],
    known: Contents,
    ours: Contents,
    /// Older notes had no tail and only set this after a refusal.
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
    pub names: Names,
    /// Offset of the final byte of PENDING, outside the record itself.
    marker: u64,
}

impl Entry {
    /// On disk once this returns.
    pub fn new(path: &Path, mut names: Names, known: Version, ours: Version) -> io::Result<Self> {
        #[cfg(test)]
        if let Some(first) = tests::FIRST.take() {
            names = first;
        }
        // A previous save may still need these names. Ignore no type of
        // obstruction, including dangling links, or error inspecting them.
        for _ in 0..100 {
            if unused(&names)? {
                return Self::record(path, &names, known, ours);
            }
            names = Names::beside(path);
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    fn record(path: &Path, names: &Names, known: Version, ours: Version) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        let note = Note {
            format: FORMAT,
            probe: probe(),
            path: path.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_owned(),
            process: names.process,
            numbers: names.numbers,
            known: Contents::of(known),
            ours: Contents::of(ours),
            refused: true,
        };
        let mut text = String::from(PREPARING);
        text.push_str(&toml::to_string(&note).map_err(io::Error::other)?);
        text.push_str(PENDING);
        if text.len() as u64 > LONGEST || !recoverable(&path) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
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
            marker: text.len() as u64 - 1,
        };
        if let Err(error) = entry.write(&text) {
            entry.remove();
            return Err(error);
        }
        Ok(entry)
    }

    fn write(&self, text: &str) -> io::Result<()> {
        #[cfg(test)]
        tests::inject(tests::Fault::Write)?;
        (&self.file).write_all(text.as_bytes())?;
        #[cfg(test)]
        tests::inject(tests::Fault::Sync)?;
        self.file.sync_all()
    }

    fn mark(&self, byte: u8) -> io::Result<()> {
        let mut file = &self.file;
        file.seek(io::SeekFrom::Start(self.marker))?;
        file.write_all(&[byte])
    }

    pub fn create_stage(&self) -> io::Result<File> {
        File::options()
            .write(true)
            .create_new(true)
            .share_mode(FILE_SHARE_READ)
            .attributes(FILE_ATTRIBUTE_TEMPORARY)
            .open(&self.names.new)
    }

    fn claim(&self) -> io::Result<()> {
        let mut file = &self.file;
        file.seek(io::SeekFrom::Start((PREPARING.len() - 2) as u64))?;
        #[cfg(test)]
        tests::inject(tests::Fault::Claim)?;
        file.write_all(b"1")?;
        #[cfg(test)]
        tests::inject(tests::Fault::SyncClaim)?;
        file.sync_all()
    }

    /// Activate only after exclusive creation and before the first byte.
    /// Clear the temporary attribute before writing or promoting the file.
    #[allow(unsafe_code)]
    pub fn activate(&self, file: &File) -> io::Result<()> {
        self.claim().map_err(|error| {
            io::Error::other(format!("could not activate the recovery note: {error}"))
        })?;
        let attrs = file.metadata()?.file_attributes();
        if attrs & FILE_ATTRIBUTE_TEMPORARY == 0 {
            return Ok(());
        }
        let remaining = attrs & !FILE_ATTRIBUTE_TEMPORARY;
        let basic = FILE_BASIC_INFO {
            FileAttributes: if remaining == 0 {
                FILE_ATTRIBUTE_NORMAL
            } else {
                remaining
            },
            ..Default::default()
        };
        // SAFETY: the file remains open and basic matches FileBasicInfo.
        let done = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw const basic).cast(),
                std::mem::size_of_val(&basic) as u32,
            )
        };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// No file was created. Even if removing the note is delayed, a
    /// restart must leave any file that took the name entirely alone.
    pub fn abandon(self) {
        let _ = self.mark(b'x').and_then(|()| self.file.sync_all());
        self.remove();
    }

    /// Never rewrite or remove the record. Neither way of revoking a
    /// pending save needs another byte of space in the recovery folder.
    fn refuse(&self, at: &mut dyn FnMut(Step)) -> io::Result<()> {
        let shorten = || {
            #[cfg(test)]
            tests::inject(tests::Fault::Shorten)?;
            self.file.set_len(self.marker)
        };
        if shorten().is_err() {
            self.mark(b'0')?;
        }
        at(Step::Moved);
        let sync = || {
            #[cfg(test)]
            tests::inject(tests::Fault::SyncRefusal)?;
            self.file.sync_all()
        };
        sync().or_else(|_| self.file.sync_all())?;
        at(Step::Moved);
        Ok(())
    }

    /// After the exchange. If that had to leave a file under a name nobody
    /// would look for, the note stays for the next [`recover`].
    pub fn finish(
        self,
        refused: bool,
        tidy: impl FnOnce(),
        at: &mut dyn FnMut(Step),
    ) -> io::Result<()> {
        let recorded = if refused && !tidied(&self.names) {
            self.refuse(at)
        } else {
            Ok(())
        };
        tidy();
        at(Step::Moved);
        if tidied(&self.names) {
            self.remove();
            return Ok(());
        }
        recorded.map_err(|error| {
            io::Error::other(format!(
                "could not record the interruption. Restarting may still finish this save: {error}"
            ))
        })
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

/// An inaccessible file may still be in use. Keep its note for another try.
fn tidied(names: &Names) -> bool {
    unused(names).unwrap_or(false)
}

fn unused(names: &Names) -> io::Result<bool> {
    for file in [&names.new, &names.old, &names.out, &names.older] {
        match fs::symlink_metadata(file) {
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(true)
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
        let abandoned = text.ends_with(UNOWNED);
        if abandoned || text.starts_with(PREPARING) {
            if !abandoned && tidy_stub(&save.names.new).is_err() {
                continue;
            }
            drop(file);
            remove(&place);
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

/// Never follow a link or delete by name after checking a different file.
/// Deny writers and renames while inspecting the same handle we remove.
#[allow(unsafe_code)]
fn tidy_stub(path: &Path) -> io::Result<()> {
    let stub = |meta: &fs::Metadata| {
        meta.is_file() && meta.len() == 0 && meta.file_attributes() & FILE_ATTRIBUTE_TEMPORARY != 0
    };
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(meta) if !stub(&meta) => return Ok(()),
        Ok(_) => {}
    }
    let file = File::options()
        .read(true)
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if !stub(&file.metadata()?) {
        return Ok(());
    }
    let dispose = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: file stays open and dispose matches FileDispositionInfo.
    let done = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const dispose).cast(),
            std::mem::size_of_val(&dispose) as u32,
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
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

fn recoverable(path: &Path) -> bool {
    path.is_absolute()
        && path.file_name().is_some()
        && path.components().all(|part| match part {
            Component::Prefix(prefix) => !matches!(prefix.kind(), Prefix::DeviceNS(_)),
            Component::RootDir => true,
            Component::Normal(name) => !name.to_string_lossy().contains([':', '/', '\0']),
            Component::CurDir | Component::ParentDir => false,
        })
}

impl Save {
    fn of(text: &str) -> Option<Self> {
        let note: Note = toml::from_str(text).ok()?;
        let path = PathBuf::from(&note.path);
        if !recoverable(&path) {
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
            refused: text.starts_with(PREPARING) || (note.refused && !text.ends_with(PENDING)),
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
                let incomplete =
                    file == &names.new && what == What::Other && self.versions.is_some();
                if incomplete || self.refused && (file == &names.new || what == What::Ours) {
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
        if !tidied(names) {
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
