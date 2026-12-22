//! Finds what a DVI file only names: the widths and outlines of its fonts.
//!
//! They come from an installed TeX. Without one, or where it has no outlines
//! (many fonts exist only as programs for Metafont), the closest installed
//! font stands in, a character at a time where the widths are known.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use apochromatic_fonts::{Face, Glyph, Style};
use apochromatic_office::pdf::CodedFont;

use super::encodings::Encoding;

/// Folders and files looked at below one TeX, and the largest file read.
const MAX_ENTRIES: usize = 400_000;
const MAX_DEPTH: usize = 6;
const MAX_FILE: u64 = 4 << 20;

/// How a font looks, by its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Serif,
    Mono,
    Sans,
}

/// The widths of 256 characters, as shares of the size.
type Widths = Vec<f32>;

pub(super) enum Shape {
    /// The outlines the file was made with, or the same design with more
    /// characters.
    Outlines(Arc<CodedFont>),
    /// An installed font, by what the codes stand for.
    Installed {
        encoding: Encoding,
        look: Look,
        style: Style,
        widths: Option<Widths>,
    },
    /// Codes of two bytes, from JIS X 0208 or Unicode.
    Japanese(Japanese),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Japanese {
    pub unicode: bool,
    pub gothic: bool,
    /// Drawn upright in text that runs down.
    pub down: bool,
    /// The width of a character as a share of the font size, and whether
    /// signs such as brackets take half of it.
    pub em: f32,
    pub half_signs: bool,
}

pub(super) struct TexFont {
    pub shape: Shape,
    /// Not drawn with the outlines the file names.
    pub replaced: bool,
}

/// The family a name such as `cmbx10` or `ecrm1000` belongs to, the style
/// between, and the size in points.
struct Name<'a> {
    family: &'a str,
    style: &'a str,
    size: u32,
}

fn parse(name: &str) -> Name<'_> {
    let digits = name.bytes().rev().take_while(u8::is_ascii_digit).count();
    let (stem, digits) = name.split_at(name.len() - digits);
    let size = digits.parse::<u32>().unwrap_or(10);
    let (family, style) = match stem.get(..2) {
        Some(family @ ("cm" | "cs" | "ec" | "tc" | "la" | "lb" | "lc" | "rx" | "wn")) => {
            (family, &stem[2..])
        }
        _ => ("", stem),
    };
    Name {
        family,
        style,
        // Fonts for LaTeX give their size in hundredths.
        size: if digits.len() == 4 { size / 100 } else { size },
    }
}

impl Name<'_> {
    fn look(&self) -> (Look, Style) {
        let style = self.style;
        let look = if style.contains("tt") || style.contains("tex") {
            Look::Mono
        } else if style.starts_with("ss") || matches!(style, "si" | "sx" | "so" | "logo") {
            Look::Sans
        } else {
            Look::Serif
        };
        let bold = style.contains("bx") || style.starts_with('b') || style == "sx";
        let italic = ["ti", "sl", "mi", "bi", "si", "so", "st", "it"]
            .iter()
            .any(|part| style.contains(part));
        (look, Style { bold, italic })
    }

    fn encoding(&self) -> Encoding {
        let mono = self.look().0 == Look::Mono;
        match self.family {
            "cm" if self.style.starts_with("mi") => Encoding::MathLetters,
            "cm" if matches!(self.style, "sy" | "bsy") => Encoding::MathSymbols,
            "cm" if self.style == "ex" => Encoding::MathParts,
            "cm" if mono => Encoding::Typewriter,
            "cm" => Encoding::Text,
            "cs" if mono => Encoding::CzechTypewriter,
            "cs" => Encoding::Czech,
            "ec" => Encoding::Latin,
            "tc" => Encoding::Symbols,
            "la" => Encoding::T2A,
            "lb" => Encoding::T2B,
            "lc" => Encoding::T2C,
            "" if self.style.ends_with("8t") || self.style.ends_with('t') && self.size == 8 => {
                Encoding::Latin
            }
            _ => Encoding::Unknown,
        }
    }

    /// The file of Latin Modern, which redraws Computer Modern with the
    /// letters of all Latin scripts, and its list of glyphs for this family.
    fn latin_modern(&self) -> Option<(&'static str, &'static str)> {
        let (look, _) = self.look();
        let encoding = match (self.family, look) {
            ("ec", _) => "lm-ec",
            ("tc", _) => "lm-ts1",
            ("cs", Look::Mono) => "lm-cstt",
            ("cs", _) => "lm-cs",
            _ => return None,
        };
        let file = match self.style {
            "rm" | "r" => "lmr",
            "bx" => "lmbx",
            "ti" => "lmri",
            "sl" => "lmro",
            "bi" | "bxti" => "lmbxi",
            "bl" | "bxsl" => "lmbxo",
            "cc" | "csc" => "lmcsc",
            "tt" => "lmtt",
            "it" => "lmtti",
            "st" | "sltt" => "lmtto",
            "ss" => "lmss",
            "si" | "ssi" => "lmsso",
            "sx" | "ssbx" => "lmssbx",
            _ => return None,
        };
        Some((file, encoding))
    }
}

/// Japanese fonts of pTeX and upTeX.
fn japanese(name: &str) -> Option<Japanese> {
    let raw = matches!(
        name,
        "rml" | "rmlv" | "gbm" | "gbmv" | "uprml-h" | "upgbm-h"
    );
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let known = matches!(
        stem,
        "min"
            | "goth"
            | "tmin"
            | "tgoth"
            | "jis"
            | "jisg"
            | "nmin"
            | "ngoth"
            | "umin"
            | "upjisr-h"
            | "upjisg-h"
            | "upjisr-v"
            | "upjisg-v"
    );
    (raw || known).then(|| Japanese {
        unicode: stem.starts_with("up") || stem.starts_with("umin"),
        gothic: name.contains("got") || name.contains("gb") || name.contains("jisg"),
        down: name.starts_with('t') || name.ends_with('v'),
        em: if raw { 1.0 } else { 0.962_216 },
        half_signs: !raw,
    })
}

pub(super) fn load(name: &str) -> TexFont {
    if let Some(japanese) = japanese(name) {
        return TexFont {
            shape: Shape::Japanese(japanese),
            replaced: true,
        };
    }
    let parsed = parse(name);
    let encoding = parsed.encoding();
    let tex = Tex::installed();
    let widths = tex.read(name, "tfm").and_then(|bytes| tfm_widths(&bytes));
    if let Some(widths) = &widths {
        if let Some(program) = tex.read(name, "pfb").and_then(|bytes| type1(&bytes)) {
            return TexFont {
                shape: Shape::Outlines(coded(program, widths, encoding, None)),
                replaced: false,
            };
        }
        if let Some((file, list)) = parsed.latin_modern()
            && let Some(program) = [parsed.size, 10]
                .iter()
                .find_map(|size| tex.read(&format!("{file}{size}"), "pfb"))
                .and_then(|bytes| type1(&bytes))
            && let Some(glyphs) = tex.read(list, "enc").and_then(|bytes| glyph_names(&bytes))
        {
            return TexFont {
                shape: Shape::Outlines(coded(program, widths, encoding, Some(glyphs))),
                replaced: true,
            };
        }
    }
    let (look, style) = parsed.look();
    // Courier is wider than the typewriter fonts of TeX, where every
    // character is as wide as this.
    let widths = widths.or_else(|| (look == Look::Mono).then(|| vec![0.525; 256]));
    TexFont {
        shape: Shape::Installed {
            encoding,
            look,
            style,
            widths,
        },
        replaced: true,
    }
}

fn coded(
    program: [Vec<u8>; 3],
    widths: &Widths,
    encoding: Encoding,
    glyphs: Option<Vec<String>>,
) -> Arc<CodedFont> {
    let text = |code| match encoding.character(code) {
        // Ligatures are found as the letters they join.
        Some('ﬀ') => "ff".into(),
        Some('ﬁ') => "fi".into(),
        Some('ﬂ') => "fl".into(),
        Some('ﬃ') => "ffi".into(),
        Some('ﬄ') => "ffl".into(),
        Some(found) => found.to_string(),
        None => String::new(),
    };
    Arc::new(CodedFont {
        program,
        widths: widths.clone(),
        text: (0..=255).map(text).collect(),
        glyphs,
    })
}

/// The installed font closest to a look, and its glyph for a character.
pub(super) fn installed(look: Look, style: Style, character: char) -> Option<(Arc<Face>, Glyph)> {
    let book = crate::fonts::book();
    let families: &[&str] = match look {
        Look::Serif => &["Latin Modern Roman", "CMU Serif", "Times New Roman"],
        Look::Mono => &["Latin Modern Mono", "CMU Typewriter Text", "Courier New"],
        Look::Sans => &["Latin Modern Sans", "CMU Sans Serif", "Arial"],
    };
    let face = families
        .iter()
        .find_map(|family| book.find(family, style))
        .unwrap_or_else(|| book.closest(families[2], style));
    let face = if face.has(character) {
        face
    } else {
        book.with_character(character, &face)?
    };
    let glyph = *face
        .shape(character.encode_utf8(&mut [0; 4]), false)
        .first()?;
    Some((face, glyph))
}

pub(super) fn installed_japanese(gothic: bool, character: char) -> Option<(Arc<Face>, Glyph)> {
    let book = crate::fonts::book();
    let (families, look): (&[&str], _) = if gothic {
        (
            &[
                "Noto Sans CJK JP",
                "Yu Gothic",
                "MS Gothic",
                "Hiragino Sans",
            ],
            Look::Sans,
        )
    } else {
        let families = &[
            "Noto Serif CJK JP",
            "Yu Mincho",
            "MS Mincho",
            "Hiragino Mincho ProN",
        ];
        (families, Look::Serif)
    };
    let face = families
        .iter()
        .find_map(|family| book.find(family, Style::default()))
        .or_else(|| Some(installed(look, Style::default(), 'あ')?.0))?;
    let face = if face.has(character) {
        face
    } else {
        book.with_character(character, &face)?
    };
    let glyph = *face
        .shape(character.encode_utf8(&mut [0; 4]), false)
        .first()?;
    Some((face, glyph))
}

/// The files of the TeX distributions on this computer, by name.
#[derive(Default)]
struct Tex {
    files: HashMap<String, PathBuf>,
}

impl Tex {
    fn installed() -> &'static Self {
        static TEX: OnceLock<Tex> = OnceLock::new();
        TEX.get_or_init(|| {
            let mut tex = Self::default();
            for root in roots() {
                tex.add(&root);
            }
            tex
        })
    }

    /// `name` comes from the file being shown: it is only looked up, never
    /// made part of a path.
    fn read(&self, name: &str, extension: &str) -> Option<Vec<u8>> {
        let path = self.files.get(&format!("{name}.{extension}"))?;
        let small = std::fs::metadata(path).ok()?.len() <= MAX_FILE;
        small.then(|| std::fs::read(path).ok()).flatten()
    }

    fn add(&mut self, root: &Path) {
        // TeX Live lists its files; a walk through them takes seconds.
        if let Ok(list) = std::fs::read_to_string(root.join("ls-R")) {
            let mut folder = None;
            for line in list.lines().take(MAX_ENTRIES) {
                if let Some(path) = line.strip_suffix(':') {
                    let path = path.trim_start_matches("./");
                    folder = wanted(path).then(|| root.join(path));
                } else if let Some(folder) = &folder {
                    self.insert(folder, line);
                }
            }
            return;
        }
        let mut left = MAX_ENTRIES;
        for part in ["tfm", "type1", "enc"] {
            self.walk(&root.join("fonts").join(part), MAX_DEPTH, &mut left);
        }
    }

    fn walk(&mut self, folder: &Path, depth: usize, left: &mut usize) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            if *left == 0 {
                return;
            }
            *left -= 1;
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if depth > 0 {
                    self.walk(&entry.path(), depth - 1, left);
                }
            } else {
                self.insert(folder, &entry.file_name().to_string_lossy());
            }
        }
    }

    fn insert(&mut self, folder: &Path, name: &str) {
        if [".tfm", ".pfb", ".enc"]
            .iter()
            .any(|end| name.ends_with(end))
            && !self.files.contains_key(name)
        {
            self.files.insert(name.to_owned(), folder.join(name));
        }
    }
}

fn wanted(folder: &str) -> bool {
    ["fonts/tfm", "fonts/type1", "fonts/enc"]
        .iter()
        .any(|part| folder.starts_with(part))
}

/// Where TeX distributions keep their fonts: above the programs on the path,
/// and in their usual places, since a program started from the desktop may
/// have a shorter path.
fn roots() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut add = |folder: PathBuf| {
        for root in [folder.clone(), folder.join("texmf-dist")] {
            if root.join("fonts").join("tfm").is_dir() && !found.contains(&root) {
                found.push(root);
            }
        }
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    for folder in std::env::split_paths(&path) {
        if ["dvips", "dvips.exe"]
            .iter()
            .any(|name| folder.join(name).is_file())
        {
            // Links lead from /usr/bin into the distribution.
            let real = std::fs::canonicalize(folder.join("dvips")).unwrap_or_default();
            for ancestor in folder.ancestors().skip(1).take(4) {
                add(ancestor.to_owned());
            }
            for ancestor in real.ancestors().skip(1).take(5) {
                add(ancestor.to_owned());
            }
        }
    }
    for folder in [
        "/usr/share/texmf-dist",
        "/usr/share/texlive",
        "/usr/share/texmf",
        "/Library/TeX/Root",
        "C:/Program Files/MiKTeX",
    ] {
        add(PathBuf::from(folder));
    }
    for (variable, folder) in [
        ("LOCALAPPDATA", "Programs/MiKTeX"),
        ("APPDATA", "MiKTeX"),
        ("HOME", "texmf"),
        ("HOME", "Library/texmf"),
    ] {
        if let Some(base) = std::env::var_os(variable) {
            add(PathBuf::from(base).join(folder));
        }
    }
    // One folder for each year; the newest first.
    for all in ["C:/texlive", "/usr/local/texlive"] {
        let years = std::fs::read_dir(all).into_iter().flatten().flatten();
        let mut years: Vec<PathBuf> = years.map(|year| year.path()).collect();
        years.sort();
        years.into_iter().rev().for_each(&mut add);
    }
    found
}

/// The widths in a TeX font metric file.
fn tfm_widths(bytes: &[u8]) -> Option<Widths> {
    let half = |at: usize| {
        Some(usize::from(u16::from_be_bytes([
            *bytes.get(at)?,
            *bytes.get(at + 1)?,
        ])))
    };
    let (header, first, last, count) = (half(2)?, half(4)?, half(6)?, half(8)?);
    if last > 255 || first > last + 1 {
        return None;
    }
    let characters = 24 + header * 4;
    let table = characters + (last + 1 - first) * 4;
    let mut widths = vec![0.0; 256];
    for (code, slot) in widths.iter_mut().enumerate().take(last + 1).skip(first) {
        let index = usize::from(*bytes.get(characters + (code - first) * 4)?);
        if index >= count {
            return None;
        }
        let word = bytes.get(table + index * 4..table + index * 4 + 4)?;
        let width = i32::from_be_bytes(word.try_into().ok()?);
        *slot = width as f32 / (1 << 20) as f32;
    }
    Some(widths)
}

/// The three parts of a Type 1 font in a `.pfb` file.
fn type1(bytes: &[u8]) -> Option<[Vec<u8>; 3]> {
    let mut parts: [Vec<u8>; 3] = Default::default();
    let mut rest = bytes;
    while let [0x80, kind @ 1..=2, a, b, c, d, data @ ..] = rest {
        let length = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        let data = data.get(..length)?;
        let part = match (kind, parts[1].is_empty()) {
            (2, _) => 1,
            (_, true) => 0,
            _ => 2,
        };
        parts[part].extend_from_slice(data);
        rest = &rest[6 + length..];
    }
    (!parts[1].is_empty()).then_some(parts)
}

/// The 256 names in an encoding file of dvips.
fn glyph_names(bytes: &[u8]) -> Option<Vec<String>> {
    let text = String::from_utf8_lossy(bytes);
    let text: String = text
        .lines()
        .map(|line| line.split('%').next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ");
    let list = &text[text.find('[')? + 1..];
    let names: Vec<String> = list[..list.find(']')?]
        .split('/')
        .skip(1)
        .map(|name| name.trim().to_owned())
        .collect();
    (names.len() == 256).then_some(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_what_a_font_is() {
        let of = |name: &str| {
            let parsed = parse(name);
            (
                parsed.encoding(),
                parsed.look().0,
                parsed.look().1,
                parsed.size,
            )
        };
        let plain = Style::default();
        let bold = Style {
            bold: true,
            italic: false,
        };
        let italic = Style {
            bold: false,
            italic: true,
        };
        assert_eq!(of("cmr10"), (Encoding::Text, Look::Serif, plain, 10));
        assert_eq!(of("cmmi7"), (Encoding::MathLetters, Look::Serif, italic, 7));
        assert_eq!(of("cmbsy8").0, Encoding::MathSymbols);
        assert_eq!(of("cmtex10").1, Look::Mono);
        assert_eq!(of("ecbx1200"), (Encoding::Latin, Look::Serif, bold, 12));
        assert_eq!(of("csti10"), (Encoding::Czech, Look::Serif, italic, 10));
        assert_eq!(of("latt1000"), (Encoding::T2A, Look::Mono, plain, 10));
        assert!(japanese("tmin10").unwrap().down);
        assert!(japanese("minion").is_none());
    }

    #[test]
    fn damaged_metrics_do_not_panic() {
        // Two characters, A half and B a whole em wide.
        let mut tfm = Vec::new();
        for half in [17u16, 2, 65, 66, 3, 1, 1, 1, 0, 0, 0, 0] {
            tfm.extend_from_slice(&half.to_be_bytes());
        }
        tfm.extend_from_slice(&[0; 8]);
        tfm.extend_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0]);
        for width in [0i32, 1 << 19, 1 << 20] {
            tfm.extend_from_slice(&width.to_be_bytes());
        }
        let widths = tfm_widths(&tfm).unwrap();
        assert_eq!((widths[65], widths[66], widths[67]), (0.5, 1.0, 0.0));
        for at in 0..tfm.len() {
            let _ = tfm_widths(&tfm[..at]);
            let mut flipped = tfm.clone();
            flipped[at] ^= 0xFF;
            let _ = tfm_widths(&flipped);
            let _ = type1(&flipped);
        }
        assert!(type1(&[0x80, 1, 255, 255, 255, 255, 1]).is_none());
    }
}
