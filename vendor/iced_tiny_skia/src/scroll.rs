//! Apochromatic: frames that are the frame before with a part of it moved.
//!
//! After a scroll nearly every pixel is on screen already, only elsewhere.
//! What is drawn in a frame is compared with what was drawn in the last one
//! moved by whole pixels. Within the area looked at, everything that is not
//! the same, in the same order, is painted again where it was and where it
//! is. So where the guess at the distance comes from does not matter: a wrong
//! one costs time, not pixels. What stays put over something that moves, such
//! as a scrollbar, is simply not the same.
use crate::core::renderer::Quad;
use crate::core::{
    Background, Image as Raster, Rectangle, Size, Transformation,
};
use crate::engine::{self, Engine};
use crate::graphics::{Image, Text, Viewport};
use crate::grid;
use crate::layer::{Item, Layer};
use crate::text;
use crate::{Primitive, Renderer};

use rustc_hash::{FxHashMap, FxHasher};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Pixels to move, in whole pixels of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    pub to: Rectangle<u32>,
    pub by: (i32, i32),
}

impl Move {
    pub fn from(&self) -> Rectangle<u32> {
        Rectangle {
            x: self.to.x.wrapping_add_signed(-self.by.0),
            y: self.to.y.wrapping_add_signed(-self.by.1),
            ..self.to
        }
    }
}

/// How to turn the last frame into the next: first the moves, all from the
/// last frame, then the parts to paint.
#[derive(Debug, Default)]
pub struct Plan {
    pub moves: Vec<Move>,
    pub parts: Vec<Rectangle<u32>>,
}

impl Plan {
    pub fn painted(&self) -> u64 {
        painted(&self.parts)
    }
}

fn painted(parts: &[Rectangle<u32>]) -> u64 {
    parts.iter().map(area).sum()
}

fn area(part: &Rectangle<u32>) -> u64 {
    u64::from(part.width) * u64::from(part.height)
}

#[derive(Clone, Copy)]
enum What<'a> {
    Quad(&'a Quad, &'a Background),
    Primitives(&'a Item<Primitive>),
    Image(&'a Image),
    Text(&'a Text, Transformation),
}

/// One thing drawn, with its places in physical pixels on the grid.
struct Piece<'a> {
    what: What<'a>,
    /// Which of the areas its layer shows in.
    group: usize,
    /// Where it is let through.
    own: Rectangle,
    /// Where it is, or where it is anchored for a text.
    place: Rectangle,
    /// Everything it may draw on, and more for a text.
    reach: Rectangle,
    /// How far in from its edges a quad has one color.
    edge: f32,
}

type By = (f32, f32);

fn moved(rectangle: Rectangle, by: By) -> Rectangle {
    Rectangle {
        x: rectangle.x + by.0,
        y: rectangle.y + by.1,
        ..rectangle
    }
}

/// All that is drawn, in order.
fn pieces<'a>(
    layers: &'a [Layer],
    scale: f32,
    window: Rectangle,
    groups: &mut Vec<Rectangle>,
) -> Vec<Piece<'a>> {
    let mut pieces = Vec::with_capacity(
        layers
            .iter()
            .map(|layer| layer.quads.len() + layer.text.len())
            .sum(),
    );
    let scaling = Transformation::scale(scale);
    for layer in layers {
        let shows = grid::settle_clip(layer.bounds * scale);
        if !shows.intersects(&window) {
            continue;
        }
        let group = groups
            .iter()
            .position(|group| *group == shows)
            .unwrap_or_else(|| {
                groups.push(shows);
                groups.len() - 1
            });
        let mut add = |what, own: Rectangle, place, reach: Rectangle, edge| {
            if own.intersects(&reach) {
                pieces.push(Piece {
                    what,
                    group,
                    own,
                    place,
                    reach,
                    edge,
                });
            }
        };
        for (quad, background) in &layer.quads {
            let settled = grid::quad(quad, scaling);
            let plain = is_plain(quad);
            if plain
                && matches!(background, Background::Color(color) if color.a <= 0.0)
            {
                continue;
            }
            let (reach, edge) = if plain {
                (settled.bounds, 0.0)
            } else {
                let radius = <[f32; 4]>::from(settled.border.radius)
                    .into_iter()
                    .fold(settled.border.width, f32::max);
                let offset = settled.shadow.offset;
                (
                    engine::with_shadow(&settled).expand(1.0),
                    1.0 + radius + offset.x.abs().max(offset.y.abs()),
                )
            };
            add(
                What::Quad(quad, background),
                shows,
                settled.bounds,
                reach,
                edge,
            );
        }
        for item in &layer.primitives {
            let clip = grid::settle_clip(item.clip_bounds() * scale);
            let Some(own) = shows.intersection(&clip) else {
                continue;
            };
            let transformation = scaling * item.transformation();
            let reach = item
                .as_slice()
                .iter()
                .map(|primitive| drawn_by(primitive) * transformation)
                .reduce(|all, one| all.union(&one));
            if let Some(reach) = reach {
                add(What::Primitives(item), own, reach, reach.expand(1.0), 0.0);
            }
        }
        for image in &layer.images {
            let place = grid::settle_rectangle(image.bounds() * scale);
            let own = match image {
                Image::Raster {
                    image, clip_bounds, ..
                } if is_upright(image) => {
                    shows.intersection(&grid::settle_clip(*clip_bounds * scale))
                }
                _ => Some(shows),
            };
            if let Some(own) = own {
                add(What::Image(image), own, place, place.expand(1.0), 0.0);
            }
        }
        for item in &layer.text {
            let transformation = scaling * item.transformation();
            for text in item.as_slice() {
                if let Some(own) = text::own_clip(text, transformation, shows) {
                    add(
                        What::Text(text, transformation),
                        own,
                        anchor(text, transformation),
                        own.expand(text::MOST_OVERHANG),
                        0.0,
                    );
                }
            }
        }
    }
    pieces
}

/// Where a quad of one color is, as far as its look in `area` tells.
fn seen_in(piece: &Piece<'_>, by: By, area: Rectangle) -> Rectangle {
    let place = moved(piece.place, by);
    if piece.edge == 0.0 {
        return place.intersection(&area).unwrap_or_default();
    }
    // Along an axis on which only its middle shows, it looks the same all over.
    let axis = |start, length, area_start, area_length| {
        if area_start >= start + piece.edge
            && area_start + area_length <= start + length - piece.edge
        {
            (area_start, area_length)
        } else {
            (start, length)
        }
    };
    let (x, width) = axis(place.x, place.width, area.x, area.width);
    let (y, height) = axis(place.y, place.height, area.y, area.height);
    Rectangle {
        x,
        y,
        width,
        height,
    }
}

fn is_plain(quad: &Quad) -> bool {
    quad.border.width <= 0.0
        && <[f32; 4]>::from(quad.border.radius) == [0.0; 4]
        && quad.shadow.color.a <= 0.0
}

fn is_upright(image: &Raster) -> bool {
    image.rotation.0 == 0.0
        && image.opacity >= 1.0
        && image.border_radius == crate::core::border::Radius::default()
}

pub fn drawn_by(primitive: &Primitive) -> Rectangle {
    let bounds = primitive.visible_bounds();
    match primitive {
        Primitive::Fill { .. } => bounds,
        // A pointed corner reaches further than half the width.
        Primitive::Stroke { stroke, .. } => {
            bounds.expand(stroke.width * stroke.miter_limit.max(1.0) / 2.0)
        }
    }
}

fn anchor(text: &Text, transformation: Transformation) -> Rectangle {
    let (position, transformation, size) = match text {
        Text::Paragraph {
            position,
            transformation: local,
            ..
        }
        | Text::Editor {
            position,
            transformation: local,
            ..
        } => (*position, transformation * *local, Size::ZERO),
        Text::Cached { bounds, .. } => (
            bounds.position(),
            transformation,
            grid::settle_room(bounds.size()),
        ),
        Text::Raw {
            raw,
            transformation: local,
        } => (raw.position, transformation * *local, Size::ZERO),
    };
    Rectangle::new(grid::settle_point(position * transformation), size)
}

/// Whether `new` looks in `area` just as `old` moved `by` does, but for the
/// parts it adds to `found`.
fn same(
    old: &Piece<'_>,
    new: &Piece<'_>,
    by: By,
    area: Rectangle,
    engine: &mut Engine,
    found: &mut Vec<Rectangle>,
) -> bool {
    let there = moved(old.place, by) == new.place;
    let own = moved(old.own, by);
    let cut_alike = || own.intersection(&area) == new.own.intersection(&area);

    match (old.what, new.what) {
        (What::Quad(a, on_a), What::Quad(b, on_b)) => {
            if a.border != b.border
                || a.shadow != b.shadow
                || on_a != on_b
                || !cut_alike()
            {
                return false;
            }
            if there {
                return true;
            }
            if !matches!(on_a, Background::Color(_)) {
                return false;
            }
            // Of one color all over, so that only its edges tell its place.
            seen_in(old, by, area) == seen_in(new, (0.0, 0.0), area)
        }
        (What::Image(a), What::Image(b)) => {
            there
                && cut_alike()
                && match (a, b) {
                    (
                        Image::Raster { image: a, .. },
                        Image::Raster { image: b, .. },
                    ) => {
                        // The number of a picture stands for its pixels.
                        a.handle.id() == b.handle.id()
                            && a.filter_method == b.filter_method
                            && a.rotation == b.rotation
                            && a.border_radius == b.border_radius
                            && a.opacity == b.opacity
                            && (is_upright(a) || by == (0.0, 0.0))
                    }
                    _ => by == (0.0, 0.0) && a == b,
                }
        }
        // Paths are not on the grid.
        (What::Primitives(a), What::Primitives(b)) => {
            by == (0.0, 0.0)
                && old.own == new.own
                && a.transformation() == b.transformation()
                && match (a, b) {
                    (Item::Cached(a, ..), Item::Cached(b, ..))
                        if Arc::ptr_eq(a, b) =>
                    {
                        true
                    }
                    _ => a.as_slice() == b.as_slice(),
                }
        }
        (What::Text(a, on_a), What::Text(b, on_b)) => {
            if !there
                || on_a.scale_factor() != on_b.scale_factor()
                || !reads_alike(a, b)
            {
                return false;
            }
            if own == new.own {
                return true;
            }
            // The same letters, cut off at different places, as in a row that
            // comes into view.
            let Some(bounds) = engine.text_bounds(b, on_b) else {
                return false;
            };
            let shown = |own| text::reach(own, bounds)?.intersection(&area);
            match (shown(own), shown(new.own)) {
                (Some(a), Some(b)) => {
                    let both = a.intersection(&b).unwrap_or_default();
                    found.extend(beside(a, both));
                    found.extend(beside(b, both));
                }
                (a, b) => found.extend(a.or(b)),
            }
            true
        }
        _ => false,
    }
}

/// `all` without `inner`, a part of it.
fn beside(all: Rectangle, inner: Rectangle) -> impl Iterator<Item = Rectangle> {
    let (right, bottom) = (all.x + all.width, all.y + all.height);
    let (x, y) = (inner.x + inner.width, inner.y + inner.height);
    let part = |x: f32, y: f32, right: f32, bottom: f32| Rectangle {
        x,
        y,
        width: right - x,
        height: bottom - y,
    };
    let empty = inner.width <= 0.0 || inner.height <= 0.0;
    let parts = if empty {
        [
            all,
            Rectangle::default(),
            Rectangle::default(),
            Rectangle::default(),
        ]
    } else {
        [
            part(all.x, all.y, right, inner.y),
            part(all.x, inner.y, inner.x, y),
            part(x, inner.y, right, y),
            part(all.x, y, right, bottom),
        ]
    };
    parts
        .into_iter()
        .filter(|part| part.width > 0.0 && part.height > 0.0)
}

fn reads_alike(a: &Text, b: &Text) -> bool {
    match (a, b) {
        (
            Text::Paragraph {
                paragraph: a,
                color: color_a,
                transformation: on_a,
                ..
            },
            Text::Paragraph {
                paragraph: b,
                color: color_b,
                transformation: on_b,
                ..
            },
        ) => {
            color_a == color_b
                && on_a.scale_factor() == on_b.scale_factor()
                && match (a.upgrade(), b.upgrade()) {
                    // Paragraphs compare without what they say.
                    (Some(a), Some(b)) => {
                        std::ptr::eq(a.buffer(), b.buffer())
                            || a == b && says_alike(a.buffer(), b.buffer())
                    }
                    _ => false,
                }
        }
        (
            Text::Editor {
                editor: a,
                color: color_a,
                transformation: on_a,
                ..
            },
            Text::Editor {
                editor: b,
                color: color_b,
                transformation: on_b,
                ..
            },
        ) => {
            color_a == color_b
                && on_a.scale_factor() == on_b.scale_factor()
                && a == b
        }
        (
            Text::Cached {
                content: content_a,
                color: color_a,
                size: size_a,
                line_height: line_a,
                font: font_a,
                align_x: across_a,
                align_y: down_a,
                shaping: shaping_a,
                ..
            },
            Text::Cached {
                content: content_b,
                color: color_b,
                size: size_b,
                line_height: line_b,
                font: font_b,
                align_x: across_b,
                align_y: down_b,
                shaping: shaping_b,
                ..
            },
        ) => {
            color_a == color_b
                && size_a == size_b
                && line_a == line_b
                && font_a == font_b
                && across_a == across_b
                && down_a == down_b
                && shaping_a == shaping_b
                && content_a == content_b
        }
        // Nothing tells whether these changed.
        _ => false,
    }
}

fn says_alike(
    a: &crate::graphics::text::cosmic_text::Buffer,
    b: &crate::graphics::text::cosmic_text::Buffer,
) -> bool {
    a.lines.len() == b.lines.len()
        && a.lines.iter().zip(&b.lines).all(|(a, b)| {
            a.text() == b.text() && a.attrs_list() == b.attrs_list()
        })
}

/// A number that is the same for pieces that are the `same`.
fn mark(piece: &Piece<'_>, by: By, area: Rectangle) -> u64 {
    let place = moved(piece.place, by);
    let (kind, place) = match piece.what {
        What::Quad(..) => (0, seen_in(piece, by, area)),
        What::Primitives(_) => (1, place),
        What::Image(_) => (2, place),
        What::Text(..) => (3, place),
    };
    let mut hasher = FxHasher::default();
    (kind as u8).hash(&mut hasher);
    for number in [place.x, place.y, place.width, place.height] {
        // Zero has two signs.
        (number + 0.0).to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

/// What differs in `area` between `old` moved `by` and `new`: where either
/// draws something that the other does not, in the same order.
fn changes(
    old: &[&Piece<'_>],
    new: &[&Piece<'_>],
    by: By,
    area: Rectangle,
    engine: &mut Engine,
) -> Vec<Rectangle> {
    let mut found = Vec::new();
    let differs = |piece: &Piece<'_>,
                   by: By,
                   engine: &mut Engine,
                   found: &mut Vec<Rectangle>| {
        let reach = match piece.what {
            // One that is gone may have been anywhere it was let through.
            What::Text(text, transformation) => engine
                .text_bounds(text, transformation)
                .map_or(Some(piece.own), |bounds| {
                    text::reach(piece.own, bounds)
                }),
            _ => piece.reach.intersection(&piece.own),
        };
        found.extend(
            reach.and_then(|reach| moved(reach, by).intersection(&area)),
        );
    };

    // Where the old pieces are found, once it is needed.
    let mut places: Option<FxHashMap<u64, Vec<usize>>> = None;
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if same(old[i], new[j], by, area, engine, &mut found) {
            i += 1;
            j += 1;
            continue;
        }
        // On from the next thing that both have.
        let places = places.get_or_insert_with(|| {
            let mut places: FxHashMap<_, Vec<_>> = FxHashMap::default();
            for (at, piece) in old.iter().enumerate() {
                places.entry(mark(piece, by, area)).or_default().push(at);
            }
            places
        });
        let (a, b) = (j..new.len())
            .find_map(|b| {
                places
                    .get(&mark(new[b], (0.0, 0.0), area))?
                    .iter()
                    .find(|&&a| {
                        a >= i
                            && same(
                                old[a],
                                new[b],
                                by,
                                area,
                                engine,
                                &mut Vec::new(),
                            )
                    })
                    .map(|a| (*a, b))
            })
            .unwrap_or((old.len(), new.len()));
        for piece in &old[i..a] {
            differs(piece, by, engine, &mut found);
        }
        for piece in &new[j..b] {
            differs(piece, (0.0, 0.0), engine, &mut found);
        }
        (i, j) = (a, b);
    }
    for piece in &old[i..] {
        differs(piece, by, engine, &mut found);
    }
    for piece in &new[j..] {
        differs(piece, (0.0, 0.0), engine, &mut found);
    }
    found
}

/// How far the things of each group went, the way most of them did, and how
/// many that was. The most first.
fn distances(
    old: &[Piece<'_>],
    new: &[Piece<'_>],
) -> Vec<(usize, (i32, i32), u32)> {
    // Only what is there once tells where it went.
    let index = |pieces: &[Piece<'_>]| {
        let mut index: FxHashMap<u64, Option<(usize, f32, f32)>> =
            FxHashMap::default();
        for piece in pieces {
            let mut hasher = FxHasher::default();
            piece.group.hash(&mut hasher);
            match piece.what {
                What::Text(
                    Text::Cached {
                        content,
                        size,
                        font,
                        ..
                    },
                    _,
                ) => {
                    content.hash(&mut hasher);
                    f32::from(*size).to_bits().hash(&mut hasher);
                    font.hash(&mut hasher);
                }
                What::Text(Text::Paragraph { paragraph, .. }, _) => {
                    let Some(paragraph) = paragraph.upgrade() else {
                        continue;
                    };
                    for line in &paragraph.buffer().lines {
                        line.text().hash(&mut hasher);
                    }
                }
                What::Image(Image::Raster { image, .. }) => {
                    image.handle.id().hash(&mut hasher);
                }
                _ => continue,
            }
            let place = (piece.group, piece.place.x, piece.place.y);
            let _ = index
                .entry(hasher.finish())
                .and_modify(|place| *place = None)
                .or_insert(Some(place));
        }
        index
    };
    let (old, new) = (index(old), index(new));
    let mut votes: FxHashMap<(usize, i32, i32), u32> = FxHashMap::default();
    for (key, place) in &new {
        if let (Some((group, x, y)), Some(Some((_, from_x, from_y)))) =
            (place, old.get(key))
        {
            let (x, y) = (x - from_x, y - from_y);
            if (x, y) != (0.0, 0.0) && x.fract() == 0.0 && y.fract() == 0.0 {
                *votes.entry((*group, x as i32, y as i32)).or_default() += 1;
            }
        }
    }
    let mut votes: Vec<_> = votes
        .into_iter()
        .map(|((group, x, y), count)| (group, (x, y), count))
        .collect();
    votes.sort_unstable_by_key(|&(group, by, count)| {
        (std::cmp::Reverse(count), group, by)
    });
    let mut seen = Vec::new();
    votes.retain(|(group, ..)| {
        let first = !seen.contains(group);
        seen.push(*group);
        first
    });
    votes
}

/// `part` without the pixels of `hole`.
fn without(
    part: Rectangle<u32>,
    hole: Rectangle<u32>,
) -> impl Iterator<Item = Rectangle<u32>> {
    engine::around(part, Some(grid::whole(hole)))
}

/// The pixels of `region` that a move by `by` brings from within it.
fn brought(region: Rectangle<u32>, by: (i32, i32)) -> Option<Rectangle<u32>> {
    let axis = |start: u32, length: u32, by: i32| {
        let left = length.checked_sub(by.unsigned_abs())?;
        (left > 0).then_some((start + by.max(0) as u32, left))
    };
    let (x, width) = axis(region.x, region.width, by.0)?;
    let (y, height) = axis(region.y, region.height, by.1)?;
    Some(Rectangle {
        x,
        y,
        width,
        height,
    })
}

/// Joins parts that are close together, as each is drawn by going through all
/// there is.
fn join(parts: Vec<Rectangle<u32>>) -> Vec<Rectangle<u32>> {
    /// Pixels painted for nothing that a part less is worth.
    const WASTE: u64 = 20_000;
    const MOST: usize = 16;

    let mut waste = WASTE;
    // With how much of each has to be painted, or many small steps would
    // together take in anything.
    let mut parts: Vec<_> =
        parts.into_iter().map(|part| (part, area(&part))).collect();
    loop {
        let before = parts.len();
        let mut joined: Vec<(Rectangle<u32>, u64)> = Vec::new();
        for (part, used) in parts {
            let near = joined
                .iter_mut()
                .map(|other| {
                    let both = union(&other.0, &part);
                    let used = (other.1 + used).min(area(&both));
                    (area(&both) - used, (both, used), other)
                })
                .min_by_key(|(more, ..)| *more)
                .filter(|(more, ..)| *more <= waste);
            match near {
                Some((_, both, other)) => *other = both,
                None => joined.push((part, used)),
            }
        }
        parts = joined;
        if parts.len() == before {
            if parts.len() <= MOST {
                return parts.into_iter().map(|(part, _)| part).collect();
            }
            waste *= 2;
        }
    }
}

fn union(a: &Rectangle<u32>, b: &Rectangle<u32>) -> Rectangle<u32> {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rectangle {
        x,
        y,
        width: (a.x + a.width).max(b.x + b.width) - x,
        height: (a.y + a.height).max(b.y + b.height) - y,
    }
}

impl Renderer {
    /// How to get what is drawn now from a window that shows `last`, by moving
    /// pixels of `within`, the part of it that can be read. None if things
    /// moved and it is not worth it.
    pub fn scrolled(
        &mut self,
        last: &[Layer],
        viewport: &Viewport,
        within: Rectangle<u32>,
    ) -> Option<Plan> {
        /// The least share of a window that is looked at by itself.
        const SMALL: u64 = 50;
        const TRIES: usize = 3;

        self.layers.flush();
        let size = viewport.physical_size();
        let scale = viewport.scale_factor();
        let window = Rectangle::with_size(size);
        let mut groups = Vec::new();
        let old = pieces(last, scale, grid::whole(window), &mut groups);
        let new = pieces(
            self.layers.as_slice(),
            scale,
            grid::whole(window),
            &mut groups,
        );
        let votes = distances(&old, &new);
        // Where nothing moved, as when pictures arrive, what differs is all.
        let most = votes.first().map(|&(_, by, _)| by);

        let regions: Vec<Option<Rectangle<u32>>> = groups
            .iter()
            .map(|group| {
                let region = grid::pixels(
                    group.intersection(&grid::whole(within))?,
                    size,
                )?;
                (area(&region) * SMALL >= area(&window)).then_some(region)
            })
            .collect();

        let engine = &mut self.engine;
        let mut attempt = |region: Rectangle<u32>, by: (i32, i32)| {
            let to = brought(region, by)?;
            let shift = (by.0 as f32, by.1 as f32);
            let there = grid::whole(to);
            let old: Vec<_> = old
                .iter()
                .filter(|piece| moved(piece.reach, shift).intersects(&there))
                .collect();
            let new: Vec<_> = new
                .iter()
                .filter(|piece| piece.reach.intersects(&there))
                .collect();
            let mut parts: Vec<_> = changes(&old, &new, shift, there, engine)
                .into_iter()
                .filter_map(|part| grid::pixels(part, size))
                .collect();
            parts.extend(without(region, to));
            let parts = join(parts);
            (painted(&parts) * 10 < area(&region) * 7).then_some((
                region,
                Move { to, by },
                parts,
            ))
        };

        let mut done: Vec<(Rectangle<u32>, Move, Vec<Rectangle<u32>>)> =
            Vec::new();
        for &(group, by, _) in &votes {
            if let Some(region) = regions[group]
                && done.iter().all(|(other, ..)| {
                    !grid::whole(region).intersects(&grid::whole(*other))
                })
            {
                done.extend(attempt(region, by));
            }
        }
        if let Some(most) = most
            && done.is_empty()
        {
            // A blank part of a sheet has nothing to tell its way by, but the
            // row numbers beside it do.
            let mut others: Vec<_> = regions.iter().flatten().collect();
            others.sort_by_key(|region| std::cmp::Reverse(area(region)));
            others.dedup();
            done.extend(
                others
                    .into_iter()
                    .take(TRIES)
                    .filter_map(|region| attempt(*region, most))
                    .min_by_key(|(region, _, parts)| {
                        painted(parts) as i64 - area(region) as i64
                    }),
            );
            if done.is_empty() {
                return None;
            }
        }

        // The rest of the window, which stays where it is.
        let outside = |piece: &&Piece<'_>| {
            !done.iter().any(|(region, ..)| {
                piece.reach.is_within(&grid::whole(*region))
            })
        };
        let old: Vec<_> = old.iter().filter(outside).collect();
        let new: Vec<_> = new.iter().filter(outside).collect();
        let mut parts: Vec<_> =
            changes(&old, &new, (0.0, 0.0), grid::whole(window), engine)
                .into_iter()
                .filter_map(|part| grid::pixels(part, size))
                .collect();
        let mut plan = Plan::default();
        let mut inside = Vec::new();
        for (region, mover, painted) in done {
            parts = parts
                .into_iter()
                .flat_map(|part| without(part, region))
                .collect();
            plan.moves.push(mover);
            inside.extend(painted);
        }
        parts.extend(inside);
        plan.parts = join(parts);
        Some(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Color, Font, Pixels, Point, Renderer as _};
    use crate::graphics::text::{Raw, Renderer as _, cosmic_text};

    #[test]
    fn a_raw_text_that_is_gone_is_painted_over() {
        let size = Size::new(300, 200);
        let viewport = Viewport::with_physical_size(size, 1.0);
        let shows =
            Rectangle::new(Point::new(20.0, 30.0), Size::new(150.0, 90.0));
        let mut renderer = Renderer::new(Font::DEFAULT, Pixels(14.0));

        let buffer = Arc::new(cosmic_text::Buffer::new_empty(
            cosmic_text::Metrics::new(14.0, 18.0),
        ));
        let mut frames = [true, false].map(|there| {
            renderer.reset(Rectangle::with_size(viewport.logical_size()));
            renderer.with_layer(shows, |renderer| {
                renderer.fill_quad(
                    Quad {
                        bounds: shows,
                        ..Quad::default()
                    },
                    Color::WHITE,
                );
                if there {
                    renderer.fill_raw(Raw {
                        buffer: Arc::downgrade(&buffer),
                        position: Point::new(40.0, 50.0),
                        color: Color::BLACK,
                        clip_bounds: shows,
                    });
                }
            });
            renderer.layers().to_vec()
        });
        drop(buffer);

        let plan = renderer
            .scrolled(
                &std::mem::take(&mut frames[0]),
                &viewport,
                Rectangle::with_size(size),
            )
            .unwrap();
        assert_eq!(plan.moves, []);
        assert_eq!(plan.parts, [grid::pixels(shows, size).unwrap()]);
    }
}
