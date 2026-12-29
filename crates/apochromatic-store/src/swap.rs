//! Puts new contents in the place of a file on Windows and looks at what
//! they took the place of. A rename destroys whatever has the name at that
//! instant, which may be a version saved since the last look.
//!
//! Nothing here removes or writes over contents that are neither the version
//! known nor the new one. Between any two steps, everything else is under
//! the file's name or one beside it.

use std::fs::{self, File, OpenOptions};
use std::hash::{BuildHasher, RandomState};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows_sys::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

use crate::atomic::{Step, in_use, patiently, sum_of, temp_named, temp_number};

/// Contents by their length and checksum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Version {
    pub size: u64,
    pub sum: u64,
}

impl Version {
    /// The file, if it has these contents. As long as that is open, nobody
    /// can write into it. A program that still could makes this fail.
    pub(crate) fn found_in(self, path: &Path) -> io::Result<Option<File>> {
        let mut file = without_writers(path)?;
        let same = file.metadata()?.len() == self.size && sum_of(&mut file)? == self.sum;
        Ok(same.then_some(file))
    }

    /// Removes the file if it has these contents.
    pub(crate) fn remove_from(self, path: &Path) -> io::Result<bool> {
        let found = self.found_in(path)?;
        if found.is_some() {
            // A copy nobody misses may stay, as where its folder allows no
            // removing.
            let _ = patiently(|| fs::remove_file(path));
        }
        Ok(found.is_some())
    }
}

pub(crate) fn without_writers(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
    patiently(|| options.open(path))
}

/// The names beside a file that an exchange may use, all known before it
/// starts.
#[derive(Debug, Clone)]
pub(crate) struct Names {
    /// The new contents.
    pub new: PathBuf,
    /// What they take the place of.
    pub old: PathBuf,
    /// What has the name when that is put back, the new contents or a later
    /// version.
    pub out: PathBuf,
    /// What such a later version takes the place of.
    pub older: PathBuf,
    pub process: u32,
    pub numbers: [u32; 4],
}

impl Names {
    pub fn beside(path: &Path) -> Self {
        // A later process can be given the same PID. Start its sequence
        // elsewhere, while keeping the numbers distinct within one run.
        static OFFSET: OnceLock<u32> = OnceLock::new();
        let offset = OFFSET.get_or_init(|| RandomState::new().hash_one(std::process::id()) as u32);
        let numbers = [(); 4].map(|()| temp_number() ^ *offset);
        Self::of(path, std::process::id(), numbers)
    }

    pub fn of(path: &Path, process: u32, numbers: [u32; 4]) -> Self {
        let [new, old, out, older] = numbers.map(|number| temp_named(path, process, number));
        Self {
            new,
            old,
            out,
            older,
            process,
            numbers,
        }
    }
}

/// Why new contents are not in place.
#[derive(Debug)]
pub(crate) enum Refused {
    /// The file is as it was.
    Failed(io::Error),
    Missing,
    /// Another version is in place again.
    Modified,
    /// Other versions could not all be put back. These are where they are.
    Aside(Vec<PathBuf>),
}

/// Moves the new contents to `path` if that has the version `known`. They may
/// still be there if this fails.
pub(crate) fn exchange(
    names: &Names,
    path: &Path,
    known: Version,
    ours: Version,
    at: &mut dyn FnMut(Step),
) -> Result<(), Refused> {
    // What a program goes on writing would be lost with the old file.
    let swapped = without_writers(path).and_then(|_| swap(&names.new, path, &names.old, at));
    after(swapped, names, path, known, ours, at)
}

fn after(
    swapped: io::Result<()>,
    names: &Names,
    path: &Path,
    known: Version,
    ours: Version,
    at: &mut dyn FnMut(Step),
) -> Result<(), Refused> {
    let old = &names.old;
    if let Err(error) = swapped {
        // Something else took the name meanwhile.
        if taken(&error)
            && let Err(error) = move_free(old, path)
        {
            // Only a later version there makes the one known dispensable.
            let left = if taken(&error) {
                shelter(path, &[old], known, at)
            } else {
                vec![set_aside(old, path, OTHER)]
            };
            return Err(refused(left));
        }
        return Err(match fs::symlink_metadata(path) {
            Err(gone) if gone.kind() == io::ErrorKind::NotFound => Refused::Missing,
            _ => Refused::Failed(in_use(error, path)),
        });
    }
    at(Step::Moved);
    let unknown = match known.remove_from(old) {
        Ok(true) => return Ok(()),
        Ok(false) => None,
        Err(error) => Some(error),
    };
    at(Step::Swapped);
    let left = put_back(names, path, ours, at);
    Err(match unknown {
        // It may well be the version known.
        Some(error) if left.is_empty() => Refused::Failed(in_use(error, path)),
        _ => refused(left),
    })
}

fn refused(left: Vec<PathBuf>) -> Refused {
    if left.is_empty() {
        Refused::Modified
    } else {
        Refused::Aside(left)
    }
}

/// Gives `path` the version that was there, now `names.old`, unless there is
/// yet another by now. Says where versions are that did not go back.
fn put_back(names: &Names, path: &Path, ours: Version, at: &mut dyn FnMut(Step)) -> Vec<PathBuf> {
    let Names {
        old, out, older, ..
    } = names;
    // Not over a later version if that can be helped.
    if !matches!(ours.found_in(path), Ok(Some(_))) {
        return shelter(path, &[old], ours, at);
    }
    at(Step::PuttingBack);
    if swap(old, path, out, at).is_err() {
        return shelter(path, &[out, old], ours, at);
    }
    at(Step::Moved);
    match ours.remove_from(out) {
        Ok(true) => Vec::new(),
        // A later one came in between, so that goes back.
        Ok(false) => {
            let _ = swap(out, path, older, at);
            at(Step::Moved);
            shelter(path, &[out, older], ours, at)
        }
        Err(_) => shelter(path, &[out], ours, at),
    }
}

/// For each of `files` that is there, the latest first: contents that are
/// `ours` can go. Others get the name `path` if nothing has it, or else one
/// the user can find. Returns those.
fn shelter(
    path: &Path,
    files: &[&PathBuf],
    ours: Version,
    at: &mut dyn FnMut(Step),
) -> Vec<PathBuf> {
    let mut left = Vec::new();
    for file in files {
        let gone = |error: io::Error| error.kind() == io::ErrorKind::NotFound;
        if fs::symlink_metadata(file).is_err_and(gone)
            || matches!(ours.remove_from(file), Ok(true))
            || move_free(file, path).is_ok()
        {
            at(Step::Moved);
            continue;
        }
        left.push(set_aside(file, path, OTHER));
        at(Step::Moved);
    }
    left
}

/// For versions of other programs.
pub(crate) const OTHER: &str = "other version";

/// Moves `file` to a free name like that of `path` with `what` in brackets.
/// Leaves it where it is if that fails.
pub(crate) fn set_aside(file: &Path, path: &Path, what: &str) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().map(|end| end.to_string_lossy());
    let extension = extension.map_or(String::new(), |end| format!(".{end}"));
    for number in 1..100 {
        let name = match number {
            1 => format!("{stem} ({what}){extension}"),
            _ => format!("{stem} ({what} {number}){extension}"),
        };
        let name = path.with_file_name(name);
        match move_free(file, &name) {
            Ok(()) => return name,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => break,
        }
    }
    file.to_owned()
}

/// Puts `new` in the place of `path`, and what was there under `old`. If
/// something else takes the name between the two, this fails with
/// [`io::ErrorKind::AlreadyExists`] and leaves that there. With any other
/// error both files have their names.
///
/// `ReplaceFileW` does the same, but writes over what comes in between.
pub(crate) fn swap(
    new: &Path,
    path: &Path,
    old: &Path,
    at: &mut dyn FnMut(Step),
) -> io::Result<()> {
    // Read-only files can be moved, but are not for saving to.
    if fs::symlink_metadata(path)?.permissions().readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let names = (wide(new)?, wide(path)?, wide(old)?);
    let (new, path, old) = (&names.0, &names.1, &names.2);
    patiently(|| {
        move_file(path, old)?;
        at(Step::Moved);
        move_file(new, path).map_err(|error| {
            // Nothing has the name while waiting for `new`.
            let back = if taken(&error) {
                Err(error)
            } else {
                move_file(old, path).map(|()| error)
            };
            back.unwrap_or_else(|_| io::ErrorKind::AlreadyExists.into())
        })
    })
}

pub(crate) fn taken(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::AlreadyExists
}

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    // Long paths work only from the root on.
    let path = std::path::absolute(path)?;
    let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let starts = |start: &str| name.starts_with(&start.encode_utf16().collect::<Vec<_>>());
    if name.len() >= 248 && !starts(r"\\?\") && !starts(r"\\.\") {
        let (server, root) = if starts(r"\\") {
            (2, r"\\?\UNC\")
        } else {
            (0, r"\\?\")
        };
        name.splice(..server, root.encode_utf16());
    }
    name.push(0);
    Ok(name)
}

/// Renames a file, but not over another.
pub(crate) fn move_free(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide(from)?, wide(to)?);
    patiently(|| move_file(&from, &to))
}

#[allow(unsafe_code)]
fn move_file(from: &[u16], to: &[u16]) -> io::Result<()> {
    // SAFETY: `wide` ends the names with a zero.
    let done = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(contents: &[u8]) -> Version {
        Version {
            size: contents.len() as u64,
            sum: sum_of(&mut &*contents).unwrap(),
        }
    }

    fn files(folder: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .flatten()
            .map(|file| {
                let name = file.file_name().to_string_lossy().into_owned();
                (name, fs::read(file.path()).unwrap())
            })
            .collect();
        files.sort();
        files
    }

    fn file(name: &str, contents: &[u8]) -> (String, Vec<u8>) {
        (name.to_owned(), contents.to_owned())
    }

    /// The old file is away and the new one did not get its name.
    #[test]
    fn a_swap_stuck_half_way_is_undone() {
        let stuck = || Err(io::ErrorKind::AlreadyExists.into());
        for old in [b"opened", b"theirs"] {
            for taken in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("doc.pdf");
                let names = Names::beside(&path);
                let away = &names.old;
                fs::write(away, old).unwrap();
                if taken {
                    fs::write(&path, b"third").unwrap();
                }
                let (known, ours) = (version(b"opened"), version(b"inside"));
                let result = after(stuck(), &names, &path, known, ours, &mut |_| {});
                let result = result.unwrap_err();
                let mut expected = vec![file("doc.pdf", if taken { b"third" } else { old })];
                match (taken, old == b"theirs") {
                    (false, _) => assert!(matches!(result, Refused::Failed(_))),
                    (true, false) => assert!(matches!(result, Refused::Modified)),
                    (true, true) => {
                        assert!(matches!(result, Refused::Aside(_)));
                        expected.insert(0, file("doc (other version).pdf", old));
                    }
                }
                assert_eq!(files(dir.path()), expected);
            }
        }
    }

    /// It opened the file between the last look and the swap.
    #[test]
    fn a_file_being_written_into_goes_back_too() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        let names = Names::beside(&path);
        let old = &names.old;
        fs::write(&path, b"inside").unwrap();
        fs::write(old, b"opened").unwrap();
        let mut writer = File::options().write(true).open(old).unwrap();
        let (known, ours) = (version(b"opened"), version(b"inside"));
        let result = after(Ok(()), &names, &path, known, ours, &mut |_| {});
        assert!(matches!(result, Err(Refused::Failed(_))), "{result:?}");
        writer.write_all(b"theirs").unwrap();
        assert_eq!(files(dir.path()), [file("doc.pdf", b"theirs")]);
    }

    /// Neither has the name then, so the old file is all there is on disk.
    #[test]
    fn the_only_version_left_is_never_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        let names = Names::beside(&path);
        let old = &names.old;
        fs::write(old, b"opened").unwrap();
        let mut options = OpenOptions::new();
        let holder = options.read(true).share_mode(FILE_SHARE_READ).open(old);
        let stuck = Err(io::ErrorKind::AlreadyExists.into());
        let (known, ours) = (version(b"opened"), version(b"inside"));
        let result = after(stuck, &names, &path, known, ours, &mut |_| {});
        drop(holder);
        assert_eq!(fs::read(old).unwrap(), b"opened");
        assert!(
            matches!(&result, Err(Refused::Aside(left)) if left == std::slice::from_ref(old)),
            "{result:?}"
        );
    }

    #[test]
    fn a_swap_that_fails_leaves_the_names() {
        let dir = tempfile::tempdir().unwrap();
        let name = |name| dir.path().join(name);
        let (new, path, old) = (name("new"), name("doc.pdf"), name("old"));
        fs::write(&new, b"inside").unwrap();
        let missing = swap(&new, &path, &old, &mut |_| {}).unwrap_err();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        fs::write(&path, b"opened").unwrap();
        let mut options = OpenOptions::new();
        for held in [&new, &path] {
            let holder = options.read(true).share_mode(FILE_SHARE_READ).open(held);
            assert!(swap(&new, &path, &old, &mut |_| {}).is_err());
            let expected = [file("doc.pdf", b"opened"), file("new", b"inside")];
            assert_eq!(files(dir.path()), expected);
            drop(holder);
        }
        swap(&new, &path, &old, &mut |_| {}).unwrap();
        let expected = [file("doc.pdf", b"inside"), file("old", b"opened")];
        assert_eq!(files(dir.path()), expected);
    }

    #[test]
    fn versions_set_aside_take_no_name_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"third").unwrap();
        for contents in [b"one", b"two"] {
            let away = dir.path().join("away");
            fs::write(&away, contents).unwrap();
            assert_eq!(
                shelter(&path, &[&away], version(b"inside"), &mut |_| {}).len(),
                1
            );
        }
        let expected = [
            file("doc (other version 2).pdf", b"two"),
            file("doc (other version).pdf", b"one"),
            file("doc.pdf", b"third"),
        ];
        assert_eq!(files(dir.path()), expected);
    }
}
