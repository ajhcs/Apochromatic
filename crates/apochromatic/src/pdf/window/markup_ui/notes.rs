//! A small sheet of stationery over the page. Only the editor and sidebar
//! use this artwork. The underlying document keeps a standard PDF note.
use super::*;
use crate::column;
use apochromatic_pdf::annotation::Annotation;
use apochromatic_pdf::geometry::Rect;
use iced::widget::{canvas, opaque};
use iced::{Point, Rectangle};

const WIDTH: f32 = 260.;
const HEIGHT: f32 = 196.;
const GAP: f32 = 8.;

/// Open to the left of markers near the right edge, and slide upwards if
/// necessary to keep the editor and both actions in the viewport.
pub(super) fn card_position(
    viewer: &PdfViewer,
    origin: (f32, f32),
    marker_width: f32,
) -> (f32, f32) {
    place_card(
        (viewer.view.width, viewer.view.height),
        origin,
        marker_width,
    )
}

fn place_card((width, height): (f32, f32), origin: (f32, f32), marker_width: f32) -> (f32, f32) {
    let (x, y) = origin;
    let right = x + marker_width + GAP;
    let left = x - WIDTH - GAP;
    let x = if right + WIDTH > width && left >= 0. {
        left
    } else {
        right
    };
    (
        x.clamp(0., (width - WIDTH).max(0.)),
        y.clamp(0., (height - HEIGHT).max(0.)),
    )
}

pub(super) struct MarkPosition {
    pub at: (f32, f32),
    pub offscreen: bool,
}

/// A selection can end far from the reader, even on a page outside the
/// current spread. Keep its note in view and identify the page in the heading.
pub(super) fn mark_position(
    layout: &layout::Layout,
    view: layout::Area,
    page: usize,
    rect: Rect,
) -> MarkPosition {
    let corner = MarkPosition {
        at: (
            (view.width - WIDTH - GAP).max(0.),
            GAP.min((view.height - HEIGHT).max(0.)),
        ),
        offscreen: true,
    };
    let Some(area) = layout.page_area(page) else {
        return corner;
    };
    let scale = layout::points_to_pixels(layout.zoom);
    let left = area.x - view.x;
    let mark = Rectangle::new(
        Point::new(left + rect.x0 * scale, area.y - view.y + rect.y0 * scale),
        iced::Size::new(rect.width(), rect.height()) * scale,
    );
    if !mark.intersects(&Rectangle::with_size(iced::Size::new(
        view.width,
        view.height,
    ))) {
        return corner;
    }
    MarkPosition {
        at: card_beside((view.width, view.height), mark, (left, left + area.width)),
        offscreen: false,
    }
}

/// Beside the page if there is room, or else under the mark or over it, so
/// that the card never covers the words it is about. All in view pixels;
/// `page` is where the page begins and ends across.
fn card_beside((width, height): (f32, f32), mark: Rectangle, page: (f32, f32)) -> (f32, f32) {
    let level = mark.y.clamp(0., (height - HEIGHT).max(0.));
    if page.1 + GAP + WIDTH <= width {
        return (page.1 + GAP, level);
    }
    if page.0 - GAP - WIDTH >= 0. {
        return (page.0 - GAP - WIDTH, level);
    }
    let x = mark.x.clamp(0., (width - WIDTH).max(0.));
    let under = mark.y + mark.height + GAP;
    let over = mark.y - HEIGHT - GAP;
    if under + HEIGHT <= height {
        (x, under)
    } else if over >= 0. {
        (x, over)
    } else {
        // Too tall a mark for this view: beside it, as far as that goes.
        place_card((width, height), (mark.x, mark.y), mark.width)
    }
}

/// The words a mark is about, short enough for the card's heading: the
/// beginning and the end, as those show how far it goes.
fn heading(about: &str) -> String {
    const LONGEST: usize = 18;
    let characters: Vec<char> = about.chars().collect();
    if characters.len() <= LONGEST {
        return format!("“{about}”");
    }
    let part = |range: &[char]| range.iter().collect::<String>();
    let start = part(&characters[..9]);
    let end = part(&characters[characters.len() - 7..]);
    format!("“{}…{}”", start.trim_end(), end.trim_start())
}

fn ink(theme: &Theme) -> Color {
    if Scheme::of(theme).dark {
        Color::from_rgb8(249, 248, 244)
    } else {
        Color::from_rgb8(43, 43, 45)
    }
}

/// Keep the fold in the margin, outside the editor's scrollable text.
struct Paper;

impl canvas::Program<Message> for Paper {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        use canvas::gradient::Linear;
        use canvas::{Frame, Path, Stroke};
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        if w < 56. || h < 56. {
            return Vec::new();
        }
        let dark = Scheme::of(theme).dark;
        let rgb = Color::from_rgb8;
        let (top, bottom, fold, star) = if dark {
            (
                rgb(47, 47, 53),
                rgb(36, 36, 43),
                rgb(119, 118, 131),
                rgb(224, 196, 141),
            )
        } else {
            (
                rgb(255, 254, 249),
                rgb(248, 246, 235),
                rgb(219, 211, 188),
                rgb(139, 112, 59),
            )
        };
        let p = Point::new;
        let (x, y) = (w - 21., h - 21.);
        let sheet = Path::new(|b| {
            b.move_to(p(16., 0.));
            b.line_to(p(w - 16., 0.));
            b.quadratic_curve_to(p(w, 0.), p(w, 16.));
            b.line_to(p(w, y));
            b.line_to(p(x, h));
            b.line_to(p(16., h));
            b.quadratic_curve_to(p(0., h), p(0., h - 16.));
            b.line_to(p(0., 16.));
            b.quadratic_curve_to(p(0., 0.), p(16., 0.));
            b.close();
        });
        frame.fill(
            &sheet,
            Linear::new(p(0., 0.), p(w * 0.42, h))
                .add_stop(0., top)
                .add_stop(1., bottom),
        );
        frame.stroke(&sheet, Stroke::default().with_color(ui::faded(fold, 0.55)));
        let curl = Path::new(|b| {
            b.move_to(p(w, y));
            b.quadratic_curve_to(p(x - 5., y - 5.), p(x, h));
            b.close();
        });
        frame.fill(
            &curl,
            Linear::new(p(x, y), p(x + 11., y + 11.))
                .add_stop(0., top)
                .add_stop(1., fold),
        );
        // Keep the small gold star on the leading side of the heading.
        let x = if ui::dir::mirrored() { w - 21. } else { 21. };
        let (y, r) = (26., 6.);
        let glint = Path::new(|b| {
            b.move_to(p(x, y - r));
            for tip in [p(x + r, y), p(x, y + r), p(x - r, y), p(x, y - r)] {
                b.quadratic_curve_to(p(x, y), tip);
            }
            b.close();
        });
        frame.fill(&glint, star);
        frame.stroke(
            &Path::line(p(15., 48.), p(w - 15., 48.)),
            Stroke::default().with_color(ui::faded(ink(theme), 0.12)),
        );
        vec![frame.into_geometry()]
    }
}

fn note_button(glyph: Icon, message: Message, label: String) -> Element<'static, Message> {
    component::tip_above(ui::icon_button(glyph).on_press(message), label)
}

pub(super) fn note_card<'a>(
    editor: iced::widget::TextEditor<'a, iced::advanced::text::highlighter::PlainText, Message>,
    about: &str,
    annotation: &'a Annotation,
    page: Option<String>,
) -> Element<'a, Message> {
    let title = annotation
        .author
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| (!about.is_empty()).then(|| heading(about)))
        .unwrap_or_else(|| crate::fl!("markup-kind-note"));
    let title = match page {
        Some(page) => text(format!("{page}\n{title}"))
            .size(13)
            .line_height(text::LineHeight::Absolute(iced::Pixels(15.))),
        None => text(title).size(15),
    };
    let heading = container(
        title
            .font(ui::font::TEXT)
            .shaping(text::Shaping::Advanced)
            .wrapping(text::Wrapping::None),
    )
    .width(Fill)
    .align_x(ui::dir::horizontal_start())
    .center_y(30)
    .clip(true);
    let head = row![
        space().width(15),
        heading,
        note_button(
            Icon::Delete,
            edit(EditMessage::Delete),
            crate::fl!("markup-note-delete")
        ),
        note_button(
            Icon::Check,
            edit(EditMessage::CommitText),
            crate::fl!("markup-note-done")
        ),
    ]
    .spacing(6)
    .align_y(Center);
    let body = editor
        .key_binding(|press| {
            use iced::keyboard::{Key, key::Named};
            use text_editor::Binding;
            // Escape, or Ctrl+Enter as where messages are sent, is done
            // with the note; one press, not one to leave the text first.
            match press.key.as_ref() {
                Key::Named(Named::Escape) => Some(Binding::Custom(edit(EditMessage::CommitText))),
                Key::Named(Named::Enter) if press.modifiers.command() => {
                    Some(Binding::Custom(edit(EditMessage::CommitText)))
                }
                _ => Binding::from_key_press(press),
            }
        })
        .height(Fill)
        .font(iced::Font::with_name("Patrick Hand"))
        .size(18)
        .line_height(text::LineHeight::Absolute(iced::Pixels(23.)))
        .padding([0, 2])
        .placeholder(crate::fl!("markup-note-placeholder"))
        .style(|theme: &Theme, _| text_editor::Style {
            background: Color::TRANSPARENT.into(),
            border: iced::Border::default(),
            placeholder: ui::faded(ink(theme), 0.69),
            value: ink(theme),
            selection: ui::faded(Scheme::of(theme).primary, 0.18),
        });
    let content = column![head, body]
        .spacing(14)
        .height(Fill)
        .padding(iced::Padding {
            top: 10.,
            right: 14.,
            bottom: 20.,
            left: 14.,
        });
    opaque(
        container(stack![canvas(Paper).width(WIDTH).height(HEIGHT), content]).style(
            |theme: &Theme| container::Style {
                text_color: Some(ink(theme)),
                border: iced::border::rounded(16),
                shadow: iced::Shadow {
                    color: Color::from_rgba8(19, 18, 23, 0.14),
                    offset: iced::Vector::new(0., 4.),
                    blur_radius: 13.,
                },
                ..Default::default()
            },
        ),
    )
}

pub(super) fn note_entry<'a>(
    viewer: &'a PdfViewer,
    page: usize,
    annotation: &'a Annotation,
) -> Element<'a, Message> {
    let (glyph, fallback) = match &annotation.kind {
        Kind::Markup { style, .. } => {
            let (label, glyph) = markup_label(*style);
            (glyph, label)
        }
        Kind::Note => (Icon::StickyNote, crate::fl!("markup-kind-note")),
        Kind::FreeText => (Icon::TextFields, crate::fl!("markup-kind-text-box")),
        Kind::Stamp => (Icon::Signature, crate::fl!("markup-kind-stamp")),
        Kind::Redact => (Icon::RemoveSelection, crate::fl!("markup-kind-redaction")),
        _ => (Icon::Shapes, crate::fl!("markup-kind-shape")),
    };
    let color = annotation.style.color.map(to_color);
    let marker = container(ui::icon::symbol(glyph, 20.))
        .center(24)
        .style(move |theme: &Theme| {
            let s = Scheme::of(theme);
            let tint = color.unwrap_or(s.on_surface_variant);
            container::Style {
                text_color: Some(ui::blend(s.on_surface_variant, tint, 0.2)),
                ..Default::default()
            }
        });
    // Cap the shaping work, then clip to two lines even in narrow sidebars.
    let mut chars = annotation.contents.trim().chars();
    let mut snippet: String = chars.by_ref().take(72).collect();
    if snippet.is_empty() {
        snippet = fallback;
    } else {
        snippet = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
        if chars.next().is_some() {
            snippet.push('…');
        }
    }
    let selected = viewer
        .edit
        .selected
        .as_ref()
        .is_some_and(|(selected_page, id)| *selected_page == page && *id == annotation.id);
    let page_label = ui::styled(
        crate::fl!("markup-notes-page", page = viewer.page_label(page)),
        Type::LabelSmall,
    )
    .wrapping(text::Wrapping::None)
    .style(style::on_surface_variant);
    let preview = ui::styled(snippet, Type::BodyMedium)
        .line_height(text::LineHeight::Absolute(iced::Pixels(18.)));
    let labels = column![
        container(ui::aligned(page_label)).height(16).clip(true),
        container(ui::aligned(preview)).max_height(36).clip(true),
    ]
    .spacing(2)
    .width(Fill);
    button::custom(
        ButtonKind::Row,
        row![marker, labels].spacing(10).align_y(Center),
    )
    .selected(selected)
    .height(64.0)
    .width(Fill)
    .on_press(Message::ShowAnnotation(page, annotation.id.clone()))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use apochromatic_pdf::geometry::Size;
    use layout::{Area, ViewMode};

    #[test]
    fn a_mark_on_another_page_keeps_the_whole_editor_visible() {
        let view = Area {
            width: 1000.,
            height: 600.,
            ..Area::default()
        };
        let pages = [Size::new(612., 792.); 12];
        let rect = Rect::new(72., 120., 450., 135.);
        for mode in [
            ViewMode::Continuous,
            ViewMode::SinglePage,
            ViewMode::TwoPages,
        ] {
            let layout = layout::layout(mode, &pages, 0, 1., Size::new(view.width, view.height));
            let card = mark_position(&layout, view, 11, rect);
            assert!(card.offscreen);
            let (x, y) = card.at;
            assert!(x >= 0. && x + WIDTH <= view.width);
            assert!(y >= 0. && y + HEIGHT <= view.height);
            assert!(!mark_position(&layout, view, 0, rect).offscreen);
        }
    }

    #[test]
    fn a_marks_card_follows_its_words_only_while_they_are_in_view() {
        let layout = layout::layout(
            ViewMode::Continuous,
            &[Size::new(612., 792.)],
            0,
            1.,
            Size::new(500., 400.),
        );
        let rect = Rect::new(72., 120., 180., 135.);
        let at = |x, y| {
            mark_position(
                &layout,
                Area {
                    x,
                    y,
                    width: 500.,
                    height: 400.,
                },
                0,
                rect,
            )
        };
        let above = at(0., 450.);
        assert!(above.offscreen && above.at.1 >= 0. && above.at.1 + HEIGHT <= 400.);
        assert!(at(300., 0.).offscreen);
        assert!(!at(150., 0.).offscreen);
    }

    #[test]
    fn a_marks_card_leaves_its_words_in_view() {
        let mark = Rectangle::new(Point::new(300., 200.), iced::Size::new(400., 20.));
        let covers = |(x, y): (f32, f32)| {
            Rectangle::new(Point::new(x, y), iced::Size::new(WIDTH, HEIGHT)).intersects(&mark)
        };
        // Room beside the page on the right, on the left, and on neither.
        let at = |width, page| card_beside((width, 600.), mark, page);
        assert_eq!(at(1400., (250., 1000.)), (1000. + GAP, 200.));
        assert_eq!(at(1200., (300., 1190.)), (300. - GAP - WIDTH, 200.));
        assert_eq!(at(1000., (10., 990.)), (300., 220. + GAP));
        let low = Rectangle { y: 500., ..mark };
        let over = card_beside((1000., 600.), low, (10., 990.));
        assert_eq!(over, (300., 500. - HEIGHT - GAP));
        assert!(!covers(at(1400., (250., 1000.))) && !covers(at(1000., (10., 990.))));
    }

    #[test]
    fn a_heading_shows_where_the_words_begin_and_end() {
        assert_eq!(heading("proves"), "“proves”");
        assert_eq!(
            heading("The coating proves that wear drops."),
            "“The coati…drops.”"
        );
    }

    #[test]
    fn note_card_stays_beside_the_pin_and_inside_the_visible_page() {
        let view = (780., 500.);
        assert_eq!(place_card(view, (55., 40.), 18.), (81., 40.));
        assert_eq!(
            place_card(view, (755., 469.), 18.),
            (755. - WIDTH - GAP, 500. - HEIGHT)
        );
        assert_eq!(place_card((180., 150.), (148., 140.), 18.), (0., 0.));
    }
}
