//! The start window: what the app is, a file to open and one to try. It is
//! drawn with plain shapes and text only, so it needs no graphics card.
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use apochromatic::shortcuts::{self, Action};
use apochromatic::ui::button::Kind;
use apochromatic::ui::{self, Icon, Type, component, style};
use iced::widget::{column, container, image, space, stack};
use iced::{Center, Element, Fill, Size, window};

use super::Message;

pub(super) static BRAND: LazyLock<image::Handle> = LazyLock::new(|| {
    ui::file_icons::texture(include_bytes!(
        "../../../../data/icons/hicolor/128x128/apps/io.github.ajhcs.Apochromatic.png"
    ))
});

/// Keep practice edits across launches just as for any other PDF. Publish
/// the complete sample atomically so two simultaneous launches never truncate it.
pub(super) fn practice_file() -> io::Result<PathBuf> {
    let dir = apochromatic_store::paths::data_dir()
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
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

/// The app icon's side, and the space under it, the title, the hint and
/// between the buttons.
const ICON: f32 = 52.;
const UNDER_ICON: f32 = 18.;
const UNDER_TITLE: f32 = 7.;
const UNDER_HINT: f32 = 22.;
const BETWEEN: f32 = 8.;
/// Beside everything in a narrow window.
const MARGIN: f32 = 16.;

pub(super) fn view(id: window::Id, size: Size, dark: bool) -> Element<'static, Message> {
    let open = apochromatic::fl!("app-start-open");
    let practice = apochromatic::fl!("app-start-practice");
    let keys = shortcuts::label(Action::Open);
    // The labels, and the icon, gaps and padding of each button.
    let wide = ui::font::measure(&open, Type::LabelLarge)
        + ui::font::measure(&practice, Type::LabelLarge)
        + keys
            .as_ref()
            .map_or(0., |keys| ui::font::measure(keys, Type::BodySmall) + 7.)
        + 2. * 51.
        + BETWEEN;
    let buttons = [
        ui::with_icon(Kind::Filled, Icon::FolderOpen, open)
            .large()
            .shortcut(keys)
            .on_press(Message::Perform(id, Action::Open))
            .into(),
        component::tip(
            ui::with_icon(Kind::Outlined, Icon::Draw, practice)
                .large()
                .on_press(Message::Practice(id)),
            apochromatic::fl!("app-start-practice-tip"),
        ),
    ];
    let buttons: Element<'_, Message> = if wide <= size.width - 2. * MARGIN {
        ui::dir::row(buttons).spacing(BETWEEN).into()
    } else {
        ui::dir::column(buttons)
            .spacing(BETWEEN)
            .align_x(Center)
            .into()
    };
    let middle = column![
        image(BRAND.clone()).width(ICON).height(ICON),
        space().height(UNDER_ICON),
        ui::styled("Apochromatic", Type::HeadlineSmall).size(23),
        space().height(UNDER_TITLE - 4.),
        ui::styled(apochromatic::fl!("app-start-hint"), Type::BodyMedium)
            .style(style::on_surface_variant)
            .center(),
        space().height(UNDER_HINT),
        buttons,
    ]
    .align_x(Center)
    .max_width(420);

    let (glyph, name, mode) = if dark {
        (
            Icon::LightMode,
            apochromatic::fl!("settings-appearance-light"),
            super::Appearance::Light,
        )
    } else {
        (
            Icon::DarkMode,
            apochromatic::fl!("settings-appearance-dark"),
            super::Appearance::Dark,
        )
    };
    let mut settings = apochromatic::fl!("action-settings");
    if let Some(keys) = shortcuts::label(Action::Settings) {
        settings.push_str(&format!("   {keys}"));
    }
    let corner = [
        component::tool(glyph, name, Some(Message::AppearanceSelected(mode))),
        component::tool(
            Icon::Settings,
            settings,
            Some(Message::Perform(id, Action::Settings)),
        ),
    ]
    .into_iter()
    .chain(ui::close_window(Message::CloseRequested(id)));
    stack![
        container(middle)
            .center(Fill)
            .padding(MARGIN)
            .style(style::surface),
        // In the same corner in every language, where windows have theirs.
        container(iced::widget::row(corner).spacing(component::GROUP_GAP))
            .align_right(Fill)
            .padding(8),
    ]
    .into()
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
