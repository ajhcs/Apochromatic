//! A private file for the version of a document that is being edited. Other
//! programs cannot get at it, so what reads from it stays true whatever
//! happens to the document itself.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::{atomic, paths};

/// Gone with the last program that has it open, also after a crash. On
/// Linux it never has a name.
#[derive(Debug)]
pub struct PrivateFile {
    file: File,
    path: PathBuf,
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
                path,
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
        filled(named(&data.join("editing")))
    }

    /// Where to open it, as long as this lives.
    pub fn path(&self) -> &Path {
        &self.path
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

impl Drop for PrivateFile {
    fn drop(&mut self) {
        // The name under /proc is not one to remove.
        if !cfg!(target_os = "linux") {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

/// The open file by its descriptor. Not every file system can open a file
/// again that way once it has no name.
#[cfg(target_os = "linux")]
fn by_descriptor(file: File) -> io::Result<(File, PathBuf)> {
    use std::os::fd::AsRawFd;
    let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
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
    // What a crash left behind is no longer locked.
    for entry in std::fs::read_dir(folder)?.flatten() {
        if File::open(entry.path()).is_ok_and(|file| file.try_lock().is_ok()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let path = atomic::temp_sibling(&folder.join("edit"));
    let file = options().create_new(true).open(&path)?;
    file.lock()?;
    #[cfg(target_os = "linux")]
    return std::fs::remove_file(&path).and_then(|()| by_descriptor(file));
    #[cfg(not(target_os = "linux"))]
    Ok((file, path))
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
        }
    }

    #[test]
    fn a_named_one_goes_too_and_so_do_old_ones() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("editing");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("left"), b"by a crash").unwrap();
        let (file, path) = named(&folder).unwrap();
        assert!(!folder.join("left").exists());
        let made = PrivateFile {
            file,
            path,
            length: 0,
        };
        assert!(File::open(made.path()).is_ok());
        drop(made);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }
}
