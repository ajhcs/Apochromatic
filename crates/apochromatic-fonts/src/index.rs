//! The list of installed faces: found by scanning the font folders, kept in
//! a file between runs, and valid for as long as the folders are unchanged.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;

use crate::info::{Entry, entries_for};
use crate::map_file;
use crate::subst::Kind;

const MAGIC: &str = "Apochromatic font index 2";
const MAX_DEPTH: usize = 8;
const MAX_FILES: usize = 100_000;
const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "ttc", "otc"];

/// Folders that hold fonts on this machine. Missing ones are listed too, so
/// that a folder appearing later invalidates the index.
pub(crate) fn font_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    if cfg!(windows) {
        if let Some(windir) = var("WINDIR").or_else(|| var("SystemRoot")) {
            roots.push(windir.join("Fonts"));
        }
        if let Some(local) = var("LOCALAPPDATA") {
            roots.push(local.join("Microsoft/Windows/Fonts"));
            roots.push(local.join("Microsoft/FontCache/4/CloudFonts"));
        }
    } else if cfg!(target_os = "macos") {
        roots.push("/System/Library/Fonts".into());
        roots.push("/Library/Fonts".into());
        if let Some(home) = var("HOME") {
            roots.push(home.join("Library/Fonts"));
        }
    } else {
        roots.push("/usr/share/fonts".into());
        roots.push("/usr/local/share/fonts".into());
        if let Some(home) = var("HOME") {
            roots.push(home.join(".local/share/fonts"));
            roots.push(home.join(".fonts"));
        }
        if let Some(dirs) = var("XDG_DATA_DIRS") {
            for dir in std::env::split_paths(&dirs) {
                roots.push(dir.join("fonts"));
            }
        }
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    roots.retain(|root| {
        let fresh = !seen.contains(root);
        seen.push(root.clone());
        fresh
    });
    roots
}

fn mtime(path: &Path) -> u128 {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_nanos())
}

/// A path the index file can hold on one line.
fn storable(path: &Path) -> Option<&str> {
    path.to_str()
        .filter(|text| !text.contains(['\t', '\n', '\r']))
}

/// Every installed face, and how to find one by name.
#[derive(Default)]
pub(crate) struct Index {
    pub entries: Vec<Entry>,
    by_key: HashMap<String, Vec<u32>>,
    by_postscript: HashMap<String, u32>,
    roots: Vec<(PathBuf, u128)>,
    dirs: Vec<(PathBuf, u128)>,
}

struct Scan {
    files: Vec<PathBuf>,
    dirs: Vec<(PathBuf, u128)>,
}

fn walk(dir: &Path, depth: usize, scan: &mut Scan) {
    scan.dirs.push((dir.to_path_buf(), mtime(dir)));
    let Ok(read) = fs::read_dir(dir) else { return };
    let mut children: Vec<_> = read.flatten().collect();
    children.sort_by_key(|child| child.file_name());
    for child in children {
        if scan.files.len() >= MAX_FILES {
            return;
        }
        let path = child.path();
        let Ok(kind) = child.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, depth + 1, scan);
            }
        } else if is_font_file(&path)
            && (kind.is_file() || fs::metadata(&path).is_ok_and(|m| m.is_file()))
        {
            scan.files.push(path);
        }
    }
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            FONT_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
        && storable(path).is_some()
}

fn read_file(path: &Path) -> Vec<Entry> {
    match map_file(path) {
        Ok(map) => entries_for(path, &map),
        Err(_) => Vec::new(),
    }
}

impl Index {
    /// Reads the font files in `roots`, a few at a time.
    pub(crate) fn build(roots: &[PathBuf]) -> Index {
        let mut scan = Scan {
            files: Vec::new(),
            dirs: Vec::new(),
        };
        for root in roots {
            walk(root, 0, &mut scan);
        }
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
        let next = AtomicUsize::new(0);
        let mut found: Vec<(usize, Vec<Entry>)> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        let mut mine = Vec::new();
                        loop {
                            let at = next.fetch_add(1, Ordering::Relaxed);
                            let Some(path) = scan.files.get(at) else {
                                break;
                            };
                            mine.push((at, read_file(path)));
                        }
                        mine
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap_or_default())
                .collect()
        });
        found.sort_by_key(|(at, _)| *at);
        let entries = found.into_iter().flat_map(|(_, entries)| entries).collect();
        let roots = roots
            .iter()
            .map(|root| (root.clone(), mtime(root)))
            .collect();
        Index::assemble(entries, roots, scan.dirs)
    }

    fn assemble(
        entries: Vec<Entry>,
        roots: Vec<(PathBuf, u128)>,
        dirs: Vec<(PathBuf, u128)>,
    ) -> Index {
        let mut by_key: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_postscript = HashMap::new();
        for (at, entry) in entries.iter().enumerate() {
            let at = at as u32;
            for key in &entry.keys {
                by_key.entry(key.clone()).or_default().push(at);
            }
            let key = crate::names::normalize(&entry.postscript);
            if !key.is_empty() {
                by_postscript.entry(key).or_insert(at);
            }
        }
        Index {
            entries,
            by_key,
            by_postscript,
            roots,
            dirs,
        }
    }

    /// Faces with this family or full name. `key` is normalized.
    pub(crate) fn with_key(&self, key: &str) -> &[u32] {
        self.by_key.get(key).map_or(&[], Vec::as_slice)
    }

    /// The face with this PostScript name. `key` is normalized.
    pub(crate) fn with_postscript(&self, key: &str) -> Option<u32> {
        self.by_postscript.get(key).copied()
    }

    /// The first face of this kind, a plain one before a styled one.
    pub(crate) fn first_of(&self, kind: Kind) -> Option<u32> {
        let mut best: Option<(u32, u32)> = None;
        for (at, entry) in self.entries.iter().enumerate() {
            if entry.kind != kind {
                continue;
            }
            let cost = u32::from(entry.weight.abs_diff(400)) + if entry.italic { 1000 } else { 0 };
            if best.is_none_or(|(_, lowest)| cost < lowest) {
                best = Some((at as u32, cost));
            }
        }
        best.map(|(at, _)| at)
    }

    /// The saved index when it still matches the folders, else a new one,
    /// which is saved for next time.
    pub(crate) fn load_or_build(cache: Option<&Path>, roots: &[PathBuf]) -> Index {
        if let Some(path) = cache
            && let Some(index) = Index::load(path, roots)
        {
            return index;
        }
        let index = Index::build(roots);
        if let Some(path) = cache {
            index.save(path);
        }
        index
    }

    fn load(cache: &Path, roots: &[PathBuf]) -> Option<Index> {
        let text = fs::read_to_string(cache).ok()?;
        let index = Index::parse(&text)?;
        let same_roots = index.roots.len() == roots.len()
            && index
                .roots
                .iter()
                .zip(roots)
                .all(|((saved, _), now)| saved == now);
        (same_roots && unchanged(&index.roots) && unchanged(&index.dirs)).then_some(index)
    }

    fn parse(text: &str) -> Option<Index> {
        let mut lines = text.lines();
        if lines.next()? != MAGIC {
            return None;
        }
        let (mut roots, mut dirs, mut entries) = (Vec::new(), Vec::new(), Vec::new());
        let mut expected = None;
        for line in lines {
            let mut fields = line.split('\t');
            match fields.next()? {
                tag @ ("root" | "dir") => {
                    let time = fields.next()?.parse().ok()?;
                    let path = PathBuf::from(fields.next()?);
                    if tag == "root" {
                        roots.push((path, time));
                    } else {
                        dirs.push((path, time));
                    }
                }
                "face" => entries.push(parse_face(&mut fields)?),
                "end" => {
                    expected = Some(fields.next()?.parse::<usize>().ok()?);
                    break;
                }
                _ => return None,
            }
        }
        (expected? == entries.len()).then(|| Index::assemble(entries, roots, dirs))
    }

    fn render(&self) -> String {
        let mut out = String::with_capacity(64 * 1024);
        out.push_str(MAGIC);
        out.push('\n');
        for (path, time) in &self.roots {
            if let Some(path) = storable(path) {
                out.push_str(&format!("root\t{time}\t{path}\n"));
            }
        }
        for (path, time) in &self.dirs {
            if let Some(path) = storable(path) {
                out.push_str(&format!("dir\t{time}\t{path}\n"));
            }
        }
        for entry in &self.entries {
            let Some(path) = storable(&entry.path) else {
                continue;
            };
            out.push_str(&format!(
                "face\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                entry.index,
                entry.weight,
                u8::from(entry.italic),
                entry.kind.code(),
                u8::from(entry.symbol),
                entry
                    .blocks
                    .iter()
                    .map(|word| format!("{word:x}"))
                    .collect::<Vec<_>>()
                    .join(","),
                entry.family,
                entry.postscript,
                path,
                entry.keys.join("\t"),
            ));
        }
        out.push_str(&format!("end\t{}\n", self.entries.len()));
        out
    }

    /// Writes the index so that a reader sees all of it or none of it.
    fn save(&self, path: &Path) {
        let Some(name) = path.file_name() else { return };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut temporary = name.to_os_string();
        temporary.push(format!(".{}.tmp", std::process::id()));
        let temporary = path.with_file_name(temporary);
        let written =
            fs::write(&temporary, self.render()).and_then(|()| fs::rename(&temporary, path));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
    }
}

/// Whether every folder still has the modification time it had. Asking the
/// disk for forty of them one at a time is slow on Windows, so a few threads
/// share it.
fn unchanged(folders: &[(PathBuf, u128)]) -> bool {
    let same = |(path, saved): &(PathBuf, u128)| mtime(path) == *saved;
    if folders.len() < 8 {
        return folders.iter().all(same);
    }
    let chunk = folders.len().div_ceil(4);
    std::thread::scope(|scope| {
        let workers: Vec<_> = folders
            .chunks(chunk)
            .map(|part| scope.spawn(move || part.iter().all(same)))
            .collect();
        workers
            .into_iter()
            .all(|worker| worker.join().unwrap_or(false))
    })
}

fn parse_face<'a>(fields: &mut impl Iterator<Item = &'a str>) -> Option<Entry> {
    let index = fields.next()?.parse().ok()?;
    let weight = fields.next()?.parse().ok()?;
    let italic = fields.next()? == "1";
    let kind = Kind::from_code(fields.next()?.parse().ok()?)?;
    let symbol = fields.next()? == "1";
    let blocks = fields
        .next()?
        .split(',')
        .filter(|word| !word.is_empty())
        .map(|word| u64::from_str_radix(word, 16).ok())
        .collect::<Option<Vec<u64>>>()?;
    let family = fields.next()?.to_string();
    let postscript = fields.next()?.to_string();
    let path = PathBuf::from(fields.next()?);
    let keys: Vec<String> = fields.map(str::to_string).collect();
    (!keys.is_empty()).then_some(Entry {
        path,
        index,
        family,
        postscript,
        keys,
        weight,
        italic,
        kind,
        symbol,
        blocks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROBOTO: &[u8] = include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlex.ttf");

    fn folder_with_font() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let fonts = dir.path().join("fonts");
        fs::create_dir_all(fonts.join("nested")).unwrap();
        fs::write(fonts.join("nested/one.ttf"), ROBOTO).unwrap();
        fs::write(fonts.join("notes.txt"), b"not a font").unwrap();
        fs::write(fonts.join("broken.otf"), b"nonsense").unwrap();
        (dir, fonts)
    }

    #[test]
    fn scan_finds_faces_in_subfolders_and_skips_junk() {
        let (_dir, fonts) = folder_with_font();
        let index = Index::build(std::slice::from_ref(&fonts));
        assert_eq!(index.entries.len(), 1);
        assert!(!index.with_key("robotoflex").is_empty());
    }

    #[test]
    fn saved_index_is_reused_until_a_folder_changes() {
        let (dir, fonts) = folder_with_font();
        let cache = dir.path().join("cache/index.txt");
        let roots = vec![fonts.clone()];
        let first = Index::load_or_build(Some(&cache), &roots);
        assert!(cache.exists());
        let loaded = Index::load(&cache, &roots).expect("fresh cache loads");
        assert_eq!(loaded.entries, first.entries);
        assert_eq!(loaded.entries.len(), 1);
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::write(fonts.join("nested/two.ttf"), ROBOTO).unwrap();
        assert!(
            Index::load(&cache, &roots).is_none(),
            "stale cache is refused"
        );
        let rebuilt = Index::load_or_build(Some(&cache), &roots);
        assert_eq!(rebuilt.entries.len(), 2);
    }

    #[test]
    fn damaged_cache_is_rebuilt() {
        let (dir, fonts) = folder_with_font();
        let cache = dir.path().join("index.txt");
        let roots = vec![fonts];
        Index::load_or_build(Some(&cache), &roots);
        let text = fs::read_to_string(&cache).unwrap();
        for damaged in [
            text[..text.len() / 2].to_string(),
            text.replace("face\t", "face\tx"),
            String::new(),
            text.replace(MAGIC, "other"),
        ] {
            fs::write(&cache, damaged).unwrap();
            assert!(Index::load(&cache, &roots).is_none());
            assert_eq!(Index::load_or_build(Some(&cache), &roots).entries.len(), 1);
            assert!(Index::load(&cache, &roots).is_some(), "rebuild repaired it");
        }
        fs::write(&cache, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(Index::load_or_build(Some(&cache), &roots).entries.len(), 1);
    }

    #[test]
    fn new_root_invalidates_the_cache() {
        let (dir, fonts) = folder_with_font();
        let cache = dir.path().join("index.txt");
        Index::load_or_build(Some(&cache), std::slice::from_ref(&fonts));
        let more = vec![fonts, dir.path().join("elsewhere")];
        assert!(Index::load(&cache, &more).is_none());
    }
}
