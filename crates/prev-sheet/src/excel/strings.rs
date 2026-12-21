//! Shared strings: one buffer of text and one list of ends. The part is read
//! only as far as the cells on screen need, and the rest in the background.
//!
//! Bounds, because the part is untrusted and its text stays in memory: a
//! string is cut at 32,767 characters (Excel's own limit), the text at 512 MB
//! in all, and the list at 20 million strings. What lies beyond is read as
//! empty strings, and `truncated` says so.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

use super::inflate::{Progress, Pump, Stream};
use super::read_at::ReadAt;
use super::scan::inline_text;
use super::xml::{self, Next, attr, parse_u64};
use super::zip::PartSpan;
use crate::{Cancel, Error, Result};

const MAX_STRING: usize = 32_767;
const MAX_TEXT: usize = 512 << 20;
const MAX_STRINGS: usize = 20_000_000;
const MAX_PENDING: usize = 64 << 20;
/// Output read per turn of the loader, in the background and for a reader that
/// waits for a string. Small, because a reader that needs a string already
/// loaded must not wait long behind a turn that is running.
const STEP: u64 = 128 << 10;

#[derive(Default)]
struct Data {
    text: String,
    /// End of each string in `text`.
    ends: Vec<u32>,
    done: bool,
    truncated: bool,
    error: Option<String>,
}

struct Loader {
    pump: Pump,
    text: String,
    ends: Vec<u32>,
    /// Strings seen, including those dropped past the bounds.
    seen: usize,
    kept_text: usize,
    truncated: bool,
}

pub(crate) struct SharedStrings {
    data: RwLock<Data>,
    loader: Mutex<Option<Loader>>,
    background: AtomicBool,
}

impl SharedStrings {
    pub(crate) fn new(source: Arc<dyn ReadAt>, span: PartSpan) -> Self {
        let pump = Pump::new(Stream::start(source, span), 0);
        Self {
            data: RwLock::default(),
            loader: Mutex::new(Some(Loader {
                pump,
                text: String::new(),
                ends: Vec::new(),
                seen: 0,
                kept_text: 0,
                truncated: false,
            })),
            background: AtomicBool::new(false),
        }
    }

    /// For a part that cannot be read: every lookup then fails with this.
    pub(crate) fn failed(message: String) -> Self {
        Self {
            data: RwLock::new(Data {
                done: true,
                error: Some(message),
                ..Data::default()
            }),
            loader: Mutex::new(None),
            background: AtomicBool::new(false),
        }
    }

    /// For workbooks without a shared strings part.
    pub(crate) fn none() -> Self {
        Self {
            data: RwLock::new(Data {
                done: true,
                ..Data::default()
            }),
            loader: Mutex::new(None),
            background: AtomicBool::new(false),
        }
    }

    /// Reads the rest on a thread of its own, once. The thread ends when the
    /// last owner lets go, or when it is done.
    pub(crate) fn read_on(this: &Arc<Self>) {
        if this.background.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak: Weak<Self> = Arc::downgrade(this);
        let _ = std::thread::Builder::new()
            .name("sheet-strings".into())
            .spawn(move || {
                while let Some(strings) = weak.upgrade() {
                    if strings.advance(STEP).is_none_or(|done| done) {
                        break;
                    }
                    drop(strings);
                    std::thread::yield_now();
                }
            });
    }

    /// Reads one more step. Returns whether the part is finished; `None` when
    /// there is nothing to do.
    fn advance(&self, budget: u64) -> Option<bool> {
        let mut guard = self.loader.lock().ok()?;
        let loader = guard.as_mut()?;
        let start = loader.pump.position();
        let mut failure = None;
        let mut finished = false;
        while loader.pump.position() - start < budget {
            let progress = {
                let Loader {
                    pump,
                    text,
                    ends,
                    seen,
                    kept_text,
                    truncated,
                } = &mut *loader;
                pump.step(|buf, _, last| parse(buf, last, text, ends, seen, kept_text, truncated))
            };
            match progress {
                Ok(Progress::More) => {}
                Ok(_) => {
                    finished = true;
                    break;
                }
                Err(error) => {
                    failure = Some(error.to_string());
                    finished = true;
                    break;
                }
            }
        }
        if let Ok(mut data) = self.data.write() {
            let base = data.text.len() as u32;
            data.text.push_str(&loader.text);
            data.ends.extend(loader.ends.iter().map(|end| end + base));
            data.truncated |= loader.truncated;
            if finished {
                data.done = true;
                data.error = failure;
            }
        }
        loader.text.clear();
        loader.ends.clear();
        if finished {
            *guard = None;
        }
        Some(finished)
    }

    /// Appends string `id` to `out`. Waits for the loader to reach it, reading
    /// it itself if need be. `false` when there is no such string.
    pub(crate) fn get(&self, id: u32, cancel: &Cancel, out: &mut String) -> Result<bool> {
        let id = id as usize;
        loop {
            {
                let data = self.data.read().map_err(|_| poisoned())?;
                if id < data.ends.len() {
                    let start = if id == 0 {
                        0
                    } else {
                        data.ends[id - 1] as usize
                    };
                    out.push_str(
                        data.text
                            .get(start..data.ends[id] as usize)
                            .unwrap_or_default(),
                    );
                    return Ok(true);
                }
                if data.done {
                    return match &data.error {
                        Some(message) => Err(Error::Damaged(message.clone())),
                        None => Ok(false),
                    };
                }
            }
            cancel.check()?;
            // Another thread may hold the loader; then this one waits for it
            // and looks again.
            if self.advance(STEP).is_none() && !self.data.read().map_err(|_| poisoned())?.done {
                return Err(poisoned());
            }
        }
    }

    /// Reads to the end.
    pub(crate) fn complete(&self, cancel: &Cancel) -> Result<()> {
        loop {
            {
                let data = self.data.read().map_err(|_| poisoned())?;
                if data.done {
                    return match &data.error {
                        Some(message) => Err(Error::Damaged(message.clone())),
                        None => Ok(()),
                    };
                }
            }
            cancel.check()?;
            self.advance(STEP);
        }
    }

    pub(crate) fn truncated(&self) -> bool {
        self.data.read().is_ok_and(|data| data.truncated)
    }

    /// Calls `test` with every string and returns a bit for each that passed.
    /// Reads the whole part first.
    pub(crate) fn matching(
        &self,
        cancel: &Cancel,
        mut test: impl FnMut(&str) -> bool,
    ) -> Result<Vec<u64>> {
        self.complete(cancel)?;
        let data = self.data.read().map_err(|_| poisoned())?;
        let mut bits = vec![0u64; data.ends.len().div_ceil(64)];
        let mut start = 0usize;
        for (id, end) in data.ends.iter().enumerate() {
            let end = *end as usize;
            if id % 4096 == 0 {
                cancel.check()?;
            }
            if test(data.text.get(start..end).unwrap_or_default()) {
                bits[id / 64] |= 1 << (id % 64);
            }
            start = end;
        }
        Ok(bits)
    }
}

fn poisoned() -> Error {
    Error::Damaged("the shared strings could not be read".into())
}

/// Cuts the strings out of whatever whole `<si>` elements `buf` holds.
fn parse(
    buf: &[u8],
    last: bool,
    text: &mut String,
    ends: &mut Vec<u32>,
    seen: &mut usize,
    kept_text: &mut usize,
    truncated: &mut bool,
) -> Result<(usize, bool)> {
    let mut at = 0usize;
    let mut reserved = false;
    loop {
        let tag = match xml::next_tag(buf, at) {
            Next::Tag(tag) => tag,
            Next::Incomplete(start) => {
                if last {
                    return Ok((buf.len(), false));
                }
                return wait(buf, start);
            }
            Next::End => return Ok((buf.len(), false)),
        };
        at = tag.end;
        if tag.close {
            continue;
        }
        match tag.name {
            b"sst" if !reserved => {
                reserved = true;
                if let Some(count) = attr(tag.attrs, b"uniqueCount").and_then(parse_u64) {
                    ends.reserve(usize::try_from(count).unwrap_or(0).min(1 << 20));
                }
            }
            b"si" => {
                if let Some((plain, after)) = plain_string(buf, tag.end) {
                    at = after;
                    push_plain(plain, text, ends, seen, kept_text, truncated);
                    continue;
                }
                let (inner, after) = if tag.empty {
                    (&[][..], tag.end)
                } else {
                    let Some(close) = find_si_close(buf, tag.end) else {
                        if last {
                            return Err(Error::Damaged(
                                "the shared strings end inside a string".into(),
                            ));
                        }
                        return wait(buf, tag.start);
                    };
                    (buf.get(tag.end..close.0).unwrap_or_default(), close.1)
                };
                at = after;
                push_string(inner, text, ends, seen, kept_text, truncated);
            }
            _ => {}
        }
    }
}

/// `<si><t>text</t></si>`, nearly all of them: the text and where the element
/// ends, found with one search.
fn plain_string(buf: &[u8], from: usize) -> Option<(&[u8], usize)> {
    let rest = buf.get(from..)?;
    let body = rest
        .strip_prefix(b"<t>")
        .or_else(|| rest.strip_prefix(b"<t xml:space=\"preserve\">"))?;
    let skipped = rest.len() - body.len();
    let stop = memchr::memchr(b'<', body)?;
    body.get(stop..)?
        .starts_with(b"</t></si>")
        .then(|| (&body[..stop], from + skipped + stop + 9))
}

fn wait(buf: &[u8], from: usize) -> Result<(usize, bool)> {
    if buf.len() - from > MAX_PENDING {
        return Err(Error::Damaged("a shared string is too large".into()));
    }
    Ok((from, false))
}

/// Where the `</si>` begins and ends. Text inside cannot hold a `<`, so the
/// first closing `si` is the right one.
fn find_si_close(buf: &[u8], from: usize) -> Option<(usize, usize)> {
    let mut at = from;
    while let Next::Tag(tag) = xml::next_tag(buf, at) {
        if tag.close && tag.name == b"si" {
            return Some((tag.start, tag.end));
        }
        at = tag.end;
    }
    None
}

fn push_plain(
    raw: &[u8],
    text: &mut String,
    ends: &mut Vec<u32>,
    seen: &mut usize,
    kept_text: &mut usize,
    truncated: &mut bool,
) {
    *seen += 1;
    if *seen > MAX_STRINGS {
        *truncated = true;
        return;
    }
    let start = text.len();
    if *kept_text < MAX_TEXT {
        xml::unescape_into(raw, text);
        limit_string(text, start);
        *kept_text += text.len() - start;
    } else {
        *truncated = true;
    }
    ends.push(u32::try_from(text.len()).unwrap_or(u32::MAX));
}

fn limit_string(text: &mut String, start: usize) {
    if text.len() - start > MAX_STRING {
        let cut = cut_point(&text[start..], MAX_STRING);
        text.truncate(start + cut);
    }
}

fn push_string(
    inner: &[u8],
    text: &mut String,
    ends: &mut Vec<u32>,
    seen: &mut usize,
    kept_text: &mut usize,
    truncated: &mut bool,
) {
    *seen += 1;
    if *seen > MAX_STRINGS {
        *truncated = true;
        return;
    }
    let start = text.len();
    if *kept_text < MAX_TEXT {
        inline_text(inner, text);
        limit_string(text, start);
        *kept_text += text.len() - start;
    } else {
        *truncated = true;
    }
    ends.push(u32::try_from(text.len()).unwrap_or(u32::MAX));
}

/// Byte length of the first `limit` characters.
fn cut_point(text: &str, limit: usize) -> usize {
    text.char_indices()
        .nth(limit)
        .map_or(text.len(), |(at, _)| at)
}
