//! The colors of the interface: neutral greys fixed by hand, and the accent
//! and error colors generated from a seed with material-color-utilities.
//! Also the iced theme built from them.

use std::cell::RefCell;

use iced::theme::palette::{self, Extended, Pair};
use iced::{Color, Theme};
use material_colors::color::Argb;
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::palette::TonalPalette;

/// Periwinkle, used when no accent has been selected.
pub const DEFAULT_SEED: Color = Color::from_rgb8(0x56, 0x62, 0xe8);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scheme {
    /// The color the scheme was made from, the app's accent.
    pub seed: Color,
    pub dark: bool,
    pub primary: Color,
    pub on_primary: Color,
    pub primary_container: Color,
    pub on_primary_container: Color,
    pub secondary: Color,
    pub tertiary: Color,
    pub error: Color,
    pub on_error: Color,
    pub error_container: Color,
    pub on_error_container: Color,
    /// Bars and dialogs, and the page of a text document or spreadsheet.
    pub surface: Color,
    /// Menus and dialogs, which stand out from the bars in the dark.
    pub menu: Color,
    /// The title strip and the side panels.
    pub side: Color,
    /// Behind a document's pages.
    pub ground: Color,
    /// A block set off from the page it lies on, such as code.
    pub raised: Color,
    /// Text and icons.
    pub on_surface: Color,
    /// Quiet text.
    pub on_surface_variant: Color,
    /// The edge of a control that has no fill. Too light for text.
    pub outline: Color,
    /// The hairlines between and around surfaces.
    pub outline_variant: Color,
    /// Text on a fill of the ink's own color, as on the main button.
    pub inverse_on_surface: Color,
    /// What a control under the pointer lays over its ground.
    pub hover: Color,
    pub selected: Color,
    pub pressed: Color,
    /// What documents laid out here, such as Markdown, are drawn with.
    pub page: Page,
}

/// The colors of a document, which keep the tint of the accent while the
/// controls around it are neutral.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Page {
    pub ink: Color,
    pub line: Color,
    pub strong_line: Color,
    pub fill: Color,
    pub strong_fill: Color,
}

fn color(argb: Argb) -> Color {
    Color::from_rgba8(
        argb.red,
        argb.green,
        argb.blue,
        f32::from(argb.alpha) / 255.0,
    )
}

/// A grey with the same amount of each channel.
fn grey(level: u8) -> Color {
    Color::from_rgb8(level, level, level)
}

fn argb(color: Color) -> Argb {
    let [red, green, blue, _] = color.into_rgba8();
    Argb::new(255, red, green, blue)
}

impl Scheme {
    pub fn new(seed: Color, dark: bool) -> Self {
        // A grey seed has no hue to build a tonal scheme from; it gets a
        // monochrome one rather than an arbitrary tint.
        let [red, green, blue, _] = seed.into_rgba8();
        let colorless = red.max(green).max(blue) - red.min(green).min(blue) <= 8;
        let variant = if colorless {
            Variant::Monochrome
        } else {
            Variant::TonalSpot
        };
        let mut scheme = DynamicScheme::by_variant(argb(seed), &variant, dark, None);
        // TonalSpot normally desaturates every accent to a fixed chroma.
        // Carry richer accents through to active tools while keeping the
        // generated light/dark contrast.
        let accent = &scheme.source_color_hct;
        if !colorless && accent.get_chroma() > 36.0 {
            scheme.primary_palette =
                TonalPalette::of(accent.get_hue(), accent.get_chroma().min(64.0));
        }
        let pick = |light: u8, dark_level: u8| grey(if dark { dark_level } else { light });
        let ink = if dark { Color::WHITE } else { Color::BLACK };
        let fill = |light: f32, dark_alpha: f32| {
            crate::faded(ink, if dark { dark_alpha } else { light })
        };
        Self {
            seed,
            dark,
            primary: color(scheme.primary()),
            on_primary: color(scheme.on_primary()),
            primary_container: color(scheme.primary_container()),
            on_primary_container: color(scheme.on_primary_container()),
            secondary: color(scheme.secondary()),
            tertiary: color(scheme.tertiary()),
            error: color(scheme.error()),
            on_error: color(scheme.on_error()),
            error_container: color(scheme.error_container()),
            on_error_container: color(scheme.on_error_container()),
            surface: pick(0xff, 0x21),
            menu: pick(0xff, 0x2a),
            side: pick(0xf9, 0x18),
            ground: pick(0xf4, 0x14),
            raised: pick(0xf0, 0x2f),
            on_surface: pick(0x0d, 0xf3),
            on_surface_variant: pick(0x6b, 0xa3),
            outline: pick(0x8c, 0x82),
            outline_variant: pick(0xec, 0x2f),
            inverse_on_surface: pick(0xff, 0x0d),
            hover: fill(0.05, 0.08),
            selected: fill(0.08, 0.13),
            pressed: fill(0.11, 0.17),
            page: Page {
                ink: color(scheme.on_surface()),
                line: color(scheme.outline_variant()),
                strong_line: color(scheme.outline()),
                fill: color(scheme.surface_container_high()),
                strong_fill: color(scheme.surface_container_highest()),
            },
        }
    }

    /// The scheme a theme was built from. Themes not made by [`theme`]
    /// get a scheme seeded from their primary color.
    pub fn of(theme: &Theme) -> Self {
        let palette = theme.palette();
        let key = key(&palette);
        SCHEMES.with_borrow_mut(|schemes| {
            if let Some((_, scheme)) = schemes.iter().find(|(known, _)| *known == key) {
                return *scheme;
            }
            let scheme = Self::new(palette.primary, theme.extended_palette().is_dark);
            remember(schemes, key, scheme);
            scheme
        })
    }

    fn palette(&self) -> iced::theme::Palette {
        iced::theme::Palette {
            background: self.surface,
            text: self.on_surface,
            primary: self.primary,
            success: if self.dark {
                Color::from_rgb8(0x8c, 0xd5, 0x8f)
            } else {
                Color::from_rgb8(0x2e, 0x6b, 0x30)
            },
            warning: if self.dark {
                Color::from_rgb8(0xef, 0xc2, 0x6a)
            } else {
                Color::from_rgb8(0x7a, 0x59, 0x00)
            },
            danger: self.error,
        }
    }

    /// iced's own widgets read the extended palette; map it onto ours.
    fn extended(&self) -> Extended {
        let pair = Pair::new;
        let base = self.palette();
        let generated = Extended::generate(base);
        Extended {
            background: palette::Background {
                base: pair(self.surface, self.on_surface),
                weakest: pair(self.surface, self.on_surface),
                weaker: pair(self.side, self.on_surface),
                weak: pair(self.ground, self.on_surface),
                neutral: pair(self.raised, self.on_surface),
                strong: pair(self.raised, self.on_surface),
                stronger: pair(self.outline_variant, self.on_surface),
                strongest: pair(self.outline, self.surface),
            },
            primary: palette::Primary {
                base: pair(self.primary, self.on_primary),
                weak: pair(self.primary_container, self.on_primary_container),
                strong: pair(self.on_primary_container, self.primary_container),
            },
            secondary: palette::Secondary {
                base: pair(self.raised, self.on_surface),
                weak: pair(self.raised, self.on_surface),
                strong: pair(self.on_surface, self.inverse_on_surface),
            },
            danger: palette::Danger {
                base: pair(self.error, self.on_error),
                weak: pair(self.error_container, self.on_error_container),
                strong: pair(self.on_error_container, self.error_container),
            },
            is_dark: self.dark,
            ..generated
        }
    }
}

type Key = [u32; 6];

fn key(palette: &iced::theme::Palette) -> Key {
    let bits = |color: Color| u32::from_be_bytes(color.into_rgba8());
    [
        bits(palette.background),
        bits(palette.text),
        bits(palette.primary),
        bits(palette.success),
        bits(palette.warning),
        bits(palette.danger),
    ]
}

thread_local! {
    static SCHEMES: RefCell<Vec<(Key, Scheme)>> = const { RefCell::new(Vec::new()) };
}

/// Theme changes are rare, so a handful of entries is plenty.
const REMEMBERED: usize = 8;

fn remember(schemes: &mut Vec<(Key, Scheme)>, key: Key, scheme: Scheme) {
    if schemes.len() >= REMEMBERED {
        schemes.remove(0);
    }
    schemes.push((key, scheme));
}

/// An iced theme whose colors come from the scheme for `seed`.
pub fn theme(name: String, seed: Color, dark: bool) -> Theme {
    let scheme = Scheme::new(seed, dark);
    let palette = scheme.palette();
    SCHEMES.with_borrow_mut(|schemes| {
        let key = key(&palette);
        if !schemes.iter().any(|(known, _)| *known == key) {
            remember(schemes, key, scheme);
        }
    });
    Theme::custom_with_fn(name, palette, move |_| scheme.extended())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color) -> f32 {
        0.2126 * color.r + 0.7152 * color.g + 0.0722 * color.b
    }

    #[test]
    fn text_reads_on_every_surface_and_fill() {
        let relative = |c: Color| {
            let [r, g, b, _] = c.into_linear();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let contrast = |a, b| {
            let (x, y) = (relative(a), relative(b));
            (x.max(y) + 0.05) / (x.min(y) + 0.05)
        };
        for dark in [false, true] {
            for seed in [
                DEFAULT_SEED,
                Color::from_rgb8(0, 120, 212),
                Color::from_rgb8(117, 117, 117),
                Color::from_rgb8(255, 170, 0),
            ] {
                let s = Scheme::new(seed, dark);
                for ground in [s.surface, s.menu, s.side, s.ground, s.raised] {
                    for fill in [s.hover, s.selected, s.pressed] {
                        let under = crate::blend(ground, crate::faded(fill, 1.0), fill.a);
                        assert!(contrast(s.on_surface, under) >= 4.5);
                    }
                }
                // Quiet text lies on bare surfaces; under a fill it turns
                // to ink.
                for ground in [s.surface, s.menu, s.side, s.ground] {
                    assert!(contrast(s.on_surface_variant, ground) >= 4.5);
                }
                assert!(contrast(s.on_primary, s.primary) >= 4.5);
                assert!(contrast(s.inverse_on_surface, s.on_surface) >= 4.5);
            }
        }
    }

    #[test]
    fn greys_do_not_take_the_accent() {
        for dark in [false, true] {
            let blue = Scheme::new(DEFAULT_SEED, dark);
            let orange = Scheme::new(Color::from_rgb8(255, 120, 0), dark);
            assert_eq!(blue.surface, orange.surface);
            assert_eq!(blue.on_surface, orange.on_surface);
            assert_ne!(blue.primary, orange.primary);
            assert_eq!(luminance(blue.surface) > 0.5, !dark);
            assert_eq!(luminance(blue.on_surface) < 0.5, !dark);
        }
    }

    #[test]
    fn themes_find_their_scheme() {
        let theme = theme("test".into(), Color::from_rgb8(0xd0, 0x40, 0x40), true);
        let scheme = Scheme::of(&theme);
        assert_eq!(
            scheme,
            Scheme::new(Color::from_rgb8(0xd0, 0x40, 0x40), true)
        );
        assert_eq!(theme.palette().background, scheme.surface);
        assert!(theme.extended_palette().is_dark);
    }

    #[test]
    fn other_themes_get_a_scheme() {
        let scheme = Scheme::of(&Theme::Light);
        assert!(!scheme.dark);
    }
}
