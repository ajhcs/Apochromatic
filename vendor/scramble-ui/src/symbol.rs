//! Paints the drawings of `icon.rs`. The shape is worked out once and kept
//! until the icon, its color or its size changes.

use iced::advanced::{
    Layout, Widget, layout, renderer,
    widget::{Tree, tree},
};
use iced::widget::canvas::{Cache, Fill, LineCap, LineJoin, Path, Stroke, path::Builder};
use iced::widget::text;
use iced::{Color, Element, Length, Point, Rectangle, Size, Theme, Vector, mouse};
use std::cell::Cell;

use crate::Icon;

/// The side of the square the icons are drawn on.
const GRID: f32 = 20.;

pub(crate) fn tool<'a, Message: 'a>(glyph: Icon, side: f32) -> Element<'a, Message> {
    Symbol::new(glyph, side).into()
}

/// An icon as a widget. It takes the color of the text around it, or the one
/// its style gives.
pub struct Symbol {
    glyph: Icon,
    side: f32,
    style: Option<fn(&Theme) -> text::Style>,
}

impl Symbol {
    pub(crate) fn new(glyph: Icon, side: f32) -> Self {
        Self {
            glyph,
            side,
            style: None,
        }
    }

    pub fn style(mut self, style: fn(&Theme) -> text::Style) -> Self {
        self.style = Some(style);
        self
    }
}

impl<'a, Message: 'a> From<Symbol> for Element<'a, Message> {
    fn from(symbol: Symbol) -> Self {
        Element::new(symbol)
    }
}

// Don't stretch the ink when a fill constraint expands the hit target.
fn ink_bounds(slot: Rectangle, requested: f32) -> Rectangle {
    let side = requested.min(slot.width).min(slot.height).max(0.);
    Rectangle::new(
        p(slot.center_x() - side / 2., slot.center_y() - side / 2.),
        Size::new(side, side),
    )
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Symbol {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Art>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Art::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fixed(self.side), Length::Fixed(self.side))
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(
            Length::Fixed(self.side),
            Length::Fixed(self.side),
            Size::new(self.side, self.side),
        ))
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let color = self
            .style
            .and_then(|style| style(theme).color)
            .unwrap_or(style.text_color);
        let bounds = ink_bounds(layout.bounds(), self.side);
        if let Some(clip) = bounds.intersection(viewport) {
            tree.state
                .downcast_ref::<Art>()
                .try_draw(renderer, self.glyph, color, bounds, clip);
        }
    }
}

/// How wide to draw the strokes of an icon. They grow with it, but stay wide
/// enough to read in small icons. In the tiniest slots the clear space around
/// the drawing sets the limit.
fn stroke_width(side: f32) -> f32 {
    (side * 1.35 / GRID).max(1.1).min(side * 0.1)
}

#[derive(Default)]
pub(crate) struct Art {
    key: Cell<Option<(Icon, Color)>>,
    cache: Cache,
}

impl Art {
    /// Draws the icon as large as fits in the middle of `bounds`, and nothing
    /// if there is no room.
    pub(crate) fn try_draw(
        &self,
        renderer: &mut iced::Renderer,
        icon: Icon,
        color: Color,
        bounds: Rectangle,
        clip: Rectangle,
    ) {
        use iced::advanced::{Renderer as _, graphics::geometry::Renderer as _};
        if bounds.width <= 0. || bounds.height <= 0. {
            return;
        }
        if self.key.replace(Some((icon, color))) != Some((icon, color)) {
            self.cache.clear();
        }
        let side = bounds.width.min(bounds.height);
        // From a whole pixel, so that the same line is as sharp in every icon of a row.
        let origin = Vector::new(
            (bounds.center_x() - side * 0.5).round(),
            (bounds.center_y() - side * 0.5).round(),
        );
        let geometry = self.cache.draw(renderer, Size::new(side, side), |frame| {
            let (stroked, filled) = icon.drawing();
            // The drawing is scaled rather than the frame, as renderers
            // differ in whether a frame's scale widens strokes.
            let scale = side / GRID;
            if let Some(path) = outline(filled, scale) {
                frame.fill(&path, Fill::from(color));
            }
            if let Some(path) = outline(stroked, scale) {
                frame.stroke(
                    &path,
                    Stroke::default()
                        .with_color(color)
                        .with_width(stroke_width(side))
                        .with_line_cap(LineCap::Round)
                        .with_line_join(LineJoin::Round),
                );
            }
        });
        let draw =
            |r: &mut iced::Renderer| r.with_translation(origin, |r| r.draw_geometry(geometry));
        if clip == bounds {
            draw(renderer);
        } else {
            renderer.with_layer(clip, draw);
        }
    }
}

fn p(x: f32, y: f32) -> Point {
    Point::new(x, y)
}

/// The path that `data` describes, `scale` times its size. None for an empty
/// drawing or a mistake in it, which the tests would find.
fn outline(data: &str, scale: f32) -> Option<Path> {
    if data.is_empty() {
        return None;
    }
    let mut builder = Builder::new();
    trace(data, scale, &mut builder)?;
    Some(builder.build())
}

/// The numbers of path data, which may follow each other without a space
/// where a sign or a second point starts a new one.
struct Numbers<'a>(&'a str);

impl Numbers<'_> {
    fn skip_space(&mut self) {
        self.0 = self.0.trim_start_matches([' ', ',']);
    }

    fn command(&mut self) -> Option<char> {
        self.skip_space();
        let letter = self.0.chars().next().filter(char::is_ascii_alphabetic)?;
        self.0 = &self.0[1..];
        Some(letter)
    }

    fn number(&mut self) -> Option<f32> {
        self.skip_space();
        let mut point = false;
        let end = self
            .0
            .char_indices()
            .find(|&(at, letter)| match letter {
                '-' => at > 0,
                '.' => std::mem::replace(&mut point, true),
                _ => !letter.is_ascii_digit(),
            })
            .map_or(self.0.len(), |(at, _)| at);
        let (number, rest) = self.0.split_at(end);
        self.0 = rest;
        number.parse().ok()
    }

    fn point(&mut self, from: Point) -> Option<Point> {
        Some(p(from.x + self.number()?, from.y + self.number()?))
    }
}

/// Reads the part of SVG path data the icons use: M, L, H, V, C, A without a
/// turned axis, and Z, each also relative.
fn trace(data: &str, scale: f32, builder: &mut Builder) -> Option<()> {
    let mut numbers = Numbers(data);
    let (mut at, mut start) = (Point::ORIGIN, Point::ORIGIN);
    let mut command = None;
    let scaled = |point: Point| p(point.x * scale, point.y * scale);
    loop {
        numbers.skip_space();
        if numbers.0.is_empty() {
            return Some(());
        }
        // Numbers without a letter repeat the command before them. After a
        // move they are lines.
        let letter = match (numbers.command(), command) {
            (Some(letter), _) => letter,
            (None, Some('M')) => 'L',
            (None, Some('m')) => 'l',
            (None, Some(letter)) if !matches!(letter, 'z' | 'Z') => letter,
            _ => return None,
        };
        command = Some(letter);
        let from = if letter.is_ascii_lowercase() {
            at
        } else {
            Point::ORIGIN
        };
        match letter.to_ascii_uppercase() {
            'M' => {
                at = numbers.point(from)?;
                start = at;
                builder.move_to(scaled(at));
                continue;
            }
            'L' => at = numbers.point(from)?,
            'H' => at.x = from.x + numbers.number()?,
            'V' => at.y = from.y + numbers.number()?,
            'C' => {
                let (a, b) = (numbers.point(from)?, numbers.point(from)?);
                at = numbers.point(from)?;
                builder.bezier_curve_to(scaled(a), scaled(b), scaled(at));
                continue;
            }
            'A' => {
                let radii = Vector::new(numbers.number()?, numbers.number()?);
                let turn = numbers.number()?;
                let (large, clockwise) = (numbers.number()? != 0., numbers.number()? != 0.);
                let to = numbers.point(from)?;
                if turn != 0. || radii.x <= 0. || radii.y <= 0. {
                    return None;
                }
                for [a, b, end] in arc(at, to, radii, large, clockwise) {
                    builder.bezier_curve_to(scaled(a), scaled(b), scaled(end));
                }
                at = to;
                continue;
            }
            'Z' => {
                at = start;
                builder.close();
                continue;
            }
            _ => return None,
        }
        builder.line_to(scaled(at));
    }
}

/// The arc of an ellipse between two points, as cubic curves of at most a
/// quarter turn each. The steps are those of the SVG specification, "Conversion
/// from endpoint to center parameterization", on a circle of radius 1.
fn arc(
    from: Point,
    to: Point,
    radii: Vector,
    large: bool,
    clockwise: bool,
) -> impl Iterator<Item = [Point; 3]> {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let half = Vector::new(
        (from.x - to.x) / 2. / radii.x,
        (from.y - to.y) / 2. / radii.y,
    );
    let length = half.x.hypot(half.y);
    // Points too far apart for the radii make the ellipse larger.
    let grow = length.max(1.);
    let radii = radii * grow;
    let half = half * (1. / grow);
    let length = length / grow;
    let away = if length > 0. {
        (1. - length * length).max(0.).sqrt() / length
    } else {
        0.
    };
    let away = if large == clockwise { -away } else { away };
    let center = Vector::new(away * half.y, -away * half.x);
    let first = (half.y - center.y).atan2(half.x - center.x);
    let last = (-half.y - center.y).atan2(-half.x - center.x);
    let mut sweep = (last - first).rem_euclid(TAU);
    if !clockwise {
        sweep -= TAU;
    }
    let middle = p(
        (from.x + to.x) / 2. + center.x * radii.x,
        (from.y + to.y) / 2. + center.y * radii.y,
    );
    // The allowance keeps rounding from adding a curve to a quarter turn.
    let count = (sweep.abs() / FRAC_PI_2 - 0.001).ceil().max(1.);
    let step = sweep / count;
    let handle = 4. / 3. * (step / 4.).tan();
    let place = move |x: f32, y: f32| p(middle.x + x * radii.x, middle.y + y * radii.y);
    (0..count as usize).map(move |index| {
        let (sin, cos) = (first + step * index as f32).sin_cos();
        let (next_sin, next_cos) = (first + step * (index + 1) as f32).sin_cos();
        [
            place(cos - handle * sin, sin + handle * cos),
            place(next_cos + handle * next_sin, next_sin - handle * next_cos),
            place(next_cos, next_sin),
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::graphics::geometry::path::lyon_path::Event;

    /// Points along a path, close enough together to stand for its line.
    fn points(path: &Path) -> Vec<Point> {
        let mut points = Vec::new();
        for event in path.raw().iter() {
            match event {
                Event::Begin { at } => points.push(p(at.x, at.y)),
                Event::Line { to, .. } => points.push(p(to.x, to.y)),
                Event::Cubic {
                    from,
                    ctrl1,
                    ctrl2,
                    to,
                } => points.extend((1..=16).map(|step| {
                    let t = step as f32 / 16.;
                    let s = 1. - t;
                    let mix = |a: f32, b: f32, c: f32, d: f32| {
                        a * s * s * s + 3. * b * s * s * t + 3. * c * s * t * t + d * t * t * t
                    };
                    p(
                        mix(from.x, ctrl1.x, ctrl2.x, to.x),
                        mix(from.y, ctrl1.y, ctrl2.y, to.y),
                    )
                })),
                _ => {}
            }
        }
        points
    }

    /// Every icon has a drawing without mistakes, in the middle of the grid
    /// and clear of its edge.
    #[test]
    fn every_icon_has_a_drawing() {
        for &icon in Icon::ALL {
            let (stroked, filled) = icon.drawing();
            assert!(!(stroked.is_empty() && filled.is_empty()), "{icon:?}");
            let mut ink = Vec::new();
            for (data, reach) in [(stroked, stroke_width(GRID) / 2.), (filled, 0.)] {
                if data.is_empty() {
                    continue;
                }
                let path = outline(data, 1.).unwrap_or_else(|| panic!("{icon:?}: {data}"));
                for point in points(&path) {
                    ink.push(p(point.x - reach, point.y - reach));
                    ink.push(p(point.x + reach, point.y + reach));
                }
            }
            let edge = |pick: fn(&Point) -> f32| {
                ink.iter()
                    .map(pick)
                    .fold((GRID, 0_f32), |(low, high), at| (low.min(at), high.max(at)))
            };
            for (low, high) in [edge(|at| at.x), edge(|at| at.y)] {
                assert!(low >= 1.5 && high <= 18.5, "{icon:?}: {low} to {high}");
                let off = (low + high - GRID) / 2.;
                assert!(off.abs() <= 1., "{icon:?} is {off} off the middle");
            }
        }
    }

    #[test]
    fn path_data_is_read_as_svg_reads_it() {
        let read = |data| outline(data, 1.).map(|path| points(&path));
        let square = [p(1., 2.), p(4., 2.), p(4., 5.5), p(1., 5.5)];
        for data in [
            "M1 2H4V5.5H1z",
            "M1 2h3v3.5h-3z",
            "M1 2 4 2 4 5.5 1 5.5z",
            "m1,2 3 0 0 3.5-3 0z",
            "M1 2L4 2l0 3.5L1 5.5Z",
        ] {
            assert_eq!(read(data).unwrap(), square, "{data}");
        }
        assert_eq!(read("M.5.25-1-.5").unwrap(), [p(0.5, 0.25), p(-1., -0.5)]);
        assert_eq!(read("M1 1h2zl1 1").unwrap().last(), Some(&p(2., 2.)));
        for mistake in ["1 2", "M1", "M1 2q1 1 2 2", "M1 2z3", "M1 2a1 1 30 0 1 2 2"] {
            assert!(read(mistake).is_none(), "{mistake}");
        }
    }

    #[test]
    fn arcs_keep_to_their_ellipse_and_side() {
        // From the left of a circle to its top: a quarter clockwise, or the
        // other three quarters the other way around.
        for (data, count) in [("M5 10A5 5 0 0 1 10 5", 1), ("M5 10A5 5 0 1 0 10 5", 3)] {
            let points = points(&outline(data, 1.).unwrap());
            assert_eq!(points.len(), 1 + 16 * count, "{data}");
            for point in points {
                assert!((point.distance(p(10., 10.)) - 5.).abs() < 0.01, "{data}");
            }
        }
        // The same ends around the other center.
        for data in ["M5 10A5 5 0 0 0 10 5", "M5 10A5 5 0 1 1 10 5"] {
            for point in points(&outline(data, 1.).unwrap()) {
                assert!((point.distance(p(5., 5.)) - 5.).abs() < 0.01, "{data}");
            }
        }
        // An ellipse, and radii too small to reach.
        for point in points(&outline("M6 10a4 2 0 1 0 8 0", 1.).unwrap()) {
            assert!((((point.x - 10.) / 4.).hypot((point.y - 10.) / 2.) - 1.).abs() < 0.01);
        }
        for point in points(&outline("M5 10a1 1 0 0 1 10 0", 1.).unwrap()) {
            assert!((point.distance(p(10., 10.)) - 5.).abs() < 0.01);
        }
    }

    #[test]
    fn strokes_grow_with_the_icon_and_stay_readable() {
        assert_eq!(stroke_width(20.), 1.35);
        assert_eq!(stroke_width(40.), 2.7);
        for side in [12., 14., 16.] {
            assert_eq!(stroke_width(side), 1.1);
        }
        for side in [1., 8., 16., 20., 48.] {
            assert!(stroke_width(side) <= side * 0.1);
        }
    }

    #[test]
    fn ink_stays_centered_inside_expanded_and_compressed_tool_slots() {
        for (width, height, side) in [
            (42., 32., 20.),
            (14., 32., 14.),
            (32., 13., 13.),
            (0., 32., 0.),
        ] {
            let slot = Rectangle::new(p(10., 12.), Size::new(width, height));
            let ink = ink_bounds(slot, 20.);
            assert_eq!(ink.center(), slot.center());
            assert_eq!(ink.size(), Size::new(side, side));
        }
    }
}
