//! Accents that TeX sets as letters of their own, above the letter they
//! belong to and before it in the page.

use crate::geometry::Quad;
use crate::text::{TextChar, TextLayout};

/// Accents by themselves, and as marks that follow their letter.
const MARKS: &[(char, char)] = &[
    ('\u{02c6}', '\u{302}'),
    ('\u{02dc}', '\u{303}'),
    ('\u{00af}', '\u{304}'),
    ('\u{02c9}', '\u{304}'),
    ('\u{02d8}', '\u{306}'),
    ('\u{02d9}', '\u{307}'),
    ('\u{00a8}', '\u{308}'),
    ('\u{02da}', '\u{30a}'),
    ('\u{02c7}', '\u{30c}'),
    ('\u{20d7}', '\u{20d7}'),
    // MathML writes a hat and a tilde this way.
    ('^', '\u{302}'),
    ('~', '\u{303}'),
];

fn mark(character: char) -> Option<char> {
    let (_, mark) = MARKS.iter().find(|(accent, _)| *accent == character)?;
    Some(*mark)
}

/// Whether a character sits on the one before it.
pub(super) fn is_combining(character: char) -> bool {
    matches!(character, '\u{300}'..='\u{36f}' | '\u{20d0}'..='\u{20f0}')
}

/// How far the middle of `letter` is from that of an accent that sits on
/// it.
fn sits_on(accent: &TextChar, letter: &TextChar) -> Option<f32> {
    let (over, under) = (accent.quad.bounds(), letter.quad.bounds());
    let size = letter.size.max(accent.size);
    let shared = over.x1.min(under.x1) - over.x0.max(under.x0);
    let below = letter.origin.y - accent.origin.y;
    let sits = letter.character.is_alphanumeric()
        && mark(letter.character).is_none()
        && shared > over.width().min(under.width()) * 0.4
        && below > size * -0.2
        && below < size * 0.75;
    sits.then(|| (over.center().x - under.center().x).abs() + (below / 2.0).abs())
}

/// The mark for an accent on `letter`, without a width of its own.
fn mark_on(letter: &TextChar, mark: char) -> TextChar {
    let quad = letter.quad;
    TextChar {
        character: mark,
        quad: Quad {
            ul: quad.ur,
            ll: quad.lr,
            ..quad
        },
        ..*letter
    }
}

/// The text with each such accent right after its letter; `None` where
/// there are none.
pub(super) fn placed(text: &TextLayout) -> Option<TextLayout> {
    let is_accent = |char: &TextChar| mark(char.character).is_some();
    if !(text.lines.iter()).any(|line| line.chars.iter().any(is_accent)) {
        return None;
    }
    let mut lines = text.lines.clone();
    for line in 0..lines.len() {
        let mut at = 0;
        while at < lines[line].chars.len() {
            let accent = lines[line].chars[at];
            let Some(mark) = mark(accent.character) else {
                at += 1;
                continue;
            };
            // Its letter may be on a line of its own as far as the engine
            // can tell.
            let near = line.saturating_sub(1)..(line + 2).min(lines.len());
            let letter = near
                .flat_map(|line| (0..lines[line].chars.len()).map(move |at| (line, at)))
                .filter_map(|(line, at)| {
                    Some((sits_on(&accent, &lines[line].chars[at])?, line, at))
                })
                .min_by(|(a, ..), (b, ..)| a.total_cmp(b));
            let Some((_, on, letter)) = letter else {
                at += 1;
                continue;
            };
            let mark = mark_on(&lines[on].chars[letter], mark);
            lines[on].chars.insert(letter + 1, mark);
            // An accent behind its letter has moved on by one.
            let at = if on == line && letter < at {
                at + 1
            } else {
                at
            };
            lines[line].chars.remove(at);
        }
    }
    lines.retain(|line| !line.chars.is_empty());
    Some(TextLayout {
        lines,
        rules: text.rules.clone(),
        scanned: text.scanned,
    })
}
