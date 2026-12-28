//! A compact comment composer positioned by its target on the page.
use super::*;
use crate::column;
use crate::pdf::viewer::{TextEdit, editing::Destination};
use apochromatic_pdf::annotation::Annotation;
use apochromatic_pdf::geometry::Rect;
use iced::widget::opaque;
use iced::{Point, Rectangle};

const WIDTH: f32 = 304.;
const HEIGHT: f32 = 156.;
const GAP: f32 = 8.;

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

fn note_button(glyph: Icon, message: Message, label: String) -> Element<'static, Message> {
    component::tip_above(ui::icon_button(glyph).on_press(message), label)
}

fn cancel() -> Element<'static, Message> {
    note_button(
        Icon::Close,
        edit(EditMessage::CancelText),
        crate::fl!("common-cancel"),
    )
}

fn choose(destination: Destination, enabled: bool) -> Element<'static, Message> {
    let (glyph, detail) = match destination {
        Destination::Local => (Icon::FolderOpen, crate::fl!("markup-comments-local-help")),
        Destination::Pdf => (Icon::EditDocument, crate::fl!("markup-comments-pdf-help")),
    };
    let labels = column![
        ui::aligned(ui::styled(destination.label(), Type::LabelLarge)),
        ui::aligned(
            ui::styled(detail, Type::BodySmall)
                .line_height(text::LineHeight::Absolute(iced::Pixels(15.)))
                .style(style::on_surface_variant)
        ),
    ]
    .width(Fill);
    button::custom(
        ButtonKind::Row,
        row![ui::icon::symbol(glyph, 20.), labels]
            .spacing(10)
            .align_y(Center),
    )
    .width(Fill)
    .height(52.)
    .on_press_maybe(enabled.then(|| edit(EditMessage::ChooseDestination(Some(destination)))))
    .into()
}

fn storage_choice(local: bool) -> Element<'static, Message> {
    let title = ui::styled(crate::fl!("markup-comments-place"), Type::TitleSmall);
    let head = row![
        container(ui::aligned(title)).width(Fill).padding([0, 8]),
        cancel()
    ]
    .align_y(Center);
    opaque(
        container(column![
            head,
            choose(Destination::Local, local),
            choose(Destination::Pdf, true)
        ])
        .width(WIDTH)
        .height(HEIGHT)
        .padding(8)
        .style(style::menu),
    )
}

pub(super) fn note_card<'a>(
    editor: iced::widget::TextEditor<'a, iced::advanced::text::highlighter::PlainText, Message>,
    viewer: &'a PdfViewer,
    entry: &'a TextEdit,
    offscreen: bool,
) -> Element<'a, Message> {
    let Some(destination) = entry.destination(&viewer.edit) else {
        return storage_choice(viewer.edit.comments.can_save_local());
    };
    let annotation = &entry.annotation;
    let last = entry.last_page();
    let title = if last != entry.page {
        crate::fl!(
            "markup-notes-page",
            page = format!(
                "{}–{}",
                viewer.page_label(entry.page),
                viewer.page_label(last)
            )
        )
    } else if offscreen {
        crate::fl!("markup-notes-page", page = viewer.page_label(entry.page))
    } else {
        annotation
            .author
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| (!entry.about.is_empty()).then(|| heading(&entry.about)))
            .unwrap_or_else(|| crate::fl!("markup-tool-note"))
    };
    let title = container(ui::styled(title, Type::LabelLarge).wrapping(text::Wrapping::None))
        .width(Fill)
        .align_x(ui::dir::horizontal_start())
        .clip(true);
    let head = row![ui::icon::symbol(Icon::ChatBubble, 18.), title, cancel()]
        .spacing(7)
        .align_y(Center);
    let can_save = entry.can_save();
    let body = editor
        .key_binding(move |press| {
            use iced::keyboard::{Key, key::Named};
            use text_editor::Binding;
            match press.key.as_ref() {
                Key::Named(Named::Escape) => Some(Binding::Custom(edit(EditMessage::CancelText))),
                // What was just typed may not have been drawn yet, so whether
                // there is something to save is not known here.
                Key::Named(Named::Enter) if press.modifiers.command() => {
                    Some(Binding::Custom(edit(EditMessage::SaveComment)))
                }
                _ => Binding::from_key_press(press),
            }
        })
        .height(Fill)
        .font(ui::font::TEXT)
        .size(15)
        .line_height(text::LineHeight::Absolute(iced::Pixels(20.)))
        .padding([3, 0])
        .placeholder(crate::fl!("markup-note-placeholder"))
        .style(|theme: &Theme, _| {
            let scheme = Scheme::of(theme);
            text_editor::Style {
                background: Color::TRANSPARENT.into(),
                border: iced::Border::default(),
                placeholder: scheme.on_surface_variant,
                value: scheme.on_surface,
                selection: ui::faded(scheme.primary, 0.2),
            }
        });
    let mut actions = crate::line![].spacing(4).align_y(Center);
    if !entry.is_new_comment() {
        actions = actions.push(note_button(
            Icon::Delete,
            edit(EditMessage::Delete),
            crate::fl!("markup-delete"),
        ));
    }
    if !viewer.edit.flat {
        if entry.is_new_comment() {
            let picker = row![
                ui::styled(destination.label(), Type::LabelMedium),
                ui::icon::symbol(Icon::KeyboardArrowDown, 15.)
            ]
            .spacing(4)
            .align_y(Center);
            actions = actions.push(
                button::custom(ButtonKind::Plain, picker)
                    .on_press(edit(EditMessage::ChooseDestination(None))),
            );
        } else {
            actions = actions.push(
                ui::styled(destination.label(), Type::LabelMedium).style(style::on_surface_variant),
            );
        }
    }
    actions = actions.push(space().width(Fill)).push(
        button::button(ButtonKind::Filled, crate::fl!("common-save"))
            .on_press_maybe(can_save.then(|| edit(EditMessage::CommitText))),
    );
    let contents = column![head, body, actions].spacing(4);
    opaque(
        container(contents)
            .width(WIDTH)
            .height(HEIGHT)
            .padding([8, 12])
            .style(style::menu),
    )
}

pub(super) fn note_entry<'a>(
    viewer: &'a PdfViewer,
    page: usize,
    annotation: &'a Annotation,
    local: bool,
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
    let glyph = if local || annotation.is_comment() {
        Icon::ChatBubble
    } else {
        glyph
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
    let selected = if let Some(entry) = viewer.edit.text.as_ref() {
        entry.is_local() == local && entry.page == page && entry.annotation.id == annotation.id
    } else {
        !local
            && viewer
                .edit
                .selected
                .as_ref()
                .is_some_and(|(selected_page, id)| *selected_page == page && *id == annotation.id)
    };
    let mut label = crate::fl!("markup-notes-page", page = viewer.page_label(page));
    if local {
        label = format!("{} · {}", label, Destination::Local.label());
    }
    let page_label = ui::styled(label, Type::LabelSmall)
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
    .on_press(if local {
        edit(EditMessage::OpenLocal(page, annotation.id.clone()))
    } else {
        Message::ShowAnnotation(page, annotation.id.clone())
    })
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
        let mark = Rectangle::new(Point::new(340., 200.), iced::Size::new(400., 20.));
        let covers = |(x, y): (f32, f32)| {
            Rectangle::new(Point::new(x, y), iced::Size::new(WIDTH, HEIGHT)).intersects(&mark)
        };
        // Room beside the page on the right, on the left, and on neither.
        let at = |width, page| card_beside((width, 600.), mark, page);
        assert_eq!(at(1400., (250., 1000.)), (1000. + GAP, 200.));
        assert_eq!(at(1200., (320., 1190.)), (320. - GAP - WIDTH, 200.));
        assert_eq!(at(1200., (300., 1190.)), (340., 220. + GAP));
        assert_eq!(at(1000., (10., 990.)), (340., 220. + GAP));
        let low = Rectangle { y: 500., ..mark };
        let over = card_beside((1000., 600.), low, (10., 990.));
        assert_eq!(over, (340., 500. - HEIGHT - GAP));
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
