//! From placed letters to runs, lines, paragraphs and blocks.
//!
//! Columns are found by the empty bands between them: a region of the page
//! is cut along its widest band, again and again, until none is left.
//! Sizes given as a number of ems are in terms of the page's body text.

use std::ops::Range;

use super::accents::{self, is_combining};
use super::copy::is_unspaced;
use super::math::{self, Side};
use super::order::Order;
use super::stacks::{self, Stacked};
use super::{Block, Letter, Line, PageText, Run, Shape, Turn, overlap, union_all};
use crate::geometry::{Point, Quad, Rect, Size};
use crate::text::{TextChar, TextLayout};

/// Letters farther apart than this, in ems, are in runs of their own.
const RUN_GAP: f32 = 0.8;
/// The same where there is a space between them.
const RUN_SPACE: f32 = 1.0;
/// Runs farther apart than this, in ems, have a space between them, as
/// MuPDF has it for letters.
const SPACE: f32 = 0.15;
/// Punctuation a sentence can end on.
pub(super) const SENTENCE_ENDS: &[char] = &[
    '.', '!', '?', ':', '"', '\'', ')', ']', '”', '’', '。', '！', '？',
];

/// A run on its way to a line, or a group of runs that stands in for them
/// while lines are formed.
#[derive(Debug, Clone)]
pub(super) struct Piece {
    /// Tells pieces apart.
    pub id: usize,
    pub letters: Range<usize>,
    pub rect: Rect,
    pub first: char,
    pub turn: Turn,
    pub tilted: bool,
    pub background: bool,
    pub rtl: bool,
    pub tall: bool,
    /// Carries limits: a sum, an integral, or a word such as "lim".
    pub operator: bool,
    pub bracket: Option<Side>,
    /// A space separates it from the piece before.
    pub spaced: bool,
    /// The rows of runs a group stands for, in reading order.
    pub rows: Vec<Vec<Piece>>,
    /// What the rows are, in a group.
    pub stacked: Option<Stacked>,
    /// The height that decides a group's line when its box is lopsided.
    pub axis: Option<f32>,
}

impl Piece {
    /// Whether it is or ends in a tall closing bracket.
    pub fn closes(&self) -> bool {
        self.bracket == Some(Side::Close)
            || self.tall && matches!(self.first, '|' | '‖' | '∥')
            || (self.rows.last())
                .and_then(|row| row.last())
                .is_some_and(|last| self.stacked == Some(Stacked::Matrix) && last.closes())
    }

    pub fn mid_y(&self) -> f32 {
        (self.rect.y0 + self.rect.y1) / 2.0
    }
}

pub(super) fn median(mut values: Vec<f32>, fallback: f32) -> f32 {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(fallback)
}

pub(super) fn page_text(text: &TextLayout, page: Size) -> PageText {
    let placed = accents::placed(text);
    let text = placed.as_ref().unwrap_or(text);
    let mut letters = Vec::new();
    let mut pieces = Vec::new();
    for line in &text.lines {
        split_line(&line.chars, &mut letters, &mut pieces);
    }
    let em = body_size(&pieces);
    // The bars of fractions, for each way text may read.
    let bars: [Vec<Rect>; 4] = std::array::from_fn(|turn| {
        let turn = Turn(turn as u8);
        if text.scanned || !pieces.iter().any(|piece| piece.turn == turn) {
            return Vec::new();
        }
        let upright = text.rules.iter().map(|rule| turn.upright_rect(rule));
        stacks::bars(upright, &pieces, em)
    });
    let mut pieces = split_at_scripts(pieces, &letters, &bars, em);
    // Word sets tall brackets and sums in a larger size of the same font.
    for piece in &mut pieces {
        let alone = piece.letters.len() == 1 && !piece.tall && !piece.tilted;
        let bounds = piece
            .turn
            .upright_rect(&letters[piece.letters.start].quad.bounds());
        if alone && bounds.height() > em * 1.25 {
            piece.bracket = math::side(piece.first);
            piece.operator = math::is_operator(piece.first);
            if piece.bracket.is_some() || piece.operator {
                piece.rect = bounds;
                piece.tall = true;
            }
            piece.tall |= piece.first == '√';
        }
    }
    let body = body_turn(&pieces);
    find_background(&mut pieces, &letters, body, em, page);

    let mut laid = Laid {
        letters: &letters,
        scanned: text.scanned,
        em,
        text: PageText {
            em,
            ..PageText::default()
        },
    };
    let (background, foreground): (Vec<Piece>, Vec<Piece>) =
        pieces.into_iter().partition(|piece| piece.background);
    // The way most of the page reads comes first.
    for quarter in 0..4 {
        let turn = Turn((body.0 + quarter) & 3);
        let turned = foreground.iter().filter(|piece| piece.turn == turn);
        let bars = &bars[usize::from(turn.0)];
        let turned = stacks::group_stacks(turned.cloned().collect(), bars, em);
        let turned = math::group_limits(turned, em);
        let mut turned = math::group_rows(turned, em);
        let shrink = join_leaders(&mut turned, &letters, em);
        let frame = if turn.0.is_multiple_of(2) {
            page
        } else {
            Size::new(page.height, page.width)
        };
        for mut block in partition(turned, em, frame, 0) {
            for piece in &mut block {
                if let Some((_, rect)) = shrink.iter().find(|(id, _)| *id == piece.id) {
                    piece.rect = *rect;
                }
            }
            laid.block(block, turn, false);
        }
    }
    for piece in background {
        let turn = piece.turn;
        laid.block(vec![piece], turn, true);
    }
    laid.finish()
}

/// The size most letters have.
fn body_size(pieces: &[Piece]) -> f32 {
    let mut sizes: Vec<(f32, usize)> = pieces
        .iter()
        .filter(|piece| !piece.tilted && !piece.tall)
        .map(|piece| (piece.rect.height(), piece.letters.len()))
        .collect();
    sizes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = sizes.iter().map(|(_, count)| count).sum::<usize>() / 2;
    let mut seen = 0;
    sizes
        .iter()
        .find(|(_, count)| {
            seen += count;
            seen > half
        })
        .map_or(12.0, |(size, _)| *size)
        .max(0.1)
}

/// The way most letters read.
fn body_turn(pieces: &[Piece]) -> Turn {
    let count = |turn: &u8| -> usize {
        let turned = pieces.iter().filter(|piece| piece.turn == Turn(*turn));
        turned.map(|piece| piece.letters.len()).sum()
    };
    // Of equals the last wins, which is an ordinary page here.
    Turn((0..4).rev().max_by_key(count).unwrap_or(0))
}

/// Reads right to left by itself.
fn is_rtl(character: char) -> bool {
    matches!(character,
        '\u{0590}'..='\u{08ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// The parts of a ligature share its width: MuPDF gives it all to the
/// first.
fn share_ligatures(chars: &[TextChar]) -> Vec<TextChar> {
    let mut shared = chars.to_vec();
    let width = |quad: &Quad| (quad.ur.x - quad.ul.x).hypot(quad.ur.y - quad.ul.y);
    let mut at = 0;
    while at < chars.len() {
        let parts = chars[at + 1..]
            .iter()
            .take_while(|char| char.character.is_ascii_alphabetic() && width(&char.quad) < 1e-3)
            .count();
        let whole = chars[at].quad;
        if parts > 0 && matches!(chars[at].character, 'f' | 's') && width(&whole) > 0.0 {
            let along = |a: Point, b: Point, part: usize| {
                let share = part as f32 / (parts + 1) as f32;
                Point::new(a.x + (b.x - a.x) * share, a.y + (b.y - a.y) * share)
            };
            for part in 0..=parts {
                shared[at + part].quad = Quad {
                    ul: along(whole.ul, whole.ur, part),
                    ur: along(whole.ul, whole.ur, part + 1),
                    ll: along(whole.ll, whole.lr, part),
                    lr: along(whole.ll, whole.lr, part + 1),
                };
            }
        }
        at += parts + 1;
    }
    shared
}

/// The way a line reads, and whether that is off a quarter turn.
fn direction(chars: &[TextChar]) -> (Turn, bool) {
    let center = |char: &TextChar| char.quad.bounds().center();
    let (first, last) = (center(&chars[0]), center(&chars[chars.len() - 1]));
    let travel = (last.x - first.x, last.y - first.y);
    // Only letters: MuPDF slants the space before a letter set lower.
    let letters = chars.iter().filter(|char| is_ink(char.character));
    let (mut x, mut y) = letters.fold((0.0, 0.0), |(x, y), char| {
        let quad = &char.quad;
        (x + quad.ur.x - quad.ul.x, y + quad.ur.y - quad.ul.y)
    });
    // Letters that follow each other downwards while each stands upright:
    // vertical Chinese and Japanese, but not the dots of a matrix.
    let vertical = chars.iter().any(|char| is_unspaced(char.character));
    let across = travel.0 * x + travel.1 * y;
    let down = travel.1 * x - travel.0 * y;
    if vertical && across.abs() < down.abs() * 0.2 || (x, y) == (0.0, 0.0) {
        (x, y) = travel;
    }
    if (x, y) == (0.0, 0.0) {
        x = 1.0;
    }
    let quarter = y.atan2(x) / std::f32::consts::FRAC_PI_2;
    (Turn::of(x, y), (quarter - quarter.round()).abs() > 0.01)
}

/// A letter's box as tall as its font size makes it: how far a font says
/// it reaches up and down is often far more.
fn letter_rect(char: &TextChar, turn: Turn, tilted: bool) -> Rect {
    let mut rect = turn.upright_rect(&char.quad.bounds());
    let baseline = turn.upright(char.origin).y;
    let (above, below) = (baseline - rect.y0, rect.y1 - baseline);
    let size = char.size;
    // Letters of vertical writing do not stand on a baseline; it runs
    // through their middle.
    let centered = (above - below).abs() < size * 0.15;
    if tilted || char.tall || centered || size <= 0.0 || above <= 0.0 || below < -0.01 * size {
        return rect;
    }
    let (above, below) = if above < size * 0.6 {
        (size * 0.75, size * 0.2)
    } else {
        (above.min(size * 0.8), below.min(size * 0.22))
    };
    (rect.y0, rect.y1) = (baseline - above, baseline + below);
    rect
}

/// Whether a character marks the paper. Fonts without names for their
/// letters give codes in the place of characters, control codes too.
fn is_ink(character: char) -> bool {
    !character.is_whitespace()
}

/// Says something about the letters around it but is none itself. Browsers
/// put spaces of no width into equations, far from any letter.
fn is_mark(character: char) -> bool {
    matches!(
        character,
        '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{fe00}'..='\u{fe0f}'
    )
}

/// A run being put together from the characters of a line.
struct Open {
    chars: Range<usize>,
    rect: Rect,
    /// Letters that went on to the right, less those to the left.
    forward: i32,
    spaced: bool,
}

/// Splits a line of the engine where the size, baseline or direction
/// changes and at wide gaps, and drops the spaces at the ends.
fn split_line(chars: &[TextChar], letters: &mut Vec<Letter>, pieces: &mut Vec<Piece>) {
    let chars: Vec<TextChar> = (chars.iter().copied())
        .filter(|char| !is_mark(char.character))
        .collect();
    let ink = |char: &TextChar| is_ink(char.character);
    let (Some(from), Some(to)) = (chars.iter().position(ink), chars.iter().rposition(ink)) else {
        return;
    };
    let chars = share_ligatures(&chars[from..=to]);
    let (turn, tilted) = direction(&chars);

    let mut runs: Vec<Open> = Vec::new();
    for (at, char) in chars.iter().enumerate().filter(|(_, char)| ink(char)) {
        if is_combining(char.character)
            && let Some(run) = runs.last_mut()
        {
            run.chars.end = at + 1;
            continue;
        }
        let rect = letter_rect(char, turn, tilted);
        let spaced = runs.last().is_some_and(|run| run.chars.end < at);
        if let Some(run) = runs.last_mut()
            && continues(run, &chars, at, turn, tilted)
        {
            let last = letter_rect(&chars[run.chars.end - 1], turn, tilted);
            let step = rect.center().x - last.center().x;
            if step.abs() > char.size * 0.05 {
                run.forward += if step > 0.0 { 1 } else { -1 };
            }
            run.rect = run.rect.union(&rect);
            run.chars.end = at + 1;
        } else {
            runs.push(Open {
                chars: at..at + 1,
                rect,
                forward: 0,
                spaced,
            });
        }
    }
    for run in runs {
        let chars = &chars[run.chars];
        let start = letters.len();
        letters.extend(chars.iter().map(|char| Letter {
            character: char.character,
            quad: char.quad,
        }));
        let first = chars[0].character;
        let strong = chars.iter().find(|char| char.character.is_alphabetic());
        pieces.push(Piece {
            id: start,
            letters: start..letters.len(),
            rect: run.rect,
            first,
            turn,
            tilted,
            background: false,
            rtl: match run.forward {
                0 => strong.is_some_and(|char| is_rtl(char.character)),
                forward => forward < 0,
            },
            tall: chars[0].tall,
            operator: if chars[0].tall || chars.len() == 1 && math::is_operator(first) {
                math::is_operator(first)
            } else {
                let letters = chars.iter().map(|char| char.character);
                math::is_limit_word(letters.clone()) || math::is_arrow(letters)
            },
            bracket: chars[0].tall.then(|| math::side(first)).flatten(),
            spaced: run.spaced,
            rows: Vec::new(),
            stacked: None,
            axis: None,
        });
    }
}

/// Whether the character `at` belongs to the run before it.
fn continues(run: &Open, chars: &[TextChar], at: usize, turn: Turn, tilted: bool) -> bool {
    let (last, next) = (&chars[run.chars.end - 1], &chars[at]);
    if last.tall != next.tall || last.tall && !math::stacks(last.character, next.character) {
        return false;
    }
    let size = last.size.max(next.size).max(1.0);
    // What has a limit is a run of its own.
    if math::is_operator(last.character) || math::is_operator(next.character) {
        return false;
    }
    let word = &chars[run.chars.clone()];
    let ended = !next.character.is_alphabetic() || run.chars.end < at;
    if ended && math::is_limit_word(word.iter().map(|char| char.character)) {
        return false;
    }
    // MuPDF adds no space after the signs of mathematics.
    let sign = matches!(last.character,
        '\u{2100}'..='\u{2bff}' | '\u{1d400}'..='\u{1d7ff}' | '\u{f000}'..='\u{f8ff}');
    if sign && !tilted && run.chars.end == at {
        let gap = letter_rect(next, turn, false).x0 - letter_rect(last, turn, false).x1;
        if gap > size * SPACE {
            return false;
        }
    }
    if !tilted {
        let (was, is) = (turn.upright(last.origin).y, turn.upright(next.origin).y);
        // Vertical writing sets letters at any height of its lines.
        let stands = turn.upright_rect(&next.quad.bounds()).y0 < is - size * 0.1;
        if stands && (was - is).abs() > size * 0.12 || last.size.min(next.size) < size * 0.88 {
            return false;
        }
    }
    let (was, is) = (
        letter_rect(last, turn, tilted),
        letter_rect(next, turn, tilted),
    );
    let step = is.center().x - was.center().x;
    let turned_back =
        step.abs() > size * 0.1 && run.forward != 0 && (step > 0.0) != (run.forward > 0);
    let gap = (is.x0 - was.x1).max(was.x0 - is.x1) / size;
    let widest = if run.chars.end < at {
        RUN_SPACE
    } else {
        RUN_GAP
    };
    !turned_back && (tilted || gap <= widest)
}

/// Splits runs where another piece stands in a gap of theirs, such as the
/// exponent in "f²(x)", which the engine gives as "f (x)" and a "2", and
/// where the bar of a fraction above or below them ends.
fn split_at_scripts(
    pieces: Vec<Piece>,
    letters: &[Letter],
    bars: &[Vec<Rect>; 4],
    em: f32,
) -> Vec<Piece> {
    let mut scripts: Vec<(Turn, Rect)> = pieces
        .iter()
        .filter(|piece| !piece.tilted && piece.rect.width() < em * 3.0)
        .map(|piece| (piece.turn, piece.rect))
        .collect();
    if scripts.is_empty() {
        return pieces;
    }
    scripts.sort_by(|(_, a), (_, b)| a.y0.total_cmp(&b.y0));
    let mut split = Vec::with_capacity(pieces.len());
    for piece in pieces {
        if piece.letters.len() < 2 || piece.tilted || piece.tall {
            split.push(piece);
            continue;
        }
        let rect = piece.rect;
        let from = scripts.partition_point(|(_, script)| script.y0 < rect.y0 - em);
        let near: Vec<Rect> = (scripts[from..].iter())
            .take_while(|(_, script)| script.y0 < rect.y1)
            .filter(|(turn, script)| {
                *turn == piece.turn
                    && (script.height() - rect.height()).abs() > rect.height() * 0.1
                    && script.x0 > rect.x0
                    && script.x1 < rect.x1
                    && script.y1 > rect.y0
            })
            .map(|(_, script)| *script)
            .collect();
        let ends: Vec<f32> = (bars[usize::from(piece.turn.0)].iter())
            .filter(|bar| {
                let apart = (bar.center().y - piece.mid_y()).abs();
                apart < em * 1.5 && bar.x1 > rect.x0 && bar.x0 < rect.x1
            })
            .flat_map(|bar| [bar.x0, bar.x1])
            .collect();
        if near.is_empty() && ends.is_empty() {
            split.push(piece);
            continue;
        }
        let upright = |at: usize| piece.turn.upright_rect(&letters[at].quad.bounds());
        let ink = |at: &usize| is_ink(letters[*at].character);
        let cut = |start: usize, end: usize, spaced: bool| {
            let bounds: Vec<Rect> = (start..end).filter(ink).map(upright).collect();
            let across = union_all(&bounds);
            Piece {
                id: start,
                letters: start..end,
                rect: Rect::new(across.x0, rect.y0, across.x1, rect.y1),
                first: letters[start].character,
                spaced,
                ..piece.clone()
            }
        };
        let mut start = piece.letters.start;
        let mut spaced = piece.spaced;
        let mut last = start;
        for at in piece.letters.clone().skip(1).filter(ink) {
            let (a, b) = (upright(last), upright(at));
            let (left, right) = if b.x0 >= a.x1 {
                (a.x1, b.x0)
            } else {
                (b.x1, a.x0)
            };
            let between = |script: &Rect| {
                let middle = script.center().x;
                middle > left && middle < right && right - left > script.width() * 0.7
            };
            // A bar is a little longer than what it is for.
            let slack = em * 0.1;
            let ends_here = |end: &f32| right > left && *end > left - slack && *end < right + slack;
            if near.iter().any(between) || ends.iter().any(ends_here) {
                split.push(cut(start, last + 1, spaced));
                (start, spaced) = (at, false);
            }
            last = at;
        }
        if start == piece.letters.start {
            split.push(piece);
        } else {
            split.push(cut(start, piece.letters.end, spaced));
        }
    }
    split
}

/// Marks watermarks set large behind the text and stamps in the margin,
/// such as arXiv's. Headings, large brackets and tilted labels are neither.
fn find_background(pieces: &mut [Piece], letters: &[Letter], body: Turn, em: f32, page: Size) {
    let level: Vec<Rect> = pieces
        .iter()
        .filter(|piece| piece.turn == body && !piece.tilted)
        .map(|piece| piece.rect)
        .collect();
    let text = union_all(&level);
    for piece in pieces.iter_mut().filter(|piece| !piece.tall) {
        // Everything here is in the frame the body text is upright in.
        let on_page = piece.turn.rect_on_page(&piece.rect);
        let rect = body.upright_rect(&on_page);
        let extent = (on_page.width() / page.width).max(on_page.height() / page.height);
        let shared = |other: &Rect| {
            (
                overlap(rect.x0, rect.x1, other.x0, other.x1),
                overlap(rect.y0, rect.y1, other.y0, other.y1),
            )
        };
        piece.background = if piece.tilted {
            let quad = letters[piece.letters.start].quad;
            let height = (quad.ul.x - quad.ll.x).hypot(quad.ul.y - quad.ll.y);
            let behind = || {
                let over = level.iter().map(shared);
                over.filter(|(x, y)| *x > 0.0 && *y > 0.0).count() >= 2
            };
            (extent > 0.34 || height > em * 3.5) && (extent > 0.42 || behind())
        } else if piece.turn == body {
            // As large as the title of a poster, with lines through it.
            let through = |other: &&Rect| {
                let (x, y) = shared(other);
                other.height() < em * 2.0 && x > other.width() * 0.2 && y > other.height() * 0.3
            };
            rect.height() > em * 3.8
                && piece.letters.len() <= 24
                && level.iter().filter(through).count() >= 2
        } else {
            piece.turn.0 % 2 != body.0 % 2
                && !level.is_empty()
                && (rect.x1 < text.x0 - em * 0.4 || rect.x0 > text.x1 + em * 0.4)
        };
    }
}

/// Stretches the dots between an entry of a table of contents and its page
/// number until they touch both. Set in a grid, they look like columns.
/// Returns the boxes they had.
fn join_leaders(pieces: &mut [Piece], letters: &[Letter], em: f32) -> Vec<(usize, Rect)> {
    let dots = |piece: &Piece| {
        let letters = &letters[piece.letters.clone()];
        let dot = |letter: &Letter| matches!(letter.character, '.' | '·' | '…' | '_' | ' ');
        piece.rows.is_empty() && letters.iter().all(dot)
    };
    if pieces.iter().filter(|piece| dots(piece)).count() < 2 {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..pieces.len()).collect();
    order.sort_by(|a, b| by_height(&pieces[*a].rect, &pieces[*b].rect));
    let mut boxes = Vec::new();
    let mut from = 0;
    while from < order.len() {
        let top = pieces[order[from]].rect.y0;
        let level = |index: &usize| pieces[*index].rect.y0 <= top + em * 0.3;
        let count = order[from..].partition_point(level);
        let mut line = order[from..from + count].to_vec();
        from += count;
        line.sort_by(|a, b| pieces[*a].rect.x0.total_cmp(&pieces[*b].rect.x0));
        let mut at = 0;
        while at < line.len() {
            let near =
                |a: usize, b: usize| pieces[line[b]].rect.x0 - pieces[line[a]].rect.x1 < em * 4.0;
            let mut end = at;
            while end < line.len() && dots(&pieces[line[end]]) && (end == at || near(end - 1, end))
            {
                end += 1;
            }
            let leader = &line[at..end];
            let count: usize = (leader.iter())
                .map(|index| pieces[*index].letters.len())
                .sum();
            // Page numbers are short, and nothing else follows the dots.
            let number = end < line.len()
                && end > at
                && near(end - 1, end)
                && pieces[line[end]].letters.len() <= 6;
            if count < 3 || !number || at == 0 {
                at = end.max(at + 1);
                continue;
            }
            let mut left = pieces[line[at - 1]]
                .rect
                .x1
                .max(pieces[line[at]].rect.x0 - em * 4.0);
            for index in at..end {
                let next = pieces[line[index + 1]].rect.x0;
                let piece = &mut pieces[line[index]];
                boxes.push((piece.id, piece.rect));
                piece.rect.x0 = left.min(piece.rect.x0);
                piece.rect.x1 = next.max(piece.rect.x1);
                left = piece.rect.x1;
            }
            at = end;
        }
    }
    boxes
}

/// Spans that touch, joined, from the first to the last.
fn bands(spans: impl Iterator<Item = (f32, f32)>) -> Vec<(f32, f32)> {
    let mut spans: Vec<(f32, f32)> = spans.collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut bands: Vec<(f32, f32)> = Vec::new();
    for (start, end) in spans {
        match bands.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => bands.push((start, end)),
        }
    }
    bands
}

/// The middle of the tallest empty band across the page.
fn row_cut(pieces: &[Piece], em: f32, frame: Size) -> Option<f32> {
    let rows = bands(pieces.iter().map(|piece| (piece.rect.y0, piece.rect.y1)));
    let least = (em * 1.45).max(frame.height * 0.014);
    rows.windows(2)
        .map(|pair| (pair[1].0 - pair[0].1, (pair[0].1 + pair[1].0) / 2.0))
        .filter(|(gap, _)| *gap > least)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, cut)| cut)
}

/// The narrowest gutter there can be between columns.
fn least_gutter(em: f32, frame: Size) -> f32 {
    (em * 0.9).max(frame.width * 0.0145)
}

/// The middle of the best gutter between two columns.
fn column_cut<'a>(
    pieces: impl Iterator<Item = &'a Piece> + Clone,
    em: f32,
    frame: Size,
) -> Option<f32> {
    let rects = pieces.map(|piece| &piece.rect);
    if rects.clone().count() < 6 {
        return None;
    }
    let bounds = union_all(rects.clone());
    if bounds.height() < em * 3.8 || bounds.width() < frame.width * 0.42 {
        return None;
    }
    let columns = bands(rects.clone().map(|rect| (rect.x0, rect.x1)));
    let mut best = None;
    let mut best_score = 0.0;
    for pair in columns.windows(2) {
        let gap = pair[1].0 - pair[0].1;
        if gap < least_gutter(em, frame) {
            continue;
        }
        let cut = (pair[0].1 + pair[1].0) / 2.0;
        let side = |left: bool| {
            let side = rects.clone().filter(|rect| (rect.x1 <= cut) == left);
            let bounds = union_all(side.clone());
            let column = side.count() >= 3
                && bounds.width() >= frame.width * 0.16
                && bounds.height() >= em * 2.5;
            column.then_some(bounds)
        };
        let (Some(left), Some(right)) = (side(true), side(false)) else {
            continue;
        };
        if overlap(left.y0, left.y1, right.y0, right.y1) < em * 2.0 {
            continue;
        }
        let (left, right) = (left.width(), right.width());
        let score = gap * (0.5 + left.min(right) / left.max(right));
        if score > best_score {
            best_score = score;
            best = Some(cut);
        }
    }
    best
}

fn by_height(a: &Rect, b: &Rect) -> std::cmp::Ordering {
    a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0))
}

/// Pieces level with each other, before anything is known of columns.
fn provisional_lines(pieces: &[Piece], em: f32) -> Vec<Vec<&Piece>> {
    let mut sorted: Vec<&Piece> = pieces.iter().collect();
    sorted.sort_by(|a, b| by_height(&a.rect, &b.rect));
    let mut lines: Vec<(f32, f32, Vec<&Piece>)> = Vec::new();
    for piece in sorted {
        let (y0, y1) = (piece.rect.y0, piece.rect.y1);
        let level = lines
            .iter_mut()
            .rev()
            .take_while(|(_, bottom, _)| y0 <= *bottom + em * 0.5)
            .find(|(top, bottom, _)| {
                let least = (y1 - y0).min(bottom - top);
                overlap(*top, *bottom, y0, y1) >= least * 0.45
                    || (piece.mid_y() - (top + bottom) / 2.0).abs() <= em * 0.35
            });
        match level {
            Some((top, bottom, line)) => {
                line.push(piece);
                if y1 - y0 <= em * 2.0 {
                    (*top, *bottom) = (top.min(y0), bottom.max(y1));
                }
            }
            None => lines.push((y0, y1, vec![piece])),
        }
    }
    lines.into_iter().map(|(_, _, line)| line).collect()
}

/// Whether a line runs on across `cut`, in one piece or in several with no
/// more than a space between them.
fn runs_across(line: &[&Piece], cut: f32, em: f32, frame: Size) -> bool {
    let mut spans: Vec<(f32, f32)> = (line.iter())
        .map(|piece| (piece.rect.x0, piece.rect.x1))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut joined: Vec<(f32, f32)> = Vec::new();
    for (x0, x1) in spans {
        match joined.last_mut() {
            Some(last) if x0 - last.1 < least_gutter(em, frame) => last.1 = last.1.max(x1),
            _ => joined.push((x0, x1)),
        }
    }
    joined.iter().any(|(x0, x1)| *x0 < cut && *x1 > cut)
}

/// Cuts a region into blocks, in the order they are read.
fn partition(pieces: Vec<Piece>, em: f32, frame: Size, depth: u8) -> Vec<Vec<Piece>> {
    if pieces.is_empty() {
        return Vec::new();
    }
    if pieces.len() == 1 || depth > 8 {
        return vec![pieces];
    }
    let next = |part: Vec<Piece>| partition(part, em, frame, depth + 1);

    // Columns from the top of the region to its bottom.
    if let Some(cut) = column_cut(pieces.iter(), em, frame) {
        let (left, right) = pieces.into_iter().partition(|piece| piece.rect.x1 <= cut);
        return [next(left), next(right)].concat();
    }
    let zones = wide_zones(&pieces, em, frame);
    if zones.len() > 1 {
        return zones.into_iter().flat_map(next).collect();
    }
    // Sections one above the other.
    if let Some(cut) = row_cut(&pieces, em, frame) {
        let (top, bottom): (Vec<Piece>, Vec<Piece>) =
            (pieces.iter().cloned()).partition(|piece| piece.mid_y() < cut);
        let columns = |part: &[Piece]| column_cut(part.iter(), em, frame).is_some();
        if !top.is_empty() && !bottom.is_empty() && (depth < 2 || columns(&top) || columns(&bottom))
        {
            return [next(top), next(bottom)].concat();
        }
    }
    vec![pieces]
}

/// Where columns stand between lines as wide as the region, such as a
/// title, an abstract, a caption or a footer, those lines and what lies
/// between them, from top to bottom.
fn wide_zones(pieces: &[Piece], em: f32, frame: Size) -> Vec<Vec<Piece>> {
    let middle = union_all(pieces.iter().map(|piece| &piece.rect)).center().x;
    let lines = provisional_lines(pieces, em);
    let narrow = (lines.iter())
        .filter(|line| !runs_across(line, middle, em, frame))
        .flatten()
        .copied();
    let narrow: Vec<&Piece> = narrow.collect();
    let Some(cut) = column_cut(narrow.iter().copied(), em, frame) else {
        return Vec::new();
    };
    let mut across: Vec<Rect> = lines
        .iter()
        .filter(|line| runs_across(line, cut, em, frame))
        .map(|line| union_all(line.iter().map(|piece| &piece.rect)))
        .collect();
    if across.is_empty() || across.len() == lines.len() {
        return Vec::new();
    }
    across.sort_by(by_height);
    let mut wide: Vec<(f32, f32)> = Vec::new();
    for rect in across {
        match wide.last_mut() {
            Some(last) if rect.y0 <= last.1 + em * 0.9 => last.1 = last.1.max(rect.y1),
            _ => wide.push((rect.y0, rect.y1)),
        }
    }
    // A heading goes with the wide lines right below it.
    let headings = lines.iter().filter(|line| {
        let tallest = line.iter().map(|piece| piece.rect.height());
        !runs_across(line, cut, em, frame) && tallest.fold(f32::MAX, f32::min) > em * 1.12
    });
    let headings: Vec<Rect> = headings
        .map(|line| union_all(line.iter().map(|piece| &piece.rect)))
        .collect();
    for (top, _) in &mut wide {
        let above = (headings.iter())
            .find(|heading| heading.y1 <= *top + em * 0.2 && heading.y1 > *top - em * 2.2);
        if let Some(heading) = above {
            *top = heading.y0;
        }
    }
    // Zone 0 is above the first wide band, 1 is that band, 2 lies between
    // it and the next, and so on.
    let mut zones: Vec<Vec<Piece>> = vec![Vec::new(); wide.len() * 2 + 1];
    for piece in pieces {
        let y = piece.mid_y();
        let zone: usize = (wide.iter())
            .map(|(top, bottom)| usize::from(y >= *top) + usize::from(y > *bottom))
            .sum();
        zones[zone].push(piece.clone());
    }
    // Only next to columns do they come apart. Elsewhere a short line below
    // a full one is simply the end of a paragraph.
    let has_columns = |zone: &[Piece]| {
        let side = |left: bool| {
            let side = zone.iter().map(|piece| &piece.rect);
            let bounds = union_all(side.filter(|rect| (rect.center().x < cut) == left));
            (bounds.width() >= frame.width * 0.16 && bounds.height() >= em * 2.0).then_some(bounds)
        };
        side(true).zip(side(false)).is_some_and(|(left, right)| {
            right.x0 - left.x1 >= least_gutter(em, frame)
                && overlap(left.y0, left.y1, right.y0, right.y1) > 0.0
        })
    };
    let mut parts: Vec<(bool, Vec<Piece>)> = Vec::new();
    for zone in zones.into_iter().filter(|zone| !zone.is_empty()) {
        let columns = has_columns(&zone);
        match parts.last_mut() {
            Some((false, last)) if !columns => last.extend(zone),
            _ => parts.push((columns, zone)),
        }
    }
    parts.into_iter().map(|(_, part)| part).collect()
}

/// Pieces that share a line while lines are formed.
struct Cluster {
    pieces: Vec<Piece>,
    top: f32,
    bottom: f32,
    height: f32,
}

impl Cluster {
    /// How well `piece` fits the line; `None` when it is on another.
    fn fit(&self, piece: &Piece, em: f32) -> Option<f32> {
        let rect = &piece.rect;
        let height = rect.height();
        let shared = overlap(self.top, self.bottom, rect.y0, rect.y1);
        let least = height.min(self.bottom - self.top).max(1e-3);
        let apart = (piece.mid_y() - (self.top + self.bottom) / 2.0).abs();
        if shared / least >= 0.42 || apart <= (em * 0.32).max(self.height * 0.35) {
            return Some(shared + em);
        }
        // Subscripts and superscripts right beside the line.
        let beside = || {
            self.pieces
                .iter()
                .any(|other| (other.rect.x0 - rect.x1).max(rect.x0 - other.rect.x1) <= em * 0.58)
        };
        let script = height < em * 0.85
            && rect.width() < em * 3.5
            && apart <= (em * 0.85).max(self.height * 0.88)
            && beside();
        script.then_some(shared)
    }

    /// The middle of its full-size text, which numerators and scripts on
    /// the line do not pull away.
    fn middle(&self, em: f32) -> f32 {
        let full = |piece: &&Piece| piece.rect.height() >= em * 0.85;
        let mut middles: Vec<f32> = (self.pieces.iter().filter(full))
            .map(Piece::mid_y)
            .collect();
        if middles.is_empty() {
            middles = self.pieces.iter().map(Piece::mid_y).collect();
        }
        median(middles, 0.0)
    }
}

/// Moves the exponents and indices of tall brackets, given by their boxes
/// and the heights of their lines, from `level` to `waiting`.
fn raise(
    closers: Vec<(Rect, f32)>,
    mut waiting: Vec<Piece>,
    mut level: Vec<Piece>,
    em: f32,
) -> (Vec<Piece>, Vec<Piece>) {
    level.sort_by(|a, b| a.rect.x0.total_cmp(&b.rect.x0));
    // Each with its bracket's height, for the rest of a long exponent.
    let mut raised: Vec<(Rect, f32)> = Vec::new();
    level.retain_mut(|piece| {
        let rect = piece.rect;
        if rect.height() >= em * 0.85 {
            return true;
        }
        let behind = |(bracket, axis): &&(Rect, f32)| {
            let end = (rect.y0 - bracket.y0).abs();
            let end = end.min((rect.y1 - bracket.y1).abs());
            let gap = rect.x0 - bracket.x1;
            gap > em * -0.2
                && gap < em * 0.3
                && end < em * 0.7
                && (rect.center().y - axis).abs() > em * 0.3
        };
        let goes_on = |(before, _): &&(Rect, f32)| {
            let gap = rect.x0 - before.x1;
            gap > em * -0.1
                && gap < em * 0.55
                && (rect.center().y - before.center().y).abs() < em * 0.3
        };
        let axis = (closers.iter().find(behind))
            .or_else(|| raised.iter().rev().find(goes_on))
            .map(|(_, axis)| *axis);
        let Some(axis) = axis else {
            return true;
        };
        raised.push((rect, axis));
        piece.axis = Some(axis);
        waiting.push(piece.clone());
        false
    });
    (waiting, level)
}

/// Sorts the pieces of a block into lines. Pieces of ordinary height make
/// the lines; tall brackets then join the nearest one, so that they never
/// melt the rows of a matrix into a single line.
pub(super) fn into_lines(pieces: Vec<Piece>, em: f32) -> Vec<Vec<Piece>> {
    let waits =
        |piece: &Piece| piece.tall || !piece.rows.is_empty() || piece.rect.height() > em * 2.1;
    let (mut waiting, mut first): (Vec<Piece>, Vec<Piece>) = pieces.into_iter().partition(waits);
    // An exponent on a tall bracket is far above the line of the bracket,
    // and an index of a large sum below its line.
    let closers: Vec<(Rect, f32)> = (waiting.iter())
        .filter(|piece| piece.closes() || piece.tall && piece.operator && piece.rows.is_empty())
        .map(|piece| (piece.rect, piece.axis.unwrap_or(piece.mid_y())))
        .collect();
    if !closers.is_empty() {
        (waiting, first) = raise(closers, waiting, first, em);
    }
    // Indices and exponents come after the lines they may be on, the one
    // above as well as the one below, and those on them after that.
    let small = |piece: &Piece| {
        let size = piece.rect.height() / em;
        ((0.85 - size).max(0.0) * 10.0).ceil() as i32
    };
    first.sort_by(|a, b| (small(a).cmp(&small(b))).then(by_height(&a.rect, &b.rect)));

    let mut clusters: Vec<Cluster> = Vec::new();
    for piece in first {
        let rect = piece.rect;
        let mut best: Option<(usize, f32)> = None;
        for (index, cluster) in clusters.iter().enumerate().rev() {
            if rect.y0 > cluster.bottom + em * 1.2 || rect.y1 < cluster.top - em * 1.2 {
                continue;
            }
            if let Some(fit) = cluster.fit(&piece, em)
                && best.is_none_or(|(_, most)| fit > most)
            {
                best = Some((index, fit));
            }
        }
        match best {
            Some((index, _)) => {
                let cluster = &mut clusters[index];
                cluster.pieces.push(piece);
                if rect.height() <= em * 1.8 {
                    cluster.top = cluster.top.min(rect.y0);
                    cluster.bottom = cluster.bottom.max(rect.y1);
                }
            }
            None => clusters.push(Cluster {
                pieces: vec![piece],
                top: rect.y0,
                bottom: rect.y1,
                height: rect.height().min(em * 1.8),
            }),
        }
    }

    let first_letter =
        |piece: &Piece| !piece.tall && piece.letters.len() == 1 && piece.first.is_alphabetic();
    let mut middles: Vec<f32> = clusters.iter().map(|cluster| cluster.middle(em)).collect();
    for piece in waiting {
        let rect = piece.rect;
        let at = piece.axis.unwrap_or(piece.mid_y());
        let nearest = (0..clusters.len())
            .filter(|index| {
                let cluster = &clusters[*index];
                if piece.axis.is_some() && !piece.tall {
                    // Level with its line, not merely near one.
                    return at > cluster.top - em * 0.1 && at < cluster.bottom + em * 0.1;
                }
                overlap(cluster.top, cluster.bottom, rect.y0, rect.y1) > 0.0
            })
            .min_by(|a, b| {
                // The large letter a chapter starts with goes with the first
                // of the lines beside it.
                let apart = |index: &usize| match first_letter(&piece) {
                    true => clusters[*index].top,
                    false => (middles[*index] - at).abs(),
                };
                apart(a).total_cmp(&apart(b))
            });
        match nearest {
            Some(index) => clusters[index].pieces.push(piece),
            None => {
                clusters.push(Cluster {
                    pieces: vec![piece],
                    top: rect.y0,
                    bottom: rect.y1,
                    height: em,
                });
                middles.push(at);
            }
        }
    }

    clusters.sort_by(|a, b| a.top.total_cmp(&b.top));
    clusters
        .into_iter()
        .map(|cluster| {
            let mut line = cluster.pieces;
            let rtl = is_rtl_line(&line);
            line.sort_by(|a, b| {
                let across = a.rect.x0.total_cmp(&b.rect.x0);
                let across = if rtl { across.reverse() } else { across };
                across.then(a.rect.y0.total_cmp(&b.rect.y0))
            });
            line
        })
        .collect()
}

fn is_rtl_line(line: &[Piece]) -> bool {
    line.iter().filter(|piece| piece.rtl).count() * 2 > line.len()
}

/// The text laid out so far.
struct Laid<'a> {
    letters: &'a [Letter],
    scanned: bool,
    em: f32,
    text: PageText,
}

impl Laid<'_> {
    /// Adds a block: its lines, and the runs on them.
    fn block(&mut self, pieces: Vec<Piece>, turn: Turn, background: bool) {
        let em = self.em;
        let text = &mut self.text;
        let first = text.lines.len();
        for line in into_lines(pieces, em) {
            let rtl = is_rtl_line(&line);
            let start = text.runs.len();
            let mut order = Order::new(self.letters, em, start, !self.scanned);
            order.expand(line);
            let Order {
                pieces: line,
                row_starts,
                parts,
                ..
            } = order;
            text.parts.extend(parts);
            for (at, piece) in line.iter().enumerate() {
                let spaced = at.checked_sub(1).is_some_and(|last| {
                    let last = &line[last];
                    let gap = if rtl {
                        last.rect.x0 - piece.rect.x1
                    } else {
                        piece.rect.x0 - last.rect.x1
                    };
                    gap > SPACE * em
                        || row_starts.contains(&piece.id)
                        || piece.spaced && last.letters.end == piece.letters.start
                });
                let from = text.letters.len();
                text.letters
                    .extend_from_slice(&self.letters[piece.letters.clone()]);
                text.runs.push(Run {
                    letters: from..text.letters.len(),
                    rect: piece.rect,
                    line: text.lines.len(),
                    tilted: piece.tilted,
                    rtl: piece.rtl,
                    tall: piece.tall,
                    spaced,
                });
            }
            text.lines.push(Line {
                rect: union_all(line.iter().map(|piece| &piece.rect)),
                runs: start..text.runs.len(),
                block: text.blocks.len(),
                paragraph: 0,
                breaks: false,
            });
        }
        let lines = first..text.lines.len();
        text.blocks.push(Block {
            rect: union_all(text.lines[lines.clone()].iter().map(|line| &line.rect)),
            lines,
            turn,
            background,
        });
    }

    fn finish(mut self) -> PageText {
        // The space between the lines of the page, for pages set wider than
        // single spacing.
        let gaps = self.text.blocks.iter().flat_map(|block| {
            let lines = &self.text.lines[block.lines.clone()];
            (lines.windows(2)).map(|pair| pair[1].rect.y0 - pair[0].rect.y1)
        });
        let leading = median(gaps.collect(), 0.0);
        for block in 0..self.text.blocks.len() {
            let lines = self.text.blocks[block].lines.clone();
            let mut start = lines.start;
            for line in lines.start + 1..lines.end {
                if self.starts_paragraph(line, leading) {
                    self.text.paragraphs.push(start..line);
                    start = line;
                }
            }
            self.text.paragraphs.push(start..lines.end);
        }
        for paragraph in 0..self.text.paragraphs.len() {
            let lines = self.text.paragraphs[paragraph].clone();
            let mut breaks = 0;
            for line in lines.clone() {
                self.text.lines[line].paragraph = paragraph;
                let break_here = line > lines.start && self.breaks(&lines, line);
                self.text.lines[line].breaks = break_here;
                breaks += usize::from(break_here);
            }
            // Where most lines end early, those that happen to be full do
            // not run on either.
            if breaks * 2 >= lines.len() {
                for line in lines.start + 1..lines.end {
                    self.text.lines[line].breaks = true;
                }
            }
        }
        self.text
    }

    /// Whether a line has parts taller than its letters.
    fn is_tall(&self, line: &Line) -> bool {
        let fraction = (self.text.parts_from(line.runs.start))
            .take_while(|part| part.from < line.runs.end)
            .any(|part| matches!(part.shape, Shape::Fraction { .. }));
        fraction || self.text.runs[line.runs.clone()].iter().any(|run| run.tall)
    }

    /// Whether a line is an equation set apart from the text around it.
    fn is_display(&self, line: usize) -> bool {
        let line = &self.text.lines[line];
        let block = &self.text.blocks[line.block].rect;
        if line.rect.x0 - block.x0 <= self.em * 1.4 {
            return false;
        }
        // A line of a list may well have an equals sign among its words.
        let (mut relation, mut words) = (false, 0);
        for run in line.runs.clone() {
            let mut length = 0;
            for letter in self.text.letters(run) {
                let letter = letter.character;
                relation |= "=≡≈≃≅∼≤≥≪≫→↦⇒∝∈".contains(letter);
                length = if letter.is_alphabetic() {
                    length + 1
                } else {
                    0
                };
                words += usize::from(length == 4);
            }
        }
        relation && words < 3
    }

    /// The size most of a line is set in.
    fn size(&self, line: usize) -> f32 {
        let runs = &self.text.runs[self.text.lines[line].runs.clone()];
        let longest = runs.iter().max_by_key(|run| run.letters.len());
        longest.map_or(self.em, |run| run.rect.height())
    }

    /// The first and last characters of a line.
    fn ends(&self, line: usize) -> (char, char) {
        let runs = &self.text.lines[line].runs;
        let (first, last) = (&self.text.runs[runs.start], &self.text.runs[runs.end - 1]);
        (
            self.text.letters[first.letters.start].character,
            self.text.letters[last.letters.end - 1].character,
        )
    }

    /// Whether `line` starts a paragraph rather than going on with the one
    /// of the line before it.
    fn starts_paragraph(&self, line: usize, leading: f32) -> bool {
        let em = self.em;
        let (before, after) = (&self.text.lines[line - 1], &self.text.lines[line]);
        let block = &self.text.blocks[after.block].rect;
        // A tall bracket stretches the box of its line, but not the space
        // around an equation.
        let tall = (self.is_tall(before), self.is_tall(after));
        let height = if tall == (false, false) {
            em.max(before.rect.height()).max(after.rect.height())
        } else {
            em
        };
        let gap = after.rect.y0 - before.rect.y1;
        let ((_, last), (first, _)) = (self.ends(line - 1), self.ends(line));
        if gap > height * 0.78 {
            // Lines set far apart all through the page, the one before as
            // wide as the column: the paragraph goes on, unless the column
            // is as narrow as one of a table.
            let full = before.rect.x1 > block.x1 - block.width() * 0.15;
            let prose = block.width() > em * 20.0 && gap <= leading * 1.15;
            return !(prose && full && !is_bullet(first));
        }
        // A heading right above its text, or a caption below it.
        let sizes = (self.size(line - 1), self.size(line));
        if tall == (false, false) && sizes.0.max(sizes.1) > sizes.0.min(sizes.1) * 1.12 {
            return true;
        }
        let indent = |line: &Line| line.rect.x0 - block.x0;
        if indent(after) >= em * 0.73 && indent(before) < em * 0.39 && SENTENCE_ENDS.contains(&last)
        {
            return true;
        }
        // The brackets of an equation reach down to the next line and hide
        // the space between them. A capital back at the margin starts a
        // sentence there; "where x is" does not.
        let centered = before.rect.x1 < block.x1 - em * 2.3;
        (tall == (true, false) || centered)
            && indent(before) > em * 2.3
            && indent(after) < em * 0.39
            && first.is_uppercase()
    }

    /// The width of the first word of a line.
    fn first_word(&self, line: usize) -> f32 {
        let line = &self.text.lines[line];
        let turn = self.text.blocks[line.block].turn;
        let mut word: Option<Rect> = None;
        for run in line.runs.clone() {
            if word.is_some() && self.text.runs[run].spaced {
                break;
            }
            for letter in self.text.letters(run) {
                if letter.character.is_whitespace() {
                    return word.map_or(0.0, |word| word.width());
                }
                let rect = turn.upright_rect(&letter.quad.bounds());
                word = Some(word.map_or(rect, |word| word.union(&rect)));
            }
        }
        word.map_or(0.0, |word| word.width())
    }

    /// Whether a line has parts far apart, as rows of a table have, or dots
    /// that lead to a page number.
    fn is_row(&self, line: usize) -> bool {
        let runs = &self.text.runs[self.text.lines[line].runs.clone()];
        let mut dots = 0;
        for letter in runs
            .iter()
            .flat_map(|run| &self.text.letters[run.letters.clone()])
        {
            match letter.character {
                '.' => dots += 1,
                ' ' => {}
                _ => dots = 0,
            }
            if dots > 4 {
                return true;
            }
        }
        let apart = |a: &Run, b: &Run| (b.rect.x0 - a.rect.x1).max(a.rect.x0 - b.rect.x1);
        (runs.windows(2)).any(|pair| apart(&pair[0], &pair[1]) > self.em * 1.8)
    }

    /// Whether the line before `line` ended though the first word here had
    /// room on it, as in a list, an address or a program.
    fn breaks(&self, paragraph: &Range<usize>, line: usize) -> bool {
        let em = self.em;
        let lines = &self.text.lines;
        let end = lines[line - 1].rect.x1;
        if self.is_display(line - 1) || self.is_display(line) {
            return true;
        }
        if is_bullet(self.ends(line).0) || self.is_row(line - 1) || self.is_row(line) {
            return true;
        }
        if self.text.runs[lines[line - 1].runs.start].rtl {
            return false;
        }
        // Only the lines around it: beside a picture they are shorter, but
        // end below each other.
        let near = line.saturating_sub(3).max(paragraph.start)..(line + 2).min(paragraph.end);
        let others = near.filter(|other| *other != line - 1);
        let ends = others.map(|other| lines[other].rect.x1);
        let aligned = ends.clone().filter(|other| (other - end).abs() < em * 0.1);
        aligned.count() < 2 && ends.fold(end, f32::max) - end > self.first_word(line) + em
    }
}

fn is_bullet(character: char) -> bool {
    "•‣◦▪▫■□●○➢✓\u{f0b7}\u{f0a7}".contains(character)
}
