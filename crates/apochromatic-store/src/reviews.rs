//! A local review contains only comments and their page-space targets. It
//! never writes the PDF or stores a copy of the document or selected text.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::{atomic, paths};

const VERSION: u8 = 1;
const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Pin,
    Area,
    Text,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comment {
    pub id: String,
    pub page: usize,
    pub rect: [f32; 4],
    /// Text only, in upper-left, upper-right, lower-left, lower-right order.
    #[serde(default, with = "lines", skip_serializing_if = "Vec::is_empty")]
    pub quads: Vec<[f32; 8]>,
    pub contents: String,
    pub target: Target,
}

/// One row of exact, round-tripping floats per text line. Store only
/// opposing corners where they determine the other two. Keeping the rows
/// in a single TOML string avoids a parse tree for every coordinate.
mod lines {
    use std::fmt::Write;

    use serde::{Deserialize, Deserializer, Serializer, de, ser};

    pub fn serialize<S: Serializer>(quads: &[[f32; 8]], serializer: S) -> Result<S::Ok, S::Error> {
        let mut rows = String::new();
        for &[a, b, c, d, e, f, g, h] in quads {
            if !rows.is_empty() {
                rows.push('\n');
            }
            if a == e && b == d && c == g && f == h {
                write!(rows, "{a} {b} {g} {h}")
            } else {
                write!(rows, "{a} {b} {c} {d} {e} {f} {g} {h}")
            }
            .map_err(ser::Error::custom)?;
        }
        serializer.serialize_str(&rows)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(source: D) -> Result<Vec<[f32; 8]>, D::Error> {
        let rows = String::deserialize(source)?;
        let invalid = || -> D::Error { de::Error::custom("Invalid text coordinates") };
        let mut quads = Vec::new();
        for row in rows.lines() {
            let mut values = [0.0; 8];
            let mut n = 0;
            for field in row.split_ascii_whitespace() {
                *values.get_mut(n).ok_or_else(invalid)? = field.parse().map_err(|_| invalid())?;
                n += 1;
            }
            let [a, b, c, d, ..] = values;
            quads.push(match n {
                4 => [a, b, c, b, a, d, c, d],
                8 => values,
                _ => return Err(invalid()),
            });
        }
        Ok(quads)
    }
}

#[derive(Debug)]
pub struct Review {
    document: PathBuf,
    path: PathBuf,
    source: Source,
    revision: Option<u64>,
    comments: Vec<Comment>,
    pending: Option<Pending>,
}

/// A PDF save succeeded but its matching local review still needs to be
/// committed. A plain refresh can reuse the current comments as-is.
#[derive(Debug)]
struct Pending {
    source: Source,
    remap: Option<Vec<Comment>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored<T> {
    version: u8,
    source: Source,
    #[serde(rename = "comment")]
    comments: T,
}

/// Check the full timestamp as well as bounded samples so ordinary edits
/// between samples count too. This is a revision hint for local files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    pages: usize,
    bytes: u64,
    modified: String,
    sample: Option<String>,
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

// FNV-1a, as in version history. Stable across Rust releases.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

impl Source {
    fn read(document: &Path, pages: usize, reviewed: bool) -> io::Result<Self> {
        let meta = fs::metadata(document)?;
        if !meta.is_file() {
            return Err(invalid("The PDF is no longer a regular file"));
        }
        let bytes = meta.len();
        let changed = meta.modified()?;
        let modified = match changed.duration_since(UNIX_EPOCH) {
            Ok(age) => age.as_nanos().to_string(),
            Err(early) => format!("-{}", early.duration().as_nanos()),
        };
        let sample = if reviewed {
            let mut file = File::open(document)?;
            let mut data = [0; 4096 * 3];
            if bytes <= data.len() as u64 {
                file.read_exact(&mut data[..bytes as usize])?;
            } else {
                let last = bytes - 4096;
                let (blocks, _) = data.as_chunks_mut::<4096>();
                for (block, offset) in blocks.iter_mut().zip([0, last / 2, last]) {
                    file.seek(SeekFrom::Start(offset))?;
                    file.read_exact(block)?;
                }
            }
            let after = file.metadata()?;
            if after.len() != bytes || after.modified()? != changed {
                return Err(invalid("PDF changed while checking the local review"));
            }
            Some(format!("{:016x}", checksum(&data)))
        } else {
            None
        };
        Ok(Self {
            pages,
            bytes,
            modified,
            sample,
        })
    }
}

fn validate(comments: &[Comment], pages: usize) -> io::Result<()> {
    let mut ids = HashSet::new();
    let mut bytes = 0;
    for comment in comments {
        let [left, top, right, bottom] = comment.rect;
        bytes +=
            64 + comment.id.len() + comment.contents.len() + size_of_val(comment.quads.as_slice());
        if bytes > MAX_BYTES
            || comment.page >= pages
            || comment.contents.trim().is_empty()
            || comment.id.trim().is_empty()
            || !ids.insert(&comment.id)
            || left >= right
            || top >= bottom
            || comment.rect.iter().any(|v| !v.is_finite())
            || !(right - left).is_finite()
            || !(bottom - top).is_finite()
            || match comment.target {
                Target::Text => comment.quads.is_empty(),
                Target::Pin | Target::Area => !comment.quads.is_empty(),
            }
        {
            return Err(invalid("Invalid local comment"));
        }
        for quad in &comment.quads {
            let [a, b, c, d, e, f, g, h] = *quad;
            let area = (g - a) * (f - d) - (h - b) * (e - c);
            if !area.is_finite() || area == 0.0 {
                return Err(invalid("Invalid text target in local comment"));
            }
        }
    }
    Ok(())
}

fn read(path: &Path) -> io::Result<Option<String>> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return Err(invalid("Invalid or oversized local review"));
    }
    let mut text = String::new();
    File::open(path)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)?;
    if text.len() > MAX_BYTES {
        return Err(invalid("Oversized local review"));
    }
    Ok(Some(text))
}

/// Closing the file releases the lock too, including after a crash, but not
/// while a program that another thread is just starting still shares it.
struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Lock a stable sibling, since atomic replacement changes the file itself.
fn lock(path: &Path) -> io::Result<Lock> {
    let folder = path.parent().unwrap();
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder)?;
    if !folder.symlink_metadata()?.is_dir() {
        return Err(invalid("Invalid local review directory"));
    }
    let mut options = File::options();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(path.with_extension("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Lock(file)),
        Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Another local review is being saved. Try again.",
        )),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

impl Review {
    /// A missing review is an empty review. Reading a PDF for the first
    /// time creates no files and reads no document data here.
    pub fn open(document: &Path, page_count: usize) -> io::Result<Self> {
        // Keep comments out of Windows' roaming profile.
        let folder = if cfg!(windows) {
            paths::state_dir()
        } else {
            paths::data_dir()
        }
        .ok_or_else(|| io::Error::other("No local data folder"))?;
        Self::in_folder(document, page_count, &folder.join("reviews"))
    }

    /// Open a review in a caller-provided data directory.
    pub fn in_folder(document: &Path, pages: usize, folder: &Path) -> io::Result<Self> {
        let document = document.canonicalize()?;
        let key = checksum(document.as_os_str().as_encoded_bytes());
        let path = folder.join(format!("{key:016x}.toml"));
        let text = read(&path)?;
        let source = Source::read(&document, pages, text.is_some())?;
        let revision = text.as_ref().map(|s| checksum(s.as_bytes()));
        let comments = if let Some(text) = text {
            let stored: Stored<Vec<Comment>> =
                toml::from_str(&text).map_err(|_| invalid("Cannot read the local review"))?;
            if stored.version != VERSION {
                return Err(invalid("Unsupported local review version"));
            }
            if stored.source != source {
                return Err(invalid("Local review belongs to another PDF revision"));
            }
            validate(&stored.comments, pages)?;
            stored.comments
        } else {
            Vec::new()
        };
        Ok(Self {
            document,
            path,
            source,
            revision,
            comments,
            pending: None,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn comments(&self) -> &[Comment] {
        &self.comments
    }

    /// Failure leaves the current in-memory comments untouched.
    pub fn replace(&mut self, comments: Vec<Comment>) -> io::Result<()> {
        self.check_pending()?;
        validate(&comments, self.source.pages)?;
        let mut source = Source::read(
            &self.document,
            self.source.pages,
            self.revision.is_some() || !comments.is_empty(),
        )?;
        if self.source.modified != source.modified
            || self.source.bytes != source.bytes
            || (self.source.sample.is_some() && self.source.sample != source.sample)
        {
            return Err(invalid("PDF changed outside this review"));
        }
        self.revision = self.persist(&comments, &source, false)?;
        if comments.is_empty() {
            source.sample = None;
        }
        self.source = source;
        self.comments = comments;
        Ok(())
    }

    /// Call only after the app itself saved this PDF without moving pages.
    pub fn refresh_document(&mut self) -> io::Result<()> {
        self.saved(self.source.pages, None)
    }

    /// After the app saved a changed set of pages, supply the updated anchors.
    pub fn remap_document(&mut self, page_count: usize, comments: Vec<Comment>) -> io::Result<()> {
        validate(&comments, page_count)?;
        self.saved(page_count, Some(comments))
    }

    pub fn needs_retry(&self) -> bool {
        self.pending.is_some()
    }

    fn check_pending(&self) -> io::Result<()> {
        if self.needs_retry() {
            return Err(io::Error::other("Retry saving the local review first"));
        }
        Ok(())
    }

    fn saved(&mut self, pages: usize, remap: Option<Vec<Comment>>) -> io::Result<()> {
        self.check_pending()?;
        let reviewed = self.revision.is_some() || remap.as_ref().is_some_and(|c| !c.is_empty());
        let source = Source::read(&self.document, pages, reviewed)?;
        self.pending = Some(Pending { source, remap });
        self.finish(false)
    }

    /// Retry just the review after a failed refresh or remap. A different
    /// PDF or conflicting edit leaves both the pending and disk data intact.
    pub fn retry_document(&mut self) -> io::Result<()> {
        self.finish(true)
    }

    fn finish(&mut self, retry: bool) -> io::Result<()> {
        let pending = self
            .pending
            .as_ref()
            .ok_or_else(|| invalid("No review save to retry"))?;
        let source = &pending.source;
        if retry && Source::read(&self.document, source.pages, source.sample.is_some())? != *source
        {
            return Err(invalid("PDF changed before retrying the local review"));
        }
        let comments = pending.remap.as_deref().unwrap_or(&self.comments);
        self.revision = self.persist(comments, source, retry)?;
        let pending = self.pending.take().unwrap();
        self.source = pending.source;
        if let Some(comments) = pending.remap {
            self.comments = comments;
        }
        if self.comments.is_empty() {
            self.source.sample = None;
        }
        Ok(())
    }

    fn persist(
        &self,
        comments: &[Comment],
        source: &Source,
        retry: bool,
    ) -> io::Result<Option<u64>> {
        if self.revision.is_none() && comments.is_empty() {
            if self.path.try_exists()? {
                return Err(io::Error::other("Local review changed in another window"));
            }
            return Ok(None);
        }
        let desired = if comments.is_empty() {
            None
        } else {
            let text = toml::to_string(&Stored {
                version: VERSION,
                source: source.clone(),
                comments,
            })
            .map_err(io::Error::other)?;
            if text.len() > MAX_BYTES {
                return Err(invalid("Local review is too large"));
            }
            Some(text)
        };
        let _lock = lock(&self.path)?;
        let disk = read(&self.path)?;
        // Rename or removal may have succeeded before directory sync failed.
        let committed = retry && disk == desired;
        if !committed && disk.as_ref().map(|s| checksum(s.as_bytes())) != self.revision {
            return Err(io::Error::other("Local review changed in another window"));
        }
        if let Some(text) = &desired
            && !committed
        {
            atomic::write_private(&self.path, text.as_bytes())?;
        } else {
            if !committed {
                fs::remove_file(&self.path)?;
            }
            #[cfg(unix)]
            File::open(self.path.parent().unwrap())?.sync_all()?;
        }
        Ok(desired.as_ref().map(|s| checksum(s.as_bytes())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(target: Target) -> Comment {
        Comment {
            id: format!("comment-{target:?}"),
            page: 1,
            rect: [1.125, 2.25, 5.875, 9.5],
            quads: if target == Target::Text {
                vec![[1.125, 2.25, 5.875, 2.25, 1.125, 9.5, 5.875, 9.5]]
            } else {
                vec![]
            },
            contents: "Éditer\nمصدر؟ 🪡".into(),
            target,
        }
    }

    fn open(dir: &Path) -> io::Result<Review> {
        Review::in_folder(&dir.join("book.pdf"), 2, &dir.join("reviews"))
    }

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("book.pdf"), b"original").unwrap();
        dir
    }

    #[test]
    fn unmarked_opens_write_nothing_and_edits_round_trip_without_changing_the_pdf() {
        let dir = fixture();
        let mut review = open(dir.path()).unwrap();
        assert!(review.comments().is_empty());
        review.refresh_document().unwrap();
        assert!(!dir.path().join("reviews").exists());

        let comments = vec![
            sample(Target::Pin),
            sample(Target::Area),
            sample(Target::Text),
        ];
        review.replace(comments.clone()).unwrap();
        assert!(fs::metadata(review.path()).unwrap().len() < 1024);
        assert_eq!(open(dir.path()).unwrap().comments(), comments);
        review.replace(vec![]).unwrap();
        assert!(!review.path().exists());
        assert!(open(dir.path()).unwrap().comments().is_empty());
        assert_eq!(fs::read(dir.path().join("book.pdf")).unwrap(), b"original");
    }

    #[cfg(unix)]
    #[test]
    fn local_notes_are_private_even_after_replacing_an_older_review() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fixture();
        let mut review = open(dir.path()).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        review.replace(vec![sample(Target::Pin)]).unwrap();
        assert_eq!(mode(review.path().parent().unwrap()) & 0o077, 0);
        assert_eq!(mode(&review.path().with_extension("lock")) & 0o077, 0);
        assert_eq!(mode(review.path()) & 0o077, 0);

        fs::set_permissions(review.path(), fs::Permissions::from_mode(0o644)).unwrap();
        review.replace(vec![sample(Target::Area)]).unwrap();
        assert_eq!(mode(review.path()) & 0o077, 0);
        assert_eq!(open(dir.path()).unwrap().comments(), [sample(Target::Area)]);
    }

    /// A program being started has every open file until it runs.
    #[cfg(unix)]
    #[test]
    fn a_save_does_not_stay_locked_by_a_program_being_started() {
        let dir = fixture();
        let path = dir.path().join("reviews/review.toml");
        let held = lock(&path).unwrap();
        assert!(lock(&path).is_err());
        let _inherited = held.0.try_clone().unwrap();
        drop(held);
        assert!(lock(&path).is_ok());
    }

    #[test]
    fn competing_revisions_never_replace_another_windows_comments() {
        let dir = fixture();
        let mut first = open(dir.path()).unwrap();
        let mut other = open(dir.path()).unwrap();
        first.replace(vec![sample(Target::Pin)]).unwrap();
        assert!(other.replace(vec![sample(Target::Area)]).is_err());
        assert!(other.replace(vec![]).is_err());
        assert!(other.comments().is_empty());

        let mut other = open(dir.path()).unwrap();
        first.replace(vec![sample(Target::Text)]).unwrap();
        assert!(other.refresh_document().is_err());
        assert!(other.retry_document().is_err());
        assert!(other.replace(vec![]).is_err());
        assert_eq!(other.comments(), &[sample(Target::Pin)]);
        assert_eq!(open(dir.path()).unwrap().comments(), first.comments());
    }

    #[test]
    fn busy_writers_can_retry_without_losing_their_comments() {
        let dir = fixture();
        let mut review = open(dir.path()).unwrap();
        review.replace(vec![sample(Target::Pin)]).unwrap();
        let other = lock(review.path()).unwrap();
        let error = review.replace(vec![sample(Target::Area)]).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert_eq!(review.comments(), &[sample(Target::Pin)]);
        let doc = dir.path().join("unrelated.pdf");
        fs::write(&doc, b"unrelated").unwrap();
        let mut unrelated = Review::in_folder(&doc, 2, &dir.path().join("reviews")).unwrap();
        unrelated.replace(vec![sample(Target::Text)]).unwrap();
        drop(other);
        review.replace(vec![sample(Target::Area)]).unwrap();
        assert_eq!(open(dir.path()).unwrap().comments(), review.comments());
    }

    #[test]
    fn retry_only_writes_the_review_for_the_intended_pdf_revision() {
        let dir = fixture();
        let doc = dir.path().join("book.pdf");
        let mut review = open(dir.path()).unwrap();
        review.replace(vec![sample(Target::Pin)]).unwrap();
        let lock_file = lock(review.path()).unwrap();
        fs::write(&doc, b"saved by the app").unwrap();
        assert!(review.refresh_document().is_err());
        assert!(review.needs_retry());
        drop(lock_file);
        assert!(review.replace(vec![]).is_err());
        review.retry_document().unwrap();
        assert!(!review.needs_retry());
        assert_eq!(open(dir.path()).unwrap().comments(), review.comments());
        assert_eq!(fs::read(&doc).unwrap(), b"saved by the app");

        let saved = fs::read(review.path()).unwrap();
        let lock_file = lock(review.path()).unwrap();
        fs::write(&doc, b"reordered").unwrap();
        assert!(
            review
                .remap_document(2, vec![sample(Target::Area)])
                .is_err()
        );
        drop(lock_file);
        fs::write(&doc, b"another file").unwrap();
        assert!(review.retry_document().is_err());
        assert_eq!(fs::read(review.path()).unwrap(), saved);
        assert_eq!(review.comments(), &[sample(Target::Pin)]);
    }

    #[test]
    fn retry_accepts_only_the_exact_remap_after_rename_or_removal() {
        let dir = fixture();
        let mut review = open(dir.path()).unwrap();
        review.replace(vec![sample(Target::Pin)]).unwrap();
        for remap in [vec![sample(Target::Area)], vec![]] {
            let mut other = open(dir.path()).unwrap();
            let lock_file = lock(review.path()).unwrap();
            assert!(review.remap_document(2, remap.clone()).is_err());
            drop(lock_file);
            // Simulate the state after a successful rename but failed sync.
            other.remap_document(2, remap.clone()).unwrap();
            review.retry_document().unwrap();
            assert_eq!(review.comments(), &remap);
            assert_eq!(open(dir.path()).unwrap().comments(), &remap);
        }
    }

    #[test]
    fn concurrent_first_writes_choose_one_whole_review() {
        let dir = fixture();
        let mut a = open(dir.path()).unwrap();
        let mut b = open(dir.path()).unwrap();
        let barrier = std::sync::Barrier::new(2);
        let winner = std::thread::scope(|scope| {
            let first = scope.spawn(|| {
                barrier.wait();
                a.replace(vec![sample(Target::Pin)])
            });
            barrier.wait();
            let second = b.replace(vec![sample(Target::Area)]);
            let won = first.join().unwrap().is_ok();
            assert_ne!(won, second.is_ok());
            if won { Target::Pin } else { Target::Area }
        });
        assert_eq!(open(dir.path()).unwrap().comments(), &[sample(winner)]);
    }

    #[cfg(unix)]
    #[test]
    fn aliases_to_read_only_pdfs_share_one_private_review() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = fixture();
        let doc = dir.path().join("book.pdf");
        let alias = dir.path().join("alias.pdf");
        fs::set_permissions(&doc, fs::Permissions::from_mode(0o400)).unwrap();
        symlink(&doc, &alias).unwrap();
        let folder = dir.path().join("reviews");
        let mut review = Review::in_folder(&alias, 2, &folder).unwrap();
        review.replace(vec![sample(Target::Pin)]).unwrap();
        assert_eq!(open(dir.path()).unwrap().comments(), review.comments());
        assert_eq!(folder.metadata().unwrap().permissions().mode() & 0o077, 0);
        assert_eq!(fs::read(&doc).unwrap(), b"original");
    }

    #[test]
    fn only_explicit_refresh_moves_a_review_to_a_new_pdf_revision() {
        let dir = fixture();
        let document = dir.path().join("book.pdf");
        let mut bytes = vec![0; 64 * 1024];
        fs::write(&document, &bytes).unwrap();
        let mut review = open(dir.path()).unwrap();
        review.replace(vec![sample(Target::Pin)]).unwrap();
        let modified = fs::metadata(&document).unwrap().modified().unwrap();
        for offset in [0, bytes.len() / 2, bytes.len() - 1] {
            bytes[offset] = 1;
            fs::write(&document, &bytes).unwrap();
            File::options()
                .write(true)
                .open(&document)
                .unwrap()
                .set_modified(modified)
                .unwrap();
            assert!(open(dir.path()).is_err());
            bytes[offset] = 0;
        }
        assert!(review.replace(vec![sample(Target::Area)]).is_err());
        assert!(review.replace(vec![]).is_err());
        review.refresh_document().unwrap();
        assert_eq!(open(dir.path()).unwrap().comments(), review.comments());
        assert!(Review::in_folder(&document, 3, &dir.path().join("reviews")).is_err());
    }

    #[test]
    fn rotated_and_rectangular_lines_round_trip_exactly() {
        let dir = fixture();
        let mut review = open(dir.path()).unwrap();
        let mut text = sample(Target::Text);
        text.quads.extend([
            [1.12511, 3.0, 3.875, 3.0, 1.12511, 4.02, 3.875, 4.02],
            [1.12511, 3.0, 2.0, 2.25, 3.0, 6.0, 4.03456, 5.0],
        ]);
        review.replace(vec![text.clone()]).unwrap();
        assert_eq!(open(dir.path()).unwrap().comments(), &[text]);
        let saved = fs::read_to_string(review.path()).unwrap();
        for malformed in ["1 2 3", "1 2 3 4 5 6 7 8 9", "nan 2 3 4", "oops 2 3 4"] {
            let bad = saved.replace("1.125 2.25 5.875 9.5", malformed);
            fs::write(review.path(), bad).unwrap();
            assert!(open(dir.path()).is_err());
        }
    }

    #[test]
    fn page_edits_rebind_only_remapped_comments() {
        let dir = fixture();
        let mut review = open(dir.path()).unwrap();
        review.remap_document(3, vec![]).unwrap();
        assert!(!dir.path().join("reviews").exists());
        let mut comment = sample(Target::Text);
        comment.page = 2;
        review.replace(vec![comment.clone()]).unwrap();
        fs::write(dir.path().join("book.pdf"), b"page deleted").unwrap();
        assert!(review.remap_document(2, vec![comment.clone()]).is_err());
        comment.page = 1;
        review.remap_document(2, vec![comment.clone()]).unwrap();
        assert_eq!(open(dir.path()).unwrap().comments(), &[comment]);
    }

    #[test]
    fn invalid_input_never_replaces_a_valid_review() {
        let dir = fixture();
        let mut review = open(dir.path()).unwrap();
        let comment = sample(Target::Pin);
        review.replace(vec![comment.clone()]).unwrap();
        let mut bad = sample(Target::Text);
        bad.quads[0][3] = f32::NAN;
        assert!(review.replace(vec![bad]).is_err());
        let mut bad = sample(Target::Area);
        bad.rect.swap(0, 2);
        assert!(review.replace(vec![bad]).is_err());
        assert!(
            review
                .replace(vec![comment.clone(), comment.clone()])
                .is_err()
        );
        assert!(
            review
                .replace(vec![Comment {
                    page: 2,
                    ..comment.clone()
                }])
                .is_err()
        );
        assert!(
            review
                .replace(vec![Comment {
                    contents: "x".repeat(MAX_BYTES),
                    ..comment.clone()
                }])
                .is_err()
        );
        assert_eq!(open(dir.path()).unwrap().comments(), &[comment]);
    }

    #[test]
    fn broken_oversized_or_newer_files_are_left_alone() {
        let dir = fixture();
        let mut review = open(dir.path()).unwrap();
        review.replace(vec![sample(Target::Pin)]).unwrap();
        let text = fs::read_to_string(review.path()).unwrap();
        for bad in [
            text.replace("version = 1", "version = 2"),
            text.replace("page = 1", "page = 2"),
            "[".into(),
        ] {
            fs::write(review.path(), &bad).unwrap();
            assert!(open(dir.path()).is_err());
            assert!(review.replace(vec![sample(Target::Area)]).is_err());
            assert_eq!(fs::read_to_string(review.path()).unwrap(), bad);
        }
        File::create(review.path())
            .unwrap()
            .set_len(MAX_BYTES as u64 + 1)
            .unwrap();
        assert!(open(dir.path()).is_err());
    }
}
