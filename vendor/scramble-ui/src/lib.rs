//! Flat controls for iced: color scheme, type, icons and components, with the desktop's accent and light or
//! dark preference. Shared by Scramble Tools apps.

pub mod appearance;
pub mod button;
pub mod component;
pub mod desktop;
pub mod dir;
pub mod dropdown;
pub mod font;
pub mod icon;
pub mod input;
pub mod labels;
pub mod motion;
pub mod omarchy;
pub mod popover;
pub mod probe;
pub mod resize;
pub mod scheme;
pub mod smooth;
pub mod source_editor;
pub mod style;
mod symbol;

pub use button::{button, icon_button, with_icon};
pub use font::{Type, aligned, aligned_to, styled};
pub use icon::{Icon, icon};
pub use scheme::Scheme;

/// The M3 corner radius scale.
pub mod shape {
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Corner radius of dialogs, from the settings;
    /// M3's extra large by default.
    static SURFACE: AtomicU32 = AtomicU32::new(EXTRA_LARGE.to_bits());

    pub fn set_surface(radius: f32) {
        SURFACE.store(radius.clamp(0.0, 32.0).to_bits(), Ordering::Relaxed);
    }

    pub fn surface() -> f32 {
        f32::from_bits(SURFACE.load(Ordering::Relaxed))
    }

    pub const EXTRA_SMALL: f32 = 4.0;
    /// Buttons, fields and rows.
    pub const SMALL: f32 = 8.0;
    /// Menus and floating bars.
    pub const MEDIUM: f32 = 12.0;
    pub const EXTRA_LARGE: f32 = 28.0;
    pub const FULL: f32 = 1000.0;
}

pub mod elevation {
    use iced::{Color, Shadow, Vector};

    use super::{Scheme, faded};

    /// Under menus, dialogs and bars that lie over the document.
    pub fn floating(scheme: &Scheme) -> Shadow {
        Shadow {
            color: faded(Color::BLACK, if scheme.dark { 0.4 } else { 0.12 }),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        }
    }

    /// Under a document's page.
    pub fn page(scheme: &Scheme) -> Shadow {
        Shadow {
            color: faded(Color::BLACK, if scheme.dark { 0.3 } else { 0.15 }),
            offset: Vector::new(0.0, 2.0),
            blur_radius: 6.0,
        }
    }
}

/// `color` with `layer` drawn over it at `opacity`.
pub fn blend(color: iced::Color, layer: iced::Color, opacity: f32) -> iced::Color {
    let mix = |base: f32, over: f32| base + (over - base) * opacity;
    iced::Color {
        r: mix(color.r, layer.r),
        g: mix(color.g, layer.g),
        b: mix(color.b, layer.b),
        a: color.a + (1.0 - color.a) * opacity,
    }
}

/// `color` at `alpha` opacity.
pub fn faded(color: iced::Color, alpha: f32) -> iced::Color {
    iced::Color { a: alpha, ..color }
}
