//! How dark or light the backdrop of a bar may get before its icons and
//! labels stop being readable, whatever the document under it shows.

use iced::Color;
use iced_wgpu::graphics::color::GAMMA_CORRECTION;

use crate::{Scheme, faded};

/// Contrast of the bar's quieter ink. A little over the 4.5 that is aimed
/// for, which leaves room for rounding and for strong colors.
const CONTRAST: f32 = 4.75;

/// Limits of the relative luminance behind a bar's own color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Limits {
    pub floor: f32,
    pub ceiling: f32,
}

impl Limits {
    /// For a bar that covers its backdrop with its color at `opacity`.
    pub fn new(scheme: &Scheme, opacity: f32) -> Self {
        let behind = (blended(edge(scheme)) - opacity * blended(luminance(scheme.chrome)))
            / (1.0 - opacity).max(0.01);
        let limit = unblended(behind.clamp(0.0, 1.0));
        if scheme.dark {
            Self {
                floor: 0.0,
                ceiling: limit.max(0.01),
            }
        } else {
            Self {
                floor: limit.min(0.7),
                ceiling: 1.0,
            }
        }
    }
}

/// More of the bar's color, to put under one of `opacity` where the backdrop
/// cannot be read: enough for a page as far from that color as there is.
pub(crate) fn cover(scheme: &Scheme, opacity: f32) -> Color {
    let worst = if scheme.dark { 1.0 } else { 0.0 };
    let needed = (blended(edge(scheme)) - worst) / (blended(luminance(scheme.chrome)) - worst);
    let more = 1.0 - (1.0 - needed.clamp(0.0, 1.0)) / (1.0 - opacity).max(0.01);
    faded(scheme.chrome, more.clamp(0.0, 1.0))
}

/// The luminance of a finished bar on which its ink just reads.
fn edge(scheme: &Scheme) -> f32 {
    let ink = luminance(scheme.on_surface_variant) + 0.05;
    let edge = if scheme.dark {
        ink / CONTRAST - 0.05
    } else {
        ink * CONTRAST - 0.05
    };
    edge.clamp(0.0, 1.0)
}

fn luminance(color: Color) -> f32 {
    let [red, green, blue, _] = color.into_linear();
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

/// A gray's luminance on the scale the renderer blends in.
fn blended(luminance: f32) -> f32 {
    if GAMMA_CORRECTION {
        luminance
    } else {
        Color::from_linear_rgba(luminance, luminance, luminance, 1.0).r
    }
}

fn unblended(value: f32) -> f32 {
    if GAMMA_CORRECTION {
        value
    } else {
        Color::from_rgb(value, value, value).into_linear()[0]
    }
}
