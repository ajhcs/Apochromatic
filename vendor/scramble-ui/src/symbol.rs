//! Small stroked symbols for document tools. Keep outlines stable as a
//! tool is selected. A color change alone invalidates its cached geometry.

use iced::advanced::{
    Layout, Widget, layout, renderer,
    widget::{Tree, tree},
};
use iced::widget::canvas::{Cache, LineCap, LineJoin, Path, Stroke, path::Builder};
use iced::{Color, Element, Length, Point, Rectangle, Size, Theme, Vector, mouse};
use std::cell::Cell;

use crate::Icon;

type Outline = fn(&mut Builder);

pub(crate) fn tool<'a, Message: 'a>(glyph: Icon, side: f32) -> Element<'a, Message> {
    if let Some(path) = outline(glyph) {
        Element::new(Symbol { glyph, path, side })
    } else {
        crate::icon::icon(glyph, side).into()
    }
}

struct Symbol {
    glyph: Icon,
    path: Outline,
    side: f32,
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
        _theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = ink_bounds(layout.bounds(), self.side);
        if let Some(clip) = bounds.intersection(viewport) {
            tree.state.downcast_ref::<Art>().paint(
                renderer,
                self.glyph,
                self.path,
                style.text_color,
                bounds,
                clip,
            );
        }
    }
}

// Symbols and dropdown anchors share one optical grid. Leave the full
// canvas intact for antialiasing. Stroke widths are in logical pixels on
// the GPU, so set them independently of the path transform.
fn metrics(side: f32) -> (f32, f32, f32) {
    let drawing = side * 0.88;
    let inset = (side - drawing) * 0.5;
    let width = (side * 0.0725).clamp(1.10, 1.70).min(side * 0.09);
    (inset, drawing / 24., width)
}

#[derive(Default)]
pub(crate) struct Art {
    key: Cell<Option<(Icon, Color)>>,
    cache: Cache,
}

impl Art {
    /// An anchor with no custom outline falls back to the bundled glyph.
    pub(crate) fn try_draw(
        &self,
        renderer: &mut iced::Renderer,
        icon: Icon,
        color: Color,
        bounds: Rectangle,
        clip: Rectangle,
    ) -> bool {
        let Some(path) = outline(icon) else {
            return false;
        };
        self.paint(renderer, icon, path, color, bounds, clip);
        true
    }

    fn paint(
        &self,
        renderer: &mut iced::Renderer,
        icon: Icon,
        path: Outline,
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
        let origin = bounds.center() - Point::new(side * 0.5, side * 0.5);
        let geometry = self.cache.draw(renderer, Size::new(side, side), |frame| {
            let (inset, scale, width) = metrics(side);
            frame.translate(Vector::new(inset, inset));
            frame.scale(scale);
            frame.stroke(
                &Path::new(path),
                Stroke::default()
                    .with_color(color)
                    .with_width(width)
                    .with_line_cap(LineCap::Round)
                    .with_line_join(LineJoin::Round),
            );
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

fn line(b: &mut Builder, points: &[(f32, f32)]) {
    b.move_to(p(points[0].0, points[0].1));
    for &(x, y) in &points[1..] {
        b.line_to(p(x, y));
    }
}

fn rect(b: &mut Builder, x: f32, y: f32, w: f32, h: f32, radius: f32) {
    b.rounded_rectangle(p(x, y), Size::new(w, h), radius.into());
}

fn dot(b: &mut Builder, x: f32, y: f32) {
    // Tiny rings smaller than the round stroke radius read as solid dots.
    b.circle(p(x, y), 0.45);
}

fn search(b: &mut Builder) {
    b.circle(p(10.5, 10.5), 7.75);
    line(b, &[(16., 16.), (21.5, 21.5)]);
}

fn panel(b: &mut Builder) {
    rect(b, 2., 3.5, 20., 17., 4.)
}

fn select(b: &mut Builder) {
    line(b, &[(3., 7.), (3., 6.)]);
    b.quadratic_curve_to(p(3., 3.), p(6., 3.));
    b.line_to(p(7., 3.));
    line(b, &[(10.5, 3.), (13.5, 3.)]);
    line(b, &[(17., 3.), (18., 3.)]);
    b.quadratic_curve_to(p(21., 3.), p(21., 6.));
    b.line_to(p(21., 7.));
    line(b, &[(3., 10.5), (3., 13.5)]);
    line(b, &[(3., 17.), (3., 18.)]);
    b.quadratic_curve_to(p(3., 21.), p(6., 21.));
    b.line_to(p(7., 21.));
}

fn pen(b: &mut Builder) {
    // A long taper and one curved cap leave the shaft open at small sizes.
    line(b, &[(2.75, 21.25), (4., 15.75), (16., 3.75)]);
    b.bezier_curve_to(p(18.8, 0.95), p(23.05, 5.2), p(20.25, 8.));
    b.line_to(p(8.25, 20.));
    b.close();
}

fn settings(b: &mut Builder) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    // Broad, rounded teeth with a continuous valley between them.
    let polar = |theta: f32, r: f32| p(12. + r * theta.cos(), 12. + r * theta.sin());
    let step = TAU / 6.;
    b.move_to(polar(-FRAC_PI_2 - step / 2., 8.));
    for i in 0..6 {
        let t = i as f32 * step - FRAC_PI_2;
        b.bezier_curve_to(
            polar(t - 0.29, 8.),
            polar(t - 0.29, 10.),
            polar(t - 0.11, 10.),
        );
        b.line_to(polar(t + 0.11, 10.));
        b.bezier_curve_to(
            polar(t + 0.29, 10.),
            polar(t + 0.29, 8.),
            polar(t + step / 2., 8.),
        );
    }
    b.close();
    b.circle(p(12., 12.), 3.5);
}

fn sparkle(b: &mut Builder, x: f32, y: f32, radius: f32) {
    let k = radius * 0.15;
    b.move_to(p(x, y - radius));
    b.quadratic_curve_to(p(x + k, y - k), p(x + radius, y));
    b.quadratic_curve_to(p(x + k, y + k), p(x, y + radius));
    b.quadratic_curve_to(p(x - k, y + k), p(x - radius, y));
    b.quadratic_curve_to(p(x - k, y - k), p(x, y - radius));
    b.close();
}

fn corners(b: &mut Builder, inward: bool) {
    for x in [-1.0_f32, 1.] {
        for y in [-1.0_f32, 1.] {
            let point = |u: f32, v: f32| p(12.0_f32 + x * u, 12.0_f32 + y * v);
            let (edge, reach, turn) = if inward {
                (4., 9., 5.75)
            } else {
                (9., 4., 7.25)
            };
            b.move_to(point(reach, edge));
            b.line_to(point(turn, edge));
            b.quadratic_curve_to(point(edge, edge), point(edge, turn));
            b.line_to(point(edge, reach));
        }
    }
}

fn flip(b: &mut Builder, vertical: bool) {
    let point = |x, y| if vertical { p(y, x) } else { p(x, y) };
    for x in [3., 21.] {
        let inner = if x < 12. { 9. } else { 15. };
        b.move_to(point(x, 19.));
        b.line_to(point(inner, 5.));
        b.line_to(point(inner, 19.));
        b.close();
    }
    for y in [3., 11., 19.] {
        b.move_to(point(12., y - 0.5));
        b.line_to(point(12., y + 2.5));
    }
}

fn page(b: &mut Builder) {
    b.move_to(p(13., 2.5));
    b.line_to(p(7.5, 2.5));
    b.quadratic_curve_to(p(4.5, 2.5), p(4.5, 5.5));
    b.line_to(p(4.5, 18.5));
    b.quadratic_curve_to(p(4.5, 21.5), p(7.5, 21.5));
    b.line_to(p(16.5, 21.5));
    b.quadratic_curve_to(p(19.5, 21.5), p(19.5, 18.5));
    b.line_to(p(19.5, 9.));
    b.close();
    line(b, &[(13., 2.5), (13., 7.)]);
    b.quadratic_curve_to(p(13., 9.), p(15., 9.));
    b.line_to(p(19.5, 9.));
}

fn export(b: &mut Builder) {
    line(b, &[(3.5, 13.), (3.5, 17.5)]);
    b.quadratic_curve_to(p(3.5, 20.5), p(6.5, 20.5));
    b.line_to(p(17.5, 20.5));
    b.quadratic_curve_to(p(20.5, 20.5), p(20.5, 17.5));
    b.line_to(p(20.5, 13.));
    line(b, &[(7., 8.), (12., 3.), (17., 8.)]);
    line(b, &[(12., 3.), (12., 14.5)]);
}

fn edit(b: &mut Builder) {
    line(b, &[(10., 4.), (8., 4.)]);
    b.quadratic_curve_to(p(3., 4.), p(3., 9.));
    b.line_to(p(3., 16.));
    b.quadratic_curve_to(p(3., 21.), p(8., 21.));
    b.line_to(p(15., 21.));
    b.quadratic_curve_to(p(20., 21.), p(20., 16.));
    b.line_to(p(20., 14.));
    line(b, &[(8.5, 15.5), (9.5, 11.5), (17.5, 3.5)]);
    b.bezier_curve_to(p(19.5, 1.5), p(22.5, 4.5), p(20.5, 6.5));
    b.line_to(p(12.5, 14.5));
    b.close();
}

fn folder(b: &mut Builder) {
    // Use the tab as the only interruption in the silhouette. This avoids
    // the doubled lower edge of a perspective folder at 16 px.
    line(b, &[(2., 16.), (2., 7.5)]);
    b.quadratic_curve_to(p(2., 3.75), p(5.75, 3.75));
    b.line_to(p(8., 3.75));
    b.bezier_curve_to(p(10.5, 3.75), p(10.5, 6.5), p(13., 6.5));
    b.line_to(p(18., 6.5));
    b.quadratic_curve_to(p(22., 6.5), p(22., 10.5));
    b.line_to(p(22., 16.));
    b.quadratic_curve_to(p(22., 20.25), p(17.75, 20.25));
    b.line_to(p(6.25, 20.25));
    b.quadratic_curve_to(p(2., 20.25), p(2., 16.));
    b.close();
}

fn undo(b: &mut Builder, mirrored: bool) {
    let point = |x: f32, y| p(if mirrored { 24. - x } else { x }, y);
    b.move_to(point(8.25, 4.));
    b.line_to(point(3., 9.25));
    b.line_to(point(8.25, 14.5));
    b.move_to(point(3., 9.25));
    b.line_to(point(13., 9.25));
    b.bezier_curve_to(point(18.25, 9.25), point(21., 12.25), point(21., 17.25));
    b.line_to(point(21., 19.5));
}

fn rotate(b: &mut Builder, mirrored: bool) {
    let point = |x: f32, y| p(if mirrored { 24. - x } else { x }, y);
    b.move_to(point(3., 3.5));
    b.line_to(point(3., 9.5));
    b.line_to(point(9., 9.5));
    b.move_to(point(3.25, 9.25));
    b.bezier_curve_to(point(6.5, -0.25), point(21., 1.), point(21., 12.));
    b.bezier_curve_to(point(21., 22.75), point(6.75, 24.5), point(3.5, 15.));
}

fn align(b: &mut Builder, bias: f32) {
    for y in [4.5, 14.5] {
        line(b, &[(3., y), (21., y)]);
        let start = 3. + 6. * bias;
        line(b, &[(start, y + 5.), (start + 12., y + 5.)]);
    }
}

fn list(b: &mut Builder) {
    for y in [5.5, 12., 18.5] {
        line(b, &[(9., y), (20.5, y)]);
    }
}

fn link(b: &mut Builder) {
    line(b, &[(11., 6.6), (13., 4.6)]);
    b.bezier_curve_to(p(17.5, 0.), p(24., 6.5), p(19.4, 11.));
    b.line_to(p(16.5, 13.9));
    b.quadratic_curve_to(p(13.5, 16.9), p(10.5, 13.9));
    line(b, &[(13., 17.4), (11., 19.4)]);
    b.bezier_curve_to(p(6.5, 24.), p(0., 17.5), p(4.6, 13.));
    b.line_to(p(7.5, 10.1));
    b.quadratic_curve_to(p(10.5, 7.1), p(13.5, 10.1));
}

fn image(b: &mut Builder) {
    rect(b, 3., 3., 18., 18., 3.5);
    b.circle(p(8.5, 8.5), 1.65);
    line(b, &[(5., 20.4), (14.5, 11.)]);
    b.quadratic_curve_to(p(16.25, 9.25), p(18., 11.));
    b.line_to(p(21., 14.));
}

// Every path uses a 24-unit drawing area. Rounded joins and a shared optical
// inset keep the same quiet silhouette on toolbar, menu and settings surfaces.
fn outline(icon: Icon) -> Option<Outline> {
    Some(match icon {
        Icon::Settings => settings,
        Icon::FolderOpen => folder,
        Icon::EditDocument | Icon::EditSquare => edit,
        Icon::FileExport | Icon::Upload => export,
        Icon::Fullscreen => |b| corners(b, false),
        Icon::FullscreenExit => |b| corners(b, true),
        Icon::Flip => |b| flip(b, false),
        Icon::FlipVertical => |b| flip(b, true),
        Icon::DesktopWindows | Icon::Computer => |b| {
            rect(b, 2.5, 3.5, 19., 13.5, 3.);
            line(b, &[(12., 17.), (12., 20.5)]);
            line(b, &[(8., 20.5), (16., 20.5)]);
        },
        Icon::Flare => |b| {
            sparkle(b, 10., 13.5, 8.);
            sparkle(b, 18., 6., 3.75);
        },
        Icon::DarkMode => |b| {
            b.move_to(p(20.75, 13.5));
            b.bezier_curve_to(p(19.25, 22.5), p(7., 24.), p(3.75, 15.5));
            b.bezier_curve_to(p(1.75, 10.), p(5., 4.), p(10.25, 3.25));
            b.bezier_curve_to(p(7.25, 10.25), p(13.75, 16.5), p(20.75, 13.5));
            b.close();
        },
        Icon::LightMode => |b| {
            use std::f32::consts::FRAC_PI_4;
            b.circle(p(12., 12.), 4.5);
            for i in 0..8 {
                let t = i as f32 * FRAC_PI_4;
                let polar = |r: f32| p(12. + r * t.cos(), 12. + r * t.sin());
                b.move_to(polar(8.));
                b.line_to(polar(10.));
            }
        },
        Icon::OpenInNew => |b| {
            line(b, &[(9.5, 4.), (6.5, 4.)]);
            b.quadratic_curve_to(p(3.5, 4.), p(3.5, 7.));
            b.line_to(p(3.5, 17.5));
            b.quadratic_curve_to(p(3.5, 20.5), p(6.5, 20.5));
            b.line_to(p(17., 20.5));
            b.quadratic_curve_to(p(20., 20.5), p(20., 17.5));
            b.line_to(p(20., 14.5));
            line(b, &[(13.75, 3.5), (20.5, 3.5), (20.5, 10.25)]);
            line(b, &[(20.5, 3.5), (10.75, 13.25)]);
        },
        Icon::LeftPanelClose | Icon::LeftPanelOpen => |b| {
            panel(b);
            line(b, &[(8.5, 3.5), (8.5, 20.5)]);
        },
        Icon::TopPanelClose => |b| {
            panel(b);
            line(b, &[(2., 10.), (22., 10.)]);
        },
        Icon::TopPanelOpen => |b| {
            panel(b);
            line(b, &[(8., 8.5), (16., 8.5)]);
        },
        Icon::Info => |b| {
            b.circle(p(12., 12.), 9.75);
            line(b, &[(12., 11.25), (12., 17.)]);
            dot(b, 12., 7.);
        },
        Icon::CheckCircle => |b| {
            b.circle(p(12., 12.), 9.75);
            line(b, &[(7.5, 12.), (10.75, 15.25), (16.5, 9.)]);
        },
        Icon::MoreVert => |b| {
            for x in [4.5, 12., 19.5] {
                b.circle(p(x, 12.), 0.75);
            }
        },
        Icon::Search => search,
        Icon::ZoomOut => |b| {
            search(b);
            line(b, &[(7.25, 10.5), (13.75, 10.5)]);
        },
        Icon::ZoomIn => |b| {
            search(b);
            line(b, &[(7.25, 10.5), (13.75, 10.5)]);
            line(b, &[(10.5, 7.25), (10.5, 13.75)]);
        },
        Icon::FitWidth => |b| {
            line(b, &[(2., 4.), (2., 20.)]);
            line(b, &[(22., 4.), (22., 20.)]);
            line(b, &[(9., 8.75), (5.75, 12.), (9., 15.25)]);
            line(b, &[(15., 8.75), (18.25, 12.), (15., 15.25)]);
            line(b, &[(6., 12.), (18., 12.)]);
        },
        Icon::FitPage => |b| {
            corners(b, false);
            rect(b, 8., 6.5, 8., 11., 2.);
        },
        Icon::WidthNormal => |b| {
            panel(b);
            line(b, &[(7., 3.5), (7., 20.5)]);
            line(b, &[(17., 3.5), (17., 20.5)]);
        },
        Icon::ViewDay => |b| {
            rect(b, 5., 2.5, 14., 8., 1.75);
            rect(b, 5., 13.5, 14., 8., 1.75);
        },
        Icon::Draft => |b| {
            rect(b, 4.5, 2., 15., 20., 2.5);
        },
        Icon::TwoPager => |b| {
            panel(b);
            line(b, &[(12., 3.5), (12., 20.5)]);
        },
        Icon::Undo => |b| undo(b, false),
        Icon::Redo => |b| undo(b, true),
        Icon::RotateLeft => |b| rotate(b, false),
        Icon::RotateRight => |b| rotate(b, true),
        Icon::Crop => |b| {
            line(b, &[(6.25, 2.5), (6.25, 15.25)]);
            b.quadratic_curve_to(p(6.25, 17.75), p(8.75, 17.75));
            b.line_to(p(21.5, 17.75));
            line(b, &[(2.5, 6.25), (15.25, 6.25)]);
            b.quadratic_curve_to(p(17.75, 6.25), p(17.75, 8.75));
            b.line_to(p(17.75, 21.5));
        },
        Icon::Resize => |b| {
            line(b, &[(4., 13.), (4., 20.), (11., 20.)]);
            line(b, &[(13., 4.), (20., 4.), (20., 11.)]);
            line(b, &[(4., 20.), (20., 4.)]);
        },
        Icon::ArrowSelector => |b| {
            line(b, &[(3.5, 3.5), (21., 10.75), (13.5, 13.5), (10.75, 21.)]);
            b.close();
        },
        Icon::HighlightAlt => |b| {
            select(b);
            line(b, &[(10., 10.), (21.5, 14.4), (16.4, 16.4), (14.4, 21.5)]);
            b.close();
        },
        Icon::RemoveSelection => |b| {
            select(b);
            line(b, &[(13., 13.), (21., 21.)]);
            line(b, &[(13., 21.), (21., 13.)]);
        },
        Icon::SelectAll => |b| {
            select(b);
            line(b, &[(21., 10.5), (21., 13.5)]);
            line(b, &[(10.5, 21.), (13.5, 21.)]);
            line(b, &[(21., 17.), (21., 18.)]);
            b.quadratic_curve_to(p(21., 21.), p(18., 21.));
            b.line_to(p(17., 21.));
        },
        Icon::Draw | Icon::Edit => pen,
        Icon::InkHighlighter => |b| {
            // The angled nib and the short trail read separately from a pen.
            line(b, &[(3., 20.5), (6., 17.5), (5., 15.), (15.5, 4.5)]);
            b.quadratic_curve_to(p(17., 3.), p(18.5, 4.5));
            b.line_to(p(20., 6.));
            b.quadratic_curve_to(p(21.5, 7.5), p(20., 9.));
            b.line_to(p(9.5, 19.5));
            b.line_to(p(7., 20.5));
            b.close();
            line(b, &[(13.5, 20.5), (21., 20.5)]);
        },
        Icon::Shapes => |b| {
            line(b, &[(9., 15.), (6.5, 15.)]);
            b.quadratic_curve_to(p(2.5, 15.), p(2.5, 11.));
            b.line_to(p(2.5, 6.5));
            b.quadratic_curve_to(p(2.5, 2.5), p(6.5, 2.5));
            b.line_to(p(11., 2.5));
            b.quadratic_curve_to(p(15., 2.5), p(15., 6.5));
            b.line_to(p(15., 9.));
            b.circle(p(15.25, 15.25), 6.25);
        },
        Icon::TextFields | Icon::TextFormat => |b| {
            line(b, &[(4., 7.5), (4., 5.5)]);
            b.quadratic_curve_to(p(4., 4.), p(5.5, 4.));
            b.line_to(p(18.5, 4.));
            b.quadratic_curve_to(p(20., 4.), p(20., 5.5));
            b.line_to(p(20., 7.5));
            line(b, &[(12., 4.), (12., 20.)]);
        },
        Icon::StickyNote => |b| {
            b.move_to(p(17., 2.5));
            b.quadratic_curve_to(p(21.5, 2.5), p(21.5, 7.));
            b.line_to(p(21.5, 13.));
            b.quadratic_curve_to(p(21.5, 14.5), p(20., 16.));
            b.line_to(p(16., 20.));
            b.quadratic_curve_to(p(14.5, 21.5), p(13., 21.5));
            b.line_to(p(7., 21.5));
            b.quadratic_curve_to(p(2.5, 21.5), p(2.5, 17.));
            b.line_to(p(2.5, 7.));
            b.quadratic_curve_to(p(2.5, 2.5), p(7., 2.5));
            b.close();
            line(b, &[(13., 21.5), (13., 16.75)]);
            b.quadratic_curve_to(p(13., 13.), p(16.75, 13.));
            b.line_to(p(21.5, 13.));
        },
        Icon::Signature => |b| {
            b.move_to(p(2., 17.5));
            b.bezier_curve_to(p(10., 12.5), p(14., 1.), p(9.5, 3.25));
            b.bezier_curve_to(p(5.5, 5.25), p(4., 22.), p(10.5, 15.));
            b.bezier_curve_to(p(16., 9.), p(12., 19.), p(16.5, 15.));
            b.quadratic_curve_to(p(19., 12.5), p(22., 12.5));
        },
        Icon::Gesture => |b| {
            b.move_to(p(2.5, 14.));
            b.bezier_curve_to(p(6., 14.), p(7., 4.), p(10., 4.));
            b.bezier_curve_to(p(13.5, 4.), p(5., 20.), p(10., 20.));
            b.bezier_curve_to(p(13., 20.), p(15., 9.), p(17., 9.));
            b.bezier_curve_to(p(19., 9.), p(17., 15.), p(21.5, 15.));
        },
        Icon::Tune => |b| {
            for (x, y) in [(8., 7.), (16., 17.)] {
                line(b, &[(2., y), (x - 3., y)]);
                b.circle(p(x, y), 3.);
                line(b, &[(x + 3., y), (22., y)]);
            }
        },
        Icon::History | Icon::ResetAll => |b| {
            b.move_to(p(3.5, 9.));
            b.bezier_curve_to(p(6.5, 0.25), p(21., 0.75), p(21., 12.));
            b.bezier_curve_to(p(21., 22.25), p(7., 24.25), p(3.5, 15.));
            line(b, &[(3., 4.), (3., 9.5), (8.5, 9.5)]);
            line(b, &[(12., 7.5), (12., 12.25), (15.25, 14.5)]);
        },
        Icon::Delete => |b| {
            line(b, &[(3., 6.5), (21., 6.5)]);
            line(b, &[(9., 3.), (15., 3.)]);
            line(b, &[(5., 6.5), (6., 18.)]);
            b.quadratic_curve_to(p(6.25, 21.), p(9.5, 21.));
            b.line_to(p(14.5, 21.));
            b.quadratic_curve_to(p(17.75, 21.), p(18., 18.));
            b.line_to(p(19., 6.5));
        },
        Icon::Print => |b| {
            rect(b, 6.5, 13.5, 11., 7.5, 1.25);
            line(b, &[(6.5, 8.25), (6.5, 3.), (17.5, 3.), (17.5, 8.25)]);
            line(b, &[(6.5, 17.5), (5.5, 17.5)]);
            b.quadratic_curve_to(p(2.5, 17.5), p(2.5, 14.5));
            b.line_to(p(2.5, 11.25));
            b.quadratic_curve_to(p(2.5, 8.25), p(5.5, 8.25));
            b.line_to(p(18.5, 8.25));
            b.quadratic_curve_to(p(21.5, 8.25), p(21.5, 11.25));
            b.line_to(p(21.5, 14.5));
            b.quadratic_curve_to(p(21.5, 17.5), p(18.5, 17.5));
            b.line_to(p(17.5, 17.5));
        },
        Icon::Bookmark | Icon::Bookmarks => |b| {
            line(b, &[(5.5, 21.), (5.5, 6.)]);
            b.quadratic_curve_to(p(5.5, 3.), p(8.5, 3.));
            b.line_to(p(15.5, 3.));
            b.quadratic_curve_to(p(18.5, 3.), p(18.5, 6.));
            b.line_to(p(18.5, 21.));
            b.line_to(p(12., 16.75));
            b.close();
        },
        Icon::GridView | Icon::GridOn => |b| {
            for x in [3., 13.5] {
                for y in [3., 13.5] {
                    rect(b, x, y, 7.5, 7.5, 1.75);
                }
            }
        },
        Icon::LocationOn => |b| {
            b.move_to(p(12., 21.5));
            b.bezier_curve_to(p(9.5, 19.25), p(4.5, 14.5), p(4.5, 10.));
            b.bezier_curve_to(p(4.5, 0.), p(19.5, 0.), p(19.5, 10.));
            b.bezier_curve_to(p(19.5, 14.5), p(14.5, 19.25), p(12., 21.5));
            b.close();
            b.circle(p(12., 10.), 2.5);
        },
        Icon::LocationOff => |b| {
            b.move_to(p(12., 21.5));
            b.bezier_curve_to(p(9.5, 19.25), p(4.5, 14.5), p(4.5, 10.));
            b.quadratic_curve_to(p(4.5, 7.5), p(5.5, 5.5));
            b.move_to(p(9.5, 3.));
            b.bezier_curve_to(p(17., 0.5), p(22., 8.), p(18., 14.));
            line(b, &[(12., 21.5), (16., 17.5)]);
            line(b, &[(3., 3.), (21., 21.)]);
        },
        Icon::BrokenImage => |b| {
            rect(b, 3., 3., 18., 18., 3.5);
            line(b, &[(3., 14.5), (9., 9.), (14., 15.), (21., 9.5)]);
        },
        Icon::Image => image,
        Icon::PhotoLibrary => |b| {
            rect(b, 6.5, 3., 14.5, 14.5, 3.);
            line(b, &[(8., 16.75), (15., 10.)]);
            b.quadratic_curve_to(p(16.5, 8.5), p(18., 10.));
            b.line_to(p(21., 13.));
            dot(b, 11., 7.5);
            line(b, &[(3., 7.5), (3., 17.)]);
            b.quadratic_curve_to(p(3., 21.), p(7., 21.));
            b.line_to(p(16.5, 21.));
        },
        Icon::ArrowRightAlt | Icon::ArrowForward => |b| {
            line(b, &[(3., 12.), (21., 12.)]);
            line(b, &[(14., 5.), (21., 12.), (14., 19.)]);
        },
        Icon::Circle | Icon::RadioButtonUnchecked => |b| b.circle(p(12., 12.), 9.75),
        Icon::Rectangle => |b| rect(b, 3., 5., 18., 14., 1.25),
        Icon::RoundedCorner => |b| rect(b, 3., 5., 18., 14., 4.5),
        Icon::Star => |b| {
            line(
                b,
                &[
                    (12., 2.5),
                    (15., 8.5),
                    (21.5, 9.5),
                    (16.75, 14.25),
                    (17.9, 21.),
                    (12., 17.75),
                    (6.1, 21.),
                    (7.25, 14.25),
                    (2.5, 9.5),
                    (9., 8.5),
                ],
            );
            b.close();
        },
        Icon::Hexagon => |b| {
            line(
                b,
                &[
                    (12., 2.5),
                    (20.5, 7.25),
                    (20.5, 16.75),
                    (12., 21.5),
                    (3.5, 16.75),
                    (3.5, 7.25),
                ],
            );
            b.close();
        },
        Icon::ChatBubble => |b| {
            line(b, &[(4., 21.), (4.5, 17.)]);
            b.quadratic_curve_to(p(3., 15.75), p(3., 13.5));
            b.line_to(p(3., 8.));
            b.quadratic_curve_to(p(3., 4.), p(7., 4.));
            b.line_to(p(17., 4.));
            b.quadratic_curve_to(p(21., 4.), p(21., 8.));
            b.line_to(p(21., 13.5));
            b.quadratic_curve_to(p(21., 17.5), p(17., 17.5));
            b.line_to(p(10., 17.5));
            b.close();
        },
        Icon::Loupe => |b| {
            search(b);
            b.move_to(p(7., 10.5));
            b.quadratic_curve_to(p(7., 7.), p(10.5, 7.));
        },
        Icon::Vignette => |b| {
            panel(b);
            b.circle(p(12., 12.), 4.5);
        },
        Icon::BorderColor => |b| {
            line(b, &[(5., 15.), (5.75, 11.25), (14., 3.)]);
            b.bezier_curve_to(p(16., 1.), p(19., 4.), p(17., 6.));
            b.line_to(p(8.75, 14.25));
            b.close();
            line(b, &[(4., 20.), (20., 20.)]);
        },
        Icon::LineStyle => |b| {
            line(b, &[(3., 6.), (21., 6.)]);
            line(b, &[(3., 12.), (10., 12.)]);
            line(b, &[(14., 12.), (21., 12.)]);
            for x in [3., 9., 15., 21.] {
                dot(b, x, 18.);
            }
        },
        Icon::FormatBold => |b| {
            line(b, &[(7., 4.), (13.5, 4.)]);
            b.bezier_curve_to(p(19., 4.), p(19., 11.75), p(13.5, 11.75));
            b.line_to(p(7., 11.75));
            line(b, &[(7., 4.), (7., 20.), (14.25, 20.)]);
            b.bezier_curve_to(p(20., 20.), p(20., 11.75), p(13.5, 11.75));
        },
        Icon::FormatItalic => |b| {
            line(b, &[(10., 4.), (19., 4.)]);
            line(b, &[(14.5, 4.), (9.5, 20.)]);
            line(b, &[(5., 20.), (14., 20.)]);
        },
        Icon::FormatStrikethrough => |b| {
            b.move_to(p(17., 6.));
            b.bezier_curve_to(p(14., 2.), p(7., 3.), p(7., 7.5));
            b.quadratic_curve_to(p(7., 11.), p(12., 12.));
            b.quadratic_curve_to(p(17., 13.), p(17., 16.5));
            b.bezier_curve_to(p(17., 21.), p(10., 22.), p(7., 18.));
            line(b, &[(3.5, 12.), (20.5, 12.)]);
        },
        Icon::FormatUnderlined => |b| {
            line(b, &[(6.5, 3.5), (6.5, 10.5)]);
            b.bezier_curve_to(p(6.5, 18.25), p(17.5, 18.25), p(17.5, 10.5));
            b.line_to(p(17.5, 3.5));
            line(b, &[(4.5, 20.5), (19.5, 20.5)]);
        },
        Icon::FormatColorText => |b| {
            line(b, &[(6., 16.), (12., 3.), (18., 16.)]);
            line(b, &[(8., 12.), (16., 12.)]);
            line(b, &[(4., 20.5), (20., 20.5)]);
        },
        Icon::FormatClear => |b| {
            line(b, &[(5., 4.), (20., 4.)]);
            line(b, &[(13., 4.), (8., 20.)]);
            line(b, &[(14., 14.), (20., 20.)]);
            line(b, &[(14., 20.), (20., 14.)]);
        },
        Icon::Link => link,
        Icon::LinkOff => |b| {
            line(b, &[(11., 6.6), (13., 4.6)]);
            b.bezier_curve_to(p(17.5, 0.), p(24., 6.5), p(19.4, 11.));
            b.line_to(p(17.5, 13.));
            line(b, &[(13., 17.4), (11., 19.4)]);
            b.bezier_curve_to(p(6.5, 24.), p(0., 17.5), p(4.6, 13.));
            b.line_to(p(6.5, 11.));
            line(b, &[(4., 4.), (20., 20.)]);
        },
        Icon::Code => |b| {
            line(b, &[(8., 6.5), (2.5, 12.), (8., 17.5)]);
            line(b, &[(16., 6.5), (21.5, 12.), (16., 17.5)]);
            line(b, &[(14., 4.), (10., 20.)]);
        },
        Icon::CodeBlocks => |b| {
            panel(b);
            line(b, &[(10., 9.), (7., 12.), (10., 15.)]);
            line(b, &[(14., 9.), (17., 12.), (14., 15.)]);
        },
        Icon::FormatQuote => |b| {
            for x in [3.5, 14.] {
                line(b, &[(x + 6.5, 12.5), (x + 6.5, 6.), (x, 6.), (x, 12.5)]);
                b.close();
                b.move_to(p(x + 6.5, 12.5));
                b.quadratic_curve_to(p(x + 6.5, 17.5), p(x + 2., 18.5));
            }
        },
        Icon::Toc | Icon::FormatListBulleted => |b| {
            list(b);
            for y in [5.5, 12., 18.5] {
                dot(b, 4., y);
            }
        },
        Icon::Checklist => |b| {
            for y in [7.5, 16.5] {
                line(b, &[(3., y), (5., y + 2.), (8., y - 2.)]);
                line(b, &[(12., y), (21., y)]);
            }
        },
        Icon::FormatListNumbered => |b| {
            line(b, &[(3., 5.5), (5., 4.), (5., 9.)]);
            b.move_to(p(3., 15.5));
            b.bezier_curve_to(p(3., 12.75), p(8., 13.75), p(5.5, 16.75));
            b.line_to(p(3., 19.5));
            b.line_to(p(6.5, 19.5));
            for y in [6.5, 16.5] {
                line(b, &[(11., y), (21., y)]);
            }
        },
        Icon::FormatAlignLeft => |b| align(b, 0.),
        Icon::FormatAlignCenter => |b| align(b, 0.5),
        Icon::FormatAlignRight => |b| align(b, 1.),
        Icon::ChevronLeft => |b| line(b, &[(15., 6.), (9., 12.), (15., 18.)]),
        Icon::ChevronRight => |b| line(b, &[(9., 6.), (15., 12.), (9., 18.)]),
        Icon::NoteAdd => |b| {
            page(b);
            line(b, &[(9., 14.5), (15., 14.5)]);
            line(b, &[(12., 11.5), (12., 17.5)]);
        },
        Icon::FileOpen => |b| {
            page(b);
            line(b, &[(9., 17.), (14., 12.)]);
            line(b, &[(10., 12.), (14., 12.), (14., 16.)]);
        },
        Icon::ContentCopy | Icon::Stacks => |b| {
            rect(b, 8., 8., 13., 13., 3.);
            line(b, &[(4.5, 15.), (4., 14.5)]);
            b.quadratic_curve_to(p(3., 13.5), p(3., 12.));
            b.line_to(p(3., 6.));
            b.quadratic_curve_to(p(3., 3.), p(6., 3.));
            b.line_to(p(12., 3.));
            b.quadratic_curve_to(p(13.5, 3.), p(14.5, 4.));
            b.line_to(p(15., 4.5));
        },
        Icon::ContentPaste => |b| {
            rect(b, 8., 2.5, 8., 4.5, 1.5);
            line(b, &[(8., 5.), (6., 5.)]);
            b.quadratic_curve_to(p(4., 5.), p(4., 7.));
            b.line_to(p(4., 19.5));
            b.quadratic_curve_to(p(4., 21.5), p(6., 21.5));
            b.line_to(p(18., 21.5));
            b.quadratic_curve_to(p(20., 21.5), p(20., 19.5));
            b.line_to(p(20., 7.));
            b.quadratic_curve_to(p(20., 5.), p(18., 5.));
            b.line_to(p(16., 5.));
        },
        Icon::Lock => |b| {
            rect(b, 4.5, 10., 15., 11., 3.);
            line(b, &[(7.5, 10.), (7.5, 7.5)]);
            b.bezier_curve_to(p(7.5, 1.25), p(16.5, 1.25), p(16.5, 7.5));
            b.line_to(p(16.5, 10.));
        },
        Icon::Error => |b| {
            b.circle(p(12., 12.), 9.75);
            line(b, &[(12., 7.25), (12., 12.75)]);
            dot(b, 12., 16.75);
        },
        Icon::Warning => |b| {
            line(b, &[(2.75, 17.75), (10.25, 4.5)]);
            b.quadratic_curve_to(p(12., 1.5), p(13.75, 4.5));
            b.line_to(p(21.25, 17.75));
            b.quadratic_curve_to(p(22.75, 20.5), p(19.5, 20.5));
            b.line_to(p(4.5, 20.5));
            b.quadratic_curve_to(p(1.25, 20.5), p(2.75, 17.75));
            b.close();
            line(b, &[(12., 9.), (12., 13.)]);
            dot(b, 12., 16.75);
        },
        Icon::Close => |b| {
            line(b, &[(5.5, 5.5), (18.5, 18.5)]);
            line(b, &[(5.5, 18.5), (18.5, 5.5)]);
        },
        Icon::Add => |b| {
            line(b, &[(3., 12.), (21., 12.)]);
            line(b, &[(12., 3.), (12., 21.)]);
        },
        Icon::Remove | Icon::HorizontalRule => |b| {
            line(b, &[(3., 12.), (21., 12.)]);
        },
        Icon::Check => |b| line(b, &[(4., 12.), (10., 18.), (20., 6.)]),
        Icon::KeyboardArrowDown | Icon::ArrowDropDown => {
            |b| line(b, &[(6.5, 9.7), (12., 15.2), (17.5, 9.7)])
        }
        Icon::KeyboardArrowUp => |b| line(b, &[(6.5, 14.3), (12., 8.8), (17.5, 14.3)]),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optical_grid_allows_room_for_round_caps_in_small_slots() {
        for side in [1., 8., 12., 14., 16., 18., 20., 24., 32.] {
            let (inset, scale, stroke) = metrics(side);
            assert!(inset >= stroke / 2.);
            assert!((inset + 12. * scale - side * 0.5).abs() < 0.001);
        }
        let (_, scale, stroke) = metrics(20.);
        assert!((1.4..=1.5).contains(&stroke));
        assert!((16.0..=17.0).contains(&(20. * scale + stroke)));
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
