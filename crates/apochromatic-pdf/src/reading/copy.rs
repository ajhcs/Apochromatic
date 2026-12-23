//! Selected text as it was written rather than as it was printed: words
//! broken at the end of a line are whole again, and lines run on as
//! paragraphs.

use super::build::SENTENCE_ENDS;
use super::linear::Mark;
use super::{PageText, Selection, overlap};

fn is_hyphen(character: char) -> bool {
    matches!(character, '-' | '\u{ad}' | '\u{2010}')
}

/// Chinese and Japanese, which put no space between words.
pub(super) fn is_unspaced(character: char) -> bool {
    matches!(character,
        '\u{2e80}'..='\u{30ff}' | '\u{31f0}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}

/// Goes on with `text` on a new line of the same paragraph.
fn run_on(text: &mut String, next: &str) {
    let next = next.trim_start();
    let mut ends = text.chars().rev();
    let (last, before) = (ends.next(), ends.next());
    let first = next.chars().next();
    if last.is_some_and(is_hyphen)
        && before.is_some_and(char::is_lowercase)
        && first.is_some_and(char::is_lowercase)
    {
        text.pop();
    } else if last.is_some_and(|last| !last.is_whitespace())
        && !(last.is_some_and(is_unspaced) && first.is_some_and(is_unspaced))
    {
        text.push(' ');
    }
    text.push_str(next);
}

fn new_paragraph(text: &mut String, next: &str, space: &str) {
    text.truncate(text.trim_end().len());
    if !text.is_empty() {
        text.push_str(space);
    }
    text.push_str(next.trim_start());
}

impl PageText {
    /// The selected text, in paragraphs.
    pub fn text(&self, selection: Selection) -> String {
        let mut text = String::new();
        let mut last: Option<usize> = None;
        let mut notation = self.notation(selection).into_iter().peekable();
        // The parts of equations the run at hand is in.
        let mut open: Vec<Mark> = Vec::new();
        for (run, range) in self.slices(selection) {
            // "a^T b", or b would be read as raised too.
            let ended = last.is_some() && open.iter().any(|mark| mark.runs_on(run - 1));
            open.retain(|mark| mark.holds(run));
            while let Some(mark) = notation.next_if(|mark| mark.starts_by(run)) {
                open.push(mark);
            }
            let marked = open.iter().any(|mark| mark.joins(run));
            let mut part = String::new();
            for mark in &open {
                mark.open(run, &mut part);
            }
            match (open.iter()).find_map(|mark| mark.figures(run)) {
                Some(figures) => part.push_str(figures),
                None => part.extend(self.letters(run)[range].iter().map(|l| l.character)),
            }
            for mark in &open {
                mark.close(run, &mut part);
            }
            let line = self.runs[run].line;
            match last {
                None => text.push_str(&part),
                Some(last) if last == line => {
                    let spaced = self.runs[run].spaced
                        && !marked
                        && !text.ends_with(|end: char| end.is_whitespace() || "([{".contains(end))
                        && !part.starts_with(|start: char| ",.;:!?)]}".contains(start));
                    let ended = ended
                        && part.starts_with(|c: char| c.is_alphabetic() || c.is_ascii_digit());
                    if spaced || ended {
                        text.push(' ');
                    }
                    text.push_str(&part);
                }
                Some(last) => {
                    let (before, after) = (&self.lines[last], &self.lines[line]);
                    if before.paragraph == after.paragraph {
                        if after.breaks {
                            new_paragraph(&mut text, &part, "\n");
                        } else {
                            run_on(&mut text, &part);
                        }
                    } else if self.goes_on_in_next_column(last, line, &text) {
                        run_on(&mut text, &part);
                    } else {
                        new_paragraph(&mut text, &part, "\n\n");
                    }
                }
            }
            last = Some(line);
        }
        tidy(&text).trim().to_owned()
    }

    /// Whether a sentence cut off at the foot of a column goes on at the
    /// top of the next, on `line`.
    fn goes_on_in_next_column(&self, last: usize, line: usize, text: &str) -> bool {
        let (before, after) = (self.lines[last].block, self.lines[line].block);
        if before == after {
            return false;
        }
        let (before, after) = (&self.blocks[before], &self.blocks[after]);
        before.turn == after.turn
            && after.rect.x0 > before.rect.x0 + before.rect.width() * 0.6
            && overlap(before.rect.y0, before.rect.y1, after.rect.y0, after.rect.y1) > 0.0
            && self.lines[line].rect.x0 - after.rect.x0 < self.em * 0.7
            && !text.trim_end().ends_with(SENTENCE_ENDS)
    }
}

/// The text of pages that follow each other, with the sentences and words
/// the page break cut in two whole again.
pub fn join_pages(pages: impl IntoIterator<Item = String>) -> String {
    let mut text = String::new();
    for page in pages {
        let page = page.trim();
        if page.is_empty() {
            continue;
        }
        // A sentence goes on in small letters; anything else that starts a
        // page is a heading, a header or a new paragraph.
        let goes_on = page.starts_with(|first: char| first.is_lowercase() || is_unspaced(first))
            && !text.ends_with(SENTENCE_ENDS);
        if text.is_empty() {
            text.push_str(page);
        } else if goes_on {
            run_on(&mut text, page);
        } else {
            new_paragraph(&mut text, page, "\n\n");
        }
    }
    text
}

/// Accents that TeX's older fonts set as letters of their own, with the
/// letters they go on and what the two make.
const ACCENTS: &[(char, &str, &str)] = &[
    (
        '\u{02c7}',
        "CDELNRSTZcdelnrstzGgAaIiOoUuıȷ",
        "ČĎĚĽŇŘŠŤŽčďěľňřšťžǦǧǍǎǏǐǑǒǓǔǐǰ",
    ),
    (
        '\u{00b4}',
        "AEIOUYaeiouyCcLlNnRrSsZzı",
        "ÁÉÍÓÚÝáéíóúýĆćĹĺŃńŔŕŚśŹźí",
    ),
    ('\u{02da}', "AaUu", "ÅåŮů"),
    ('\u{00a8}', "AEIOUYaeiouyı", "ÄËÏÖÜŸäëïöüÿï"),
    (
        '\u{02c6}',
        "AEIOUaeiouCcGgHhJjSsWwYyıȷ",
        "ÂÊÎÔÛâêîôûĈĉĜĝĤĥĴĵŜŝŴŵŶŷîĵ",
    ),
    ('\u{02dc}', "ANOanoIiUuı", "ÃÑÕãñõĨĩŨũĩ"),
    ('\u{00af}', "AEIOUaeiouı", "ĀĒĪŌŪāēīōūī"),
];

fn accented(accent: char, letter: char) -> Option<char> {
    let (_, letters, made) = ACCENTS.iter().find(|(mark, ..)| *mark == accent)?;
    let at = letters.chars().position(|other| other == letter)?;
    made.chars().nth(at)
}

/// Takes ligatures apart and puts accents on their letters.
pub(super) fn tidy(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    let mut tidy = String::with_capacity(text.len());
    let mut at = 0;
    while at < characters.len() {
        let character = characters[at];
        let next = characters.get(at + 1).copied();
        at += 1;
        if let Some(ligature) = match character {
            '\u{fb00}' => Some("ff"),
            '\u{fb01}' => Some("fi"),
            '\u{fb02}' => Some("fl"),
            '\u{fb03}' => Some("ffi"),
            '\u{fb04}' => Some("ffl"),
            '\u{fb05}' | '\u{fb06}' => Some("st"),
            // A hyphen for a break that is no longer there.
            '\u{ad}' => Some(""),
            // Tall brackets come in pieces, the top one first.
            '⎛' => Some("("),
            '⎞' => Some(")"),
            '⎡' => Some("["),
            '⎤' => Some("]"),
            '⎧' => Some("{"),
            '⎫' => Some("}"),
            // The braces over and under a sum say nothing by themselves.
            '⏞' | '⏟' => Some(if tidy.ends_with(' ') && next == Some(' ') {
                at += 1;
                ""
            } else {
                ""
            }),
            '⎜' | '⎝' | '⎟' | '⎠' | '⎢' | '⎣' | '⎥' | '⎦' | '⎨' | '⎩' | '⎪' | '⎬' | '⎭' => {
                Some("")
            }
            _ => None,
        } {
            tidy.push_str(ligature);
            continue;
        }
        // An accent in the place of an apostrophe: it´s.
        let after_letter = tidy.ends_with(|last: char| last.is_ascii_alphabetic());
        if character == '\u{b4}' && after_letter && is_contraction(&characters[at..]) {
            tidy.push('\'');
            continue;
        }
        // TeX sets the accent before its letter, others after it.
        if let Some(made) = next.and_then(|next| accented(character, next)) {
            tidy.push(made);
            at += 1;
            continue;
        }
        let last_word_letter = next.is_none_or(|next| !next.is_alphabetic());
        if last_word_letter
            && let Some(made) = (tidy.chars().last()).and_then(|last| accented(character, last))
        {
            tidy.pop();
            tidy.push(made);
            continue;
        }
        tidy.push(character);
    }
    tidy
}

/// Whether what follows an apostrophe is the end of a word such as "it's"
/// or "we'll".
fn is_contraction(rest: &[char]) -> bool {
    let word: String = (rest.iter())
        .take_while(|character| character.is_alphabetic())
        .take(3)
        .collect();
    matches!(word.as_str(), "s" | "t" | "m" | "d" | "re" | "ve" | "ll")
}
