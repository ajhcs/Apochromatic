//! A normal rename destroys whoever got there last. Exchange names instead
//! and check what was actually displaced. On drives without exchange, take
//! the PDF aside and install ours only if the name is still free. A private
//! record covers both operations, including a crash during rollback.

use std::ffi::{CString, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

use serde::{Deserialize, Serialize};

use super::{
    Changed, Original, Staged, Stamp, Step, parent, sum_of, sync_folder, temp_named, temp_number,
};
use crate::private::check_folder;

/// A completed save or files rescued after a process stopped.
#[derive(Debug, Default, Clone)]
pub struct Recovered {
    pub finished: bool,
    pub aside: Vec<PathBuf>,
}

static RECOVERED: Mutex<Vec<(PathBuf, Recovered)>> = Mutex::new(Vec::new());

/// Take the notice about this PDF, once.
pub fn recovered(path: &Path) -> Option<Recovered> {
    let path = absolute(path).ok()?;
    let mut all = RECOVERED.lock().unwrap_or_else(|e| e.into_inner());
    let i = all.iter().position(|(file, _)| *file == path)?;
    Some(all.remove(i).1)
}

fn absolute(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    Ok(fs::canonicalize(parent(path))?.join(name))
}

#[allow(unsafe_code)]
fn rename(from: &Path, to: &Path, flags: libc::c_uint) -> io::Result<()> {
    #[cfg(test)]
    if tests::NO_FLAGS.get() {
        return Err(io::Error::from_raw_os_error(libc::EINVAL));
    }
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both names are terminated and live through the call.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            flags,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn unsupported(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
    )
}

/// No check followed by a destructive rename, including during recovery.
fn move_free(from: &Path, to: &Path) -> io::Result<()> {
    match rename(from, to, libc::RENAME_NOREPLACE) {
        Err(error) if unsupported(&error) => {
            fs::hard_link(from, to)?;
            fs::remove_file(from)
        }
        result => result,
    }
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn open(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

/// Rename updates ctime, so the saved stamp alone cannot identify the
/// displaced version. The file is read in blocks, never loaded into RAM.
#[derive(Copy, Clone, Serialize, Deserialize)]
struct Version {
    size: u64,
    sum: [u8; 8],
}

impl Version {
    fn new(size: u64, sum: u64) -> Self {
        Self {
            size,
            sum: sum.to_le_bytes(),
        }
    }

    fn known(original: &mut Original) -> io::Result<Self> {
        let size = original.stamp.as_ref().ok_or(io::ErrorKind::NotFound)?.size;
        if let Some(reading) = original.reading.take() {
            original.sum = reading.join().ok();
        }
        let sum = match original.sum {
            Some(sum) => sum,
            None => {
                // First edit of a lazy document. Its open descriptor still
                // refers to the original, even if the name was replaced.
                let file = original.file.as_mut().ok_or(io::ErrorKind::NotFound)?;
                file.rewind()?;
                sum_of(file)?
            }
        };
        Ok(Self::new(size, sum))
    }

    fn matches(self, path: &Path) -> io::Result<bool> {
        Ok(verified(path, self.size, u64::from_le_bytes(self.sum))?.is_some())
    }
}

/// Opening a file on mergerfs can refresh a cached link count. Compare the
/// open file before and after reading and check that its name still agrees.
pub(super) fn verified(path: &Path, size: u64, sum: u64) -> io::Result<Option<Stamp>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Ok(None);
    }
    for _ in 0..2 {
        let mut file = open(path)?;
        let stamp = Stamp::new(&file.metadata()?);
        if !stamp.regular || stamp.size != size || sum_of(&mut file)? != sum {
            return Ok(None);
        }
        let after = Stamp::new(&file.metadata()?);
        let named = Stamp::new(&fs::symlink_metadata(path)?);
        if after == stamp && named == stamp {
            return Ok(Some(stamp));
        }
    }
    Ok(None)
}

/// The journal can name only the document and the private transaction
/// folder. Keep the native path bytes, including names outside UTF-8.
#[derive(Serialize, Deserialize)]
struct Save {
    path: Vec<u8>,
    process: u32,
    number: u32,
    folder: Identity,
    token: [u8; 16],
    known: Version,
    ours: Version,
}

type Identity = [[u8; 8]; 2];

fn identity(metadata: &fs::Metadata) -> Identity {
    [metadata.dev().to_le_bytes(), metadata.ino().to_le_bytes()]
}

struct Files {
    path: PathBuf,
    writing: PathBuf,
    new: PathBuf,
    folder: PathBuf,
    old: PathBuf,
    out: PathBuf,
}

impl Files {
    fn new(path: PathBuf, process: u32, number: u32) -> Self {
        let folder = temp_named(&path, process, number);
        let writing = folder.join("writing");
        let new = folder.join("new");
        let old = folder.join("old");
        let out = folder.join("out");
        Self {
            path,
            writing,
            new,
            folder,
            old,
            out,
        }
    }
}

impl Save {
    fn marker(&self, f: &Files) -> PathBuf {
        f.folder
            .join(format!("{:032x}.id", u128::from_le_bytes(self.token)))
    }

    fn name(&self) -> String {
        format!("{}-{}.toml", self.process, self.number)
    }

    /// Return a fully synchronized record. The exclusive lock lets a
    /// different window skip a save that is still under way.
    fn record(&self) -> io::Result<(PathBuf, File)> {
        let dir = directory().ok_or(io::ErrorKind::NotFound)?;
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&dir)?;
        check_folder(&dir)?;
        let path = dir.join(self.name());
        let file = OpenOptions::new()
            .write(true)
            .mode(0o600)
            .create_new(true)
            .open(&path)?;
        let write = || -> io::Result<()> {
            file.try_lock()?;
            (&file).write_all(toml::to_string(self).map_err(io::Error::other)?.as_bytes())?;
            file.sync_all()?;
            sync_folder(&dir)
        };
        if let Err(error) = write() {
            let _ = fs::remove_file(&path);
            return Err(error);
        }
        Ok((path, file))
    }
}

/// A path may already refer to the file in question after an interruption
/// between a successful link and removal of the source name.
fn linked(a: &Path, b: &Path) -> bool {
    let id = |p: &Path| fs::symlink_metadata(p).map(|m| (m.dev(), m.ino()));
    matches!((id(a), id(b)), (Ok(a), Ok(b)) if a == b)
}

impl Save {
    /// Roll back a conflict or finish recovering a stopped process. Each
    /// subsequent call can pick up at whichever name is still present.
    fn restore(
        &self,
        f: &Files,
        recovering: bool,
        done: &mut Recovered,
        at: &mut dyn FnMut(Step),
    ) -> io::Result<()> {
        let target = &f.path;
        f.check(self)?;
        if exists(&f.writing)? {
            // Only the initial write can have this name. Never discard a
            // displaced version on the grounds that it was a short write.
            let metadata = fs::symlink_metadata(&f.writing)?;
            if !metadata.is_file() || metadata.nlink() != 1 {
                return Err(io::ErrorKind::InvalidData.into());
            }
            // A newer build may compute different checksums. Only a short
            // write is known to be incomplete. Never install this file.
            if metadata.len() >= self.ours.size {
                done.aside.push(f.aside(&f.writing, "recovered")?);
            } else {
                fs::remove_file(&f.writing)?;
            }
            at(Step::Moved);
        }
        let displaced = if exists(&f.old)? { &f.old } else { &f.new };
        // Only take back our own write. If a third writer gets here even
        // later, the move preserves that file too, under 'out'.
        if exists(displaced)?
            && !self.known.matches(displaced)?
            && !self.ours.matches(displaced)?
            && !exists(&f.out)?
            && exists(target)?
            && self.ours.matches(target)?
        {
            at(Step::PuttingBack);
            match f.take(self, &f.out) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                result => result?,
            }
            at(Step::Moved);
        }
        // Newest outside version first. A writer arriving after the move
        // always keeps the name. Its predecessors get distinct visible names.
        for file in [&f.out, &f.old, &f.new] {
            if !exists(file)? {
                continue;
            }
            let ours = self.ours.matches(file)?;
            if (!ours || (file == &f.old && self.known.matches(file)?)) && !exists(target)? {
                match move_free(file, target) {
                    Ok(()) => {
                        at(Step::Moved);
                        continue;
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(error),
                }
            }
            if linked(file, target)
                || (file != &f.new && linked(file, &f.new))
                || self.known.matches(file)?
                || (ours && (!recovering || exists(target)? && self.ours.matches(target)?))
            {
                fs::remove_file(file)?;
            } else {
                let label = if ours { "recovered" } else { "other version" };
                done.aside.push(f.aside(file, label)?);
            }
            at(Step::Moved);
        }
        done.finished = exists(target)? && self.ours.matches(target)?;
        Ok(())
    }
}

/// Replace a PDF if the file actually displaced is the one we checked.
pub(super) fn replace(
    original: &mut Original,
    path: &Path,
    contents: &[u8],
    sum: u64,
    at: &mut dyn FnMut(Step),
) -> io::Result<()> {
    let known = Version::known(original)?;
    let process = std::process::id();
    let number = temp_number();
    let f = Files::new(absolute(path)?, process, number);
    let mut token = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut token)?;
    fs::DirBuilder::new().mode(0o700).create(&f.folder)?;
    let save = Save {
        path: f.path.as_os_str().as_bytes().to_vec(),
        process,
        number,
        folder: identity(&fs::symlink_metadata(&f.folder)?),
        token,
        known,
        ours: Version::new(contents.len() as u64, sum),
    };
    let marker = save.marker(&f);
    let (note, _lock) = File::create_new(&marker)
        .and_then(|_| save.record())
        .inspect_err(|_| {
            let _ = fs::remove_file(&marker);
            let _ = fs::remove_dir(&f.folder);
        })
        .map_err(|error| {
            io::Error::other(format!("could not create the recovery note: {error}"))
        })?;
    let mut moved = false;
    let mut result = (|| {
        let mut new = Staged::new(&f.path, f.writing.clone(), contents, false)?;
        fs::rename(&f.writing, &f.new)?;
        new.temp.clone_from(&f.new);
        at(Step::Staged);
        original.check(&f.path)?;
        at(Step::Checked);
        f.check(&save)?;
        let displaced = match rename(&f.new, &f.path, libc::RENAME_EXCHANGE) {
            Ok(()) => &f.new,
            Err(error) if unsupported(&error) => {
                // mergerfs, for example. Verify that we can install with
                // NOREPLACE or a link before moving the PDF out of place.
                move_free(&f.new, &f.old)?;
                fs::rename(&f.old, &f.new)?;
                f.take(&save, &f.old)?;
                moved = true;
                at(Step::Moved);
                move_free(&f.new, &f.path)?;
                &f.old
            }
            Err(error) => return Err(error),
        };
        // The temporary name may now belong to another writer. No generic
        // temp-file cleanup may run from this point on.
        new.temp.clear();
        moved = true;
        at(Step::Swapped);
        if !save.known.matches(displaced)? {
            original.changed = Some(Changed::Modified);
            return Err(io::Error::other("another program changed the file"));
        }
        let stamp = Stamp::new(&new.file.as_ref().expect("staged file").metadata()?);
        original.installed(stamp, sum);
        fs::remove_file(displaced)
    })();
    if let Err(error) = &result {
        if !moved && error.kind() == io::ErrorKind::NotFound && !exists(&f.path)? {
            original.changed = Some(Changed::Missing);
        } else if moved {
            if error.kind() == io::ErrorKind::AlreadyExists {
                original.changed = Some(Changed::Modified);
            }
            let mut restored = Recovered::default();
            save.restore(&f, false, &mut restored, at)?;
            if !restored.aside.is_empty() {
                original.changed = Some(Changed::Modified);
                original.aside = true;
                let names = restored
                    .aside
                    .iter()
                    .map(|file| file.to_string_lossy())
                    .collect::<Vec<_>>();
                result = Err(io::Error::other(format!(
                    "another program changed the file. Its version is in {}",
                    names.join(", ")
                )));
            }
        }
    }
    result.and(f.finish(&save, &note))
}

#[cfg(not(test))]
fn directory() -> Option<PathBuf> {
    crate::paths::data_dir().map(|dir| dir.join("saving-linux"))
}

#[cfg(test)]
fn directory() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(tests::JOURNAL) {
        return Some(PathBuf::from(dir));
    }
    thread_local! {
        static DATA: tempfile::TempDir = tempfile::tempdir().unwrap();
    }
    Some(DATA.with(|d| d.path().join("saving-linux")))
}

// The startup scan and a window opening this PDF can run concurrently.
// Wait for that scan to put the name back and publish its notice. Holding
// the journal file lock alone would make the opener skip the busy record.
// No filesystem I/O runs under the shared mutex.
static BUSY: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static READY: Condvar = Condvar::new();

struct Recovering<'a>(&'a Path);

impl<'a> Recovering<'a> {
    fn begin(path: &'a Path) -> Self {
        let busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        let mut busy = READY
            .wait_while(busy, |paths| paths.iter().any(|p| p == path))
            .unwrap_or_else(|e| e.into_inner());
        busy.push(path.to_owned());
        Self(path)
    }
}

impl Drop for Recovering<'_> {
    fn drop(&mut self) {
        let mut busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        busy.retain(|p| p != self.0);
        READY.notify_all();
    }
}

/// Look at private records only. A disconnected drive or a live writer
/// can be retried the next time the app or the document opens.
pub fn recover(only: Option<&Path>) {
    recover_with(only, &mut |_| {});
}

fn recover_with(only: Option<&Path>, at: &mut dyn FnMut(Step)) {
    let Some(dir) = directory() else { return };
    recover_in(&dir, only, at);
}

fn recover_in(dir: &Path, only: Option<&Path>, at: &mut dyn FnMut(Step)) {
    let Ok(only) = only.map(absolute).transpose() else {
        return;
    };
    if check_folder(dir).is_err() {
        return;
    }
    let _opening = only.as_deref().map(Recovering::begin);
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "toml")
            || !entry.file_type().is_ok_and(|t| t.is_file())
        {
            continue;
        }
        let Ok(file) = open(&path) else { continue };
        if !file.metadata().is_ok_and(|m| {
            m.is_file()
                && m.nlink() == 1
                && m.len() < 65536
                && entry
                    .metadata()
                    .is_ok_and(|here| identity(&m) == identity(&here))
        }) {
            continue;
        }
        let mut text = String::new();
        if (&file).take(65536).read_to_string(&mut text).is_err() {
            continue;
        }
        let Ok(mut save) = toml::from_str::<Save>(&text) else {
            continue;
        };
        if entry.file_name() != std::ffi::OsStr::new(&save.name()) {
            continue;
        }
        let target = PathBuf::from(OsString::from_vec(save.path.clone()));
        if !target.is_absolute()
            || target.file_name().is_none()
            || only.as_ref().is_some_and(|p| *p != target)
            || !absolute(&target).is_ok_and(|p| p == target)
        {
            continue;
        }
        let f = Files::new(target, save.process, save.number);
        let _scanning = only.is_none().then(|| Recovering::begin(&f.path));
        // Notes are immutable once the writer gives up its lock. Recheck
        // the name in case another opener removed the note while we waited.
        if file.try_lock().is_err()
            || !file.metadata().is_ok_and(|m| {
                m.nlink() == 1
                    && entry
                        .metadata()
                        .is_ok_and(|here| identity(&m) == identity(&here))
            })
        {
            continue;
        }
        // A removable drive can return with different device or inode
        // numbers. Its private marker must still match this record.
        let Ok(metadata) = fs::symlink_metadata(&f.folder) else {
            continue;
        };
        save.folder = identity(&metadata);
        let mut done = Recovered::default();
        if save.restore(&f, true, &mut done, at).is_ok()
            && f.finish(&save, &path).is_ok()
            && (done.finished || !done.aside.is_empty())
        {
            let mut all = RECOVERED.lock().unwrap_or_else(|e| e.into_inner());
            all.push((f.path.clone(), done));
        }
    }
}

impl Files {
    fn check(&self, save: &Save) -> io::Result<()> {
        let metadata = fs::symlink_metadata(&self.folder)?;
        if metadata.is_dir()
            && identity(&metadata) == save.folder
            && fs::symlink_metadata(save.marker(self))?.is_file()
        {
            Ok(())
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }

    /// Only a private directory created for this exchange can receive
    /// the PDF. Never rename onto a pre-existing sibling.
    fn take(&self, save: &Save, to: &Path) -> io::Result<()> {
        self.check(save)?;
        if exists(to)? {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(&self.path, to)
    }

    fn finish(&self, save: &Save, note: &Path) -> io::Result<()> {
        self.check(save)?;
        if fs::read_dir(&self.folder)?.count() != 1 {
            return Err(io::Error::other("a displaced file still needs recovery"));
        }
        fs::remove_file(save.marker(self))?;
        // Succeeds only if all displaced versions have been dealt with.
        fs::remove_dir(&self.folder)?;
        // No files remain in the transaction directory. Report a failed
        // sync, but don't leave a note pointing to a missing directory.
        let synced = sync_folder(parent(&self.path));
        #[cfg(test)]
        let synced = if tests::FAIL_PARENT_SYNC.replace(false) {
            Err(io::Error::other("simulated folder sync error"))
        } else {
            synced
        };
        synced.and(fs::remove_file(note))
    }

    fn aside(&self, file: &Path, label: &str) -> io::Result<PathBuf> {
        let stem = self.path.file_stem().unwrap_or_default();
        for n in 1..100 {
            let mut name = stem.to_owned();
            name.push(format!(" ({label})"));
            if n > 1 {
                name.push(format!(" {n}"));
            }
            if let Some(extension) = self.path.extension() {
                name.push(".");
                name.push(extension);
            }
            let target = self.path.with_file_name(name);
            match move_free(file, &target) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
                Ok(()) => return Ok(target),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

#[cfg(test)]
#[path = "linux_save_test.rs"]
mod tests;
