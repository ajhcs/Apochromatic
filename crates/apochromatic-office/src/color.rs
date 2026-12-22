//! Theme colors and fonts, and what is done to colors where they are used.

use crate::package::{Node, child, children, number};
use crate::types::Color;

const SCHEME: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];
/// The names slides use, and the scheme slot each means until a map says else.
const ROLES: [(&str, usize); 12] = [
    ("bg1", 1),
    ("tx1", 0),
    ("bg2", 3),
    ("tx2", 2),
    ("accent1", 4),
    ("accent2", 5),
    ("accent3", 6),
    ("accent4", 7),
    ("accent5", 8),
    ("accent6", 9),
    ("hlink", 10),
    ("folHlink", 11),
];

/// The colors and fonts of a slide: its theme through its color map.
#[derive(Debug, Clone)]
pub struct Palette {
    scheme: [Color; 12],
    map: [usize; 12],
    major: [String; 3],
    minor: [String; 3],
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            scheme: [
                Color::BLACK,
                Color::WHITE,
                Color::rgb(0.27, 0.33, 0.4),
                Color::rgb(0.9, 0.91, 0.93),
                Color::rgb(0.27, 0.45, 0.77),
                Color::rgb(0.93, 0.49, 0.19),
                Color::rgb(0.65, 0.65, 0.65),
                Color::rgb(1.0, 0.75, 0.0),
                Color::rgb(0.36, 0.6, 0.83),
                Color::rgb(0.44, 0.68, 0.28),
                Color::rgb(0.02, 0.39, 0.76),
                Color::rgb(0.59, 0.29, 0.62),
            ],
            map: ROLES.map(|(_, slot)| slot),
            major: ["Calibri Light".into(), String::new(), String::new()],
            minor: ["Calibri".into(), String::new(), String::new()],
        }
    }
}

impl Palette {
    /// From the root `a:theme` element.
    pub fn from_theme(theme: Node<'_>) -> Self {
        let mut palette = Self::default();
        let elements = child(theme, "themeElements");
        if let Some(scheme) = elements.and_then(|node| child(node, "clrScheme")) {
            for (slot, name) in SCHEME.iter().enumerate() {
                if let Some(color) = child(scheme, name).and_then(|node| palette.color(node, None))
                {
                    palette.scheme[slot] = color;
                }
            }
        }
        if let Some(fonts) = elements.and_then(|node| child(node, "fontScheme")) {
            for (list, name) in [
                (&mut palette.major, "majorFont"),
                (&mut palette.minor, "minorFont"),
            ] {
                let Some(font) = child(fonts, name) else {
                    continue;
                };
                for (slot, kind) in ["latin", "ea", "cs"].iter().enumerate() {
                    if let Some(face) =
                        child(font, kind).and_then(|node| node.attribute("typeface"))
                    {
                        list[slot] = face.to_string();
                    }
                }
                // Text in a complex script with no `a:cs` takes the theme's
                // entry for Arabic, the commonest such script.
                if list[2].is_empty()
                    && let Some(face) = children(font, "font")
                        .find(|node| node.attribute("script") == Some("Arab"))
                        .and_then(|node| node.attribute("typeface"))
                {
                    list[2] = face.to_string();
                }
            }
        }
        palette
    }

    /// This palette with the fonts the theme has for East Asian text and for
    /// complex scripts in these languages, as in `ja-JP`, where it names none
    /// for all of them.
    pub fn with_languages(mut self, theme: Node<'_>, east: &str, complex: &str) -> Self {
        let fonts = child(theme, "themeElements").and_then(|node| child(node, "fontScheme"));
        for (list, name) in [
            (&mut self.major, "majorFont"),
            (&mut self.minor, "minorFont"),
        ] {
            let Some(font) = fonts.and_then(|fonts| child(fonts, name)) else {
                continue;
            };
            for (slot, kind, language) in [(1, "ea", east), (2, "cs", complex)] {
                let own = child(font, kind).and_then(|node| node.attribute("typeface"));
                let script = script_of(language);
                if own.is_some_and(|own| !own.is_empty()) || script.is_none() {
                    continue;
                }
                let face = children(font, "font")
                    .find(|node| node.attribute("script") == script)
                    .and_then(|node| node.attribute("typeface"));
                if let Some(face) = face {
                    list[slot] = face.to_string();
                }
            }
        }
        self
    }

    /// This palette with a `p:clrMap` or `a:overrideClrMapping` applied.
    pub fn with_map(&self, map: Option<Node<'_>>) -> Self {
        let mut palette = self.clone();
        let Some(map) = map else {
            return palette;
        };
        for (role, (name, _)) in ROLES.iter().enumerate() {
            if let Some(slot) = map
                .attribute(*name)
                .and_then(|target| SCHEME.iter().position(|scheme| *scheme == target))
            {
                palette.map[role] = slot;
            }
        }
        palette
    }

    /// The color `node` holds as a child (`a:srgbClr`, `a:schemeClr` and so
    /// on) with its changes applied. `placeholder` stands in for `phClr`.
    /// `node` may be the color element itself.
    pub fn color(&self, node: Node<'_>, placeholder: Option<Color>) -> Option<Color> {
        let element = if is_color_element(node.tag_name().name()) {
            node
        } else {
            node.children()
                .find(|node| node.is_element() && is_color_element(node.tag_name().name()))?
        };
        let base = self.base(element, placeholder)?;
        Some(transform(base, element))
    }

    fn base(&self, element: Node<'_>, placeholder: Option<Color>) -> Option<Color> {
        let value = element.attribute("val").unwrap_or_default();
        match element.tag_name().name() {
            "srgbClr" => hex(value),
            "scrgbClr" => {
                let channel = |name| number(element, name).unwrap_or(0.0) / 100_000.0;
                Some(Color::rgb(
                    linear_to_srgb(channel("r")),
                    linear_to_srgb(channel("g")),
                    linear_to_srgb(channel("b")),
                ))
            }
            "sysClr" => element
                .attribute("lastClr")
                .and_then(hex)
                .or_else(|| system_color(value)),
            "schemeClr" => {
                if value == "phClr" {
                    placeholder
                } else {
                    self.named(value)
                }
            }
            "prstClr" => preset_color(value),
            "hslClr" => {
                let hue = number(element, "hue").unwrap_or(0.0) / 60_000.0;
                let sat = number(element, "sat").unwrap_or(0.0) / 100_000.0;
                let lum = number(element, "lum").unwrap_or(0.0) / 100_000.0;
                Some(from_hsl(hue, sat, lum, 1.0))
            }
            _ => None,
        }
    }

    /// A color by theme name, such as "accent1" or "tx1".
    pub fn named(&self, name: &str) -> Option<Color> {
        if let Some(role) = ROLES.iter().position(|(role, _)| *role == name) {
            return Some(self.scheme[self.map[role]]);
        }
        SCHEME
            .iter()
            .position(|scheme| *scheme == name)
            .map(|slot| self.scheme[slot])
    }

    /// The family for a typeface, following "+mn-lt" and the like.
    pub fn typeface<'a>(&'a self, name: &'a str) -> &'a str {
        let Some(code) = name.strip_prefix('+') else {
            return name;
        };
        let list = if code.starts_with("mj") {
            &self.major
        } else {
            &self.minor
        };
        let slot = match code.get(3..) {
            Some("ea") => 1,
            Some("cs") => 2,
            _ => 0,
        };
        let found = list[slot].as_str();
        if found.is_empty() { &list[0] } else { found }
    }
}

/// The script, as themes name it, of a language other than Latin ones.
fn script_of(language: &str) -> Option<&'static str> {
    let language = language.to_ascii_lowercase();
    let traditional = ["tw", "hk", "mo", "hant"];
    Some(match language.split('-').next()? {
        "ja" => "Jpan",
        "ko" => "Hang",
        "zh" if traditional.iter().any(|place| language.ends_with(place)) => "Hant",
        "zh" => "Hans",
        "ar" | "fa" | "ur" | "ps" | "ku" => "Arab",
        "he" | "yi" => "Hebr",
        "th" => "Thai",
        "hi" | "mr" | "ne" | "sa" => "Deva",
        "bn" => "Beng",
        "ta" => "Taml",
        "te" => "Telu",
        "vi" => "Viet",
        _ => return None,
    })
}

/// Lighter by `amount` (0 to 1) toward white, mixed in linear light as
/// Office does for a `tint`.
pub fn tinted(color: Color, amount: f32) -> Color {
    let lift = |c: f32| linear_to_srgb(srgb_to_linear(c) * amount + 1.0 - amount);
    Color {
        red: lift(color.red),
        green: lift(color.green),
        blue: lift(color.blue),
        alpha: color.alpha,
    }
}

fn is_color_element(name: &str) -> bool {
    matches!(
        name,
        "srgbClr" | "scrgbClr" | "sysClr" | "schemeClr" | "prstClr" | "hslClr"
    )
}

pub fn hex(value: &str) -> Option<Color> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 {
        return None;
    }
    let number = u32::from_str_radix(value, 16).ok()?;
    let channel = |shift: u32| ((number >> shift) & 255) as f32 / 255.0;
    Some(Color::rgb(channel(16), channel(8), channel(0)))
}

fn system_color(name: &str) -> Option<Color> {
    Some(match name {
        "window" | "btnHighlight" | "highlightText" | "menu" | "infoBk" => Color::WHITE,
        "windowText" | "btnText" | "menuText" | "infoText" | "captionText" => Color::BLACK,
        "btnFace" | "3dLight" | "bgColor" => Color::rgb(0.94, 0.94, 0.94),
        "highlight" => Color::rgb(0.0, 0.47, 0.84),
        "grayText" => Color::rgb(0.43, 0.43, 0.43),
        _ => return None,
    })
}

fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn to_hsl(color: Color) -> (f32, f32, f32) {
    let (r, g, b) = (color.red, color.green, color.blue);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lum = (max + min) / 2.0;
    let delta = max - min;
    if delta <= f32::EPSILON {
        return (0.0, 0.0, lum);
    }
    let sat = delta / (1.0 - (2.0 * lum - 1.0).abs()).max(f32::EPSILON);
    let hue = if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    (hue * 60.0, sat, lum)
}

fn from_hsl(hue: f32, sat: f32, lum: f32, alpha: f32) -> Color {
    let sat = sat.clamp(0.0, 1.0);
    let lum = lum.clamp(0.0, 1.0);
    let hue = hue.rem_euclid(360.0);
    let chroma = (1.0 - (2.0 * lum - 1.0).abs()) * sat;
    let x = chroma * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (hue / 60.0) as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = lum - chroma / 2.0;
    Color {
        red: r + m,
        green: g + m,
        blue: b + m,
        alpha,
    }
}

/// Applies the changes listed in `element`, in order.
fn transform(mut color: Color, element: Node<'_>) -> Color {
    for change in element.children().filter(|node| node.is_element()) {
        let amount = number(change, "val").unwrap_or(0.0) / 100_000.0;
        let hsl = |color: Color, edit: &dyn Fn(f32, f32, f32) -> (f32, f32, f32)| {
            let (h, s, l) = to_hsl(color);
            let (h, s, l) = edit(h, s, l);
            from_hsl(h, s, l, color.alpha)
        };
        let per_channel = |color: Color, edit: &dyn Fn(f32) -> f32| Color {
            red: edit(color.red).clamp(0.0, 1.0),
            green: edit(color.green).clamp(0.0, 1.0),
            blue: edit(color.blue).clamp(0.0, 1.0),
            alpha: color.alpha,
        };
        let channel = |color: &mut Color, name: &str, edit: &dyn Fn(f32) -> f32| {
            let target = match name {
                "red" => &mut color.red,
                "green" => &mut color.green,
                _ => &mut color.blue,
            };
            *target = edit(*target).clamp(0.0, 1.0);
        };
        match change.tag_name().name() {
            "lumMod" => color = hsl(color, &|h, s, l| (h, s, l * amount)),
            "lumOff" => color = hsl(color, &|h, s, l| (h, s, l + amount)),
            "lum" => color = hsl(color, &|h, s, _| (h, s, amount)),
            "satMod" => color = hsl(color, &|h, s, l| (h, s * amount, l)),
            "satOff" => color = hsl(color, &|h, s, l| (h, s + amount, l)),
            "sat" => color = hsl(color, &|h, _, l| (h, amount, l)),
            "hueMod" => color = hsl(color, &|h, s, l| (h * amount, s, l)),
            "hueOff" => {
                let degrees = number(change, "val").unwrap_or(0.0) / 60_000.0;
                color = hsl(color, &|h, s, l| (h + degrees, s, l));
            }
            "hue" => {
                let degrees = number(change, "val").unwrap_or(0.0) / 60_000.0;
                color = hsl(color, &|_, s, l| (degrees, s, l));
            }
            "tint" => {
                color = per_channel(color, &|c| {
                    linear_to_srgb(srgb_to_linear(c) * amount + 1.0 - amount)
                })
            }
            "shade" => color = per_channel(color, &|c| linear_to_srgb(srgb_to_linear(c) * amount)),
            "alpha" => color.alpha = amount.clamp(0.0, 1.0),
            "alphaMod" => color.alpha = (color.alpha * amount).clamp(0.0, 1.0),
            "alphaOff" => color.alpha = (color.alpha + amount).clamp(0.0, 1.0),
            "gray" => {
                let gray = 0.299 * color.red + 0.587 * color.green + 0.114 * color.blue;
                color = Color {
                    red: gray,
                    green: gray,
                    blue: gray,
                    alpha: color.alpha,
                };
            }
            "inv" => color = per_channel(color, &|c| 1.0 - c),
            "comp" => color = hsl(color, &|h, s, l| (h + 180.0, s, l)),
            // Decks from before 2007 bracket a tint or shade with these, which
            // cancels its conversion to linear light: a shade of 46% then
            // takes 46% of the stored value, as those versions drew it.
            "gamma" => color = per_channel(color, &linear_to_srgb),
            "invGamma" => color = per_channel(color, &srgb_to_linear),
            name @ ("red" | "green" | "blue") => channel(&mut color, name, &|_| amount),
            name @ ("redMod" | "greenMod" | "blueMod") => {
                channel(&mut color, &name[..name.len() - 3], &|c| c * amount)
            }
            name @ ("redOff" | "greenOff" | "blueOff") => {
                channel(&mut color, &name[..name.len() - 3], &|c| c + amount)
            }
            _ => {}
        }
    }
    color
}

/// CSS color names, which DrawingML's preset colors are, once its `dk`,
/// `lt` and `med` prefixes are spelled out.
const CSS: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff \
beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 \
brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 \
cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b \
darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b \
darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 \
darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f \
darkslategrey 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff \
dimgray 696969 dimgrey 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 \
forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 \
goldenrod daa520 gray 808080 grey 808080 green 008000 greenyellow adff2f honeydew f0fff0 \
hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa \
lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 \
lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 \
lightgrey d3d3d3 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa \
lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 \
lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 \
mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db \
mediumseagreen 3cb371 mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc \
mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 \
navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 \
orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee \
palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd \
powderblue b0e0e6 purple 800080 red ff0000 rosybrown bc8f8f royalblue 4169e1 \
saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 seashell fff5ee \
sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 \
snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 \
tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 \
yellow ffff00 yellowgreen 9acd32";

pub fn preset_color(name: &str) -> Option<Color> {
    let lower = name.to_ascii_lowercase();
    let spelled = if let Some(rest) = lower.strip_prefix("dk") {
        format!("dark{rest}")
    } else if let Some(rest) = lower.strip_prefix("lt") {
        format!("light{rest}")
    } else if let Some(rest) = lower.strip_prefix("med") {
        format!("medium{rest}")
    } else {
        lower
    };
    let mut words = CSS.split_whitespace();
    while let (Some(key), Some(value)) = (words.next(), words.next()) {
        if key == spelled {
            return hex(value);
        }
    }
    None
}

/// The lists of fills, lines and effects a theme offers shapes by number.
#[derive(Default)]
pub struct Theme<'a> {
    pub fills: Vec<Node<'a>>,
    pub lines: Vec<Node<'a>>,
    pub effects: Vec<Node<'a>>,
    pub backgrounds: Vec<Node<'a>>,
}

impl<'a> Theme<'a> {
    pub fn from_root(root: Node<'a>) -> Self {
        let styles = child(root, "themeElements").and_then(|node| child(node, "fmtScheme"));
        let list = |list: &str| -> Vec<Node<'a>> {
            styles
                .and_then(|node| child(node, list))
                .map(|node| node.children().filter(|child| child.is_element()).collect())
                .unwrap_or_default()
        };
        Self {
            fills: list("fillStyleLst"),
            lines: list("lnStyleLst"),
            effects: list("effectStyleLst"),
            backgrounds: list("bgFillStyleLst"),
        }
    }

    /// The fill a `fillRef` or `bgRef` index names: 1 to 999 are fills,
    /// 1001 and up backgrounds.
    pub fn fill(&self, index: i64) -> Option<Node<'a>> {
        match index {
            1..=999 => self.fills.get(index as usize - 1).copied(),
            1001.. => self.backgrounds.get(index as usize - 1001).copied(),
            _ => None,
        }
    }

    pub fn line(&self, index: i64) -> Option<Node<'a>> {
        self.lines
            .get(usize::try_from(index.checked_sub(1)?).ok()?)
            .copied()
    }

    /// The bevel and depth of the effect style an `effectRef` index names.
    pub fn solid(&self, index: i64) -> Option<Node<'a>> {
        child(
            *self
                .effects
                .get(usize::try_from(index.checked_sub(1)?).ok()?)?,
            "sp3d",
        )
    }

    /// The `a:effectLst` of an effect style.
    pub fn effect(&self, index: i64) -> Option<Node<'a>> {
        let style = self
            .effects
            .get(usize::try_from(index.checked_sub(1)?).ok()?)?;
        children(*style, "effectLst").next()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color_of(xml: &str) -> Color {
        let document = roxmltree::Document::parse(xml).unwrap();
        Palette::default()
            .color(document.root_element(), None)
            .unwrap()
    }

    fn close(color: Color, red: f32, green: f32, blue: f32) -> bool {
        (color.red - red).abs() < 0.01
            && (color.green - green).abs() < 0.01
            && (color.blue - blue).abs() < 0.01
    }

    #[test]
    fn a_theme_has_a_font_for_each_language() {
        let xml = r#"<t><themeElements><fontScheme><majorFont/><minorFont><latin typeface="A"/><ea typeface=""/><cs typeface="C"/><font script="Jpan" typeface="J"/><font script="Hant" typeface="T"/><font script="Hebr" typeface="H"/></minorFont></fontScheme></themeElements></t>"#;
        let document = roxmltree::Document::parse(xml).unwrap();
        let root = document.root_element();
        let font = |east, complex| {
            let palette = Palette::from_theme(root).with_languages(root, east, complex);
            ["+mn-ea", "+mn-cs"].map(|name| palette.typeface(name).to_string())
        };
        assert_eq!(font("ja-JP", "he-IL"), ["J", "C"]);
        assert_eq!(font("zh-TW", ""), ["T", "C"]);
        assert_eq!(font("", ""), ["A", "C"]);
    }

    #[test]
    fn luminance_changes_follow_hsl() {
        let color =
            color_of(r#"<a:srgbClr xmlns:a="x" val="4472C4"><a:lumMod val="75000"/></a:srgbClr>"#);
        assert!(close(color, 0.186, 0.331, 0.590), "{color:?}");
        let color = color_of(
            r#"<a:srgbClr xmlns:a="x" val="FF0000"><a:lumMod val="50000"/><a:lumOff val="50000"/></a:srgbClr>"#,
        );
        assert!(close(color, 1.0, 0.5, 0.5), "{color:?}");
    }

    #[test]
    fn tint_and_alpha_apply_in_order() {
        let color = color_of(
            r#"<a:srgbClr xmlns:a="x" val="000000"><a:tint val="50000"/><a:alpha val="40000"/></a:srgbClr>"#,
        );
        assert!(close(color, 0.735, 0.735, 0.735), "{color:?}");
        assert!((color.alpha - 0.4).abs() < 1e-6);
    }

    #[test]
    fn gamma_pairs_around_shade_take_a_share_of_the_stored_value() {
        let wrapped = color_of(
            r#"<a:srgbClr xmlns:a="x" val="4080C0"><a:gamma/><a:shade val="46000"/><a:invGamma/></a:srgbClr>"#,
        );
        let share = |value: u8| f32::from(value) / 255.0 * 0.46;
        assert!(
            close(wrapped, share(0x40), share(0x80), share(0xC0)),
            "{wrapped:?}"
        );
    }

    #[test]
    fn preset_names_spell_out_prefixes() {
        assert_eq!(preset_color("ltGray"), hex("D3D3D3"));
        assert_eq!(preset_color("dkBlue"), hex("00008B"));
        assert_eq!(preset_color("medPurple"), hex("9370DB"));
        assert_eq!(preset_color("nothing"), None);
    }

    #[test]
    fn color_map_redirects_roles() {
        let document = roxmltree::Document::parse(r#"<m bg1="dk1" tx1="lt1"/>"#).unwrap();
        let palette = Palette::default().with_map(Some(document.root_element()));
        assert_eq!(palette.named("bg1"), Some(Color::BLACK));
        assert_eq!(palette.named("tx1"), Some(Color::WHITE));
    }
}
