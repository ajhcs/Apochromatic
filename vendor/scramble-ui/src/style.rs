//! M3 styles for iced's built-in widgets.

use iced::overlay::menu;
use iced::widget::{
    checkbox as checkbox_widget, container, pick_list, rule, scrollable, slider as slider_widget,
    text_input, toggler,
};
use iced::{Background, Border, Color, Theme, border};

use super::{Scheme, blend, faded, glass, shape, state_layer};

// Containers.

fn filled(color: Color, content: Color) -> container::Style {
    container::Style {
        text_color: Some(content),
        background: Some(Background::Color(color)),
        ..container::Style::default()
    }
}

pub fn surface(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    filled(scheme.surface, scheme.on_surface)
}

pub fn surface_container_low(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    filled(scheme.surface_container_low, scheme.on_surface)
}

pub fn surface_container(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    filled(scheme.surface_container, scheme.on_surface)
}

/// The window's chrome: toolbars, side panels and the like.
pub fn chrome(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    container::Style {
        background: Some(glass::chrome(&scheme, 1.0)),
        text_color: Some(scheme.on_surface),
        ..Default::default()
    }
}

/// A Markdown code block: a rounded panel a step above the page.
pub fn code_block(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    container::Style {
        border: iced::border::rounded(super::shape::SMALL),
        ..filled(scheme.surface_container_high, scheme.on_surface)
    }
}

/// A modal dialog.
pub fn dialog(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    glass::surface(&scheme, shape::surface(), 0.97)
}

/// Dims the window behind a dialog.
pub fn scrim(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    container::Style {
        background: Some(Background::Color(faded(scheme.scrim, 0.32))),
        ..container::Style::default()
    }
}

pub fn tooltip(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    container::Style {
        border: border::rounded(shape::SMALL),
        shadow: glass::depth(&scheme, 2.0),
        ..filled(
            faded(scheme.inverse_surface, 0.97),
            scheme.inverse_on_surface,
        )
    }
}

/// A notice along the bottom of a window, in the theme's own colors, as
/// dialogs are, rather than inverted.
pub fn snackbar(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    glass::surface(&scheme, shape::LARGE, 0.97)
}

/// Corner radius of sidebar thumbnails, which are clipped to it.
pub const THUMBNAIL_RADIUS: f32 = shape::SMALL;
/// Space between a thumbnail and the outer edge of its selection ring.
pub const THUMBNAIL_RING: f32 = 5.0;

/// The frame around a thumbnail; `selected` gets a primary ring that
/// follows the thumbnail's rounded corners, with a gap inside it.
pub fn thumbnail(theme: &Theme, selected: bool) -> container::Style {
    let scheme = Scheme::of(theme);
    container::Style {
        border: Border {
            color: if selected {
                scheme.primary
            } else {
                Color::TRANSPARENT
            },
            width: 3.0,
            radius: (THUMBNAIL_RADIUS + THUMBNAIL_RING).into(),
        },
        ..container::Style::default()
    }
}

/// The drop target outline while files are dragged over a window.
pub fn drop_target(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    container::Style {
        border: Border {
            color: scheme.primary,
            width: 3.0,
            radius: shape::MEDIUM.into(),
        },
        background: Some(Background::Color(faded(
            scheme.primary,
            state_layer::DRAGGED / 2.0,
        ))),
        ..container::Style::default()
    }
}

// Text.

pub fn on_surface_variant(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(Scheme::of(theme).on_surface_variant),
    }
}

pub fn primary_text(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(Scheme::of(theme).primary),
    }
}

pub fn error_text(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(Scheme::of(theme).error),
    }
}

// Inputs.

/// An outlined text field.
pub fn outlined_field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let scheme = Scheme::of(theme);
    let (color, width) = match status {
        text_input::Status::Active => (faded(scheme.outline, 0.66), 1.0),
        text_input::Status::Hovered => (scheme.primary, 1.0),
        text_input::Status::Focused { .. } => (scheme.primary, 2.0),
        text_input::Status::Disabled => (faded(scheme.on_surface, 0.12), 1.0),
    };
    let disabled = matches!(status, text_input::Status::Disabled);
    text_input::Style {
        background: glass::well(&scheme),
        border: Border {
            color,
            width,
            radius: shape::MEDIUM.into(),
        },
        icon: scheme.on_surface_variant,
        placeholder: scheme.on_surface_variant,
        value: if disabled {
            faded(scheme.on_surface, 0.38)
        } else {
            scheme.on_surface
        },
        selection: faded(scheme.primary, 0.4),
    }
}

/// An outlined drop-down field, like the outlined text field.
pub fn outlined_select(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let scheme = Scheme::of(theme);
    let (color, width) = match status {
        pick_list::Status::Active => (faded(scheme.outline, 0.66), 1.0),
        pick_list::Status::Hovered => (scheme.primary, 1.0),
        pick_list::Status::Opened { .. } => (scheme.primary, 2.0),
    };
    pick_list::Style {
        text_color: scheme.on_surface,
        placeholder_color: scheme.on_surface_variant,
        handle_color: scheme.on_surface_variant,
        background: glass::well(&scheme),
        border: Border {
            color,
            width,
            radius: shape::MEDIUM.into(),
        },
    }
}

/// The list a drop-down field opens, as an M3 menu.
pub fn select_menu(theme: &Theme) -> menu::Style {
    let scheme = Scheme::of(theme);
    menu::Style {
        background: glass::chrome(&scheme, 0.98),
        border: glass::rim(&scheme, shape::MEDIUM),
        text_color: scheme.on_surface,
        selected_text_color: scheme.on_surface,
        selected_background: Background::Color(faded(scheme.on_surface, 0.08)),
        shadow: glass::depth(&scheme, 3.0),
    }
}

/// The text field inside a search bar, which draws its own container.
pub fn bare_field(theme: &Theme, _status: text_input::Status) -> text_input::Style {
    let scheme = Scheme::of(theme);
    text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: scheme.on_surface_variant,
        // Muted further than the icon, so a hint never reads as typed text.
        placeholder: scheme.outline,
        value: scheme.on_surface,
        selection: faded(scheme.primary, 0.4),
    }
}

/// A rounded thumb on a narrow rail. Keep the original 44-point hit target.
pub fn slider(backdrop: Color) -> impl Fn(&Theme, slider_widget::Status) -> slider_widget::Style {
    move |theme, status| {
        let scheme = Scheme::of(theme);
        let radius = match status {
            slider_widget::Status::Hovered => 10.0,
            slider_widget::Status::Dragged => 8.0,
            _ => 9.0,
        };
        slider_widget::Style {
            rail: slider_widget::Rail {
                backgrounds: (
                    glass::face(scheme.primary, false),
                    Background::Color(faded(scheme.on_surface_variant, 0.18)),
                ),
                width: SLIDER_TRACK,
                border: border::rounded(shape::FULL),
            },
            handle: slider_widget::Handle {
                shape: slider_widget::HandleShape::Circle { radius },
                background: glass::face(
                    scheme.primary,
                    matches!(status, slider_widget::Status::Dragged),
                ),
                border_width: SLIDER_GAP,
                border_color: backdrop,
            },
        }
    }
}

pub const SLIDER_TRACK: f32 = 6.0;
pub const SLIDER_GAP: f32 = 1.5;
pub const SLIDER_HEIGHT: f32 = 44.0;

/// A compact bright thumb on a quiet translucent rail.
pub fn switch(theme: &Theme, status: toggler::Status) -> toggler::Style {
    let scheme = Scheme::of(theme);
    let (toggled, hovered, disabled) = match status {
        toggler::Status::Active { is_toggled } => (is_toggled, false, false),
        toggler::Status::Hovered { is_toggled } => (is_toggled, true, false),
        toggler::Status::Disabled { is_toggled } => (is_toggled, false, true),
    };
    let (track, handle, outline) = if toggled {
        (
            if scheme.dark {
                scheme.primary_container
            } else {
                scheme.primary
            },
            Color::WHITE,
            scheme.primary,
        )
    } else {
        (
            blend(scheme.surface, scheme.on_surface, 0.23),
            Color::WHITE,
            scheme.outline,
        )
    };
    let track = if hovered {
        blend(track, handle, state_layer::HOVERED)
    } else {
        track
    };
    toggler::Style {
        background: glass::face(track, !toggled).scale_alpha(if disabled { 0.38 } else { 1.0 }),
        background_border_width: 0.7,
        background_border_color: faded(outline, if disabled { 0.08 } else { 0.25 }),
        foreground: faded(handle, if disabled { 0.45 } else { 1.0 }).into(),
        foreground_border_width: 0.65,
        foreground_border_color: faded(Color::BLACK, 0.09),
        text_color: Some(scheme.on_surface),
        border_radius: None,
        padding_ratio: 0.105,
    }
}

/// The M3 checkbox: an outlined box that fills with the primary color.
pub fn checkbox(theme: &Theme, status: checkbox_widget::Status) -> checkbox_widget::Style {
    let scheme = Scheme::of(theme);
    let (checked, hovered, disabled) = match status {
        checkbox_widget::Status::Active { is_checked } => (is_checked, false, false),
        checkbox_widget::Status::Hovered { is_checked } => (is_checked, true, false),
        checkbox_widget::Status::Disabled { is_checked } => (is_checked, false, true),
    };
    let fade = |color: Color| if disabled { faded(color, 0.38) } else { color };
    let fill = if checked {
        scheme.primary
    } else if hovered {
        faded(scheme.on_surface, state_layer::HOVERED)
    } else {
        Color::TRANSPARENT
    };
    checkbox_widget::Style {
        background: if checked {
            glass::face(fill, false).scale_alpha(if disabled { 0.38 } else { 1.0 })
        } else {
            Background::Color(fade(fill))
        },
        icon_color: fade(scheme.on_primary),
        border: Border {
            color: fade(if checked {
                scheme.primary
            } else {
                scheme.on_surface_variant
            }),
            width: 1.5,
            radius: 5.0.into(),
        },
        text_color: Some(fade(scheme.on_surface)),
    }
}

pub fn scrollbar(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let scheme = Scheme::of(theme);
    let rail = |hovered: bool, dragged: bool| scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(faded(
                scheme.on_surface_variant,
                if dragged {
                    0.7
                } else if hovered {
                    0.55
                } else {
                    0.35
                },
            )),
            border: border::rounded(shape::FULL),
        },
    };
    let (vertical, horizontal) = match status {
        scrollable::Status::Active { .. } => (rail(false, false), rail(false, false)),
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered,
            is_horizontal_scrollbar_hovered,
            ..
        } => (
            rail(is_vertical_scrollbar_hovered, false),
            rail(is_horizontal_scrollbar_hovered, false),
        ),
        scrollable::Status::Dragged {
            is_vertical_scrollbar_dragged,
            is_horizontal_scrollbar_dragged,
            ..
        } => (
            rail(false, is_vertical_scrollbar_dragged),
            rail(false, is_horizontal_scrollbar_dragged),
        ),
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: vertical,
        horizontal_rail: horizontal,
        gap: None,
        auto_scroll: scrollable::default(theme, status).auto_scroll,
    }
}

pub fn divider(theme: &Theme) -> rule::Style {
    rule::Style {
        color: Scheme::of(theme).outline_variant,
        ..rule::default(theme)
    }
}
