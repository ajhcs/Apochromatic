//! A private file for the version of a document that is being edited. Other
//! programs cannot get at it, so what reads from it stays true whatever
//! happens to the document itself.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::{atomic, paths};

/// On Linux it has no name where the file system allows that, and is gone
/// once closed, also after a crash. Elsewhere [`clean_up`] removes it then.
#[derive(Debug)]
pub struct PrivateFile {
    /// Closed before the name goes, as Windows removes no file in use.
    file: File,
    name: Name,
    length: u64,
}

impl PrivateFile {
    /// Fills a new file, on the disk of `beside` if that works. A copy there
    /// takes no space where the file system can share it.
    pub fn new(beside: &Path, fill: impl Fn(&mut File) -> io::Result<()>) -> io::Result<Self> {
        let filled = |made: io::Result<(File, PathBuf)>| {
            let (file, path) = made?;
            let mut made = Self {
                file,
                name: Name(path),
                length: 0,
            };
            fill(&mut made.file)?;
            made.length = made.file.metadata()?.len();
            Ok(made)
        };
        #[cfg(target_os = "linux")]
        if let Ok(file) = filled(nameless(atomic::parent(beside))) {
            return Ok(file);
        }
        let _ = beside;
        let data = paths::data_dir().ok_or(io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(&data)?;
        #[cfg(target_os = "linux")]
        if let Ok(file) = filled(nameless(&data)) {
            return Ok(file);
        }
        filled(named(&data.join(FOLDER)))
    }

    /// Where to open it, as long as this lives.
    pub fn path(&self) -> &Path {
        &self.name.0
    }

    pub fn len(&self) -> u64 {
        self.length
    }

    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Adds to the end, or changes nothing.
    pub fn append(&mut self, contents: &[u8]) -> io::Result<()> {
        let written = (self.file.seek(SeekFrom::Start(self.length)))
            .and_then(|_| self.file.write_all(contents));
        match written {
            Ok(()) => self.length += contents.len() as u64,
            Err(_) => self.file.set_len(self.length)?,
        }
        written
    }

    pub fn read(&mut self) -> io::Result<Vec<u8>> {
        let mut contents = Vec::new();
        contents.reserve_exact(usize::try_from(self.length).unwrap_or(0));
        self.file.seek(SeekFrom::Start(0))?;
        (&self.file).take(self.length).read_to_end(&mut contents)?;
        if contents.len() as u64 != self.length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(contents)
    }
}

/// Removes the file under it at the end, if it has one.
#[derive(Debug)]
struct Name(PathBuf);

impl Drop for Name {
    fn drop(&mut self) {
        if !self.0.starts_with(DESCRIPTORS) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// Under the app's data, for the files with names.
const FOLDER: &str = "editing";
const STEM: &str = "edit";

/// Where Linux has open files under their numbers.
const DESCRIPTORS: &str = "/proc/self/fd";

#[cfg(windows)]
const FILE_SHARE_READ: u32 = 1;

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    // Others may read it, but not write or remove it.
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, FILE_SHARE_READ);
    options
}

/// The open file by its descriptor. Not every file system can open a file
/// again that way once it has no name.
#[cfg(target_os = "linux")]
fn by_descriptor(file: File) -> io::Result<(File, PathBuf)> {
    use std::os::fd::AsRawFd;
    let path = Path::new(DESCRIPTORS).join(file.as_raw_fd().to_string());
    File::open(&path)?;
    Ok((file, path))
}

#[cfg(target_os = "linux")]
fn nameless(folder: &Path) -> io::Result<(File, PathBuf)> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut options = options();
    options.custom_flags(libc::O_TMPFILE | libc::O_EXCL);
    by_descriptor(options.open(folder)?)
}

/// For where there are no nameless files.
fn named(folder: &Path) -> io::Result<(File, PathBuf)> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)?;
    check_folder(folder)?;
    remove_unused(folder);
    let made = locked(folder)?;
    #[cfg(target_os = "linux")]
    {
        std::fs::remove_file(&made.1)?;
        // A pooled or network drive may not open it again without a name.
        by_descriptor(made.0).or_else(|_| locked(folder))
    }
    #[cfg(not(target_os = "linux"))]
    Ok(made)
}

/// Removes what a crash left behind where private files need names.
pub fn clean_up() {
    if let Some(data) = paths::data_dir() {
        remove_unused(&data.join(FOLDER));
    }
}

/// Only touches files this module made and nobody has locked. Links and
/// anything else under such a name stay, and so does all else in `folder`.
fn remove_unused(folder: &Path) {
    if check_folder(folder).is_err() {
        return;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        // Opening a device or a pipe may do something or wait.
        if !is_ours(&entry.file_name()) || !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let path = entry.path();
        // Windows refuses to remove one in use, see `options`.
        #[cfg(windows)]
        let _ = std::fs::remove_file(&path);
        // The lock keeps other windows from taking it for a leftover too. By
        // now another file may have the name.
        #[cfg(not(windows))]
        if let Ok(file) = open_itself(&path)
            && file.try_lock().is_ok()
            && is_at(&file, &path)
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Another program may have put a link in its place.
pub(crate) fn check_folder(folder: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(folder)?.is_dir() {
        return Ok(());
    }
    Err(io::ErrorKind::NotADirectory.into())
}

/// The name [`atomic::temp_sibling`] gives next to [`STEM`].
fn is_ours(name: &OsStr) -> bool {
    let numbers = name.to_str().and_then(|name| {
        name.strip_prefix('.')?
            .strip_prefix(STEM)?
            .strip_prefix(".apochromatic-")?
            .strip_suffix(".tmp")?
            .split_once('-')
    });
    let is_number = |text: &str| text.parse::<u32>().is_ok_and(|n| n.to_string() == text);
    numbers.is_some_and(|(process, count)| is_number(process) && is_number(count))
}

/// Opens a file, never what a link points to, and without waiting.
#[cfg(not(windows))]
fn open_itself(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );
    options.open(path)
}

/// Whether `path` is the name of this very file.
#[cfg(not(windows))]
fn is_at(file: &File, path: &Path) -> bool {
    let (Ok(file), Ok(named)) = (file.metadata(), std::fs::symlink_metadata(path)) else {
        return false;
    };
    #[cfg(unix)]
    let same = {
        use std::os::unix::fs::MetadataExt;
        (file.dev(), file.ino()) == (named.dev(), named.ino())
    };
    #[cfg(not(unix))]
    let same = true;
    same && file.is_file() && named.is_file()
}

fn locked(folder: &Path) -> io::Result<(File, PathBuf)> {
    // Another window may take a file for a leftover before it is locked, and
    // in a sandbox two may have the same process number.
    for _ in 0..100 {
        let path = atomic::temp_sibling(&folder.join(STEM));
        let file = match options().create_new(true).open(&path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            made => made?,
        };
        // A lock on Windows would keep even readers out. How it is opened
        // there already keeps it from being taken for a leftover.
        #[cfg(windows)]
        return Ok((file, path));
        #[cfg(not(windows))]
        match file.lock() {
            Err(error) if error.kind() != io::ErrorKind::Unsupported => {
                let _ = std::fs::remove_file(&path);
                return Err(error);
            }
            _ if is_at(&file, &path) => return Ok((file, path)),
            _ => {}
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_grows_by_whole_pieces_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let document = dir.path().join("doc.pdf");
        let mut file = PrivateFile::new(&document, |file| file.write_all(b"base")).unwrap();
        file.append(b" and more").unwrap();
        assert_eq!(file.read().unwrap(), b"base and more");
        assert_eq!(std::fs::read(file.path()).unwrap(), b"base and more");
        assert_eq!(file.len(), 13);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = file.file.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        if cfg!(target_os = "linux") {
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        } else {
            let path = file.path().to_owned();
            drop(file);
            assert!(!path.exists());
        }
    }

    #[test]
    fn a_named_one_goes_too_and_so_do_old_ones() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("editing");
        std::fs::create_dir(&folder).unwrap();
        let left = folder.join(".edit.apochromatic-123-4.tmp");
        std::fs::write(&left, b"by a crash").unwrap();
        // One in use stays, with a name as on a drive that needs one.
        let (_other, used) = locked(&folder).unwrap();
        let (file, path) = named(&folder).unwrap();
        assert!(!left.exists() && used.exists());
        let made = PrivateFile {
            file,
            name: Name(path),
            length: 0,
        };
        assert!(File::open(made.path()).is_ok());
        #[cfg(windows)]
        {
            let write = File::options().write(true).open(made.path());
            assert!(write.is_err() && std::fs::remove_file(made.path()).is_err());
        }
        drop(made);
        let left = std::fs::read_dir(&folder).unwrap().flatten();
        assert_eq!(left.map(|entry| entry.path()).collect::<Vec<_>>(), [used]);
    }

    #[test]
    fn only_names_made_here_are_ours() {
        let made = atomic::temp_sibling(Path::new("editing/edit"));
        assert!(is_ours(made.file_name().unwrap()));
        assert!(is_ours(OsStr::new(".edit.apochromatic-1-0.tmp")));
        for other in [
            "left",
            "edit.apochromatic-1-0.tmp",
            ".edit.apochromatic-1-0.tmp~",
            ".edit.apochromatic-1-0.tmp.pdf",
            ".edit.apochromatic-1.tmp",
            ".edit.apochromatic-1-0-2.tmp",
            ".edit.apochromatic--1-0.tmp",
            ".edit.apochromatic-+1-0.tmp",
            ".edit.apochromatic-01-0.tmp",
            ".edit.apochromatic-x-0.tmp",
            ".edit.apochromatic-99999999999-0.tmp",
            ".doc.pdf.apochromatic-1-0.tmp",
        ] {
            assert!(!is_ours(OsStr::new(other)), "{other}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn cleaning_up_leaves_all_that_is_not_a_leftover() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("editing");
        std::fs::create_dir(&folder).unwrap();
        let ours = |number: u32| folder.join(format!(".edit.apochromatic-7-{number}.tmp"));
        let outside = dir.path().join("outside.pdf");
        std::fs::write(&outside, b"theirs").unwrap();
        std::fs::set_permissions(&outside, PermissionsExt::from_mode(0o640)).unwrap();
        let beyond = dir.path().join("beyond");
        std::fs::create_dir(&beyond).unwrap();
        std::fs::write(beyond.join(".edit.apochromatic-7-1.tmp"), b"theirs").unwrap();

        std::fs::write(ours(1), b"stale").unwrap();
        std::fs::write(ours(2), b"").unwrap();
        symlink(&outside, ours(3)).unwrap();
        symlink(&beyond, ours(4)).unwrap();
        symlink(dir.path().join("nowhere"), ours(5)).unwrap();
        std::fs::create_dir(ours(6)).unwrap();
        std::fs::write(ours(6).join(".edit.apochromatic-7-1.tmp"), b"deep").unwrap();
        let pipe = std::process::Command::new("mkfifo").arg(ours(7)).status();
        assert!(pipe.unwrap().success());
        let _socket = std::os::unix::net::UnixListener::bind(folder.join("s")).unwrap();
        std::fs::rename(folder.join("s"), ours(8)).unwrap();
        std::fs::write(folder.join("notes.txt"), b"theirs").unwrap();
        std::fs::write(folder.join(".edit.apochromatic-7-1.tmp.bak"), b"theirs").unwrap();
        let (_active, used) = locked(&folder).unwrap();
        let list = || {
            let entries = std::fs::read_dir(&folder).unwrap().flatten();
            let mut paths: Vec<_> = entries.map(|entry| entry.path()).collect();
            paths.sort();
            paths
        };
        let mut expected = list();
        expected.retain(|path| *path != ours(1) && *path != ours(2));
        let folder_mode = std::fs::metadata(&folder).unwrap().mode();
        for _ in 0..2 {
            remove_unused(&folder);
            assert_eq!(list(), expected);
        }
        assert!(used.exists());
        assert_eq!(std::fs::read(&outside).unwrap(), b"theirs");
        assert_eq!(std::fs::metadata(&outside).unwrap().mode() & 0o777, 0o640);
        assert_eq!(std::fs::metadata(&folder).unwrap().mode(), folder_mode);
        assert_eq!(std::fs::read_dir(&beyond).unwrap().count(), 1);
        assert_eq!(std::fs::read_dir(ours(6)).unwrap().count(), 1);
        // Nor is a link followed in place of the folder.
        let link = dir.path().join("link");
        symlink(&beyond, &link).unwrap();
        remove_unused(&link);
        assert!(named(&link).is_err());
        assert_eq!(std::fs::read_dir(&beyond).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_took_the_name_meanwhile_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (old, path) = locked(dir.path()).unwrap();
        assert!(is_at(&old, &path));
        std::fs::remove_file(&path).unwrap();
        assert!(!is_at(&old, &path));
        std::fs::write(&path, b"new").unwrap();
        assert!(!is_at(&old, &path));
    }

    #[test]
    fn windows_that_make_and_clean_at_once_keep_their_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        std::thread::scope(|scope| {
            for window in 0..8 {
                scope.spawn(move || {
                    for round in 0..100 {
                        let (mut file, path) = locked(folder).unwrap();
                        file.write_all(&[window, round]).unwrap();
                        remove_unused(folder);
                        assert_eq!(std::fs::read(&path).unwrap(), [window, round]);
                        #[cfg(not(windows))]
                        assert!(is_at(&file, &path));
                        // Every other one is left, as by a crash.
                        if round % 2 == 0 {
                            // Windows removes no file in use, and once it is
                            // closed another window may be first.
                            #[cfg(windows)]
                            drop(file);
                            let removed = std::fs::remove_file(&path);
                            assert!(cfg!(windows) || removed.is_ok());
                        }
                    }
                });
            }
        });
        remove_unused(folder);
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
    }
}
