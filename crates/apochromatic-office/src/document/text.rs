//! A paragraph's text turned into lines: shaped once into clusters, then
//! broken one line at a time, so the page can give each line the room that
//! floating objects and the foot of the page leave it.
//!
//! Word's line height comes from the font's own metrics (`Face::ascent`,
//! `descent` and `line_gap` already take the taller of the Windows and the
//! horizontal-header lines, which is what f-office measured Word to do,
//! `LineHeight::TakesTallerLine` in its quirks.rs), where PowerPoint's is
//! 1.2 times the size.

use std::cell::Cell;
use std::sync::Arc;

use apochromatic_fonts::{Face, Glyph};
use unicode_bidi::{BidiInfo, Level};
use unicode_linebreak::linebreaks;

use super::drawing::Drawing;
use super::marks::{Item, Mark, shift_all};
use super::math::Setter;
use super::model::*;
use super::numbering::{Label, number_text};
use super::props::{Align, Emphasis, Leader, LineRule, TabKind, TabStop, Underline};
use super::shared::Shared;
use crate::types::{Affine, Color, Rect};

/// What the page tells a paragraph about the fields in it.
pub struct Dynamic<'a> {
    pub page: &'a str,
    pub pages: &'a str,
    pub section: &'a str,
    pub section_pages: &'a str,
    /// Set when the text shows how many pages there are.
    pub asked: &'a Cell<bool>,
    /// The numbers of the footnote and the endnote before this text.
    pub note_base: [u32; 2],
    /// How footnotes and endnotes are numbered.
    pub note_format: [&'a str; 2],
    /// The mark a note's own text starts with.
    pub note_mark: &'a str,
}

pub struct ParaGeom {
    /// The column's width.
    pub width: f32,
    pub default_tab: f32,
    pub grid: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnd {
    Wrap,
    Hard,
    PageBreak,
    ColumnBreak,
    Last,
}

pub struct Line {
    pub marks: Vec<Item>,
    pub height: f32,
    /// How much of the line must fit above the foot of the page: the single
    /// line when spacing above single only adds room below the text (f-office
    /// quirks.rs, `LowMultipleFoot`).
    pub fit: f32,
    /// Where in the paragraph's text the next line starts.
    pub text_end: u32,
    pub end: LineEnd,
    pub notes: Vec<NoteRef>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Text,
    Space,
    Tab,
    Break,
    PageBreak,
    ColumnBreak,
    Object,
}

struct Atom {
    kind: Kind,
    width: f32,
    item: u32,
    /// Glyphs of the item this atom shows.
    g0: u32,
    g1: u32,
    /// The text it stands for, in the paragraph.
    a0: u32,
    a1: u32,
    /// The same in the item's own string.
    r0: u32,
    r1: u32,
    /// A line may end after it.
    brk: bool,
    /// An object's index, or one more than that of a note or of a tab that has
    /// its own stop.
    extra: u32,
}

struct ItemData {
    face: Arc<Face>,
    size: f32,
    lift: f32,
    style: u32,
    /// For text that is not in a span: a label, a note mark.
    own: Option<RunStyle>,
    level: u8,
    glyphs: Vec<Glyph>,
    /// The string that was shaped, when it is not a slice of the paragraph.
    owned: Option<String>,
    /// Room above and below, for East Asian text.
    extra: f32,
}

/// Word gives the line of a font for East Asian text this share of its height
/// more above and below (f-office params.rs, `EAST_ASIAN_LINE_EXTRA`).
const EAST_ASIAN_EXTRA: f32 = 0.15;

impl ItemData {
    fn asc(&self) -> f32 {
        self.face.ascent * self.size + self.extra
    }

    fn desc(&self) -> f32 {
        self.face.descent * self.size + self.extra
    }

    fn gap(&self) -> f32 {
        self.face.line_gap * self.size
    }
}

/// What stands in a line besides text.
struct Obj {
    content: Content,
    width: f32,
    ascent: f32,
    descent: f32,
}

enum Content {
    Drawing(Arc<Drawing>),
    /// An equation, set around a baseline at 0.
    Math(Vec<Item>),
}

pub struct Shaped<'p> {
    para: &'p Para,
    items: Vec<ItemData>,
    atoms: Vec<Atom>,
    objects: Vec<Obj>,
    notes: Vec<NoteRef>,
    /// The stops of the tabs that have their own.
    own_stops: Vec<TabStop>,
    next: usize,
    started: bool,
    pending_empty: bool,
    first_line: bool,
    width: f32,
    default_tab: f32,
    grid: Option<f32>,
    mark_metrics: (f32, f32, f32),
    paragraph_shade: Option<Color>,
    /// The spaces of its lines may shrink to take one more word.
    shrinks: bool,
    /// The readings above words, shaped, as they stand in the paragraph.
    guides: Vec<(Arc<Face>, Vec<Glyph>)>,
    /// The marks that stress characters, by their kind.
    stresses: Vec<(Emphasis, Arc<Face>, Glyph)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    East,
    Complex,
}

fn script_of(character: char, force: bool) -> Script {
    let code = u32::from(character);
    if matches!(code, 0x1100..=0x11FF | 0x2E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF )
        && !matches!(code, 0x2E00..=0x2E7F)
    {
        Script::East
    } else if force
        || matches!(code, 0x0590..=0x08FF | 0x0E00..=0x0EFF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
    {
        Script::Complex
    } else {
        Script::Latin
    }
}

/// Characters that take the script of the text before them.
fn sticky(character: char) -> bool {
    character.is_whitespace()
        || character.is_ascii_punctuation()
        || character.is_ascii_digit()
        || matches!(u32::from(character), 0x0300..=0x036F | 0x200B..=0x200F | 0xFE00..=0xFE0F | 0x2000..=0x206F)
}

fn upper(character: char) -> char {
    let mut mapped = character.to_uppercase();
    match (mapped.next(), mapped.next()) {
        (Some(one), None) if one.len_utf8() == character.len_utf8() => one,
        _ => character,
    }
}

fn is_rtl_char(character: char) -> bool {
    matches!(u32::from(character), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

fn luminance(color: Color) -> f32 {
    0.299 * color.red + 0.587 * color.green + 0.114 * color.blue
}

impl<'p> Shaped<'p> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        shared: &Shared,
        para: &'p Para,
        resume: u32,
        label: Option<&Label>,
        dynamic: &Dynamic<'_>,
        geom: &ParaGeom,
    ) -> Self {
        let mark_style = para
            .styles
            .get(para.mark as usize)
            .or_else(|| para.styles.first());
        let mark_metrics = mark_style.map_or((9.0, 2.0, 0.0), |style| {
            let face = shared.face(&style.fonts[0], style.bold, style.italic);
            (
                face.ascent * style.size,
                face.descent * style.size,
                face.line_gap * style.size,
            )
        });
        let mut shaped = Shaped {
            para,
            items: Vec::new(),
            atoms: Vec::new(),
            objects: Vec::new(),
            notes: Vec::new(),
            own_stops: Vec::new(),
            next: 0,
            started: false,
            pending_empty: false,
            first_line: resume == 0,
            width: geom.width,
            default_tab: geom.default_tab.max(1.0),
            grid: geom.grid,
            mark_metrics,
            paragraph_shade: para.props.shade,
            shrinks: shared.settings.compat_mode >= 15
                && matches!(para.props.align, Align::Both | Align::Distribute),
            guides: para
                .guides
                .iter()
                .map(|g| shaped_guide(shared, g))
                .collect(),
            stresses: Vec::new(),
        };
        shaped.shape_stresses(shared);
        if resume == 0
            && let Some(label) = label
        {
            shaped.add_label(shared, label);
        }
        shaped.shape_text(shared, resume, dynamic);
        shaped.mark_breaks(resume);
        shaped
    }

    /// Whether every line has been taken.
    pub fn done(&self) -> bool {
        self.started && self.next >= self.atoms.len() && !self.pending_empty
    }

    fn shape_stresses(&mut self, shared: &Shared) {
        for style in &self.para.styles {
            let kind = style.emphasis;
            let character = match kind {
                Emphasis::None => continue,
                Emphasis::Dot | Emphasis::UnderDot => '\u{2022}',
                Emphasis::Comma => '\u{FE45}',
                Emphasis::Circle => '\u{25CB}',
            };
            if self.stresses.iter().any(|found| found.0 == kind) {
                continue;
            }
            let own = shared.face(&style.fonts[2], false, false);
            let face = shared.fonts.with_character(character, &own);
            let glyph = face.shape_plain(&character.to_string(), false);
            if let Some(glyph) = glyph.first().copied().filter(|_| face.has(character)) {
                self.stresses.push((kind, face, glyph));
            }
        }
    }

    /// The marks at the characters of a piece whose text starts at `x`.
    fn stress(
        &self,
        style: &RunStyle,
        (text, glyphs): (&str, &[Glyph]),
        size: f32,
        (x, y): (f32, f32),
        (color, height): (Color, f32),
        out: &mut Vec<Item>,
    ) {
        let kind = style.emphasis;
        let Some((_, face, mark)) = self.stresses.iter().find(|found| found.0 == kind) else {
            return;
        };
        let small = size * STRESS_SIZE;
        // The marks are drawn in the middle of their letter height.
        let middle = match kind {
            Emphasis::UnderDot => y + size * 0.3,
            _ => y - size * 1.0,
        };
        let mut pen = x;
        let mut last = u32::MAX;
        for glyph in glyphs {
            let width = glyph.advance * size;
            let character = text.get(glyph.cluster as usize..);
            let character = character.and_then(|text| text.chars().next());
            if glyph.cluster != last && character.is_some_and(char::is_alphanumeric) {
                out.push(Item {
                    top: 0.0,
                    bottom: height,
                    mark: Mark::Glyphs {
                        face: face.clone(),
                        size: small,
                        x: pen + (width - mark.advance * small) / 2.0,
                        y: middle + small * 0.37,
                        glyphs: vec![*mark],
                        text: String::new(),
                        color,
                    },
                });
            }
            last = glyph.cluster;
            pen += width;
        }
    }

    /// The readings above the words of a line, which stand from `x` to `x1`.
    fn guide_over(&self, at: usize, (x, x1): (f32, f32), (y, height): (f32, f32)) -> Option<Item> {
        let guide = self.para.guides.get(at)?;
        let (face, glyphs) = self.guides.get(at)?;
        let size = guide.style.size;
        let mut glyphs = glyphs.clone();
        let count = glyphs.len();
        let free = x1 - x - pen_width(&glyphs, size);
        let spread = free.max(0.0);
        let (start, gap) = match guide.align {
            GuideAlign::Left => (0.0, 0.0),
            GuideAlign::Right => (free, 0.0),
            GuideAlign::Spaced if free > 0.0 => {
                let gap = spread / count.max(1) as f32;
                (gap / 2.0, gap)
            }
            GuideAlign::Letters if free > 0.0 && count > 1 => (0.0, spread / (count - 1) as f32),
            _ => (free / 2.0, 0.0),
        };
        for glyph in &mut glyphs {
            glyph.advance += gap / size.max(0.1);
        }
        Some(Item {
            top: 0.0,
            bottom: height,
            mark: Mark::Glyphs {
                face: face.clone(),
                size,
                x: x + start,
                y: y - guide.raise,
                glyphs,
                text: guide.text.clone(),
                color: guide.style.color.unwrap_or(Color::BLACK),
            },
        })
    }

    /// Which reading stands above the text of an atom.
    fn guide_of(&self, atom: &Atom) -> Option<usize> {
        let mut guides = self.para.guides.iter();
        guides.position(|guide| guide.start <= atom.a0 && atom.a0 < guide.end && atom.a1 > atom.a0)
    }

    fn add_label(&mut self, shared: &Shared, label: &Label) {
        let base = self
            .para
            .styles
            .get(self.para.mark as usize)
            .or_else(|| self.para.styles.first());
        let Some(base) = base else { return };
        let style = overlay(base, &label.level.rpr);
        let mut text = super::numbering::bullet_char(Some(&style.fonts[0]), &label.text);
        let symbol = text
            .chars()
            .next()
            .is_some_and(|c| (0xF000..=0xF0FF).contains(&u32::from(c)));
        if symbol && label.level.format != "bullet" {
            text = label.text.clone();
        }
        let mut face = shared.face(&style.fonts[0], style.bold, style.italic);
        if let Some(first) = text.chars().next() {
            // Bullets named in Symbol or Wingdings are drawn from a face that
            // has the character they stand for.
            if !face.has(first) {
                let body = shared.face(&base.fonts[0], style.bold, style.italic);
                face = shared.fonts.with_character(first, &body);
            }
        }
        let item = self.push_owned_item(face, &style, text.clone());
        self.atoms_for_owned(item, &text, 0, 0, Kind::Text);
        match label.level.suffix {
            super::numbering::Suffix::Tab => {
                // The gap after a number has no line under it.
                let plain = RunStyle {
                    underline: Underline::None,
                    strike: false,
                    dstrike: false,
                    highlight: None,
                    ..style.clone()
                };
                let tab_item = self.push_metric_item(shared, &plain);
                self.atoms.push(Atom {
                    kind: Kind::Tab,
                    width: 0.0,
                    item: tab_item,
                    g0: 0,
                    g1: 0,
                    a0: 0,
                    a1: 0,
                    r0: 0,
                    r1: 0,
                    brk: false,
                    extra: 0,
                });
            }
            super::numbering::Suffix::Space => {
                let item = self.push_owned_item(
                    shared.face(&style.fonts[0], style.bold, style.italic),
                    &style,
                    " ".into(),
                );
                self.atoms_for_owned(item, " ", 0, 0, Kind::Space);
            }
            super::numbering::Suffix::Nothing => {}
        }
    }

    fn push_metric_item(&mut self, shared: &Shared, style: &RunStyle) -> u32 {
        let face = shared.face(&style.fonts[0], style.bold, style.italic);
        self.items.push(ItemData {
            face,
            size: style.size,
            lift: 0.0,
            style: u32::MAX,
            own: Some(style.clone()),
            level: 0,
            glyphs: Vec::new(),
            owned: Some(String::new()),
            extra: 0.0,
        });
        self.items.len() as u32 - 1
    }

    fn push_owned_item(&mut self, face: Arc<Face>, style: &RunStyle, text: String) -> u32 {
        let glyphs = face.shape_plain(&text, false);
        self.items.push(ItemData {
            face,
            size: style.size,
            lift: 0.0,
            style: u32::MAX,
            own: Some(style.clone()),
            level: 0,
            glyphs,
            owned: Some(text),
            extra: 0.0,
        });
        self.items.len() as u32 - 1
    }

    /// Atoms for an item whose string stands for `a0..a1` of the paragraph.
    fn atoms_for_owned(&mut self, item: u32, text: &str, a0: u32, a1: u32, kind: Kind) {
        let data = &self.items[item as usize];
        let size = data.size;
        let glyphs = &data.glyphs;
        let mut index = 0usize;
        let mut made = Vec::new();
        while index < glyphs.len() {
            let cluster = glyphs[index].cluster as usize;
            let mut end = index + 1;
            while end < glyphs.len() && glyphs[end].cluster as usize == cluster {
                end += 1;
            }
            let next_cluster = glyphs.get(end).map_or(text.len(), |g| g.cluster as usize);
            let width = pen_width(&glyphs[index..end], size);
            made.push(Atom {
                kind,
                width,
                item,
                g0: index as u32,
                g1: end as u32,
                a0,
                a1,
                r0: cluster as u32,
                r1: next_cluster as u32,
                brk: false,
                extra: 0,
            });
            index = end;
        }
        self.atoms.extend(made);
    }

    fn shape_text(&mut self, shared: &Shared, resume: u32, dynamic: &Dynamic<'_>) {
        let para = self.para;
        let text = para.text.as_str();
        let resume = (resume as usize).min(text.len());
        let rtl_para = para.props.bidi;
        let levels = if rtl_para || text[resume..].chars().any(is_rtl_char) {
            let info = BidiInfo::new(
                text,
                Some(if rtl_para { Level::rtl() } else { Level::ltr() }),
            );
            Some(info.levels)
        } else {
            None
        };
        let level_at = |at: usize| -> u8 {
            levels
                .as_ref()
                .and_then(|l| l.get(at))
                .map_or(0, |l| l.number())
        };
        let mut object_index = text[..resume].matches(super::model::OBJECT).count();
        let mut note_numbers = dynamic.note_base;
        for span in &para.spans {
            let (start, end) = (span.start as usize, span.end as usize);
            if end <= resume || start >= text.len() {
                continue;
            }
            let start = start.max(resume);
            let end = end.min(text.len());
            let Some(style) = para.styles.get(span.style as usize) else {
                continue;
            };
            if style.hidden {
                object_index += text[start..end].matches(super::model::OBJECT).count();
                continue;
            }
            let mut seg_start = start;
            let mut current: Option<(Script, u8, bool)> = None;
            for (offset, character) in text[start..end].char_indices() {
                let at = start + offset;
                let special = matches!(
                    character,
                    TAB | BREAK | PAGE_BREAK | COLUMN_BREAK | OBJECT | '\r'
                );
                let small = style.small_caps && character.is_lowercase();
                let script = if sticky(character) {
                    current.map_or(script_of(character, style.force_cs), |c| c.0)
                } else {
                    script_of(character, style.force_cs)
                };
                let level = level_at(at);
                let key = (script, level, small);
                if (special || current.is_some_and(|c| c != key))
                    && let Some((s, l, sm)) = current.take()
                {
                    self.add_segment(shared, style, span.style, seg_start, at, s, l, sm);
                }
                if special {
                    match character {
                        TAB => {
                            self.special_atom(shared, style, Kind::Tab, at, character.len_utf8())
                        }
                        BREAK | '\r' => self.special_atom(shared, style, Kind::Break, at, 1),
                        PAGE_BREAK => self.special_atom(shared, style, Kind::PageBreak, at, 1),
                        COLUMN_BREAK => self.special_atom(shared, style, Kind::ColumnBreak, at, 1),
                        _ => {
                            let object = para.objects.get(object_index);
                            object_index += 1;
                            if let Some(object) = object {
                                self.add_object(
                                    shared,
                                    style,
                                    object,
                                    at,
                                    dynamic,
                                    &mut note_numbers,
                                );
                            }
                        }
                    }
                    seg_start = at + character.len_utf8();
                } else if current.is_none() {
                    current = Some(key);
                    seg_start = at;
                }
            }
            if let Some((s, l, sm)) = current.take() {
                self.add_segment(shared, style, span.style, seg_start, end, s, l, sm);
            }
        }
    }

    fn special_atom(
        &mut self,
        shared: &Shared,
        style: &RunStyle,
        kind: Kind,
        at: usize,
        len: usize,
    ) {
        let item = self.push_metric_item(shared, style);
        self.atoms.push(Atom {
            kind,
            width: 0.0,
            item,
            g0: 0,
            g1: 0,
            a0: at as u32,
            a1: (at + len) as u32,
            r0: 0,
            r1: 0,
            brk: false,
            extra: 0,
        });
    }

    fn push_object(
        &mut self,
        shared: &Shared,
        style: &RunStyle,
        object: Obj,
        at: usize,
        brk: bool,
    ) {
        self.special_atom(shared, style, Kind::Object, at, OBJECT.len_utf8());
        if let Some(atom) = self.atoms.last_mut() {
            atom.width = object.width;
            atom.brk = brk;
            atom.extra = self.objects.len() as u32;
        }
        self.objects.push(object);
    }

    fn add_object(
        &mut self,
        shared: &Shared,
        style: &RunStyle,
        object: &Inline,
        at: usize,
        dynamic: &Dynamic<'_>,
        note_numbers: &mut [u32; 2],
    ) {
        let a0 = at as u32;
        let a1 = a0 + OBJECT.len_utf8() as u32;
        let text = match object {
            Inline::Drawing(drawing) => {
                let props = &self.para.props;
                let (width, height) = if drawing.whole_line {
                    let room = self.width - props.ind_start - props.ind_end;
                    (room.max(1.0), drawing.height)
                } else {
                    (drawing.width, drawing.height)
                };
                if let Some(previous) = self.atoms.last_mut() {
                    previous.brk = true;
                }
                let object = Obj {
                    content: Content::Drawing(drawing.clone()),
                    width,
                    ascent: height,
                    descent: 0.0,
                };
                self.push_object(shared, style, object, at, true);
                return;
            }
            Inline::Math {
                node,
                display,
                more,
            } => {
                let setter = Setter {
                    fonts: &shared.fonts,
                    size: style.size,
                    color: style.color.unwrap_or(Color::BLACK),
                    display: *display,
                    level: 0,
                };
                let set = setter.set(node);
                let object = Obj {
                    content: Content::Math(set.items),
                    width: set.width,
                    ascent: set.ascent,
                    descent: set.descent,
                };
                self.push_object(shared, style, object, at, *more);
                return;
            }
            Inline::Tab { kind, leader } => {
                let pos = match kind {
                    TabKind::Center => self.width / 2.0,
                    TabKind::Right => self.width,
                    _ => 0.0,
                };
                self.own_stops.push(TabStop {
                    pos,
                    kind: *kind,
                    leader: *leader,
                });
                self.special_atom(shared, style, Kind::Tab, at, OBJECT.len_utf8());
                if let Some(atom) = self.atoms.last_mut() {
                    atom.extra = self.own_stops.len() as u32;
                }
                return;
            }
            Inline::Field(kind) => match kind {
                FieldKind::Page => dynamic.page.to_string(),
                FieldKind::NumPages => {
                    dynamic.asked.set(true);
                    dynamic.pages.to_string()
                }
                FieldKind::SectionPages => {
                    dynamic.asked.set(true);
                    dynamic.section_pages.to_string()
                }
                FieldKind::Section => dynamic.section.to_string(),
            },
            Inline::Note(note) => {
                self.notes.push(*note);
                if note.custom {
                    // The mark is ordinary text after it; this only says
                    // which line the note belongs to.
                    self.special_atom(shared, style, Kind::Text, at, OBJECT.len_utf8());
                    if let Some(atom) = self.atoms.last_mut() {
                        atom.extra = self.notes.len() as u32;
                    }
                    return;
                }
                let kind = usize::from(note.end);
                note_numbers[kind] += 1;
                number_text(dynamic.note_format[kind], note_numbers[kind])
            }
            Inline::NoteMark => dynamic.note_mark.to_string(),
        };
        if text.is_empty() {
            return;
        }
        let face = shared.face(&style.fonts[0], style.bold, style.italic);
        let lift = lift_of(style);
        let item = self.push_owned_item(face, style, text.clone());
        self.items[item as usize].lift = lift;
        self.items[item as usize].size = effective_size(style, false, Script::Latin);
        let before = self.atoms.len();
        self.atoms_for_owned(item, &text, a0, a1, Kind::Text);
        if self.atoms.len() > before && matches!(object, Inline::Note(_)) {
            self.atoms[before].extra = self.notes.len() as u32;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_segment(
        &mut self,
        shared: &Shared,
        style: &RunStyle,
        style_index: u32,
        start: usize,
        end: usize,
        script: Script,
        level: u8,
        small: bool,
    ) {
        if end <= start {
            return;
        }
        let source = &self.para.text[start..end];
        let shown: std::borrow::Cow<'_, str> = if style.caps || small {
            let mapped: String = source.chars().map(upper).collect();
            if mapped.len() == source.len() {
                std::borrow::Cow::Owned(mapped)
            } else {
                std::borrow::Cow::Borrowed(source)
            }
        } else {
            std::borrow::Cow::Borrowed(source)
        };
        let (family, bold, italic) = match script {
            Script::Latin => {
                let family = if source.is_ascii() {
                    &style.fonts[0]
                } else {
                    &style.fonts[1]
                };
                (family, style.bold, style.italic)
            }
            Script::East => (&style.fonts[2], style.bold, style.italic),
            Script::Complex => (&style.fonts[3], style.bold_cs, style.italic_cs),
        };
        let size = effective_size(style, small, script);
        let face = shared.face(family, bold, italic);
        let rtl = level % 2 == 1;
        let shown = shown.into_owned();
        let glyphs = face.shape_plain(&shown, rtl);
        if glyphs.iter().any(|g| g.id == 0)
            && shown.chars().any(|c| !face.has(c) && !c.is_whitespace())
        {
            self.add_covered(
                shared,
                style,
                style_index,
                start,
                &shown,
                &face,
                size,
                level,
                rtl,
            );
            return;
        }
        self.push_shaped(face, style, style_index, start, shown, glyphs, size, level);
    }

    #[allow(clippy::too_many_arguments)]
    fn add_covered(
        &mut self,
        shared: &Shared,
        style: &RunStyle,
        style_index: u32,
        start: usize,
        shown: &str,
        face: &Arc<Face>,
        size: f32,
        level: u8,
        rtl: bool,
    ) {
        let mut runs: Vec<(usize, usize, Arc<Face>)> = Vec::new();
        for (offset, character) in shown.char_indices() {
            let chosen = if face.has(character) || character.is_whitespace() {
                face.clone()
            } else {
                shared.fonts.with_character(character, face)
            };
            match runs.last_mut() {
                Some((_, end, last)) if last.id == chosen.id => {
                    *end = offset + character.len_utf8()
                }
                _ => runs.push((offset, offset + character.len_utf8(), chosen)),
            }
        }
        for (a, b, run_face) in runs {
            let piece = shown[a..b].to_string();
            let glyphs = run_face.shape_plain(&piece, rtl);
            self.push_shaped(
                run_face,
                style,
                style_index,
                start + a,
                piece,
                glyphs,
                size,
                level,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_shaped(
        &mut self,
        face: Arc<Face>,
        style: &RunStyle,
        style_index: u32,
        start: usize,
        shown: String,
        glyphs: Vec<Glyph>,
        size: f32,
        level: u8,
    ) {
        let rtl = level % 2 == 1;
        let item = self.items.len() as u32;
        let scale = style.scale;
        let spacing = style.spacing;
        let len = shown.len();
        // Groups of glyphs of one cluster, in the order of the text.
        let mut groups: Vec<(usize, usize, usize)> = Vec::new();
        let mut at = 0;
        while at < glyphs.len() {
            let cluster = glyphs[at].cluster as usize;
            let mut end = at + 1;
            while end < glyphs.len() && glyphs[end].cluster as usize == cluster {
                end += 1;
            }
            groups.push((at, end, cluster));
            at = end;
        }
        if rtl {
            groups.reverse();
        }
        let base = start as u32;
        for (n, &(g0, g1, cluster)) in groups.iter().enumerate() {
            let next = groups.get(n + 1).map_or(len, |g| g.2);
            let (lo, hi) = (cluster, next);
            let (lo, hi) = (lo.min(len), hi.max(lo).min(len));
            let piece = &shown[lo..hi];
            let first = piece.chars().next().unwrap_or(' ');
            let kind = if first == ' ' || first == '\u{3000}' {
                Kind::Space
            } else {
                Kind::Text
            };
            let chars = piece.chars().count() as f32;
            let width = pen_width(&glyphs[g0..g1], size * scale) + spacing * chars;
            self.atoms.push(Atom {
                kind,
                width,
                item,
                g0: g0 as u32,
                g1: g1 as u32,
                a0: base + lo as u32,
                a1: base + hi as u32,
                r0: lo as u32,
                r1: hi as u32,
                brk: false,
                extra: 0,
            });
        }
        let line = (face.ascent + face.descent + face.line_gap) * size;
        let extra = if shown.contains(ideograph) {
            line * EAST_ASIAN_EXTRA
        } else {
            0.0
        };
        self.items.push(ItemData {
            face,
            extra,
            size,
            lift: lift_of(style),
            style: style_index,
            own: None,
            level,
            glyphs,
            owned: Some(shown),
        });
    }

    fn mark_breaks(&mut self, resume: u32) {
        let resume = (resume as usize).min(self.para.text.len());
        // A note mark or a field is text of the word it stands in, so it is
        // looked at as the digit it is; only a drawing stands alone. The
        // digit takes as many bytes as the stand-in it replaces.
        let mut objects = self.para.objects.iter();
        let text: String = self
            .para
            .text
            .chars()
            .map(|c| match c {
                OBJECT if !matches!(objects.next(), Some(Inline::Drawing(_)) | None) => '\u{966}',
                // Small letters may start a line under Word's usual rules, which
                // are looser than Unicode's: they are looked at as large ones.
                'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ' | 'ァ'
                | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ッ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ' | 'ヵ' | 'ヶ' => {
                    'ア'
                }
                other => other,
            })
            .collect();
        let mut allowed = linebreaks(&text[resume..])
            .map(|(at, _)| at as u32 + resume as u32)
            .peekable();
        for atom in &mut self.atoms {
            if matches!(atom.kind, Kind::Break | Kind::PageBreak | Kind::ColumnBreak) {
                continue;
            }
            if atom.a1 == atom.a0 {
                continue;
            }
            while allowed.peek().is_some_and(|&at| at < atom.a1) {
                allowed.next();
            }
            if allowed.peek() == Some(&atom.a1) {
                atom.brk = true;
            }
        }
        // The digits of one mark stay together.
        for n in 1..self.atoms.len() {
            let same = self.atoms[n].a1 == self.atoms[n - 1].a1;
            if same && self.atoms[n].a1 > self.atoms[n].a0 {
                self.atoms[n - 1].brk = false;
            }
        }
        // A tab or a space can always end a line.
        for atom in &mut self.atoms {
            if matches!(atom.kind, Kind::Space | Kind::Tab) {
                atom.brk = true;
            }
        }
    }

    fn tab_stops(&self) -> Vec<TabStop> {
        let props = &self.para.props;
        let mut stops: Vec<TabStop> = props
            .tabs
            .iter()
            .copied()
            .filter(|s| !matches!(s.kind, TabKind::Clear | TabKind::Bar))
            .collect();
        if props.first < 0.0 && !stops.iter().any(|s| (s.pos - props.ind_start).abs() < 0.1) {
            stops.push(TabStop {
                pos: props.ind_start,
                kind: TabKind::Left,
                leader: Leader::None,
            });
        }
        stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        stops
    }

    /// The next tab stop after `x`, and how wide a tab from there is.
    fn tab_width(&self, stops: &[TabStop], at: usize, x: f32, limit: f32) -> (f32, Leader) {
        let own = (self.atoms[at].extra as usize).checked_sub(1);
        let stop = match own.and_then(|n| self.own_stops.get(n)) {
            Some(own) => Some(*own),
            None => stops.iter().find(|s| s.pos > x + 0.5).copied(),
        };
        let stop = stop.or_else(|| {
            let last = stops.last().map_or(0.0, |s| s.pos);
            let from = x.max(last);
            let next = ((from / self.default_tab).floor() + 1.0) * self.default_tab;
            Some(TabStop {
                pos: next,
                kind: TabKind::Left,
                leader: Leader::None,
            })
        });
        let Some(stop) = stop else {
            return (0.0, Leader::None);
        };
        let target = stop.pos.min(limit.max(x));
        // What follows, up to the next tab or break, sizes the other kinds.
        let following = || -> f32 {
            let mut width = 0.0;
            for atom in &self.atoms[at + 1..] {
                if matches!(
                    atom.kind,
                    Kind::Tab | Kind::Break | Kind::PageBreak | Kind::ColumnBreak
                ) {
                    break;
                }
                width += atom.width;
                if width > limit {
                    break;
                }
            }
            width
        };
        let width = match stop.kind {
            TabKind::Right => target - following() - x,
            TabKind::Center => target - following() / 2.0 - x,
            TabKind::Decimal => {
                let mut before = 0.0;
                for atom in &self.atoms[at + 1..] {
                    if matches!(atom.kind, Kind::Tab | Kind::Break) {
                        break;
                    }
                    let is_point = self.atom_text(atom).starts_with(['.', ',']);
                    if is_point {
                        break;
                    }
                    before += atom.width;
                }
                target - before - x
            }
            _ => target - x,
        };
        (width.max(0.0), stop.leader)
    }

    fn atom_text(&self, atom: &Atom) -> &str {
        let item = &self.items[atom.item as usize];
        match &item.owned {
            Some(text) => text.get(atom.r0 as usize..atom.r1 as usize).unwrap_or(""),
            None => "",
        }
    }

    /// The width of the widest piece that cannot be broken, and of the widest
    /// line when nothing is.
    pub fn extents(&self) -> (f32, f32) {
        let (mut least, mut most) = (0.0f32, 0.0f32);
        let (mut piece, mut line) = (0.0f32, 0.0f32);
        for atom in &self.atoms {
            match atom.kind {
                Kind::Break | Kind::PageBreak | Kind::ColumnBreak => {
                    most = most.max(line);
                    line = 0.0;
                    piece = 0.0;
                    continue;
                }
                Kind::Tab => line += self.default_tab,
                Kind::Space => line += atom.width,
                Kind::Text | Kind::Object => {
                    line += atom.width;
                    piece += atom.width;
                    least = least.max(piece);
                }
            }
            if atom.brk {
                piece = 0.0;
            }
        }
        let props = &self.para.props;
        let sides = (props.ind_start + props.first.min(0.0)).max(0.0) + props.ind_end.max(0.0);
        let first = props.first.max(0.0) + props.ind_start.max(0.0) + props.ind_end.max(0.0);
        (least + sides, most.max(line) + first)
    }

    /// Where the next line starts, to go back to with [`Shaped::rewind`] when
    /// the line turns out to need other room.
    pub fn mark(&self) -> (usize, bool, bool, bool) {
        (self.next, self.first_line, self.started, self.pending_empty)
    }

    pub fn rewind(&mut self, mark: (usize, bool, bool, bool)) {
        (self.next, self.first_line, self.started, self.pending_empty) = mark;
    }

    /// Breaks off the next line, in the room between `left` and `right`
    /// (the part a floating object leaves, before the paragraph's indents).
    pub fn next_line(&mut self, left: f32, right: f32, emit: bool) -> Option<Line> {
        let props = self.para.props.clone();
        let first = self.first_line;
        if self.done() {
            return None;
        }
        self.started = true;
        self.pending_empty = false;
        let rtl = props.bidi;
        let start_in = props.ind_start + if first { props.first } else { 0.0 };
        let (left_in, right_in) = if rtl {
            (props.ind_end, start_in)
        } else {
            (start_in, props.ind_end)
        };
        let x0 = left.max(left_in);
        let x1 = right.min(self.width - right_in).max(x0 + 1.0);
        let room = x1 - x0;
        let stops = self.tab_stops();
        let begin = self.next;
        let mut i = begin;
        let mut committed = 0.0f32;
        let mut pending = 0.0f32;
        let mut best: Option<usize> = None;
        // The width of a mark that hangs past the end of the line.
        let mut hung = 0.0;
        let mut end_kind = LineEnd::Last;
        let mut tabs: Vec<(usize, f32, Leader)> = Vec::new();
        while i < self.atoms.len() {
            let atom = &self.atoms[i];
            match atom.kind {
                Kind::Space => {
                    pending += atom.width;
                    i += 1;
                    best = Some(i);
                }
                Kind::Tab => {
                    let x = x0 + committed + pending;
                    let (width, leader) = self.tab_width(&stops, i, x, x1);
                    tabs.push((i, width, leader));
                    committed += pending + width;
                    pending = 0.0;
                    i += 1;
                    best = Some(i);
                }
                Kind::Break => {
                    i += 1;
                    end_kind = LineEnd::Hard;
                    break;
                }
                Kind::PageBreak => {
                    i += 1;
                    end_kind = LineEnd::PageBreak;
                    break;
                }
                Kind::ColumnBreak => {
                    i += 1;
                    end_kind = LineEnd::ColumnBreak;
                    break;
                }
                Kind::Text | Kind::Object => {
                    let width = atom.width;
                    let over = committed + pending + width > room + FIT;
                    if over && self.may_hang(i, committed + pending, room) {
                        hung = width;
                        i += 1;
                        end_kind = if i < self.atoms.len() {
                            LineEnd::Wrap
                        } else {
                            LineEnd::Last
                        };
                        break;
                    }
                    if over
                        && tabs.is_empty()
                        && let Some(at) = best.filter(|at| *at > begin)
                        && let Some(end) = self.squeezed(begin, at, room)
                    {
                        i = end;
                        end_kind = if i < self.atoms.len() {
                            LineEnd::Wrap
                        } else {
                            LineEnd::Last
                        };
                        break;
                    }
                    if over && (committed + pending) > 0.0 {
                        match best {
                            Some(at) if at > begin => {
                                i = at;
                                end_kind = LineEnd::Wrap;
                                break;
                            }
                            _ => {
                                end_kind = LineEnd::Wrap;
                                break;
                            }
                        }
                    }
                    committed += pending + width;
                    pending = 0.0;
                    let brk = atom.brk;
                    i += 1;
                    if brk {
                        best = Some(i);
                    }
                }
            }
        }
        if end_kind == LineEnd::Last && i < self.atoms.len() {
            end_kind = LineEnd::Wrap;
        }
        if i == begin && i < self.atoms.len() {
            i = begin + 1;
        }
        // Trailing spaces hang: they stay with this line, unseen.
        let mut content_end = i;
        while content_end > begin
            && matches!(
                self.atoms[content_end - 1].kind,
                Kind::Space | Kind::Break | Kind::PageBreak | Kind::ColumnBreak
            )
        {
            content_end -= 1;
        }
        let x1 = x1 + hung;
        let line = self.assemble(&props, begin, i, content_end, x0, x1, end_kind, &tabs, emit);
        self.next = i;
        self.first_line = false;
        self.pending_empty = end_kind == LineEnd::Hard && i >= self.atoms.len();
        Some(line)
    }

    /// Where a justified line from `begin` ends when it takes the word at `at`,
    /// which does not quite fit, by shrinking its spaces. From Word 2013 on
    /// each gives up to a quarter of its width, and up to half of what each
    /// would be stretched by without the word (f-office params.rs,
    /// `JUSTIFIED_SPACE_SHRINK` and `NEXT_WORD_STRETCH_SHARE`).
    fn squeezed(&self, begin: usize, at: usize, room: f32) -> Option<usize> {
        if !self.shrinks {
            return None;
        }
        let is_space = |atom: &&Atom| atom.kind == Kind::Space;
        let line = &self.atoms[begin..at];
        let spaces = line.iter().filter(is_space).count() as f32;
        let space = line.last().filter(is_space)?.width;
        let word = self.atoms[at..]
            .iter()
            .position(|atom| atom.brk || atom.kind != Kind::Text)?;
        let last = &self.atoms[at + word];
        let mut end = at + word + usize::from(last.kind == Kind::Text);
        let width = |atoms: &[Atom]| atoms.iter().map(|atom| atom.width).sum::<f32>();
        let word = width(&self.atoms[at..end]);
        let over = width(line) + word - room;
        let fits =
            over * (3.0 * spaces - 2.0) <= spaces * (word + space) && over <= spaces * space * 0.25;
        if !fits {
            return None;
        }
        end += self.atoms[end..].iter().take_while(is_space).count();
        Some(end)
    }

    /// Whether the mark at `at` may stand past the end of a line that is full:
    /// East Asian text does not take it to the next line with the character
    /// before it.
    fn may_hang(&self, at: usize, used: f32, room: f32) -> bool {
        self.para.props.hang
            && used > 0.0
            && used <= room + FIT
            && self.atoms[at].brk
            && at > 0
            && self.wide(at - 1)
            && self.atom_text(&self.atoms[at]).starts_with([
                '、', '。', '，', '．', '｡', '､', '」', '』', '】', '）', '］', '｝',
            ])
    }

    /// Whether an atom is an ideograph or the like, which takes a share of the
    /// room when a line is stretched.
    fn wide(&self, at: usize) -> bool {
        let atom = &self.atoms[at];
        atom.kind == Kind::Text && self.atom_text(atom).starts_with(ideograph)
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        &mut self,
        props: &ParaProps,
        begin: usize,
        end: usize,
        content_end: usize,
        x0: f32,
        x1: f32,
        end_kind: LineEnd,
        tabs: &[(usize, f32, Leader)],
        emit: bool,
    ) -> Line {
        // Height from what is on the line.
        let (mut asc, mut desc, mut gap) = (0.0f32, 0.0f32, 0.0f32);
        // How tall the inline objects are: a line spacing multiple does not
        // stretch them (as Word, and f-office's record of it, show).
        let mut object_asc = 0.0f32;
        let mut text_asc = 0.0f32;
        let mut used = 0.0f32;
        for k in begin..content_end {
            let atom = &self.atoms[k];
            let item = &self.items[atom.item as usize];
            match atom.kind {
                Kind::Object => {
                    let object = &self.objects[atom.extra as usize];
                    asc = asc.max(object.ascent);
                    desc = desc.max(object.descent);
                    match object.content {
                        Content::Drawing(_) => object_asc = object_asc.max(object.ascent),
                        Content::Math(_) => text_asc = text_asc.max(object.ascent),
                    }
                }
                Kind::Tab => {
                    let width = tabs
                        .iter()
                        .find(|(at, _, _)| *at == k)
                        .map_or(0.0, |(_, w, _)| *w);
                    used += width;
                    asc = asc.max(item.asc());
                    desc = desc.max(item.desc());
                    gap = gap.max(item.gap());
                    continue;
                }
                _ => {}
            }
            used += atom.width;
            if atom.kind != Kind::Object {
                asc = asc.max(item.asc() + item.lift.max(0.0));
                text_asc = text_asc.max(item.asc() + item.lift.max(0.0));
                desc = desc.max(item.desc() + (-item.lift).max(0.0));
                gap = gap.max(item.gap());
                if let Some(at) = self.guide_of(atom) {
                    let (guide, (face, _)) = (&self.para.guides[at], &self.guides[at]);
                    let top = guide.raise + face.ascent * guide.style.size;
                    asc = asc.max(top);
                    text_asc = text_asc.max(top);
                }
            }
        }
        // A line that holds only pictures has nothing below them, but is no
        // lower than the paragraph mark (f-office and LibreOffice agree).
        let only_objects = object_asc > 0.0 && text_asc == 0.0;
        let mark = {
            let (a, d, g) = self.mark_metrics;
            a + d + g
        };
        if only_objects {
            asc = asc.max(self.mark_metrics.0);
        }
        if content_end == begin {
            // Nothing visible: a break or an empty paragraph keeps the height
            // of the text it ends.
            for k in begin..end {
                let item = &self.items[self.atoms[k].item as usize];
                asc = asc.max(item.asc());
                desc = desc.max(item.desc());
                gap = gap.max(item.gap());
            }
            if end == begin {
                let (a, d, g) = self.mark_metrics;
                asc = a;
                desc = d;
                gap = g;
            }
        }
        let mut natural = asc + desc + gap;
        if only_objects {
            natural = natural.max(mark);
        }
        let (mut height, mut baseline) = match props.rule {
            LineRule::Auto => {
                let mut height = natural * props.line;
                if props.line > 1.0 && object_asc > 0.0 {
                    // The extra the multiple adds goes below, and is worked out
                    // from the text, not from the picture.
                    let text = if only_objects {
                        mark
                    } else {
                        text_asc + desc + gap
                    };
                    height = (text * props.line)
                        .max(object_asc + desc + gap + text * (props.line - 1.0));
                }
                let baseline = if props.line < 1.0 {
                    (asc - (natural - height)).max(0.0)
                } else {
                    asc
                };
                (height, baseline)
            }
            LineRule::AtLeast => {
                let height = natural.max(props.line);
                (height, height - desc - gap)
            }
            LineRule::Exact => {
                let height = props.line.max(1.0);
                let share = if asc + desc > 0.0 {
                    asc / (asc + desc)
                } else {
                    0.8
                };
                (height, height * share)
            }
        };
        if let (Some(pitch), true) = (self.grid, props.snap) {
            let snapped = (height / pitch - 0.001).ceil().max(1.0) * pitch;
            baseline += (snapped - height) / 2.0;
            height = snapped;
        }
        // Alignment and justification.
        let room = x1 - x0;
        let rtl = props.bidi;
        let last_of_paragraph = end_kind == LineEnd::Last;
        let align = match props.align {
            Align::Start => {
                if rtl {
                    Align::Right
                } else {
                    Align::Left
                }
            }
            Align::End => {
                if rtl {
                    Align::Left
                } else {
                    Align::Right
                }
            }
            other => other,
        };
        let mut extra_per_space = 0.0;
        let mut start_x = x0;
        match align {
            Align::Center => start_x = x0 + (room - used) / 2.0,
            Align::Right => start_x = x1 - used,
            Align::Both | Align::Distribute => {
                let justify =
                    end_kind == LineEnd::Wrap || align == Align::Distribute && !last_of_paragraph;
                let inner_spaces = (begin..content_end)
                    .filter(|k| {
                        self.atoms[*k].kind == Kind::Space || *k + 1 < content_end && self.wide(*k)
                    })
                    .count();
                let narrow = self.shrinks && used > room;
                if inner_spaces > 0 && (justify && room > used || narrow) {
                    extra_per_space = (room - used) / inner_spaces as f32;
                }
            }
            _ => {}
        }
        let mut notes = Vec::new();
        for k in begin..content_end {
            let atom = &self.atoms[k];
            if atom.kind == Kind::Text
                && atom.extra > 0
                && let Some(note) = self.notes.get(atom.extra as usize - 1)
            {
                notes.push(*note);
            }
        }
        let text_end = if end > begin {
            self.atoms[end - 1].a1
        } else {
            0
        };
        let mut marks = Vec::new();
        if emit {
            self.paint(
                begin,
                content_end,
                start_x,
                extra_per_space,
                height,
                baseline,
                tabs,
                &mut marks,
            );
        }
        let fit = if props.rule == LineRule::Auto && props.line >= 1.0 && self.grid.is_none() {
            natural.min(height)
        } else {
            height
        };
        Line {
            marks,
            height,
            fit,
            text_end,
            end: if end >= self.atoms.len() && end_kind == LineEnd::Wrap {
                LineEnd::Last
            } else {
                end_kind
            },
            notes,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        begin: usize,
        end: usize,
        start_x: f32,
        extra_per_space: f32,
        height: f32,
        baseline: f32,
        tabs: &[(usize, f32, Leader)],
        out: &mut Vec<Item>,
    ) {
        if end <= begin {
            return;
        }
        // Visual order of the atoms by their bidi levels.
        let levels: Vec<u8> = (begin..end)
            .map(|k| {
                let atom = &self.atoms[k];
                if matches!(atom.kind, Kind::Text | Kind::Space) {
                    self.items[atom.item as usize].level
                } else {
                    u8::from(self.para.props.bidi)
                }
            })
            .collect();
        let order = visual_order(&levels);
        let mut x = start_x;
        let mut back = Vec::new();
        let mut front = Vec::new();
        let mut lines = Vec::new();
        let mut piece: Option<Piece> = None;
        let mut guides: Vec<(usize, f32, f32)> = Vec::new();
        let flush = |piece: &mut Option<Piece>,
                     back: &mut Vec<Item>,
                     front: &mut Vec<Item>,
                     lines: &mut Vec<Item>,
                     this: &Self| {
            if let Some(done) = piece.take() {
                this.finish_piece(done, height, baseline, back, front, lines);
            }
        };
        for &position in &order {
            let k = begin + position;
            let atom = &self.atoms[k];
            let width = match atom.kind {
                Kind::Tab => tabs
                    .iter()
                    .find(|(at, _, _)| *at == k)
                    .map_or(0.0, |(_, w, _)| *w),
                Kind::Space => atom.width + extra_per_space,
                Kind::Text if extra_per_space != 0.0 && self.wide(k) => {
                    atom.width + extra_per_space
                }
                _ => atom.width,
            };
            match atom.kind {
                Kind::Text | Kind::Space => {
                    let item_index = atom.item;
                    let extend = piece
                        .as_ref()
                        .is_some_and(|p| p.item == item_index && atom.g0 == p.g1);
                    if extend {
                        if let Some(p) = piece.as_mut() {
                            p.add(atom, width, extra_per_space);
                        }
                    } else {
                        flush(&mut piece, &mut back, &mut front, &mut lines, self);
                        let mut p = Piece::new(item_index, x, atom);
                        p.add(atom, width, extra_per_space);
                        piece = Some(p);
                    }
                }
                Kind::Tab => {
                    flush(&mut piece, &mut back, &mut front, &mut lines, self);
                    if let Some((_, w, leader)) = tabs.iter().find(|(at, _, _)| *at == k) {
                        self.leader(*leader, atom, x, *w, baseline, height, &mut front);
                        self.under_tab(atom, (x, *w), baseline, height, &mut back, &mut lines);
                    }
                }
                Kind::Object => {
                    flush(&mut piece, &mut back, &mut front, &mut lines, self);
                    let object = &self.objects[atom.extra as usize];
                    front.push(self.placed(object, x, baseline, height));
                    self.links_over(atom.a0, atom.a1, (x, atom.width), height, &mut lines);
                }
                _ => {}
            }
            if let Some(at) = self.guide_of(atom) {
                match guides.iter_mut().find(|found| found.0 == at) {
                    Some((_, from, to)) => (*from, *to) = (from.min(x), to.max(x + width)),
                    None => guides.push((at, x, x + width)),
                }
            }
            x += width;
        }
        flush(&mut piece, &mut back, &mut front, &mut lines, self);
        for (at, from, to) in guides {
            // Words that go on in the next line have their reading once.
            let guide = &self.para.guides[at];
            let starts = self.atoms[begin..end].iter().any(|a| a.a0 == guide.start);
            if starts {
                front.extend(self.guide_over(at, (from, to), (baseline, height)));
            }
        }
        out.extend(back);
        out.extend(front);
        out.extend(lines);
    }

    fn placed(&self, object: &Obj, x: f32, baseline: f32, height: f32) -> Item {
        let mark = match &object.content {
            Content::Drawing(drawing) => Mark::Drawing {
                drawing: drawing.clone(),
                rect: Rect {
                    x,
                    y: baseline - object.ascent,
                    width: object.width,
                    height: object.ascent,
                },
                text: Vec::new(),
            },
            Content::Math(items) => {
                let mut items = items.clone();
                shift_all(&mut items, x, baseline);
                Mark::Placed {
                    items,
                    to: Affine::IDENTITY,
                    cut: None,
                }
            }
        };
        Item {
            top: 0.0,
            bottom: height,
            mark,
        }
    }

    /// The highlight and the lines of a tab: forms have underlined ones to
    /// write on.
    fn under_tab(
        &self,
        atom: &Atom,
        (x, width): (f32, f32),
        baseline: f32,
        height: f32,
        back: &mut Vec<Item>,
        lines: &mut Vec<Item>,
    ) {
        let item = &self.items[atom.item as usize];
        let Some(style) = &item.own else { return };
        if let Some(fill) = style.highlight.or(style.shade) {
            back.push(filled(x, 0.0, width, height, fill, height));
        }
        let color = style.color.unwrap_or(Color::BLACK);
        text_lines(style, item.size, (x, width), baseline, color, height, lines);
    }

    fn links_over(
        &self,
        from: u32,
        to: u32,
        (x, width): (f32, f32),
        height: f32,
        lines: &mut Vec<Item>,
    ) {
        for (start, end, link) in &self.para.links {
            if *start < to && *end > from {
                lines.push(Item {
                    top: 0.0,
                    bottom: height,
                    mark: Mark::Link {
                        rect: Rect {
                            x,
                            y: 0.0,
                            width,
                            height,
                        },
                        target: link.clone(),
                    },
                });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn leader(
        &self,
        leader: Leader,
        atom: &Atom,
        x: f32,
        width: f32,
        baseline: f32,
        height: f32,
        out: &mut Vec<Item>,
    ) {
        let character = match leader {
            Leader::None => return,
            Leader::Dot => '.',
            Leader::Hyphen => '-',
            Leader::Underscore => '_',
            Leader::MiddleDot => '·',
        };
        let item = &self.items[atom.item as usize];
        let glyphs = item.face.shape_plain(&character.to_string(), false);
        let Some(glyph) = glyphs.first().copied() else {
            return;
        };
        let advance = (glyph.advance * item.size).max(0.5);
        // They sit on a grid so that they line up from one line to the next.
        let start = (x / advance).ceil() * advance;
        let count = ((x + width - start) / advance).floor().max(0.0) as usize;
        if count == 0 || count > 2_000 {
            return;
        }
        let mut run = Vec::with_capacity(count);
        let text: String = std::iter::repeat_n(character, count).collect();
        for n in 0..count {
            run.push(Glyph {
                cluster: n as u32,
                ..glyph
            });
        }
        out.push(Item {
            top: 0.0,
            bottom: height,
            mark: Mark::Glyphs {
                face: item.face.clone(),
                size: item.size,
                x: start,
                y: baseline,
                glyphs: run,
                text,
                color: item
                    .own
                    .as_ref()
                    .and_then(|style| style.color)
                    .unwrap_or(Color::BLACK),
            },
        });
    }

    fn finish_piece(
        &self,
        piece: Piece,
        height: f32,
        baseline: f32,
        back: &mut Vec<Item>,
        front: &mut Vec<Item>,
        lines: &mut Vec<Item>,
    ) {
        let item = &self.items[piece.item as usize];
        let style = if let Some(own) = &item.own {
            Some(own)
        } else if item.style == u32::MAX {
            self.para
                .styles
                .get(self.para.mark as usize)
                .or_else(|| self.para.styles.first())
                .map(|s| &**s)
        } else {
            self.para.styles.get(item.style as usize).map(|s| &**s)
        };
        let Some(style) = style else { return };
        let (lo, hi) = (piece.r0 as usize, piece.r1 as usize);
        let text = item
            .owned
            .as_deref()
            .and_then(|s| s.get(lo..hi))
            .unwrap_or("")
            .to_string();
        let (g0, g1) = (piece.g0 as usize, piece.g1 as usize);
        if g0 == g1 {
            return;
        }
        let mut glyphs: Vec<Glyph> = item.glyphs.get(g0..g1).unwrap_or(&[]).to_vec();
        let scale = style.scale;
        for glyph in &mut glyphs {
            glyph.cluster = glyph.cluster.saturating_sub(lo as u32);
            glyph.advance *= scale;
        }
        // Space the glyphs that stand for spaces and letter-spacing, by
        // changing their advances.
        if piece.extra != 0.0 || style.spacing != 0.0 {
            for glyph in &mut glyphs {
                let character = text
                    .get(glyph.cluster as usize..)
                    .and_then(|t| t.chars().next());
                if character.is_some_and(|c| c == ' ' || c == '\u{3000}' || ideograph(c)) {
                    glyph.advance += piece.extra / item.size.max(0.1);
                }
                if style.spacing != 0.0 {
                    glyph.advance += style.spacing / item.size.max(0.1);
                }
            }
        }
        let area_color = style.shade.or(style.highlight).or(self.paragraph_shade);
        let color = match style.color {
            Some(color) => color,
            None => match area_color {
                Some(fill) if luminance(fill) < 0.35 => Color::WHITE,
                _ => Color::BLACK,
            },
        };
        if let Some(fill) = style.highlight.or(style.shade) {
            back.push(filled(piece.x, 0.0, piece.width, height, fill, height));
        }
        let y = baseline - item.lift;
        let along = (piece.x, piece.width);
        let spot = (piece.x, y);
        self.stress(
            style,
            (&text, &glyphs),
            item.size,
            spot,
            (color, height),
            lines,
        );
        front.push(Item {
            top: 0.0,
            bottom: height,
            mark: Mark::Glyphs {
                face: item.face.clone(),
                size: item.size,
                x: piece.x,
                y,
                glyphs,
                text,
                color,
            },
        });
        text_lines(style, item.size, along, y, color, height, lines);
        self.links_over(piece.a0, piece.a1, along, height, lines);
    }
}

/// How large the marks that stress characters are beside the text.
const STRESS_SIZE: f32 = 0.5;

fn shaped_guide(shared: &Shared, guide: &Guide) -> (Arc<Face>, Vec<Glyph>) {
    let style = &guide.style;
    let first = guide.text.chars().next().unwrap_or(' ');
    let slot = usize::from(script_of(first, false) == Script::East) * 2;
    let mut face = shared.face(&style.fonts[slot], style.bold, style.italic);
    if !face.has(first) {
        face = shared.fonts.with_character(first, &face);
    }
    let glyphs = face.shape_plain(&guide.text, false);
    (face, glyphs)
}

fn filled(x: f32, y: f32, width: f32, height: f32, color: Color, line: f32) -> Item {
    Item {
        top: 0.0,
        bottom: line,
        mark: Mark::Rect {
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            color,
        },
    }
}

/// Lines under and through text with its baseline at `y`.
fn text_lines(
    style: &RunStyle,
    size: f32,
    (x, width): (f32, f32),
    y: f32,
    color: Color,
    height: f32,
    out: &mut Vec<Item>,
) {
    let thick = (size / 18.0).clamp(0.4, 3.0);
    let under = style.underline_color.unwrap_or(color);
    let dash = match style.underline {
        Underline::Dashed => 1,
        Underline::Dotted => 2,
        _ => 0,
    };
    if dash > 0 {
        let y = y + size * 0.1 + thick / 2.0;
        out.push(Item {
            top: 0.0,
            bottom: height,
            mark: Mark::Line {
                from: (x, y),
                to: (x + width, y),
                width: thick,
                color: under,
                dash,
            },
        });
    }
    let mut rule = |offset: f32, weight: f32, color: Color| {
        out.push(filled(x, y + offset, width, weight, color, height));
    };
    match style.underline {
        Underline::None | Underline::Dashed | Underline::Dotted => {}
        Underline::Double => {
            rule(size * 0.1, thick, under);
            rule(size * 0.1 + thick * 2.0, thick, under);
        }
        Underline::Thick => rule(size * 0.1, thick * 2.0, under),
        _ => rule(size * 0.1, thick, under),
    }
    if style.strike {
        rule(-size * 0.3, thick, color);
    }
    if style.dstrike {
        rule(-size * 0.3 - thick, thick, color);
        rule(-size * 0.3 + thick, thick, color);
    }
}

/// Characters as wide as they are high, set without spaces between words.
fn ideograph(character: char) -> bool {
    matches!(u32::from(character), 0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFF60 | 0x20000..=0x3FFFF)
}

/// A run of glyphs of one item on a line, drawn as one piece of text.
struct Piece {
    item: u32,
    x: f32,
    width: f32,
    g0: u32,
    g1: u32,
    r0: u32,
    r1: u32,
    a0: u32,
    a1: u32,
    extra: f32,
}

impl Piece {
    fn new(item: u32, x: f32, atom: &Atom) -> Self {
        Self {
            item,
            x,
            width: 0.0,
            g0: atom.g0,
            g1: atom.g0,
            r0: atom.r0,
            r1: atom.r0,
            a0: atom.a0,
            a1: atom.a0,
            extra: 0.0,
        }
    }

    fn add(&mut self, atom: &Atom, width: f32, extra: f32) {
        if self.g1 == self.g0 {
            self.g0 = atom.g0;
            self.g1 = atom.g1;
            self.r0 = atom.r0;
            self.r1 = atom.r1;
            self.a0 = atom.a0;
            self.a1 = atom.a1;
        } else {
            self.g0 = self.g0.min(atom.g0);
            self.g1 = self.g1.max(atom.g1);
            self.r0 = self.r0.min(atom.r0);
            self.r1 = self.r1.max(atom.r1);
            self.a0 = self.a0.min(atom.a0);
            self.a1 = self.a1.max(atom.a1);
        }
        self.width += width;
        self.extra = extra;
    }
}

/// The order, left to right, in which atoms with these levels are drawn.
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let Some(&highest) = levels.iter().max() else {
        return order;
    };
    let lowest_odd = levels.iter().copied().filter(|l| l % 2 == 1).min();
    let Some(lowest_odd) = lowest_odd else {
        return order;
    };
    let mut level = highest;
    while level >= lowest_odd {
        let mut at = 0;
        while at < order.len() {
            if levels[order[at]] >= level {
                let mut end = at;
                while end < order.len() && levels[order[end]] >= level {
                    end += 1;
                }
                order[at..end].reverse();
                at = end;
            } else {
                at += 1;
            }
        }
        if level == 0 {
            break;
        }
        level -= 1;
    }
    order
}

fn lift_of(style: &RunStyle) -> f32 {
    let base = match style.vert {
        1 => style.size * 0.33,
        -1 => -style.size * 0.14,
        _ => 0.0,
    };
    base + style.position
}

fn effective_size(style: &RunStyle, small: bool, script: Script) -> f32 {
    let mut size = if script == Script::Complex {
        style.size_cs
    } else {
        style.size
    };
    if style.vert != 0 {
        size *= 0.65;
    }
    if small {
        size *= 0.8;
    }
    size.max(0.5)
}

/// How far a line's text may pass the room it has: nothing but the error of
/// adding up indents.
const FIT: f32 = 0.0004;

/// How far these glyphs move the pen. Each advance is cut down to whole parts
/// of 1/4096 point, which is how f-office measured Word to test whether a word
/// fits (quirks.rs, `LineFitUnit`); sums of such parts are exact here too.
fn pen_width(glyphs: &[Glyph], size: f32) -> f32 {
    glyphs
        .iter()
        .map(|g| (g.advance * size * 4096.0 + 0.02).floor() / 4096.0)
        .sum()
}

/// A run style with a numbering level's character properties laid over it.
pub fn overlay(base: &RunStyle, rpr: &super::props::RPr) -> RunStyle {
    let mut style = base.clone();
    if let Some(font) = rpr.fonts[0].clone().or_else(|| rpr.fonts[1].clone()) {
        style.fonts[0] = font.clone();
        style.fonts[1] = font;
    }
    if let Some(size) = rpr.size {
        style.size = size;
    }
    if let Some(bold) = rpr.bold {
        style.bold = bold;
    }
    if let Some(italic) = rpr.italic {
        style.italic = italic;
    }
    if let Some(super::props::Tinted::Rgb(color)) = rpr.color {
        style.color = Some(color);
    }
    if let Some(underline) = rpr.underline {
        style.underline = underline;
    }
    style
}
