//! A part read forwards in small pieces, with the decompressor's state
//! saved now and then so a later read can start in the middle.
//!
//! The window is a ring of 64 KB, so memory does not depend on the part's
//! size. A saved state is the cloned decompressor plus the 32 KB of output
//! that back-references can still reach. Starting from it gives the same
//! bytes as reading from the start, which the tests check.

use std::sync::Arc;

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

use super::read_at::{ReadAt, read_exact_at};
use super::zip::PartSpan;
use crate::{Error, Result};

const RING: usize = 1 << 16;
const WINDOW: usize = 1 << 15;
const INPUT: usize = 1 << 16;

/// Where a stream can start again.
pub(crate) struct Checkpoint {
    /// Bytes of output before this point.
    pub out: u64,
    /// Bytes of compressed input used up to this point.
    pub input: u64,
    state: Option<Box<DecompressorOxide>>,
    window: Box<[u8]>,
}

pub(crate) struct Stream {
    source: Arc<dyn ReadAt>,
    span: PartSpan,
    state: Option<Box<DecompressorOxide>>,
    ring: Box<[u8]>,
    at: usize,
    input: Vec<u8>,
    used: usize,
    /// Compressed bytes taken from the file so far.
    fetched: u64,
    /// Compressed bytes the decompressor has used.
    consumed: u64,
    out: u64,
    finished: bool,
}

fn damaged(what: &str) -> Error {
    Error::Damaged(format!("a part of the workbook is damaged: {what}"))
}

impl Stream {
    pub(crate) fn start(source: Arc<dyn ReadAt>, span: PartSpan) -> Self {
        let state = (!span.stored).then(|| Box::new(DecompressorOxide::new()));
        Self {
            source,
            span,
            state,
            ring: vec![0; RING].into_boxed_slice(),
            at: 0,
            input: Vec::new(),
            used: 0,
            fetched: 0,
            consumed: 0,
            out: 0,
            finished: false,
        }
    }

    pub(crate) fn resume(source: Arc<dyn ReadAt>, span: PartSpan, from: &Checkpoint) -> Self {
        let mut stream = Self::start(source, span);
        stream.state.clone_from(&from.state);
        let window = from.window.len().min(WINDOW);
        if let Some(target) = stream.ring.get_mut(..window) {
            target.copy_from_slice(&from.window[..window]);
        }
        stream.at = window;
        stream.fetched = from.input;
        stream.consumed = from.input;
        stream.out = from.out;
        stream
    }

    /// Bytes handed out so far.
    pub(crate) fn position(&self) -> u64 {
        self.out
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.finished
    }

    /// The state to come back to. Output up to `position()` must already have
    /// been used.
    pub(crate) fn checkpoint(&self) -> Checkpoint {
        // A stored part can be started anywhere, so it needs no window.
        let have = if self.state.is_none() {
            0
        } else {
            usize::try_from(self.out).unwrap_or(usize::MAX).min(WINDOW)
        };
        let mut window = vec![0; have];
        for (back, byte) in window.iter_mut().enumerate() {
            let from = (self.at + RING - have + back) & (RING - 1);
            *byte = self.ring.get(from).copied().unwrap_or(0);
        }
        Checkpoint {
            out: self.out,
            input: self.consumed,
            state: self.state.clone(),
            window: window.into_boxed_slice(),
        }
    }

    fn refill(&mut self) -> Result<()> {
        let left = self.span.compressed.saturating_sub(self.fetched);
        let want = usize::try_from(left).unwrap_or(usize::MAX).min(INPUT);
        self.input.clear();
        self.input.resize(want, 0);
        self.used = 0;
        if want > 0 {
            let at = self.span.start.saturating_add(self.fetched);
            read_exact_at(self.source.as_ref(), at, &mut self.input)?;
            self.fetched += want as u64;
        }
        Ok(())
    }

    /// The next piece of output, or an empty slice at the end.
    pub(crate) fn next(&mut self) -> Result<&[u8]> {
        if self.finished {
            return Ok(&[]);
        }
        if self.state.is_none() {
            return self.next_stored();
        }
        loop {
            if self.used >= self.input.len() && self.fetched < self.span.compressed {
                self.refill()?;
            }
            let more = self.fetched < self.span.compressed;
            let flags = if more {
                inflate_flags::TINFL_FLAG_HAS_MORE_INPUT
            } else {
                0
            };
            let Some(state) = self.state.as_mut() else {
                return Ok(&[]);
            };
            let input = self.input.get(self.used..).unwrap_or_default();
            let (status, taken, made) = decompress(state, input, &mut self.ring, self.at, flags);
            self.used += taken;
            self.consumed += taken as u64;
            let made_u64 = made as u64;
            if self.out.saturating_add(made_u64) > self.span.size {
                return Err(damaged("it is larger than it says"));
            }
            match status {
                TINFLStatus::Done => self.finished = true,
                TINFLStatus::NeedsMoreInput | TINFLStatus::HasMoreOutput => {}
                _ => return Err(damaged("the compressed data does not decode")),
            }
            if made > 0 || self.finished {
                let from = self.at;
                self.at = (self.at + made) & (RING - 1);
                self.out += made_u64;
                return Ok(self.ring.get(from..from + made).unwrap_or_default());
            }
            if status == TINFLStatus::NeedsMoreInput && taken == 0 && !more {
                return Err(damaged("it ends early"));
            }
        }
    }

    fn next_stored(&mut self) -> Result<&[u8]> {
        let left = self.span.compressed.saturating_sub(self.out);
        if left == 0 {
            self.finished = true;
            return Ok(&[]);
        }
        let take = usize::try_from(left).unwrap_or(usize::MAX).min(RING);
        let at = self.span.start.saturating_add(self.out);
        let target = self.ring.get_mut(..take).ok_or_else(|| damaged("size"))?;
        read_exact_at(self.source.as_ref(), at, target)?;
        self.out += take as u64;
        Ok(self.ring.get(..take).unwrap_or_default())
    }
}

/// A whole small part in one buffer.
pub(crate) fn read_whole(source: &Arc<dyn ReadAt>, span: &PartSpan) -> Result<Vec<u8>> {
    if span.stored {
        return super::read_at::read_vec(source.as_ref(), span.start, span.compressed);
    }
    let size = usize::try_from(span.size).map_err(|_| damaged("size"))?;
    let mut out = Vec::with_capacity(size.min(1 << 24));
    let mut stream = Stream::start(Arc::clone(source), span.clone());
    loop {
        let piece = stream.next()?;
        if piece.is_empty() {
            break;
        }
        out.extend_from_slice(piece);
    }
    Ok(out)
}

/// A stream with the unfinished end of the last piece kept, so that a parser
/// which works on whole elements can be offered the pieces one at a time.
pub(crate) struct Pump {
    pub(crate) stream: Stream,
    carry: Vec<u8>,
    /// Where the first byte of the carry, or of the next piece, lies in the
    /// output.
    base: u64,
    skip_to: u64,
    ended: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Progress {
    More,
    /// The parser asked to stop.
    Stopped,
    End,
}

impl Pump {
    /// Starts at the stream's position; output before `skip_to` is thrown away.
    pub(crate) fn new(stream: Stream, skip_to: u64) -> Self {
        let base = stream.position();
        Self {
            stream,
            carry: Vec::new(),
            base,
            skip_to,
            ended: false,
        }
    }

    pub(crate) fn position(&self) -> u64 {
        self.stream.position()
    }

    /// Takes the next piece and calls `parse(buffer, offset, last)`, which
    /// returns how many bytes it used, and whether to stop. What it did not
    /// use is offered again with the next piece in front of it.
    pub(crate) fn step(
        &mut self,
        mut parse: impl FnMut(&[u8], u64, bool) -> Result<(usize, bool)>,
    ) -> Result<Progress> {
        if self.ended {
            return Ok(Progress::End);
        }
        let mut chunk = self.stream.next()?;
        let last = chunk.is_empty();
        if self.carry.is_empty() && self.base < self.skip_to {
            let drop = usize::try_from(self.skip_to - self.base)
                .unwrap_or(usize::MAX)
                .min(chunk.len());
            chunk = &chunk[drop..];
            self.base += drop as u64;
        }
        let (used, stop) = if self.carry.is_empty() {
            let (used, stop) = parse(chunk, self.base, last)?;
            let used = used.min(chunk.len());
            self.carry.extend_from_slice(&chunk[used..]);
            self.base += used as u64;
            (used, stop)
        } else {
            self.carry.extend_from_slice(chunk);
            let (used, stop) = parse(&self.carry, self.base, last)?;
            let used = used.min(self.carry.len());
            self.carry.drain(..used);
            self.base += used as u64;
            (used, stop)
        };
        let _ = used;
        if stop {
            return Ok(Progress::Stopped);
        }
        if last {
            self.ended = true;
            return Ok(Progress::End);
        }
        Ok(Progress::More)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::excel::testing::{Bytes, Part, zip};
    use crate::excel::zip::Archive;

    fn sample(size: usize) -> Vec<u8> {
        let mut seed = 7u64;
        let mut out = Vec::with_capacity(size + 100);
        let mut row = 0u64;
        while out.len() < size {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            row += 1;
            let text = format!(
                "<row r=\"{row}\"><c r=\"A{row}\"><v>{}</v></c><c t=\"s\"><v>{}</v></c></row>",
                seed >> 40,
                (seed >> 20) & 0xFFFF
            );
            out.extend_from_slice(text.as_bytes());
            // Some stretches that do not compress, to get stored blocks and
            // long distances both.
            if row.is_multiple_of(997) {
                out.extend((0..3000).map(|n| (seed >> (n % 56)) as u8 | 0x80));
            }
        }
        out
    }

    fn open(data: &[u8], deflate: bool) -> (Arc<dyn ReadAt>, PartSpan) {
        let archive = Archive::open(Arc::new(Bytes(zip(
            &[Part {
                name: "a",
                data,
                deflate,
            }],
            false,
        ))))
        .unwrap();
        let span = archive.span(0).unwrap();
        (archive.source.clone(), span)
    }

    fn drain(stream: &mut Stream, out: &mut Vec<u8>) {
        loop {
            let piece = stream.next().unwrap();
            if piece.is_empty() {
                break;
            }
            out.extend_from_slice(piece);
        }
    }

    #[test]
    fn restarting_from_a_saved_state_gives_the_same_bytes() {
        let data = sample(6 << 20);
        let (source, span) = open(&data, true);
        assert!(span.compressed < span.size, "the sample must compress");
        let mut stream = Stream::start(Arc::clone(&source), span.clone());
        let mut seen = Vec::new();
        let mut saved = Vec::new();
        let mut next = 300_000u64;
        loop {
            if stream.position() >= next {
                saved.push(stream.checkpoint());
                next = stream.position() + 411_111;
            }
            let piece = stream.next().unwrap();
            if piece.is_empty() {
                break;
            }
            seen.extend_from_slice(piece);
        }
        assert_eq!(seen, data);
        assert!(saved.len() > 10);
        for point in &saved {
            let mut again = Stream::resume(Arc::clone(&source), span.clone(), point);
            let mut rest = Vec::new();
            drain(&mut again, &mut rest);
            assert_eq!(rest.len(), data.len() - point.out as usize);
            assert!(
                rest == data[point.out as usize..],
                "differs from {}",
                point.out
            );
        }
    }

    #[test]
    fn stored_parts_restart_anywhere() {
        let data = sample(300_000);
        let (source, span) = open(&data, false);
        let mut stream = Stream::start(Arc::clone(&source), span.clone());
        let mut first = Vec::new();
        while stream.position() < 100_000 {
            first.extend_from_slice(stream.next().unwrap());
        }
        let point = stream.checkpoint();
        let mut rest = Vec::new();
        drain(&mut Stream::resume(source, span, &point), &mut rest);
        assert_eq!(rest, data[point.out as usize..]);
    }

    #[test]
    fn a_cut_stream_is_an_error() {
        let data = sample(200_000);
        let (source, mut span) = open(&data, true);
        span.compressed /= 2;
        let mut stream = Stream::start(source, span);
        let failure = loop {
            match stream.next() {
                Ok([]) => break None,
                Ok(_) => {}
                Err(error) => break Some(error),
            }
        };
        assert!(failure.is_some());
    }

    #[test]
    fn output_past_the_stated_size_is_an_error() {
        let data = sample(200_000);
        let (source, mut span) = open(&data, true);
        span.size = 1000;
        let mut stream = Stream::start(source, span);
        let mut result = Ok(());
        while result.is_ok() {
            result = stream.next().map(|piece| assert!(!piece.is_empty()));
        }
        assert!(result.is_err());
    }
}
