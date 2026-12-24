//! The faces cells are drawn in: the installed ones by the names files give
//! them, with the same matching and stand-ins as in documents.
//!
//! The worker looks faces up as it reads cells, before the window hears of
//! them, so the thread that draws never waits for a font file and no text
//! jumps from one face to another. iced shapes cells, and it has a list of
//! fonts of its own; a face is handed on as the family, weight and slant that
//! find it there.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};

use iced::Font;
use iced::advanced::graphics::text::cosmic_text::fontdb;
use iced::advanced::graphics::text::{font_system, read_installed};
use iced::font::{Family, Stretch, Style as Slant, Weight};

use super::text::{self, Advances};
use crate::ui::font::TEXT;

/// Names that are remembered. A workbook rarely has more than ten.
const KEPT: usize = 256;
/// A line of the usual text of a workbook, 11 points, is 20 pixels.
const MOST_LINE: f32 = 20.0 * 72.0 / (11.0 * 96.0);

/// The faces found for a name, bold and italic, with the font book's number.
type Known = HashMap<(Arc<str>, bool, bool), (u64, Arc<Typeface>)>;

fn known() -> MutexGuard<'static, Known> {
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Forgets the faces found so far, for when no workbook is open.
pub fn release() {
    *known() = Known::new();
}

/// The advances of a face: the interface's are there once for the program.
enum Measured {
    Shared(&'static Advances),
    Own(Box<Advances>),
}

pub struct Typeface {
    font: Font,
    /// For text with a character the face lacks. What stands in for one is
    /// looked for among faces of the same slant and weight, which for all
    /// but upright regular and bold are few, and then in every one of them.
    plain: Option<Font>,
    advances: Measured,
    /// The face has no bold of its own: it is drawn twice, a little apart.
    pub doubled: bool,
    /// The height of a line, and how far under its middle the letters stand,
    /// as shares of the size.
    line: f32,
    baseline: f32,
}

impl std::fmt::Debug for Typeface {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.font.fmt(formatter)
    }
}

impl Typeface {
    /// The interface's own font, for cells whose file names none.
    pub fn interface(bold: bool, italic: bool) -> Arc<Self> {
        static FACES: [OnceLock<Arc<Typeface>>; 4] = [const { OnceLock::new() }; 4];
        let face = &FACES[usize::from(bold) + 2 * usize::from(italic)];
        Arc::clone(face.get_or_init(|| {
            Arc::new(Self {
                font: Font {
                    weight: weight(bold),
                    style: slant(italic),
                    ..TEXT
                },
                plain: None,
                advances: Measured::Shared(text::interface(bold)),
                doubled: false,
                line: 1.17,
                baseline: 0.36,
            })
        }))
    }

    /// The installed face for a font named in a file, or the closest to it.
    /// It may read font files, so it is not for the thread that draws.
    pub fn named(name: &Arc<str>, bold: bool, italic: bool) -> Arc<Self> {
        let key = (Arc::clone(name), bold, italic);
        if let Some((_, face)) = known().get(&key) {
            return Arc::clone(face);
        }
        let style = apochromatic_fonts::Style { bold, italic };
        let found = apochromatic_pdf::fonts::book().closest_named(name, style);
        // Many names can come to one face.
        let same = known()
            .values()
            .find(|(id, _)| *id == found.id)
            .map(|(_, face)| Arc::clone(face));
        let face = same.unwrap_or_else(|| Self::load(&found, bold, italic));
        let mut known = known();
        if known.len() >= KEPT {
            known.clear();
        }
        known.insert(key, (found.id, Arc::clone(&face)));
        face
    }

    fn load(found: &Arc<apochromatic_fonts::Face>, bold: bool, italic: bool) -> Arc<Self> {
        let Some((font, plain, same)) = listed(found, bold) else {
            return Self::interface(bold, italic);
        };
        let face = Self {
            font,
            plain,
            advances: Measured::Own(Box::new(Advances::of(
                Arc::clone(found),
                (!same).then_some(font),
                bold,
            ))),
            doubled: found.fake_bold,
            line: found.ascent + found.descent + found.line_gap,
            baseline: (found.ascent - found.descent) / 2.0 + 0.02,
        };
        // Has the face read and ready to shape with.
        let _ = text::measure('0', font);
        Arc::new(face)
    }

    pub fn advances(&self) -> &Advances {
        match &self.advances {
            Measured::Shared(advances) => advances,
            Measured::Own(advances) => advances,
        }
    }

    /// What to draw `shown` with.
    pub fn font_for(&self, shown: &str) -> Font {
        match self.plain {
            Some(plain) if !self.advances().cover(shown) => plain,
            _ => self.font,
        }
    }

    pub fn line_height(&self, size: f32) -> f32 {
        line_height(self.line, size)
    }

    pub fn baseline(&self) -> f32 {
        self.baseline
    }
}

/// The height of a line at `size`: the share of it the face asks for and the
/// two pixels Excel adds, so that the lines of a wrapped cell fill the height
/// the file gives it.
fn line_height(share: f32, size: f32) -> f32 {
    ((share * size).round() + 2.0).min(size * MOST_LINE)
}

fn weight(bold: bool) -> Weight {
    if bold { Weight::Bold } else { Weight::Normal }
}

fn slant(italic: bool) -> Slant {
    if italic { Slant::Italic } else { Slant::Normal }
}

/// How iced's list of fonts names a face, and the font for characters the
/// face lacks where it cannot be the same. The last is whether it is the very
/// face, and not one of nearly the same weight.
fn listed(face: &apochromatic_fonts::Face, bold: bool) -> Option<(Font, Option<Font>, bool)> {
    // Read first, so that the window can draw meanwhile.
    read_installed();
    let mut fonts = font_system()
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    let named = |info: &&fontdb::FaceInfo| {
        !face.postscript.is_empty() && info.post_script_name == face.postscript
    };
    if !fonts.installed().faces().any(|info| named(&info)) {
        // Fonts Office fetched for itself are not in the system's folders.
        fonts.load_font(Cow::Borrowed(face.installed_data()?));
    }
    let db = fonts.installed();
    let found = db.faces().find(named)?;
    let family = &found.families.first()?.0;
    let siblings = || {
        db.faces()
            .filter(|info| info.families.iter().any(|(name, _)| name == family))
    };
    // iced names weights by the hundred, and one that no face has finds none.
    let info = if whole(found.weight).is_some() {
        found
    } else {
        siblings()
            .filter(|info| {
                whole(info.weight).is_some()
                    && info.style == found.style
                    && info.stretch == found.stretch
            })
            .min_by_key(|info| info.weight.0.abs_diff(found.weight.0))?
    };
    let font = Font {
        family: Family::Name(kept(family)),
        weight: whole(info.weight)?,
        stretch: stretch(info.stretch),
        style: match info.style {
            fontdb::Style::Normal => slant(face.fake_italic),
            fontdb::Style::Italic => Slant::Italic,
            fontdb::Style::Oblique => Slant::Oblique,
        },
    };
    let usual = font.style == Slant::Normal
        && font.stretch == Stretch::Normal
        && matches!(font.weight, Weight::Normal | Weight::Bold);
    let plain = (!usual).then(|| {
        let bold = bold || info.weight.0 >= 600;
        let number = if bold { 700 } else { 400 };
        let upright = siblings().any(|info| {
            info.weight.0 == number
                && info.style == fontdb::Style::Normal
                && info.stretch == fontdb::Stretch::Normal
        });
        Font {
            weight: weight(bold),
            family: if upright { font.family } else { TEXT.family },
            ..Font::DEFAULT
        }
    });
    Some((font, plain, info.id == found.id))
}

/// iced takes names that last as long as the program. There are no more of
/// them than families installed.
fn kept(name: &str) -> &'static str {
    static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let names = names.get_or_insert_default();
    if let Some(known) = names.get(name) {
        return known;
    }
    let name: &'static str = Box::leak(name.into());
    names.insert(name);
    name
}

fn whole(weight: fontdb::Weight) -> Option<Weight> {
    Some(match weight.0 {
        100 => Weight::Thin,
        200 => Weight::ExtraLight,
        300 => Weight::Light,
        400 => Weight::Normal,
        500 => Weight::Medium,
        600 => Weight::Semibold,
        700 => Weight::Bold,
        800 => Weight::ExtraBold,
        900 => Weight::Black,
        _ => return None,
    })
}

fn stretch(stretch: fontdb::Stretch) -> Stretch {
    match stretch {
        fontdb::Stretch::UltraCondensed => Stretch::UltraCondensed,
        fontdb::Stretch::ExtraCondensed => Stretch::ExtraCondensed,
        fontdb::Stretch::Condensed => Stretch::Condensed,
        fontdb::Stretch::SemiCondensed => Stretch::SemiCondensed,
        fontdb::Stretch::Normal => Stretch::Normal,
        fontdb::Stretch::SemiExpanded => Stretch::SemiExpanded,
        fontdb::Stretch::Expanded => Stretch::Expanded,
        fontdb::Stretch::ExtraExpanded => Stretch::ExtraExpanded,
        fontdb::Stretch::UltraExpanded => Stretch::UltraExpanded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLES: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

    #[test]
    fn a_font_not_installed_has_a_stand_in_as_wide_as_it_is_measured() {
        for (bold, italic) in STYLES {
            let face = Typeface::named(&"No Such Font 7".into(), bold, italic);
            let again = Typeface::named(&"No Such Font 7".into(), bold, italic);
            assert!(Arc::ptr_eq(&face, &again));
            for character in ['0', 'W', 'i', '\u{e9}'] {
                let shaped = text::measure(character, face.font_for("0"));
                let counted = face.advances().width(&character.to_string(), 1.0);
                assert!(
                    (shaped - counted).abs() < 0.02,
                    "{face:?} {character}: {shaped} and {counted}"
                );
            }
        }
    }

    #[test]
    fn installed_faces_are_the_ones_drawn() {
        for name in [
            "Georgia",
            "Courier New",
            "Arial Narrow",
            "Calibri Light",
            "Segoe UI Semilight",
            "Aptos",
        ] {
            for (bold, italic) in STYLES {
                let style = apochromatic_fonts::Style { bold, italic };
                let Some(found) = apochromatic_pdf::fonts::book().find(name, style) else {
                    eprintln!("skipped: {name} is not installed");
                    continue;
                };
                let face = Typeface::named(&name.into(), bold, italic);
                for character in ['0', 'W', 'g'] {
                    let shaped = text::measure(character, face.font_for("0"));
                    // One weight stands in for another in the last of them.
                    let own = if name.ends_with("Semilight") {
                        face.advances().width(&character.to_string(), 1.0)
                    } else {
                        let glyph = found.glyph(character);
                        glyph.and_then(|glyph| found.advance(glyph)).unwrap()
                    };
                    assert!(
                        (shaped - own).abs() < 0.005,
                        "{name} {style:?} is drawn in {face:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn lines_are_as_high_as_in_a_workbook() {
        let height = |share, points: f32| line_height(share, points * 96.0 / 72.0);
        // Calibri 11 and Arial 10, the usual texts of new and old workbooks.
        assert!((height(1.2207, 11.0) - 20.0).abs() < 0.01);
        assert!((height(1.149, 10.0) - 17.0).abs() < 0.01);
        // One with room for tall signs does not spread its lines.
        assert!((height(5.0, 11.0) - 20.0).abs() < 0.01);
    }
}
