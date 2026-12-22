//! The start window keeps its controls and the optical surfaces beneath them
//! in the same logical coordinate space, including at fractional display scales.
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use iced::widget::{button, column, container, image, row, stack, text};
use iced::{
    Background, Border, Center, Color, Element, Fill, Font, Padding, Rectangle, Shadow, Size,
    Vector, gradient, window,
};
use prev::dialog::Format;
use prev::shortcuts::{self, Action};
use prev::ui::{self, Icon, Type, component};

use super::{Message, lens};

const PAPER: Color = Color::from_rgb8(249, 250, 255);
const INK: Color = Color::from_rgb8(13, 21, 66);

pub(super) static BRAND: LazyLock<image::Handle> = LazyLock::new(|| {
    ui::file_icons::texture(include_bytes!(
        "../../../../data/icons/hicolor/128x128/apps/io.github.ajhcs.Apochromatic.png"
    ))
});

/// Keep practice edits across launches just as for any other PDF. Publish
/// the complete sample atomically so two simultaneous launches never truncate it.
pub(super) fn practice_file() -> io::Result<PathBuf> {
    let dir =
        prev_store::paths::data_dir().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    sample_in(&dir)
}

fn sample_in(dir: &Path) -> io::Result<PathBuf> {
    let path = dir.join("Markup playground.pdf");
    if !path.try_exists()? {
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(include_bytes!("../../assets/Markup playground.pdf"))?;
        if let Err(error) = file.persist_noclobber(&path)
            && error.error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(error.error);
        }
    }
    Ok(path)
}

fn face(dark: bool, primary: bool, status: button::Status) -> button::Style {
    let over = status == button::Status::Hovered;
    let down = status == button::Status::Pressed;
    let (upper, lower) = if primary {
        let blue = if over {
            Color::from_rgb8(103, 113, 255)
        } else {
            Color::from_rgb8(87, 97, 245)
        };
        (ui::faded(blue, 0.97), Color::from_rgba8(45, 49, 184, 0.95))
    } else if dark {
        (
            Color::from_rgba8(55, 67, 117, if over { 0.90 } else { 0.74 }),
            ui::faded(INK, 0.65),
        )
    } else {
        (
            ui::faded(PAPER, if over { 0.90 } else { 0.60 }),
            ui::faded(PAPER, if over { 0.65 } else { 0.25 }),
        )
    };
    let finish = gradient::Linear::new(std::f32::consts::PI)
        .add_stop(0., if down { lower } else { upper })
        .add_stop(1., lower);
    button::Style {
        background: Some(Background::Gradient(finish.into())),
        text_color: if dark || primary { Color::WHITE } else { INK },
        border: Border {
            radius: 60.0.into(),
            width: 1.,
            color: ui::faded(Color::WHITE, if dark { 0.4 } else { 0.84 }),
        },
        shadow: Shadow {
            color: Color::from_rgba8(
                41,
                34,
                129,
                if down {
                    0.07
                } else if primary {
                    0.23
                } else {
                    0.14
                },
            ),
            offset: Vector::new(0., if over { 6. } else { 3. }),
            blur_radius: if over { 16. } else { 10. },
        },
        ..Default::default()
    }
}

fn place(
    bounds: Rectangle,
    item: impl Into<Element<'static, Message>>,
) -> Element<'static, Message> {
    container(item)
        .padding(Padding {
            top: bounds.y,
            left: bounds.x,
            ..Padding::ZERO
        })
        .into()
}

/// What `lens.wgsl` does to the art in the dark, for as long as the start
/// window is drawn without the GPU. Its picture covers this later, so the
/// two have to look the same.
fn shade() -> gradient::Linear {
    let navy = Color::from_rgb8(21, 25, 49);
    [
        (0.49, 0.90),
        (0.55, 0.65),
        (0.61, 0.39),
        (0.66, 0.18),
        (0.72, 0.05),
        (0.78, 0.),
    ]
    .into_iter()
    .fold(
        gradient::Linear::new(std::f32::consts::FRAC_PI_2),
        |shade, (at, share)| shade.add_stop(at, ui::faded(navy, share)),
    )
}

/// The light a glass pane lets through, likewise until the GPU draws it.
fn stand_in(pane: Rectangle, dark: bool) -> Element<'static, Message> {
    let (upper, lower) = if dark { (0.04, 0.02) } else { (0.55, 0.68) };
    let glass = gradient::Linear::new(std::f32::consts::PI)
        .add_stop(0., ui::faded(Color::WHITE, upper))
        .add_stop(1., ui::faded(Color::WHITE, lower));
    place(
        pane,
        container(iced::widget::space())
            .width(pane.width)
            .height(pane.height)
            .style(move |_| container::Style {
                background: Some(Background::Gradient(glass.into())),
                border: Border::default().rounded(60),
                ..Default::default()
            }),
    )
}

fn tool(glyph: Icon, hint: String, event: Message, dark: bool) -> Element<'static, Message> {
    component::tip(
        ui::glass::on_hover(
            button(container(ui::icon::symbol(glyph, 21.)).center(38))
                .padding(0)
                .on_press(event)
                .style(move |_, s| face(dark, false, s)),
        ),
        hint,
    )
}

fn dock(id: window::Id, dark: bool, unit: f32) -> Element<'static, Message> {
    let items = [
        Format::Pdf,
        Format::Png,
        Format::Jpeg,
        Format::Svg,
        Format::Text,
    ]
    .into_iter()
    .map(move |format| {
        let icon = ui::file_icons::icon(format);
        let tile = button(container(image(icon).width(unit - 6.).height(unit - 6.)).center(unit))
            .padding(0)
            .style(|_, s| button::Style {
                background: (s == button::Status::Pressed).then(|| ui::faded(INK, 0.08).into()),
                border: Border::default().rounded(14),
                ..Default::default()
            })
            .on_press(Message::OpenFormat(id, format));
        component::tip_above(ui::glass::on_hover(tile), format.label())
    });
    container(row(items).spacing(3))
        .padding([5, 11])
        .style(move |_| {
            let style = face(dark, false, button::Status::Active);
            container::Style {
                background: style.background,
                border: style.border,
                shadow: style.shadow,
                ..Default::default()
            }
        })
        .into()
}

pub(super) fn view(id: window::Id, size: Size, dark: bool) -> Element<'static, Message> {
    let (w, h) = (size.width, size.height);
    let ink = if dark { PAPER } else { INK };
    let short = h < 405.;
    let narrow = w < 745. || w < h * 1.20;
    let x = (w * 0.073).clamp(14., 136.);
    let room = (if narrow { w - 2. * x } else { w * 0.485 }).max(1.);
    let title = (room / 6.8).min(h * 0.132).clamp(22., 106.);
    let font = (w * 0.017).clamp(14., 20.);
    let y = (h * 0.445 - title * 0.91 - 36.).max(48.);
    let control_h = if short { 42. } else { 50. };
    let mut panes = Vec::with_capacity(5);
    let mut controls: Vec<Element<'static, Message>> = vec![];
    let mut add = |bounds: Rectangle, element| {
        panes.push(bounds);
        controls.push(place(bounds, element));
    };

    let open = prev::fl!("app-start-open");
    let practice = prev::fl!("app-start-practice");
    let key = shortcuts::label(Action::Open).unwrap_or_default();
    let open_width = (ui::font::measure(&open, Type::TitleMedium) + 72.).max(130.);
    let practice_width = (ui::font::measure(&practice, Type::TitleMedium) + 72.).max(148.);
    let key_width = ui::font::measure(&key, Type::LabelMedium) + 22.;
    let show_key = !key.is_empty() && open_width + practice_width + key_width + 14. < room;
    let first = open_width + if show_key { key_width } else { 0. };
    let stacked = first + practice_width + 14. > room && !short;
    let width = if stacked {
        first.max(practice_width).min(room)
    } else {
        first.min((room - practice_width - 12.).max(room * 0.46))
    };
    let base = y + title * 1.18;
    let hint = prev::fl!("app-start-hint");
    let hint_width = ui::font::measure(&hint, Type::BodyLarge) * font / 16.;
    let lines = (hint_width / (room * 0.94)).ceil().clamp(1., 3.);
    let show_hint = h >= 345.;
    let top = base
        + if show_hint {
            font * 1.42 * lines + if short { 16. } else { 34. }
        } else {
            12.
        };
    let primary = Rectangle {
        x,
        y: top,
        width,
        height: control_h,
    };
    let secondary = Rectangle {
        x: if stacked { x } else { x + width + 12. },
        y: if stacked { top + control_h + 10. } else { top },
        width: if stacked {
            width
        } else {
            practice_width.min((room - width - 12.).max(0.))
        },
        height: control_h,
    };
    let mut label = row![
        ui::icon::symbol(Icon::FolderOpen, 22.),
        ui::styled(open, Type::TitleMedium)
    ]
    .spacing(9)
    .align_y(Center);
    if show_key {
        label = label.push(
            container(ui::styled(key, Type::LabelMedium).color(ui::faded(Color::WHITE, 0.96)))
                .padding([2, 6])
                .style(|_| container::Style {
                    background: Some(ui::faded(Color::WHITE, 0.15).into()),
                    border: Border::default().rounded(7),
                    ..Default::default()
                }),
        );
    }
    add(
        primary,
        button(container(label).center_x(width).center_y(control_h))
            .padding(0)
            .on_press(Message::Perform(id, Action::Open))
            .style(move |_, s| face(dark, true, s))
            .into(),
    );
    let try_label = row![
        ui::icon::symbol(Icon::Draw, 22.),
        ui::styled(practice, Type::TitleMedium)
    ]
    .align_y(Center)
    .spacing(9);
    add(
        secondary,
        component::tip(
            button(
                container(try_label)
                    .center_x(secondary.width)
                    .center_y(control_h),
            )
            .padding(0)
            .on_press(Message::Practice(id))
            .style(move |_, s| face(dark, false, s)),
            prev::fl!("app-start-practice-tip"),
        ),
    );
    let unit = (w * 0.052).clamp(40., 56.);
    let bottom = (h * 0.075).clamp(16., 66.);
    if h - bottom - unit - 10. > secondary.y + control_h + 22. && w > 360. {
        add(
            Rectangle {
                x,
                y: h - bottom - unit - 10.,
                width: unit * 5. + 34.,
                height: unit + 10.,
            },
            dock(id, dark, unit),
        );
    }
    let close = ui::close_window(Message::CloseRequested(id));
    let right = w - if close.is_some() { 106. } else { 58. };
    let (glyph, name, mode) = if dark {
        (
            Icon::LightMode,
            prev::fl!("settings-appearance-light"),
            super::Appearance::Light,
        )
    } else {
        (
            Icon::DarkMode,
            prev::fl!("settings-appearance-dark"),
            super::Appearance::Dark,
        )
    };
    add(
        Rectangle {
            x: right - 46.,
            y: 18.,
            width: 38.,
            height: 38.,
        },
        tool(glyph, name, Message::AppearanceSelected(mode), dark),
    );
    let mut settings = prev::fl!("action-settings");
    if let Some(key) = shortcuts::label(Action::Settings) {
        settings.push_str(&format!("   {key}"));
    }
    add(
        Rectangle {
            x: right,
            y: 18.,
            width: 38.,
            height: 38.,
        },
        tool(
            Icon::Settings,
            settings,
            Message::Perform(id, Action::Settings),
            dark,
        ),
    );

    let stand_ins: Vec<_> = panes.iter().map(|pane| stand_in(*pane, dark)).collect();
    let mut content = stack![
        image(lens::background())
            .width(Fill)
            .height(Fill)
            .content_fit(iced::ContentFit::Cover),
        container(iced::widget::space())
            .width(Fill)
            .height(Fill)
            .style(move |_| {
                container::Style {
                    background: dark.then(|| Background::Gradient(shade().into())),
                    ..Default::default()
                }
            }),
        stack(stand_ins).width(Fill).height(Fill),
        lens::backdrop(dark, panes),
    ];
    if narrow {
        content = content.push(
            container(iced::widget::space())
                .width(Fill)
                .height(Fill)
                .style(move |_| container::Style {
                    background: Some(ui::faded(if dark { INK } else { PAPER }, 0.76).into()),
                    ..Default::default()
                }),
        );
    }
    let mut title_block = column![
        text("Apochromatic")
            .size(title)
            .font(Font::with_name("DM Serif Display"))
            .line_height(iced::widget::text::LineHeight::Relative(1.12))
            .color(ink)
    ]
    .spacing(8);
    if show_hint {
        title_block = title_block.push(
            text(hint)
                .width(room)
                .size(font)
                .color(ui::faded(ink, 0.84))
                .shaping(iced::widget::text::Shaping::Advanced),
        );
    }
    content = content.push(place(
        Rectangle {
            x,
            y,
            width: room,
            height: top - y,
        },
        title_block,
    ));
    for control in controls {
        content = content.push(control);
    }
    if let Some(close) = close {
        content = content.push(container(close).align_right(Fill).padding(16));
    }
    content.into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn sample_is_a_pdf_and_never_replaces_practice_edits() {
        let root = tempfile::tempdir().unwrap();
        let file = super::sample_in(root.path()).unwrap();
        assert!(std::fs::read(&file).unwrap().starts_with(b"%PDF"));
        std::fs::write(&file, "my saved edits").unwrap();
        let again = super::sample_in(root.path()).unwrap();
        assert_eq!(std::fs::read(again).unwrap(), b"my saved edits");
    }
}
