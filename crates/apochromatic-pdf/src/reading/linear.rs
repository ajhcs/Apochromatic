//! Equations written on one line, the way Word and most mathematics
//! programs read them: a/b, √(a + b), x², e^(−iHt), ∑_(k=1)^n and the rows
//! of a matrix apart by semicolons.

use std::ops::Range;

use super::accents::is_combining;
use super::{PageText, Part, Selection, Shape};

const FIGURES: &str = "0123456789+-−=()";
const UPPER: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾";
const LOWER: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎";
/// Marks that stand high by themselves.
const HIGH: &str = "′″‴‵*∗†‡°º";

/// What it takes to write one part of an equation on a line.
pub(super) struct Mark {
    part: Part,
    /// Whether what is before or after the bar, or all of another part,
    /// needs brackets.
    above: bool,
    below: bool,
    /// Raised or lowered figures as the characters that are.
    figures: Option<String>,
}

impl Mark {
    /// Whether `run` belongs to the part, or is the sign after a degree.
    pub fn holds(&self, run: usize) -> bool {
        let sign = usize::from(self.part.shape == Shape::Degree);
        (self.part.from..=self.part.to + sign).contains(&run)
    }

    /// Whether the part begins at `run` or before it.
    pub fn starts_by(&self, run: usize) -> bool {
        self.part.from <= run
    }

    /// Whether what follows `run` would be read as more of the part.
    pub fn runs_on(&self, run: usize) -> bool {
        matches!(self.part.shape, Shape::Lower | Shape::Upper)
            && self.part.to == run
            && !self.below
            && self.figures.is_none()
    }

    /// Whether `run` follows what is before it without a space.
    pub fn joins(&self, run: usize) -> bool {
        match self.part.shape {
            Shape::Fraction { bar } => bar == run,
            Shape::Root => self.part.from + 1 == run,
            // The sign after it.
            Shape::Degree => self.part.to + 1 == run,
            Shape::Lower | Shape::Upper | Shape::Row => self.part.from == run,
        }
    }

    /// What stands in the place of a run's own letters.
    pub fn figures(&self, run: usize) -> Option<&str> {
        self.figures.as_deref().filter(|_| self.part.from == run)
    }

    /// Writes what goes before a run.
    pub fn open(&self, run: usize, text: &mut String) {
        let Part { shape, from, .. } = self.part;
        match shape {
            Shape::Fraction { bar } if bar == run => {
                text.push_str(if self.above { ")/" } else { "/" });
            }
            Shape::Fraction { .. } if self.above && from == run => text.push('('),
            Shape::Row if from == run => text.push_str("; "),
            Shape::Lower if from == run && self.figures.is_none() => text.push('_'),
            Shape::Upper if from == run && self.figures.is_none() => text.push('^'),
            _ => {}
        }
        if self.below && self.joins(run) {
            text.push('(');
        }
    }

    /// Writes what goes after a run.
    pub fn close(&self, run: usize, text: &mut String) {
        if self.below && self.part.to == run {
            text.push(')');
        }
    }
}

/// Whether one pair of brackets is around all of `letters`.
fn is_bracketed(letters: &[char]) -> bool {
    let mut depth = 0;
    letters.len() > 1
        && letters.iter().enumerate().all(|(at, letter)| {
            depth += match letter {
                '(' | '⎛' | '⟨' => 1,
                ')' | '⎞' | '⟩' => -1,
                _ => 0,
            };
            (depth > 0) == (at + 1 < letters.len())
        })
}

impl PageText {
    /// The parts of equations that start at `run` or later.
    pub(super) fn parts_from(&self, run: usize) -> impl Iterator<Item = &Part> {
        let from = self.parts.partition_point(|part| part.from < run);
        self.parts[from..].iter()
    }

    /// What it takes to write the selected equations on one line. A part
    /// that is not all selected stays as it is, but for the bar of a
    /// fraction selected on both sides of it.
    pub(super) fn notation(&self, selection: Selection) -> Vec<Mark> {
        let (first, last) = (selection.start, selection.end);
        let begins = |run: usize| first.run < run || first.run == run && first.offset == 0;
        let ends = |run: usize| last.run > run || last.run == run && last.offset >= self.len(run);
        let end = (self.parts).partition_point(|part| part.from <= last.run);
        (self.parts[..end].iter())
            .filter_map(|part| {
                let Part { shape, from, to } = *part;
                let whole = begins(from) && ends(to);
                let selected = match shape {
                    Shape::Fraction { bar } => first.run < bar && last.run >= bar,
                    Shape::Row => first.run < from,
                    Shape::Root => whole && to > from,
                    Shape::Degree => whole,
                    Shape::Lower | Shape::Upper => whole && first.run < from,
                };
                let mut mark = Mark {
                    part: *part,
                    above: false,
                    below: false,
                    figures: None,
                };
                match shape {
                    _ if !selected => return None,
                    Shape::Fraction { bar } => {
                        mark.above = begins(from) && self.is_sum(from..bar);
                        mark.below = ends(to) && self.is_product(bar..to + 1);
                    }
                    Shape::Root => mark.below = self.is_product(from + 1..to + 1),
                    Shape::Row => {}
                    Shape::Degree => mark.figures = self.as_figures(part),
                    Shape::Lower | Shape::Upper => {
                        if self.stands_by_itself(part) {
                            return None;
                        }
                        mark.figures = self.as_figures(part);
                        mark.below = mark.figures.is_none() && self.is_long(from..to + 1);
                    }
                }
                Some(mark)
            })
            .collect()
    }

    /// The letters of some runs of a line, without those raised or lowered.
    fn main_letters(&self, runs: Range<usize>) -> Vec<char> {
        let height = |run: usize| self.runs[run].rect.height();
        let tallest = (runs.clone())
            .filter(|run| !self.runs[*run].tall)
            .map(height)
            .fold(0.0, f32::max);
        runs.filter(|run| self.runs[*run].tall || height(*run) > tallest * 0.85)
            .flat_map(|run| self.letters(run))
            .map(|letter| letter.character)
            .filter(|letter| !letter.is_whitespace() && !is_combining(*letter))
            .collect()
    }

    fn has_fraction(&self, runs: &Range<usize>) -> bool {
        (self.parts_from(runs.start))
            .take_while(|part| part.from < runs.end)
            .any(|part| matches!(part.shape, Shape::Fraction { .. }) && part.to < runs.end)
    }

    /// Whether a numerator needs brackets on one line.
    fn is_sum(&self, runs: Range<usize>) -> bool {
        let letters = self.main_letters(runs.clone());
        let sign = |letter: &char| "+-−±∓=,<>≤≥∼".contains(*letter);
        self.has_fraction(&runs) || letters.iter().skip(1).any(sign) && !is_bracketed(&letters)
    }

    /// Whether a denominator, or what a root covers, does.
    fn is_product(&self, runs: Range<usize>) -> bool {
        let letters = self.main_letters(runs.clone());
        let number = (letters.iter()).all(|letter| letter.is_ascii_digit() || *letter == '.');
        let derivative = letters.len() == 2 && "∂dδ𝑑∇√".contains(letters[0]);
        self.has_fraction(&runs)
            || letters.len() > 1 && !number && !derivative && !is_bracketed(&letters)
    }

    /// Whether an index, an exponent or a limit does.
    fn is_long(&self, runs: Range<usize>) -> bool {
        let letters = runs.clone().flat_map(|run| self.letters(run));
        let letters: Vec<char> = (letters.map(|letter| letter.character))
            .filter(|letter| !letter.is_whitespace() && !is_combining(*letter))
            .collect();
        let number = letters.iter().all(char::is_ascii_digit);
        letters.len() > 1 && !number && !is_bracketed(&letters)
    }

    /// Whether raised letters say what they are: primes and marks of
    /// notes, and the end of "1st".
    fn stands_by_itself(&self, part: &Part) -> bool {
        let letters = || (part.from..part.to + 1).flat_map(|run| self.letters(run));
        let ordinal = || {
            let before = part
                .from
                .checked_sub(1)
                .and_then(|run| self.letters(run).last());
            let ending: String = letters().map(|letter| letter.character).collect();
            before.is_some_and(|letter| letter.character.is_ascii_digit())
                && matches!(&*ending, "st" | "nd" | "rd" | "th" | "er" | "e" | "o" | "a")
        };
        part.shape == Shape::Upper
            && (letters().all(|letter| HIGH.contains(letter.character)) || ordinal())
    }

    /// Raised or lowered figures as the characters that are: ten to the
    /// third is not a hundred and three.
    fn as_figures(&self, part: &Part) -> Option<String> {
        let letters = self.letters(part.from);
        if part.from != part.to || letters.len() > 6 {
            return None;
        }
        let figures = match part.shape {
            Shape::Upper | Shape::Degree => UPPER,
            _ => LOWER,
        };
        (letters.iter())
            .map(|letter| {
                let at = FIGURES
                    .chars()
                    .position(|other| other == letter.character)?;
                figures.chars().nth(at)
            })
            .collect()
    }
}
