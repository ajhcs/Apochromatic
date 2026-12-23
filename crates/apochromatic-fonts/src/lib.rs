//! The fonts on this computer, found by name without opening them all.
//!
//! Reading every installed font takes seconds, so the names are kept in an
//! index file and read again only when a font folder changes. Font files are
//! memory mapped, so a face costs the pages its glyphs are on.

pub mod eot;
mod index;
mod info;
mod mtx;
mod names;
mod subset;
mod subst;

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use rustybuzz::ttf_parser::{GlyphId, cmap::Subtable};

use crate::index::{Index, font_roots};
use crate::info::{Entry, has_symbol_cmap, kind_of};
use crate::names::{Wanted, clean_family, normalize, parse_pdf_name, split_trailing_style};
pub use crate::subst::{Kind, Script};
use crate::subst::{guess_kind, metric_twins, near, preferred, script_of, stand_ins};

const BUNDLED_REGULAR: &[u8] =
    include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlex.ttf");
const BUNDLED_BOLD: &[u8] =
    include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlexBold.ttf");

/// Every installed font by family name. Shared between threads.
pub struct FontBook {
    cache: Option<PathBuf>,
    roots: Vec<PathBuf>,
    index: OnceLock<Index>,
    faces: Mutex<HashMap<(u32, Want), Loaded>>,
    characters: Mutex<HashMap<CharacterKey, Option<u32>>>,
    bundled: Mutex<HashMap<(bool, bool), Arc<Face>>>,
}

/// A face as loaded, or known not to load.
type Loaded = Option<Arc<Face>>;

/// A character, the script it is looked up in, the style and serif or not.
type CharacterKey = (char, Script, Want, bool);

/// How a face was asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
}

/// A weight on the usual 100 to 900 scale and a slant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Want {
    weight: u16,
    italic: bool,
}

impl Want {
    fn new(style: Style) -> Want {
        Want {
            weight: if style.bold { 700 } else { 400 },
            italic: style.italic,
        }
    }

    /// The style with what a name such as "Light Italic" adds.
    fn with(self, wanted: Wanted) -> Want {
        Want {
            weight: wanted.weight.unwrap_or(self.weight),
            italic: self.italic || wanted.italic,
        }
    }

    fn bold(self) -> bool {
        self.weight >= 600
    }
}

/// Where a face's bytes are.
enum Source {
    /// Mapped from a file or built in, for as long as the process runs.
    Fixed(&'static [u8]),
    /// From a document.
    Owned(Arc<[u8]>),
}

impl Source {
    fn bytes(&self) -> &[u8] {
        match self {
            Source::Fixed(bytes) => bytes,
            Source::Owned(bytes) => bytes,
        }
    }
}

/// One face, ready to measure, shape and embed.
pub struct Face {
    /// Different for every face loaded in this process.
    pub id: u64,
    /// The family it was found under, such as "Segoe UI".
    pub family: String,
    /// The name of this one face, such as "SegoeUI-Bold".
    pub postscript: String,
    /// Line metrics as shares of the font size. `descent` is positive.
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    pub units_per_em: u16,
    /// Bold or italic was asked for and the face has none: draw it heavier,
    /// or slanted.
    pub fake_bold: bool,
    pub fake_italic: bool,
    /// Characters sit at U+F000 and up, as in Wingdings.
    pub symbol: bool,
    kind: Kind,
    want: Want,
    index: u32,
    source: Source,
    /// Parsed once for fixed bytes. Faces from documents are parsed on use,
    /// so that they can be freed with the document.
    shaper: Option<rustybuzz::Face<'static>>,
}

/// A shaped glyph. Lengths are shares of the font size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub id: u16,
    /// Byte offset in the shaped text of the first character it draws.
    pub cluster: u32,
    pub advance: f32,
    /// Offset of the glyph from its pen position. `y` is up.
    pub x: f32,
    pub y: f32,
}

/// One step of a glyph's outline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stroke {
    Move([f32; 2]),
    Line([f32; 2]),
    /// Two control points, then the end.
    Curve([f32; 2], [f32; 2], [f32; 2]),
    Close,
}

struct Pen {
    em: f32,
    at: [f32; 2],
    strokes: Vec<Stroke>,
}

impl Pen {
    fn point(&self, x: f32, y: f32) -> [f32; 2] {
        [x * self.em, y * self.em]
    }
}

impl rustybuzz::ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.strokes.push(Stroke::Move(self.at));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.strokes.push(Stroke::Line(self.at));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (from, control, end) = (self.at, self.point(x1, y1), self.point(x, y));
        let toward = |near: [f32; 2]| {
            [0, 1].map(|axis| near[axis] + (control[axis] - near[axis]) * 2.0 / 3.0)
        };
        self.strokes
            .push(Stroke::Curve(toward(from), toward(end), end));
        self.at = end;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (first, second) = (self.point(x1, y1), self.point(x2, y2));
        self.at = self.point(x, y);
        self.strokes.push(Stroke::Curve(first, second, self.at));
    }

    fn close(&mut self) {
        self.strokes.push(Stroke::Close);
    }
}

/// How a subset goes into a PDF.
pub enum Subset {
    /// TrueType outlines, for /FontFile2.
    TrueType(Vec<u8>),
    /// A bare CFF table, for /FontFile3 with /CIDFontType0C.
    Cff(Vec<u8>),
}

/// The font files mapped so far, by path. They stay mapped for the rest of
/// the run, as faces borrow from them, and serve the next book too.
static FILES: Mutex<BTreeMap<PathBuf, Option<&'static [u8]>>> = Mutex::new(BTreeMap::new());

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Maps a font file for reading.
#[allow(unsafe_code)]
pub(crate) fn map_file(path: &Path) -> io::Result<memmap2::Mmap> {
    let file = File::open(path)?;
    // SAFETY: the map is read only and the bytes are parsed with bounds
    // checks. A font file changed or cut short by another program while
    // mapped can make a read fault, which is the same risk every viewer that
    // maps files takes; installed fonts are not written in place.
    unsafe { memmap2::Mmap::map(&file) }
}

impl FontBook {
    /// The system's fonts. Returns at once; the index is read, or built, by
    /// the first lookup. `cache` is the index file, `None` to not keep one.
    pub fn system(cache: Option<&Path>) -> Arc<Self> {
        Arc::new(Self::with_roots(cache, font_roots()))
    }

    pub(crate) fn with_roots(cache: Option<&Path>, roots: Vec<PathBuf>) -> Self {
        FontBook {
            cache: cache.map(Path::to_path_buf),
            roots,
            index: OnceLock::new(),
            faces: Mutex::default(),
            characters: Mutex::default(),
            bundled: Mutex::default(),
        }
    }

    /// Reads the index now rather than at the first lookup, so that it can
    /// be done off the thread that waits for a window. Returns how many
    /// faces are installed.
    pub fn warm(&self) -> usize {
        self.index().entries.len()
    }

    /// Has the index file ready for the first lookup, without keeping the
    /// index in memory: reads the fonts only if the file is missing or no
    /// longer matches the folders.
    pub fn save_ahead(&self) {
        if let Some(cache) = &self.cache
            && self.index.get().is_none()
            && !Index::is_saved(cache, &self.roots)
        {
            Index::load_or_build(Some(cache), &self.roots);
        }
    }

    fn index(&self) -> &Index {
        self.index
            .get_or_init(|| Index::load_or_build(self.cache.as_deref(), &self.roots))
    }

    /// Exactly this family, by any of its names in any case; `None` when it
    /// is not installed.
    pub fn find(&self, family: &str, style: Style) -> Option<Arc<Face>> {
        self.find_wanted(clean_family(family), Want::new(style))
    }

    /// A font as a PDF or PostScript names it: "ABCDEF+Calibri-Bold",
    /// "ArialMT", "TimesNewRomanPS-BoldMT", "Arial,Italic". `style` adds to
    /// what the name says.
    pub fn find_pdf_name(&self, name: &str, style: Style) -> Option<Arc<Face>> {
        let name = parse_pdf_name(name);
        let want = Want::new(style);
        self.find_exact(name.whole, want)
            .or_else(|| self.find_wanted(name.family, want.with(name.wanted)))
    }

    /// This family, or the closest there is: a font with the same metrics,
    /// one of the same kind, then any at all.
    pub fn closest(&self, family: &str, style: Style) -> Arc<Face> {
        self.closest_wanted(clean_family(family), Want::new(style))
    }

    /// The same for a name that is a family or, as in Apple's files, the
    /// PostScript name of a face, such as "HelveticaNeue-Light".
    pub fn closest_named(&self, name: &str, style: Style) -> Arc<Face> {
        let found = self
            .find(name, style)
            .or_else(|| self.find_pdf_name(name, style));
        found.unwrap_or_else(|| {
            let parsed = parse_pdf_name(name);
            self.closest_wanted(parsed.family, Want::new(style).with(parsed.wanted))
        })
    }

    fn closest_wanted(&self, name: &str, want: Want) -> Arc<Face> {
        if let Some(face) = self.find_wanted(name, want) {
            return face;
        }
        let (base, wanted) = split_trailing_style(name);
        let want = want.with(wanted);
        let index = self.index();
        let twins = metric_twins(base);
        let found = twins
            .iter()
            .chain(near(base))
            .find_map(|name| self.find_exact(name, want));
        if let Some(face) = found {
            return face;
        }
        let kind = guess_kind(base);
        let found = stand_ins(kind)
            .iter()
            .find_map(|stand_in| self.find_exact(stand_in, want));
        if let Some(face) = found {
            return face;
        }
        let nearest = [kind, Kind::Sans, Kind::Serif, Kind::Other, Kind::Mono]
            .into_iter()
            .find_map(|kind| index.first_of(kind));
        let found = nearest.or_else(|| (!index.entries.is_empty()).then_some(0));
        found
            .and_then(|at| self.load(at, want))
            .unwrap_or_else(|| self.bundled(want))
    }

    /// A face that has `character`, in the style of `like`.
    pub fn with_character(&self, character: char, like: &Face) -> Option<Arc<Face>> {
        let serif = like.kind == Kind::Serif;
        self.covering(script_of(character), character, like.want_style(), serif)
    }

    /// A face for text in `script` that has `sample`, a character of the
    /// script that fonts for it commonly have. For fallback by script,
    /// where there is no face to take the style from.
    pub fn covering(
        &self,
        script: Script,
        sample: char,
        style: Style,
        serif: bool,
    ) -> Option<Arc<Face>> {
        if sample.is_control() {
            return None;
        }
        let want = Want::new(style);
        let key = (sample, script, want, serif);
        let known = locked(&self.characters).get(&key).copied();
        let at = match known {
            Some(answer) => answer,
            None => {
                let answer = self.search_character(script, sample, want, serif);
                locked(&self.characters).insert(key, answer);
                answer
            }
        };
        self.load(at?, want)
    }

    fn search_character(
        &self,
        script: Script,
        character: char,
        want: Want,
        serif: bool,
    ) -> Option<u32> {
        let index = self.index();
        let wanted_names = preferred(script, serif);
        for name in &wanted_names {
            let key = normalize(name);
            let covering: Vec<u32> = index
                .with_key(&key)
                .into_iter()
                .filter(|&at| self.covers(at, character))
                .collect();
            if let Some(at) = pick(index, &covering, want) {
                return Some(at);
            }
        }
        let private = (0xE000..=0xF8FF).contains(&(character as u32));
        let first = (0..index.entries.len() as u32).find(|&at| {
            let entry = &index.entries[at as usize];
            (private || !entry.symbol) && self.covers(at, character)
        })?;
        let family = normalize(&index.entries[first as usize].family);
        let siblings: Vec<u32> = index
            .with_key(&family)
            .into_iter()
            .filter(|&at| self.covers(at, character))
            .collect();
        pick(index, &siblings, want).or(Some(first))
    }

    /// Whether the face has the character, without making a `Face` of it.
    fn covers(&self, at: u32, character: char) -> bool {
        let Some(entry) = self.index().entries.get(at as usize) else {
            return false;
        };
        if !entry.may_cover(character) {
            return false;
        }
        let Some(data) = self.file(&entry.path) else {
            return false;
        };
        rustybuzz::ttf_parser::Face::parse(data, entry.index)
            .is_ok_and(|face| glyph_for(&face, character, entry.symbol).is_some())
    }

    fn find_wanted(&self, name: &str, want: Want) -> Option<Arc<Face>> {
        self.find_exact(name, want).or_else(|| {
            let (base, wanted) = split_trailing_style(name);
            (base.len() < name.len())
                .then(|| self.find_exact(base, want.with(wanted)))
                .flatten()
        })
    }

    /// The name as a family, full or PostScript name, without guessing.
    fn find_exact(&self, name: &str, want: Want) -> Option<Arc<Face>> {
        let key = normalize(name);
        let index = self.index();
        let at =
            pick(index, &index.with_key(&key), want).or_else(|| index.with_postscript(&key))?;
        self.load(at, want)
    }

    fn file(&self, path: &Path) -> Option<&'static [u8]> {
        let mut files = locked(&FILES);
        if let Some(known) = files.get(path) {
            return *known;
        }
        // Kept mapped for the rest of the run: there are only as many as
        // installed fonts, and a face borrows from the bytes.
        let bytes: Option<&'static [u8]> = match map_file(path) {
            Ok(map) => {
                let map: &'static memmap2::Mmap = Box::leak(Box::new(map));
                Some(&map[..])
            }
            Err(_) => std::fs::read(path)
                .ok()
                .map(|bytes| &*Box::leak(bytes.into_boxed_slice())),
        };
        files.insert(path.to_path_buf(), bytes);
        bytes
    }

    fn load(&self, at: u32, want: Want) -> Option<Arc<Face>> {
        if let Some(known) = locked(&self.faces).get(&(at, want)) {
            return known.clone();
        }
        let entry = self.index().entries.get(at as usize)?;
        let face = self
            .file(&entry.path)
            .and_then(|bytes| Face::from_entry(entry, bytes, want));
        locked(&self.faces).insert((at, want), face.clone());
        face
    }

    /// Roboto Flex, which is in the program, for when nothing else is.
    fn bundled(&self, want: Want) -> Arc<Face> {
        let key = (want.bold(), want.italic);
        let mut bundled = locked(&self.bundled);
        bundled
            .entry(key)
            .or_insert_with(|| {
                let bytes = if want.bold() {
                    BUNDLED_BOLD
                } else {
                    BUNDLED_REGULAR
                };
                let face = Face::build("Roboto Flex", Source::Fixed(bytes), 0, want, None);
                Arc::new(face.expect("the font in the program is valid"))
            })
            .clone()
    }
}

/// The face that suits `want` best, the exact weight and slant first.
fn pick(index: &Index, candidates: &[u32], want: Want) -> Option<u32> {
    candidates.iter().copied().min_by_key(|&at| {
        let entry = &index.entries[at as usize];
        (
            entry.italic != want.italic,
            entry.weight.abs_diff(want.weight),
            entry.postscript.len(),
        )
    })
}

/// Glyph for a character; the symbol area is tried first in symbol fonts.
fn glyph_for(face: &rustybuzz::ttf_parser::Face<'_>, character: char, symbol: bool) -> Option<u16> {
    let code = character as u32;
    // Wingdings and the like are keyed at U+F020 and up in some fonts and at
    // U+0020 in others; text may use either spelling.
    let low = match code {
        0x20..=0xFF | 0xF020..=0xF0FF if symbol => Some(code & 0xFF),
        _ => None,
    };
    if let Some(low) = low {
        let found = symbol_subtable(face, 0xF000 + low).or_else(|| symbol_subtable(face, low));
        if found.is_some() {
            return found;
        }
    }
    face.glyph_index(character)
        .map(|id| id.0)
        .filter(|&id| id != 0)
}

fn symbol_subtable(face: &rustybuzz::ttf_parser::Face<'_>, code: u32) -> Option<u16> {
    let cmap = face.tables().cmap?;
    cmap.subtables
        .into_iter()
        .filter(|table: &Subtable<'_>| table.encoding_id == 0 && !table.is_unicode())
        .find_map(|table| table.glyph_index(code))
        .map(|id| id.0)
        .filter(|&id| id != 0)
}

/// Line metrics the way PowerPoint takes them: the Windows ascent and
/// descent, or the horizontal header's when those are not believable.
fn metrics(face: &rustybuzz::ttf_parser::Face<'_>) -> (f32, f32, f32) {
    let em = f32::from(face.units_per_em().max(1));
    let header = (
        f32::from(face.ascender()),
        -f32::from(face.descender()),
        f32::from(face.line_gap()),
    );
    let believable = |(ascent, descent): (f32, f32)| {
        ascent > 0.0 && descent >= 0.0 && (0.5 * em..=3.0 * em).contains(&(ascent + descent))
    };
    let windows = face.tables().os2.map(|os2| {
        (
            f32::from(os2.windows_ascender()),
            -f32::from(os2.windows_descender()),
        )
    });
    let (ascent, descent) = match windows {
        Some(pair) if believable(pair) => pair,
        _ if believable((header.0, header.1)) => (header.0, header.1),
        _ => (0.8 * em, 0.2 * em),
    };
    let header_total = if believable((header.0, header.1)) {
        header.0 + header.1 + header.2.max(0.0)
    } else {
        0.0
    };
    let gap = (header_total - ascent - descent).max(0.0);
    (ascent / em, descent / em, gap / em)
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl Face {
    fn from_entry(entry: &Entry, bytes: &'static [u8], want: Want) -> Option<Arc<Face>> {
        let source = Source::Fixed(bytes);
        let face = Face::build(&entry.family, source, entry.index, want, Some(entry.kind))?;
        Some(Arc::new(face))
    }

    /// `kind` is taken from the font itself when not given.
    fn build(
        family: &str,
        source: Source,
        index: u32,
        want: Want,
        kind: Option<Kind>,
    ) -> Option<Face> {
        let parsed = rustybuzz::ttf_parser::Face::parse(source.bytes(), index).ok()?;
        if parsed.number_of_glyphs() == 0 || parsed.units_per_em() == 0 {
            return None;
        }
        let (ascent, descent, line_gap) = metrics(&parsed);
        let symbol = has_symbol_cmap(&parsed);
        let kind = kind.unwrap_or_else(|| kind_of(&parsed, family, symbol));
        let weight = parsed.weight().to_number();
        let italic = parsed.is_italic() || parsed.is_oblique();
        let units_per_em = parsed.units_per_em();
        let postscript = info::postscript_name(&parsed);
        let shaper = match &source {
            Source::Fixed(bytes) => Some(rustybuzz::Face::from_slice(bytes, index)?),
            Source::Owned(_) => None,
        };
        Some(Face {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            family: family.to_string(),
            postscript,
            ascent,
            descent,
            line_gap,
            units_per_em,
            fake_bold: want.bold() && weight < 600,
            fake_italic: want.italic && !italic,
            symbol,
            kind,
            want,
            index,
            source,
            shaper,
        })
    }

    /// A font that came inside a document.
    pub fn from_bytes(family: &str, bytes: Vec<u8>, style: Style) -> Option<Arc<Face>> {
        let source = Source::Owned(bytes.into());
        Face::build(family, source, 0, Want::new(style), None).map(Arc::new)
    }

    fn with_parsed<R>(&self, work: impl FnOnce(&rustybuzz::Face<'_>) -> R) -> Option<R> {
        match (&self.source, &self.shaper) {
            (Source::Fixed(_), Some(shaper)) => Some(work(shaper)),
            _ => {
                let parsed = rustybuzz::Face::from_slice(self.source.bytes(), self.index)?;
                Some(work(&parsed))
            }
        }
    }

    fn want_style(&self) -> Style {
        Style {
            bold: self.want.bold(),
            italic: self.want.italic,
        }
    }

    /// The font file this face is in, and its place in the file when that
    /// is a collection.
    pub fn data(&self) -> (&[u8], u32) {
        (self.source.bytes(), self.index)
    }

    /// The file of an installed font, which stays mapped for as long as the
    /// process runs. `None` for a font from a document.
    pub fn installed_data(&self) -> Option<&'static [u8]> {
        match self.source {
            Source::Fixed(bytes) => Some(bytes),
            Source::Owned(_) => None,
        }
    }

    /// What this face looks like, roughly.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The glyph for `character`, if the face has one.
    pub fn glyph(&self, character: char) -> Option<u16> {
        self.with_parsed(|face| glyph_for(face, character, self.symbol))
            .flatten()
    }

    /// How wide a glyph is by itself, as a share of the font size.
    pub fn advance(&self, glyph: u16) -> Option<f32> {
        let of = |face: &rustybuzz::ttf_parser::Face<'_>| face.glyph_hor_advance(GlyphId(glyph));
        // What shaping needs is dear to read, and this is asked for each glyph.
        let units = match (&self.source, &self.shaper) {
            (Source::Fixed(_), Some(shaper)) => of(shaper),
            _ => of(&rustybuzz::ttf_parser::Face::parse(self.source.bytes(), self.index).ok()?),
        }?;
        Some(f32::from(units) / f32::from(self.units_per_em.max(1)))
    }

    /// The outline of a glyph, for letters drawn as shapes. Lengths are shares
    /// of the font size and `y` is up. `None` for one that shows nothing.
    pub fn outline(&self, glyph: u16) -> Option<Vec<Stroke>> {
        let mut pen = Pen {
            em: 1.0 / f32::from(self.units_per_em.max(1)),
            at: [0.0; 2],
            strokes: Vec::new(),
        };
        self.with_parsed(|face| face.outline_glyph(GlyphId(glyph), &mut pen))??;
        Some(pen.strokes)
    }

    pub fn has(&self, character: char) -> bool {
        self.glyph(character).is_some()
    }

    /// `text` as glyphs in visual order, with kerning and ligatures.
    pub fn shape(&self, text: &str, right_to_left: bool) -> Vec<Glyph> {
        if text.is_empty() {
            return Vec::new();
        }
        self.with_parsed(|face| {
            if self.symbol {
                self.shape_symbol(face, text, right_to_left)
            } else {
                shape_with(face, text, right_to_left)
            }
        })
        .unwrap_or_default()
    }

    /// Like [`Face::shape`] without kerning or ligatures, which Word leaves
    /// off unless a document asks for them, so line breaks come out where
    /// Word's do.
    pub fn shape_plain(&self, text: &str, right_to_left: bool) -> Vec<Glyph> {
        if text.is_empty() {
            return Vec::new();
        }
        self.with_parsed(|face| {
            if self.symbol {
                self.shape_symbol(face, text, right_to_left)
            } else {
                shape_features(face, text, right_to_left, &plain_features())
            }
        })
        .unwrap_or_default()
    }

    /// Symbol fonts have no Unicode map to shape with: each character is
    /// one glyph.
    fn shape_symbol(&self, face: &rustybuzz::Face<'_>, text: &str, rtl: bool) -> Vec<Glyph> {
        let em = f32::from(self.units_per_em);
        let mut glyphs: Vec<Glyph> = text
            .char_indices()
            .map(|(at, character)| {
                let id = glyph_for(face, character, true).unwrap_or(0);
                let advance = face.glyph_hor_advance(GlyphId(id)).unwrap_or(0);
                Glyph {
                    id,
                    cluster: at as u32,
                    advance: f32::from(advance) / em,
                    x: 0.0,
                    y: 0.0,
                }
            })
            .collect();
        if rtl {
            glyphs.reverse();
        }
        glyphs
    }

    /// A font file with only `glyphs` (and what they are made of) drawn,
    /// keeping every glyph's number, for a PDF. Faces from collections come
    /// out as a file of their own. Variable fonts are cut at their default
    /// look. The bytes are empty when the font cannot be cut.
    pub fn subset(&self, glyphs: &[u16]) -> Subset {
        subset::subset(self.source.bytes(), self.index, glyphs)
    }
}

/// The features turned off by [`Face::shape_plain`].
fn plain_features() -> [rustybuzz::Feature; 3] {
    let off = |name: &[u8; 4]| {
        rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(name), 0, ..)
    };
    [off(b"kern"), off(b"liga"), off(b"clig")]
}

fn shape_with(face: &rustybuzz::Face<'_>, text: &str, right_to_left: bool) -> Vec<Glyph> {
    shape_features(face, text, right_to_left, &[])
}

fn shape_features(
    face: &rustybuzz::Face<'_>,
    text: &str,
    right_to_left: bool,
    features: &[rustybuzz::Feature],
) -> Vec<Glyph> {
    let mut buffer = rustybuzz::UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.set_direction(if right_to_left {
        rustybuzz::Direction::RightToLeft
    } else {
        rustybuzz::Direction::LeftToRight
    });
    buffer.guess_segment_properties();
    let shaped = rustybuzz::shape(face, features, buffer);
    let em = face.units_per_em().max(1) as f32;
    let mut glyphs: Vec<Glyph> = shaped
        .glyph_infos()
        .iter()
        .zip(shaped.glyph_positions())
        .map(|(info, position)| Glyph {
            id: u16::try_from(info.glyph_id).unwrap_or(0),
            cluster: info.cluster,
            advance: position.x_advance as f32 / em,
            x: position.x_offset as f32 / em,
            y: position.y_offset as f32 / em,
        })
        .collect();
    // With kerning off, rustybuzz 0.20 leaves text that runs from the right
    // the wrong way round for each `kern` table of the font.
    let ends = glyphs.first().zip(glyphs.last());
    if right_to_left && ends.is_some_and(|(first, last)| first.cluster < last.cluster) {
        glyphs.reverse();
    }
    glyphs
}

impl std::fmt::Debug for Face {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Face")
            .field("id", &self.id)
            .field("family", &self.family)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for FontBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontBook").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROBOTO: &[u8] = BUNDLED_REGULAR;

    #[test]
    fn text_from_the_right_comes_in_the_order_it_is_drawn() {
        let face = Face::from_bytes("Test", ROBOTO.to_vec(), Style::default()).unwrap();
        let clusters =
            |glyphs: Vec<Glyph>| -> Vec<u32> { glyphs.iter().map(|glyph| glyph.cluster).collect() };
        assert_eq!(clusters(face.shape_plain("abc", true)), [2, 1, 0]);
        assert_eq!(clusters(face.shape_plain("abc", false)), [0, 1, 2]);
    }

    fn book_with_roboto() -> (tempfile::TempDir, FontBook) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.ttf"), ROBOTO).unwrap();
        let book = FontBook::with_roots(None, vec![dir.path().to_path_buf()]);
        (dir, book)
    }

    #[test]
    fn faces_can_cross_threads() {
        fn shared<T: Send + Sync>() {}
        shared::<Face>();
        shared::<FontBook>();
    }

    #[test]
    fn finds_by_any_spelling_and_marks_missing_styles() {
        let (_dir, book) = book_with_roboto();
        let plain = book
            .find("roboto FLEX", Style::default())
            .expect("installed");
        assert!(!plain.fake_bold && !plain.fake_italic);
        let styled = book
            .find(
                "Roboto Flex (Body)",
                Style {
                    bold: true,
                    italic: true,
                },
            )
            .expect("installed");
        assert!(styled.fake_italic);
        assert_ne!(plain.id, styled.id);
        let again = book.find("Roboto Flex", Style::default()).unwrap();
        assert_eq!(plain.id, again.id, "loaded once");
        assert!(book.find("Not A Font", Style::default()).is_none());
        let pdf = book.find_pdf_name("ABCDEF+RobotoFlex-Italic", Style::default());
        assert!(pdf.is_some_and(|face| face.fake_italic));
    }

    #[test]
    fn closest_never_fails() {
        let (_dir, book) = book_with_roboto();
        assert_eq!(
            book.closest("Aptos (Headings)", Style::default()).family,
            "Roboto Flex"
        );
        let empty = FontBook::with_roots(None, Vec::new());
        for name in ["Calibri", "Wingdings", "", "宋体"] {
            let face = empty.closest(
                name,
                Style {
                    bold: true,
                    italic: false,
                },
            );
            assert_eq!(face.family, "Roboto Flex");
            assert!(face.has('A'));
        }
    }

    #[test]
    fn names_of_faces_find_their_family_too() {
        let (_dir, book) = book_with_roboto();
        for name in ["Roboto Flex", "RobotoFlex-Bold", "HelveticaNeue-Bold"] {
            let face = book.closest_named(name, Style::default());
            assert_eq!(face.family, "Roboto Flex", "{name}");
            assert_eq!(face.fake_bold, name.ends_with("Bold"), "{name}");
            assert!(!face.postscript.is_empty() && face.installed_data().is_some());
        }
        assert_eq!(near("aptos narrow")[0], "Calibri");
        assert!(near("Georgia").is_empty());
    }

    #[test]
    fn line_metrics_cover_the_header_total() {
        let face = Face::from_bytes("x", ROBOTO.to_vec(), Style::default()).unwrap();
        let parsed = rustybuzz::ttf_parser::Face::parse(ROBOTO, 0).unwrap();
        let em = f32::from(parsed.units_per_em());
        let header = f32::from(parsed.ascender() - parsed.descender() + parsed.line_gap()) / em;
        assert!(face.ascent > 0.0 && face.descent > 0.0);
        assert!(face.ascent + face.descent + face.line_gap + 1e-4 >= header);
    }

    #[test]
    fn shapes_in_visual_order_with_clusters() {
        let face = Face::from_bytes("x", ROBOTO.to_vec(), Style::default()).unwrap();
        let glyphs = face.shape("Wa 1", false);
        assert_eq!(glyphs.len(), 4);
        assert!(
            glyphs
                .iter()
                .all(|glyph| glyph.advance > 0.0 && glyph.id != 0)
        );
        let clusters: Vec<u32> = glyphs.iter().map(|glyph| glyph.cluster).collect();
        assert_eq!(clusters, [0, 1, 2, 3]);
        let backwards: Vec<u32> = face.shape("abc", true).iter().map(|g| g.cluster).collect();
        assert_eq!(backwards, [2, 1, 0]);
        assert!(face.shape("", false).is_empty());
        assert!(!face.has('\u{0e01}'), "no Thai in Roboto");
    }

    #[test]
    fn character_search_remembers_misses() {
        let (_dir, book) = book_with_roboto();
        let like = book.find("Roboto Flex", Style::default()).unwrap();
        assert!(book.with_character('é', &like).is_some());
        assert!(book.with_character('\u{0e01}', &like).is_none());
        assert!(book.with_character('\u{0e01}', &like).is_none());
        assert!(book.with_character('\n', &like).is_none());
        assert_eq!(locked(&book.characters).len(), 2);
    }

    /// A font with three glyphs and a symbol cmap, keyed the way Wingdings
    /// is: 'A' at U+F041 and a bullet at U+F0A7.
    fn symbol_font() -> Vec<u8> {
        let mut cmap = Vec::new();
        let (ends, starts, deltas): ([u16; 3], [u16; 3], [u16; 3]) = (
            [0xF041, 0xF0A7, 0xFFFF],
            [0xF041, 0xF0A7, 0xFFFF],
            [1u16.wrapping_sub(0xF041), 2u16.wrapping_sub(0xF0A7), 1],
        );
        let words: Vec<u16> = [4, 16 + 8 * 3 + 2, 0, 6, 4, 1, 2]
            .into_iter()
            .chain(ends)
            .chain([0])
            .chain(starts)
            .chain(deltas)
            .chain([0, 0, 0])
            .collect();
        for word in [0u16, 1, 3, 0] {
            cmap.extend_from_slice(&word.to_be_bytes());
        }
        cmap.extend_from_slice(&12u32.to_be_bytes());
        for word in words {
            cmap.extend_from_slice(&word.to_be_bytes());
        }
        let mut head = vec![0u8; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        let mut hhea = vec![0u8; 36];
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&3u16.to_be_bytes());
        let mut maxp = vec![0, 0, 0x50, 0, 0, 3];
        maxp.truncate(6);
        let hmtx: Vec<u8> = (0..3).flat_map(|_| [0x02, 0x58, 0, 0]).collect();
        let tables = [
            (*b"cmap", cmap),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"maxp", maxp),
        ];
        subset::assemble(&tables.into_iter().collect())
    }

    #[test]
    fn symbol_fonts_answer_both_spellings() {
        let bytes = symbol_font();
        let face = Face::from_bytes("Symbolic", bytes.clone(), Style::default()).expect("parses");
        assert!(face.symbol);
        for (plain, private, glyph) in [('A', '\u{f041}', 1), ('\u{a7}', '\u{f0a7}', 2)] {
            assert_eq!(face.glyph(plain), Some(glyph));
            assert_eq!(face.glyph(private), Some(glyph));
            assert!(face.has(private));
            assert_eq!(face.shape(&private.to_string(), false)[0].id, glyph);
        }
        assert_eq!(face.glyph('B'), None);
        assert_eq!(face.glyph('\u{f042}'), None);

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("s.ttf"), &bytes).unwrap();
        let book = FontBook::with_roots(None, vec![dir.path().to_path_buf()]);
        let like = book.bundled(Want::new(Style::default()));
        let found = book.with_character('\u{f0a7}', &like).expect("covered");
        assert_eq!(found.glyph('\u{f0a7}'), Some(2));
        assert!(book.with_character('\u{f0a8}', &like).is_none());
    }

    #[test]
    fn installed_wingdings_answers_private_use_bullets() {
        let book = FontBook::system(None);
        let Some(face) = book.find("Wingdings", Style::default()) else {
            eprintln!("skipped: Wingdings is not installed");
            return;
        };
        assert!(face.symbol);
        for low in ['\u{a7}', '\u{b7}'] {
            let private = char::from_u32(0xF000 + low as u32).unwrap();
            assert!(face.glyph(low).is_some());
            assert_eq!(face.glyph(low), face.glyph(private));
            assert_eq!(
                face.shape(&private.to_string(), false)[0].id,
                face.glyph(low).unwrap()
            );
        }
    }

    #[test]
    fn subset_of_a_later_collection_face_keeps_its_outline() {
        use rustybuzz::ttf_parser::{GlyphId, OutlineBuilder};
        struct Nothing;
        impl OutlineBuilder for Nothing {
            fn move_to(&mut self, _: f32, _: f32) {}
            fn line_to(&mut self, _: f32, _: f32) {}
            fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
            fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
            fn close(&mut self) {}
        }
        let windows = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_default();
        let candidates = ["msgothic.ttc", "cambria.ttc", "simsun.ttc", "msyh.ttc"];
        let Some((data, index)) = candidates.iter().find_map(|name| {
            let data = std::fs::read(windows.join("Fonts").join(name)).ok()?;
            let count = rustybuzz::ttf_parser::fonts_in_collection(&data)?;
            (count > 1).then_some((data, 1))
        }) else {
            eprintln!("skipped: no font collection installed");
            return;
        };
        let original = rustybuzz::ttf_parser::Face::parse(&data, index).unwrap();
        let glyph = original
            .glyph_index('A')
            .or_else(|| original.glyph_index('\u{3042}'))
            .unwrap();
        let Some(rect) = original.outline_glyph(glyph, &mut Nothing) else {
            return eprintln!("skipped: glyph has no outline");
        };
        let face = Face {
            source: Source::Owned(data.clone().into()),
            index,
            ..Face::build(
                "c",
                Source::Owned(data.into()),
                index,
                Want::new(Style::default()),
                None,
            )
            .unwrap()
        };
        let Subset::TrueType(bytes) = face.subset(&[glyph.0]) else {
            return eprintln!("skipped: collection face has CFF outlines");
        };
        let cut = rustybuzz::ttf_parser::Face::parse(&bytes, 0).expect("subset parses on its own");
        let kept = cut
            .outline_glyph(GlyphId(glyph.0), &mut Nothing)
            .expect("outline kept");
        assert_eq!((kept.x_min, kept.y_max), (rect.x_min, rect.y_max));
    }

    #[test]
    fn characters_no_font_has_are_answered_without_opening_fonts() {
        let (_dir, book) = book_with_roboto();
        let like = book.bundled(Want::new(Style::default()));
        for character in ['\u{e01}', '\u{1800}', '\u{f8ff}', '\u{1f600}', '\u{5b8b}'] {
            assert!(book.with_character(character, &like).is_none());
        }
        let opened = |entry: &Entry| locked(&FILES).contains_key(&entry.path);
        assert!(
            !book.index().entries.iter().any(opened),
            "the summary ruled every face out"
        );
        let covered = book.with_character('\u{2020}', &like);
        assert!(covered.is_some_and(|face| face.has('\u{2020}')));
        let summary = &book.index().entries[0];
        assert!(opened(summary));
        assert!(summary.may_cover('A') && !summary.may_cover('\u{e01}'));
    }

    #[test]
    fn bad_font_bytes_are_refused() {
        assert!(Face::from_bytes("x", b"not a font".to_vec(), Style::default()).is_none());
        assert!(Face::from_bytes("x", ROBOTO[..300].to_vec(), Style::default()).is_none());
    }
}
