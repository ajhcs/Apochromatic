//! Character, paragraph, section and table properties as Word writes them.
//! Every field is optional so that a style, a table style and direct
//! formatting can be laid over one another, the later one winning.

use std::sync::Arc;

use super::model::{Place, Relative};
use super::xml::{Event, Reader, Tag};
use crate::color::{Palette, hex};
use crate::types::Color;

pub type Name = Arc<str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Underline {
    #[default]
    None,
    Single,
    Words,
    Double,
    Thick,
    Dotted,
    Dashed,
    Wavy,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tinted {
    /// `auto`: black on a light fill, white on a dark one.
    Auto,
    Rgb(Color),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RPr {
    pub style: Option<Name>,
    /// Ascii, high ANSI, East Asian and complex script families.
    pub fonts: [Option<Name>; 4],
    pub size: Option<f32>,
    pub size_cs: Option<f32>,
    pub bold: Option<bool>,
    pub bold_cs: Option<bool>,
    pub italic: Option<bool>,
    pub italic_cs: Option<bool>,
    pub caps: Option<bool>,
    pub small_caps: Option<bool>,
    pub strike: Option<bool>,
    pub dstrike: Option<bool>,
    pub vanish: Option<bool>,
    pub underline: Option<Underline>,
    pub underline_color: Option<Tinted>,
    pub color: Option<Tinted>,
    pub highlight: Option<Color>,
    pub shade: Option<Color>,
    /// 1 for superscript, -1 for subscript, 0 for neither.
    pub vert: Option<i8>,
    pub spacing: Option<f32>,
    pub position: Option<f32>,
    pub scale: Option<f32>,
    pub rtl: Option<bool>,
    pub force_cs: Option<bool>,
    pub emphasis: Option<Emphasis>,
    /// On a paragraph mark: a tracked change took it away, which joins the
    /// paragraph to the next.
    pub deleted: bool,
}

macro_rules! over {
    ($self:ident, $other:ident: $($field:ident),*) => {
        $( if $other.$field.is_some() { $self.$field = $other.$field.clone(); } )*
    };
}

impl RPr {
    /// Lays `top` over `self`.
    pub fn over(&mut self, top: &RPr) {
        for slot in 0..4 {
            if top.fonts[slot].is_some() {
                self.fonts[slot] = top.fonts[slot].clone();
            }
        }
        over!(self, top: style, size, size_cs, bold, bold_cs, italic, italic_cs, caps,
            small_caps, strike, dstrike, vanish, underline, underline_color, color, highlight,
            shade, vert, spacing, position, scale, rtl, force_cs, emphasis);
    }

    /// Lays a style's properties over `self`, where bold, italic, caps and
    /// the like switch the setting of the styles before it instead of
    /// replacing it (ECMA-376 17.7.3).
    pub fn toggle_over(&mut self, style: &RPr) {
        macro_rules! flip {
            ($($field:ident),*) => {
                $( if let Some(value) = style.$field {
                    self.$field = Some(match self.$field {
                        Some(before) if value => !before,
                        _ => value,
                    });
                } )*
            };
        }
        flip!(
            bold, bold_cs, italic, italic_cs, caps, small_caps, strike, dstrike, vanish
        );
        let mut rest = style.clone();
        for field in [
            &mut rest.bold,
            &mut rest.bold_cs,
            &mut rest.italic,
            &mut rest.italic_cs,
            &mut rest.caps,
            &mut rest.small_caps,
            &mut rest.strike,
            &mut rest.dstrike,
            &mut rest.vanish,
        ] {
            *field = None;
        }
        self.over(&rest);
    }
}

/// The mark at each character of stressed East Asian text (`w:em`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emphasis {
    None,
    Dot,
    Comma,
    Circle,
    UnderDot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Both,
    Distribute,
    /// The leading and trailing edges, which a right-to-left paragraph
    /// swaps.
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineRule {
    Auto,
    Exact,
    AtLeast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKind {
    Left,
    Center,
    Right,
    Decimal,
    Bar,
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leader {
    None,
    Dot,
    Hyphen,
    Underscore,
    MiddleDot,
}

impl Leader {
    pub fn named(name: &str) -> Self {
        match name {
            "dot" => Self::Dot,
            "hyphen" | "heavy" => Self::Hyphen,
            "underscore" => Self::Underscore,
            "middleDot" => Self::MiddleDot,
            _ => Self::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabStop {
    pub pos: f32,
    pub kind: TabKind,
    pub leader: Leader,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Border {
    /// 0 none, 1 single, 2 double, 3 dashed, 4 dotted, 5 thick.
    pub style: u8,
    pub width: f32,
    pub space: f32,
    pub color: Option<Color>,
}

impl Border {
    pub fn visible(&self) -> bool {
        self.style != 0 && self.width > 0.0
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PPr {
    pub style: Option<Name>,
    pub align: Option<Align>,
    pub ind_start: Option<f32>,
    pub ind_end: Option<f32>,
    pub first_line: Option<f32>,
    pub hanging: Option<f32>,
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub before_auto: Option<bool>,
    pub after_auto: Option<bool>,
    pub line: Option<f32>,
    pub line_rule: Option<LineRule>,
    pub contextual: Option<bool>,
    pub keep_next: Option<bool>,
    pub keep_lines: Option<bool>,
    pub page_break_before: Option<bool>,
    pub widow: Option<bool>,
    pub tabs: Vec<TabStop>,
    pub shade: Option<Color>,
    /// Top, left, bottom, right, between, bar.
    pub borders: [Option<Border>; 6],
    pub outline: Option<u8>,
    pub num: Option<(i64, u8)>,
    pub bidi: Option<bool>,
    pub snap: Option<bool>,
    pub frame: Option<Frame>,
    /// Punctuation may stand past the end of the line.
    pub hang: Option<bool>,
    pub no_line_numbers: Option<bool>,
    pub mark: RPr,
}

/// Where a paragraph or table goes that stands out of the text, which flows
/// around it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// A large first letter, which stands in the text or beside it.
    pub drop: Option<Drop>,
    pub width: Option<f32>,
    pub height: f32,
    pub exact: bool,
    pub h: (Relative, Place),
    pub v: (Relative, Place),
    /// Whether text goes beside it.
    pub wraps: bool,
    /// Distance of the text: top, left, bottom, right.
    pub distance: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drop {
    Text,
    Margin,
}

impl Frame {
    /// From a `w:framePr` or `w:tblpPr`. `keys` name the anchors, places and
    /// alignments across and down.
    fn read(tag: &Tag<'_>, keys: [&str; 6]) -> Self {
        let axis = |anchor: &str, offset: &str, align: &str| {
            let relative = match tag.attr(anchor).as_deref() {
                Some("page") => Relative::Page,
                Some("margin") => Relative::Margin,
                _ if anchor == keys[0] => Relative::Column,
                _ => Relative::Paragraph,
            };
            let place = tag
                .attr(align)
                .and_then(|name| Place::named(&name))
                .unwrap_or_else(|| Place::Offset(twips(tag, offset).unwrap_or(0.0)));
            (relative, place)
        };
        Self {
            drop: None,
            width: None,
            height: 0.0,
            exact: false,
            h: axis(keys[0], keys[1], keys[2]),
            v: axis(keys[3], keys[4], keys[5]),
            wraps: true,
            distance: [0.0; 4],
        }
    }

    /// From a `w:framePr`; `None` when it makes no frame.
    fn of_paragraph(tag: &Tag<'_>) -> Option<Self> {
        let keys = ["hAnchor", "x", "xAlign", "vAnchor", "y", "yAlign"];
        let named = ["wrap", "dropCap", "w", "h"].iter().chain(&keys);
        if !named.into_iter().any(|key| tag.attr(key).is_some()) {
            return None;
        }
        let across = twips(tag, "hSpace").unwrap_or(0.0).clamp(0.0, 200.0);
        let down = twips(tag, "vSpace").unwrap_or(0.0).clamp(0.0, 200.0);
        Some(Self {
            drop: match tag.attr("dropCap").as_deref() {
                Some("drop") => Some(Drop::Text),
                Some("margin") => Some(Drop::Margin),
                _ => None,
            },
            width: twips(tag, "w").filter(|w| *w > 0.0),
            height: twips(tag, "h").unwrap_or(0.0).max(0.0),
            exact: tag.attr("hRule").as_deref() == Some("exact"),
            wraps: tag.attr("wrap").as_deref() != Some("notBeside"),
            distance: [down, across, down, across],
            ..Self::read(tag, keys)
        })
    }

    /// From a `w:tblpPr`.
    fn of_table(tag: &Tag<'_>) -> Self {
        let keys = [
            "horzAnchor",
            "tblpX",
            "tblpXSpec",
            "vertAnchor",
            "tblpY",
            "tblpYSpec",
        ];
        let side = |key: &str| twips(tag, key).unwrap_or(0.0).clamp(0.0, 200.0);
        Self {
            distance: [
                side("topFromText"),
                side("leftFromText"),
                side("bottomFromText"),
                side("rightFromText"),
            ],
            ..Self::read(tag, keys)
        }
    }
}

impl PPr {
    pub fn over(&mut self, top: &PPr) {
        over!(self, top: style, align, ind_start, ind_end, first_line, hanging, before, after,
            before_auto, after_auto, line, line_rule, contextual, keep_next, keep_lines,
            page_break_before, widow, shade, outline, bidi, snap, frame, hang, no_line_numbers);
        if top.num.is_some() {
            self.num = top.num;
        }
        for (slot, border) in top.borders.iter().enumerate() {
            if border.is_some() {
                self.borders[slot] = *border;
            }
        }
        for stop in &top.tabs {
            self.tabs.retain(|own| (own.pos - stop.pos).abs() > 0.05);
            if stop.kind != TabKind::Clear {
                self.tabs.push(*stop);
            }
        }
        self.mark.over(&top.mark);
    }
}

/// How a table or cell width is stated.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Width {
    #[default]
    Auto,
    Points(f32),
    /// A share from 0 to 1 (Word writes fiftieths of a percent).
    Percent(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VMerge {
    Restart,
    Continue,
}

/// How a cell's lines run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Turn {
    #[default]
    None,
    /// Down the page, the first line at the right.
    Right,
    /// Up the page, the first line at the left.
    Left,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TcPr {
    pub width: Width,
    pub span: Option<u32>,
    pub vmerge: Option<VMerge>,
    /// Top, left, bottom, right, then the lines between the rows and between
    /// the columns of the part of a table a style formats.
    pub borders: [Option<Border>; 6],
    pub shade: Option<Color>,
    pub valign: Option<u8>,
    pub no_wrap: bool,
    pub margins: [Option<f32>; 4],
    /// Which way the text is turned.
    pub turn: Turn,
}

impl TcPr {
    pub fn over(&mut self, top: &TcPr) {
        for (slot, border) in top.borders.iter().enumerate() {
            if border.is_some() {
                self.borders[slot] = *border;
            }
        }
        for (slot, margin) in top.margins.iter().enumerate() {
            if margin.is_some() {
                self.margins[slot] = *margin;
            }
        }
        if top.shade.is_some() {
            self.shade = top.shade;
        }
        if top.valign.is_some() {
            self.valign = top.valign;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TblPr {
    pub style: Option<Name>,
    pub width: Width,
    pub align: Option<Align>,
    pub indent: Option<f32>,
    /// Top, left, bottom, right, inside horizontal, inside vertical.
    pub borders: [Option<Border>; 6],
    pub shade: Option<Color>,
    pub fixed: bool,
    pub margins: [Option<f32>; 4],
    pub look: Option<u32>,
    pub row_band: Option<u32>,
    pub col_band: Option<u32>,
    pub bidi: bool,
    pub floating: Option<Frame>,
}

impl TblPr {
    pub fn over(&mut self, top: &TblPr) {
        for (slot, border) in top.borders.iter().enumerate() {
            if border.is_some() {
                self.borders[slot] = *border;
            }
        }
        for (slot, margin) in top.margins.iter().enumerate() {
            if margin.is_some() {
                self.margins[slot] = *margin;
            }
        }
        if top.shade.is_some() {
            self.shade = top.shade;
        }
        if top.row_band.is_some() {
            self.row_band = top.row_band;
        }
        if top.col_band.is_some() {
            self.col_band = top.col_band;
        }
        if top.indent.is_some() {
            self.indent = top.indent;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TrPr {
    pub height: f32,
    pub exact: bool,
    pub cant_split: bool,
    pub header: bool,
    pub grid_before: u32,
    pub grid_after: u32,
    /// A tracked change took the row away.
    pub deleted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakKind {
    NextPage,
    Continuous,
    EvenPage,
    OddPage,
    NextColumn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Header,
    Footer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartWhich {
    Default,
    First,
    Even,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub width: f32,
    pub space: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SectPr {
    pub width: f32,
    pub height: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
    pub header: f32,
    pub footer: f32,
    /// Whether the top and the bottom margin hold even where a header or
    /// footer reaches into the text: a margin below 0 says so.
    pub holds: [bool; 2],
    pub gutter: f32,
    pub columns: u32,
    pub column_space: f32,
    pub equal: bool,
    pub separator: bool,
    pub column_list: Vec<Column>,
    pub kind: BreakKind,
    pub title_page: bool,
    pub parts: Vec<(PartKind, PartWhich, Name)>,
    pub page_start: Option<u32>,
    pub page_format: Option<Name>,
    pub rtl: bool,
    pub vertical_align: u8,
    pub grid_pitch: Option<f32>,
    /// How footnotes and endnotes are numbered here.
    pub notes: [NoteNumbers; 2],
    pub line_numbers: Option<LineNumbers>,
    pub page_borders: Option<PageBorders>,
}

/// What a section or the settings say of the numbers of notes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoteNumbers {
    pub format: Option<Name>,
    pub start: Option<u32>,
    pub restart: Option<Name>,
}

impl NoteNumbers {
    /// Applies one child of `w:footnotePr` or `w:endnotePr`.
    pub fn apply(&mut self, tag: &Tag<'_>) {
        let name = || tag.attr("val").map(|v| Arc::from(v.as_ref()));
        match tag.local() {
            "numFmt" => self.format = name(),
            "numStart" => self.start = tag.int("val").and_then(|v| u32::try_from(v).ok()),
            "numRestart" => self.restart = name(),
            _ => {}
        }
    }
}

/// Numbers beside the lines of a section.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineNumbers {
    /// One line in this many shows its number.
    pub every: u32,
    /// The number before the first.
    pub start: u32,
    pub distance: Option<f32>,
    pub restart: LineRestart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineRestart {
    Page,
    Section,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageBorders {
    /// Top, left, bottom, right.
    pub sides: [Option<Border>; 4],
    /// The distances count from the edge of the page, not from the text.
    pub from_edge: bool,
    /// Shown on the first page of the section, and on the others.
    pub first: bool,
    pub others: bool,
}

impl Default for SectPr {
    fn default() -> Self {
        Self {
            width: 612.0,
            height: 792.0,
            top: 72.0,
            right: 72.0,
            bottom: 72.0,
            left: 72.0,
            header: 36.0,
            footer: 36.0,
            holds: [false; 2],
            gutter: 0.0,
            columns: 1,
            column_space: 36.0,
            equal: true,
            separator: false,
            column_list: Vec::new(),
            kind: BreakKind::NextPage,
            title_page: false,
            parts: Vec::new(),
            page_start: None,
            page_format: None,
            rtl: false,
            vertical_align: 0,
            grid_pitch: None,
            notes: Default::default(),
            line_numbers: None,
            page_borders: None,
        }
    }
}

const TWIP: f32 = 20.0;

pub fn twips(tag: &Tag<'_>, key: &str) -> Option<f32> {
    tag.num(key).map(|value| value / TWIP)
}

/// A theme colour by the name documents use, which spells out what the theme
/// abbreviates.
fn theme_color(theme: &Palette, name: &str) -> Option<Color> {
    theme.named(match name {
        "dark1" => "dk1",
        "light1" => "lt1",
        "dark2" => "dk2",
        "light2" => "lt2",
        "text1" => "tx1",
        "background1" => "bg1",
        "text2" => "tx2",
        "background2" => "bg2",
        "hyperlink" => "hlink",
        "followedHyperlink" => "folHlink",
        other => other,
    })
}

/// A theme font by the name documents use: `minorHAnsi`, `majorEastAsia`.
fn theme_font(theme: &Palette, name: &str) -> Option<Name> {
    let list = if name.starts_with("major") {
        "mj"
    } else {
        "mn"
    };
    let script = if name.ends_with("EastAsia") {
        "ea"
    } else if name.ends_with("Bidi") {
        "cs"
    } else {
        "lt"
    };
    let code = format!("+{list}-{script}");
    let family = theme.typeface(&code);
    (!family.is_empty()).then(|| Arc::from(family))
}

/// A colour attribute (`key`) with its theme alternative.
pub fn tinted(tag: &Tag<'_>, key: &str, theme: &Palette) -> Option<Tinted> {
    if let Some(name) = tag.attr("themeColor") {
        let mut color = theme_color(theme, &name)?;
        let share = |name: &str| {
            tag.attr(name)
                .and_then(|v| u32::from_str_radix(v.trim(), 16).ok())
        };
        // Beside a changed theme colour stands what Word made of it.
        if (share("themeTint").is_some() || share("themeShade").is_some())
            && let Some(found) = tag.attr(key).and_then(|text| hex(&text))
        {
            return Some(Tinted::Rgb(found));
        }
        if let Some(tint) = share("themeTint") {
            color = mix(Color::WHITE, color, tint as f32 / 255.0);
        }
        if let Some(shade) = share("themeShade") {
            color = mix(Color::BLACK, color, shade as f32 / 255.0);
        }
        return Some(Tinted::Rgb(color));
    }
    let text = tag.attr(key)?;
    if text.trim().eq_ignore_ascii_case("auto") {
        return Some(Tinted::Auto);
    }
    hex(&text).map(Tinted::Rgb)
}

/// `a` where `share` is 0 and `b` where it is 1.
pub fn mix(a: Color, b: Color, share: f32) -> Color {
    let share = share.clamp(0.0, 1.0);
    let part = |x: f32, y: f32| x + (y - x) * share;
    Color::rgb(
        part(a.red, b.red),
        part(a.green, b.green),
        part(a.blue, b.blue),
    )
}

/// Stands for a shading that is stated and has no colour.
const NO_SHADE: Color = Color {
    alpha: 0.0,
    ..Color::WHITE
};

/// The colour, if there is one to be seen.
pub fn seen(shade: Option<Color>) -> Option<Color> {
    shade.filter(|color| color.alpha > 0.0)
}

/// The colour behind text or a cell. One stated as none is
/// [`NO_SHADE`]: it takes away what a style says.
fn shading(tag: &Tag<'_>, theme: &Palette) -> Option<Color> {
    let pattern = tag.attr("val").unwrap_or_default();
    let fill = tag.attr("fill").and_then(|text| hex(&text));
    let fill = match tag.attr("themeFill") {
        Some(name) => theme_color(theme, &name)
            .map(|mut color| {
                let share = |name: &str| {
                    tag.attr(name)
                        .and_then(|v| u32::from_str_radix(v.trim(), 16).ok())
                };
                let changed = share("themeFillTint").or(share("themeFillShade"));
                if let (Some(_), Some(found)) = (changed, fill) {
                    return found;
                }
                if let Some(tint) = share("themeFillTint") {
                    color = mix(Color::WHITE, color, tint as f32 / 255.0);
                }
                if let Some(shade) = share("themeFillShade") {
                    color = mix(Color::BLACK, color, shade as f32 / 255.0);
                }
                color
            })
            .or(fill),
        None => fill,
    };
    let ink = match tinted(tag, "color", theme) {
        Some(Tinted::Rgb(color)) => color,
        _ => Color::BLACK,
    };
    match pattern.trim() {
        "nil" => Some(NO_SHADE),
        "solid" => Some(ink),
        "clear" | "" => fill.or(Some(NO_SHADE)),
        other => {
            let percent = other
                .strip_prefix("pct")
                .and_then(|n| n.parse::<f32>().ok());
            let percent = percent.or(other.contains("tripe").then_some(50.0));
            let base = fill.unwrap_or(Color::WHITE);
            percent.map(|p| mix(base, ink, p / 100.0)).or(fill)
        }
    }
}

fn border(tag: &Tag<'_>, theme: &Palette) -> Border {
    let style = match tag.attr("val").as_deref().unwrap_or("none") {
        "nil" | "none" => 0,
        "double" | "triple" | "thinThickSmallGap" | "thickThinSmallGap" | "thinThickMediumGap"
        | "thickThinMediumGap" | "thinThickLargeGap" | "thickThinLargeGap" => 2,
        "dashed" | "dashSmallGap" | "dotDash" | "dotDotDash" | "dashDotStroked" => 3,
        "dotted" => 4,
        "thick" => 5,
        _ => 1,
    };
    let width = (tag.num("sz").unwrap_or(4.0) / 8.0).clamp(0.0, 12.0);
    let color = match tinted(tag, "color", theme) {
        Some(Tinted::Rgb(color)) => Some(color),
        _ => None,
    };
    Border {
        style,
        width: match style {
            // The size is that of each line, and of the gap between them.
            2 if tag.attr("val").as_deref() == Some("double") => width * 3.0,
            5 => width.max(1.5),
            _ => width,
        },
        space: tag.num("space").unwrap_or(0.0).clamp(0.0, 31.0),
        color,
    }
}

fn font_slot(tag: &Tag<'_>, theme: &Palette, plain: &str, themed: &str) -> Option<Name> {
    if let Some(family) = tag.attr(themed).and_then(|name| theme_font(theme, &name)) {
        return Some(family);
    }
    let value = tag.attr(plain)?;
    let value = value.trim();
    (!value.is_empty()).then(|| Arc::from(value))
}

fn on_value(tag: &Tag<'_>, key: &str) -> Option<bool> {
    tag.attr(key)
        .map(|v| matches!(v.trim(), "1" | "true" | "on"))
}

/// Applies one child of `w:rPr`.
pub fn apply_rpr(rpr: &mut RPr, tag: &Tag<'_>, theme: &Palette) {
    match tag.local() {
        "rStyle" => rpr.style = tag.attr("val").map(|v| Arc::from(v.as_ref())),
        "rFonts" => {
            let slots = [
                ("ascii", "asciiTheme"),
                ("hAnsi", "hAnsiTheme"),
                ("eastAsia", "eastAsiaTheme"),
                ("cs", "cstheme"),
            ];
            for (slot, (plain, themed)) in slots.into_iter().enumerate() {
                if let Some(found) = font_slot(tag, theme, plain, themed) {
                    rpr.fonts[slot] = Some(found);
                }
            }
        }
        "sz" => rpr.size = tag.num("val").map(|v| v / 2.0).filter(|v| *v > 0.0),
        "szCs" => rpr.size_cs = tag.num("val").map(|v| v / 2.0).filter(|v| *v > 0.0),
        "b" => rpr.bold = Some(tag.on("val")),
        "bCs" => rpr.bold_cs = Some(tag.on("val")),
        "i" => rpr.italic = Some(tag.on("val")),
        "iCs" => rpr.italic_cs = Some(tag.on("val")),
        "caps" => rpr.caps = Some(tag.on("val")),
        "smallCaps" => rpr.small_caps = Some(tag.on("val")),
        "strike" => rpr.strike = Some(tag.on("val")),
        "dstrike" => rpr.dstrike = Some(tag.on("val")),
        "em" => {
            rpr.emphasis = Some(match tag.attr("val").as_deref().unwrap_or("none") {
                "dot" => Emphasis::Dot,
                "comma" => Emphasis::Comma,
                "circle" => Emphasis::Circle,
                "underDot" => Emphasis::UnderDot,
                _ => Emphasis::None,
            });
        }
        "vanish" => rpr.vanish = Some(tag.on("val")),
        "u" => {
            rpr.underline = Some(match tag.attr("val").as_deref().unwrap_or("single") {
                "none" => Underline::None,
                "words" => Underline::Words,
                "double" => Underline::Double,
                "thick" | "dashedHeavy" | "dottedHeavy" | "dashDotHeavy" | "wavyHeavy" => {
                    Underline::Thick
                }
                "dotted" => Underline::Dotted,
                "dash" | "dashLong" | "dotDash" | "dotDotDash" => Underline::Dashed,
                "wave" | "wavyDouble" => Underline::Wavy,
                _ => Underline::Single,
            });
            rpr.underline_color = tinted(tag, "color", theme);
        }
        "color" => rpr.color = tinted(tag, "val", theme),
        "highlight" => {
            rpr.highlight = match tag.attr("val").as_deref().unwrap_or("none") {
                "yellow" => Some(Color::rgb(1.0, 1.0, 0.0)),
                "green" => Some(Color::rgb(0.0, 1.0, 0.0)),
                "cyan" => Some(Color::rgb(0.0, 1.0, 1.0)),
                "magenta" => Some(Color::rgb(1.0, 0.0, 1.0)),
                "blue" => Some(Color::rgb(0.0, 0.0, 1.0)),
                "red" => Some(Color::rgb(1.0, 0.0, 0.0)),
                "darkBlue" => Some(Color::rgb(0.0, 0.0, 0.5)),
                "darkCyan" => Some(Color::rgb(0.0, 0.5, 0.5)),
                "darkGreen" => Some(Color::rgb(0.0, 0.5, 0.0)),
                "darkMagenta" => Some(Color::rgb(0.5, 0.0, 0.5)),
                "darkRed" => Some(Color::rgb(0.5, 0.0, 0.0)),
                "darkYellow" => Some(Color::rgb(0.5, 0.5, 0.0)),
                "darkGray" => Some(Color::rgb(0.5, 0.5, 0.5)),
                "lightGray" => Some(Color::rgb(0.75, 0.75, 0.75)),
                "black" => Some(Color::BLACK),
                "white" => Some(Color::WHITE),
                _ => None,
            }
        }
        "shd" => rpr.shade = shading(tag, theme),
        "vertAlign" => {
            rpr.vert = Some(match tag.attr("val").as_deref() {
                Some("superscript") => 1,
                Some("subscript") => -1,
                _ => 0,
            })
        }
        "spacing" => rpr.spacing = twips(tag, "val"),
        "position" => rpr.position = tag.num("val").map(|v| v / 2.0),
        "w" => {
            let share = tag.attr("val").and_then(|v| {
                let share = v.trim().trim_end_matches('%').parse::<f32>().ok()?;
                share.is_finite().then_some(share)
            });
            rpr.scale = share.map(|v| (v / 100.0).clamp(0.2, 6.0));
        }
        "rtl" => rpr.rtl = Some(tag.on("val")),
        "cs" => rpr.force_cs = Some(tag.on("val")),
        "del" | "moveFrom" => rpr.deleted = true,
        _ => {}
    }
}

/// Reads a `w:rPr` whose start tag was just read, through its end.
pub fn parse_rpr(reader: &mut Reader<'_>, theme: &Palette) -> RPr {
    let mut rpr = RPr::default();
    let mut depth = 1;
    loop {
        match reader.next() {
            Event::Empty(tag) => apply_rpr(&mut rpr, &tag, theme),
            Event::Start(tag) => {
                // A recorded change of the properties holds the old ones.
                if matches!(
                    tag.local(),
                    "rPrChange" | "ins" | "del" | "moveFrom" | "moveTo"
                ) {
                    apply_rpr(&mut rpr, &tag, theme);
                    reader.skip();
                } else {
                    depth += 1;
                    apply_rpr(&mut rpr, &tag, theme);
                }
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return rpr;
                }
            }
            Event::Eof => return rpr,
            Event::Text(_) => {}
        }
    }
}

fn parse_tabs(reader: &mut Reader<'_>, stops: &mut Vec<TabStop>) {
    loop {
        match reader.next() {
            Event::Empty(tag) | Event::Start(tag) if tag.local() == "tab" => {
                let kind = match tag.attr("val").as_deref().unwrap_or("left") {
                    "center" => TabKind::Center,
                    "right" | "end" => TabKind::Right,
                    "decimal" => TabKind::Decimal,
                    "bar" => TabKind::Bar,
                    "clear" => TabKind::Clear,
                    _ => TabKind::Left,
                };
                let leader = tag
                    .attr("leader")
                    .map_or(Leader::None, |name| Leader::named(&name));
                if let Some(pos) = twips(&tag, "pos") {
                    stops.push(TabStop { pos, kind, leader });
                }
            }
            Event::End(name) if name.ends_with("tabs") => return,
            Event::Eof => return,
            _ => {}
        }
    }
}

/// Reads the sides inside a border element, up to its end tag.
fn parse_sides(
    reader: &mut Reader<'_>,
    theme: &Palette,
    end: &str,
    names: &[&[&str]],
    out: &mut [Option<Border>],
) {
    loop {
        match reader.next() {
            Event::Empty(tag) | Event::Start(tag) => {
                let local = tag.local();
                if let Some(slot) = names.iter().position(|set| set.contains(&local))
                    && let Some(place) = out.get_mut(slot)
                {
                    *place = Some(border(&tag, theme));
                }
            }
            Event::End(name) if name.ends_with(end) => return,
            Event::Eof => return,
            _ => {}
        }
    }
}

const SIDES: [&[&str]; 4] = [&["top"], &["left", "start"], &["bottom"], &["right", "end"]];

const TABLE_SIDES: [&[&str]; 6] = [
    &["top"],
    &["left", "start"],
    &["bottom"],
    &["right", "end"],
    &["insideH"],
    &["insideV"],
];

/// Reads a `w:pPr` whose start tag was just read, through its end. A section
/// that ends with the paragraph comes back beside it.
pub fn parse_ppr(reader: &mut Reader<'_>, theme: &Palette) -> (PPr, Option<SectPr>) {
    let mut ppr = PPr::default();
    let mut section = None;
    loop {
        let (tag, start) = match reader.next() {
            Event::Empty(tag) => (tag, false),
            Event::Start(tag) => (tag, true),
            Event::End(_) | Event::Eof => return (ppr, section),
            Event::Text(_) => continue,
        };
        match tag.local() {
            "pStyle" => ppr.style = tag.attr("val").map(|v| Arc::from(v.as_ref())),
            "jc" => {
                ppr.align = Some(match tag.attr("val").as_deref().unwrap_or("left") {
                    "center" => Align::Center,
                    "right" => Align::End,
                    "both" | "justify" | "mediumKashida" | "highKashida" | "lowKashida"
                    | "thaiDistribute" => Align::Both,
                    "distribute" => Align::Distribute,
                    "end" => Align::End,
                    _ => Align::Start,
                })
            }
            "ind" => {
                if let Some(v) = twips(&tag, "start").or_else(|| twips(&tag, "left")) {
                    ppr.ind_start = Some(v);
                }
                if let Some(v) = twips(&tag, "end").or_else(|| twips(&tag, "right")) {
                    ppr.ind_end = Some(v);
                }
                if let Some(v) = twips(&tag, "firstLine") {
                    ppr.first_line = Some(v);
                    ppr.hanging = Some(0.0);
                }
                if let Some(v) = twips(&tag, "hanging") {
                    ppr.hanging = Some(v);
                    ppr.first_line = Some(0.0);
                }
            }
            "spacing" => {
                if let Some(v) = twips(&tag, "before") {
                    ppr.before = Some(v);
                }
                if let Some(v) = twips(&tag, "after") {
                    ppr.after = Some(v);
                }
                if let Some(v) = on_value(&tag, "beforeAutospacing") {
                    ppr.before_auto = Some(v);
                }
                if let Some(v) = on_value(&tag, "afterAutospacing") {
                    ppr.after_auto = Some(v);
                }
                if let Some(v) = tag.num("line") {
                    let rule = match tag.attr("lineRule").as_deref() {
                        Some("exact") => LineRule::Exact,
                        Some("atLeast") => LineRule::AtLeast,
                        _ => LineRule::Auto,
                    };
                    ppr.line_rule = Some(rule);
                    ppr.line = Some(if rule == LineRule::Auto {
                        v / 240.0
                    } else {
                        v / TWIP
                    });
                }
            }
            "contextualSpacing" => ppr.contextual = Some(tag.on("val")),
            "keepNext" => ppr.keep_next = Some(tag.on("val")),
            "keepLines" => ppr.keep_lines = Some(tag.on("val")),
            "pageBreakBefore" => ppr.page_break_before = Some(tag.on("val")),
            "widowControl" => ppr.widow = Some(tag.on("val")),
            "shd" => ppr.shade = shading(&tag, theme),
            "outlineLvl" => {
                ppr.outline = tag
                    .int("val")
                    .and_then(|v| u8::try_from(v).ok())
                    .filter(|v| *v < 9)
            }
            "bidi" => ppr.bidi = Some(tag.on("val")),
            "snapToGrid" => ppr.snap = Some(tag.on("val")),
            "framePr" => ppr.frame = Frame::of_paragraph(&tag),
            "overflowPunct" => ppr.hang = Some(tag.on("val")),
            "suppressLineNumbers" => ppr.no_line_numbers = Some(tag.on("val")),
            "tabs" if start => parse_tabs(reader, &mut ppr.tabs),
            "pBdr" if start => {
                let names: [&[&str]; 6] = [
                    &["top"],
                    &["left", "start"],
                    &["bottom"],
                    &["right", "end"],
                    &["between"],
                    &["bar"],
                ];
                parse_sides(reader, theme, "pBdr", &names, &mut ppr.borders);
            }
            "numPr" if start => {
                let (mut id, mut level) = (None, 0u8);
                loop {
                    match reader.next() {
                        Event::Empty(inner) | Event::Start(inner) => match inner.local() {
                            "numId" => id = inner.int("val"),
                            "ilvl" => {
                                level = inner
                                    .int("val")
                                    .and_then(|v| u8::try_from(v).ok())
                                    .unwrap_or(0)
                                    .min(8)
                            }
                            _ => {}
                        },
                        Event::End(name) if name.ends_with("numPr") => break,
                        Event::Eof => break,
                        _ => {}
                    }
                }
                if let Some(id) = id {
                    ppr.num = Some((id, level));
                }
            }
            "rPr" if start => ppr.mark = parse_rpr(reader, theme),
            "sectPr" if start => section = Some(parse_sectpr(reader, theme)),
            "sectPr" => section = Some(SectPr::default()),
            _ => {
                if start {
                    reader.skip();
                }
            }
        }
    }
}

/// Reads a `w:sectPr` whose start tag was just read, through its end.
pub fn parse_sectpr(reader: &mut Reader<'_>, theme: &Palette) -> SectPr {
    let mut section = SectPr::default();
    loop {
        let (tag, start) = match reader.next() {
            Event::Empty(tag) => (tag, false),
            Event::Start(tag) => (tag, true),
            Event::End(name) if name.ends_with("sectPr") => break,
            Event::Eof => break,
            Event::End(_) | Event::Text(_) => continue,
        };
        match tag.local() {
            "pgSz" => {
                if let Some(w) = twips(&tag, "w").filter(|v| *v >= 36.0) {
                    section.width = w.min(5000.0);
                }
                if let Some(h) = twips(&tag, "h").filter(|v| *v >= 36.0) {
                    section.height = h.min(5000.0);
                }
            }
            "pgMar" => {
                let pairs = [
                    ("top", &mut section.top),
                    ("right", &mut section.right),
                    ("bottom", &mut section.bottom),
                    ("left", &mut section.left),
                    ("header", &mut section.header),
                    ("footer", &mut section.footer),
                    ("gutter", &mut section.gutter),
                ];
                for (key, slot) in pairs {
                    if let Some(v) = twips(&tag, key) {
                        *slot = v.clamp(-3000.0, 3000.0);
                    }
                }
                section.holds = [section.top < 0.0, section.bottom < 0.0];
                section.top = section.top.abs();
                section.bottom = section.bottom.abs();
            }
            "cols" => {
                section.columns = tag
                    .int("num")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(1)
                    .clamp(1, 45);
                if let Some(v) = twips(&tag, "space") {
                    section.column_space = v;
                }
                section.equal = tag.on("equalWidth");
                section.separator = on_value(&tag, "sep").unwrap_or(false);
            }
            "col" => {
                if let Some(width) = twips(&tag, "w") {
                    section.column_list.push(Column {
                        width,
                        space: twips(&tag, "space").unwrap_or(0.0),
                    });
                }
            }
            "type" => {
                section.kind = match tag.attr("val").as_deref() {
                    Some("continuous") => BreakKind::Continuous,
                    Some("evenPage") => BreakKind::EvenPage,
                    Some("oddPage") => BreakKind::OddPage,
                    Some("nextColumn") => BreakKind::NextColumn,
                    _ => BreakKind::NextPage,
                }
            }
            "titlePg" => section.title_page = tag.on("val"),
            "headerReference" | "footerReference" => {
                let kind = if tag.local() == "headerReference" {
                    PartKind::Header
                } else {
                    PartKind::Footer
                };
                let which = match tag.attr("type").as_deref() {
                    Some("first") => PartWhich::First,
                    Some("even") => PartWhich::Even,
                    _ => PartWhich::Default,
                };
                if let Some(id) = tag.attr("r:id") {
                    section.parts.push((kind, which, Arc::from(id.as_ref())));
                }
            }
            "pgNumType" => {
                section.page_start = tag.int("start").and_then(|v| u32::try_from(v).ok());
                section.page_format = tag.attr("fmt").map(|v| Arc::from(v.as_ref()));
            }
            "bidi" => section.rtl = tag.on("val"),
            "vAlign" => {
                section.vertical_align = match tag.attr("val").as_deref() {
                    Some("center") => 1,
                    Some("bottom") => 2,
                    Some("both") => 3,
                    _ => 0,
                }
            }
            "docGrid" => {
                let kind = tag.attr("type");
                if matches!(
                    kind.as_deref(),
                    Some("lines" | "linesAndChars" | "snapToChars")
                ) {
                    section.grid_pitch = twips(&tag, "linePitch").filter(|v| *v > 1.0);
                }
            }
            "footnotePr" | "endnotePr" if start => {
                let kind = usize::from(tag.local() == "endnotePr");
                loop {
                    match reader.next() {
                        Event::Empty(child) => section.notes[kind].apply(&child),
                        Event::Start(_) => reader.skip(),
                        Event::End(_) | Event::Eof => break,
                        Event::Text(_) => {}
                    }
                }
            }
            "lnNumType" => {
                let count = |key: &str| tag.int(key).and_then(|v| u32::try_from(v).ok());
                section.line_numbers = Some(LineNumbers {
                    every: count("countBy").unwrap_or(1).max(1),
                    start: count("start").unwrap_or(0),
                    distance: twips(&tag, "distance").filter(|d| *d > 0.0),
                    restart: match tag.attr("restart").as_deref() {
                        Some("newSection") => LineRestart::Section,
                        Some("continuous") => LineRestart::Never,
                        _ => LineRestart::Page,
                    },
                });
            }
            "pgBorders" if start => {
                let mut sides = [None; 4];
                parse_sides(reader, theme, "pgBorders", &SIDES, &mut sides);
                let display = tag.attr("display");
                section.page_borders = Some(PageBorders {
                    sides,
                    from_edge: tag.attr("offsetFrom").as_deref() == Some("page"),
                    first: display.as_deref() != Some("notFirstPage"),
                    others: display.as_deref() != Some("firstPage"),
                });
            }
            _ => {
                if start {
                    reader.skip();
                }
            }
        }
    }
    section
}

/// Reads a `w:tblPr` whose start tag was just read, through its end.
pub fn parse_tblpr(reader: &mut Reader<'_>, theme: &Palette) -> TblPr {
    let mut pr = TblPr::default();
    loop {
        let (tag, start) = match reader.next() {
            Event::Empty(tag) => (tag, false),
            Event::Start(tag) => (tag, true),
            Event::End(name) if name.ends_with("tblPr") => return pr,
            Event::Eof => return pr,
            _ => continue,
        };
        match tag.local() {
            "tblStyle" => pr.style = tag.attr("val").map(|v| Arc::from(v.as_ref())),
            "tblW" => pr.width = width_of(&tag),
            "jc" => {
                pr.align = Some(match tag.attr("val").as_deref() {
                    Some("center") => Align::Center,
                    Some("right" | "end") => Align::Right,
                    _ => Align::Left,
                })
            }
            "tblInd" => pr.indent = twips(&tag, "w"),
            "tblLayout" => pr.fixed = tag.attr("type").as_deref() == Some("fixed"),
            "tblLook" => {
                let mut bits = tag
                    .attr("val")
                    .and_then(|v| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok())
                    .unwrap_or(0);
                for (key, bit) in [
                    ("firstRow", 0x20),
                    ("lastRow", 0x40),
                    ("firstColumn", 0x80),
                    ("lastColumn", 0x100),
                    ("noHBand", 0x200),
                    ("noVBand", 0x400),
                ] {
                    match on_value(&tag, key) {
                        Some(true) => bits |= bit,
                        Some(false) => bits &= !bit,
                        None => {}
                    }
                }
                pr.look = Some(bits);
            }
            "tblStyleRowBandSize" => {
                pr.row_band = tag.int("val").and_then(|v| u32::try_from(v).ok())
            }
            "tblStyleColBandSize" => {
                pr.col_band = tag.int("val").and_then(|v| u32::try_from(v).ok())
            }
            "bidiVisual" => pr.bidi = tag.on("val"),
            "tblpPr" => pr.floating = Some(Frame::of_table(&tag)),
            "shd" => pr.shade = shading(&tag, theme),
            "tblBorders" if start => {
                parse_sides(reader, theme, "tblBorders", &TABLE_SIDES, &mut pr.borders);
            }
            "tblCellMar" if start => {
                let mut sides = [None; 4];
                parse_margins(reader, "tblCellMar", &mut sides);
                pr.margins = sides;
            }
            _ => {
                if start {
                    reader.skip();
                }
            }
        }
    }
}

fn parse_margins(reader: &mut Reader<'_>, end: &str, out: &mut [Option<f32>; 4]) {
    loop {
        match reader.next() {
            Event::Empty(inner) | Event::Start(inner) => {
                let local = inner.local();
                if let Some(slot) = SIDES.iter().position(|set| set.contains(&local)) {
                    out[slot] = twips(&inner, "w");
                }
            }
            Event::End(name) if name.ends_with(end) => return,
            Event::Eof => return,
            _ => {}
        }
    }
}

pub fn width_of(tag: &Tag<'_>) -> Width {
    let Some(value) = tag.num("w") else {
        return Width::Auto;
    };
    match tag.attr("type").as_deref() {
        Some("pct") => Width::Percent((value / 5000.0).clamp(0.0, 5.0)),
        Some("dxa") | None => Width::Points(value / TWIP),
        _ => Width::Auto,
    }
}

/// Reads a `w:tcPr` whose start tag was just read, through its end.
pub fn parse_tcpr(reader: &mut Reader<'_>, theme: &Palette) -> TcPr {
    let mut pr = TcPr::default();
    loop {
        let (tag, start) = match reader.next() {
            Event::Empty(tag) => (tag, false),
            Event::Start(tag) => (tag, true),
            Event::End(name) if name.ends_with("tcPr") => return pr,
            Event::Eof => return pr,
            _ => continue,
        };
        match tag.local() {
            "tcW" => pr.width = width_of(&tag),
            "gridSpan" => {
                pr.span = tag
                    .int("val")
                    .and_then(|v| u32::try_from(v).ok())
                    .map(|v| v.clamp(1, 1000))
            }
            "vMerge" => {
                pr.vmerge = Some(if tag.attr("val").as_deref() == Some("restart") {
                    VMerge::Restart
                } else {
                    VMerge::Continue
                })
            }
            "vAlign" => {
                pr.valign = Some(match tag.attr("val").as_deref() {
                    Some("center") => 1,
                    Some("bottom") => 2,
                    _ => 0,
                })
            }
            "noWrap" => pr.no_wrap = tag.on("val"),
            "textDirection" => {
                pr.turn = match tag.attr("val").as_deref() {
                    Some("btLr" | "lr") => Turn::Left,
                    Some("tbRl" | "tbRlV" | "tbLrV" | "rl" | "rlV" | "lrV") => Turn::Right,
                    _ => Turn::None,
                }
            }
            "shd" => pr.shade = shading(&tag, theme),
            "tcBorders" if start => {
                parse_sides(reader, theme, "tcBorders", &TABLE_SIDES, &mut pr.borders);
            }
            "tcMar" if start => parse_margins(reader, "tcMar", &mut pr.margins),
            _ => {
                if start {
                    reader.skip();
                }
            }
        }
    }
}

/// Reads a `w:trPr` whose start tag was just read, through its end.
pub fn parse_trpr(reader: &mut Reader<'_>) -> TrPr {
    let mut pr = TrPr::default();
    loop {
        let (tag, start) = match reader.next() {
            Event::Empty(tag) => (tag, false),
            Event::Start(tag) => (tag, true),
            Event::End(name) if name.ends_with("trPr") => return pr,
            Event::Eof => return pr,
            _ => continue,
        };
        match tag.local() {
            "trHeight" => {
                pr.height = twips(&tag, "val").unwrap_or(0.0).max(0.0);
                pr.exact = tag.attr("hRule").as_deref() == Some("exact");
            }
            "del" => {
                pr.deleted = true;
                if start {
                    reader.skip();
                }
            }
            "cantSplit" => pr.cant_split = tag.on("val"),
            "tblHeader" => pr.header = tag.on("val"),
            "gridBefore" => {
                pr.grid_before = tag
                    .int("val")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0)
                    .min(1000)
            }
            "gridAfter" => {
                pr.grid_after = tag
                    .int("val")
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0)
                    .min(1000)
            }
            _ => {
                if start {
                    reader.skip();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rpr(xml: &str) -> RPr {
        let mut reader = Reader::new(xml);
        reader.next();
        parse_rpr(&mut reader, &Palette::default())
    }

    #[test]
    fn character_properties_read_sizes_in_points_and_switches() {
        let r = rpr(
            r#"<w:rPr><w:b/><w:i w:val="0"/><w:sz w:val="23"/><w:color w:val="FF0000"/><w:u w:val="double"/></w:rPr>"#,
        );
        assert_eq!(r.bold, Some(true));
        assert_eq!(r.italic, Some(false));
        assert_eq!(r.size, Some(11.5));
        assert_eq!(r.underline, Some(Underline::Double));
        assert_eq!(r.color, Some(Tinted::Rgb(Color::rgb(1.0, 0.0, 0.0))));
    }

    #[test]
    fn a_style_switches_bold_where_an_earlier_style_set_it() {
        let mut base = RPr {
            bold: Some(true),
            ..RPr::default()
        };
        base.toggle_over(&RPr {
            bold: Some(true),
            ..RPr::default()
        });
        assert_eq!(base.bold, Some(false));
        let mut plain = RPr::default();
        plain.toggle_over(&RPr {
            bold: Some(true),
            size: Some(9.0),
            ..RPr::default()
        });
        assert_eq!((plain.bold, plain.size), (Some(true), Some(9.0)));
    }

    #[test]
    fn paragraph_properties_read_indents_spacing_and_a_section() {
        let mut reader = Reader::new(
            r#"<w:pPr><w:ind w:left="720" w:hanging="360"/><w:spacing w:before="120" w:line="360" w:lineRule="auto"/><w:tabs><w:tab w:val="right" w:leader="dot" w:pos="9000"/></w:tabs><w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:cols w:num="2" w:space="720"/></w:sectPr></w:pPr>"#,
        );
        reader.next();
        let (ppr, section) = parse_ppr(&mut reader, &Palette::default());
        assert_eq!((ppr.ind_start, ppr.hanging), (Some(36.0), Some(18.0)));
        assert_eq!((ppr.before, ppr.line), (Some(6.0), Some(1.5)));
        assert_eq!(ppr.tabs[0].pos, 450.0);
        assert_eq!(section.unwrap().columns, 2);
    }

    #[test]
    fn tab_stops_cleared_by_a_later_layer_are_removed() {
        let mut base = PPr::default();
        base.tabs.push(TabStop {
            pos: 100.0,
            kind: TabKind::Left,
            leader: Leader::None,
        });
        let mut top = PPr::default();
        top.tabs.push(TabStop {
            pos: 100.0,
            kind: TabKind::Clear,
            leader: Leader::None,
        });
        base.over(&top);
        assert!(base.tabs.is_empty());
    }
}
