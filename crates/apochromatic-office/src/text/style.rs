//! What runs and paragraphs are told, layer by layer, and what is left once
//! the layers are put together.

use std::rc::Rc;

use crate::color::Palette;
use crate::package::{Node, child, children, flag, number};
use crate::types::{Color, EMU};

/// What styling needs from the theme, so it can be tested without one.
pub trait Colors {
    fn color(&self, node: Node<'_>) -> Option<Color>;
    fn named(&self, name: &str) -> Option<Color>;
}

impl Colors for Palette {
    fn color(&self, node: Node<'_>) -> Option<Color> {
        Palette::color(self, node, None)
    }

    fn named(&self, name: &str) -> Option<Color> {
        Palette::named(self, name)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Heavy,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Caps {
    #[default]
    None,
    All,
    Small,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
    Distribute,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spacing {
    /// A share of the font size or line, 1 being all of it.
    Percent(f32),
    Points(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKind {
    Left,
    Center,
    Right,
}

/// A link on a run: its relationship and the action it asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyperRef {
    pub id: String,
    pub action: String,
}

/// What one layer says about a run. Absent means: not said.
#[derive(Debug, Clone, Default)]
pub struct RunProps {
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<Underline>,
    pub strike: Option<bool>,
    pub caps: Option<Caps>,
    /// Share of the font size, up when positive.
    pub baseline: Option<f32>,
    pub spacing: Option<f32>,
    pub latin: Option<Rc<str>>,
    pub ea: Option<Rc<str>>,
    pub cs: Option<Rc<str>>,
    pub sym: Option<Rc<str>>,
    /// `Some(None)` is `a:noFill`.
    pub color: Option<Option<Color>>,
    /// A fill that is not one plain color, over `color`.
    pub fancy: Option<Rc<str>>,
    pub highlight: Option<Color>,
    pub link: Option<Rc<HyperRef>>,
    /// The outline of the letters from `a:ln`; `Some(None)` is none.
    pub outline: Option<Option<(Color, f32)>>,
}

/// A run with every question answered.
#[derive(Debug, Clone, PartialEq)]
pub struct RunStyle {
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: Underline,
    pub strike: bool,
    pub caps: Caps,
    pub baseline: f32,
    pub spacing: f32,
    pub latin: Option<Rc<str>>,
    pub ea: Option<Rc<str>>,
    pub cs: Option<Rc<str>>,
    pub sym: Option<Rc<str>>,
    /// The one color, or what a fancy fill comes to.
    pub color: Color,
    /// A gradient, pattern or picture in the letters, as its XML.
    pub fancy: Option<Rc<str>>,
    pub visible: bool,
    pub highlight: Option<Color>,
    pub link: Option<Rc<HyperRef>>,
    /// Color and width in points of the outline of the letters.
    pub outline: Option<(Color, f32)>,
}

fn typeface(node: Node<'_>) -> Option<Rc<str>> {
    node.attribute("typeface")
        .filter(|name| !name.is_empty())
        .map(Rc::from)
}

/// The color a fill gives text; gradients give the average of their stops.
fn fill(node: Node<'_>, colors: &dyn Colors) -> Option<Option<Color>> {
    match node.tag_name().name() {
        "solidFill" => colors.color(node).map(Some),
        "noFill" => Some(None),
        "gradFill" => average(node, colors).map(Some),
        "pattFill" => ["fgClr", "bgClr"]
            .iter()
            .find_map(|name| colors.color(child(node, name)?))
            .map(Some),
        _ => None,
    }
}

/// The fill as XML that can be read on its own, for one that paints more than
/// one plain color.
fn fancy(node: Node<'_>, colors: &dyn Colors) -> Option<Rc<str>> {
    let many = match node.tag_name().name() {
        "gradFill" => {
            let mut stops = children(child(node, "gsLst")?, "gs").map(|stop| colors.color(stop));
            let first = stops.next()?;
            stops.any(|color| color != first)
        }
        "blipFill" | "pattFill" => true,
        _ => false,
    };
    if !many {
        return None;
    }
    let mut xml = String::from("<fill");
    for space in node.namespaces() {
        let name = space
            .name()
            .map_or(String::new(), |name| format!(":{name}"));
        if space.name() != Some("xml") {
            xml.push_str(&format!(" xmlns{name}=\"{}\"", space.uri()));
        }
    }
    xml.push('>');
    xml.push_str(node.document().input_text().get(node.range())?);
    xml.push_str("</fill>");
    Some(xml.into())
}

fn average(node: Node<'_>, colors: &dyn Colors) -> Option<Color> {
    let stops = child(node, "gsLst")?;
    let (mut sum, mut count) = ([0.0f32; 4], 0.0f32);
    for stop in children(stops, "gs") {
        let Some(color) = colors.color(stop) else {
            continue;
        };
        for (total, value) in sum
            .iter_mut()
            .zip([color.red, color.green, color.blue, color.alpha])
        {
            *total += value;
        }
        count += 1.0;
    }
    (count > 0.0).then(|| Color {
        red: sum[0] / count,
        green: sum[1] / count,
        blue: sum[2] / count,
        alpha: sum[3] / count,
    })
}

fn underline(value: &str) -> Underline {
    match value {
        "none" => Underline::None,
        "dbl" | "wavyDbl" => Underline::Double,
        value if value.ends_with("Heavy") || value == "heavy" => Underline::Heavy,
        _ => Underline::Single,
    }
}

impl RunProps {
    /// Lays what `node` (`a:rPr`, `a:defRPr` and the like) says over `self`.
    pub fn apply(&mut self, node: Node<'_>, colors: &dyn Colors) {
        if let Some(size) = number(node, "sz") {
            self.size = Some(size / 100.0);
        }
        self.bold = flag(node, "b").or(self.bold);
        self.italic = flag(node, "i").or(self.italic);
        if let Some(value) = node.attribute("u") {
            self.underline = Some(underline(value));
        }
        if let Some(value) = node.attribute("strike") {
            self.strike = Some(value != "noStrike");
        }
        if let Some(value) = node.attribute("cap") {
            self.caps = Some(match value {
                "all" => Caps::All,
                "small" => Caps::Small,
                _ => Caps::None,
            });
        }
        if let Some(value) = number(node, "baseline") {
            self.baseline = Some(value / 100_000.0);
        }
        if let Some(value) = number(node, "spc") {
            self.spacing = Some(value / 100.0);
        }
        for element in node.children().filter(Node::is_element) {
            self.apply_child(element, colors);
        }
    }

    fn apply_child(&mut self, element: Node<'_>, colors: &dyn Colors) {
        match element.tag_name().name() {
            "latin" => self.latin = typeface(element).or(self.latin.take()),
            "ea" => self.ea = typeface(element).or(self.ea.take()),
            "cs" => self.cs = typeface(element).or(self.cs.take()),
            "sym" => self.sym = typeface(element).or(self.sym.take()),
            "ln" => {
                let width = number(element, "w").map_or(0.75, |w| w / EMU);
                let color = element
                    .children()
                    .filter(Node::is_element)
                    .find_map(|n| fill(n, colors));
                self.outline = match color {
                    Some(Some(color)) => Some(Some((color, width))),
                    Some(None) => Some(None),
                    None => self.outline,
                };
            }
            "highlight" => self.highlight = colors.color(element).or(self.highlight),
            "hlinkClick" => {
                let id = element
                    .attribute((RELATIONSHIPS, "id"))
                    .unwrap_or_default()
                    .to_string();
                let action = element.attribute("action").unwrap_or_default().to_string();
                if !id.is_empty() || !action.is_empty() {
                    self.link = Some(Rc::new(HyperRef { id, action }));
                }
            }
            _ => {
                let fancy = fancy(element, colors);
                if let Some(color) = fill(element, colors) {
                    self.color = Some(color);
                    self.fancy = fancy;
                } else if fancy.is_some() {
                    self.color = self.color.filter(Option::is_some);
                    self.fancy = fancy;
                }
            }
        }
    }

    /// Answers what is still open. `scale` is the autofit font scale.
    pub fn resolve(&self, scale: f32, colors: &dyn Colors) -> RunStyle {
        let size = snapped_size(self.size.unwrap_or(18.0), scale);
        let link = self.link.clone();
        let hyperlink = link.is_some().then(|| colors.named("hlink")).flatten();
        let fancy = self.fancy.clone().filter(|_| hyperlink.is_none());
        let color = match (hyperlink, self.color) {
            (Some(color), _) => Some(color),
            (None, Some(color)) => color,
            (None, None) => Some(colors.named("tx1").unwrap_or(Color::BLACK)),
        };
        let mut underline = self.underline.unwrap_or_default();
        if link.is_some() && underline == Underline::None {
            underline = Underline::Single;
        }
        RunStyle {
            size: if size.is_finite() {
                size.clamp(0.5, 1000.0)
            } else {
                18.0
            },
            bold: self.bold.unwrap_or(false),
            italic: self.italic.unwrap_or(false),
            underline,
            strike: self.strike.unwrap_or(false),
            caps: self.caps.unwrap_or_default(),
            baseline: self.baseline.filter(|v| v.is_finite()).unwrap_or(0.0),
            spacing: self.spacing.filter(|v| v.is_finite()).unwrap_or(0.0),
            latin: self.latin.clone(),
            ea: self.ea.clone(),
            cs: self.cs.clone(),
            sym: self.sym.clone(),
            color: color.unwrap_or(Color::BLACK),
            fancy,
            visible: color.is_some_and(|color| color.alpha > 0.0),
            highlight: self.highlight,
            link,
            outline: self.outline.flatten().filter(|(_, width)| *width > 0.0),
        }
    }
}

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

#[derive(Debug, Clone, PartialEq)]
pub enum BulletKind {
    None,
    Char(String),
    /// The numbering scheme, such as "arabicPeriod", and where it starts.
    Auto(String, u32),
    /// A picture, by the relationship id of its `a:blip`.
    Picture(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum BulletSize {
    #[default]
    Follow,
    Percent(f32),
    Points(f32),
}

#[derive(Debug, Clone, Default)]
pub struct ParaProps {
    pub align: Option<Align>,
    pub rtl: Option<bool>,
    pub mar_l: Option<f32>,
    pub mar_r: Option<f32>,
    pub indent: Option<f32>,
    pub line: Option<Spacing>,
    pub before: Option<Spacing>,
    pub after: Option<Spacing>,
    pub tabs: Option<Vec<(f32, TabKind)>>,
    pub default_tab: Option<f32>,
    pub bullet: Option<BulletKind>,
    /// `Some(None)` follows the text.
    pub bullet_font: Option<Option<Rc<str>>>,
    pub bullet_size: Option<BulletSize>,
    pub bullet_color: Option<Option<Color>>,
}

/// A paragraph with every question answered.
#[derive(Debug, Clone)]
pub struct ParaStyle {
    pub align: Align,
    pub rtl: bool,
    pub mar_l: f32,
    pub mar_r: f32,
    pub indent: f32,
    pub line: Spacing,
    pub before: Spacing,
    pub after: Spacing,
    pub tabs: Vec<(f32, TabKind)>,
    pub default_tab: f32,
    pub bullet: BulletKind,
    pub bullet_font: Option<Rc<str>>,
    pub bullet_size: BulletSize,
    pub bullet_color: Option<Color>,
}

/// A size shrunk by autofit, which PowerPoint draws in whole points, half up.
fn snapped_size(size: f32, scale: f32) -> f32 {
    if scale >= 1.0 {
        return size;
    }
    ((size * scale * 1000.0).round() / 1000.0 + 0.5)
        .floor()
        .max(1.0)
}

fn spacing(node: Node<'_>) -> Option<Spacing> {
    if let Some(percent) = child(node, "spcPct").and_then(|n| number(n, "val")) {
        return Some(Spacing::Percent(percent / 100_000.0));
    }
    child(node, "spcPts")
        .and_then(|n| number(n, "val"))
        .map(|points| Spacing::Points(points / 100.0))
}

fn tabs(node: Node<'_>) -> Vec<(f32, TabKind)> {
    let mut stops: Vec<_> = children(node, "tab")
        .filter_map(|tab| {
            let kind = match tab.attribute("algn") {
                Some("r") => TabKind::Right,
                Some("ctr" | "dec") => TabKind::Center,
                _ => TabKind::Left,
            };
            Some((number(tab, "pos")? / EMU, kind))
        })
        .filter(|(position, _)| position.is_finite())
        .collect();
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    stops
}

impl ParaProps {
    /// Lays what `node` (`a:pPr`, `a:lvl1pPr` and the like) says over `self`.
    pub fn apply(&mut self, node: Node<'_>, colors: &dyn Colors) {
        match node.attribute("algn") {
            Some("l") => self.align = Some(Align::Left),
            Some("ctr") => self.align = Some(Align::Center),
            Some("r") => self.align = Some(Align::Right),
            Some("just" | "justLow") => self.align = Some(Align::Justify),
            Some("dist" | "thaiDist") => self.align = Some(Align::Distribute),
            _ => {}
        }
        self.rtl = flag(node, "rtl").or(self.rtl);
        let length = |name| number(node, name).map(|value| value / EMU);
        self.mar_l = length("marL").or(self.mar_l);
        self.mar_r = length("marR").or(self.mar_r);
        self.indent = length("indent").or(self.indent);
        self.default_tab = length("defTabSz").or(self.default_tab);
        for element in node.children().filter(Node::is_element) {
            self.apply_child(element, colors);
        }
    }

    fn apply_child(&mut self, element: Node<'_>, colors: &dyn Colors) {
        match element.tag_name().name() {
            "lnSpc" => self.line = spacing(element).or(self.line),
            "spcBef" => self.before = spacing(element).or(self.before),
            "spcAft" => self.after = spacing(element).or(self.after),
            "tabLst" => self.tabs = Some(tabs(element)),
            "buNone" => self.bullet = Some(BulletKind::None),
            "buChar" => {
                let text = element.attribute("char").unwrap_or("\u{2022}");
                self.bullet = Some(BulletKind::Char(text.to_string()));
            }
            "buAutoNum" => {
                let scheme = element.attribute("type").unwrap_or("arabicPeriod");
                let start = number(element, "startAt").map_or(1, |v| v.max(1.0) as u32);
                self.bullet = Some(BulletKind::Auto(scheme.to_string(), start));
            }
            "buBlip" => {
                let id = child(element, "blip")
                    .and_then(|blip| blip.attribute((RELATIONSHIPS, "embed")))
                    .unwrap_or_default();
                self.bullet = Some(BulletKind::Picture(id.to_string()));
            }
            "buFont" => self.bullet_font = Some(typeface(element)),
            "buFontTx" => self.bullet_font = Some(None),
            "buSzPct" => {
                let percent = number(element, "val").map(|v| v / 100_000.0);
                self.bullet_size = percent.map(BulletSize::Percent).or(self.bullet_size);
            }
            "buSzPts" => {
                let points = number(element, "val").map(|v| v / 100.0);
                self.bullet_size = points.map(BulletSize::Points).or(self.bullet_size);
            }
            "buSzTx" => self.bullet_size = Some(BulletSize::Follow),
            "buClr" => self.bullet_color = Some(colors.color(element)),
            "buClrTx" => self.bullet_color = Some(None),
            _ => {}
        }
    }

    /// Answers what is still open. `reduction` is the autofit's share taken
    /// off percent line spacing.
    pub fn resolve(&self, reduction: f32) -> ParaStyle {
        let line = match self.line.unwrap_or(Spacing::Percent(1.0)) {
            Spacing::Percent(percent) => {
                // PowerPoint keeps line spacing in whole percent, half up.
                let whole = (percent * 100.0 + 0.5).floor() / 100.0;
                Spacing::Percent((whole - reduction).max(0.2))
            }
            points => points,
        };
        let finite = |value: Option<f32>| value.filter(|v| v.is_finite()).unwrap_or(0.0);
        ParaStyle {
            align: self.align.unwrap_or_default(),
            rtl: self.rtl.unwrap_or(false),
            mar_l: finite(self.mar_l),
            mar_r: finite(self.mar_r),
            indent: finite(self.indent),
            line,
            before: self.before.unwrap_or(Spacing::Points(0.0)),
            after: self.after.unwrap_or(Spacing::Points(0.0)),
            tabs: self.tabs.clone().unwrap_or_default(),
            default_tab: self
                .default_tab
                .filter(|v| v.is_finite() && *v > 1.0)
                .unwrap_or(72.0),
            bullet: self.bullet.clone().unwrap_or(BulletKind::None),
            bullet_font: self.bullet_font.clone().flatten(),
            bullet_size: self.bullet_size.unwrap_or_default(),
            bullet_color: self.bullet_color.flatten(),
        }
    }
}

/// What the body itself says before its own list style and paragraphs.
pub struct Base<'a> {
    pub size: f32,
    pub color: Option<Color>,
    pub typeface: Option<&'a str>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
}

/// Puts the `a:defPPr` and level `level` (from 0) paragraph properties of a
/// list style over the paragraph and run properties.
fn apply_list(
    list: Node<'_>,
    level: usize,
    paragraph: &mut ParaProps,
    run: &mut RunProps,
    colors: &dyn Colors,
) {
    let name = format!("lvl{}pPr", level + 1);
    for element in list.children().filter(Node::is_element) {
        let tag = element.tag_name().name();
        if tag != "defPPr" && tag != name {
            continue;
        }
        paragraph.apply(element, colors);
        if let Some(defaults) = child(element, "defRPr") {
            run.apply(defaults, colors);
        }
    }
}

/// The properties a paragraph at `level` starts from: every inherited list,
/// then what the shape's style says, then the body's own list style.
pub fn level_props(
    lists: &[Node<'_>],
    own: Option<Node<'_>>,
    level: usize,
    base: &Base<'_>,
    colors: &dyn Colors,
) -> (ParaProps, RunProps) {
    let mut paragraph = ParaProps::default();
    let mut run = RunProps {
        size: Some(base.size),
        ..RunProps::default()
    };
    for list in lists {
        apply_list(*list, level, &mut paragraph, &mut run, colors);
    }
    if let Some(color) = base.color {
        run.color = Some(Some(color));
        run.fancy = None;
    }
    if let Some(name) = base.typeface.filter(|name| !name.is_empty()) {
        run.latin = Some(Rc::from(name));
    }
    run.bold = base.bold.or(run.bold);
    run.italic = base.italic.or(run.italic);
    if let Some(own) = own {
        apply_list(own, level, &mut paragraph, &mut run, colors);
    }
    (paragraph, run)
}

/// Puts a paragraph's own `a:pPr` over the properties of its level. Its
/// `a:defRPr` is the default for the paragraph's runs, above every list
/// style and below each run's `a:rPr`; python-pptx writes `paragraph.font`
/// there.
pub fn paragraph_props(
    mut paragraph: ParaProps,
    mut run: RunProps,
    own: Option<Node<'_>>,
    colors: &dyn Colors,
) -> (ParaProps, RunProps) {
    if let Some(own) = own {
        paragraph.apply(own, colors);
        if let Some(defaults) = child(own, "defRPr") {
            run.apply(defaults, colors);
        }
    }
    (paragraph, run)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl Colors for Fake {
        fn color(&self, node: Node<'_>) -> Option<Color> {
            let hex = node
                .descendants()
                .find_map(|n| n.attribute("val").filter(|_| n.has_tag_name("srgbClr")))?;
            let value = u32::from_str_radix(hex, 16).ok()?;
            let channel = |shift: u32| ((value >> shift) & 255u32) as f32 / 255.0;
            Some(Color::rgb(channel(16), channel(8), channel(0)))
        }

        fn named(&self, name: &str) -> Option<Color> {
            (name == "hlink").then_some(Color::rgb(0.0, 0.0, 1.0))
        }
    }

    fn doc(xml: &str) -> roxmltree::Document<'_> {
        roxmltree::Document::parse(xml).unwrap()
    }

    #[test]
    fn later_layers_win_and_shape_style_sits_between() {
        let master = doc(
            r#"<s><lvl1pPr marL="127000"><defRPr sz="3200" b="1"><solidFill><srgbClr val="FF0000"/></solidFill></defRPr></lvl1pPr></s>"#,
        );
        let own = doc(r#"<l><lvl1pPr><defRPr sz="2000"/></lvl1pPr></l>"#);
        let base = Base {
            size: 18.0,
            color: Some(Color::rgb(0.0, 1.0, 0.0)),
            typeface: Some("Georgia"),
            bold: None,
            italic: Some(true),
        };
        let (paragraph, run) = level_props(
            &[master.root_element()],
            Some(own.root_element()),
            0,
            &base,
            &Fake,
        );
        assert_eq!(paragraph.mar_l, Some(10.0));
        assert_eq!(run.size, Some(20.0));
        assert_eq!(run.bold, Some(true));
        assert_eq!(run.italic, Some(true));
        assert_eq!(run.color, Some(Some(Color::rgb(0.0, 1.0, 0.0))));
        assert_eq!(run.latin.as_deref(), Some("Georgia"));
    }

    #[test]
    fn other_levels_are_not_read() {
        let list = doc(r#"<s><lvl2pPr marL="254000"/></s>"#);
        let base = Base {
            size: 18.0,
            color: None,
            typeface: None,
            bold: None,
            italic: None,
        };
        let (paragraph, _) = level_props(&[list.root_element()], None, 0, &base, &Fake);
        assert_eq!(paragraph.mar_l, None);
        let (paragraph, _) = level_props(&[list.root_element()], None, 1, &base, &Fake);
        assert_eq!(paragraph.mar_l, Some(20.0));
    }

    #[test]
    fn run_properties_read_effects() {
        let xml = doc(
            r#"<r sz="1400" u="dblHeavy" strike="sngStrike" cap="small" baseline="-25000" spc="150"><gradFill><gsLst><gs pos="0"><srgbClr val="000000"/></gs><gs pos="100"><srgbClr val="FFFFFF"/></gs></gsLst></gradFill></r>"#,
        );
        let mut run = RunProps::default();
        run.apply(xml.root_element(), &Fake);
        let style = run.resolve(0.5, &Fake);
        assert_eq!(style.size, 7.0);
        assert_eq!(style.underline, Underline::Heavy);
        assert!(style.strike);
        assert_eq!(style.caps, Caps::Small);
        assert_eq!(style.baseline, -0.25);
        assert_eq!(style.spacing, 1.5);
        assert!((style.color.red - 0.5).abs() < 1e-6);
    }

    #[test]
    fn no_fill_hides_and_links_are_blue_and_underlined() {
        let hidden = doc(r#"<r><noFill/></r>"#);
        let mut run = RunProps::default();
        run.apply(hidden.root_element(), &Fake);
        assert!(!run.resolve(1.0, &Fake).visible);

        let link = doc(
            r#"<r xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><hlinkClick r:id="rId2"/></r>"#,
        );
        let mut run = RunProps::default();
        run.apply(link.root_element(), &Fake);
        let style = run.resolve(1.0, &Fake);
        assert_eq!(style.link.as_deref().map(|l| l.id.as_str()), Some("rId2"));
        assert_eq!(style.underline, Underline::Single);
        assert_eq!(style.color, Color::rgb(0.0, 0.0, 1.0));
    }

    #[test]
    fn run_outlines_and_picture_bullets_are_read() {
        let run =
            doc(r#"<r><ln w="25400"><solidFill><srgbClr val="00FF00"/></solidFill></ln></r>"#);
        let mut props = RunProps::default();
        props.apply(run.root_element(), &Fake);
        assert_eq!(
            props.resolve(1.0, &Fake).outline,
            Some((Color::rgb(0.0, 1.0, 0.0), 2.0))
        );
        let none = doc(r#"<r><ln><noFill/></ln></r>"#);
        props.apply(none.root_element(), &Fake);
        assert_eq!(props.resolve(1.0, &Fake).outline, None);
        let bullet = doc(
            r#"<p xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><buBlip><blip r:embed="rId7"/></buBlip></p>"#,
        );
        let mut para = ParaProps::default();
        para.apply(bullet.root_element(), &Fake);
        assert_eq!(para.bullet, Some(BulletKind::Picture("rId7".into())));
    }

    #[test]
    fn autofit_sizes_and_line_spacing_are_whole_numbers() {
        assert_eq!(snapped_size(15.0, 0.5), 8.0);
        assert_eq!(snapped_size(31.0, 0.5), 16.0);
        assert_eq!(snapped_size(14.0, 1.0), 14.0);
        let mut para = ParaProps {
            line: Some(Spacing::Percent(1.00015)),
            ..ParaProps::default()
        };
        assert_eq!(para.resolve(0.0).line, Spacing::Percent(1.0));
        para.line = Some(Spacing::Percent(1.005));
        assert!(matches!(para.resolve(0.0).line, Spacing::Percent(p) if (p - 1.01).abs() < 1e-4));
    }

    #[test]
    fn paragraph_spacing_tabs_and_bullets() {
        let xml = doc(
            r#"<p algn="just" marL="342900" indent="-342900"><lnSpc><spcPct val="90000"/></lnSpc><spcBef><spcPts val="600"/></spcBef><tabLst><tab pos="1270000" algn="r"/><tab pos="635000"/></tabLst><buClr><srgbClr val="FF0000"/></buClr><buSzPct val="80000"/><buFont typeface="Wingdings"/><buChar char="&#167;"/></p>"#,
        );
        let mut props = ParaProps::default();
        props.apply(xml.root_element(), &Fake);
        let style = props.resolve(0.1);
        assert_eq!(style.align, Align::Justify);
        assert_eq!(style.indent, -27.0);
        assert!(matches!(style.line, Spacing::Percent(p) if (p - 0.8).abs() < 1e-5));
        assert_eq!(style.before, Spacing::Points(6.0));
        assert_eq!(
            style.tabs,
            vec![(50.0, TabKind::Left), (100.0, TabKind::Right)]
        );
        assert_eq!(style.bullet, BulletKind::Char("§".into()));
        assert_eq!(style.bullet_font.as_deref(), Some("Wingdings"));
        assert_eq!(style.bullet_size, BulletSize::Percent(0.8));
        assert_eq!(style.bullet_color, Some(Color::rgb(1.0, 0.0, 0.0)));
    }

    #[test]
    fn paragraph_default_run_properties_sit_between_lists_and_runs() {
        let list = doc(r#"<s><lvl1pPr><defRPr sz="3200" b="1" i="1"/></lvl1pPr></s>"#);
        let base = Base {
            size: 18.0,
            color: None,
            typeface: None,
            bold: None,
            italic: None,
        };
        let (paragraph, run) = level_props(&[list.root_element()], None, 0, &base, &Fake);
        let own = doc(
            r#"<pPr algn="ctr"><defRPr sz="2400" b="0" cap="all"><solidFill><srgbClr val="FF0000"/></solidFill></defRPr></pPr>"#,
        );
        let (paragraph, run) = paragraph_props(paragraph, run, Some(own.root_element()), &Fake);
        assert_eq!(paragraph.align, Some(Align::Center));
        assert_eq!(run.size, Some(24.0));
        assert_eq!(run.bold, Some(false));
        assert_eq!(run.italic, Some(true));
        assert_eq!(run.caps, Some(Caps::All));
        // A run states only its size; the rest still comes from the defaults.
        let mut text = run.clone();
        text.apply(doc(r#"<rPr sz="1000"/>"#).root_element(), &Fake);
        assert_eq!(text.size, Some(10.0));
        assert_eq!(text.resolve(1.0, &Fake).color, Color::rgb(1.0, 0.0, 0.0));
    }

    #[test]
    fn an_empty_run_properties_element_changes_nothing() {
        let mut run = RunProps {
            size: Some(30.0),
            bold: Some(true),
            ..RunProps::default()
        };
        run.apply(doc("<rPr/>").root_element(), &Fake);
        assert_eq!(
            (run.size, run.bold, run.underline),
            (Some(30.0), Some(true), None)
        );
    }
}
