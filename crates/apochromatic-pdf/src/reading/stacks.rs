//! Fractions, found by their bars, and roots, by the line over what they
//! cover.

use std::collections::HashSet;

use super::build::{Piece, into_lines};
use super::math::{group_limits, group_rows, holds};
use super::{overlap, union_all};
use crate::geometry::Rect;

/// What the rows of a group are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stacked {
    /// The opening bracket, the rows, and the closing bracket.
    Matrix,
    /// An operator and its limits, with the number of rows below it.
    Limits(usize),
    /// A numerator with this many rows, and a denominator.
    Fraction(usize),
    /// The degree if it is written, the sign, and what it covers.
    Root { degree: bool },
}

/// More bars than a page of equations has; a plot may have more lines.
const MOST_BARS: usize = 400;

/// The rules that may be the bars of fractions or roots, the shortest
/// first: those with something right below, and right above unless a root
/// sign ends in them.
pub(super) fn bars(rules: impl Iterator<Item = Rect>, pieces: &[Piece], em: f32) -> Vec<Rect> {
    let (mut rules, mut upright): (Vec<Rect>, Vec<Rect>) =
        rules.partition(|rule| rule.width() > rule.height());
    rules.retain(|rule| rule.height() < em * 0.25 && rule.width() > em * 0.25);
    if rules.is_empty() {
        return rules;
    }
    let sorted = |edge: fn(&Rect) -> f32| {
        let mut rects: Vec<Rect> = pieces.iter().map(|piece| piece.rect).collect();
        rects.sort_by(|a, b| edge(a).total_cmp(&edge(b)));
        rects
    };
    let top = |rect: &Rect| rect.y0;
    let bottom = |rect: &Rect| rect.y1;
    let (tops, bottoms) = (sorted(top), sorted(bottom));
    let near = |rects: &[Rect], edge: fn(&Rect) -> f32, rule: &Rect, from: f32, to: f32| {
        let y = rule.center().y;
        let start = rects.partition_point(|rect| edge(rect) < y + from * em);
        (rects[start..].iter())
            .take_while(|rect| edge(rect) < y + to * em)
            .any(|rect| overlap(rule.x0, rule.x1, rect.x0, rect.x1) > 0.0)
    };
    let roots: Vec<Rect> = (pieces.iter().filter(|piece| is_root(piece)))
        .map(|piece| piece.rect)
        .collect();
    rules.retain(|rule| {
        roots.iter().any(|root| ends_in(root, rule, em))
            || near(&tops, top, rule, -0.35, 0.8) && near(&bottoms, bottom, rule, -0.8, 0.35)
    });
    // The sides of a table's cell meet at its corners.
    upright.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    rules.retain(|rule| {
        let near = em * 0.2;
        ![rule.x0, rule.x1].iter().any(|end| {
            let from = upright.partition_point(|side| side.x0 < end - near);
            (upright[from..].iter())
                .take_while(|side| side.x0 < end + near)
                .any(|side| rule.y1 > side.y0 - near && rule.y0 < side.y1 + near)
        })
    });
    rules.sort_by(|a, b| a.width().total_cmp(&b.width()));
    rules.truncate(MOST_BARS);
    rules
}

fn is_root(piece: &Piece) -> bool {
    piece.rows.is_empty() && matches!(piece.first, '√' | '⎷')
}

/// Whether the line over a root starts where its sign ends.
fn ends_in(root: &Rect, rule: &Rect, em: f32) -> bool {
    (rule.x0 - root.x1).abs() < em * 0.25 && (rule.center().y - root.y0).abs() < em * 0.3
}

/// The pieces right above or below a bar, and the box around them.
fn beside_bar(bar: &Rect, below: bool, pieces: &[Piece], em: f32) -> Option<(Vec<Piece>, Rect)> {
    let y = bar.center().y;
    let within = |rect: &Rect| {
        let middle = rect.center();
        middle.x > bar.x0
            && middle.x < bar.x1
            && rect.x0 > bar.x0 - em * 0.4
            && rect.x1 < bar.x1 + em * 0.4
            && (middle.y > y) == below
            && (middle.y - y).abs() < em * 8.0
    };
    let near = pieces.iter().filter(|piece| within(&piece.rect)).cloned();
    let mut rest = group_rows(group_limits(near.collect(), em), em);
    let gap = |rect: &Rect| if below { rect.y0 - y } else { y - rect.y1 };
    let nearest = (rest.iter().map(|piece| gap(&piece.rect)))
        .filter(|gap| *gap > em * -0.35 && *gap < em * 0.7)
        .min_by(f32::total_cmp)?;
    let mut found: Vec<Piece> = Vec::new();
    let mut region: Option<Rect> = None;
    loop {
        let joins = |piece: &Piece| {
            let rect = &piece.rect;
            let Some(region) = &region else {
                return gap(rect) >= nearest && gap(rect) < nearest + em * 0.1;
            };
            let least = rect.height().min(region.height());
            overlap(rect.y0, rect.y1, region.y0, region.y1) > least * 0.3
        };
        let (more, others): (Vec<Piece>, Vec<Piece>) = rest.into_iter().partition(joins);
        if more.is_empty() {
            return region.map(|region| (found, region));
        }
        let rect = union_all(more.iter().map(|piece| &piece.rect));
        region = Some(region.map_or(rect, |region| region.union(&rect)));
        found.extend(more);
        rest = others;
    }
}

/// Whether text stands in the middle of a bar without a wide gap, as a
/// numerator does and the row of a table does not.
fn is_centred(part: &[Piece], region: &Rect, bar: &Rect, em: f32) -> bool {
    let mut spans: Vec<(f32, f32)> = (part.iter())
        .map(|piece| (piece.rect.x0, piece.rect.x1))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = region.x0;
    let close = spans.iter().all(|(x0, x1)| {
        let gap = x0 - end;
        end = end.max(*x1);
        gap < em * 1.3
    });
    close && (region.center().x - bar.center().x).abs() < em * 0.6
}

fn members(piece: &Piece, ids: &mut HashSet<usize>) {
    ids.insert(piece.id);
    for part in piece.rows.iter().flatten() {
        members(part, ids);
    }
}

/// Puts one piece in the place of each fraction, and of each root with
/// what it covers. The shortest bars come first, so that a fraction within
/// another is a piece of it.
pub(super) fn group_stacks(mut pieces: Vec<Piece>, bars: &[Rect], em: f32) -> Vec<Piece> {
    for bar in bars {
        let root = (pieces.iter())
            .position(|piece| is_root(piece) && ends_in(&piece.rect, bar, em))
            .map(|root| pieces[root].clone());
        let group = match root {
            Some(sign) => root_group(&pieces, sign, bar, em),
            None => fraction_group(&pieces, bar, bars, em),
        };
        if let Some(group) = group {
            let mut ids = HashSet::new();
            members(&group, &mut ids);
            pieces.retain(|piece| !ids.contains(&piece.id));
            pieces.push(group);
        }
    }
    pieces
}

fn root_group(pieces: &[Piece], sign: Piece, bar: &Rect, em: f32) -> Option<Piece> {
    let bounds = Rect::new(bar.x0, bar.y0, bar.x1, sign.rect.y1.max(bar.y0 + em));
    let covered: Vec<Piece> = (pieces.iter())
        .filter(|piece| piece.id != sign.id && holds(&bounds, &piece.rect))
        .cloned()
        .collect();
    // The degree stands over the hook of the sign.
    let degree = (pieces.iter()).find(|piece| {
        let (rect, root) = (&piece.rect, &sign.rect);
        piece.id != sign.id
            && rect.height() < em * 0.85
            && rect.width() < em
            && rect.center().x > root.x0 - em * 0.3
            && rect.x1 < root.x1
            && rect.y0 > root.y0 - em * 0.5
            && piece.mid_y() < root.center().y
    });
    let rect = union_all(covered.iter().map(|piece| &piece.rect));
    let rows = into_lines(group_rows(group_limits(covered, em), em), em);
    let Ok([row]) = <[Vec<Piece>; 1]>::try_from(rows) else {
        return None;
    };
    let largest = (row.iter()).max_by(|a, b| a.rect.height().total_cmp(&b.rect.height()))?;
    let axis = largest.axis.unwrap_or(largest.mid_y());
    Some(Piece {
        rect: rect.union(&sign.rect),
        axis: Some(axis),
        tall: false,
        stacked: Some(Stacked::Root {
            degree: degree.is_some(),
        }),
        rows: (degree.map(|degree| vec![degree.clone()]).into_iter())
            .chain([vec![sign.clone()], row])
            .collect(),
        ..sign
    })
}

fn fraction_group(pieces: &[Piece], bar: &Rect, bars: &[Rect], em: f32) -> Option<Piece> {
    let (above, over) = beside_bar(bar, false, pieces, em)?;
    let (below, under) = beside_bar(bar, true, pieces, em)?;
    let y = bar.center().y;
    // The bar is as long as the longer of the two.
    let widest = over.width().max(under.width());
    let fits = bar.width() - widest < em * 0.6 || widest > bar.width() * 0.72;
    let plain = |piece: &&Piece| !piece.tall && piece.rows.is_empty();
    // An underline runs through the space for descenders.
    let underline =
        (above.iter().filter(plain)).any(|piece| y < piece.rect.y1 - piece.rect.height() * 0.12);
    // The rules of a table are of one length.
    let twin = |other: &Rect| {
        let apart = (other.center().y - y).abs();
        (other.x0 - bar.x0).abs() < em * 0.05
            && (other.x1 - bar.x1).abs() < em * 0.05
            && apart > em * 0.05
            && apart < em * 3.0
    };
    let table = || bar.width() > em * 6.0 && bars.iter().any(twin);
    // Text of full size goes on past the end of a line drawn through prose,
    // but beside a numerator there is none, or that of the next fraction.
    let goes_on = |piece: &Piece| {
        let rect = &piece.rect;
        let apart = (rect.x0 - bar.x1).max(bar.x0 - rect.x1);
        let level = |part: &Piece| {
            (part.mid_y() - piece.mid_y()).abs() < em * 0.15
                && (part.rect.height() - rect.height()).abs() < em * 0.15
        };
        let barred = |other: &Rect| {
            (other.center().y - y).abs() < em * 0.15
                && overlap(other.x0, other.x1, rect.x0, rect.x1) > rect.width() * 0.5
        };
        rect.height() > em * 0.85
            && plain(&piece)
            && apart > em * -0.4
            && apart < em * 0.5
            && above.iter().chain(&below).filter(plain).any(level)
            && !bars.iter().any(barred)
    };
    let centred = is_centred(&above, &over, bar, em) && is_centred(&below, &under, bar, em);
    if !fits || underline || !centred || table() || pieces.iter().any(goes_on) {
        return None;
    }
    let (above, below) = (into_lines(above, em), into_lines(below, em));
    Some(Piece {
        rect: over.union(&under).union(bar),
        axis: Some(y),
        tall: false,
        bracket: None,
        stacked: Some(Stacked::Fraction(above.len())),
        rows: above.iter().chain(&below).cloned().collect(),
        ..above[0][0].clone()
    })
}
