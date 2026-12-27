//! Draw text.
pub mod cache;
pub mod editor;
pub mod paragraph;

pub use cache::Cache;
pub use editor::Editor;
pub use paragraph::Paragraph;

pub use cosmic_text;

use crate::core::alignment;
use crate::core::font::{self, Font};
use crate::core::text::{Alignment, Shaping, Wrapping};
use crate::core::{Color, Pixels, Point, Rectangle, Size, Transformation};

use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::mem;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock, Weak};

/// A text primitive.
#[derive(Debug, Clone, PartialEq)]
pub enum Text {
    /// A paragraph.
    #[allow(missing_docs)]
    Paragraph {
        paragraph: paragraph::Weak,
        position: Point,
        color: Color,
        clip_bounds: Rectangle,
        transformation: Transformation,
    },
    /// An editor.
    #[allow(missing_docs)]
    Editor {
        editor: editor::Weak,
        position: Point,
        color: Color,
        clip_bounds: Rectangle,
        transformation: Transformation,
    },
    /// Some cached text.
    Cached {
        /// The contents of the text.
        content: String,
        /// The bounds of the text.
        bounds: Rectangle,
        /// The color of the text.
        color: Color,
        /// The size of the text in logical pixels.
        size: Pixels,
        /// The line height of the text.
        line_height: Pixels,
        /// The font of the text.
        font: Font,
        /// The horizontal alignment of the text.
        align_x: Alignment,
        /// The vertical alignment of the text.
        align_y: alignment::Vertical,
        /// The shaping strategy of the text.
        shaping: Shaping,
        /// The clip bounds of the text.
        clip_bounds: Rectangle,
    },
    /// Some raw text.
    #[allow(missing_docs)]
    Raw {
        raw: Raw,
        transformation: Transformation,
    },
}

impl Text {
    /// Returns the visible bounds of the [`Text`].
    pub fn visible_bounds(&self) -> Option<Rectangle> {
        match self {
            Text::Paragraph {
                position,
                paragraph,
                clip_bounds,
                transformation,
                ..
            } => Rectangle::new(*position, paragraph.min_bounds)
                .intersection(clip_bounds)
                .map(|bounds| bounds * *transformation),
            Text::Editor {
                editor,
                position,
                clip_bounds,
                transformation,
                ..
            } => Rectangle::new(*position, editor.bounds)
                .intersection(clip_bounds)
                .map(|bounds| bounds * *transformation),
            // Apochromatic: a text lies about the point it is aligned to, not
            // always to the right of it and below.
            Text::Cached {
                bounds,
                clip_bounds,
                align_x,
                align_y,
                line_height,
                ..
            } => {
                let height = bounds.height.max(f32::from(*line_height));
                let x = match align_x {
                    Alignment::Default
                    | Alignment::Left
                    | Alignment::Justified => 0.0,
                    Alignment::Center => bounds.width / 2.0,
                    Alignment::Right => bounds.width,
                };
                let y = match align_y {
                    alignment::Vertical::Top => 0.0,
                    alignment::Vertical::Center => height / 2.0,
                    alignment::Vertical::Bottom => height,
                };
                Rectangle {
                    x: bounds.x - x,
                    y: bounds.y - y,
                    width: bounds.width,
                    height,
                }
                .intersection(clip_bounds)
            }
            Text::Raw { raw, .. } => Some(raw.clip_bounds),
        }
    }
}

/// The regular variant of the [Fira Sans] font.
///
/// It is loaded as part of the default fonts when the `fira-sans`
/// feature is enabled.
///
/// [Fira Sans]: https://mozilla.github.io/Fira/
#[cfg(feature = "fira-sans")]
pub const FIRA_SANS_REGULAR: &[u8] =
    include_bytes!("../fonts/FiraSans-Regular.ttf").as_slice();

/// Apochromatic: whether the installed fonts are listed only once text needs
/// one. Elsewhere the names of the generic families, and the fonts that stand
/// in for a weight a family lacks, depend on what is installed.
const LISTED_LATER: bool = cfg!(target_os = "windows");

/// Returns the global [`FontSystem`].
///
/// Apochromatic: on Windows it does not hold the installed fonts until text
/// needs one; [`FontSystem::installed`] has them all.
pub fn font_system() -> &'static RwLock<FontSystem> {
    static FONT_SYSTEM: OnceLock<RwLock<FontSystem>> = OnceLock::new();

    FONT_SYSTEM.get_or_init(|| {
        let fonts = [
            cosmic_text::fontdb::Source::Binary(Arc::new(
                include_bytes!("../fonts/Iced-Icons.ttf").as_slice(),
            )),
            #[cfg(feature = "fira-sans")]
            cosmic_text::fontdb::Source::Binary(Arc::new(
                include_bytes!("../fonts/FiraSans-Regular.ttf").as_slice(),
            )),
        ];
        let raw = if LISTED_LATER {
            cosmic_text::FontSystem::new_listing_later(fonts, take_installed)
        } else {
            let raw = cosmic_text::FontSystem::new_with_fonts(fonts);
            log::info!(target: "startup", "system fonts listed");
            raw
        };
        note_slants(raw.db().faces());
        note_generics(raw.db());
        RwLock::new(FontSystem {
            raw,
            loaded_fonts: HashSet::new(),
            version: Version::default(),
        })
    })
}

/// The installed fonts, on their way to the font system.
enum Installed {
    Unread,
    Read(Vec<cosmic_text::fontdb::FaceInfo>),
    Taken,
}

/// Locked after the font system where both are.
static INSTALLED: Mutex<Installed> = Mutex::new(Installed::Unread);

/// Apochromatic: reads the names of the installed fonts, so that text that
/// needs one need not wait for it. For a thread that draws nothing: it takes a
/// while the first time, but does not hold the font system.
pub fn read_installed() {
    if LISTED_LATER {
        read(&mut INSTALLED.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

fn read(installed: &mut Installed) {
    if !matches!(installed, Installed::Unread) {
        return;
    }
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_system_fonts();
    note_slants(db.faces());
    log::info!(target: "startup", "system fonts listed");
    // Copies take only the room their names need.
    *installed = Installed::Read(db.faces().cloned().collect());
}

fn take_installed() -> Vec<cosmic_text::fontdb::FaceInfo> {
    let mut installed =
        INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    read(&mut installed);
    match mem::replace(&mut *installed, Installed::Taken) {
        Installed::Read(faces) => faces,
        Installed::Unread | Installed::Taken => Vec::new(),
    }
}

/// A set of system fonts.
pub struct FontSystem {
    raw: cosmic_text::FontSystem,
    loaded_fonts: HashSet<usize>,
    version: Version,
}

impl FontSystem {
    /// Returns the raw [`cosmic_text::FontSystem`].
    pub fn raw(&mut self) -> &mut cosmic_text::FontSystem {
        &mut self.raw
    }

    /// Apochromatic: the database with all installed fonts in it, for looking
    /// one up. That of [`Self::raw`] may not have them yet.
    pub fn installed(&mut self) -> &cosmic_text::fontdb::Database {
        self.raw.list_installed();
        self.raw.db()
    }

    /// Loads a font from its bytes.
    pub fn load_font(&mut self, bytes: Cow<'static, [u8]>) {
        if let Cow::Borrowed(bytes) = bytes {
            let address = bytes.as_ptr() as usize;

            if !self.loaded_fonts.insert(address) {
                return;
            }
        }

        let ids = self.raw.db_mut().load_font_source(
            // Apochromatic: a font in the program itself is not copied out of it.
            cosmic_text::fontdb::Source::Binary(Arc::new(bytes)),
        );
        note_slants(ids.iter().filter_map(|id| self.raw.db().face(*id)));

        self.version = Version(self.version.0 + 1);
    }

    /// Returns the current [`Version`] of the [`FontSystem`].
    ///
    /// Loading a font will increase the version of a [`FontSystem`].
    pub fn version(&self) -> Version {
        self.version
    }
}

/// A version number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Version(u32);

/// A weak reference to a [`cosmic_text::Buffer`] that can be drawn.
#[derive(Debug, Clone)]
pub struct Raw {
    /// A weak reference to a [`cosmic_text::Buffer`].
    pub buffer: Weak<cosmic_text::Buffer>,
    /// The position of the text.
    pub position: Point,
    /// The color of the text.
    pub color: Color,
    /// The clip bounds of the text.
    pub clip_bounds: Rectangle,
}

impl PartialEq for Raw {
    fn eq(&self, _other: &Self) -> bool {
        // TODO: There is no proper way to compare raw buffers
        // For now, no two instances of `Raw` text will be equal.
        // This should be fine, but could trigger unnecessary redraws
        // in the future.
        false
    }
}

/// Measures the dimensions of the given [`cosmic_text::Buffer`].
pub fn measure(buffer: &cosmic_text::Buffer) -> (Size, bool) {
    let (width, height, has_rtl) = buffer.layout_runs().fold(
        (0.0, 0.0, false),
        |(width, height, has_rtl), run| {
            (
                run.line_w.max(width),
                height + run.line_height,
                has_rtl || run.rtl,
            )
        },
    );

    (Size::new(width, height), has_rtl)
}

/// Aligns the given [`cosmic_text::Buffer`] with the given [`Alignment`]
/// and returns its minimum [`Size`].
pub fn align(
    buffer: &mut cosmic_text::Buffer,
    font_system: &mut cosmic_text::FontSystem,
    alignment: Alignment,
) -> Size {
    let (min_bounds, has_rtl) = measure(buffer);
    let mut needs_relayout = has_rtl;

    if let Some(align) = to_align(alignment) {
        let has_multiple_lines = buffer.lines.len() > 1
            || buffer.lines.first().is_some_and(|line| {
                line.layout_opt().is_some_and(|layout| layout.len() > 1)
            });

        if has_multiple_lines {
            for line in &mut buffer.lines {
                let _ = line.set_align(Some(align));
            }

            needs_relayout = true;
        } else if let Some(line) = buffer.lines.first_mut() {
            // Apochromatic: keep the relayout right to left text needs, or a line
            // laid out in unbounded width keeps its glyphs at infinity.
            needs_relayout |= line.set_align(None);
        }
    }

    // TODO: Avoid relayout with some changes to `cosmic-text` (?)
    if needs_relayout {
        log::trace!("Relayouting paragraph...");

        buffer.set_size(
            font_system,
            Some(min_bounds.width),
            Some(min_bounds.height),
        );
    }

    min_bounds
}

/// Returns the attributes of the given [`Font`].
pub fn to_attributes(font: Font) -> cosmic_text::Attrs<'static> {
    let attributes = cosmic_text::Attrs::new()
        .family(to_family(font.family))
        .weight(to_weight(font.weight))
        .stretch(to_stretch(font.stretch))
        .style(to_style(font.style));
    if font.style != font::Style::Normal && upright_only(font.family) {
        attributes.cache_key_flags(cosmic_text::CacheKeyFlags::FAKE_ITALIC)
    } else {
        attributes
    }
}

/// Which families have a face that is not slanted, but none that is.
#[derive(Default)]
struct Slants {
    upright: BTreeSet<String>,
    slanted: BTreeSet<String>,
    /// The names of the generic families: serif, sans serif, cursive, fantasy
    /// and monospace.
    generics: Vec<String>,
}

impl Slants {
    fn knows(&self, family: &str) -> bool {
        self.upright.contains(family) || self.slanted.contains(family)
    }
}

static SLANTS: RwLock<Slants> = RwLock::new(Slants {
    upright: BTreeSet::new(),
    slanted: BTreeSet::new(),
    generics: Vec::new(),
});

/// Notes the families whose italic text has to be slanted from their
/// upright faces, as the font database has no slanted face for them.
fn note_slants<'a>(
    faces: impl Iterator<Item = &'a cosmic_text::fontdb::FaceInfo>,
) {
    let mut slants = SLANTS.write().unwrap_or_else(PoisonError::into_inner);
    for face in faces {
        for (name, _) in &face.families {
            if face.style != cosmic_text::fontdb::Style::Normal {
                let _ = slants.upright.remove(name);
                if !slants.slanted.contains(name) {
                    let _ = slants.slanted.insert(name.clone());
                }
            } else if !slants.knows(name) {
                let _ = slants.upright.insert(name.clone());
            }
        }
    }
}

fn note_generics(db: &cosmic_text::fontdb::Database) {
    use cosmic_text::fontdb::Family;

    let generics = [
        Family::Serif,
        Family::SansSerif,
        Family::Cursive,
        Family::Fantasy,
        Family::Monospace,
    ];
    SLANTS
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .generics = generics
        .iter()
        .map(|family| db.family_name(family).to_owned())
        .collect();
}

fn upright_only(family: font::Family) -> bool {
    let known = |slants: &Slants| {
        let name = match family {
            font::Family::Name(name) => name,
            font::Family::Serif => slants.generics.first()?,
            font::Family::SansSerif => slants.generics.get(1)?,
            font::Family::Cursive => slants.generics.get(2)?,
            font::Family::Fantasy => slants.generics.get(3)?,
            font::Family::Monospace => slants.generics.get(4)?,
        };
        slants.knows(name).then(|| slants.upright.contains(name))
    };
    let look = || known(&SLANTS.read().unwrap_or_else(PoisonError::into_inner));
    look()
        .or_else(|| {
            // It may be an installed one, which text is about to need.
            read_installed();
            look()
        })
        .unwrap_or(false)
}

fn to_family(family: font::Family) -> cosmic_text::Family<'static> {
    match family {
        font::Family::Name(name) => cosmic_text::Family::Name(name),
        font::Family::SansSerif => cosmic_text::Family::SansSerif,
        font::Family::Serif => cosmic_text::Family::Serif,
        font::Family::Cursive => cosmic_text::Family::Cursive,
        font::Family::Fantasy => cosmic_text::Family::Fantasy,
        font::Family::Monospace => cosmic_text::Family::Monospace,
    }
}

fn to_weight(weight: font::Weight) -> cosmic_text::Weight {
    match weight {
        font::Weight::Thin => cosmic_text::Weight::THIN,
        font::Weight::ExtraLight => cosmic_text::Weight::EXTRA_LIGHT,
        font::Weight::Light => cosmic_text::Weight::LIGHT,
        font::Weight::Normal => cosmic_text::Weight::NORMAL,
        font::Weight::Medium => cosmic_text::Weight::MEDIUM,
        font::Weight::Semibold => cosmic_text::Weight::SEMIBOLD,
        font::Weight::Bold => cosmic_text::Weight::BOLD,
        font::Weight::ExtraBold => cosmic_text::Weight::EXTRA_BOLD,
        font::Weight::Black => cosmic_text::Weight::BLACK,
    }
}

fn to_stretch(stretch: font::Stretch) -> cosmic_text::Stretch {
    match stretch {
        font::Stretch::UltraCondensed => cosmic_text::Stretch::UltraCondensed,
        font::Stretch::ExtraCondensed => cosmic_text::Stretch::ExtraCondensed,
        font::Stretch::Condensed => cosmic_text::Stretch::Condensed,
        font::Stretch::SemiCondensed => cosmic_text::Stretch::SemiCondensed,
        font::Stretch::Normal => cosmic_text::Stretch::Normal,
        font::Stretch::SemiExpanded => cosmic_text::Stretch::SemiExpanded,
        font::Stretch::Expanded => cosmic_text::Stretch::Expanded,
        font::Stretch::ExtraExpanded => cosmic_text::Stretch::ExtraExpanded,
        font::Stretch::UltraExpanded => cosmic_text::Stretch::UltraExpanded,
    }
}

fn to_style(style: font::Style) -> cosmic_text::Style {
    match style {
        font::Style::Normal => cosmic_text::Style::Normal,
        font::Style::Italic => cosmic_text::Style::Italic,
        font::Style::Oblique => cosmic_text::Style::Oblique,
    }
}

fn to_align(alignment: Alignment) -> Option<cosmic_text::Align> {
    match alignment {
        Alignment::Default => None,
        Alignment::Left => Some(cosmic_text::Align::Left),
        Alignment::Center => Some(cosmic_text::Align::Center),
        Alignment::Right => Some(cosmic_text::Align::Right),
        Alignment::Justified => Some(cosmic_text::Align::Justified),
    }
}

/// Converts some [`Shaping`] strategy to a [`cosmic_text::Shaping`] strategy.
pub fn to_shaping(shaping: Shaping, text: &str) -> cosmic_text::Shaping {
    match shaping {
        Shaping::Auto => {
            if text.is_ascii() {
                cosmic_text::Shaping::Basic
            } else {
                cosmic_text::Shaping::Advanced
            }
        }
        Shaping::Basic => cosmic_text::Shaping::Basic,
        Shaping::Advanced => cosmic_text::Shaping::Advanced,
    }
}

/// Converts some [`Wrapping`] strategy to a [`cosmic_text::Wrap`] strategy.
pub fn to_wrap(wrapping: Wrapping) -> cosmic_text::Wrap {
    match wrapping {
        Wrapping::None => cosmic_text::Wrap::None,
        Wrapping::Word => cosmic_text::Wrap::Word,
        Wrapping::Glyph => cosmic_text::Wrap::Glyph,
        Wrapping::WordOrGlyph => cosmic_text::Wrap::WordOrGlyph,
    }
}

/// Converts some [`Color`] to a [`cosmic_text::Color`].
pub fn to_color(color: Color) -> cosmic_text::Color {
    let [r, g, b, a] = color.into_rgba8();

    cosmic_text::Color::rgba(r, g, b, a)
}

/// A text renderer coupled to `iced_graphics`.
pub trait Renderer {
    /// Draws the given [`Raw`] text.
    fn fill_raw(&mut self, raw: Raw);
}
