//! Apochromatic's interface: scramble-ui, the controls and desktop integration, and
//! Apochromatic's own toolbar and export dialog.

pub use scramble_ui::*;

pub mod export;
pub mod file_icons;
pub mod pane;
pub mod toolbar;

use iced::Element;

/// The close button for a window without a toolbar, where the window
/// manager draws no title bar to close it from, such as on Hyprland or
/// niri.
pub fn close_window<'a, Message: Clone + 'a>(message: Message) -> Option<Element<'a, Message>> {
    (!desktop::draws_title_bars())
        .then(|| component::tool(Icon::Close, crate::fl!("menu-close"), Some(message)))
}

/// The full screen and close buttons a window's toolbar ends with where
/// the window manager draws no title bar to have them in.
pub fn window_buttons<'a, Message: Clone + 'a>(
    fullscreen: bool,
    toggle_fullscreen: Message,
    close: Message,
) -> Option<Element<'a, Message>> {
    let (glyph, label) = if fullscreen {
        (Icon::FullscreenExit, crate::fl!("menu-exit-full-screen"))
    } else {
        (Icon::Fullscreen, crate::fl!("menu-full-screen"))
    };
    Some(component::group([
        component::tool(glyph, label, Some(toggle_fullscreen)),
        close_window(close)?,
    ]))
}
