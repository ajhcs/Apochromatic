//! The grid's colors: the theme's for everything the file leaves alone, the
//! file's own where it states them, and text that stays readable on either.
//!
//! A file's colors are chosen for a white sheet. On a dark one each keeps its
//! hue and stands out from the sheet as much as it did from the white, so
//! what was strong stays strong and what was quiet stays quiet. Only its
//! lightness changes, and by one rule for every color: colors that are near
//! each other in the file are near each other here.

use std::cell::RefCell;
use std::collections::HashMap;

use apochromatic_sheet::Rgb;
use iced::Color;

use crate::ui::Scheme;

/// Contrast the text must keep against its background: on a dark sheet, where
/// colors are changed anyway, and on a white one or a fill the file states,
/// where both colors are the file's and a filled cell looks the same on either.
const READABLE: f32 = 4.5;
const READABLE_AS_STATED: f32 = 3.0;
/// The contrast of black on white, the most there is.
const MOST: f32 = 21.0;
/// Colors worked out and remembered.
const KEPT: usize = 1024;

pub struct Palette {
    dark: bool,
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
            dark,
            surface: scheme.surface,
            ink: scheme.page.ink,
            header: scheme.side,
            header_ink: scheme.on_surface_variant,
            line: faded(scheme.page.line, if dark { 0.55 } else { 0.5 }),
            line_strong: faded(scheme.page.strong_line, 0.7),
            primary: scheme.primary,
            selection: faded(scheme.primary, if dark { 0.20 } else { 0.12 }),
            hit: faded(scheme.tertiary, if dark { 0.34 } else { 0.28 }),
            error: scheme.error,
            placeholder: faded(scheme.on_surface_variant, 0.09),
            bubble: scheme.on_surface,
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

/// The text color for a cell: the one the file states, lighter or darker
/// where it could not be read on the background, otherwise the theme's text,
/// or black or white on a fill the file states.
pub fn ink(stated: Option<Rgb>, fill: Option<Rgb>, palette: &Palette) -> Color {
    let Some(color) = stated else {
        return match fill {
            Some(fill) => black_or_white(from_rgb(fill)),
            None => palette.ink,
        };
    };
    remembered(color, Use::Text(fill), palette, || {
        let color = from_rgb(color);
        match fill.map(from_rgb) {
            None if palette.dark => {
                // Never under what can be read, and with no step there.
                let least = READABLE * 1.01;
                let target = (on_dark(color, palette).powi(4) + least.powi(4)).powf(0.25);
                with_contrast(color, palette.surface, target, true)
            }
            background => readable(color, background.unwrap_or(palette.surface)),
        }
    })
}

/// The color of a line the file states around a cell. A cell with a fill
/// keeps the look the file gives it, its lines too.
pub fn border(stated: Rgb, filled: bool, palette: &Palette) -> Color {
    if filled || !palette.dark {
        return from_rgb(stated);
    }
    remembered(stated, Use::Border, palette, || {
        let color = from_rgb(stated);
        with_contrast(color, palette.surface, on_dark(color, palette), true)
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Use {
    Text(Option<Rgb>),
    Border,
}

/// What `work` makes of a color, worked out once for as long as the theme
/// stays: the grid asks for every cell of every frame.
fn remembered(color: Rgb, of: Use, palette: &Palette, work: impl FnOnce() -> Color) -> Color {
    type Known = (Option<[Color; 2]>, HashMap<(Rgb, Use), Color>);
    thread_local! {
        static KNOWN: RefCell<Known> = RefCell::default();
    }
    KNOWN.with_borrow_mut(|(theme, known)| {
        let current = Some([palette.surface, palette.ink]);
        if *theme != current || known.len() >= KEPT {
            *theme = current;
            known.clear();
        }
        *known.entry((color, of)).or_insert_with(work)
    })
}

/// How far a color stands out from the dark sheet when it does as it did from
/// a white one. The steps are in proportion, so that black, which stands out
/// the most, comes to the theme's own text.
fn on_dark(color: Color, palette: &Palette) -> f32 {
    let most = contrast(palette.ink, palette.surface);
    contrast(color, Color::WHITE).powf(most.ln() / MOST.ln())
}

fn black_or_white(background: Color) -> Color {
    let dark = Color::from_rgb8(0x1b, 0x1b, 0x1f);
    let (on_dark, on_white) = (
        contrast(dark, background),
        contrast(Color::WHITE, background),
    );
    if on_dark >= on_white.max(READABLE) {
        dark
    } else if on_white >= READABLE {
        Color::WHITE
    } else {
        Color::BLACK
    }
}

/// The color itself where it can be read. Otherwise as little further from
/// the background as it takes, and black or white where even that is not
/// enough.
fn readable(color: Color, background: Color) -> Color {
    let least = READABLE_AS_STATED;
    if contrast(color, background) >= least {
        return color;
    }
    let lighter = luminance(color) >= luminance(background);
    let end = if lighter { Color::WHITE } else { Color::BLACK };
    if contrast(end, background) >= least * 1.01 {
        with_contrast(color, background, least * 1.01, lighter)
    } else {
        black_or_white(background)
    }
}

/// The hue of `color` as much lighter or darker than `background` as `target`
/// says, in OKLab, where a change of lightness alone does not turn the hue.
fn with_contrast(color: Color, background: Color, target: f32, lighter: bool) -> Color {
    let (_, a, b) = to_lab(color);
    let ground = luminance(background) + 0.05;
    let wanted = if lighter {
        ground * target
    } else {
        ground / target
    } - 0.05;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..18 {
        let middle = (low + high) / 2.0;
        if luminance(in_gamut(middle, a, b)) < wanted {
            low = middle;
        } else {
            high = middle;
        }
    }
    in_gamut(if lighter { high } else { low }, a, b)
}

fn to_lab(color: Color) -> (f32, f32, f32) {
    let (r, g, b) = (channel(color.r), channel(color.g), channel(color.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// Linear light, which may lie outside what a screen shows.
fn from_lab(lightness: f32, a: f32, b: f32) -> [f32; 3] {
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

/// A color of this lightness and hue, as vivid as asked or as a screen can.
fn in_gamut(lightness: f32, a: f32, b: f32) -> Color {
    let shown = |share: f32| {
        let light = from_lab(lightness, a * share, b * share);
        let fits = light
            .iter()
            .all(|value| (-0.000_5..=1.000_5).contains(value));
        fits.then(|| {
            let [r, g, b] = light.map(|value| {
                let value = value.clamp(0.0, 1.0);
                if value <= 0.003_130_8 {
                    value * 12.92
                } else {
                    1.055 * value.powf(1.0 / 2.4) - 0.055
                }
            });
            Color::from_rgb(r, g, b)
        })
    };
    if let Some(color) = shown(1.0) {
        return color;
    }
    let (mut low, mut high) = (0.0, 1.0);
    let mut best = Color::from_rgb(lightness, lightness, lightness);
    for _ in 0..12 {
        let middle = (low + high) / 2.0;
        if let Some(color) = shown(middle) {
            best = color;
            low = middle;
        } else {
            high = middle;
        }
    }
    best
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

    /// Colors all over the cube, its corners and edges too.
    fn sweep() -> impl Iterator<Item = Rgb> {
        let steps = || (0..=15u8).map(|step| step * 17);
        steps().flat_map(move |r| steps().flat_map(move |g| steps().map(move |b| Rgb(r, g, b))))
    }

    fn hue(color: Color) -> Option<f32> {
        let (_, a, b) = to_lab(color);
        // Greys have none, and nothing pale enough shows one.
        (a.hypot(b) > 0.02).then(|| b.atan2(a))
    }

    fn turned(from: f32, to: f32) -> f32 {
        let turn = (from - to).rem_euclid(std::f32::consts::TAU);
        turn.min(std::f32::consts::TAU - turn)
    }

    #[test]
    fn stated_colors_are_kept_on_a_white_sheet() {
        let light = palette(false);
        for color in [Rgb(192, 0, 0), Rgb(20, 20, 60), Rgb(75, 0, 130)] {
            assert_eq!(ink(Some(color), None, &light), from_rgb(color));
        }
        for color in sweep() {
            let shown = ink(Some(color), None, &light);
            assert!(contrast(shown, light.surface) >= READABLE_AS_STATED);
            assert_eq!(border(color, false, &light), from_rgb(color));
        }
    }

    #[test]
    fn text_on_a_dark_sheet_keeps_its_hue_and_can_be_read() {
        let dark = palette(true);
        for color in sweep() {
            let shown = ink(Some(color), None, &dark);
            let kept = contrast(shown, dark.surface);
            assert!(kept >= READABLE, "{color:?} is {shown:?} at {kept}");
            if let (Some(from), Some(to)) = (hue(from_rgb(color)), hue(shown)) {
                assert!(turned(from, to) < 0.05, "{color:?} turned to {shown:?}");
            }
        }
        // A dark violet stays one, and so does the blue beside it.
        for color in [Rgb(0x4b, 0, 0x82), Rgb(0x1f, 0x38, 0x64)] {
            assert!(hue(ink(Some(color), None, &dark)).is_some());
        }
        assert!(contrast(ink(Some(Rgb(0, 0, 0)), None, &dark), dark.ink) < 1.05);
    }

    #[test]
    fn colors_near_each_other_stay_near_on_a_dark_sheet() {
        let dark = palette(true);
        let far = |a: Color, b: Color| {
            let (a, b) = (to_lab(a), to_lab(b));
            (a.0 - b.0).hypot(a.1 - b.1).hypot(a.2 - b.2)
        };
        for color in sweep() {
            let next = [
                Rgb(color.0.saturating_add(3), color.1, color.2),
                Rgb(color.0, color.1.saturating_add(3), color.2),
                Rgb(color.0, color.1, color.2.saturating_add(3)),
            ];
            for near in next {
                let text = far(ink(Some(color), None, &dark), ink(Some(near), None, &dark));
                let line = far(border(color, false, &dark), border(near, false, &dark));
                assert!(
                    text < 0.09 && line < 0.09,
                    "{color:?} {near:?}: {text} {line}"
                );
            }
        }
    }

    #[test]
    fn what_stands_out_more_on_white_does_so_on_the_dark_sheet() {
        let dark = palette(true);
        let mut colors: Vec<Rgb> = sweep().collect();
        let on_white = |color: &Rgb| contrast(from_rgb(*color), Color::WHITE);
        colors.sort_by(|a, b| on_white(a).total_cmp(&on_white(b)));
        let (mut text, mut line) = (0.0, 0.0);
        for color in colors {
            let shown = contrast(ink(Some(color), None, &dark), dark.surface);
            assert!(shown > text - 0.02, "{color:?}");
            text = shown;
            let shown = contrast(border(color, false, &dark), dark.surface);
            assert!(shown > line - 0.02, "{color:?}");
            line = shown;
            // As quiet as on white, and a pale line no louder.
            let white = on_white(&color);
            assert!(shown <= white * 1.02, "{color:?}: {shown} and {white}");
            assert!(
                shown >= white.powf(0.8) * 0.98,
                "{color:?}: {shown} and {white}"
            );
        }
    }

    #[test]
    fn text_on_a_stated_fill_can_be_read_and_the_fill_stays() {
        for scheme in [palette(false), palette(true)] {
            let least = READABLE_AS_STATED;
            for fill in sweep().step_by(7) {
                let ground = from_rgb(fill);
                assert!(contrast(ink(None, Some(fill), &scheme), ground) >= READABLE);
                assert_eq!(border(fill, true, &scheme), ground);
                for color in sweep().step_by(131) {
                    let shown = ink(Some(color), Some(fill), &scheme);
                    assert!(contrast(shown, ground) >= least, "{color:?} on {fill:?}");
                    if contrast(from_rgb(color), ground) >= least {
                        assert_eq!(shown, from_rgb(color));
                    }
                }
            }
        }
        let light = palette(false);
        assert_eq!(ink(None, Some(Rgb(31, 56, 100)), &light), Color::WHITE);
        // A filled cell looks the same on either sheet: white on red stays white.
        for scheme in [&light, &palette(true)] {
            let shown = ink(Some(Rgb(255, 255, 255)), Some(Rgb(255, 0, 0)), scheme);
            assert_eq!(shown, Color::WHITE);
        }
        // White on yellow becomes dark, as no white can be read there.
        let yellow = Rgb(255, 242, 153);
        let shown = ink(Some(Rgb(255, 255, 255)), Some(yellow), &light);
        assert!(contrast(shown, from_rgb(yellow)) > 7.0);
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
