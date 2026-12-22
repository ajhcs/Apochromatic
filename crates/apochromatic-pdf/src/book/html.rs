//! A web page from the disk. Its scripts are not run, nothing is fetched,
//! and of the files beside it only pictures in its own folder are read.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::markup::{AT, Place, Target, head};
use super::tokens::{Token, Tokens, decode, find_no_case, tidy};
use super::{About, Entry, Result, Shelf, charset, invalid, open_when, outside, pack};
use crate::engine::{Document, Error};

/// A page longer than this is a log or data, and better read as text.
const MAX_PAGE: u64 = 64 << 20;
const MAX_PICTURE: u64 = 64 << 20;
const MAX_HEADINGS: usize = 10_000;

/// Opens `path` as a web page, or returns `None` when it is not named one.
pub(crate) fn open_html(
    path: &Path,
    head: &[u8],
) -> crate::engine::Result<Option<Box<dyn Document>>> {
    let named = path.extension().is_some_and(|extension| {
        ["html", "htm", "xhtml"]
            .iter()
            .any(|name| extension.eq_ignore_ascii_case(name))
    });
    let wide = head.starts_with(b"\xff\xfe") || head.starts_with(b"\xfe\xff");
    if !named || (head.contains(&0) && !wide) {
        return Ok(None);
    }
    let failed = |error: std::io::Error| Error::Open(error.to_string());
    if std::fs::metadata(path).map_err(failed)?.len() > MAX_PAGE {
        return Err(Error::Open("the page is too long".into()));
    }
    let bytes = std::fs::read(path).map_err(failed)?;
    let folder = path
        .canonicalize()
        .ok()
        .and_then(|path| path.parent().map(Path::to_owned));
    // A page that is all script would show as empty paper.
    open_when(|| take_apart(&bytes, folder), |book| !book.is_blank()).map(Some)
}

struct Page {
    text: Rc<str>,
    folder: Option<PathBuf>,
}

pub(super) fn take_apart(bytes: &[u8], folder: Option<PathBuf>) -> Result<(Box<dyn Shelf>, About)> {
    if charset::is_foreign(bytes) {
        return Err(invalid("the page is in an encoding that is not read"));
    }
    let (text, contents) = with_contents(charset::decode(bytes));
    let text: Rc<str> = text.into();
    let mut about = About {
        format: "HTML",
        contents,
        ..About::default()
    };
    about.properties.title = head(&text).title;
    Ok((Box::new(Page { text, folder }), about))
}

/// Makes a table of contents of the headings, and marks where each is.
fn with_contents(text: String) -> (String, Vec<Entry>) {
    // The start of each heading, its level and its words.
    let mut headings: Vec<(usize, u8, String)> = Vec::new();
    let mut inside = false;
    let mut tokens = Tokens::new(&text, 0);
    loop {
        let before = tokens.at;
        let Some(token) = tokens.next() else { break };
        match token {
            Token::Start { name, closed, .. } => {
                let level = match name.as_bytes() {
                    [b'h' | b'H', level @ b'1'..=b'3'] => *level,
                    _ => {
                        let raw = ["script", "style"]
                            .iter()
                            .any(|raw| name.eq_ignore_ascii_case(raw));
                        if raw && !closed {
                            let end = find_no_case(&text[tokens.at..], &format!("</{name}"));
                            tokens.at += end.unwrap_or(0);
                        }
                        continue;
                    }
                };
                if headings.len() >= MAX_HEADINGS {
                    break;
                }
                headings.push((before, level, String::new()));
                inside = true;
            }
            Token::End(name) if matches!(name.as_bytes(), [b'h' | b'H', b'1'..=b'6']) => {
                inside = false;
            }
            Token::Text(words) if inside => {
                if let Some((_, _, title)) = headings.last_mut()
                    && title.len() < 300
                {
                    title.push_str(words);
                    title.push(' ');
                }
            }
            _ => {}
        }
    }
    for (_, _, title) in &mut headings {
        *title = tidy(&decode(title)).chars().take(200).collect();
    }
    headings.retain(|(_, _, title)| !title.is_empty());
    // A page with only its title at the top needs no contents.
    if headings.len() < 2 {
        return (text, Vec::new());
    }
    let mut marked = String::with_capacity(text.len() + headings.len() * 28);
    let mut done = 0;
    for (index, (at, ..)) in headings.iter().enumerate() {
        marked.push_str(&text[done..*at]);
        marked.push_str(&format!("<{AT} n=\"apo-h{index}\"/>"));
        done = *at;
    }
    marked.push_str(&text[done..]);
    (marked, nested(&headings, &mut 0, 0))
}

/// The headings from `next` on that are below `above`.
fn nested(headings: &[(usize, u8, String)], next: &mut usize, above: u8) -> Vec<Entry> {
    let mut entries = Vec::new();
    while let Some((_, level, title)) = headings.get(*next) {
        if *level <= above {
            break;
        }
        let place = Place {
            part: 0,
            id: Some(format!("apo-h{next}").into()),
        };
        *next += 1;
        entries.push(Entry {
            title: title.clone(),
            place: Some(place),
            children: nested(headings, next, *level),
        });
    }
    entries
}

impl Shelf for Page {
    fn parts(&self) -> usize {
        1
    }

    fn text(&self, _part: usize) -> Rc<str> {
        Rc::clone(&self.text)
    }

    fn resource(&self, _base: &str, address: &str) -> Option<(String, Rc<[u8]>)> {
        let folder = self.folder.as_ref()?;
        if address.starts_with('/') {
            return None;
        }
        let name = pack::join("", address)?;
        // Links on the disk are followed first, so none leads out of the
        // folder, and a device is not taken for a file.
        let path = folder.join(&name).canonicalize().ok()?;
        if !path.starts_with(folder) {
            return None;
        }
        let known = path.metadata().ok()?;
        if !known.is_file() || known.len() > MAX_PICTURE {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        pack::picture_kind(&bytes)?;
        Some((name, bytes.into()))
    }

    fn target(&self, _part: usize, address: &str) -> Option<Target> {
        let Some(id) = address.trim().strip_prefix('#') else {
            return outside(address);
        };
        let id = pack::percent_decode(id);
        Some(Target::Place(Place {
            part: 0,
            id: (!id.is_empty() && id != "top").then(|| id.into()),
        }))
    }
}
