//! Fonts for PDFs that name a font without carrying it.
//!
//! MuPDF asks for a font by name when one is missing from the file. The
//! answer comes from the index of installed fonts, which is read once and
//! then looked in by name, not from a scan of every font for each question.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once, OnceLock, PoisonError};

use apochromatic_fonts::{Face, FontBook, Script, Style};
use mupdf::{CjkFontOrdering, FontHints, FontLoader};

static INDEX_FILE: OnceLock<PathBuf> = OnceLock::new();
static BOOK: Mutex<Option<Arc<FontBook>>> = Mutex::new(None);

/// Keeps the index of installed fonts in this file between runs. Call it
/// before the first font is looked up; later calls do nothing.
pub fn keep_index_at(path: PathBuf) {
    let _ = INDEX_FILE.set(path);
}

/// The installed fonts, shared by everything in the program.
pub fn book() -> Arc<FontBook> {
    let mut book = BOOK.lock().unwrap_or_else(PoisonError::into_inner);
    book.get_or_insert_with(|| FontBook::system(INDEX_FILE.get().map(PathBuf::as_path)))
        .clone()
}

/// Lets go of the index and the faces loaded from it, for when no document
/// is open. The next lookup reads the index file again.
pub fn release() {
    // Dropped after the lock.
    let _book = BOOK.lock().unwrap_or_else(PoisonError::into_inner).take();
}

/// Makes MuPDF ask for fonts here. Safe to call again.
pub(crate) fn install() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| mupdf::set_font_loader(Fonts));
}

/// MuPDF lays out /DS and /RC through its rich text engine. Supplying the
/// actual TTF here lets it embed fonts in the annotation appearance even
/// when these families aren't installed on the machine.
fn markup_font(name: &str, hints: FontHints) -> Option<mupdf::Font> {
    use crate::annotation::Font;
    let face = Font::from_bundled_name(name)?;
    if hints.needs_exact_metrics && (hints.italic || (hints.bold && face != Font::RobotoFlex)) {
        return None;
    }
    let data: &[u8] = match face {
        Font::RobotoFlex if hints.bold => {
            include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlexBold.ttf")
        }
        Font::RobotoFlex => {
            include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlex.ttf")
        }
        Font::DmSerif => include_bytes!("../../apochromatic/assets/DMSerifDisplay-Regular.ttf"),
        Font::PatrickHand => {
            include_bytes!("../../apochromatic/assets/fonts/PatrickHand-Regular.ttf")
        }
        Font::DancingScript => include_bytes!("../../apochromatic/assets/fonts/DancingScript.ttf"),
        _ => return None,
    };
    mupdf::Font::from_bytes(name, data).ok()
}

struct Fonts;

/// The 14 fonts every PDF reader has, by their own names. MuPDF has these
/// built in, so they are not looked for here: on a machine with its own
/// Helvetica the page would otherwise look different from one without.
fn is_base14(name: &str) -> bool {
    let name = name.split_once('+').map_or(name, |(_, rest)| rest);
    let family = name.split([',', '-']).next().unwrap_or(name);
    let key: String = family
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    matches!(
        key.as_str(),
        "helvetica" | "times" | "timesroman" | "courier" | "symbol" | "symbolmt" | "zapfdingbats"
    )
}

/// The font as MuPDF wants it. The file is copied once for MuPDF.
fn to_mupdf(face: &Face) -> Option<mupdf::Font> {
    let (data, index) = face.data();
    mupdf::Font::from_bytes_with_index(&face.family, i32::try_from(index).ok()?, data).ok()
}

fn style_of(hints: FontHints) -> Style {
    Style {
        bold: hints.bold,
        italic: hints.italic,
    }
}

/// A character every font for the collection has, to tell fonts for it
/// from others.
fn sample(ordering: CjkFontOrdering) -> char {
    match ordering {
        CjkFontOrdering::AdobeGb => '国',
        CjkFontOrdering::AdobeCns => '國',
        CjkFontOrdering::AdobeJapan => 'あ',
        CjkFontOrdering::AdobeKorea => '한',
    }
}

/// Installed fonts for a CJK collection, sans or serif, best first.
fn cjk_names(ordering: CjkFontOrdering, serif: bool) -> &'static [&'static str] {
    match (ordering, serif) {
        (CjkFontOrdering::AdobeGb, true) => &[
            "SimSun",
            "NSimSun",
            "Songti SC",
            "Noto Serif CJK SC",
            "Source Han Serif SC",
            "FangSong",
        ],
        (CjkFontOrdering::AdobeGb, false) => &[
            "Microsoft YaHei",
            "Microsoft YaHei UI",
            "SimHei",
            "PingFang SC",
            "Heiti SC",
            "Hiragino Sans GB",
            "Noto Sans CJK SC",
            "Source Han Sans SC",
            "WenQuanYi Micro Hei",
        ],
        (CjkFontOrdering::AdobeCns, true) => &[
            "MingLiU",
            "PMingLiU",
            "Songti TC",
            "Noto Serif CJK TC",
            "Source Han Serif TC",
        ],
        (CjkFontOrdering::AdobeCns, false) => &[
            "Microsoft JhengHei",
            "PingFang TC",
            "Heiti TC",
            "DFKai-SB",
            "Noto Sans CJK TC",
            "Source Han Sans TC",
        ],
        (CjkFontOrdering::AdobeJapan, true) => &[
            "MS Mincho",
            "MS PMincho",
            "Yu Mincho",
            "Hiragino Mincho ProN",
            "Noto Serif CJK JP",
        ],
        (CjkFontOrdering::AdobeJapan, false) => &[
            "Yu Gothic",
            "Meiryo",
            "MS Gothic",
            "MS PGothic",
            "Hiragino Sans",
            "Hiragino Kaku Gothic ProN",
            "Noto Sans CJK JP",
        ],
        (CjkFontOrdering::AdobeKorea, true) => &[
            "Batang",
            "BatangChe",
            "Nanum Myeongjo",
            "AppleMyungjo",
            "Noto Serif CJK KR",
        ],
        (CjkFontOrdering::AdobeKorea, false) => &[
            "Malgun Gothic",
            "Gulim",
            "Dotum",
            "Apple SD Gothic Neo",
            "Noto Sans CJK KR",
            "NanumGothic",
        ],
    }
}

fn script_of_ordering(ordering: CjkFontOrdering) -> Script {
    match ordering {
        CjkFontOrdering::AdobeGb => Script::Han,
        CjkFontOrdering::AdobeCns => Script::HanTraditional,
        CjkFontOrdering::AdobeJapan => Script::Kana,
        CjkFontOrdering::AdobeKorea => Script::Hangul,
    }
}

const fn language_tag(first: u8, second: u8) -> u32 {
    (first - b'a' + 1) as u32 + (second - b'a' + 1) as u32 * 27
}

const fn language_tag3(first: u8, second: u8, third: u8) -> u32 {
    language_tag(first, second) + (third - b'a' + 1) as u32 * 27 * 27
}

const LANG_JA: u32 = language_tag(b'j', b'a');
const LANG_KO: u32 = language_tag(b'k', b'o');
const LANG_ZH_HANT: u32 = language_tag3(b'z', b'h', b't');

/// The script and a character of it for a script number of MuPDF's
/// (`UCDN_SCRIPT_*`) and language, when there is a font to look for.
fn script_and_sample(script: u32, language: u32) -> Option<(Script, char)> {
    Some(match script {
        // Punctuation, symbols and emoji have no script of their own.
        0 | 40 | 102 => (Script::Symbols, '→'),
        1 => (Script::Latin, 'a'),
        2 => (Script::Greek, 'α'),
        3 => (Script::Cyrillic, 'я'),
        4 => (Script::Armenian, 'Ա'),
        5 => (Script::Hebrew, 'א'),
        6 => (Script::Arabic, 'ا'),
        7 => (Script::Syriac, '\u{710}'),
        9 => (Script::Devanagari, 'अ'),
        10 => (Script::Bengali, 'অ'),
        11 => (Script::Gurmukhi, 'ਅ'),
        12 => (Script::Gujarati, 'અ'),
        13 => (Script::Oriya, 'ଅ'),
        14 => (Script::Tamil, 'அ'),
        15 => (Script::Telugu, 'అ'),
        16 => (Script::Kannada, 'ಅ'),
        17 => (Script::Malayalam, 'അ'),
        18 => (Script::Sinhala, 'අ'),
        19 => (Script::Thai, 'ก'),
        20 => (Script::Lao, 'ກ'),
        21 => (Script::Tibetan, 'ཀ'),
        22 => (Script::Myanmar, 'က'),
        23 => (Script::Georgian, 'ა'),
        24 => (Script::Hangul, '한'),
        25 => (Script::Ethiopic, 'አ'),
        30 => (Script::Khmer, 'ក'),
        32 => (Script::Kana, 'あ'),
        33 => (Script::Kana, 'ア'),
        34 => (Script::Han, 'ㄅ'),
        35 => match language {
            LANG_JA => (Script::Kana, '日'),
            LANG_KO => (Script::Hangul, '日'),
            LANG_ZH_HANT => (Script::HanTraditional, '國'),
            _ => (Script::Han, '国'),
        },
        _ => return None,
    })
}

impl FontLoader for Fonts {
    fn load_font(&self, name: &str, hints: FontHints) -> Option<mupdf::Font> {
        if let Some(font) = markup_font(name, hints) {
            return Some(font);
        }
        if is_base14(name) {
            return None;
        }
        let face = book().find_pdf_name(name, style_of(hints))?;
        let inexact = (hints.bold && face.fake_bold) || (hints.italic && face.fake_italic);
        if hints.needs_exact_metrics && inexact {
            return None;
        }
        to_mupdf(&face)
    }

    fn load_cjk_font(
        &self,
        name: &str,
        ordering: CjkFontOrdering,
        serif: bool,
    ) -> Option<mupdf::Font> {
        let book = book();
        let letter = sample(ordering);
        let named = (!name.is_empty())
            .then(|| book.find_pdf_name(name, Style::default()))
            .flatten();
        let face = named
            .filter(|face| face.has(letter))
            .or_else(|| {
                let names = cjk_names(ordering, serif);
                names
                    .iter()
                    .find_map(|name| book.find(name, Style::default()).filter(|f| f.has(letter)))
            })
            .or_else(|| {
                book.covering(
                    script_of_ordering(ordering),
                    letter,
                    Style::default(),
                    serif,
                )
            })?;
        to_mupdf(&face)
    }

    fn load_fallback_font(
        &self,
        script: u32,
        language: u32,
        hints: FontHints,
    ) -> Option<mupdf::Font> {
        let (script, letter) = script_and_sample(script, language)?;
        // MuPDF asks once for a script and keeps the answer for regular and
        // bold text alike, so it is always the regular one.
        let face = book().covering(script, letter, Style::default(), hints.serif)?;
        to_mupdf(&face)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_fonts_stay_with_mupdf() {
        for name in [
            "Helvetica",
            "Helvetica-BoldOblique",
            "Times-Roman",
            "Times-Italic",
            "Courier",
            "Courier-Bold",
            "Symbol",
            "ZapfDingbats",
            "ABCDEF+Helvetica",
            "Helvetica,Bold",
        ] {
            assert!(is_base14(name), "{name}");
            assert!(
                Fonts.load_font(name, FontHints::default()).is_none(),
                "{name}"
            );
        }
        for name in [
            "ArialMT",
            "TimesNewRomanPSMT",
            "CourierNewPSMT",
            "Calibri-Bold",
        ] {
            assert!(!is_base14(name), "{name}");
        }
    }

    #[test]
    fn markup_fonts_come_first() {
        let hints = FontHints::default();
        let font = Fonts.load_font("Roboto Flex", hints).expect("bundled");
        assert_eq!(font.name(), "Roboto Flex");
        let exact = FontHints {
            italic: true,
            needs_exact_metrics: true,
            ..hints
        };
        let italic = Fonts.load_font("Roboto Flex", exact);
        assert!(italic.is_none_or(|font| font.is_italic()));
    }

    #[test]
    fn scripts_map_to_fonts_to_look_for() {
        assert_eq!(script_and_sample(35, 0), Some((Script::Han, '国')));
        assert_eq!(
            script_and_sample(35, LANG_JA).map(|s| s.0),
            Some(Script::Kana)
        );
        assert_eq!(
            script_and_sample(35, LANG_KO).map(|s| s.0),
            Some(Script::Hangul)
        );
        assert_eq!(
            script_and_sample(35, LANG_ZH_HANT).map(|s| s.0),
            Some(Script::HanTraditional)
        );
        assert_eq!(script_and_sample(0, 0).map(|s| s.0), Some(Script::Symbols));
        assert_eq!(script_and_sample(6, 0).map(|s| s.0), Some(Script::Arabic));
        assert_eq!(script_and_sample(5, 0).map(|s| s.0), Some(Script::Hebrew));
        assert_eq!(script_and_sample(19, 0).map(|s| s.0), Some(Script::Thai));
        assert_eq!(
            script_and_sample(9, 0).map(|s| s.0),
            Some(Script::Devanagari)
        );
        assert!(script_and_sample(1000, 0).is_none());
    }

    #[test]
    fn language_tags_match_mupdf() {
        // FZ_LANG_TAG2('j','a') = ('j' - 'a' + 1) + ('a' - 'a' + 1) * 27.
        assert_eq!(LANG_JA, 10 + 27);
        assert_eq!(LANG_KO, 11 + 15 * 27);
    }

    /// A page of text in fonts that are named and not embedded: one that is
    /// installed nowhere, and two that MuPDF has built in.
    const UNEMBEDDED: &str = "%PDF-1.5
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R
 /Resources << /Font << /A 5 0 R /B 6 0 R /C 7 0 R >> >> >> endobj
4 0 obj << /Length 118 >> stream
BT /A 20 Tf 10 70 Td (Hello) Tj /B 20 Tf 0 -30 Td (Hello) Tj /C 20 Tf 0 -30 Td (Hello) Tj ET
endstream endobj
5 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >> endobj
6 0 obj << /Type /Font /Subtype /TrueType /BaseFont /NoSuchFontAnywhere-Bold /FirstChar 32 /LastChar 126
 /Encoding /WinAnsiEncoding /FontDescriptor << /Type /FontDescriptor /FontName /NoSuchFontAnywhere-Bold
 /Flags 32 /FontBBox [0 0 1000 1000] /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 140 >> >> endobj
7 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Times-Italic >> endobj
trailer << /Root 1 0 R /Size 8 >>
%%EOF
";

    #[test]
    fn pages_with_unembedded_fonts_draw_their_text() {
        use crate::engine::{Engine, page_pixels};
        use crate::geometry::PixelRect;
        use crate::mupdf_engine::MupdfEngine;

        let file = tempfile::Builder::new().suffix(".pdf").tempfile().unwrap();
        std::fs::write(file.path(), UNEMBEDDED).unwrap();
        let document = MupdfEngine.open(file.path()).expect("opens");
        let display = document.display(0).expect("page parses");
        let (width, height) = page_pixels(display.size(), 1.0);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let bitmap = display.render(1.0, area).expect("draws");
        let inked = bitmap.pixels.chunks(4).filter(|px| px[0] < 128).count();
        assert!(inked > 300, "text was drawn: {inked} dark pixels");
    }
}
