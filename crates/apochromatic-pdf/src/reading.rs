//! Page text in the order people read it, and selecting it.
//!
//! PDF pages are a bag of placed letters. `PageText` sorts them into runs,
//! lines, paragraphs and blocks (a column, a heading across the page), so
//! that a selection follows its column, a pointer in blank space still has
//! a line to belong to, and copied text comes out as paragraphs. Adapted
//! from textglide, see `reading/LICENSE-textglide.txt`.
//!
//! Text turned by a quarter, as in a table set sideways, is laid out in a
//! frame turned with it, where it reads left to right and top to bottom
//! like any other. Boxes called upright are in such a frame.

mod accents;
mod build;
mod caret;
mod copy;
mod linear;
mod marked;
mod math;
mod order;
mod outline;
mod stacks;
#[cfg(test)]
mod tests;

use std::ops::Range;
use std::sync::{Arc, Mutex};

use crate::geometry::{Point, Quad, Rect, Size};
use crate::text::TextLayout;

pub use caret::{Hold, Step};
pub use copy::join_pages;
pub use marked::{Context, Reach};
pub use outline::{Corner, Outline};

/// A position between letters: before letter `offset` of run `run`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Caret {
    pub run: usize,
    pub offset: usize,
}

/// Selected text as a half-open range of carets in reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub start: Caret,
    pub end: Caret,
}

impl Selection {
    pub fn new(a: Caret, b: Caret) -> Self {
        Self {
            start: a.min(b),
            end: a.max(b),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    /// The smallest selection with all of both.
    pub fn union(&self, other: &Selection) -> Selection {
        Selection {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// Which way text reads, in clockwise quarter turns from left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Turn(u8);

impl Turn {
    /// The quarter turn nearest to the direction `x`, `y`.
    fn of(x: f32, y: f32) -> Self {
        Turn((y.atan2(x) / std::f32::consts::FRAC_PI_2).round() as i32 as u8 & 3)
    }

    /// A point of the page in the upright frame.
    fn upright(self, point: Point) -> Point {
        match self.0 {
            1 => Point::new(point.y, -point.x),
            2 => Point::new(-point.x, -point.y),
            3 => Point::new(-point.y, point.x),
            _ => point,
        }
    }

    /// Back from the upright frame to the page.
    fn on_page(self, point: Point) -> Point {
        Turn((4 - self.0) & 3).upright(point)
    }

    fn upright_rect(self, rect: &Rect) -> Rect {
        spanning(
            self.upright(Point::new(rect.x0, rect.y0)),
            self.upright(Point::new(rect.x1, rect.y1)),
        )
    }

    fn rect_on_page(self, rect: &Rect) -> Rect {
        Turn((4 - self.0) & 3).upright_rect(rect)
    }
}

fn spanning(a: Point, b: Point) -> Rect {
    Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
}

/// Sorts by two numbers, the second one for ties; equals keep their order.
///
/// Every kind of thing sorted the usual way adds 6 KB of sorting code to the
/// program, and boxes with much in them are costly to move about. This one
/// sorts numbers alone, then moves each thing once.
fn arrange<T>(items: &mut Vec<T>, key: impl Fn(&T) -> (f32, f32)) {
    if items.len() < 2 {
        return;
    }
    let mut order: Vec<_> = (items.iter().enumerate())
        .map(|(index, item)| {
            let (first, second) = key(item);
            (first, second, index)
        })
        .collect();
    order.sort_unstable_by(|a, b| {
        (a.0.total_cmp(&b.0))
            .then(a.1.total_cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    let mut from: Vec<Option<T>> = items.drain(..).map(Some).collect();
    items.extend((order.iter()).filter_map(|(.., index)| from[*index].take()));
}

/// How much two spans have in common.
fn overlap(a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    (a1.min(b1) - a0.max(b0)).max(0.0)
}

fn union_all<'a>(rects: impl IntoIterator<Item = &'a Rect>) -> Rect {
    rects
        .into_iter()
        .copied()
        .reduce(|a, b| a.union(&b))
        .unwrap_or_default()
}

/// How far `point` is from `rect`, across and down.
fn distance(rect: &Rect, point: Point) -> (f32, f32) {
    (
        (rect.x0 - point.x).max(point.x - rect.x1).max(0.0),
        (rect.y0 - point.y).max(point.y - rect.y1).max(0.0),
    )
}

#[derive(Debug, Clone, Copy)]
struct Letter {
    character: char,
    quad: Quad,
}

/// Letters set side by side in one size on one baseline.
#[derive(Debug, Clone)]
struct Run {
    letters: Range<usize>,
    /// Upright, from the top of capitals to the bottom of descenders.
    rect: Rect,
    line: usize,
    /// Set at an angle that is no quarter turn.
    tilted: bool,
    /// Reads right to left.
    rtl: bool,
    /// A bracket, root or sum taller than its line.
    tall: bool,
    /// A space comes before it on its line.
    spaced: bool,
}

/// How runs of an equation belong together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// The first run below the bar.
    Fraction { bar: usize },
    /// Its sign comes first.
    Root,
    /// Which root it is, before its sign.
    Degree,
    /// A lower limit or an index.
    Lower,
    /// An upper limit or an exponent.
    Upper,
    /// A row of a matrix below another.
    Row,
}

/// Runs that belong together, from the first to the last.
#[derive(Debug, Clone, Copy)]
struct Part {
    shape: Shape,
    from: usize,
    to: usize,
}

#[derive(Debug, Clone)]
struct Line {
    runs: Range<usize>,
    rect: Rect,
    block: usize,
    paragraph: usize,
    /// The line before it ended by choice, not for want of room.
    breaks: bool,
}

#[derive(Debug, Clone)]
struct Block {
    lines: Range<usize>,
    rect: Rect,
    turn: Turn,
    /// A watermark behind the text or a stamp in the margin, which only
    /// takes part when it is selected by itself.
    background: bool,
}

/// The text of a page in reading order.
#[derive(Debug, Default)]
pub struct PageText {
    letters: Vec<Letter>,
    runs: Vec<Run>,
    lines: Vec<Line>,
    /// The lines of each paragraph.
    paragraphs: Vec<Range<usize>>,
    blocks: Vec<Block>,
    /// The parts of equations by where they start, an outer one before
    /// those inside it.
    parts: Vec<Part>,
    /// The size of the page's body text, in points.
    em: f32,
    /// The outline last asked for, as drawing asks for it in every frame.
    outlined: Mutex<Option<(Selection, Arc<Outline>)>>,
}

impl PageText {
    pub fn new(text: &TextLayout, page: Size) -> Self {
        build::page_text(text, page)
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    fn len(&self, run: usize) -> usize {
        self.runs[run].letters.len()
    }

    fn letters(&self, run: usize) -> &[Letter] {
        &self.letters[self.runs[run].letters.clone()]
    }

    fn block_of(&self, run: usize) -> &Block {
        &self.blocks[self.lines[self.runs[run].line].block]
    }

    fn turn_of(&self, run: usize) -> Turn {
        self.block_of(run).turn
    }

    /// The selected part of each run: its number and range of letters. A
    /// background run is part of a selection within its own block only.
    fn slices(&self, selection: Selection) -> impl Iterator<Item = (usize, Range<usize>)> + '_ {
        let known = selection.end.run < self.runs.len() && !selection.is_empty();
        let runs = if known {
            selection.start.run..selection.end.run + 1
        } else {
            0..0
        };
        let within = known
            && self.lines[self.runs[selection.start.run].line].block
                == self.lines[self.runs[selection.end.run].line].block;
        runs.filter(move |run| within || !self.block_of(*run).background)
            .map(move |run| {
                let len = self.len(run);
                let end = if run == selection.end.run {
                    selection.end.offset.min(len)
                } else {
                    len
                };
                let start = if run == selection.start.run {
                    selection.start.offset.min(end)
                } else {
                    0
                };
                (run, start..end)
            })
            .filter(|(_, range)| !range.is_empty())
    }

    /// The box of some letters of a run, upright.
    fn slice_rect(&self, run: usize, range: Range<usize>) -> Option<Rect> {
        let whole = &self.runs[run];
        let letters = &self.letters(run)[range.clone()];
        if letters
            .iter()
            .all(|letter| letter.character.is_whitespace())
        {
            return None;
        }
        if range.len() == whole.letters.len() {
            return Some(whole.rect);
        }
        let turn = self.turn_of(run);
        let mut rect = letters
            .iter()
            .map(|letter| turn.upright_rect(&letter.quad.bounds()))
            .reduce(|a, b| a.union(&b))?;
        if !whole.tilted {
            (rect.y0, rect.y1) = (whole.rect.y0, whole.rect.y1);
        }
        Some(rect)
    }

    /// The boxes of the selected letters, one for each stretch of a line
    /// that shares a baseline. They hold the letters as large as their
    /// font makes them and nothing that is not selected.
    pub fn rects(&self, selection: Selection) -> Vec<Rect> {
        let mut rects: Vec<Rect> = Vec::new();
        let mut last_line = None;
        for (run, range) in self.slices(selection) {
            let letters = &self.letters(run)[range];
            let Some(rect) = letters
                .iter()
                .map(|letter| letter.quad.bounds())
                .reduce(|a, b| a.union(&b))
            else {
                continue;
            };
            let line = self.runs[run].line;
            let turn = self.turn_of(run);
            // Runs level with each other join; a script or the rows of a
            // fraction keep their own.
            if last_line == Some(line)
                && let Some(last) = rects.last_mut()
            {
                let (a, b) = (turn.upright_rect(last), turn.upright_rect(&rect));
                let shared = overlap(a.y0, a.y1, b.y0, b.y1);
                if shared >= a.height().max(b.height()) * 0.8 {
                    *last = last.union(&rect);
                    continue;
                }
            }
            last_line = Some(line);
            rects.push(rect);
        }
        rects
    }

    /// One shape around the selected letters, touching none of the others.
    pub fn outline(&self, selection: Selection) -> Arc<Outline> {
        let mut outlined = self
            .outlined
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((of, outline)) = outlined.as_ref()
            && *of == selection
        {
            return Arc::clone(outline);
        }
        let outline = Arc::new(outline::of_selection(self, selection));
        *outlined = Some((selection, Arc::clone(&outline)));
        outline
    }
}
