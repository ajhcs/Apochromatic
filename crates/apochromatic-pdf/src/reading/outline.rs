//! The one shape drawn around selected text.
//!
//! The boxes of the selected letters are joined where nothing unselected
//! lies between them, given a little room, and traced as one outline with
//! rounded corners. Overlapping boxes would show darker where they overlap.

use std::collections::{BTreeSet, HashMap};

use super::build::median;
use super::{PageText, Selection, Turn, overlap};
use crate::geometry::{Point, Rect};

/// A rounded corner: a curve from `from` to `to`, bent towards `corner`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    pub from: Point,
    pub corner: Point,
    pub to: Point,
}

/// Closed contours of rounded corners with straight lines between them. A
/// contour inside another is a hole.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Outline {
    pub contours: Vec<Vec<Corner>>,
}

/// Boxes sorted by height, to find those near another quickly.
struct Obstacles {
    rows: HashMap<i32, Vec<Rect>>,
    height: f32,
}

impl Obstacles {
    fn new(rects: &[Rect], height: f32) -> Self {
        let mut obstacles = Self {
            rows: HashMap::new(),
            height: height.max(0.1),
        };
        for rect in rects {
            for row in obstacles.rows_of(rect) {
                obstacles.rows.entry(row).or_default().push(*rect);
            }
        }
        obstacles
    }

    fn rows_of(&self, rect: &Rect) -> std::ops::RangeInclusive<i32> {
        (rect.y0 / self.height).floor() as i32..=(rect.y1 / self.height).floor() as i32
    }

    /// Whether `rect` covers none of them by more than `slack` each way.
    fn is_clear(&self, rect: &Rect, slack: f32) -> bool {
        !self
            .rows_of(rect)
            .filter_map(|row| self.rows.get(&row))
            .flatten()
            .any(|other| {
                overlap(rect.x0, rect.x1, other.x0, other.x1) > slack
                    && overlap(rect.y0, rect.y1, other.y0, other.y1) > slack
            })
    }
}

/// A box of selected letters on its way into the outline.
#[derive(Debug, Clone, Copy)]
pub(super) struct Selected {
    pub rect: Rect,
    /// Part of an equation: a script, or a few letters with a sign.
    pub math: bool,
    pub block: usize,
}

pub(super) fn of_selection(text: &PageText, selection: Selection) -> Outline {
    let em = text.em;
    let mut selected: Vec<(Turn, Vec<Selected>)> = Vec::new();
    let mut unselected: Vec<Rect> = Vec::new();
    let mut outline = Outline::default();
    let mut touched = vec![false; text.runs.len()];
    for (run, range) in text.slices(selection) {
        touched[run] = true;
        let Some(rect) = text.slice_rect(run, range.clone()) else {
            continue;
        };
        let whole = &text.runs[run];
        let turn = text.turn_of(run);
        if whole.tilted {
            let letters = &text.letters(run)[range];
            let (first, last) = (letters[0].quad, letters[letters.len() - 1].quad);
            let corners = [first.ul, last.ur, last.lr, first.ll];
            outline.contours.extend(rounded(&corners, em * 0.28));
            continue;
        }
        let few = whole.rect.width() < em * 15.0;
        let sign = |character: char| "=+×÷∑∫√≤≥≠∞⟨⟩∂∇λμσπφωΓΔ".contains(character);
        let math = whole.rect.height() < em * 0.84
            || few && (text.letters(run).iter()).any(|letter| sign(letter.character));
        let piece = Selected {
            rect,
            math,
            block: text.lines[whole.line].block,
        };
        match selected.iter_mut().find(|(other, _)| *other == turn) {
            Some((_, pieces)) => pieces.push(piece),
            None => selected.push((turn, vec![piece])),
        }
        // The rest of the run. The space at the cut belongs to neither, so
        // the outline may use it.
        let blank = |at: &usize| text.letters(run)[*at].character.is_whitespace();
        let before = (0..range.start).rev().find(|at| !blank(at));
        let after = (range.end..text.len(run)).find(|at| !blank(at));
        let rest = [
            before.map(|at| 0..at + 1),
            after.map(|at| at..text.len(run)),
        ];
        let rest = rest.into_iter().flatten();
        unselected.extend(
            rest.filter_map(|range| text.slice_rect(run, range))
                .map(|rect| turn.rect_on_page(&rect)),
        );
    }
    for (run, touched) in touched.iter().enumerate() {
        if !touched && !text.block_of(run).background {
            unselected.push(text.turn_of(run).rect_on_page(&text.runs[run].rect));
        }
    }

    let mut boxes = Vec::new();
    for (turn, pieces) in selected {
        let around: Vec<Rect> = (unselected.iter())
            .map(|rect| turn.upright_rect(rect))
            .collect();
        let block = |piece: &Selected| text.blocks[piece.block].rect.width();
        let column = pieces.iter().map(block).fold(0.0, f32::max);
        let joined = join(&pieces, &around, em, column);
        boxes.extend(joined.iter().map(|rect| turn.rect_on_page(rect)));
    }
    outline.contours.extend(trace(&boxes, &unselected, em));
    outline
}

#[derive(Debug, Clone, Copy)]
struct Region {
    rect: Rect,
    /// Still a tall bracket by itself. A region wider than one is not, so
    /// that an equation never swallows the paragraph below it.
    bracket: bool,
    math: bool,
    block: usize,
}

impl Region {
    /// The two as one, when they belong together and nothing unselected is
    /// in the way. `stacks` also joins the parts of fractions and scripts,
    /// which stand one above the other.
    fn join(
        &self,
        other: &Region,
        obstacles: &Obstacles,
        em: f32,
        column: f32,
        stacks: bool,
    ) -> Option<Region> {
        if self.block != other.block {
            return None;
        }
        let slack = (em * 0.08).max(0.25);
        let (a, b) = (&self.rect, &other.rect);
        let across = (a.x0 - b.x1).max(b.x0 - a.x1).max(0.0);
        let down = (a.y0 - b.y1).max(b.y0 - a.y1).max(0.0);
        let shared_x = overlap(a.x0, a.x1, b.x0, b.x1);
        let shared_y = overlap(a.y0, a.y1, b.y0, b.y1);
        let narrow = a.width().min(b.width());
        let wide = a.width().max(b.width());
        let bracket = self.bracket || other.bracket;
        let math = self.math && other.math;

        let adjacent = shared_y > slack && across <= em * if bracket { 2.6 } else { 3.2 };
        let mut fraction = false;
        if !adjacent {
            if !stacks {
                return None;
            }
            let script = bracket || math && wide <= em * 3.2 && down <= em * 0.65;
            // Lines of prose share their left edge; the parts of a fraction
            // share their middle.
            let prose = (a.x0 - b.x0).abs() < em * 0.35 && (a.x1 - b.x1).abs() > em * 1.2;
            fraction = !prose
                && wide < column * 0.8
                && shared_x >= narrow * 0.55
                && down > 0.0
                && down <= em * 0.9
                && (a.center().x - b.center().x).abs() <= (em * 0.85).max(wide * 0.14)
                && math;
            if !(script || fraction) || shared_x <= slack || down > em * 1.25 {
                return None;
            }
        }
        let rect = a.union(b);
        obstacles.is_clear(&rect, slack).then_some(Region {
            rect,
            bracket: bracket && rect.width() <= em * 2.2,
            math: math || fraction,
            block: self.block,
        })
    }
}

/// Joins regions, given from top to bottom, until nothing changes.
fn join_regions(
    regions: Vec<Region>,
    obstacles: &Obstacles,
    em: f32,
    column: f32,
    stacks: bool,
) -> Vec<Region> {
    let reach = if stacks { em * 1.25 } else { 0.0 };
    let mut done = Vec::new();
    let mut active: Vec<Region> = Vec::new();
    for (count, mut next) in regions.into_iter().enumerate() {
        // Nothing further down reaches a region that ends above this one.
        // Setting those aside keeps full pages quick.
        if count % 32 == 31 {
            let top = next.rect.y0 - reach;
            let (near, past) = active.into_iter().partition(|region| region.rect.y1 >= top);
            active = near;
            done.extend::<Vec<Region>>(past);
        }
        let mut at = 0;
        while at < active.len() {
            match active[at].join(&next, obstacles, em, column, stacks) {
                Some(joined) => {
                    next = joined;
                    active.remove(at);
                    at = 0;
                }
                None => at += 1,
            }
        }
        active.push(next);
    }
    done.extend(active);
    sort(&mut done, |region| region.rect);
    done
}

fn sort<T>(items: &mut [T], rect: impl Fn(&T) -> Rect) {
    items.sort_by(|a, b| {
        let (a, b) = (rect(a), rect(b));
        a.y0.total_cmp(&b.y0).then(a.x0.total_cmp(&b.x0))
    });
}

/// Boxes of letters as boxes of lines and equations, none of which covers
/// anything unselected. `column` is how wide the text is.
pub(super) fn join(pieces: &[Selected], unselected: &[Rect], em: f32, column: f32) -> Vec<Rect> {
    let obstacles = Obstacles::new(unselected, em * 2.0);
    let mut regions: Vec<Region> = pieces
        .iter()
        .filter(|piece| piece.rect.width() > 0.0 && piece.rect.height() > 0.0)
        .map(|piece| {
            let (width, height) = (piece.rect.width(), piece.rect.height());
            let bracket = height > em * 1.55 && width < em * 1.6;
            Region {
                rect: piece.rect,
                bracket,
                math: piece.math || bracket || height < em * 0.82 && width <= em * 3.0,
                block: piece.block,
            }
        })
        .collect();
    sort(&mut regions, |region| region.rect);
    // Whole lines first: half a line can look like the lower part of a
    // fraction below a short line.
    let lines = join_regions(regions, &obstacles, em, column, false);
    join_regions(lines, &obstacles, em, column, true)
        .into_iter()
        .map(|region| region.rect)
        .collect()
}

/// A box in thousandths of a point, whose edges can be compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cell {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

const GRID: f32 = 1000.0;

impl Cell {
    fn of(rect: &Rect) -> Self {
        let cell = |value: f32| (value * GRID).round() as i32;
        Cell {
            x0: cell(rect.x0),
            y0: cell(rect.y0),
            x1: cell(rect.x1),
            y1: cell(rect.y1),
        }
    }

    fn rect(&self) -> Rect {
        let point = |cell: i32| cell as f32 / GRID;
        Rect::new(
            point(self.x0),
            point(self.y0),
            point(self.x1),
            point(self.y1),
        )
    }
}

/// `rect` with room around it, less where something unselected is near.
fn padded(rect: &Rect, obstacles: &Obstacles, em: f32) -> Rect {
    let slack = (em * 0.06).max(0.5);
    let side = |edge: f32, left: bool| {
        let room = (em * 0.14).max(2.0);
        // At most half of the space to an unselected word: the other half
        // is its own.
        [1.0, 0.75, 0.5, 0.25]
            .map(|share| room * share)
            .into_iter()
            .find(|room| {
                let reach = 2.0 * room + slack;
                let (x0, x1) = if left {
                    (edge - reach, edge)
                } else {
                    (edge, edge + reach)
                };
                obstacles.is_clear(&Rect::new(x0, rect.y0, x1, rect.y1), slack)
            })
            .unwrap_or(0.0)
    };
    let end = |edge: f32, top: bool| {
        [(em * 0.14).max(1.75), (em * 0.06).max(0.75)]
            .into_iter()
            .find(|room| {
                let (y0, y1) = if top {
                    (edge - room, edge)
                } else {
                    (edge, edge + room)
                };
                obstacles.is_clear(&Rect::new(rect.x0, y0, rect.x1, y1), slack)
            })
            .unwrap_or(0.0)
    };
    Rect::new(
        rect.x0 - side(rect.x0, true),
        rect.y0 - end(rect.y0, true),
        rect.x1 + side(rect.x1, false),
        rect.y1 + end(rect.y1, false),
    )
}

/// Lines up edges that differ by a fraction of a point, so the outline has
/// no slits or steps too thin to mean anything. A group of near edges takes
/// its lowest or highest place, whichever keeps the boxes that grow off
/// unselected text; when neither does, it stays.
fn line_up(cells: &mut [Cell], obstacles: &Obstacles, across: bool) {
    const NEAR: i32 = (0.5 * GRID) as i32;
    fn edge(cell: &mut Cell, across: bool, far: bool) -> &mut i32 {
        match (across, far) {
            (true, false) => &mut cell.x0,
            (true, true) => &mut cell.x1,
            (false, false) => &mut cell.y0,
            (false, true) => &mut cell.y1,
        }
    }
    let mut edges: Vec<(i32, usize, bool)> = Vec::with_capacity(cells.len() * 2);
    for (index, cell) in cells.iter_mut().enumerate() {
        for far in [false, true] {
            edges.push((*edge(cell, across, far), index, far));
        }
    }
    edges.sort_unstable();
    let mut start = 0;
    while start < edges.len() {
        let from = edges[start].0;
        let count = edges[start..].partition_point(|(at, ..)| at - from <= NEAR);
        let group = &edges[start..start + count];
        start += count;
        let to = group[count - 1].0;
        if from == to {
            continue;
        }
        let is_safe = |target: i32| {
            group.iter().all(|(at, index, far)| {
                let grows = if *far { target > *at } else { target < *at };
                if !grows {
                    return true;
                }
                let mut strip = cells[*index];
                *edge(&mut strip, across, false) = target.min(*at);
                *edge(&mut strip, across, true) = target.max(*at);
                obstacles.is_clear(&strip.rect(), 0.0)
            })
        };
        let target = [from, to].into_iter().find(|target| is_safe(*target));
        if let Some(target) = target {
            for (_, index, far) in group {
                *edge(&mut cells[*index], across, *far) = target;
            }
        }
    }
}

/// Fills the space between each line and the first one below it, where
/// nothing unselected is in between.
fn bridges(cells: &[Cell], obstacles: &Obstacles, em: f32) -> Vec<Cell> {
    let slack = (em * 0.06).max(0.5);
    let mut bridges = Vec::new();
    for (index, a) in cells.iter().enumerate() {
        let mut first_middle = i32::MAX;
        for b in &cells[index + 1..] {
            let gap = (b.y0 - a.y1) as f32 / GRID;
            // Never past the first line below, which would fill the space
            // after a paragraph's short last line.
            if gap > em * 1.65 || b.y0 >= first_middle {
                break;
            }
            let bridge = Cell {
                x0: a.x0.max(b.x0),
                y0: a.y1,
                x1: a.x1.min(b.x1),
                y1: b.y0,
            };
            if bridge.x1 <= bridge.x0 {
                continue;
            }
            // Lines with room around them usually touch, and then count
            // too.
            let below = (b.y1 - a.y1) as f32 / GRID > em * 0.5;
            if first_middle == i32::MAX && (gap > 0.0 || below) {
                first_middle = b.y0 + (b.y1 - b.y0) / 2;
            }
            // A tall and thin bridge would look like a leg.
            let width = (bridge.x1 - bridge.x0) as f32 / GRID;
            let leg = gap > em * 0.65 && width < (em * 3.0).max(gap * 2.2);
            if gap > 0.0 && !leg && obstacles.is_clear(&bridge.rect(), slack) {
                bridges.push(bridge);
            }
        }
    }
    bridges
}

/// The outline of boxes on the page.
pub(super) fn trace(rects: &[Rect], unselected: &[Rect], em: f32) -> Vec<Vec<Corner>> {
    // The shape keeps its proportions to the text, but on pages of tiny or
    // huge print the room around it stays in bounds.
    let em = if em > 0.0 {
        em
    } else {
        median(rects.iter().map(Rect::height).collect(), 12.0)
    }
    .clamp(4.0, 32.0);
    let obstacles = Obstacles::new(unselected, em * 2.0);
    let mut cells: Vec<Cell> = rects
        .iter()
        .map(|rect| Cell::of(&padded(rect, &obstacles, em)))
        .filter(|cell| cell.x1 > cell.x0 && cell.y1 > cell.y0)
        .collect();
    line_up(&mut cells, &obstacles, true);
    line_up(&mut cells, &obstacles, false);
    cells.sort_by_key(|cell| (cell.y0, cell.x0));
    cells.extend(bridges(&cells, &obstacles, em));
    let radius = (em * 0.28).clamp(1.0, 6.0);
    contours(cells)
        .iter()
        .filter_map(|contour| {
            let point = |(x, y): &(i32, i32)| Point::new(*x as f32 / GRID, *y as f32 / GRID);
            rounded(&contour.iter().map(point).collect::<Vec<_>>(), radius)
        })
        .collect()
}

type Span = (i32, i32);

fn union_spans(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_unstable();
    let mut joined: Vec<Span> = Vec::new();
    for (start, end) in spans {
        match joined.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => joined.push((start, end)),
        }
    }
    joined
}

/// The parts of `spans` outside `cuts`.
fn subtract_spans(spans: &[Span], cuts: &[Span]) -> Vec<Span> {
    let mut left = Vec::new();
    for (start, end) in spans {
        let mut start = *start;
        for (from, to) in cuts {
            if *to <= start || from >= end {
                continue;
            }
            if *from > start {
                left.push((start, *from));
            }
            start = start.max(*to);
        }
        if start < *end {
            left.push((start, *end));
        }
    }
    left
}

type Place = (i32, i32);

/// The contours of the union of some boxes, clockwise around the outside
/// and counterclockwise around holes.
fn contours(mut cells: Vec<Cell>) -> Vec<Vec<Place>> {
    cells.sort_by_key(|cell| cell.y0);
    let heights: BTreeSet<i32> = cells.iter().flat_map(|cell| [cell.y0, cell.y1]).collect();
    let heights: Vec<i32> = heights.into_iter().collect();
    let mut edges: Vec<(Place, Place)> = Vec::new();
    let mut above: Vec<Span> = Vec::new();
    let mut waiting = cells.into_iter().peekable();
    let mut active: Vec<Cell> = Vec::new();
    for (index, y) in heights.iter().copied().enumerate() {
        while let Some(cell) = waiting.next_if(|cell| cell.y0 <= y) {
            active.push(cell);
        }
        active.retain(|cell| cell.y1 > y);
        let row = union_spans(active.iter().map(|cell| (cell.x0, cell.x1)).collect());
        for (x0, x1) in subtract_spans(&row, &above) {
            edges.push(((x0, y), (x1, y)));
        }
        for (x0, x1) in subtract_spans(&above, &row) {
            edges.push(((x1, y), (x0, y)));
        }
        if let Some(below) = heights.get(index + 1).copied() {
            for (x0, x1) in &row {
                edges.push(((*x1, y), (*x1, below)));
                edges.push(((*x0, below), (*x0, y)));
            }
        }
        above = row;
    }

    let mut from: HashMap<Place, Vec<usize>> = HashMap::new();
    for (index, (start, _)) in edges.iter().enumerate() {
        from.entry(*start).or_default().push(index);
    }
    let mut used = vec![false; edges.len()];
    let mut contours = Vec::new();
    for first in 0..edges.len() {
        let mut contour = Vec::new();
        let mut next = (!used[first]).then_some(first);
        while let Some(edge) = next {
            used[edge] = true;
            let (start, end) = edges[edge];
            contour.push(start);
            if end == edges[first].0 {
                break;
            }
            // Where boxes touch at a corner, the sharpest turn to the right
            // keeps to the same box.
            let way = |(a, b): (Place, Place)| ((b.0 - a.0).signum(), (b.1 - a.1).signum());
            let (x, y) = way((start, end));
            let turn = |edge: &usize| {
                let (other_x, other_y) = way(edges[*edge]);
                x * other_y - y * other_x
            };
            next = (from.get(&end).into_iter().flatten().copied())
                .filter(|edge| !used[*edge])
                .max_by_key(turn);
        }
        if contour.len() >= 4 {
            contours.push(contour);
        }
    }
    contours
}

/// A contour with rounded corners. Inner corners take half the radius: they
/// sit next to unselected words, where a wide curve looks like a flare.
fn rounded(points: &[Point], radius: f32) -> Option<Vec<Corner>> {
    let around = |points: &[Point], at: usize| {
        let count = points.len();
        (points[(at + count - 1) % count], points[(at + 1) % count])
    };
    let turn = |points: &[Point], at: usize| {
        let (before, after) = around(points, at);
        let point = points[at];
        (point.x - before.x) * (after.y - point.y) - (point.y - before.y) * (after.x - point.x)
    };
    let corners: Vec<Point> = (0..points.len())
        .filter(|at| turn(points, *at).abs() > 1e-4)
        .map(|at| points[at])
        .collect();
    if corners.len() < 3 {
        return None;
    }
    let rounded = (0..corners.len()).map(|at| {
        let corner = corners[at];
        let (before, after) = around(&corners, at);
        let radius = if turn(&corners, at) > 0.0 {
            radius
        } else {
            radius / 2.0
        };
        let length = |other: Point| (other.x - corner.x).hypot(other.y - corner.y).max(1e-6);
        let radius = radius.min(length(before) / 2.0).min(length(after) / 2.0);
        let towards = |other: Point| {
            let share = radius / length(other);
            Point::new(
                corner.x + (other.x - corner.x) * share,
                corner.y + (other.y - corner.y) * share,
            )
        };
        Corner {
            from: towards(before),
            corner,
            to: towards(after),
        }
    });
    Some(rounded.collect())
}
