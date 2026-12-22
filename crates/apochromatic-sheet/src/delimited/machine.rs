//! The rules for where rows end, as one small state machine that both the
//! scan of the whole file and the reading of a few rows follow.
//!
//! Positions are counted in units: bytes, or for UTF-16 two-byte units, from
//! the start of the data. Only the separator, quote, LF and CR matter here, and
//! they are one unit each in every encoding.
//!
//! The rules:
//! - A quote opens a quoted field only at the start of a field, that is at
//!   the start of a row, after a separator, or right after a quote that closed
//!   one (so `""` inside quotes is a quote). Anywhere else a quote is text.
//! - LF, CR, and CR LF each end a row, except inside a quoted field.
//! - After the closing quote, whatever comes before the next separator or row
//!   end is text of the same field.
//! - A quoted field is never taken to run on without a quote for more than
//!   `cap` units: a quote that finds no other quote within `cap` units is text,
//!   and the scan goes on right after it. Without this one stray quote would
//!   turn the rest of a big file into a single field.

use memchr::{memchr, memchr3};

pub(super) const QUOTE: u8 = b'"';
pub(super) const LF: u8 = b'\n';
pub(super) const CR: u8 = b'\r';

/// Where in a field the scan is. A closing quote leaves the scan at `Start`
/// too, because a quote right after it opens the field again, which is what
/// makes `""` work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum State {
    #[default]
    Start,
    Text,
    Quoted,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Machine {
    pub state: State,
    /// Where the next unit to look at is.
    pub pos: u64,
    /// Where the quote that opened the current quoted field is, when it is
    /// known to the machine (it is not for one begun before the data given).
    pub open: Option<u64>,
    /// The unit before `pos`.
    pub prev: u8,
    /// Where a quoted field of unknown start was first closed.
    pub exit: Option<u64>,
}

impl Machine {
    pub fn new(state: State, pos: u64, prev: u8) -> Self {
        Self {
            state,
            pos,
            open: None,
            prev,
            exit: None,
        }
    }

    fn give_up(&mut self, open: u64) {
        self.state = State::Text;
        self.pos = open + 1;
        self.prev = QUOTE;
        self.open = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// A row ended. `next` is where the next one starts, unless `cr` is set:
    /// then the unit at `next` is skipped too if it is an LF.
    Row { next: u64, cr: bool },
    /// The data given is used up.
    More,
}

/// Goes on from `machine.pos` through `data[..limit]`, whose first unit is at
/// `base`, up to the end of the next row. If `machine` is inside a quoted
/// field that it saw open, `data` must reach back to the opening quote.
pub(super) fn advance(
    machine: &mut Machine,
    data: &[u8],
    base: u64,
    limit: usize,
    separator: u8,
    cap: u64,
) -> Step {
    let end = base + limit as u64;
    loop {
        let Some(from) = usize::try_from(machine.pos - base)
            .ok()
            .filter(|&from| from < limit)
        else {
            return Step::More;
        };
        if machine.state == State::Quoted {
            let found = memchr(QUOTE, &data[from..limit]);
            let reach = match found {
                Some(at) => machine.pos + at as u64,
                None => end - 1,
            };
            if let Some(open) = machine.open
                && reach - open > cap
            {
                machine.give_up(open);
                continue;
            }
            let Some(at) = found else {
                machine.pos = end;
                machine.prev = data[limit - 1];
                return Step::More;
            };
            if machine.open.take().is_none() && machine.exit.is_none() {
                machine.exit = Some(reach);
            }
            machine.state = State::Start;
            machine.pos += at as u64 + 1;
            machine.prev = QUOTE;
            continue;
        }
        let Some(at) = memchr3(QUOTE, LF, CR, &data[from..limit]) else {
            machine.state = if data[limit - 1] == separator {
                State::Start
            } else {
                State::Text
            };
            machine.pos = end;
            machine.prev = data[limit - 1];
            return Step::More;
        };
        let index = from + at;
        let at_pos = base + index as u64;
        let (state, prev) = if index == from {
            (machine.state, machine.prev)
        } else {
            let prev = data[index - 1];
            (
                if prev == separator {
                    State::Start
                } else {
                    State::Text
                },
                prev,
            )
        };
        machine.pos = at_pos + 1;
        machine.prev = data[index];
        match data[index] {
            QUOTE => {
                if state == State::Start {
                    machine.state = State::Quoted;
                    machine.open = Some(at_pos);
                } else {
                    machine.state = State::Text;
                }
            }
            LF if prev == CR && state == State::Start && index == from => {
                machine.state = State::Start;
            }
            byte => {
                machine.state = State::Start;
                return Step::Row {
                    next: at_pos + 1,
                    cr: byte == CR,
                };
            }
        }
    }
}

/// What the scan of a stretch of data goes by.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rules {
    pub separator: u8,
    /// See the top of this file.
    pub cap: u64,
    pub gaps: Gaps,
}

/// How far apart the marks of the map are: after this many rows, or this
/// many units, whichever comes first. The second keeps jumps quick in files
/// whose rows are long.
#[derive(Debug, Clone, Copy)]
pub(super) struct Gaps {
    pub rows: u64,
    pub units: u64,
}

struct Marker {
    gaps: Gaps,
    rows: u64,
    place: u64,
}

impl Marker {
    fn new(gaps: Gaps, base: u64) -> Self {
        Self {
            gaps,
            rows: 0,
            place: base,
        }
    }

    /// Notes that a row ended, the next starting at `next`.
    fn row(&mut self, lane: &mut Lane, next: u64) {
        if lane.rows - self.rows >= self.gaps.rows || next - self.place >= self.gaps.units {
            lane.marks.push((lane.rows, next));
            self.rows = lane.rows;
            self.place = next;
        }
        lane.last_end = Some(next);
    }
}

/// What the scan of one stretch of data finds, for one state it may have
/// begun in.
#[derive(Debug, Clone, Default)]
pub(super) struct Lane {
    /// Rows that ended.
    pub rows: u64,
    /// `(rows ended before it, where that row starts)`, at the gaps.
    pub marks: Vec<(u64, u64)>,
    /// Where the row after the last one that ended starts.
    pub last_end: Option<u64>,
    pub end: State,
    pub open: Option<u64>,
    pub exit: Option<u64>,
}

/// Scans `data[..limit]` (`data` may hold one unit more, to see whether a CR is
/// followed by an LF) from `start`, with `prev` the unit before it.
pub(super) fn scan_lane(
    data: &[u8],
    base: u64,
    limit: usize,
    start: State,
    prev: u8,
    rules: Rules,
) -> Lane {
    let mut lane = Lane::default();
    let mut marker = Marker::new(rules.gaps, base);
    let mut machine = Machine::new(start, base, prev);
    while let Step::Row { mut next, cr } =
        advance(&mut machine, data, base, limit, rules.separator, rules.cap)
    {
        if cr {
            let at = usize::try_from(next - base).unwrap_or(usize::MAX);
            next += u64::from(data.get(at) == Some(&LF));
        }
        lane.rows += 1;
        marker.row(&mut lane, next);
    }
    lane.end = machine.state;
    lane.open = machine.open;
    lane.exit = machine.exit;
    lane
}

/// A stretch without quotes: both outside states give the same answer, and a
/// stretch begun inside a quote stays there.
pub(super) fn scan_plain(data: &[u8], base: u64, limit: usize, prev: u8, rules: Rules) -> Lane {
    let mut lane = Lane::default();
    let stretch = &data[..limit];
    let mut marker = Marker::new(rules.gaps, base);
    let mut count = |lane: &mut Lane, next: u64| {
        lane.rows += 1;
        marker.row(lane, next);
    };
    if memchr(CR, stretch).is_none() {
        let mut ends = memchr::memchr_iter(LF, stretch);
        let mut first = ends.next();
        if first == Some(0) && prev == CR {
            first = ends.next();
        }
        for at in first.into_iter().chain(ends) {
            count(&mut lane, base + at as u64 + 1);
        }
    } else {
        // Rare in the files met: let the general rules sort out CR and LF.
        let rules = Rules {
            cap: u64::MAX,
            ..rules
        };
        return scan_lane(data, base, limit, State::Start, prev, rules);
    }
    lane.end = match stretch.last() {
        Some(&last) if last != rules.separator && last != LF => State::Text,
        _ => State::Start,
    };
    lane
}
