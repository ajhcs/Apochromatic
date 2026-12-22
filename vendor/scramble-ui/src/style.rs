//! Flat styles for iced's built-in widgets.

use iced::overlay::menu;
use iced::widget::{
    checkbox as checkbox_widget, container, pick_list, rule, scrollable, slider as slider_widget,
    text_input, toggler,
};
use iced::{Background, Border, Color, Theme, border};

use super::{Scheme, elevation, faded, shape};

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

/// The page of a document that is laid out to the window's width.
pub fn page(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    filled(scheme.surface, scheme.page.ink)
}

/// A side panel, or the strip that carries the window's title.
pub fn side(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    filled(scheme.side, scheme.on_surface)
}

/// Behind a document's pages.
pub fn ground(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    filled(scheme.ground, scheme.on_surface)
}

/// A surface that lies over others: solid, with a hairline and one soft
/// shadow.
fn raised(scheme: &Scheme, color: Color, radius: f32) -> container::Style {
    container::Style {
        border: Border {
            color: scheme.outline_variant,
            width: 1.0,
            radius: radius.into(),
        },
        shadow: elevation::floating(scheme),
        ..filled(color, scheme.on_surface)
    }
}

/// A bar that floats over the document.
pub fn floating_bar(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    raised(&scheme, scheme.surface, shape::MEDIUM)
}

/// A menu or a popover.
pub fn menu(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    raised(&scheme, scheme.menu, shape::MEDIUM)
}

/// What a button, tab or row lies on, by its state.
pub fn state_fill(scheme: &Scheme, selected: bool, hovered: bool, pressed: bool) -> Color {
    if pressed {
        scheme.pressed
    } else if selected {
        scheme.selected
    } else if hovered {
        scheme.hover
    } else {
        Color::TRANSPARENT
    }
}

/// A Markdown code block: a rounded panel a step above the page.
pub fn code_block(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    container::Style {
        border: iced::border::rounded(super::shape::SMALL),
        ..filled(scheme.page.fill, scheme.page.ink)
    }
}

/// A modal dialog.
pub fn dialog(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    raised(&scheme, scheme.menu, shape::surface())
}

/// Dims the window behind a dialog.
pub fn scrim(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(faded(Color::BLACK, 0.32))),
        ..container::Style::default()
    }
}

pub fn tooltip(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    container::Style {
        border: border::rounded(shape::SMALL),
        ..filled(scheme.on_surface, scheme.inverse_on_surface)
    }
}

/// A notice along the bottom of a window, in the theme's own colors, as
/// dialogs are, rather than inverted.
pub fn snackbar(theme: &Theme) -> container::Style {
    menu(theme)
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
        background: Some(Background::Color(faded(scheme.primary, 0.08))),
        ..container::Style::default()
    }
}

// Text.

pub fn on_surface_variant(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(Scheme::of(theme).on_surface_variant),
    }
}

pub fn error_text(theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style {
        color: Some(Scheme::of(theme).error),
    }
}

// Inputs.

/// A text field on its own ground, with an accent edge while it is typed in.
pub fn field(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let scheme = Scheme::of(theme);
    let focused = matches!(status, text_input::Status::Focused { .. });
    let disabled = matches!(status, text_input::Status::Disabled);
    text_input::Style {
        background: Background::Color(scheme.hover),
        border: field_border(&scheme, focused),
        icon: scheme.on_surface_variant,
        placeholder: scheme.on_surface_variant,
        value: if disabled {
            faded(scheme.on_surface, DISABLED)
        } else {
            scheme.on_surface
        },
        selection: faded(scheme.primary, 0.4),
    }
}

/// The edge of a text field, or of a box around one.
pub fn field_border(scheme: &Scheme, focused: bool) -> Border {
    Border {
        color: if focused {
            scheme.primary
        } else {
            Color::TRANSPARENT
        },
        width: 1.0,
        radius: shape::SMALL.into(),
    }
}

/// A drop-down field, like the text field.
pub fn select(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let scheme = Scheme::of(theme);
    let (fill, open) = match status {
        pick_list::Status::Active => (scheme.hover, false),
        pick_list::Status::Hovered => (scheme.selected, false),
        pick_list::Status::Opened { .. } => (scheme.selected, true),
    };
    pick_list::Style {
        text_color: scheme.on_surface,
        placeholder_color: scheme.on_surface_variant,
        handle_color: scheme.on_surface,
        background: Background::Color(fill),
        border: field_border(&scheme, open),
    }
}

/// The list a drop-down field opens.
pub fn select_menu(theme: &Theme) -> menu::Style {
    let scheme = Scheme::of(theme);
    let look = menu(theme);
    menu::Style {
        background: Background::Color(scheme.menu),
        border: look.border,
        text_color: scheme.on_surface,
        selected_text_color: scheme.on_surface,
        selected_background: Background::Color(scheme.hover),
        shadow: look.shadow,
    }
}

/// The text field inside a search bar, which draws its own container.
pub fn bare_field(theme: &Theme, _status: text_input::Status) -> text_input::Style {
    let scheme = Scheme::of(theme);
    text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border::default(),
        icon: scheme.on_surface_variant,
        placeholder: scheme.on_surface_variant,
        value: scheme.on_surface,
        selection: faded(scheme.primary, 0.4),
    }
}

/// How strongly a control that cannot be used is drawn.
pub const DISABLED: f32 = 0.32;

/// A round handle on a narrow rail.
pub fn slider(theme: &Theme, _status: slider_widget::Status) -> slider_widget::Style {
    let scheme = Scheme::of(theme);
    slider_widget::Style {
        rail: slider_widget::Rail {
            backgrounds: (scheme.primary.into(), scheme.pressed.into()),
            width: SLIDER_TRACK,
            border: border::rounded(shape::FULL),
        },
        handle: slider_widget::Handle {
            shape: slider_widget::HandleShape::Circle { radius: 8.0 },
            background: scheme.primary.into(),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

pub const SLIDER_TRACK: f32 = 4.0;
pub const SLIDER_HEIGHT: f32 = 44.0;

/// A bright thumb on a rail that takes the accent when it is on.
pub fn switch(theme: &Theme, status: toggler::Status) -> toggler::Style {
    let scheme = Scheme::of(theme);
    let (toggled, disabled) = match status {
        toggler::Status::Active { is_toggled } | toggler::Status::Hovered { is_toggled } => {
            (is_toggled, false)
        }
        toggler::Status::Disabled { is_toggled } => (is_toggled, true),
    };
    let strength = if disabled { DISABLED } else { 1.0 };
    // The thumb takes the color that reads on the accent, which is dark on
    // the light accents of a dark theme.
    let (track, thumb) = if toggled {
        (scheme.primary, scheme.on_primary)
    } else {
        (scheme.outline, Color::WHITE)
    };
    toggler::Style {
        background: faded(track, strength).into(),
        background_border_width: 0.0,
        background_border_color: Color::TRANSPARENT,
        foreground: faded(thumb, strength).into(),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(scheme.on_surface),
        border_radius: None,
        padding_ratio: 0.105,
    }
}

/// An outlined box that fills with the accent.
pub fn checkbox(theme: &Theme, status: checkbox_widget::Status) -> checkbox_widget::Style {
    let scheme = Scheme::of(theme);
    let (checked, hovered, disabled) = match status {
        checkbox_widget::Status::Active { is_checked } => (is_checked, false, false),
        checkbox_widget::Status::Hovered { is_checked } => (is_checked, true, false),
        checkbox_widget::Status::Disabled { is_checked } => (is_checked, false, true),
    };
    let fade = |color: Color| {
        if disabled {
            faded(color, DISABLED)
        } else {
            color
        }
    };
    let fill = if checked {
        scheme.primary
    } else if hovered {
        scheme.hover
    } else {
        Color::TRANSPARENT
    };
    checkbox_widget::Style {
        background: Background::Color(if checked { fade(fill) } else { fill }),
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
