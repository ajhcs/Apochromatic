//! Equations: the rows of fractions and matrices between tall brackets,
//! and the limits of sums, read inside the line that holds them instead of
//! as lines above and below it. Fractions with a bar are in `stacks`.

use std::collections::HashSet;

use super::build::{Piece, into_lines};
use super::stacks::Stacked;
use super::{arrange, overlap, union_all};
use crate::geometry::Rect;

/// Which side of its contents a bracket stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Open,
    Close,
}

const OPENERS: &str = "([{⌊⌈⟨\u{2329}\u{3008}⎛⎜⎝⎡⎢⎣⎧⎨⎩\
    \u{f8eb}\u{f8ec}\u{f8ed}\u{f8ee}\u{f8ef}\u{f8f0}\u{f8f1}\u{f8f2}\u{f8f3}";
const CLOSERS: &str = ")]}⌋⌉⟩\u{232a}\u{3009}⎞⎟⎠⎤⎥⎦⎫⎬⎭\
    \u{f8f6}\u{f8f7}\u{f8f8}\u{f8f9}\u{f8fa}\u{f8fb}\u{f8fc}\u{f8fd}\u{f8fe}";
/// Operators that carry limits above and below.
const OPERATORS: &str = "∑∏∐⋂⋃⋀⋁⨄⨆⨀⨁⨂";

/// The side of a tall bracket.
pub(super) fn side(character: char) -> Option<Side> {
    if OPENERS.contains(character) {
        return Some(Side::Open);
    }
    if CLOSERS.contains(character) {
        return Some(Side::Close);
    }
    None
}

/// Signs that carry a label above or below when they stand alone.
const ARROWS: &str = "=∼≅←→↔⇐⇒⇔⟵⟶⟷⟸⟹⟺";

/// Integrals carry their limits to the right, at the top and the bottom.
const INTEGRALS: &str = "∫∬∭∮";

pub(super) fn is_operator(character: char) -> bool {
    OPERATORS.contains(character) || INTEGRALS.contains(character)
}

/// Whether letters are an arrow, drawn in parts perhaps, or an equals sign.
pub(super) fn is_arrow(mut letters: impl Iterator<Item = char> + Clone) -> bool {
    let arrow = |letter: char| ARROWS.contains(letter);
    letters.clone().any(arrow) && letters.all(|letter| arrow(letter) || "−-—".contains(letter))
}

/// Whether letters make a word that has its limit below it.
pub(super) fn is_limit_word(letters: impl Iterator<Item = char> + Clone) -> bool {
    const WORDS: [&str; 8] = ["lim", "max", "min", "sup", "inf", "det", "argmax", "argmin"];
    (WORDS.iter()).any(|word| word.chars().eq(letters.clone()))
}

/// Whether two tall letters in a row belong to one run: never two brackets
/// or operators, each of which has rows or limits of its own.
pub(super) fn stacks(last: char, next: char) -> bool {
    let single = |character| side(character).is_some() || is_operator(character);
    !single(last) && !single(next)
}

/// A tall bracket with the parts it is put together from.
struct Bracket {
    rect: Rect,
    parts: Vec<Piece>,
}

/// The brackets on one side, with the parts TeX stacks into a taller one
/// joined.
fn brackets(pieces: &[Piece], side: Side, em: f32) -> Vec<Bracket> {
    let mut parts: Vec<&Piece> = pieces
        .iter()
        .filter(|piece| piece.bracket == Some(side))
        .collect();
    // What a tall brace is made longer with is the same on both sides.
    let braces: Vec<Rect> = (parts.iter())
        .filter(|part| part.tall)
        .map(|part| part.rect)
        .collect();
    parts.extend(pieces.iter().filter(|piece| {
        let over = |brace: &Rect| overlap(brace.x0, brace.x1, piece.rect.x0, piece.rect.x1) > 0.0;
        piece.first == '⎪' && braces.iter().any(over)
    }));
    arrange(&mut parts, |part| (part.rect.y0, 0.0));
    let mut brackets: Vec<Bracket> = Vec::new();
    for part in parts {
        let rect = part.rect;
        // The ink of the parts differs in width, but not on the side of
        // the stem.
        let above = brackets.iter_mut().find(|above| {
            overlap(above.rect.x0, above.rect.x1, rect.x0, rect.x1) > 0.0
                && (rect.y0 - above.rect.y1).abs() < em * 0.4
        });
        match above {
            Some(bracket) => {
                bracket.rect = bracket.rect.union(&rect);
                bracket.parts.push(part.clone());
            }
            None => brackets.push(Bracket {
                rect,
                parts: vec![part.clone()],
            }),
        }
    }
    brackets
}

/// Whether the middle of `rect` is inside `bounds`.
pub(super) fn holds(bounds: &Rect, rect: &Rect) -> bool {
    let middle = rect.center();
    middle.x > bounds.x0 && middle.x < bounds.x1 && middle.y > bounds.y0 && middle.y < bounds.y1
}

/// Puts one piece in the place of each fraction or matrix between two tall
/// brackets, the brackets included.
pub(super) fn group_rows(pieces: Vec<Piece>, em: f32) -> Vec<Piece> {
    let mut closers = brackets(&pieces, Side::Close, em);
    // The rightmost first: an inner pair before the pair around it.
    let mut openers = brackets(&pieces, Side::Open, em);
    arrange(&mut openers, |opener| (-opener.rect.x0, 0.0));
    let mut current = pieces;
    for open in openers {
        let twin = (closers.iter().enumerate())
            .filter(|(_, close)| {
                close.rect.x0 >= open.rect.x1 - em * 0.23
                    && (close.rect.y0 - open.rect.y0).abs() <= em * 0.3
                    && (close.rect.height() - open.rect.height()).abs() <= em * 0.3
            })
            .min_by(|(_, a), (_, b)| a.rect.x0.total_cmp(&b.rect.x0))
            .map(|(index, _)| index);
        let close = match twin {
            Some(twin) => closers.remove(twin),
            // The cases of a definition have no bracket at their end.
            None if "{⎧⎨⎩⎪".contains(open.parts[0].first) => Bracket {
                rect: Rect {
                    x1: f32::MAX,
                    ..open.rect
                },
                parts: Vec::new(),
            },
            None => continue,
        };
        let bounds = open.rect.union(&close.rect);
        let mut members: HashSet<usize> = (open.parts.iter().chain(&close.parts))
            .map(|piece| piece.id)
            .collect();
        let inside: Vec<Piece> = current
            .iter()
            .filter(|piece| !members.contains(&piece.id) && holds(&bounds, &piece.rect))
            .cloned()
            .collect();
        members.extend(inside.iter().map(|piece| piece.id));
        let rect = union_all(inside.iter().map(|piece| &piece.rect));
        let rows = into_lines(inside, em);
        if rows.len() < 2 {
            continue;
        }
        let mut group = open.parts[0].clone();
        group.bracket = None;
        group.rect = rect.union(&if close.parts.is_empty() {
            open.rect
        } else {
            bounds
        });
        group.stacked = Some(Stacked::Matrix);
        group.rows = std::iter::once(open.parts)
            .chain(rows)
            .chain(std::iter::once(close.parts).filter(|parts| !parts.is_empty()))
            .collect();
        current.retain(|piece| !members.contains(&piece.id));
        current.push(group);
    }
    current
}

/// The small rows centred right above or below an operator, the nearest
/// first, taken out of `small`.
fn limits_beside(
    operator: &Rect,
    below: bool,
    small: &mut HashSet<usize>,
    pieces: &[Piece],
    em: f32,
) -> Vec<usize> {
    let apart = |a: &Rect, b: &Rect| (a.x0 - b.x1).max(b.x0 - a.x1);
    let mut limits = Vec::new();
    let mut edge = *operator;
    loop {
        let touches = |index: &usize| {
            let rect = &pieces[*index].rect;
            let gap = if below {
                rect.y0 - edge.y1
            } else {
                edge.y0 - rect.y1
            };
            apart(rect, operator) < 0.0 && gap.abs() < em * 0.45
        };
        let mut row: Vec<usize> = small.iter().copied().filter(touches).collect();
        if row.is_empty() {
            return limits;
        }
        // The rest of a limit wider than its operator. Any other text it
        // touches is the line it belongs to.
        let mut bounds = union_all(row.iter().map(|index| &pieces[*index].rect));
        let mut index = 0;
        while index < pieces.len() {
            let rect = &pieces[index].rect;
            let shared = overlap(rect.y0, rect.y1, bounds.y0, bounds.y1);
            if row.contains(&index)
                || pieces[index].tall
                || rect == operator
                || shared < rect.height() * 0.2
                || apart(rect, &bounds) > (operator.width() * 0.1).max(em * 0.45)
            {
                index += 1;
                continue;
            }
            if !small.contains(&index) {
                return limits;
            }
            row.push(index);
            bounds = bounds.union(rect);
            index = 0;
        }
        if (bounds.center().x - operator.center().x).abs() > operator.width() * 0.25 {
            return limits;
        }
        small.retain(|index| !row.contains(index));
        limits.extend(row);
        edge = bounds;
    }
}

/// The small pieces right behind an integral, at its foot or its head.
fn limits_behind(
    integral: &Rect,
    below: bool,
    small: &mut HashSet<usize>,
    pieces: &[Piece],
    em: f32,
) -> Vec<usize> {
    let end = if below { integral.y1 } else { integral.y0 };
    let room = (em * 0.75).min(integral.height() * 0.35);
    // The foot of an integral ends left of its head.
    let mut from = integral.x0 + integral.width() * 0.2;
    // The box ends where the next letter may start, and the head leans out
    // of it.
    let lean = if below { 0.0 } else { integral.height() * 0.55 };
    let mut to = (integral.x1 + em * 0.35).max(integral.x0 + lean);
    let mut limits = Vec::new();
    loop {
        let start = |index: &usize| pieces[*index].rect.x0;
        let next = (small.iter().copied())
            .filter(|index| {
                let start = start(index);
                (pieces[*index].mid_y() - end).abs() <= room && start >= from && start <= to
            })
            .min_by(|a, b| start(a).total_cmp(&start(b)));
        let Some(next) = next else {
            return limits;
        };
        small.remove(&next);
        limits.push(next);
        let edge = pieces[next].rect.x1;
        (from, to) = (edge - em * 0.1, edge + em * 0.2);
    }
}

/// Finds the limits on one side of an operator.
type Limits = fn(&Rect, bool, &mut HashSet<usize>, &[Piece], f32) -> Vec<usize>;

/// Puts one piece in the place of each large operator with limits, which
/// then read right after it, the lower one first.
///
/// Not where another row of the equation is level with a limit, such as
/// the numerator of a plain fraction: that row is a line of its own, and a
/// drag would hop between the two.
pub(super) fn group_limits(pieces: Vec<Piece>, em: f32) -> Vec<Piece> {
    let mut operators: Vec<usize> = (0..pieces.len())
        .filter(|index| pieces[*index].operator)
        .collect();
    // A limit wider than its sum may reach the sign before it.
    let last = |yes: bool| if yes { 1.0 } else { 0.0 };
    arrange(&mut operators, |index| {
        let piece = &pieces[*index];
        (last(!piece.tall), last(ARROWS.contains(piece.first)))
    });
    if operators.is_empty() {
        return pieces;
    }
    let mut small: HashSet<usize> = (0..pieces.len())
        .filter(|index| !pieces[*index].tall && pieces[*index].rect.height() < em * 0.85)
        .collect();
    let found: Vec<(usize, Vec<usize>, Vec<usize>)> = operators
        .into_iter()
        .map(|operator| {
            let rect = pieces[operator].rect;
            let mut both = |limits: Limits| {
                let mut limits = |below| limits(&rect, below, &mut small, &pieces, em);
                (limits(true), limits(false))
            };
            let integral = INTEGRALS.contains(pieces[operator].first);
            let sign = pieces[operator].tall || is_operator(pieces[operator].first);
            let (mut below, mut above) = both(if integral {
                limits_behind
            } else {
                limits_beside
            });
            // Word can put those of an integral above and below it too.
            if integral && below.is_empty() && above.is_empty() {
                (below, above) = both(limits_beside);
            }
            // A label over an equals sign or a short arrow is no wider than
            // that; what is wider is part of another line.
            let widest = |limits: &[usize]| {
                union_all(limits.iter().map(|index| &pieces[*index].rect)).width()
            };
            let word = pieces[operator].first.is_alphabetic();
            for limits in [&mut below, &mut above] {
                if !sign && !word && widest(limits) > rect.width() * 1.6 {
                    limits.clear();
                }
            }
            (operator, below, above)
        })
        .collect();
    let every_limit: HashSet<usize> = (found.iter())
        .flat_map(|(_, below, above)| below.iter().chain(above).copied())
        .collect();
    let matrices: Vec<Rect> = (group_rows(pieces.clone(), em).iter())
        .filter(|piece| !piece.rows.is_empty())
        .map(|piece| piece.rect)
        .collect();

    let mut groups = Vec::new();
    let mut grouped = HashSet::new();
    for (operator, below, above) in found {
        let limits: Vec<usize> = below.iter().chain(&above).copied().collect();
        let rect = pieces[operator].rect;
        // What follows an integral may well be level with its limits.
        let integral = INTEGRALS.contains(pieces[operator].first);
        let crowded = || another_row_is_level(&pieces, &rect, &limits, &every_limit, &matrices, em);
        if limits.is_empty() || !integral && crowded() {
            continue;
        }
        let rows = |part: &[usize]| {
            let part = part.iter().map(|index| pieces[*index].clone()).collect();
            into_lines(part, em * 0.7)
        };
        let mut group = pieces[operator].clone();
        group.rect = rect.union(&union_all(limits.iter().map(|index| &pieces[*index].rect)));
        group.axis = Some(rect.center().y);
        let below = rows(&below);
        group.stacked = Some(Stacked::Limits(below.len()));
        group.rows = std::iter::once(vec![pieces[operator].clone()])
            .chain(below)
            .chain(rows(&above))
            .collect();
        groups.push(group);
        grouped.extend(limits);
        grouped.insert(operator);
    }
    let rest = pieces.into_iter().enumerate();
    rest.filter(|(index, _)| !grouped.contains(index))
        .map(|(_, piece)| piece)
        .chain(groups)
        .collect()
}

/// Whether the equation around `operator` has a row beside its limits.
fn another_row_is_level(
    pieces: &[Piece],
    operator: &Rect,
    limits: &[usize],
    every_limit: &HashSet<usize>,
    matrices: &[Rect],
    em: f32,
) -> bool {
    // How far the equation goes to the left and right.
    let axis = operator.center().y;
    let (mut left, mut right) = (operator.x0, operator.x1);
    let mut level: Vec<Rect> = (pieces.iter().map(|piece| piece.rect))
        .chain(matrices.iter().copied())
        .filter(|rect| rect.y0 < axis && rect.y1 > axis)
        .collect();
    arrange(&mut level, |rect| (rect.x0, 0.0));
    for rect in &level {
        if rect.x0 < right + em * 1.1 {
            right = right.max(rect.x1);
        }
    }
    arrange(&mut level, |rect| (-rect.x1, 0.0));
    for rect in &level {
        if rect.x1 > left - em * 1.1 {
            left = left.min(rect.x0);
        }
    }
    pieces.iter().enumerate().any(|(index, piece)| {
        let rect = &piece.rect;
        let level = |limit: &usize| {
            let limit = &pieces[*limit].rect;
            overlap(rect.y0, rect.y1, limit.y0, limit.y1) > rect.height().min(limit.height()) * 0.4
        };
        // What reaches across the axis is on the operator's own row, and
        // small letters are indices of it.
        !piece.tall
            && rect.height() > em * 0.85
            && !(rect.y0 < axis && rect.y1 > axis)
            && !every_limit.contains(&index)
            && rect.x0 < right + em * 0.77
            && rect.x1 > left - em * 0.77
            && limits.iter().any(level)
            && !(matrices.iter()).any(|matrix| !holds(matrix, operator) && holds(matrix, rect))
    })
}
