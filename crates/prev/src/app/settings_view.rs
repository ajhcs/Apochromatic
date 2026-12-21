//! Settings stay over the current document. At desktop sizes the navigation
//! rail sits on the refracting sheet. Small windows keep the same destinations
//! in an icon strip and let the preference rows use the entire width.

use iced::widget::{
    Column, container, image, keyed_column, mouse_area, opaque, rule, space, text_input, toggler,
};
use iced::{Border, Center, Color, Element, Fill, Font, Length, Size, Theme, border, window};
use prev::default_app;
use prev::ui::button::{self, Kind};
use prev::ui::dir::row;
use prev::ui::glass::controls;
use prev::ui::{self, Icon, Scheme, Type, component, style};
use prev::{column, row};
use prev_store::settings::Appearance;

use super::{Message, Prev, Storage, chosen_accent, color_to_hex, shown_path, welcome};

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
            Self::General => prev::fl!("settings-tab-general"),
            Self::Appearance => prev::fl!("settings-appearance"),
            Self::Editor => prev::fl!("settings-text-editor"),
            Self::Storage => prev::fl!("settings-storage"),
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

/// The rail is the glass surface. The reading pane meets it flush, and
/// remains legible even when a photograph or dense text sits behind it.
fn sheet(theme: &Theme) -> container::Style {
    let s = Scheme::of(theme);
    let tint = if s.dark {
        Color::from_rgba8(28, 29, 32, 0.80)
    } else {
        Color::from_rgba8(241, 242, 244, 0.76)
    };
    container::Style {
        background: Some(tint.into()),
        border: Border {
            color: ui::faded(Color::WHITE, if s.dark { 0.14 } else { 0.60 }),
            width: 1.,
            radius: ui::shape::surface().into(),
        },
        text_color: Some(s.on_surface),
        ..Default::default()
    }
}

fn pane(theme: &Theme, compact: bool) -> container::Style {
    let s = Scheme::of(theme);
    let radius = (ui::shape::surface() - 1.).max(0.);
    let corners = if compact {
        border::bottom(radius)
    } else if ui::dir::mirrored() {
        border::left(radius)
    } else {
        border::right(radius)
    };
    let color = if s.dark {
        Color::from_rgb8(35, 35, 37)
    } else {
        Color::WHITE
    };
    container::Style {
        background: Some(ui::faded(color, 0.975).into()),
        border: Border {
            radius: corners,
            ..Default::default()
        },
        text_color: Some(s.on_surface),
        ..Default::default()
    }
}

fn well(theme: &Theme) -> container::Style {
    let s = Scheme::of(theme);
    container::Style {
        background: Some(ui::faded(s.on_surface, if s.dark { 0.045 } else { 0.012 }).into()),
        border: Border {
            color: ui::faded(s.on_surface, 0.13),
            width: 1.,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

/// The shared row button keeps tab focus, Enter, Space and touch handling.
/// Pass the selected state to the lens without adding another painted layer.
fn choice<'a>(
    content: impl Into<Element<'a, Message>>,
    selected: bool,
    message: Message,
    width: Length,
    segment: bool,
) -> Element<'a, Message> {
    button::custom(Kind::Row, content)
        .unpadded()
        .shape(button::Shape::Square)
        .size(button::Size::ExtraSmall)
        .width(width)
        .height(if segment { 32. } else { 36. })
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

fn separator<'a>() -> Element<'a, Message> {
    rule::horizontal(1)
        .style(|theme: &Theme| {
            let mut divider = style::divider(theme);
            divider.color = ui::faded(divider.color, 0.46);
            divider
        })
        .into()
}

fn switch_row<'a>(
    label: String,
    detail: String,
    on: bool,
    toggled: fn(bool) -> Message,
) -> Element<'a, Message> {
    row![
        column![title(label), note(detail)].spacing(3).width(Fill),
        ui::glass::thumb(
            toggler(on).on_toggle(toggled).size(21).style(style::switch),
            f32::from(on)
        ),
    ]
    .spacing(18)
    .align_y(Center)
    .into()
}

/// Repeated explanatory text is available on hover. Controls retain their
/// native focus and drag feedback outside the glass button groups.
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
    let fraction = (value - *range.start()) / (*range.end() - *range.start()).max(f32::EPSILON);
    let track = iced::widget::slider(range, value, changed)
        .step(step)
        .on_release(Message::SliderReleased)
        .width(if stacked { Fill } else { Length::Fixed(150.) })
        .height(28)
        .style(|theme: &Theme, status| style::slider(Scheme::of(theme).surface)(theme, status));
    row![
        ui::glass::thumb(track, fraction),
        container(ui::styled(value_label, Type::LabelLarge).style(style::on_surface_variant))
            .width(54)
    ]
    .spacing(10)
    .align_y(Center)
    .into()
}

fn field<'a>(label: String, input: Element<'a, Message>, stacked: bool) -> Element<'a, Message> {
    let value = container(input).style(well);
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
    column![
        caption,
        container(input).width(Fill).style(well),
        note(detail),
    ]
    .spacing(5)
    .width(Fill)
    .into()
}

fn build_info<'a>() -> Element<'a, Message> {
    let version = env!("CARGO_PKG_VERSION");
    let build = if prev_store::paths::PRODUCTION {
        prev::fl!(
            "settings-version",
            version = version,
            build = env!("PREV_COMMIT")
        )
    } else {
        let build = concat!(env!("PREV_COMMIT"), ", ", env!("PREV_BUILT"), " UTC");
        prev::fl!(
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
        controls(
            button::custom(Kind::Row, link)
                .size(button::Size::ExtraSmall)
                .shape(button::Shape::Square)
                .on_press(Message::OpenReleases),
        ),
        build,
    )
}

/// Equal hit areas prevent the selected segment from moving its neighbours.
/// Narrow displays keep all three options, showing their labels on hover.
fn appearance_modes<'a>(active: Appearance, width: f32) -> Element<'a, Message> {
    let modes = [
        (
            Appearance::System,
            Icon::DesktopWindows,
            prev::fl!("settings-appearance-system"),
        ),
        (
            Appearance::Light,
            Icon::LightMode,
            prev::fl!("settings-appearance-light"),
        ),
        (
            Appearance::Dark,
            Icon::DarkMode,
            prev::fl!("settings-appearance-dark"),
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
            true,
        );
        if compact {
            component::tip(segment, label)
        } else {
            segment
        }
    });
    container(controls(row(items).spacing(4).width(Fill)))
        .padding(3)
        .width(span)
        .style(|theme: &Theme| container::Style {
            background: Some(ui::faded(Scheme::of(theme).on_surface, 0.048).into()),
            border: Border::default().rounded(14),
            ..Default::default()
        })
        .into()
}

impl Prev {
    fn navigation<'a>(&self, tab: SettingsTab, compact: bool) -> Element<'a, Message> {
        let selected = self.settings_tab == tab;
        let msg = Message::SettingsTab(tab);
        let icon = ui::icon::symbol(tab.icon(), 20.);
        if compact {
            let control = choice(
                container(icon).center(36),
                selected,
                msg,
                Length::Fixed(36.),
                false,
            );
            return component::tip(control, tab.label());
        }
        let label = ui::styled(
            tab.label(),
            if selected {
                Type::LabelLarge
            } else {
                Type::BodyMedium
            },
        );
        let contents = row![icon, ui::aligned(label)].spacing(10).align_y(Center);
        choice(
            container(contents).padding([0, 14]).width(Fill),
            selected,
            msg,
            Fill,
            false,
        )
    }

    fn navigation_rail<'a>(&self, width: f32) -> Element<'a, Message> {
        let title = ui::styled(prev::fl!("settings-title"), Type::TitleSmall)
            .style(style::on_surface_variant);
        let links = controls(
            ui::dir::column(SettingsTab::ALL.map(|tab| self.navigation(tab, false))).spacing(5),
        );
        container(
            column![
                container(ui::aligned(title)).padding([0, 14]),
                links,
                space().height(Fill),
                build_info(),
            ]
            .spacing(13)
            .height(Fill),
        )
        .padding(iced::Padding {
            top: 24.,
            right: 10.,
            bottom: 12.,
            left: 10.,
        })
        .width(width)
        .height(Fill)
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
        let close = component::tip(
            controls(
                ui::icon_button(Icon::Close)
                    .size(button::Size::ExtraSmall)
                    .on_press(Message::CloseSettings(id)),
            ),
            prev::fl!("common-close"),
        );
        let heading = row![
            ui::aligned(
                ui::styled(self.settings_tab.label(), Type::TitleMedium)
                    .size(18)
                    .font(Type::TitleMedium.font(true))
            ),
            close,
        ]
        .align_y(Center)
        .spacing(10);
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
        .width(Fill)
        .style(move |theme| pane(theme, compact));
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
            column![container(controls(links)).padding(4).center_x(Fill), page]
                .spacing(6)
                .into()
        } else {
            row![self.navigation_rail(rail), page].into()
        };
        let card = container(inner)
            .padding(1)
            .width(width)
            .height(height)
            .style(sheet);
        let glass = ui::glass::sheet(card, ui::shape::surface());
        mouse_area(container(opaque(glass)).center(Fill).style(style::scrim))
            .on_press(Message::CloseSettings(id))
            .into()
    }

    fn general_settings(&self, width: f32) -> Column<'_, Message> {
        column![
            field(
                prev::fl!("settings-language"),
                self.language_field(),
                width < 445.
            ),
            column![
                field(
                    prev::fl!("settings-input-language"),
                    self.input_language_field(),
                    width < 445.
                ),
                note(prev::fl!("settings-input-language-note")),
            ]
            .spacing(9)
            .width(Fill),
            separator(),
            self.default_app_view(width),
        ]
        .spacing(15)
    }

    fn default_app_view(&self, width: f32) -> Element<'_, Message> {
        let (explanation, button) = if cfg!(windows) {
            (
                prev::fl!("settings-default-app-note-windows"),
                prev::fl!("settings-default-app-button-windows"),
            )
        } else if cfg!(target_os = "macos") {
            (
                prev::fl!("settings-default-app-note-macos"),
                prev::fl!("settings-default-app-button"),
            )
        } else {
            (
                prev::fl!("settings-default-app-note"),
                prev::fl!("settings-default-app-button"),
            )
        };
        let summary = self.default_app_status.map(|status| {
            prev::fl!(
                "settings-default-app-status",
                set = status.set,
                total = status.total
            )
        });
        let label = prev::fl!("settings-default-app");
        let stacked = width
            < ui::font::measure(&button, Type::LabelLarge)
                + ui::font::measure(&label, Type::TitleMedium)
                + 96.;
        let action = component::tip(
            container(controls(
                button::custom(
                    Kind::Row,
                    row![
                        ui::styled(button, Type::LabelLarge),
                        ui::icon::symbol(Icon::OpenInNew, 16.)
                    ]
                    .spacing(7)
                    .align_y(Center),
                )
                .shape(button::Shape::Square)
                .size(button::Size::ExtraSmall)
                .on_press(Message::MakeDefaultApp),
            ))
            .style(well),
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
                Some(prev::fl!("settings-default-app-no-entry"))
            }
            Some(Err(default_app::Failure::NoBundle)) => {
                Some(prev::fl!("settings-default-app-no-bundle"))
            }
            Some(Err(default_app::Failure::Other(error))) => Some(prev::fl!(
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
                prev::fl!("settings-document-font"),
                prev::fl!("settings-document-font-note"),
                self.document_font_field(),
                fonts.document
            ),
            font_row(
                prev::fl!("settings-raw-font"),
                prev::fl!("settings-raw-font-note"),
                self.editor_font_field(),
                fonts.font
            ),
            separator(),
            switch_row(
                prev::fl!("settings-vim"),
                prev::fl!("settings-vim-note"),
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
            (false, _, _) => prev::fl!("settings-accent-chosen-note"),
            (true, Some(palette), _) => {
                prev::fl!("settings-omarchy-note", theme = palette.name.as_str())
            }
            (true, None, Some(_)) => prev::fl!("settings-system-accent-note"),
            (true, None, None) => prev::fl!("settings-system-accent-none"),
        };
        let follows_system =
            self.settings.system_accent && (self.omarchy.is_some() || self.system_accent.is_some());
        let switch = |on: bool, callback: fn(bool) -> Message| {
            ui::glass::thumb(
                toggler(on)
                    .on_toggle(callback)
                    .size(21)
                    .style(style::switch),
                f32::from(on),
            )
        };
        let mut rows = column![
            modes,
            preference(
                prev::fl!("settings-system-accent"),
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
            prev::fl!("settings-animations-note")
        } else {
            prev::fl!("settings-animations-reduced")
        };
        let stacked = width < 435.;
        let windows = column![
            ui::styled(prev::fl!("settings-windows"), Type::TitleSmall)
                .style(style::on_surface_variant),
            preference(
                prev::fl!("settings-auto-hide"),
                prev::fl!("settings-auto-hide-note"),
                switch(
                    self.settings.auto_hide_toolbar,
                    Message::AutoHideToolbarToggled
                ),
                false,
            ),
            preference(
                prev::fl!("settings-animations"),
                animations_note,
                switch(self.settings.animations, Message::AnimationsToggled),
                false,
            ),
            preference(
                prev::fl!("settings-corner-radius"),
                prev::fl!("settings-corner-radius-note"),
                slider(
                    prev::fl!(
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
            preference(
                prev::fl!("settings-overlay"),
                prev::fl!("settings-overlay-note"),
                slider(
                    prev::fl!(
                        "settings-overlay-value",
                        percent = format!("{:.0}", self.settings.overlay_transparency)
                    ),
                    0.0..=90.,
                    self.settings.overlay_transparency,
                    5.,
                    Message::OverlayTransparency,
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
                .padding([8, 11])
                .style(|theme, status| {
                    let mut field = style::outlined_field(theme, status);
                    field.border.radius = 8.0.into();
                    field
                });
            let picker = component::tip(
                controls(
                    ui::icon_button(Icon::FolderOpen)
                        .size(button::Size::ExtraSmall)
                        .on_press(Message::StorageChoose(storage)),
                ),
                prev::fl!("settings-storage-choose"),
            );
            let mut entry = prev::line![container(input).width(Fill)]
                .spacing(6)
                .align_y(Center);
            if changed {
                entry = entry.push(component::tip(
                    controls(
                        ui::icon_button(Icon::Check)
                            .size(button::Size::ExtraSmall)
                            .on_press(Message::StorageApply(storage)),
                    ),
                    prev::fl!("settings-storage-apply"),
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
        rows.push(separator())
            .push(note(prev::fl!("settings-storage-note", file = file)))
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
