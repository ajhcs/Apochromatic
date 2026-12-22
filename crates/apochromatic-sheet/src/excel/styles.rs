//! Fonts, fills, borders, number formats and colors from `styles.xml` and the
//! theme. `apochromatic-office` has its own color code, but this crate does not depend
//! on it, so the little that sheets need is here.

use std::collections::HashMap;
use std::sync::Arc;

use super::format::{self, Format};
use super::xml::{self, Next, Tag, attr, parse_f64, parse_u32, unescape_into};
use crate::{Align, Borders, Edge, Rgb, Style, StyleId, UsualText, VerticalAlign};

const MAX_XFS: usize = 250_000;
const MAX_ITEMS: usize = 100_000;
/// Excel stops at 31 characters.
const MAX_NAME: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Base {
    Rgb(Rgb),
    Theme(u8),
    Indexed(u8),
    Auto,
}

/// A color as the file names it, to be resolved with the theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Color {
    base: Base,
    tint: f32,
}

impl Color {
    pub(crate) fn from_attrs(attrs: &[u8]) -> Option<Self> {
        let tint = attr(attrs, b"tint")
            .and_then(parse_f64)
            .unwrap_or(0.0)
            .clamp(-1.0, 1.0) as f32;
        let base = if let Some(rgb) = attr(attrs, b"rgb") {
            Base::Rgb(parse_rgb(rgb)?)
        } else if let Some(theme) = attr(attrs, b"theme").and_then(parse_u32) {
            Base::Theme(u8::try_from(theme).ok()?)
        } else if let Some(indexed) = attr(attrs, b"indexed").and_then(parse_u32) {
            Base::Indexed(u8::try_from(indexed).ok()?)
        } else if attr(attrs, b"auto").is_some() {
            Base::Auto
        } else {
            return None;
        };
        Some(Self { base, tint })
    }

    /// By its place among the 64 of the workbook. Those after them are the
    /// system's.
    pub(super) fn numbered(number: u16) -> Self {
        let number = u8::try_from(number).unwrap_or(64);
        Self {
            base: if number >= 64 {
                Base::Auto
            } else {
                Base::Indexed(number)
            },
            tint: 0.0,
        }
    }

    pub(super) fn exact(color: Rgb) -> Self {
        Self {
            base: Base::Rgb(color),
            tint: 0.0,
        }
    }

    pub(super) fn theme(number: u8) -> Self {
        Self {
            base: Base::Theme(number),
            tint: 0.0,
        }
    }

    pub(super) fn tinted(self, tint: f32) -> Self {
        Self { tint, ..self }
    }
}

/// `FFRRGGBB` or `RRGGBB`.
fn parse_rgb(text: &[u8]) -> Option<Rgb> {
    let text = std::str::from_utf8(text).ok()?;
    let digits = match text.len() {
        8 => &text[2..],
        6 => text,
        _ => return None,
    };
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some(Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8))
}

const OFFICE_THEME: [Rgb; 12] = [
    Rgb(0xFF, 0xFF, 0xFF),
    Rgb(0, 0, 0),
    Rgb(0xE7, 0xE6, 0xE6),
    Rgb(0x44, 0x54, 0x6A),
    Rgb(0x44, 0x72, 0xC4),
    Rgb(0xED, 0x7D, 0x31),
    Rgb(0xA5, 0xA5, 0xA5),
    Rgb(0xFF, 0xC0, 0x00),
    Rgb(0x5B, 0x9B, 0xD5),
    Rgb(0x70, 0xAD, 0x47),
    Rgb(0x05, 0x63, 0xC1),
    Rgb(0x95, 0x4F, 0x72),
];

/// The 64 colors `indexed` names, unless the file replaces them.
const INDEXED: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000,
    0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000, 0x008000,
    0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC,
    0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF,
    0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF,
    0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600,
    0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
    0x333333,
];

fn rgb_of(value: u32) -> Rgb {
    Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

/// The two fonts of a theme, for headings and for the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scheme {
    Major,
    Minor,
}

/// The faces a theme gives one of its fonts.
#[derive(Debug, Clone, Default)]
struct ThemeFont {
    latin: String,
    /// Those of other scripts.
    others: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct Palette {
    theme: [Rgb; 12],
    fonts: [ThemeFont; 2],
    indexed: Vec<Rgb>,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            theme: OFFICE_THEME,
            fonts: Default::default(),
            indexed: INDEXED.iter().map(|value| rgb_of(*value)).collect(),
        }
    }
}

impl Palette {
    /// Reads the twelve colors and the fonts of `theme1.xml`. What is missing
    /// keeps the Office colors.
    pub(crate) fn read_theme(&mut self, xml: &[u8]) {
        // The file lists dark 1, light 1, dark 2, light 2; cells count light
        // before dark.
        const SLOTS: [(&[u8], usize); 12] = [
            (b"dk1", 1),
            (b"lt1", 0),
            (b"dk2", 3),
            (b"lt2", 2),
            (b"accent1", 4),
            (b"accent2", 5),
            (b"accent3", 6),
            (b"accent4", 7),
            (b"accent5", 8),
            (b"accent6", 9),
            (b"hlink", 10),
            (b"folHlink", 11),
        ];
        let mut at = 0usize;
        let mut slot: Option<usize> = None;
        let mut font: Option<usize> = None;
        while let Next::Tag(tag) = xml::next_tag(xml, at) {
            at = tag.end;
            match tag.name {
                b"majorFont" => font = (!tag.close).then_some(Scheme::Major as usize),
                b"minorFont" => font = (!tag.close).then_some(Scheme::Minor as usize),
                b"latin" | b"ea" | b"cs" | b"font" => {
                    if let (Some(font), Some(name)) = (font, attr(tag.attrs, b"typeface")) {
                        self.fonts[font].take(tag.name == b"latin", name);
                    }
                }
                _ => {}
            }
            if let Some((_, index)) = SLOTS.iter().find(|(name, _)| *name == tag.name) {
                slot = if tag.close { None } else { Some(*index) };
                continue;
            }
            let Some(index) = slot else { continue };
            let color = match tag.name {
                b"srgbClr" => attr(tag.attrs, b"val").and_then(parse_rgb),
                b"sysClr" => attr(tag.attrs, b"lastClr").and_then(parse_rgb),
                _ => continue,
            };
            if let (Some(color), Some(target)) = (color, self.theme.get_mut(index)) {
                *target = color;
            }
        }
    }

    /// The family of text that says `scheme` and `name`. The name is what the
    /// theme gave when the file was saved, so the theme decides, but for a
    /// name it has for the script of the person who saved it.
    fn family(&self, scheme: Option<Scheme>, name: &str) -> Option<Arc<str>> {
        let name = name.trim().trim_start_matches('@');
        let theme = scheme.map(|scheme| &self.fonts[scheme as usize]);
        let family = match theme {
            Some(theme) if theme.latin.is_empty() => name,
            Some(theme) if !name.is_empty() && theme.others.iter().any(|other| other == name) => {
                name
            }
            Some(theme) => &theme.latin,
            None => name,
        };
        (!family.is_empty()).then(|| family.into())
    }

    pub(super) fn first_indexed(&self, count: usize) -> Vec<Rgb> {
        self.indexed.iter().take(count).copied().collect()
    }

    pub(crate) fn read_indexed(&mut self, colors: Vec<Rgb>) {
        if !colors.is_empty() {
            self.indexed = colors;
        }
    }

    pub(crate) fn resolve(&self, color: Color) -> Option<Rgb> {
        let base = match color.base {
            Base::Rgb(rgb) => rgb,
            Base::Theme(index) => *self.theme.get(usize::from(index))?,
            Base::Indexed(index) => {
                if index >= 64 {
                    return None;
                }
                *self.indexed.get(usize::from(index))?
            }
            Base::Auto => return None,
        };
        Some(if color.tint == 0.0 {
            base
        } else {
            tinted(base, color.tint)
        })
    }
}

impl ThemeFont {
    fn take(&mut self, latin: bool, name: &[u8]) {
        let mut text = String::new();
        unescape_into(name, &mut text);
        // One that starts with a plus sign names the theme again.
        if text.is_empty() || text.len() > MAX_NAME || text.starts_with('+') {
            return;
        }
        if latin {
            self.latin = text;
        } else if self.others.len() < 64 {
            self.others.push(text);
        }
    }
}

/// Excel's tint: lightness moved toward white or black in HLS space.
fn tinted(color: Rgb, tint: f32) -> Rgb {
    let (r, g, b) = (
        f32::from(color.0) / 255.0,
        f32::from(color.1) / 255.0,
        f32::from(color.2) / 255.0,
    );
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    let (mut hue, saturation) = if delta == 0.0 {
        (0.0, 0.0)
    } else {
        let saturation = if lightness < 0.5 {
            delta / (max + min)
        } else {
            delta / (2.0 - max - min)
        };
        let hue = if max == r {
            ((g - b) / delta).rem_euclid(6.0)
        } else if max == g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        (hue / 6.0, saturation)
    };
    hue = hue.rem_euclid(1.0);
    let lightness = if tint < 0.0 {
        lightness * (1.0 + tint)
    } else {
        lightness * (1.0 - tint) + tint
    };
    let q = if lightness < 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let p = 2.0 * lightness - q;
    let channel = |mut t: f32| {
        t = t.rem_euclid(1.0);
        let value = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (value * 255.0).round().clamp(0.0, 255.0) as u8
    };
    if saturation == 0.0 {
        let gray = (lightness * 255.0).round().clamp(0.0, 255.0) as u8;
        return Rgb(gray, gray, gray);
    }
    Rgb(
        channel(hue + 1.0 / 3.0),
        channel(hue),
        channel(hue - 1.0 / 3.0),
    )
}

#[derive(Debug, Clone, Default)]
pub(super) struct Font {
    pub name: String,
    pub scheme: Option<Scheme>,
    /// The family the two above come to, once the theme is known.
    pub family: Option<Arc<str>>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub size: f32,
    pub color: Option<Color>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Xf {
    pub format: u32,
    pub font: u32,
    pub fill: u32,
    pub border: u32,
    pub align: Align,
    pub vertical: VerticalAlign,
    pub wrap: bool,
    pub indent: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct EdgeSpec {
    pub width: f32,
    pub color: Option<Color>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct BorderSpec {
    pub left: Option<EdgeSpec>,
    pub right: Option<EdgeSpec>,
    pub top: Option<EdgeSpec>,
    pub bottom: Option<EdgeSpec>,
}

/// All the styles of a workbook.
#[derive(Debug)]
pub(crate) struct Styles {
    formats: Vec<Format>,
    xfs: Vec<Xf>,
    fonts: Vec<Font>,
    fills: Vec<Option<Color>>,
    borders: Vec<BorderSpec>,
    palette: Palette,
    base_size: f32,
}

impl Styles {
    /// What a workbook without a `styles.xml` has.
    pub(crate) fn empty() -> Self {
        Self {
            formats: vec![Format::general()],
            xfs: Vec::new(),
            fonts: Vec::new(),
            fills: Vec::new(),
            borders: Vec::new(),
            palette: Palette::default(),
            base_size: 11.0,
        }
    }

    pub(crate) fn parse(xml: &[u8], mut palette: Palette) -> Self {
        let mut parser = Parser::default();
        parser.run(xml, &mut palette);
        parser.finish(palette)
    }

    /// How the cell with this style shows its value.
    pub(crate) fn format(&self, style: u32) -> &Format {
        let index = self.xfs.get(style as usize).map_or(0, |xf| xf.format);
        self.formats.get(index as usize).unwrap_or(&self.formats[0])
    }

    /// The text of cells without a style, which is the first font's.
    pub(crate) fn usual_text(&self) -> UsualText {
        UsualText {
            font: self.fonts.first().and_then(|font| font.family.clone()),
            size: self.base_size.clamp(1.0, 409.0) * 96.0 / 72.0,
        }
    }

    pub(crate) fn style(&self, id: StyleId) -> Style {
        let Some(xf) = self.xfs.get(id.0 as usize) else {
            return Style::default();
        };
        let font = self.fonts.get(xf.font as usize);
        let fill = self
            .fills
            .get(xf.fill as usize)
            .copied()
            .flatten()
            .and_then(|color| self.palette.resolve(color));
        let mut style = Style {
            align: xf.align,
            vertical: xf.vertical,
            wrap: xf.wrap,
            indent: xf.indent,
            fill,
            ..Style::default()
        };
        if let Some(font) = font {
            style.bold = font.bold;
            style.italic = font.italic;
            style.underline = font.underline;
            style.strike = font.strike;
            style.font.clone_from(&font.family);
            if font.size > 0.0 {
                style.scale = font.size / self.base_size;
            }
            style.color = font
                .color
                .and_then(|color| self.text_color(color))
                .filter(|color| fill.is_some() || *color != Rgb(0, 0, 0));
        }
        if let Some(border) = self.borders.get(xf.border as usize) {
            let edge = |spec: Option<EdgeSpec>| {
                spec.map(|spec| Edge {
                    width: spec.width,
                    color: spec.color.and_then(|color| self.palette.resolve(color)),
                })
            };
            style.borders = Borders {
                left: edge(border.left),
                right: edge(border.right),
                top: edge(border.top),
                bottom: edge(border.bottom),
            };
        }
        style
    }

    /// Text in the workbook's default color is left to the program.
    fn text_color(&self, color: Color) -> Option<Rgb> {
        match color.base {
            Base::Theme(1) | Base::Auto if color.tint == 0.0 => None,
            Base::Indexed(64) => None,
            _ => self.palette.resolve(color),
        }
    }
}

#[derive(Default)]
pub(super) struct Parser {
    formats: Vec<Format>,
    format_ids: HashMap<u32, u32>,
    pub custom: HashMap<u32, String>,
    pub xfs: Vec<Xf>,
    pub fonts: Vec<Font>,
    pub fills: Vec<Option<Color>>,
    pub borders: Vec<BorderSpec>,
}

#[derive(Clone, Copy, PartialEq)]
enum Part {
    None,
    Formats,
    Fonts,
    Fills,
    Borders,
    CellXfs,
    Colors,
    /// Parts whose children must not be mistaken for the real ones.
    Ignored,
}

impl Parser {
    /// Turns the numbers of formats, as a file has them, into places in the
    /// list, once all formats are known.
    pub(super) fn number_formats(&mut self) {
        let mut xfs = std::mem::take(&mut self.xfs);
        for xf in &mut xfs {
            xf.format = self.format_index(xf.format);
        }
        self.xfs = xfs;
    }

    pub(super) fn finish(mut self, palette: Palette) -> Styles {
        for font in &mut self.fonts {
            font.family = palette.family(font.scheme, &std::mem::take(&mut font.name));
        }
        let base_size = self.fonts.first().map_or(11.0, |font| font.size).max(1.0);
        let mut styles = Styles {
            formats: self.formats,
            xfs: self.xfs,
            fonts: self.fonts,
            fills: self.fills,
            borders: self.borders,
            palette,
            base_size,
        };
        if styles.formats.is_empty() {
            styles.formats.push(Format::general());
        }
        styles
    }

    fn format_index(&mut self, id: u32) -> u32 {
        if let Some(&index) = self.format_ids.get(&id) {
            return index;
        }
        let format = match self.custom.get(&id) {
            Some(code) => Format::compile(code),
            None => format::builtin(id).map_or_else(Format::general, Format::compile),
        };
        let index = self.formats.len() as u32;
        self.formats.push(format);
        self.format_ids.insert(id, index);
        index
    }

    fn run(&mut self, xml: &[u8], palette: &mut Palette) {
        let mut at = 0usize;
        let mut part = Part::None;
        let mut indexed = Vec::new();
        let mut font = Font::default();
        let mut fill: Option<Color> = None;
        let mut fill_seen = false;
        let mut border = BorderSpec::default();
        let mut edge_name: Option<&[u8]> = None;
        let mut edge_style = 0.0f32;
        let mut xf: Option<Xf> = None;
        while let Next::Tag(tag) = xml::next_tag(xml, at) {
            at = tag.end;
            if tag.close {
                match tag.name {
                    b"numFmts" | b"fonts" | b"fills" | b"borders" | b"cellXfs" | b"colors"
                    | b"cellStyleXfs" | b"cellStyles" | b"dxfs" | b"tableStyles" | b"extLst" => {
                        part = Part::None
                    }
                    b"font" if part == Part::Fonts => {
                        if self.fonts.len() < MAX_ITEMS {
                            self.fonts.push(std::mem::take(&mut font));
                        }
                    }
                    b"fill" if part == Part::Fills => {
                        if self.fills.len() < MAX_ITEMS {
                            self.fills.push(fill.take());
                        }
                        fill_seen = false;
                    }
                    b"border" if part == Part::Borders => {
                        if self.borders.len() < MAX_ITEMS {
                            self.borders.push(std::mem::take(&mut border));
                        }
                    }
                    b"xf" if part == Part::CellXfs => {
                        if let Some(done) = xf.take() {
                            self.push_xf(done);
                        }
                    }
                    b"left" | b"right" | b"top" | b"bottom" | b"start" | b"end" => edge_name = None,
                    _ => {}
                }
                continue;
            }
            match tag.name {
                b"numFmts" => part = Part::Formats,
                b"fonts" => part = Part::Fonts,
                b"fills" => part = Part::Fills,
                b"borders" => part = Part::Borders,
                b"cellXfs" => part = Part::CellXfs,
                b"colors" => part = Part::Colors,
                b"cellStyleXfs" | b"cellStyles" | b"dxfs" | b"tableStyles" | b"extLst" => {
                    part = Part::Ignored
                }
                b"numFmt" if part == Part::Formats => {
                    if let (Some(id), Some(code)) = (
                        attr(tag.attrs, b"numFmtId").and_then(parse_u32),
                        attr(tag.attrs, b"formatCode"),
                    ) && self.custom.len() < MAX_ITEMS
                    {
                        let mut text = String::new();
                        unescape_into(code, &mut text);
                        self.custom.insert(id, text);
                    }
                }
                b"font" if part == Part::Fonts => {
                    font = Font::default();
                    if tag.empty && self.fonts.len() < MAX_ITEMS {
                        self.fonts.push(Font::default());
                    }
                }
                b"b" if part == Part::Fonts => font.bold = on(&tag),
                b"i" if part == Part::Fonts => font.italic = on(&tag),
                b"strike" if part == Part::Fonts => font.strike = on(&tag),
                b"u" if part == Part::Fonts => {
                    font.underline = !matches!(attr(tag.attrs, b"val"), Some(b"none"));
                }
                b"name" if part == Part::Fonts => {
                    if let Some(name) = attr(tag.attrs, b"val").filter(|name| name.len() < MAX_NAME)
                    {
                        font.name.clear();
                        unescape_into(name, &mut font.name);
                    }
                }
                b"scheme" if part == Part::Fonts => {
                    font.scheme = match attr(tag.attrs, b"val") {
                        Some(b"major") => Some(Scheme::Major),
                        Some(b"minor") => Some(Scheme::Minor),
                        _ => None,
                    };
                }
                b"sz" if part == Part::Fonts => {
                    font.size = attr(tag.attrs, b"val").and_then(parse_f64).unwrap_or(0.0) as f32;
                }
                b"color" if part == Part::Fonts => font.color = Color::from_attrs(tag.attrs),
                b"fill" if part == Part::Fills => {
                    fill = None;
                    fill_seen = false;
                    if tag.empty && self.fills.len() < MAX_ITEMS {
                        self.fills.push(None);
                    }
                }
                b"patternFill" if part == Part::Fills => {
                    let kind = attr(tag.attrs, b"patternType").unwrap_or(b"none");
                    fill_seen = kind != b"none" && kind != b"gray125";
                    if !fill_seen {
                        fill = None;
                    }
                }
                b"fgColor" if part == Part::Fills && fill_seen => {
                    fill = Color::from_attrs(tag.attrs)
                }
                b"bgColor" if part == Part::Fills && fill_seen && fill.is_none() => {
                    fill = Color::from_attrs(tag.attrs);
                }
                // A gradient shows as its first stop.
                b"color" if part == Part::Fills && fill.is_none() => {
                    fill = Color::from_attrs(tag.attrs)
                }
                b"border" if part == Part::Borders => {
                    border = BorderSpec::default();
                    if tag.empty && self.borders.len() < MAX_ITEMS {
                        self.borders.push(BorderSpec::default());
                    }
                }
                b"left" | b"right" | b"top" | b"bottom" | b"start" | b"end"
                    if part == Part::Borders =>
                {
                    edge_style = border_width(attr(tag.attrs, b"style"));
                    edge_name = Some(tag.name);
                    if edge_style > 0.0 {
                        set_edge(
                            &mut border,
                            tag.name,
                            EdgeSpec {
                                width: edge_style,
                                color: None,
                            },
                        );
                    }
                    if tag.empty {
                        edge_name = None;
                    }
                }
                b"color" if part == Part::Borders && edge_style > 0.0 => {
                    if let Some(name) = edge_name {
                        let color = Color::from_attrs(tag.attrs);
                        set_edge(
                            &mut border,
                            name,
                            EdgeSpec {
                                width: edge_style,
                                color,
                            },
                        );
                    }
                }
                b"rgbColor" if part == Part::Colors => {
                    if let Some(rgb) = attr(tag.attrs, b"rgb").and_then(parse_rgb)
                        && indexed.len() < 256
                    {
                        indexed.push(rgb);
                    }
                }
                b"xf" if part == Part::CellXfs => {
                    let id = |key: &[u8]| attr(tag.attrs, key).and_then(parse_u32).unwrap_or(0);
                    let current = Xf {
                        format: self.format_index(id(b"numFmtId")),
                        font: id(b"fontId"),
                        fill: id(b"fillId"),
                        border: id(b"borderId"),
                        ..Xf::default()
                    };
                    if tag.empty {
                        self.push_xf(current);
                    } else {
                        xf = Some(current);
                    }
                }
                b"alignment" if part == Part::CellXfs => {
                    if let Some(current) = xf.as_mut() {
                        current.align = match attr(tag.attrs, b"horizontal") {
                            Some(b"left") => Align::Left,
                            Some(b"center" | b"centerContinuous") => Align::Center,
                            Some(b"right") => Align::Right,
                            _ => Align::General,
                        };
                        current.vertical = match attr(tag.attrs, b"vertical") {
                            Some(b"top") => VerticalAlign::Top,
                            Some(b"center") => VerticalAlign::Middle,
                            _ => VerticalAlign::Bottom,
                        };
                        current.wrap = matches!(attr(tag.attrs, b"wrapText"), Some(b"1" | b"true"));
                        current.indent = attr(tag.attrs, b"indent")
                            .and_then(parse_u32)
                            .map_or(0, |value| value.min(255) as u8);
                    }
                }
                _ => {}
            }
        }
        palette.read_indexed(indexed);
    }

    pub(super) fn push_xf(&mut self, xf: Xf) {
        if self.xfs.len() < MAX_XFS {
            self.xfs.push(xf);
        }
    }
}

fn on(tag: &Tag<'_>) -> bool {
    !matches!(attr(tag.attrs, b"val"), Some(b"0" | b"false"))
}

fn set_edge(border: &mut BorderSpec, name: &[u8], edge: EdgeSpec) {
    let slot = match name {
        b"left" | b"start" => &mut border.left,
        b"right" | b"end" => &mut border.right,
        b"top" => &mut border.top,
        _ => &mut border.bottom,
    };
    *slot = Some(edge);
}

fn border_width(style: Option<&[u8]>) -> f32 {
    match style {
        None | Some(b"none") => 0.0,
        Some(b"hair") => 0.5,
        Some(
            b"medium" | b"mediumDashed" | b"mediumDashDot" | b"mediumDashDotDot" | b"slantDashDot",
        ) => 2.0,
        Some(b"thick" | b"double") => 3.0,
        Some(_) => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_lightens_and_darkens() {
        assert_eq!(tinted(Rgb(0x44, 0x72, 0xC4), 0.0), Rgb(0x44, 0x72, 0xC4));
        // Accent 1 with the usual "lighter 60%" tint.
        let light = tinted(Rgb(0x44, 0x72, 0xC4), 0.6);
        assert!(light.0 > 0x80 && light.2 > 0xD0, "{light:?}");
        assert_eq!(tinted(Rgb(255, 255, 255), -0.5), Rgb(128, 128, 128));
        assert_eq!(tinted(Rgb(0, 0, 0), 0.5), Rgb(128, 128, 128));
    }

    #[test]
    fn a_style_collects_its_parts() {
        let xml = br#"<styleSheet>
<numFmts count="1"><numFmt numFmtId="164" formatCode="0.0&quot; kg&quot;"/></numFmts>
<fonts count="2"><font><sz val="11"/><color theme="1"/></font><font><b/><i/><u/><sz val="22"/><color rgb="FFFF0000"/></font></fonts>
<fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>
<fill><patternFill patternType="solid"><fgColor theme="4" tint="0.5"/><bgColor indexed="64"/></patternFill></fill></fills>
<borders count="2"><border><left/><right/><top/><bottom/></border><border><left style="thin"><color auto="1"/></left><right/><top style="thick"/><bottom/></border></borders>
<cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
<xf numFmtId="164" fontId="1" fillId="2" borderId="1"><alignment horizontal="center" vertical="top" wrapText="1" indent="2"/></xf></cellXfs>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
</styleSheet>"#;
        let styles = Styles::parse(xml, Palette::default());
        assert_eq!(styles.xfs.len(), 2);
        let plain = styles.style(StyleId(0));
        assert_eq!((plain.bold, plain.color, plain.fill), (false, None, None));
        let style = styles.style(StyleId(1));
        assert!(style.bold && style.italic && style.underline && !style.strike);
        assert_eq!(style.color, Some(Rgb(255, 0, 0)));
        assert!(style.fill.is_some());
        assert!((style.scale - 2.0).abs() < 1e-6);
        assert_eq!(
            (style.align, style.vertical, style.wrap, style.indent),
            (Align::Center, VerticalAlign::Top, true, 2)
        );
        assert_eq!(style.borders.left.map(|edge| edge.width), Some(1.0));
        assert_eq!(style.borders.top.map(|edge| edge.width), Some(3.0));
        assert!(style.borders.right.is_none());
        let mut text = String::new();
        styles.format(1).number(2.5, false, &mut text);
        assert_eq!(text, "2.5 kg");
    }

    #[test]
    fn fonts_are_named_by_the_theme_or_the_cell() {
        let mut palette = Palette::default();
        palette.read_theme(
            br#"<a:theme><a:fontScheme name="x"><a:majorFont><a:latin typeface="Georgia"/><a:ea typeface=""/></a:majorFont>
<a:minorFont><a:latin typeface="Gill Sans &amp; Co"/><a:font script="Jpan" typeface="Yu Gothic"/></a:minorFont></a:fontScheme></a:theme>"#,
        );
        let xml = br#"<styleSheet><fonts>
<font><sz val="10"/><name val="Calibri"/><scheme val="minor"/></font>
<font><name val="Cambria"/><scheme val="major"/></font>
<font><name val="Yu Gothic"/><scheme val="minor"/></font>
<font><name val="@Consolas"/></font><font/></fonts>
<cellXfs><xf fontId="0"/><xf fontId="1"/><xf fontId="2"/><xf fontId="3"/><xf fontId="4"/></cellXfs></styleSheet>"#;
        let styles = Styles::parse(xml, palette);
        let family = |at| styles.style(StyleId(at)).font;
        assert_eq!(family(0).as_deref(), Some("Gill Sans & Co"));
        assert_eq!(family(1).as_deref(), Some("Georgia"));
        assert_eq!(family(2).as_deref(), Some("Yu Gothic"));
        assert_eq!(family(3).as_deref(), Some("Consolas"));
        assert_eq!(family(4), None);
        let usual = styles.usual_text();
        assert_eq!(usual.font, family(0));
        assert!((usual.size - 40.0 / 3.0).abs() < 1e-4);
        // Without a theme the name stands.
        let styles = Styles::parse(xml, Palette::default());
        assert_eq!(styles.style(StyleId(0)).font.as_deref(), Some("Calibri"));
    }
}
