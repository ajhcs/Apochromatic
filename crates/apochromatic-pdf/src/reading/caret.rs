//! From a pointer or a key to a place in the text.
//!
//! The pointer is matched to a line first and then to a letter on it, so
//! blank space never holds up a drag.

use unicode_segmentation::UnicodeSegmentation;

use super::{Caret, PageText, Selection, Turn, distance, overlap};
use crate::geometry::{Point, Rect};

/// The line a drag is on. The next move stays in its column until the
/// pointer reaches the text of another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hold {
    line: usize,
}

/// Where a key moves the end of a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Letter { forward: bool },
    Word { forward: bool },
    Line { down: bool },
    LineEnd { forward: bool },
}

/// Letters that stay together, such as a letter and the accent on it, as
/// the offsets between them.
fn boundaries(text: &str) -> Vec<usize> {
    let mut at = 0;
    let mut boundaries = vec![0];
    for cluster in text.graphemes(true) {
        at += cluster.chars().count();
        boundaries.push(at);
    }
    boundaries
}

/// The words of a line, as ranges of characters.
pub(super) fn words(text: &str) -> Vec<(usize, usize, bool)> {
    let mut at = 0;
    text.split_word_bounds()
        .map(|part| {
            let start = at;
            at += part.chars().count();
            (start, at, part.chars().any(is_word))
        })
        .collect()
}

pub(super) fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

impl PageText {
    fn run_text(&self, run: usize) -> String {
        (self.letters(run).iter())
            .map(|letter| letter.character)
            .collect()
    }

    /// The text of a line with the spaces between its runs, and where each
    /// run starts in it.
    pub(super) fn line_text(&self, line: usize) -> (String, Vec<usize>) {
        let mut text = String::new();
        let mut starts = Vec::new();
        let mut len = 0;
        for run in self.lines[line].runs.clone() {
            if self.runs[run].spaced {
                text.push(' ');
                len += 1;
            }
            starts.push(len);
            text.push_str(&self.run_text(run));
            len += self.len(run);
        }
        (text, starts)
    }

    /// The caret at character `at` of a line's text; `end` prefers the end
    /// of a run to the start of the next.
    pub(super) fn caret_in_line(
        &self,
        line: usize,
        starts: &[usize],
        at: usize,
        end: bool,
    ) -> Caret {
        let mut index = starts.partition_point(|start| *start <= at).max(1) - 1;
        if end && index > 0 && at <= starts[index] {
            index -= 1;
        }
        let run = self.lines[line].runs.start + index;
        Caret {
            run,
            offset: (at.saturating_sub(starts[index])).min(self.len(run)),
        }
    }

    /// Whether `point` is over text, for the pointer's shape.
    pub fn is_over_text(&self, point: Point) -> bool {
        self.run_at(point).is_some() || self.background_at(point).is_some()
    }

    /// Whether `point` is on text or right beside it, so that a double
    /// click there means the text.
    pub fn is_near_text(&self, point: Point) -> bool {
        self.background_at(point).is_some()
            || self.blocks.iter().filter(|b| !b.background).any(|block| {
                let point = block.turn.upright(point);
                let runs = self.runs_of(block.lines.clone());
                let mut runs = self.runs[runs].iter();
                runs.any(|run| {
                    let (x, y) = distance(&run.rect, point);
                    x.hypot(y) <= run.rect.height().max(self.em) * 1.15
                })
            })
    }

    fn runs_of(&self, lines: std::ops::Range<usize>) -> std::ops::Range<usize> {
        self.lines[lines.start].runs.start..self.lines[lines.end - 1].runs.end
    }

    /// The run under `point`, the smallest of several.
    fn run_at(&self, point: Point) -> Option<usize> {
        let area = |run: &usize| {
            let rect = self.runs[*run].rect;
            rect.width() * rect.height()
        };
        (self.blocks.iter())
            .filter(|block| !block.background)
            .flat_map(|block| {
                let point = block.turn.upright(point);
                (self.runs_of(block.lines.clone()))
                    .filter(move |run| self.runs[*run].rect.contains(point))
            })
            .min_by(|a, b| area(a).total_cmp(&area(b)))
    }

    /// The watermark or stamp whose letters are under `point`, where there
    /// is no other text.
    fn background_at(&self, point: Point) -> Option<usize> {
        let mut blocks = self.blocks.iter();
        if blocks.any(|b| !b.background && b.turn.rect_on_page(&b.rect).contains(point)) {
            return None;
        }
        let blocks = self.blocks.iter().filter(|block| block.background);
        blocks
            .flat_map(|block| self.runs_of(block.lines.clone()))
            .find(|run| {
                let mut letters = self.letters(*run).iter();
                letters.any(|letter| letter.quad.bounds().contains(point))
            })
    }

    /// The caret nearest to `point`.
    pub fn caret_at(&self, point: Point) -> Option<Caret> {
        self.follow(point, None).map(|(caret, _)| caret)
    }

    /// The caret for a pointer at `point` that was on `hold` before.
    pub fn follow(&self, point: Point, hold: Option<Hold>) -> Option<(Caret, Hold)> {
        let hold = hold.filter(|hold| hold.line < self.lines.len());
        let held = hold.map(|hold| &self.blocks[self.lines[hold.line].block]);
        let run = if let Some(block) = held.filter(|block| block.background) {
            // A selection in a stamp stays there.
            self.runs_of(block.lines.clone()).start
        } else {
            let stamp = hold.is_none().then(|| self.background_at(point)).flatten();
            stamp
                .or_else(|| self.run_at(point))
                .or_else(|| self.nearest_run(point, hold))?
        };
        let hold = Hold {
            line: self.runs[run].line,
        };
        Some((self.caret_in_run(run, point), hold))
    }

    /// The run a pointer in blank space belongs to.
    fn nearest_run(&self, on_page: Point, hold: Option<Hold>) -> Option<usize> {
        let held = hold.map(|hold| self.lines[hold.line].block);
        let turn = self.nearest_turn(on_page, held)?;
        let point = turn.upright(on_page);
        let blocks = self.candidate_blocks(point, turn, held);

        // The line level with the pointer. Lines that hold it come before
        // those only near it, and between two the nearer one counts.
        let room = self.em * 0.25;
        let level: Vec<usize> = (blocks.iter())
            .flat_map(|block| self.blocks[*block].lines.clone())
            .filter(|line| {
                let rect = &self.lines[*line].rect;
                point.y >= rect.y0 - room && point.y <= rect.y1 + room
            })
            .collect();
        let score = |line: usize| {
            let rect = &self.lines[line].rect;
            let (_, off) = distance(rect, point);
            let from = if off == 0.0 {
                (point.y - rect.center().y).abs()
            } else {
                off
            };
            let stays = hold.is_some_and(|hold| hold.line == line);
            (off > 0.0, from * if stays { 0.92 } else { 1.0 })
        };
        let line = (level.iter().copied())
            .filter(|line| !self.yields_to_equation(*line, &level, point))
            .map(|line| (score(line), line))
            .min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        if let Some((_, line)) = line {
            return self.run_on_line(line, point).map(|(run, _)| run);
        }

        // Between paragraphs or outside the text: mostly by height.
        let away = |run: &usize| {
            let (x, y) = distance(&self.runs[*run].rect, point);
            let stays = hold.is_some_and(|hold| hold.line == self.runs[*run].line);
            x.hypot(y * 3.8) * if stays { 0.72 } else { 1.0 }
        };
        let run = (blocks.iter())
            .flat_map(|block| self.runs_of(self.blocks[*block].lines.clone()))
            .min_by(|a, b| away(a).total_cmp(&away(b)))?;
        let line = self.runs[run].line;
        if self.is_equation(line) {
            return self.run_on_line(line, point).map(|(run, _)| run);
        }
        Some(run)
    }

    /// The way the text nearest to a point of the page reads.
    fn nearest_turn(&self, point: Point, held: Option<usize>) -> Option<Turn> {
        let away = |block: &usize| {
            let block = &self.blocks[*block];
            let (x, y) = distance(&block.turn.rect_on_page(&block.rect), point);
            x.hypot(y)
        };
        let nearest = (0..self.blocks.len())
            .filter(|block| !self.blocks[*block].background)
            .min_by(|a, b| away(a).total_cmp(&away(b)))?;
        // A drag leaves for text that reads another way only over it.
        let block = held.filter(|_| away(&nearest) > 0.0).unwrap_or(nearest);
        Some(self.blocks[block].turn)
    }

    /// The blocks a pointer at the upright `point` can be meant for.
    fn candidate_blocks(&self, point: Point, turn: Turn, held: Option<usize>) -> Vec<usize> {
        let rect = |block: usize| &self.blocks[block].rect;
        let mut blocks: Vec<usize> = (0..self.blocks.len())
            .filter(|block| !self.blocks[*block].background && self.blocks[*block].turn == turn)
            .collect();
        let room = self.em * 2.2;
        let level =
            |block: &usize| point.y >= rect(*block).y0 - room && point.y <= rect(*block).y1 + room;
        let held = held.filter(|block| self.blocks[*block].turn == turn);
        if let Some(held) = held {
            // A drag stays in its column until the pointer reaches the edge
            // of a neighbour's text, or, past the end of both, where that
            // edge was.
            let own = rect(held);
            let in_column = |block: &usize| {
                let other = rect(*block);
                overlap(own.x0, own.x1, other.x0, other.x1) >= own.width().min(other.width()) * 0.5
            };
            let others = blocks.iter().copied().filter(|block| !in_column(block));
            let others: Vec<usize> = others.collect();
            let mut neighbours: Vec<usize> = others.iter().copied().filter(level).collect();
            if neighbours.is_empty() {
                neighbours = others;
            }
            let reached = neighbours.iter().any(|block| {
                let other = rect(*block);
                if other.x0 > own.x0 {
                    point.x >= other.x0
                } else {
                    point.x <= other.x1
                }
            });
            if !neighbours.is_empty() && !reached {
                blocks.retain(in_column);
            }
        }
        let score = |block: &usize| {
            let (x, y) = distance(rect(*block), point);
            let stays = held == Some(*block);
            x * 4.1 + y - if stays { self.em * 0.25 } else { 0.0 }
        };
        let nearest =
            (blocks.iter().copied().filter(level)).min_by(|a, b| score(a).total_cmp(&score(b)));
        nearest.map_or(blocks, |block| vec![block])
    }

    /// Whether a line has tall brackets or operators, whose rows and limits
    /// all read as one line.
    fn is_equation(&self, line: usize) -> bool {
        self.runs[self.lines[line].runs.clone()]
            .iter()
            .any(|run| run.tall)
    }

    /// A small line level with part of a tall equation, such as a limit
    /// beside a matrix, owns the space around itself but not the whole row
    /// across the equation.
    fn yields_to_equation(&self, line: usize, level: &[usize], point: Point) -> bool {
        let own = self.lines[line].rect;
        let (off, _) = distance(&own, point);
        off > self.em
            && level.iter().any(|tall| {
                let rect = &self.lines[*tall].rect;
                rect.height() > own.height() * 1.5
                    && rect.y0 <= own.y0
                    && rect.y1 >= own.y1
                    && self.is_equation(*tall)
                    && (self.run_on_line(*tall, point)).is_some_and(|(_, away)| away < off)
            })
    }

    /// The run of a line a pointer belongs to, mostly by how far it is
    /// across, and that distance.
    fn run_on_line(&self, line: usize, point: Point) -> Option<(usize, f32)> {
        let runs = self.lines[line].runs.clone();
        let nearest = |accept: &dyn Fn(&Rect) -> bool, height_counts: f32| {
            (runs.clone())
                .filter(|run| accept(&self.runs[*run].rect))
                .map(|run| {
                    let (x, y) = distance(&self.runs[run].rect, point);
                    (run, x + y * height_counts)
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
        };
        let found = nearest(&|_| true, 0.5)?;
        if !self.is_equation(line) {
            return Some(found);
        }

        // Between two brackets the row under the pointer counts first, then
        // the place in it.
        let (mut left, mut right) = (f32::NEG_INFINITY, f32::INFINITY);
        for run in &self.runs[runs.clone()] {
            if !run.tall || point.y < run.rect.y0 || point.y > run.rect.y1 {
                continue;
            }
            if run.rect.x1 <= point.x {
                left = left.max(run.rect.x1);
            } else if run.rect.x0 >= point.x {
                right = right.min(run.rect.x0);
            }
        }
        if left.is_finite() && right.is_finite() {
            let inside = |rect: &Rect| rect.center().x > left && rect.center().x < right;
            if let Some((run, _)) = nearest(&inside, 3.0) {
                return Some((run, found.1));
            }
        }
        let bracket = &self.runs[found.0];
        if !bracket.tall {
            return Some(found);
        }
        // A tall bracket reads before or after every row beside it. Next to
        // it the pointer belongs to what stands on its side, or the
        // selection would jump over all the other rows.
        let rect = bracket.rect;
        let beside = if point.x > rect.x1 {
            nearest(&|other| other.center().x > rect.x1, 0.5)
        } else if point.x < rect.x0 {
            nearest(&|other| other.center().x < rect.x0, 0.5)
        } else {
            None
        };
        match beside {
            Some((run, _)) if !self.runs[run].tall => Some((run, found.1)),
            _ => Some(found),
        }
    }

    /// The gap between letters of a run that is nearest to a point of the
    /// page, measured along the run.
    fn caret_in_run(&self, run: usize, point: Point) -> Caret {
        let letters = self.letters(run);
        let center = |at: usize| letters[at].quad.bounds().center();
        let (first, last) = (center(0), center(letters.len() - 1));
        let length = (last.x - first.x).hypot(last.y - first.y);
        let (x, y) = if length > 0.05 {
            ((last.x - first.x) / length, (last.y - first.y) / length)
        } else {
            let forward = if self.runs[run].rtl { -1.0 } else { 1.0 };
            let ahead = self.turn_of(run).on_page(Point::new(forward, 0.0));
            (ahead.x, ahead.y)
        };
        let along = |point: Point| point.x * x + point.y * y;
        // A letter's two sides along the run.
        let sides = |at: usize| {
            let quad = &letters[at].quad;
            let left = along(quad.ll).min(along(quad.lr));
            let right = along(quad.ll).max(along(quad.lr));
            if right - left > 1e-3 {
                return (left, right);
            }
            // The letters of vertical writing follow each other downwards.
            let rect = quad.bounds();
            let half = (x.abs() * rect.width() + y.abs() * rect.height()) / 2.0;
            let middle = along(rect.center());
            (middle - half, middle + half)
        };
        let target = along(point);
        let away = |offset: &usize| {
            let at = match *offset {
                0 => sides(0).0,
                offset if offset == letters.len() => sides(offset - 1).1,
                offset => (sides(offset - 1).1 + sides(offset).0) / 2.0,
            };
            (at - target).abs()
        };
        let offset = (boundaries(&self.run_text(run)).into_iter())
            .min_by(|a, b| away(a).total_cmp(&away(b)))
            .unwrap_or(0);
        Caret { run, offset }
    }

    /// The word at `caret`, whole though its letters are in several runs.
    pub fn word(&self, caret: Caret) -> Selection {
        let line = self.runs[caret.run].line;
        let (text, starts) = self.line_text(line);
        let characters: Vec<char> = text.chars().collect();
        let mut at = starts[caret.run - self.lines[line].runs.start] + caret.offset;
        // At the end of a word, that word rather than the comma after it.
        let on_word = |at: usize| characters.get(at).copied().is_some_and(is_word);
        if at > 0 && !on_word(at) && (on_word(at - 1) || at == characters.len()) {
            at -= 1;
        }
        let (mut start, mut end, _) = (words(&text).into_iter())
            .find(|(start, end, _)| (*start..*end).contains(&at))
            .unwrap_or((at, at, false));
        // Words with only punctuation between them are two words, though a
        // number such as 1,000 is one.
        let word = &characters[start..end];
        let splits = |character: &char| matches!(character, ',' | ';' | ':');
        if (word.windows(3)).any(|w| w[0].is_alphabetic() && splits(&w[1]) && w[2].is_alphabetic())
        {
            let from = word[..at - start].iter().rposition(splits);
            let to = word[at - start..].iter().position(splits);
            end = to.map_or(end, |to| at + to);
            start = from.map_or(start, |from| start + from + 1);
        }
        Selection::new(
            self.caret_in_line(line, &starts, start, false),
            self.caret_in_line(line, &starts, end, true),
        )
    }

    fn whole_runs(&self, runs: std::ops::Range<usize>) -> Selection {
        let last = runs.end - 1;
        Selection {
            start: Caret {
                run: runs.start,
                offset: 0,
            },
            end: Caret {
                run: last,
                offset: self.len(last),
            },
        }
    }

    /// The line `caret` is on.
    pub fn line(&self, caret: Caret) -> Selection {
        let line = self.runs[caret.run].line;
        self.whole_runs(self.lines[line].runs.clone())
    }

    /// The paragraph `caret` is in.
    pub fn paragraph(&self, caret: Caret) -> Selection {
        let paragraph = self.lines[self.runs[caret.run].line].paragraph;
        self.whole_runs(self.runs_of(self.paragraphs[paragraph].clone()))
    }

    /// Everything but watermarks and stamps, or those when there is no more.
    pub fn all(&self) -> Option<Selection> {
        let shown = self.blocks.iter().take_while(|block| !block.background);
        let end = match shown.last() {
            Some(block) => self.runs_of(block.lines.clone()).end,
            None => self.runs.len(),
        };
        (end > 0).then(|| self.whole_runs(0..end))
    }

    /// Where `caret` is on the page: a box without width.
    pub fn caret_rect(&self, caret: Caret) -> Rect {
        let turn = self.turn_of(caret.run);
        turn.rect_on_page(&self.upright_caret(caret))
    }

    fn upright_caret(&self, caret: Caret) -> Rect {
        let run = &self.runs[caret.run];
        let turn = self.turn_of(caret.run);
        let letters = self.letters(caret.run);
        let trailing = caret.offset >= letters.len();
        let letter = &letters[caret.offset.min(letters.len() - 1)];
        let rect = turn.upright_rect(&letter.quad.bounds());
        let x = if trailing != run.rtl {
            rect.x1
        } else {
            rect.x0
        };
        Rect::new(x, run.rect.y0, x, run.rect.y1)
    }

    /// How far along its line `caret` is, to keep to while going up or down.
    pub fn along(&self, caret: Caret) -> f32 {
        self.upright_caret(caret).x0
    }

    /// The next line in reading order that is not in the background.
    fn next_line(&self, line: usize, forward: bool) -> Option<usize> {
        let next = if forward {
            line + 1
        } else {
            line.checked_sub(1)?
        };
        let block = &self.blocks[self.lines.get(next)?.block];
        (!block.background).then_some(next)
    }

    fn caret_on_line(&self, line: usize, along: f32) -> Caret {
        let runs = self.lines[line].runs.clone();
        let away = |run: &usize| {
            let rect = &self.runs[*run].rect;
            (rect.x0 - along).max(along - rect.x1).max(0.0)
        };
        let run = (runs.clone().min_by(|a, b| away(a).total_cmp(&away(b)))).unwrap_or(runs.start);
        let point = Point::new(along, self.runs[run].rect.center().y);
        self.caret_in_run(run, self.turn_of(run).on_page(point))
    }

    /// The caret on the page's first line, or its last, at `along`.
    pub fn enter(&self, forward: bool, along: f32) -> Option<Caret> {
        let all = self.all()?;
        let caret = if forward { all.start } else { all.end };
        Some(self.caret_on_line(self.runs[caret.run].line, along))
    }

    /// Where a key takes `caret`, `None` past the edge of the page. Up and
    /// down keep to `along`.
    pub fn step(&self, caret: Caret, step: Step, along: f32) -> Option<Caret> {
        let line = self.runs[caret.run].line;
        match step {
            Step::Letter { forward } => self.step_letter(caret, forward),
            Step::Word { forward } => self.step_word(caret, forward),
            Step::Line { down } => {
                let next = self.next_line(line, down)?;
                Some(self.caret_on_line(next, along))
            }
            Step::LineEnd { forward } => {
                let line = self.line(caret);
                Some(if forward { line.end } else { line.start })
            }
        }
    }

    fn step_letter(&self, caret: Caret, forward: bool) -> Option<Caret> {
        let offsets = boundaries(&self.run_text(caret.run));
        let next = if forward {
            offsets.iter().find(|offset| **offset > caret.offset)
        } else {
            offsets.iter().rfind(|offset| **offset < caret.offset)
        };
        if let Some(offset) = next {
            return Some(Caret {
                offset: *offset,
                ..caret
            });
        }
        let line = self.runs[caret.run].line;
        let runs = &self.lines[line].runs;
        let same_line = if forward {
            caret.run + 1 < runs.end
        } else {
            caret.run > runs.start
        };
        let run = if same_line {
            if forward {
                caret.run + 1
            } else {
                caret.run - 1
            }
        } else {
            let runs = &self.lines[self.next_line(line, forward)?].runs;
            if forward { runs.start } else { runs.end - 1 }
        };
        // The end of a run and the start of the next are one place, unless
        // there is a space or a new line between them.
        let apart = !same_line || self.runs[run.max(caret.run)].spaced;
        let edge = Caret {
            run,
            offset: if forward { 0 } else { self.len(run) },
        };
        if apart {
            Some(edge)
        } else {
            self.step_letter(edge, forward)
        }
    }

    fn step_word(&self, caret: Caret, forward: bool) -> Option<Caret> {
        let mut line = self.runs[caret.run].line;
        let (mut text, mut starts) = self.line_text(line);
        let mut at = Some(starts[caret.run - self.lines[line].runs.start] + caret.offset);
        loop {
            let words = words(&text);
            let mut words = words.iter().filter(|(_, _, word)| *word);
            let target = if forward {
                (words.find(|(_, end, _)| at.is_none_or(|at| *end > at))).map(|word| word.1)
            } else {
                (words.rfind(|(start, _, _)| at.is_none_or(|at| *start < at))).map(|word| word.0)
            };
            if let Some(target) = target {
                return Some(self.caret_in_line(line, &starts, target, forward));
            }
            line = self.next_line(line, forward)?;
            (text, starts) = self.line_text(line);
            at = None;
        }
    }
}
