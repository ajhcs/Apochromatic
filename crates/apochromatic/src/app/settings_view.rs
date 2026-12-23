//! Settings stay over the current document. At desktop sizes the sections
//! are listed down the side. Small windows keep the same destinations in an
//! icon strip and let the preference rows use the entire width.

use apochromatic::default_app;
use apochromatic::ui::button::{self, Kind};
use apochromatic::ui::dir::row;
use apochromatic::ui::pane::separator;
use apochromatic::ui::{self, Icon, Type, component, style};
use apochromatic::{column, row};
use apochromatic_store::settings::Appearance;
use iced::widget::{
    Column, container, image, keyed_column, mouse_area, opaque, space, text_input, toggler,
};
use iced::{Center, Color, Element, Fill, Font, Length, Size, Theme, border, window};

use super::{Apochromatic, Message, Storage, chosen_accent, color_to_hex, shown_path, welcome};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Appearance,
    Editor,
    Storage,
}

impl std::fmt::Display for SettingsTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label())
    }
}

impl SettingsTab {
    const ALL: [Self; 4] = [Self::General, Self::Appearance, Self::Editor, Self::Storage];

    fn label(self) -> String {
        match self {
            Self::General => apochromatic::fl!("settings-tab-general"),
            Self::Appearance => apochromatic::fl!("settings-appearance"),
            Self::Editor => apochromatic::fl!("settings-text-editor"),
            Self::Storage => apochromatic::fl!("settings-storage"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::General => Icon::Tune,
            Self::Appearance => Icon::LightMode,
            Self::Editor => Icon::EditDocument,
            Self::Storage => Icon::FolderOpen,
        }
    }
}

/// The list of sections, in the color of a window's side panel. Its corners
/// follow the dialog's, inside its hairline.
fn rail_ground(theme: &Theme) -> container::Style {
    let radius = (ui::shape::surface() - 1.).max(0.);
    let mut look = style::side(theme);
    look.border.radius = if ui::dir::mirrored() {
        border::right(radius)
    } else {
        border::left(radius)
    };
    look
}

/// The shared row button keeps tab focus, Enter, Space and touch handling.
fn choice<'a>(
    content: impl Into<Element<'a, Message>>,
    selected: bool,
    message: Message,
    width: Length,
) -> Element<'a, Message> {
    button::custom(Kind::Row, content)
        .unpadded()
        .width(width)
        .selected(selected)
        .on_press(message)
        .into()
}

fn title<'a>(label: String) -> Element<'a, Message> {
    ui::aligned(ui::styled(label, Type::TitleSmall))
}

fn note<'a>(label: String) -> Element<'a, Message> {
    ui::aligned(
        ui::styled(label, Type::BodyMedium)
            .size(13)
            .style(style::on_surface_variant),
    )
}

fn switch_row<'a>(
    label: String,
    detail: String,
    on: bool,
    toggled: fn(bool) -> Message,
) -> Element<'a, Message> {
    row![
        column![title(label), note(detail)].spacing(3).width(Fill),
        toggler(on).on_toggle(toggled).size(21).style(style::switch),
    ]
    .spacing(18)
    .align_y(Center)
    .into()
}

/// Explanatory text is available on hover.
fn preference<'a>(
    label: String,
    detail: String,
    control: impl Into<Element<'a, Message>>,
    stacked: bool,
) -> Element<'a, Message> {
    let title = container(component::tip(title(label), detail)).width(Fill);
    let control: Element<'a, Message> = control.into();
    if stacked {
        column![title, control].width(Fill).spacing(3).into()
    } else {
        row![title, control]
            .width(Fill)
            .spacing(14)
            .align_y(Center)
            .into()
    }
}

fn slider<'a>(
    value_label: String,
    range: std::ops::RangeInclusive<f32>,
    value: f32,
    step: f32,
    changed: fn(f32) -> Message,
    stacked: bool,
) -> Element<'a, Message> {
    let track = iced::widget::slider(range, value, changed)
        .step(step)
        .on_release(Message::SliderReleased)
        .width(if stacked { Fill } else { Length::Fixed(150.) })
        .height(28)
        .style(style::slider);
    row![
        track,
        container(ui::styled(value_label, Type::LabelLarge).style(style::on_surface_variant))
            .width(54)
            .align_x(iced::Right)
    ]
    .spacing(10)
    .align_y(Center)
    .into()
}

fn field<'a>(label: String, input: Element<'a, Message>, stacked: bool) -> Element<'a, Message> {
    let value = container(input);
    if stacked {
        column![title(label), value].spacing(6).width(Fill).into()
    } else {
        row![
            container(title(label)).width(Length::FillPortion(3)),
            value.width(Length::FillPortion(4)),
        ]
        .align_y(Center)
        .spacing(16)
        .width(Fill)
        .into()
    }
}

fn font_row<'a>(
    label: String,
    detail: String,
    input: Element<'a, Message>,
    font: Font,
) -> Element<'a, Message> {
    let sample = ui::styled("Aa", Type::TitleMedium)
        .font(font)
        .style(style::on_surface_variant);
    let caption = row![title(label), sample].spacing(10).align_y(Center);
    column![caption, container(input).width(Fill), note(detail),]
        .spacing(5)
        .width(Fill)
        .into()
}

fn build_info<'a>() -> Element<'a, Message> {
    let version = env!("CARGO_PKG_VERSION");
    let build = if apochromatic_store::paths::PRODUCTION {
        apochromatic::fl!(
            "settings-version",
            version = version,
            build = env!("APOCHROMATIC_COMMIT")
        )
    } else {
        let build = concat!(
            env!("APOCHROMATIC_COMMIT"),
            ", ",
            env!("APOCHROMATIC_BUILT"),
            " UTC"
        );
        apochromatic::fl!(
            "settings-version-development",
            version = version,
            build = build
        )
    };
    let link = row![
        image(welcome::BRAND.clone()).width(17).height(17),
        ui::styled(format!("GitHub · {version}"), Type::BodySmall),
        ui::icon::symbol(Icon::OpenInNew, 14.),
    ]
    .spacing(6)
    .align_y(Center);
    component::tip_above(
        button::custom(Kind::Row, link).on_press(Message::OpenReleases),
        build,
    )
}

/// The three are equally wide. Narrow displays keep all three options, showing their labels on hover.
fn appearance_modes<'a>(active: Appearance, width: f32) -> Element<'a, Message> {
    let modes = [
        (
            Appearance::System,
            Icon::DesktopWindows,
            apochromatic::fl!("settings-appearance-system"),
        ),
        (
            Appearance::Light,
            Icon::LightMode,
            apochromatic::fl!("settings-appearance-light"),
        ),
        (
            Appearance::Dark,
            Icon::DarkMode,
            apochromatic::fl!("settings-appearance-dark"),
        ),
    ];
    let longest = modes
        .iter()
        .map(|(_, _, label)| ui::font::measure(label, Type::LabelLarge))
        .fold(0., f32::max);
    let span = (3. * (longest + 54.) + 12.).max(324.).min(width.max(1.));
    let compact = 3. * (longest + 46.) + 12. > span;
    let items = modes.into_iter().map(|(mode, icon, label)| {
        let glyph = ui::icon::symbol(icon, 17.);
        let contents: Element<'a, Message> = if compact {
            glyph
        } else {
            row![glyph, ui::styled(label.clone(), Type::LabelLarge)]
                .spacing(7)
                .align_y(Center)
                .into()
        };
        let segment = choice(
            container(contents).center_x(Fill).center_y(32),
            active == mode,
            Message::AppearanceSelected(mode),
            Fill,
        );
        if compact {
            component::tip(segment, label)
        } else {
            segment
        }
    });
    container(row(items).spacing(component::GROUP_GAP).width(Fill))
        .width(span)
        .into()
}

impl Apochromatic {
    fn navigation<'a>(&self, tab: SettingsTab, compact: bool) -> Element<'a, Message> {
        let selected = self.settings_tab == tab;
        let msg = Message::SettingsTab(tab);
        let icon = ui::icon::symbol(tab.icon(), 20.);
        if compact {
            let control = choice(
                container(icon).center(button::HEIGHT),
                selected,
                msg,
                Length::Fixed(button::HEIGHT),
            );
            return component::tip(control, tab.label());
        }
        let label = ui::styled(tab.label(), Type::LabelLarge);
        let contents = row![icon, ui::aligned(label)].spacing(10).align_y(Center);
        choice(
            container(contents).padding([0, 8]).width(Fill),
            selected,
            msg,
            Fill,
        )
    }

    fn navigation_rail<'a>(&self, width: f32) -> Element<'a, Message> {
        let title = ui::styled(apochromatic::fl!("settings-title"), Type::TitleSmall)
            .style(style::on_surface_variant);
        let links = ui::dir::column(SettingsTab::ALL.map(|tab| self.navigation(tab, false)))
            .spacing(component::GROUP_GAP);
        container(
            column![
                container(ui::aligned(title)).padding([0, 8]),
                links,
                space().height(Fill),
                build_info(),
            ]
            .spacing(13)
            .height(Fill),
        )
        .padding(iced::Padding {
            top: 20.,
            right: 8.,
            bottom: 8.,
            left: 8.,
        })
        .width(width)
        .height(Fill)
        .style(rail_ground)
        .into()
    }

    pub(super) fn settings_dialog(&self, id: window::Id) -> Element<'_, Message> {
        let size = self
            .windows
            .get(&id)
            .map_or(Size::new(1024., 592.), |w| w.size);
        let margin = if size.width < 700. || size.height < 480. {
            10.
        } else {
            22.
        };
        let width = (size.width - 2. * margin).clamp(1., 768.);
        let height = (size.height - 2. * margin).clamp(1., 456.);
        let widest = SettingsTab::ALL
            .iter()
            .map(|tab| ui::font::measure(&tab.label(), Type::LabelLarge))
            .fold(0., f32::max);
        let rail = (widest + 87.).clamp(177., 222.);
        let compact = width < rail + 422. || height < 330. || widest > rail - 75.;
        let body = width - if compact { 2. } else { 2. + rail };
        let inset = if body < 490. { 18. } else { 30. };
        let usable = body - 2. * inset;
        let mut content = match self.settings_tab {
            SettingsTab::General => self.general_settings(usable),
            SettingsTab::Appearance => self.appearance_settings(usable),
            SettingsTab::Editor => self.editor_settings(),
            SettingsTab::Storage => self.storage_settings(),
        }
        .width(Fill);
        if let Some(error) = &self.settings_error {
            content = content.push(ui::aligned(
                ui::styled(error, Type::BodyMedium).style(style::error_text),
            ));
        }
        if compact {
            content = content.push(separator()).push(build_info());
        }
        let heading = ui::pane::heading(self.settings_tab.label(), Message::CloseSettings(id));
        // Key the scroll state to the destination. Switching from a scrolled
        // page always starts at the first control of the newly selected pane.
        let scroll = component::scroll(
            container(content)
                .padding(iced::Padding {
                    top: 6.,
                    bottom: 20.,
                    left: inset,
                    right: inset,
                })
                .width(Fill),
        )
        .height(Fill);
        let page = container(
            column![
                container(heading).padding(ui::dir::padding(16., 16., 12., inset)),
                keyed_column([(self.settings_tab, scroll.into())])
                    .width(Fill)
                    .height(Fill),
            ]
            .width(Fill),
        )
        .height(Fill)
        .width(Fill);
        let inner: Element<'_, Message> = if compact && body < 185. {
            // Some document windows can be resized below the welcome
            // window's minimum width. Keep all four targets accessible.
            let tabs = ui::dropdown::pick(
                SettingsTab::ALL,
                Some(self.settings_tab),
                Message::SettingsTab,
            )
            .width(Fill);
            column![tabs, page].spacing(6).into()
        } else if compact {
            let links = row(SettingsTab::ALL.map(|tab| self.navigation(tab, true)))
                .spacing(6)
                .align_y(Center);
            column![container(links).padding([12, 4]).center_x(Fill), page].into()
        } else {
            row![self.navigation_rail(rail), page].into()
        };
        let card = container(inner)
            .padding(1)
            .width(width)
            .height(height)
            .style(style::dialog);
        mouse_area(container(opaque(card)).center(Fill).style(style::scrim))
            .on_press(Message::CloseSettings(id))
            .into()
    }

    fn general_settings(&self, width: f32) -> Column<'_, Message> {
        let rows = column![
            field(
                apochromatic::fl!("settings-language"),
                self.language_field(),
                width < 445.
            ),
            column![
                field(
                    apochromatic::fl!("settings-input-language"),
                    self.input_language_field(),
                    width < 445.
                ),
                note(apochromatic::fl!("settings-input-language-note")),
            ]
            .spacing(9)
            .width(Fill),
            separator(),
            self.default_app_view(width),
        ]
        .spacing(15);
        if !cfg!(windows) {
            return rows;
        }
        rows.push(separator()).push(switch_row(
            apochromatic::fl!("settings-tray"),
            apochromatic::fl!("settings-tray-note"),
            self.settings.keep_in_tray,
            Message::KeepInTrayToggled,
        ))
    }

    fn default_app_view(&self, width: f32) -> Element<'_, Message> {
        let (explanation, button) = if cfg!(windows) {
            (
                apochromatic::fl!("settings-default-app-note-windows"),
                apochromatic::fl!("settings-default-app-button-windows"),
            )
        } else if cfg!(target_os = "macos") {
            (
                apochromatic::fl!("settings-default-app-note-macos"),
                apochromatic::fl!("settings-default-app-button"),
            )
        } else {
            (
                apochromatic::fl!("settings-default-app-note"),
                apochromatic::fl!("settings-default-app-button"),
            )
        };
        let summary = self.default_app_status.map(|status| {
            apochromatic::fl!(
                "settings-default-app-status",
                set = status.set,
                total = status.total
            )
        });
        let label = apochromatic::fl!("settings-default-app");
        let stacked = width
            < ui::font::measure(&button, Type::LabelLarge)
                + ui::font::measure(&label, Type::TitleMedium)
                + 96.;
        let action = component::tip(
            button::custom(
                Kind::Outlined,
                row![
                    ui::styled(button, Type::LabelLarge),
                    ui::icon::symbol(Icon::OpenInNew, 16.)
                ]
                .spacing(7)
                .align_y(Center),
            )
            .on_press(Message::MakeDefaultApp),
            explanation,
        );
        let mut rows = column![].spacing(5);
        if stacked {
            rows = rows.push(title(label)).push(action);
        } else {
            rows = rows.push(row![title(label), action].spacing(12).align_y(Center));
        }
        let problem = match &self.default_app {
            Some(Err(default_app::Failure::NoDesktopEntry)) => {
                Some(apochromatic::fl!("settings-default-app-no-entry"))
            }
            Some(Err(default_app::Failure::NoBundle)) => {
                Some(apochromatic::fl!("settings-default-app-no-bundle"))
            }
            Some(Err(default_app::Failure::Other(error))) => Some(apochromatic::fl!(
                "settings-default-app-failed",
                error = error.as_str()
            )),
            _ => None,
        };
        if let Some(problem) = problem {
            rows = rows.push(ui::aligned(
                ui::styled(problem, Type::BodyMedium).style(style::error_text),
            ));
        } else if let Some(summary) = summary {
            rows = rows.push(note(summary));
        }
        rows.into()
    }

    fn editor_settings(&self) -> Column<'_, Message> {
        let fonts = self.editing();
        column![
            font_row(
                apochromatic::fl!("settings-document-font"),
                apochromatic::fl!("settings-document-font-note"),
                self.document_font_field(),
                fonts.document
            ),
            font_row(
                apochromatic::fl!("settings-raw-font"),
                apochromatic::fl!("settings-raw-font-note"),
                self.editor_font_field(),
                fonts.font
            ),
            separator(),
            switch_row(
                apochromatic::fl!("settings-vim"),
                apochromatic::fl!("settings-vim-note"),
                self.settings.vim_mode,
                Message::VimModeToggled
            ),
        ]
        .spacing(20)
    }

    fn appearance_settings(&self, width: f32) -> Column<'_, Message> {
        let modes = appearance_modes(self.settings.appearance, width);
        let accent_note = match (
            self.settings.system_accent,
            &self.omarchy,
            self.system_accent,
        ) {
            (false, _, _) => apochromatic::fl!("settings-accent-chosen-note"),
            (true, Some(palette), _) => {
                apochromatic::fl!("settings-omarchy-note", theme = palette.name.as_str())
            }
            (true, None, Some(_)) => apochromatic::fl!("settings-system-accent-note"),
            (true, None, None) => apochromatic::fl!("settings-system-accent-none"),
        };
        let follows_system =
            self.settings.system_accent && (self.omarchy.is_some() || self.system_accent.is_some());
        let switch = |on: bool, callback: fn(bool) -> Message| {
            toggler(on)
                .on_toggle(callback)
                .size(21)
                .style(style::switch)
        };
        let mut rows = column![
            modes,
            preference(
                apochromatic::fl!("settings-system-accent"),
                accent_note,
                switch(self.settings.system_accent, Message::SystemAccentToggled),
                false,
            ),
        ]
        .spacing(14);
        if !follows_system {
            let chosen = color_to_hex(chosen_accent(&self.settings));
            let swatches = row(ACCENT_SWATCHES.iter().map(|&color| {
                let hex = color_to_hex(color);
                component::tip(
                    component::swatch(
                        Some(color),
                        hex == chosen,
                        Message::AccentPicked(hex.clone()),
                    ),
                    hex,
                )
            }))
            .spacing(5)
            .wrap();
            rows = rows.push(swatches);
        }

        let animations_note = if self.system_animations {
            apochromatic::fl!("settings-animations-note")
        } else {
            apochromatic::fl!("settings-animations-reduced")
        };
        let stacked = width < 435.;
        let windows = column![
            ui::styled(apochromatic::fl!("settings-windows"), Type::TitleSmall)
                .style(style::on_surface_variant),
            preference(
                apochromatic::fl!("settings-auto-hide"),
                apochromatic::fl!("settings-auto-hide-note"),
                switch(
                    self.settings.auto_hide_toolbar,
                    Message::AutoHideToolbarToggled
                ),
                false,
            ),
            preference(
                apochromatic::fl!("settings-animations"),
                animations_note,
                switch(self.settings.animations, Message::AnimationsToggled),
                false,
            ),
            preference(
                apochromatic::fl!("settings-corner-radius"),
                apochromatic::fl!("settings-corner-radius-note"),
                slider(
                    apochromatic::fl!(
                        "settings-corner-radius-value",
                        radius = format!("{:.0}", self.settings.corner_radius)
                    ),
                    0.0..=32.,
                    self.settings.corner_radius,
                    1.,
                    Message::CornerRadius,
                    stacked,
                ),
                stacked,
            ),
        ]
        .spacing(12)
        .width(Fill);
        rows.push(separator()).push(windows)
    }

    fn storage_settings(&self) -> Column<'_, Message> {
        let mut rows = column![].spacing(12);
        for storage in Storage::ALL {
            let draft = &self.storage_drafts[storage.index()];
            let changed = *draft != shown_path(storage.path(&self.settings));
            let input = text_input("", draft)
                .align_x(ui::dir::input_align(draft))
                .on_input(move |text| Message::StorageDraft(storage, text))
                .on_submit(Message::StorageApply(storage))
                .width(Fill)
                .font(Type::BodyMedium.font(false))
                .size(Type::BodyMedium.size())
                .line_height(iced::widget::text::LineHeight::Absolute(20.0.into()))
                .padding(component::FIELD_PADDING)
                .style(style::field);
            let picker = component::tip(
                ui::icon_button(Icon::FolderOpen).on_press(Message::StorageChoose(storage)),
                apochromatic::fl!("settings-storage-choose"),
            );
            let mut entry = apochromatic::line![container(input).width(Fill)]
                .spacing(6)
                .align_y(Center);
            if changed {
                entry = entry.push(component::tip(
                    ui::icon_button(Icon::Check).on_press(Message::StorageApply(storage)),
                    apochromatic::fl!("settings-storage-apply"),
                ));
            }
            let mut section = column![title(storage.label()), entry.push(picker)].spacing(6);
            if let Some(problem) = &self.storage_errors[storage.index()] {
                section = section.push(ui::aligned(
                    ui::styled(problem.as_str(), Type::BodyMedium).style(style::error_text),
                ));
            }
            rows = rows.push(section);
        }
        let file = self
            .settings_path
            .as_deref()
            .map(shown_path)
            .unwrap_or_default();
        rows.push(separator()).push(note(apochromatic::fl!(
            "settings-storage-note",
            file = file
        )))
    }
}

const ACCENT_SWATCHES: [Color; 11] = [
    ui::scheme::DEFAULT_SEED,
    Color::from_rgb8(0x75, 0x55, 0xd9),
    Color::from_rgb8(0xa4, 0x57, 0xcc),
    Color::from_rgb8(0xc9, 0x52, 0x94),
    Color::from_rgb8(0xd8, 0x6d, 0x70),
    Color::from_rgb8(0xe4, 0x8b, 0x53),
    Color::from_rgb8(0xc2, 0x94, 0x30),
    Color::from_rgb8(0x48, 0x98, 0x68),
    Color::from_rgb8(0x1a, 0x97, 0x99),
    Color::from_rgb8(0x3b, 0x84, 0xcd),
    Color::from_rgb8(0x72, 0x7a, 0x97),
];
