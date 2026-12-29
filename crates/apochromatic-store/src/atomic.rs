//! Crash-safe file replacement: write a sibling temp file, fsync, rename.

use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use crate::private::PrivateFile;

#[cfg(target_os = "linux")]
#[path = "linux_save.rs"]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{Recovered, recover, recovered};

static TEMP_COUNTER: AtomicU32 = AtomicU32::new(0);

/// Replaces `path` with `contents` so readers see either the old or the new
/// file, never a partial one. An existing file keeps its permissions.
pub fn write(path: &Path, contents: &[u8]) -> io::Result<()> {
    replace_contents(path, contents, false)
}

/// For private app data. On Unix restrict access from the moment the
/// temporary file is created, including when replacing an older review.
pub(crate) fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    replace_contents(path, contents, true)
}

fn replace_contents(path: &Path, contents: &[u8], private: bool) -> io::Result<()> {
    Staged::new(path, temp_sibling(path), contents, private)?.place(path)?;
    sync_folder(parent(path))
}

/// Copies `from` to `path` without holding it in memory. The copy only
/// appears if `verify` agrees once it is made.
pub(crate) fn copy(
    from: &Path,
    path: &Path,
    verify: impl FnOnce() -> io::Result<()>,
) -> io::Result<u64> {
    let mut size = 0;
    let staged = Staged::filled(path, temp_sibling(path), false, |file| {
        size = io::copy(&mut File::open(from)?, file)?;
        Ok(())
    })?;
    verify()?;
    staged.place(path)?;
    sync_folder(parent(path))?;
    Ok(size)
}

pub(crate) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// New contents on disk beside the file they are to replace. Removed again
/// unless they take its place.
struct Staged {
    temp: PathBuf,
    file: Option<File>,
}

impl Staged {
    fn new(path: &Path, temp: PathBuf, contents: &[u8], private: bool) -> io::Result<Self> {
        Self::filled(path, temp, private, |file| file.write_all(contents))
    }

    fn filled(
        path: &Path,
        temp: PathBuf,
        private: bool,
        fill: impl FnOnce(&mut File) -> io::Result<()>,
    ) -> io::Result<Self> {
        let existing_mode = if private && cfg!(unix) {
            None
        } else {
            fs::metadata(path)
                .ok()
                .map(|metadata| metadata.permissions())
        };
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, if private { 0o600 } else { 0o644 });
        // Only remove a temporary file if we created it.
        let mut file = options.open(&temp)?;
        let written = (|| {
            fill(&mut file)?;
            if let Some(permissions) = existing_mode {
                file.set_permissions(permissions)?;
            }
            file.sync_all()
        })();
        let staged = Self {
            temp,
            file: Some(file),
        };
        written.map(|()| staged)
    }

    /// Windows does not rename an open file.
    #[cfg(windows)]
    fn close(&mut self) -> io::Result<fs::Metadata> {
        self.file.take().expect("open until placed").metadata()
    }

    /// Renames the contents to `path` and says how they look there.
    fn place(mut self, path: &Path) -> io::Result<Stamp> {
        #[cfg(windows)]
        let stamp = Stamp::new(&self.close()?);
        replace(&self.temp, path)?;
        self.temp.clear();
        // Elsewhere the rename itself changes the stamp, and the open file
        // is ours even if another program replaces `path` straight
        // afterwards.
        #[cfg(not(windows))]
        let stamp = Stamp::new(&self.file.take().expect("open until placed").metadata()?);
        Ok(stamp)
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        self.file = None;
        if !self.temp.as_os_str().is_empty() {
            #[cfg(windows)]
            let _ = patiently(|| fs::remove_file(&self.temp));
            #[cfg(not(windows))]
            let _ = fs::remove_file(&self.temp);
        }
    }
}

/// What tells one version of a file from another without reading it. The
/// time of the last status change, which programs cannot set back, gives
/// away an edit that kept the size and restored the time. Windows has no
/// such time in reach.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    regular: bool,
    size: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    status: (u64, u64, i64, i64),
    /// Links, mode and owner. A change of these changes the status time too.
    #[cfg(unix)]
    about: (u64, u32, u32, u32),
}

impl Stamp {
    fn new(metadata: &fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            regular: metadata.is_file(),
            size: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            status: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
            #[cfg(unix)]
            about: (
                metadata.nlink(),
                metadata.mode(),
                metadata.uid(),
                metadata.gid(),
            ),
        }
    }

    fn of(path: &Path) -> io::Result<Self> {
        fs::metadata(path).map(|metadata| Self::new(&metadata))
    }

    /// How long until any further change gets a later time than this one.
    fn unsettled(&self) -> Option<Duration> {
        #[cfg(unix)]
        let changed = u64::try_from(self.status.2)
            .ok()
            .zip(u32::try_from(self.status.3).ok())
            .map(|(seconds, nanos)| SystemTime::UNIX_EPOCH + Duration::new(seconds, nanos));
        #[cfg(not(unix))]
        let changed = self.modified;
        // A time ahead of the clock, as on a network drive, never settles.
        let age = SystemTime::now().duration_since(changed?).ok()?;
        TICK.checked_sub(age).filter(|left| !left.is_zero())
    }
}

/// File times move in steps of up to 10 ms, so two changes within one step
/// look the same. This leaves some room.
const TICK: Duration = Duration::from_millis(20);

/// Where tests let another program do something while a file is replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// The new contents are on disk.
    Staged,
    /// The file was looked at for the last time.
    Checked,
    /// The new contents took the place of another version.
    #[cfg(any(windows, target_os = "linux"))]
    Swapped,
    /// That version is about to be put back.
    #[cfg(any(windows, target_os = "linux"))]
    PuttingBack,
    /// The exchange is noted, or a file got or lost a name.
    #[cfg(any(windows, target_os = "linux"))]
    Moved,
}

/// How a file is no longer the one an [`Original`] knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    Modified,
    Missing,
}

/// The version of a file that edits are based on, so that they never
/// replace a version another program saved meanwhile.
#[derive(Debug, Default)]
pub struct Original {
    /// Open since before the document was read, so it is the same file even
    /// if another takes its name. Windows would not replace an open file.
    file: Option<File>,
    stamp: Option<Stamp>,
    /// The sum of what was read, once it is known.
    reading: Option<JoinHandle<u64>>,
    /// Of contents written here. Programs that only touch the metadata of
    /// what they synchronize do not count as a change then.
    sum: Option<u64>,
    /// Whether a later change is sure to show in the stamp.
    settled: bool,
    changed: Option<Changed>,
    /// The last try left another version under another name.
    aside: bool,
}

impl Original {
    /// Call before reading the file: what replaces it in between then
    /// counts as a change. Waits a moment if the file changed just now.
    pub fn of(path: &Path) -> Self {
        let file = if cfg!(windows) {
            None
        } else {
            File::open(path).ok()
        };
        let look = || match &file {
            Some(file) => file.metadata().map(|metadata| Stamp::new(&metadata)).ok(),
            None => Stamp::of(path).ok(),
        };
        let mut stamp = look();
        if let Some(left) = stamp.as_ref().and_then(Stamp::unsettled) {
            std::thread::sleep(left);
            stamp = look();
        }
        Self {
            file,
            stamp,
            settled: cfg!(unix),
            ..Self::default()
        }
    }

    /// Takes what was read from the file, where times cannot tell versions
    /// apart. Its sum is worked out aside.
    pub fn read(&mut self, contents: Vec<u8>) {
        self.reading = Some(std::thread::spawn(move || checksum(&contents)));
    }

    /// A copy nobody else can change, or nothing if the file no longer has
    /// this version. It may have lost its name since.
    pub fn private_copy(&mut self, path: &Path) -> io::Result<PrivateFile> {
        self.private_copy_after(path, || {})
    }

    fn private_copy_after(
        &mut self,
        path: &Path,
        copied: impl FnOnce(),
    ) -> io::Result<PrivateFile> {
        self.changed = None;
        self.holds(path)?;
        let file = self.file.as_ref();
        let copy = PrivateFile::new(path, |to| {
            let mut from = file.ok_or(io::ErrorKind::NotFound)?;
            io::Seek::rewind(&mut from)?;
            io::copy(&mut from, to).map(|_| ())
        });
        copied();
        // First, as a change may be why copying failed.
        self.holds(path)?;
        copy
    }

    /// Fails if the open file may have other contents by now. The time of
    /// the last status change alone does not say so, but without another
    /// reason for it somebody may have set the other times back.
    fn holds(&mut self, path: &Path) -> io::Result<()> {
        let same = (self.file.as_ref().zip(self.stamp.as_ref())).is_some_and(|(file, known)| {
            let Ok(now) = file.metadata().map(|metadata| Stamp::new(&metadata)) else {
                return false;
            };
            let contents = (now.regular, now.size, now.modified)
                == (known.regular, known.size, known.modified);
            #[cfg(not(unix))]
            let _ = path;
            #[cfg(unix)]
            let contents = contents && {
                let place = |stamp: &Stamp| (stamp.status.0, stamp.status.1);
                let named = Stamp::of(path).is_ok_and(|there| place(&there) == place(known));
                now.status == known.status || now.about != known.about || !named
            };
            contents
        });
        if same {
            return Ok(());
        }
        self.changed = Some(Changed::Modified);
        Err(io::Error::other("another program changed the file"))
    }

    /// Whether the last try to replace the file met another version it could
    /// not leave in place. The error says where that is.
    pub fn set_aside(&self) -> bool {
        self.aside
    }

    /// What the last check found.
    pub fn changed(&self) -> Option<Changed> {
        self.changed
    }

    /// Fails unless `path` still holds this version.
    pub fn check(&mut self, path: &Path) -> io::Result<()> {
        self.changed = None;
        let now = match Stamp::of(path) {
            Ok(now) => now,
            Err(error) => {
                if error.kind() == io::ErrorKind::NotFound {
                    self.changed = Some(Changed::Missing);
                }
                return Err(error);
            }
        };
        let known = self.stamp.as_ref();
        if self.settled && known == Some(&now) {
            return Ok(());
        }
        if let Some(reading) = self.reading.take() {
            self.sum = reading.join().ok();
        }
        #[cfg(target_os = "linux")]
        if let (Some(sum), Some(known)) = (self.sum, known)
            && let Some(verified) = linux::verified(path, known.size, sum)?
        {
            self.settled = verified.unsettled().is_none();
            self.stamp = Some(verified);
            return Ok(());
        }
        #[cfg(not(target_os = "linux"))]
        if self.sum.is_some()
            && now.regular
            && known.is_some_and(|known| known.size == now.size)
            && sum_of_file(path)? == self.sum
            && Stamp::of(path)? == now
        {
            self.settled = cfg!(unix) && now.unsettled().is_none();
            self.stamp = Some(now);
            return Ok(());
        }
        self.changed = Some(Changed::Modified);
        Err(io::Error::other("another program changed the file"))
    }

    /// Replaces `path` as [`write`] does, if it still holds this version
    /// once the new contents are on disk. They are then this version. A
    /// change between that last look and the rename right after it can still
    /// be missed on platforms other than Windows and Linux. On these two,
    /// what was displaced is checked and another version is put back.
    pub fn replace(&mut self, path: &Path, contents: &[u8]) -> io::Result<()> {
        self.replace_while(path, contents, &mut |_| {})
    }

    pub(crate) fn replace_while(
        &mut self,
        path: &Path,
        contents: &[u8],
        at: &mut dyn FnMut(Step),
    ) -> io::Result<()> {
        self.aside = false;
        self.check(path)?;
        let sum = checksum(contents);
        #[cfg(target_os = "linux")]
        {
            linux::replace(self, path, contents, sum, at)
        }
        #[cfg(not(target_os = "linux"))]
        {
            #[cfg(windows)]
            let stamp = self.exchange(path, contents, sum, at)?;
            #[cfg(not(windows))]
            let stamp = {
                let new = Staged::new(path, temp_sibling(path), contents, false)?;
                at(Step::Staged);
                self.check(path)?;
                at(Step::Checked);
                new.place(path)?
            };
            self.installed(stamp, sum);
            sync_folder(parent(path))
        }
    }

    /// Once our version is in place, a retry must compare against it even
    /// if syncing the directory or cleaning up fails afterwards.
    fn installed(&mut self, stamp: Stamp, sum: u64) {
        self.stamp = Some(stamp);
        self.sum = Some(sum);
        self.reading = None;
        self.settled = false;
        self.file = None;
    }

    /// Puts `contents` in place of the version last checked, with a note of
    /// that from before anything is written until all is done.
    #[cfg(windows)]
    fn exchange(
        &mut self,
        path: &Path,
        contents: &[u8],
        sum: u64,
        at: &mut dyn FnMut(Step),
    ) -> io::Result<Stamp> {
        use crate::journal::Entry;
        use crate::swap::{Names, Version};
        let known = self.stamp.as_ref().zip(self.sum);
        let known = known.map(|(stamp, sum)| Version {
            size: stamp.size,
            sum,
        });
        let known = known.ok_or_else(|| io::Error::other("the file was never read"))?;
        let ours = Version {
            size: contents.len() as u64,
            sum,
        };
        // The first move will leave the PDF without its name. Do not even
        // stage the edit until a restart can put everything back.
        let entry = Entry::new(path, Names::beside(path), known, ours).map_err(|error| {
            io::Error::other(format!("could not create the recovery note: {error}"))
        })?;
        at(Step::Moved);
        let names = &entry.names;
        let mode = fs::metadata(path).ok().map(|meta| meta.permissions());
        let mut staged = match entry.create_stage() {
            Ok(file) => Staged {
                temp: names.new.clone(),
                file: Some(file),
            },
            Err(error) => {
                entry.abandon();
                return Err(error);
            }
        };
        at(Step::Moved);
        let placed = (|| {
            let file = staged.file.as_mut().expect("just created");
            entry.activate(file)?;
            file.write_all(contents)?;
            if let Some(mode) = mode {
                file.set_permissions(mode)?;
            }
            file.sync_all()?;
            self.exchange_noted(path, &mut staged, names, (known, ours), at)
        })();
        // Record a refusal before even trying to remove a held file. The
        // attempt can take long enough for the app to be closed meanwhile.
        if let Err(error) = entry.finish(placed.is_err(), || drop(staged), at) {
            // Show the uncertain outcome even in a conflict dialog.
            self.aside = true;
            return Err(error);
        }
        placed
    }

    /// The caller keeps the staged file until the exchange is accounted for.
    #[cfg(windows)]
    fn exchange_noted(
        &mut self,
        path: &Path,
        new: &mut Staged,
        names: &crate::swap::Names,
        (known, ours): (crate::swap::Version, crate::swap::Version),
        at: &mut dyn FnMut(Step),
    ) -> io::Result<Stamp> {
        use crate::swap::{Refused, exchange};
        let changed = || io::Error::other("another program changed the file");
        at(Step::Staged);
        self.check(path)?;
        at(Step::Checked);
        let stamp = Stamp::new(&new.close()?);
        let refused = match exchange(names, path, known, ours, at) {
            Ok(()) => return Ok(stamp),
            Err(refused) => refused,
        };
        Err(match refused {
            Refused::Failed(error) => error,
            Refused::Missing => {
                self.changed = Some(Changed::Missing);
                io::ErrorKind::NotFound.into()
            }
            Refused::Modified => {
                self.changed = Some(Changed::Modified);
                changed()
            }
            Refused::Aside(files) => {
                self.changed = Some(Changed::Modified);
                self.aside = true;
                let files: Vec<_> = files.iter().map(|file| file.to_string_lossy()).collect();
                let files = files.join(", ");
                io::Error::other(format!(
                    "another program changed the file. Its version is in {files}"
                ))
            }
        })
    }
}

const BLOCK: usize = 64 * 1024;

pub(crate) fn checksum(contents: &[u8]) -> u64 {
    let mut sum = DefaultHasher::new();
    contents.chunks(BLOCK).for_each(|block| sum.write(block));
    sum.finish()
}

#[cfg(not(target_os = "linux"))]
fn sum_of_file(path: &Path) -> io::Result<Option<u64>> {
    #[cfg(windows)]
    let mut file = patiently(|| File::open(path))?;
    #[cfg(not(windows))]
    let mut file = File::open(path)?;
    sum_of(&mut file).map(Some)
}

pub(crate) fn sum_of(file: &mut impl Read) -> io::Result<u64> {
    let mut sum = DefaultHasher::new();
    let mut block = Vec::with_capacity(BLOCK);
    while Read::by_ref(file)
        .take(BLOCK as u64)
        .read_to_end(&mut block)?
        > 0
    {
        sum.write(&block);
        block.clear();
    }
    Ok(sum.finish())
}

/// Writes a new file at `path` and never over an existing one. It gets the
/// permissions of `like`, or is private when that is gone.
pub fn create(path: &Path, contents: &[u8], like: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    let written = (|| {
        file.write_all(contents)?;
        if let Ok(metadata) = fs::metadata(like) {
            file.set_permissions(metadata.permissions())?;
        }
        file.sync_all()
    })();
    drop(file);
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written.and_then(|()| sync_folder(parent(path)))
}

#[cfg(not(windows))]
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

#[cfg(windows)]
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    patiently(|| fs::rename(from, to)).map_err(|error| match error.kind() {
        io::ErrorKind::PermissionDenied => in_use(error, to),
        _ => error,
    })
}

/// Says so if that is what `error` means.
#[cfg(windows)]
pub(crate) fn in_use(error: io::Error, path: &Path) -> io::Error {
    if !held(&error) {
        return error;
    }
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!("{} is open in another program", path.display()),
    )
}

#[cfg(windows)]
fn held(error: &io::Error) -> bool {
    /// Of a file others may not open, or a new one that is being looked at.
    const ERROR_SHARING_VIOLATION: i32 = 32;
    error.kind() == io::ErrorKind::PermissionDenied
        || error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

/// Windows refuses to open or replace a file another program has open,
/// often only for a moment (a virus scanner, a thumbnailer), so try a few
/// times before saying so.
#[cfg(windows)]
pub(crate) fn patiently<T>(mut attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut tries = 0;
    loop {
        match attempt() {
            Err(error) if tries < 10 && held(&error) => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// Makes the rename itself durable. Windows cannot open a folder as a
/// file, and its renames are written through by NTFS.
#[cfg(unix)]
fn sync_folder(folder: &Path) -> io::Result<()> {
    match fs::File::open(folder) {
        Ok(folder) => folder.sync_all(),
        // macOS lets an app opened on a file in a protected folder, such
        // as Documents, replace the file but not open the folder. The
        // rename has happened by then, so the save stands.
        Err(error)
            if cfg!(target_os = "macos") && error.kind() == io::ErrorKind::PermissionDenied =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}

#[cfg(not(unix))]
fn sync_folder(_folder: &Path) -> io::Result<()> {
    Ok(())
}

pub(crate) fn temp_sibling(path: &Path) -> PathBuf {
    temp_named(path, std::process::id(), temp_number())
}

pub(crate) fn temp_number() -> u32 {
    TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn temp_named(path: &Path, process: u32, number: u32) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.apochromatic-{process}-{number}.tmp"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_replaces() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        write(&path, b"first").unwrap();
        write(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        let leftovers: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(leftovers.len(), 1, "no temp files left behind");
    }

    #[cfg(unix)]
    #[test]
    fn keeps_existing_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private.pdf");
        fs::write(&path, b"old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        write(&path, b"new").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn failure_leaves_original_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing-dir").join("doc.pdf");
        assert!(write(&path, b"data").is_err());
        let target = dir.path().join("target");
        fs::create_dir(&target).unwrap();
        assert!(
            write(&target, b"data").is_err(),
            "cannot replace a directory"
        );
        assert!(target.is_dir());
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            1,
            "temp file cleaned up"
        );
    }

    /// Saves as another program would, in a new file or in place.
    fn outside(path: &Path, contents: &[u8], in_place: bool) {
        if in_place {
            fs::write(path, contents).unwrap();
        } else {
            let other = path.with_extension("other");
            fs::write(&other, contents).unwrap();
            fs::rename(other, path).unwrap();
        }
    }

    impl Original {
        fn replace_after(
            &mut self,
            path: &Path,
            contents: &[u8],
            staged: impl FnOnce(),
        ) -> io::Result<()> {
            let mut staged = Some(staged);
            self.replace_while(path, contents, &mut |step| {
                if step == Step::Staged
                    && let Some(staged) = staged.take()
                {
                    staged();
                }
            })
        }
    }

    fn names(folder: &Path) -> usize {
        fs::read_dir(folder).unwrap().count()
    }

    /// As the document thread does. On Windows it has the contents too.
    fn opened(path: &Path) -> Original {
        let mut original = Original::of(path);
        if cfg!(windows) {
            original.read(fs::read(path).unwrap());
        }
        original
    }

    #[test]
    fn own_saves_follow_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let mut original = opened(&path);
        for contents in [b"first".as_slice(), b"other", b"longer than that"] {
            original.replace(&path, contents).unwrap();
            assert_eq!(original.changed(), None);
            assert_eq!(fs::read(&path).unwrap(), contents);
        }
        assert_eq!(names(dir.path()), 1);
    }

    #[test]
    fn outside_versions_stay_whenever_they_come() {
        for (in_place, early) in [(false, false), (false, true), (true, false), (true, true)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("doc.pdf");
            fs::write(&path, b"opened").unwrap();
            let mut original = opened(&path);
            for round in 0..2 {
                // The same length as what was there, in both rounds.
                let outside_now = || outside(&path, b"theirs", in_place);
                let saved = if early {
                    outside_now();
                    original.replace(&path, b"inside")
                } else {
                    original.replace_after(&path, b"inside", outside_now)
                };
                assert!(saved.is_err(), "{in_place} {early} {round}");
                assert_eq!(original.changed(), Some(Changed::Modified));
                // Asking again does not make it right.
                assert!(original.replace(&path, b"inside").is_err());
                assert_eq!(fs::read(&path).unwrap(), b"theirs");
                assert_eq!(names(dir.path()), 1, "no temp files left behind");
                original = opened(&path);
                original.replace(&path, b"inside").unwrap();
            }
        }
    }

    #[test]
    fn a_restored_time_does_not_hide_an_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        for (saves, late) in [(0, false), (0, true), (1, false), (2, false), (2, true)] {
            fs::write(&path, b"opened").unwrap();
            let mut original = opened(&path);
            for _ in 0..saves {
                original.replace(&path, b"inside").unwrap();
            }
            let edit = || {
                let time = fs::metadata(&path).unwrap().modified().unwrap();
                outside(&path, b"theirs", true);
                let file = File::options().write(true).open(&path).unwrap();
                file.set_modified(time).unwrap();
                assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), time);
            };
            let saved = if late {
                original.replace_after(&path, b"second", edit)
            } else {
                edit();
                original.replace(&path, b"second")
            };
            assert!(saved.is_err(), "{saves} {late}");
            assert_eq!(original.changed(), Some(Changed::Modified));
            assert_eq!(fs::read(&path).unwrap(), b"theirs");
            assert_eq!(names(dir.path()), 1);
        }
    }

    /// Times alone do not vouch for a file there.
    #[cfg(windows)]
    #[test]
    fn without_the_contents_read_nothing_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let mut original = Original::of(&path);
        assert!(original.replace(&path, b"inside").is_err());
        assert_eq!(original.changed(), Some(Changed::Modified));
        assert_eq!(fs::read(&path).unwrap(), b"opened");
    }

    #[test]
    fn an_edit_right_after_our_save_shows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let mut original = opened(&path);
        original.replace(&path, b"inside").unwrap();
        fs::write(&path, b"theirs").unwrap();
        // As if both came within one step of the file's clock.
        original.stamp = Some(Stamp::of(&path).unwrap());
        assert!(original.replace(&path, b"second").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
    }

    #[test]
    fn metadata_alone_is_no_change_to_what_was_written_here() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let mut original = opened(&path);
        original.replace(&path, b"inside").unwrap();
        outside(&path, b"inside", false);
        original.replace(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
    }

    #[cfg(unix)]
    #[test]
    fn a_private_copy_is_of_the_version_opened_or_not_made() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        let read = |mut copy: PrivateFile| copy.read().unwrap();
        // Replaced, moved or with other permissions, it is still there.
        for change in 0..4 {
            fs::write(&path, b"opened").unwrap();
            let mut original = Original::of(&path);
            match change {
                0 => {}
                1 => outside(&path, b"theirs", false),
                2 => fs::rename(&path, dir.path().join("moved.pdf")).unwrap(),
                _ => {
                    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o640);
                    fs::set_permissions(&path, mode).unwrap();
                }
            }
            assert_eq!(read(original.private_copy(&path).unwrap()), b"opened");
        }
        // Written into, before or while it is copied, it is not.
        for during in [false, true] {
            fs::write(&path, b"opened").unwrap();
            let time = fs::metadata(&path).unwrap().modified().unwrap();
            let mut original = Original::of(&path);
            let write = || {
                outside(&path, b"theirs", true);
                let file = File::options().write(true).open(&path).unwrap();
                file.set_modified(time).unwrap();
            };
            let copy = if during {
                original.private_copy_after(&path, write)
            } else {
                write();
                original.private_copy(&path)
            };
            assert!(copy.is_err());
            assert_eq!(original.changed(), Some(Changed::Modified));
            assert_eq!(fs::read(&path).unwrap(), b"theirs");
        }
        let _ = fs::remove_file(dir.path().join("moved.pdf"));
        assert_eq!(names(dir.path()), 1);
    }

    #[test]
    fn contents_read_on_opening_tell_versions_with_equal_times_apart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        for theirs in [false, true] {
            fs::write(&path, b"opened").unwrap();
            let mut original = Original::of(&path);
            original.read(b"opened".to_vec());
            if theirs {
                fs::write(&path, b"theirs").unwrap();
            }
            // As where the times say nothing.
            original.settled = false;
            original.stamp = Some(Stamp::of(&path).unwrap());
            assert_eq!(original.replace(&path, b"inside").is_err(), theirs);
        }
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
    }

    #[test]
    fn a_missing_file_is_not_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let mut original = opened(&path);
        let gone = || fs::remove_file(&path).unwrap();
        assert!(original.replace_after(&path, b"inside", gone).is_err());
        assert_eq!(original.changed(), Some(Changed::Missing));
        assert!(original.replace(&path, b"inside").is_err());
        assert_eq!(names(dir.path()), 0);
    }

    /// Opens a file as another program does that shares only so much of it.
    #[cfg(windows)]
    fn hold_open(path: &Path, share: u32) -> File {
        let mut options = OpenOptions::new();
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, share);
        options.read(true).write(share == 0).open(path).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_open_is_no_change_and_saves_once_let_go() {
        // Nothing shared, only reading, and all but replacing it.
        for (share, late) in [0, 1, 3]
            .map(|share| [(share, false), (share, true)])
            .concat()
        {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("doc.pdf");
            fs::write(&path, b"opened").unwrap();
            let mut original = opened(&path);
            let mut before = b"opened";
            for contents in [b"inside", b"second"] {
                let mut holder = None;
                let mut hold = || holder = Some(hold_open(&path, share));
                let saved = if late {
                    original.replace_after(&path, contents, hold)
                } else {
                    hold();
                    original.replace(&path, contents)
                };
                assert!(saved.is_err(), "{share} {late}");
                assert_eq!(original.changed(), None, "{share} {late}");
                assert_eq!(names(dir.path()), 1);
                drop(holder);
                assert_eq!(fs::read(&path).unwrap(), before);
                original.replace(&path, contents).unwrap();
                assert_eq!(fs::read(&path).unwrap(), contents);
                before = contents;
            }
        }
    }

    /// As virus scanners do, with the new file too.
    #[cfg(windows)]
    #[test]
    fn a_file_held_for_a_moment_is_waited_for() {
        for (share, ours, writes) in [
            (1, false, false),
            (0, false, false),
            (3, true, false),
            (0, false, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("doc.pdf");
            fs::write(&path, b"opened").unwrap();
            let mut original = opened(&path);
            let mut holder = None;
            let saved = original.replace_after(&path, b"inside", || {
                let mut files = fs::read_dir(dir.path()).unwrap().flatten();
                let new = files.find(|file| file.path() != path).unwrap().path();
                let mut file = hold_open(if ours { &new } else { &path }, share);
                holder = Some(std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(120));
                    if writes {
                        file.write_all(b"theirs").unwrap();
                    }
                }));
            });
            holder.unwrap().join().unwrap();
            assert_eq!(saved.is_err(), writes, "{share} {ours} {saved:?}");
            assert_eq!(original.changed(), writes.then_some(Changed::Modified));
            let expected = if writes { b"theirs" } else { b"inside" };
            assert_eq!(fs::read(&path).unwrap(), expected);
            assert_eq!(names(dir.path()), 1);
        }
    }

    #[test]
    fn a_copy_takes_no_name_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let (like, copy) = (dir.path().join("doc.pdf"), dir.path().join("copy.pdf"));
        fs::write(&like, b"opened").unwrap();
        #[cfg(unix)]
        fs::set_permissions(&like, std::os::unix::fs::PermissionsExt::from_mode(0o640)).unwrap();
        create(&copy, b"first", &like).unwrap();
        let again = create(&copy, b"second", &like).unwrap_err();
        assert_eq!(again.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&copy).unwrap(), b"first");
        assert_eq!(
            fs::metadata(&copy).unwrap().permissions(),
            fs::metadata(&like).unwrap().permissions()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::remove_file(&like).unwrap();
            let private = dir.path().join("private.pdf");
            create(&private, b"third", &like).unwrap();
            let mode = fs::metadata(&private).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    /// What another program does to the file.
    #[cfg(any(windows, target_os = "linux"))]
    fn meddle(path: &Path, how: usize, contents: &[u8]) {
        match how {
            0 => outside(path, contents, false),
            1 => {
                let time = fs::metadata(path).unwrap().modified().unwrap();
                outside(path, contents, true);
                let file = File::options().write(true).open(path).unwrap();
                file.set_modified(time).unwrap();
            }
            _ => fs::remove_file(path).unwrap(),
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_change_after_the_last_look_is_put_back() {
        for (saves, how) in [0, 1, 2]
            .map(|saves| [0, 1, 2].map(|how| (saves, how)))
            .concat()
        {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("doc.pdf");
            fs::write(&path, b"opened").unwrap();
            let mut original = opened(&path);
            for _ in 0..saves {
                original.replace(&path, b"before").unwrap();
                assert_eq!(names(dir.path()), 1);
            }
            let saved = original.replace_while(&path, b"inside", &mut |step| {
                if step == Step::Checked {
                    meddle(&path, how, b"theirs");
                }
            });
            assert!(saved.is_err(), "{saves} {how}");
            // Nor does the next try get past it.
            for _ in 0..2 {
                if how == 2 {
                    assert_eq!(original.changed(), Some(Changed::Missing));
                    assert_eq!(names(dir.path()), 0);
                } else {
                    assert_eq!(original.changed(), Some(Changed::Modified));
                    assert_eq!(fs::read(&path).unwrap(), b"theirs");
                    assert_eq!(names(dir.path()), 1);
                }
                assert!(!original.set_aside());
                assert!(original.replace(&path, b"second").is_err());
            }
        }
    }

    /// Both versions of others are somewhere, the later one in place.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_third_version_while_putting_back_is_kept_too() {
        for when in [Step::Swapped, Step::PuttingBack] {
            for how in 0..3 {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("doc.pdf");
                fs::write(&path, b"opened").unwrap();
                let mut original = opened(&path);
                let saved = original.replace_while(&path, b"inside", &mut |step| {
                    if step == Step::Checked {
                        meddle(&path, 0, b"theirs");
                    } else if step == when {
                        meddle(&path, how, b"third!");
                    }
                });
                let error = saved.unwrap_err().to_string();
                assert_eq!(original.changed(), Some(Changed::Modified));
                let other = dir.path().join("doc (other version).pdf");
                if how == 2 {
                    // Ours was removed, so theirs has the name again.
                    assert_eq!(fs::read(&path).unwrap(), b"theirs");
                    assert_eq!(names(dir.path()), 1);
                } else {
                    assert_eq!(fs::read(&path).unwrap(), b"third!", "{when:?} {how}");
                    assert_eq!(fs::read(&other).unwrap(), b"theirs");
                    assert_eq!(names(dir.path()), 2);
                    assert!(error.contains("doc (other version).pdf"), "{error}");
                }
                assert_eq!(original.set_aside(), how != 2);
                assert!(original.replace(&path, b"second").is_err());
                assert_eq!(original.changed(), Some(Changed::Modified));
            }
        }
    }

    /// It could write into the file after that lost its name.
    #[cfg(windows)]
    #[test]
    fn a_file_somebody_may_still_write_into_is_not_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let mut original = opened(&path);
        let mut writer = File::options().write(true).open(&path).unwrap();
        let saved = original.replace(&path, b"inside").unwrap_err();
        assert!(saved.to_string().contains("open in another program"));
        assert_eq!(original.changed(), None);
        assert_eq!(names(dir.path()), 1);
        writer.write_all(b"theirs").unwrap();
        drop(writer);
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        assert!(original.replace(&path, b"inside").is_err());
        assert_eq!(original.changed(), Some(Changed::Modified));
    }

    #[cfg(windows)]
    #[test]
    fn a_read_only_file_stays_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let writable = fs::metadata(&path).unwrap().permissions();
        let mut permissions = writable.clone();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        let mut original = opened(&path);
        let error = original.replace(&path, b"inside").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(original.changed(), None);
        assert_eq!(fs::read(&path).unwrap(), b"opened");
        assert_eq!(names(dir.path()), 1);
        fs::set_permissions(&path, writable).unwrap();
        original.replace(&path, b"inside").unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_save_works_far_down() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("a".repeat(120)).join("b".repeat(120));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let mut original = opened(&path);
        original.replace(&path, b"inside").unwrap();
        original.replace(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(names(&folder), 1);
    }

    /// A rename at any moment of a save, with nothing to say when.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_race_loses_no_version_of_another_program() {
        let rounds =
            std::env::var("APOCHROMATIC_RACES").map_or(200, |count| count.parse().unwrap());
        #[cfg(windows)]
        let notes = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        crate::journal::tests::use_folder(notes.path());
        let (mut lost, mut refused, mut aside, mut failed) = (0, 0, 0, 0);
        for round in 0..rounds {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("doc.pdf");
            fs::write(&path, b"opened").unwrap();
            let mut original = opened(&path);
            let other = dir.path().join("other");
            fs::write(&other, b"theirs").unwrap();
            let (go, start) = std::sync::mpsc::channel();
            let to = path.clone();
            let outsider = std::thread::spawn(move || {
                start.recv().unwrap();
                let start = std::time::Instant::now();
                while start.elapsed() < Duration::from_micros(round % 100 * 15) {
                    std::hint::spin_loop();
                }
                // As an editor does that has no patience.
                fs::rename(other, to).is_ok()
            });
            let saved = original.replace_while(&path, b"inside", &mut |step| {
                if step == Step::Checked {
                    go.send(()).unwrap();
                }
            });
            if !outsider.join().unwrap() {
                failed += 1;
                continue;
            }
            refused += usize::from(saved.is_err());
            aside += usize::from(original.set_aside());
            let kept = fs::read_dir(dir.path()).unwrap().flatten();
            let kept = kept.filter(|file| fs::read(file.path()).unwrap() == b"theirs");
            lost += usize::from(kept.count() == 0);
        }
        println!(
            "{rounds} rounds: {lost} lost, {refused} refused, {aside} aside, {failed} not made"
        );
        assert_eq!(lost, 0);
        #[cfg(windows)]
        assert_eq!(names(notes.path()), 0);
    }
}
