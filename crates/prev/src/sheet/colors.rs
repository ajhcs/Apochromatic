//! The grid's colors: the theme's for everything the file leaves alone, the
//! file's own where it states them, and text that stays readable on either.

use iced::Color;
use prev_sheet::Rgb;

use crate::ui::Scheme;

/// Contrast the text must keep against its background.
const READABLE: f32 = 3.0;

pub struct Palette {
    pub surface: Color,
    pub ink: Color,
    pub header: Color,
    pub header_ink: Color,
    pub line: Color,
    pub line_strong: Color,
    pub primary: Color,
    pub selection: Color,
    pub hit: Color,
    pub error: Color,
    pub placeholder: Color,
    pub bubble: Color,
    pub bubble_ink: Color,
    pub thumb: Color,
}

fn faded(color: Color, alpha: f32) -> Color {
    Color { a: alpha, ..color }
}

impl Palette {
    pub fn new(scheme: &Scheme) -> Self {
        let dark = scheme.dark;
        Self {
            surface: scheme.surface,
            ink: scheme.on_surface,
            header: scheme.surface_container_low,
            header_ink: scheme.on_surface_variant,
            line: faded(scheme.outline_variant, if dark { 0.55 } else { 0.5 }),
            line_strong: faded(scheme.outline, 0.7),
            primary: scheme.primary,
            selection: faded(scheme.primary, if dark { 0.20 } else { 0.12 }),
            hit: faded(scheme.tertiary, if dark { 0.34 } else { 0.28 }),
            error: scheme.error,
            placeholder: faded(scheme.on_surface_variant, 0.09),
            bubble: scheme.inverse_surface,
            bubble_ink: scheme.inverse_on_surface,
            thumb: scheme.on_surface_variant,
        }
    }
}

pub fn from_rgb(color: Rgb) -> Color {
    Color::from_rgb8(color.0, color.1, color.2)
}

fn channel(value: f32) -> f32 {
    if value <= 0.03928 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

pub fn luminance(color: Color) -> f32 {
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The text color for a cell: the one the file states where it can be read
/// on the background, otherwise the theme's text, or black or white on a
/// fill the file states.
pub fn ink(stated: Option<Rgb>, fill: Option<Rgb>, palette: &Palette) -> Color {
    let background = fill.map_or(palette.surface, from_rgb);
    let automatic = if fill.is_some() {
        let dark = Color::from_rgb8(0x1b, 0x1b, 0x1f);
        if contrast(dark, background) >= contrast(Color::WHITE, background) {
            dark
        } else {
            Color::WHITE
        }
    } else {
        palette.ink
    };
    match stated.map(from_rgb) {
        Some(color) if contrast(color, background) >= READABLE => color,
        _ => automatic,
    }
}

/// `color` with its opacity multiplied by `fade`.
pub fn fade(color: Color, fade: f32) -> Color {
    Color {
        a: color.a * fade,
        ..color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn palette(dark: bool) -> Palette {
        Palette::new(&Scheme::new(Color::from_rgb8(0x56, 0x62, 0xe8), dark))
    }

    #[test]
    fn stated_colors_are_kept_where_they_can_be_read() {
        let light = palette(false);
        let red = Rgb(192, 0, 0);
        assert_eq!(ink(Some(red), None, &light), from_rgb(red));
        let dark = palette(true);
        // Dark blue on a dark page cannot be read: the theme's text is used.
        let navy = Rgb(20, 20, 60);
        assert_eq!(ink(Some(navy), None, &dark), dark.ink);
        assert_eq!(ink(Some(navy), None, &light), from_rgb(navy));
    }

    #[test]
    fn text_on_a_stated_fill_is_black_or_white_by_the_fill() {
        let light = palette(false);
        let on_yellow = ink(None, Some(Rgb(255, 242, 153)), &light);
        assert!(contrast(on_yellow, from_rgb(Rgb(255, 242, 153))) > 7.0);
        let on_blue = ink(None, Some(Rgb(31, 56, 100)), &light);
        assert_eq!(on_blue, Color::WHITE);
        // A stated color is kept on a fill when it reads there.
        let white = Rgb(255, 255, 255);
        assert_eq!(
            ink(Some(white), Some(Rgb(31, 56, 100)), &light),
            from_rgb(white)
        );
        // And replaced when it does not.
        assert_eq!(
            ink(Some(white), Some(Rgb(255, 242, 153)), &light),
            on_yellow
        );
    }

    #[test]
    fn contrast_is_symmetric_and_bounded() {
        assert!((contrast(Color::BLACK, Color::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color::WHITE, Color::WHITE) - 1.0).abs() < 1e-6);
        let a = Color::from_rgb8(10, 120, 200);
        let b = Color::from_rgb8(240, 240, 10);
        assert!((contrast(a, b) - contrast(b, a)).abs() < 1e-6);
    }
}
