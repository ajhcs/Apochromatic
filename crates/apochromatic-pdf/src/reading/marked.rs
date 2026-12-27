//! The words a mark drawn on the page is about: those a circle goes around,
//! a line runs under, or an arrow points at. Marks are drawn by hand, so
//! whole words count, by where most of each one is.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use super::caret::{is_word, words};
use super::{Caret, PageText, Selection, overlap};
use crate::geometry::{Point, Rect};

/// Where a mark is, by the way it means its words.
#[derive(Debug, Clone, PartialEq)]
pub enum Reach {
    /// Around the words or all over them, a box for each line or for all.
    Over(Vec<Rect>),
    /// Lines under the words.
    Under(Vec<Rect>),
    /// Lines through the words.
    Through(Vec<Rect>),
    /// A place beside the words or on them, for the sentence there.
    At(Point),
}

/// What stands around some words in their paragraph, to find them by.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Context {
    pub before: String,
    pub after: String,
    /// The whole sentence, when the words are only part of a fraction or a
    /// root, which cannot be cut in two.
    pub within: Option<String>,
}

/// The longest text given before or after the words, in characters.
const CONTEXT: usize = 160;

/// Longer texts are not looked for elsewhere on the page.
const REPEATS: usize = 80;

/// How far from the text a place still means it, in sizes of the text.
const BESIDE: f32 = 8.0;

/// What ends in a period without ending the sentence.
const ABBREVIATIONS: &[&str] = &[
    "al.", "cf.", "dr.", "e.g.", "eq.", "eqs.", "fig.", "figs.", "i.e.", "mr.", "mrs.", "ms.",
    "no.", "nos.", "p.", "pp.", "prof.", "ref.", "refs.", "sec.", "st.", "vol.", "vs.",
];

/// A word, or a part of an equation that stands above or below the rest.
struct Unit {
    selection: Selection,
    /// Upright.
    rect: Rect,
    line: usize,
}

/// A paragraph in one string, with the caret before each of its characters.
struct Prose {
    text: String,
    carets: Vec<Caret>,
}

impl PageText {
    /// The words a mark means, in reading order: one selection, or several
    /// when it leaves out words between them, as a box around the column of
    /// a table does. Empty if it is about no text.
    pub fn marked(&self, reach: &Reach) -> Vec<Selection> {
        match reach {
            Reach::At(point) => self.sentence_beside(*point).into_iter().collect(),
            Reach::Over(rects) => {
                let covered = |units: &[Unit]| {
                    let inside = |unit: &Unit| {
                        let turn = self.blocks[self.lines[unit.line].block].turn;
                        (rects.iter()).any(|rect| covers(&turn.upright_rect(rect), &unit.rect))
                    };
                    joined(units, &units.iter().map(inside).collect::<Vec<_>>())
                };
                let found = covered(&self.units(false));
                if found.is_empty() {
                    return covered(&self.units(true));
                }
                found
            }
            Reach::Under(rects) | Reach::Through(rects) => {
                let units = self.units(false);
                let mut inside = vec![false; units.len()];
                for rect in rects {
                    let through = matches!(reach, Reach::Through(_));
                    if let Some(line) = self.ruled_line(&units, rect, through) {
                        for (unit, inside) in units.iter().zip(&mut inside) {
                            *inside |= unit.line == line
                                && spans(&self.upright_in(unit.line, rect), &unit.rect);
                        }
                    }
                }
                joined(&units, &inside)
            }
        }
    }

    /// Whether a line drawn at `rect` goes through text rather than under
    /// it, for one drawn freely.
    pub fn runs_through(&self, rect: &Rect) -> bool {
        let units = self.units(false);
        self.ruled_line(&units, rect, true).is_some_and(|line| {
            let y = self.upright_in(line, rect).center().y;
            (units.iter())
                .filter(|unit| unit.line == line)
                .any(|unit| (y - unit.rect.center().y).abs() < unit.rect.height() * 0.25)
        })
    }

    /// The text of what `marked` found.
    pub fn quote(&self, marked: &[Selection]) -> String {
        let texts: Vec<String> = marked.iter().map(|part| flat(&self.text(*part))).collect();
        texts.join(" | ")
    }

    /// What stands before and after `selection` in its sentence, or the
    /// sentences next to it where it begins or ends one.
    pub fn context(&self, selection: Selection) -> Context {
        if selection.is_empty() || selection.end.run >= self.runs.len() {
            return Context::default();
        }
        let (first, start) = self.sentence_at(selection.start, false);
        let (last, end) = self.sentence_at(selection.end, true);
        let crossed = (self.parts.iter()).any(|part| {
            let whole = Selection {
                start: Caret {
                    run: part.from,
                    offset: 0,
                },
                end: Caret {
                    run: part.to,
                    offset: self.len(part.to),
                },
            };
            let shared = selection.start < whole.end && whole.start < selection.end;
            shared && (selection.start > whole.start || selection.end < whole.end)
        });
        if crossed && let (Some(first), Some(last)) = (first.get(start), last.get(end)) {
            return Context {
                within: Some(flat(&self.text(first.union(last)))),
                ..Context::default()
            };
        }
        let before = first.get(start).map(|sentence| Selection {
            start: sentence.start,
            end: selection.start,
        });
        let after = last.get(end).map(|sentence| Selection {
            start: selection.end,
            end: sentence.end,
        });
        let text = |part: Option<Selection>| part.map_or(String::new(), |p| flat(&self.text(p)));
        let mut before = text(before);
        if before.is_empty() && start > 0 {
            before = text(first.get(start - 1).copied());
        }
        let mut after = text(after);
        if !after.contains(is_word) && last.len() > end + 1 {
            after = text(last.get(end + 1).copied());
        }
        // A full stop left over helps nobody find anything.
        for side in [&mut before, &mut after] {
            if !side.contains(is_word) {
                side.clear();
            }
        }
        Context {
            before: tail(&before),
            after: head(&after),
            within: None,
        }
    }

    /// Which of the places on the page that read the same `selection` is,
    /// from 1, and how many there are. `None` if it is the only one.
    pub fn occurrence(&self, selection: Selection) -> Option<(usize, usize)> {
        let needle = flat(&self.text(selection));
        if needle.is_empty() || needle.chars().count() > REPEATS {
            return None;
        }
        let all = self.all()?;
        let up_to = Selection {
            start: all.start,
            end: selection.start,
        };
        let count = |part: Selection| {
            let text = flat(&self.text(part));
            (text.match_indices(&needle))
                .filter(|(at, _)| {
                    let before = text[..*at].chars().next_back();
                    let after = text[at + needle.len()..].chars().next();
                    !before.is_some_and(is_word) && !after.is_some_and(is_word)
                })
                .count()
        };
        let total = count(all);
        (total > 1).then(|| ((count(up_to) + 1).min(total), total))
    }

    fn upright_in(&self, line: usize, rect: &Rect) -> Rect {
        self.blocks[self.lines[line].block].turn.upright_rect(rect)
    }

    fn units(&self, background: bool) -> Vec<Unit> {
        let mut units = Vec::new();
        for line in 0..self.lines.len() {
            if self.blocks[self.lines[line].block].background != background {
                continue;
            }
            let (text, starts) = self.line_text(line);
            let characters: Vec<char> = text.chars().collect();
            for (start, end, _) in words(&text) {
                if characters[start..end].iter().all(|c| c.is_whitespace()) {
                    continue;
                }
                let selection = Selection::new(
                    self.caret_in_line(line, &starts, start, false),
                    self.caret_in_line(line, &starts, end, true),
                );
                let slices: Vec<(Selection, Rect)> = (self.slices(selection))
                    .filter_map(|(run, range)| {
                        let rect = self.slice_rect(run, range.clone())?;
                        Some((slice(run, range), rect))
                    })
                    .collect();
                let Some(whole) = slices.iter().map(|(_, r)| *r).reduce(|a, b| a.union(&b)) else {
                    continue;
                };
                // The letters above and below the bar of a fraction may
                // look like one word.
                let level = (slices.iter()).all(|(_, r)| r.height() >= whole.height() * 0.6);
                if level {
                    units.push(Unit {
                        selection,
                        rect: whole,
                        line,
                    });
                } else {
                    units.extend(slices.into_iter().map(|(selection, rect)| Unit {
                        selection,
                        rect,
                        line,
                    }));
                }
            }
        }
        units
    }

    /// The line of text that a drawn line goes under or through.
    fn ruled_line(&self, units: &[Unit], rect: &Rect, through: bool) -> Option<usize> {
        (units.iter())
            .filter_map(|unit| {
                let drawn = self.upright_in(unit.line, rect);
                let y = drawn.center().y;
                let (middle, height) = (unit.rect.center().y, unit.rect.height());
                let off = if through {
                    (y - middle).abs()
                } else {
                    (y - unit.rect.y1).abs()
                };
                let near = if through {
                    off <= height * 0.6
                } else {
                    y > middle && off <= height * 1.2
                };
                (near && spans(&drawn, &unit.rect)).then_some((off, unit.line))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, line)| line)
    }

    /// The sentence at `point`, or level with it in the margin.
    fn sentence_beside(&self, point: Point) -> Option<Selection> {
        let caret = self.caret_at(point)?;
        let place = self.turn_of(caret.run).upright(point);
        let line = &self.lines[self.runs[caret.run].line].rect;
        let across = (line.x0 - place.x).max(place.x - line.x1).max(0.0);
        let down = (line.y0 - place.y).max(place.y - line.y1).max(0.0);
        if across > self.em * BESIDE || down > line.height().max(self.em) * 1.5 {
            return None;
        }
        let (sentences, at) = self.sentence_at(caret, false);
        sentences.get(at).copied()
    }

    /// The sentences of the paragraph `caret` is in, and which one it is
    /// in; between two, the one it ends if `ends`.
    fn sentence_at(&self, caret: Caret, ends: bool) -> (Vec<Selection>, usize) {
        let paragraph = self.lines[self.runs[caret.run].line].paragraph;
        let sentences = self.sentences(paragraph);
        let at = (sentences.iter())
            .position(|sentence| {
                if ends {
                    caret <= sentence.end
                } else {
                    caret < sentence.end
                }
            })
            .unwrap_or(sentences.len().saturating_sub(1));
        (sentences, at)
    }

    fn sentences(&self, paragraph: usize) -> Vec<Selection> {
        let prose = self.prose(paragraph);
        let mut ranges: Vec<Range<usize>> = Vec::new();
        let mut at = 0;
        let mut goes_on = false;
        for part in prose.text.split_sentence_bounds() {
            let length = part.chars().count();
            match ranges.last_mut() {
                Some(last) if goes_on => last.end = at + length,
                _ => ranges.push(at..at + length),
            }
            at += length;
            goes_on = !part.ends_with('\n') && is_abbreviated(part);
        }
        let characters: Vec<char> = prose.text.chars().collect();
        (ranges.into_iter())
            .filter_map(|range| {
                let shown = |at: &usize| !characters[*at].is_whitespace();
                let first = range.clone().find(shown)?;
                let last = range.rev().find(shown)?;
                let end = prose.carets[last];
                Some(Selection {
                    start: prose.carets[first],
                    end: Caret {
                        run: end.run,
                        offset: end.offset + 1,
                    },
                })
            })
            .collect()
    }

    fn prose(&self, paragraph: usize) -> Prose {
        let mut prose = Prose {
            text: String::new(),
            carets: Vec::new(),
        };
        for line in self.paragraphs[paragraph].clone() {
            for run in self.lines[line].runs.clone() {
                let start = Caret { run, offset: 0 };
                let starts_line = run == self.lines[line].runs.start;
                if !prose.text.is_empty() && (starts_line || self.runs[run].spaced) {
                    let breaks = starts_line && self.lines[line].breaks;
                    prose.text.push(if breaks { '\n' } else { ' ' });
                    prose.carets.push(start);
                }
                for (offset, letter) in self.letters(run).iter().enumerate() {
                    prose.text.push(letter.character);
                    prose.carets.push(Caret { run, offset });
                }
            }
        }
        prose
    }
}

fn slice(run: usize, range: Range<usize>) -> Selection {
    Selection {
        start: Caret {
            run,
            offset: range.start,
        },
        end: Caret {
            run,
            offset: range.end,
        },
    }
}

/// Whether `drawn` goes along most of `word`, or lies within a long one.
fn spans(drawn: &Rect, word: &Rect) -> bool {
    let shared = overlap(drawn.x0, drawn.x1, word.x0, word.x1);
    shared > 0.0 && shared >= word.width().min(drawn.width()) * 0.5
}

/// Whether most of `word` is in `drawn`, or most of a small `drawn` in it.
fn covers(drawn: &Rect, word: &Rect) -> bool {
    let shared = overlap(drawn.y0, drawn.y1, word.y0, word.y1);
    spans(drawn, word) && shared > 0.0 && shared >= word.height().min(drawn.height()) * 0.5
}

/// The units that are inside, as few selections as leave the others out.
/// The odd word missed in the middle belongs to them.
fn joined(units: &[Unit], inside: &[bool]) -> Vec<Selection> {
    let count = inside.iter().filter(|inside| **inside).count();
    let (Some(first), Some(last)) = (
        inside.iter().position(|inside| *inside),
        inside.iter().rposition(|inside| *inside),
    ) else {
        return Vec::new();
    };
    if count * 10 >= (last - first + 1) * 9 {
        return vec![units[first].selection.union(&units[last].selection)];
    }
    let mut parts: Vec<Selection> = Vec::new();
    let mut before = false;
    for (unit, inside) in units.iter().zip(inside) {
        match parts.last_mut() {
            Some(part) if *inside && before => *part = part.union(&unit.selection),
            _ if *inside => parts.push(unit.selection),
            _ => {}
        }
        before = *inside;
    }
    parts
}

/// Whether a sentence only seems to end after `text`: "et al.", "J.".
fn is_abbreviated(text: &str) -> bool {
    let Some(last) = text.split_whitespace().next_back() else {
        return false;
    };
    let last = last.trim_start_matches(['(', '[', '“', '"']);
    let mut letters = last.chars();
    let initial = letters.next().is_some_and(char::is_uppercase) && letters.as_str() == ".";
    initial || ABBREVIATIONS.contains(&last.to_lowercase().as_str())
}

/// `text` on one line.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The end of `text`, from a word on.
fn tail(text: &str) -> String {
    let skip = text.chars().count().saturating_sub(CONTEXT);
    if skip == 0 {
        return text.to_owned();
    }
    let cut: String = text.chars().skip(skip).collect();
    let from = cut.find(' ').map_or(0, |space| space + 1);
    format!("…{}", &cut[from..])
}

/// The start of `text`, up to the end of a word.
fn head(text: &str) -> String {
    if text.chars().count() <= CONTEXT {
        return text.to_owned();
    }
    let cut: String = text.chars().take(CONTEXT).collect();
    let to = cut.rfind(' ').unwrap_or(cut.len());
    format!("{}…", &cut[..to])
}
