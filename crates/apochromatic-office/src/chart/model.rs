//! What a chart part says, read into plain values. Nothing here draws or
//! measures; colors come through [`Theme`] so the stage can be tested alone.

use std::collections::HashMap;

use roxmltree::Document;

use crate::package::{Node, child, children};
use crate::types::Color;

/// How the deck's theme answers.
pub trait Theme {
    /// The color `node` holds as a child, changes applied.
    fn color(&self, node: Node<'_>) -> Option<Color>;
    fn named(&self, name: &str) -> Option<Color>;
    fn typeface(&self, name: &str) -> String;
}

const MAX_SERIES: usize = 512;
const MAX_POINTS: usize = 1_000_000;
const MAX_TOTAL_POINTS: usize = 8_000_000;
const MAX_TEXT: usize = 400;

/// A paint a chart part may leave to its defaults.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Spec {
    #[default]
    Auto,
    Off,
    Color(Color),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LineSpec {
    pub paint: Spec,
    /// Points.
    pub width: Option<f32>,
    /// On and off lengths in line widths.
    pub dash: Vec<f32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    pub fill: Spec,
    pub line: LineSpec,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextStyle {
    pub size: Option<f32>,
    pub bold: Option<bool>,
    pub color: Option<Color>,
    pub typeface: Option<String>,
    /// Degrees, clockwise positive as on screen.
    pub rotation: Option<f32>,
}

impl TextStyle {
    /// Fills what this leaves unsaid from `base`.
    pub fn over(&self, base: &Self) -> Self {
        Self {
            size: self.size.or(base.size),
            bold: self.bold.or(base.bold),
            color: self.color.or(base.color),
            typeface: self.typeface.clone().or_else(|| base.typeface.clone()),
            rotation: self.rotation.or(base.rotation),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Text {
    pub lines: Vec<String>,
    pub style: TextStyle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Manual {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub inner: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Title {
    /// `None` takes the series name.
    pub text: Option<Text>,
    pub style: TextStyle,
    pub overlay: bool,
    pub layout: Option<Manual>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LegendSide {
    #[default]
    Right,
    Left,
    Top,
    Bottom,
    TopRight,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Legend {
    pub side: LegendSide,
    pub overlay: bool,
    pub style: TextStyle,
    pub shape: Shape,
    pub hidden: Vec<usize>,
    pub layout: Option<Manual>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
    Scatter,
    Bubble,
    Radar,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Grouping {
    #[default]
    Clustered,
    Stacked,
    Percent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbol {
    Auto,
    None,
    Circle,
    Square,
    Diamond,
    Triangle,
    X,
    Plus,
    Star,
    Dash,
    Dot,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub symbol: Symbol,
    /// Points.
    pub size: f32,
    pub shape: Shape,
}

impl Default for Marker {
    fn default() -> Self {
        Self {
            symbol: Symbol::Auto,
            size: 5.0,
            shape: Shape::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelSide {
    Center,
    InsideEnd,
    InsideBase,
    OutsideEnd,
    BestFit,
    Left,
    Right,
    Above,
    Below,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Labels {
    pub value: bool,
    pub category: bool,
    pub series: bool,
    pub percent: bool,
    pub side: Option<LabelSide>,
    pub format: Option<String>,
    pub linked: bool,
    pub style: TextStyle,
    pub separator: Option<String>,
    pub deleted: bool,
    /// Text that replaces the label.
    pub text: Option<String>,
    /// Labels set for single points.
    pub points: Vec<(usize, Labels)>,
}

impl Labels {
    pub fn shows_anything(&self) -> bool {
        (!self.deleted && (self.value || self.category || self.series || self.percent))
            || self.text.is_some()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Series {
    pub index: usize,
    pub name: Option<String>,
    /// Missing values are NaN.
    pub values: Vec<f64>,
    pub xs: Vec<f64>,
    pub sizes: Vec<f64>,
    pub value_format: String,
    pub shape: Shape,
    pub marker: Marker,
    pub points: HashMap<usize, Shape>,
    pub point_markers: HashMap<usize, Marker>,
    pub explosions: HashMap<usize, f32>,
    pub explosion: f32,
    pub labels: Option<Labels>,
    pub smooth: bool,
}

#[derive(Debug, Clone)]
pub struct Plot {
    pub kind: Kind,
    pub series: Vec<Series>,
    pub axes: Vec<i64>,
    /// Bars lie down.
    pub horizontal: bool,
    pub grouping: Grouping,
    /// Percent of a bar's width.
    pub gap: f32,
    /// Percent of a bar's width, negative to leave room.
    pub overlap: Option<f32>,
    pub vary_colors: bool,
    /// Percent.
    pub hole: f32,
    /// Degrees clockwise from the top.
    pub first_angle: f32,
    pub lines: bool,
    pub smooth: bool,
    pub filled: bool,
    pub bubble_scale: f32,
    pub labels: Option<Labels>,
    /// How far a chart in three dimensions leans to the reader, in degrees.
    pub tilt: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisKind {
    Category,
    Value,
    Date,
    Series,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tick {
    None,
    In,
    Out,
    Cross,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelPlace {
    NextTo,
    Low,
    High,
    Hidden,
}

#[derive(Debug, Clone)]
pub struct Axis {
    pub id: i64,
    pub kind: AxisKind,
    pub deleted: bool,
    /// `l`, `r`, `t` or `b`.
    pub position: char,
    pub reversed: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub major: Option<f64>,
    pub log_base: Option<f64>,
    pub crosses_max: bool,
    pub crosses_at: Option<f64>,
    pub cross_between: Option<bool>,
    pub grid: Option<LineSpec>,
    pub minor_grid: Option<LineSpec>,
    pub tick: Tick,
    pub label_place: LabelPlace,
    pub format: Option<String>,
    pub linked: bool,
    pub style: TextStyle,
    pub title: Option<Title>,
    pub line: LineSpec,
    pub has_line_spec: bool,
    pub tick_skip: Option<usize>,
}

impl Default for Axis {
    fn default() -> Self {
        Self {
            id: 0,
            kind: AxisKind::Value,
            deleted: false,
            position: 'l',
            reversed: false,
            min: None,
            max: None,
            major: None,
            log_base: None,
            crosses_max: false,
            crosses_at: None,
            cross_between: None,
            grid: None,
            minor_grid: None,
            tick: Tick::Out,
            label_place: LabelPlace::NextTo,
            format: None,
            linked: true,
            style: TextStyle::default(),
            title: None,
            line: LineSpec::default(),
            has_line_spec: false,
            tick_skip: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Blanks {
    #[default]
    Gap,
    Zero,
    Span,
}

#[derive(Debug, Clone)]
pub struct Chart {
    pub title: Option<Title>,
    pub legend: Option<Legend>,
    pub plots: Vec<Plot>,
    pub axes: Vec<Axis>,
    /// Category names, from the first series that has them.
    pub categories: Vec<String>,
    /// The same as numbers where they are (dates).
    pub category_numbers: Vec<f64>,
    pub category_format: String,
    pub plot_layout: Option<Manual>,
    pub chart_shape: Shape,
    pub plot_fill: Spec,
    pub base: TextStyle,
    pub font: String,
    pub accents: Vec<Color>,
    pub blanks: Blanks,
    /// The chart asks for a title made from its one series' name.
    pub auto_title: bool,
    /// Whether the chart states its text styles at all.
    pub styled: bool,
    /// The theme's main text colour.
    pub tx1: Color,
    /// The chart style, 1 to 48, which decides the look of what is not styled.
    pub style: u8,
}

pub enum Parsed {
    Chart(Box<Chart>),
    /// A chart type not drawn here, with its title.
    Other(Option<String>),
}

const DEFAULT_ACCENTS: [(u8, u8, u8); 6] = [
    (0x44, 0x72, 0xC4),
    (0xED, 0x7D, 0x31),
    (0xA5, 0xA5, 0xA5),
    (0xFF, 0xC0, 0x00),
    (0x5B, 0x9B, 0xD5),
    (0x70, 0xAD, 0x47),
];

pub fn parse(xml: &str, theme: &dyn Theme) -> Option<Parsed> {
    // A chart this large holds more points than any slide can show; its
    // tree would cost hundreds of megabytes.
    let options = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 6_000_000,
    };
    let document = Document::parse_with_options(xml, options).ok()?;
    let root = document.root_element();
    if root.tag_name().name() != "chartSpace" {
        return None;
    }
    let foreign = root
        .tag_name()
        .namespace()
        .is_some_and(|ns| ns.contains("chartex"));
    let chart_node = child(root, "chart")?;
    if foreign {
        return Some(Parsed::Other(foreign_title(chart_node)));
    }
    let area = child(chart_node, "plotArea")?;
    let mut state = State::default();
    let plots: Vec<Plot> = area
        .children()
        .filter(|node| node.is_element())
        .filter_map(|node| plot(node, theme, &mut state))
        .collect();
    let axes = area
        .children()
        .filter(|node| node.is_element())
        .filter_map(|node| axis(node, theme))
        .collect();
    if plots.is_empty() {
        return Some(Parsed::Other(title_text(chart_node, theme)));
    }
    let base = child(root, "txPr")
        .map(|node| text_style(node, theme))
        .unwrap_or_default();
    let accents = (1..=6)
        .map(|n| theme.named(&format!("accent{n}")))
        .enumerate()
        .map(|(i, found)| {
            found.unwrap_or_else(|| {
                let (r, g, b) = DEFAULT_ACCENTS[i];
                rgb8(r, g, b)
            })
        })
        .collect();
    Some(Parsed::Chart(Box::new(Chart {
        title: child(chart_node, "title").map(|node| title(node, theme)),
        legend: child(chart_node, "legend").map(|node| legend(node, theme)),
        plots,
        axes,
        categories: state.categories,
        category_numbers: state.category_numbers,
        category_format: state.category_format,
        plot_layout: child(area, "layout").and_then(manual),
        chart_shape: shape(child(root, "spPr"), theme),
        plot_fill: shape(child(area, "spPr"), theme).fill,
        font: theme.typeface("+mn-lt"),
        base,
        accents,
        blanks: match attr(child(chart_node, "dispBlanksAs")) {
            Some("zero") => Blanks::Zero,
            Some("span") => Blanks::Span,
            _ => Blanks::Gap,
        },
        auto_title: child(chart_node, "autoTitleDeleted")
            .is_some_and(|node| flag_of(Some(node)) == Some(false)),
        styled: child(root, "txPr").is_some(),
        tx1: theme.named("tx1").unwrap_or(Color::BLACK),
        style: chart_style(root),
    })))
}

pub fn rgb8(r: u8, g: u8, b: u8) -> Color {
    Color::rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

#[derive(Default)]
struct State {
    categories: Vec<String>,
    category_numbers: Vec<f64>,
    category_format: String,
    series: usize,
    points: usize,
}

fn attr<'a>(node: Option<Node<'a>>) -> Option<&'a str> {
    node?.attribute("val")
}

fn number_of(node: Option<Node<'_>>) -> Option<f64> {
    attr(node)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
}

/// An element that is on without a value, as `c:smooth` often is.
fn flag_of(node: Option<Node<'_>>) -> Option<bool> {
    let node = node?;
    Some(match node.attribute("val") {
        None => true,
        Some(value) => matches!(value.trim(), "1" | "true" | "on"),
    })
}

/// The style number: the newer `c14:style` (100 more than the old one) if
/// there is one, else `c:style`, else 2, the default.
fn chart_style(root: Node<'_>) -> u8 {
    let found = root
        .children()
        .flat_map(|node| std::iter::once(node).chain(node.children().flat_map(|n| n.children())))
        .filter(|node| node.is_element() && node.tag_name().name() == "style")
        .filter_map(|node| node.attribute("val")?.trim().parse::<u32>().ok())
        .collect::<Vec<_>>();
    let newer = found.iter().find(|v| (101..=148).contains(*v));
    let value = newer
        .map(|v| v - 100)
        .or_else(|| found.iter().copied().find(|v| (1..=48).contains(v)));
    value.unwrap_or(2) as u8
}

/// The title of a chart too large to parse, found by scanning the text.
pub fn quick_title(xml: &str) -> Option<String> {
    let from = xml.find(":title>").or_else(|| xml.find("<title>"))?;
    let rest = &xml[from..];
    let end = rest
        .find("title>")
        .and_then(|_| rest[6..].find("title>"))
        .map_or(rest.len(), |n| n + 6);
    let rest = &rest[..end.min(rest.len())];
    let mut text = String::new();
    let mut at = 0;
    while let Some(open) = rest[at..].find(":t>").or_else(|| rest[at..].find("<t>")) {
        let start = at + open + 3;
        let Some(len) = rest[start..].find('<') else {
            break;
        };
        text.push_str(&rest[start..start + len]);
        at = start + len;
    }
    let text = text
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(200).collect())
}

fn foreign_title(chart: Node<'_>) -> Option<String> {
    let title = child(chart, "title")?;
    let text: String = title
        .descendants()
        .filter(|node| node.is_element() && matches!(node.tag_name().name(), "v" | "t"))
        .filter_map(|node| node.text())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn title_text(chart: Node<'_>, theme: &dyn Theme) -> Option<String> {
    let title = title(child(chart, "title")?, theme);
    Some(title.text?.lines.join(" "))
}

fn plot(node: Node<'_>, theme: &dyn Theme, state: &mut State) -> Option<Plot> {
    let kind = match node.tag_name().name() {
        "barChart" | "bar3DChart" => Kind::Bar,
        "lineChart" | "line3DChart" | "stockChart" => Kind::Line,
        "areaChart" | "area3DChart" => Kind::Area,
        "pieChart" | "pie3DChart" | "ofPieChart" => Kind::Pie,
        "doughnutChart" => Kind::Doughnut,
        "scatterChart" => Kind::Scatter,
        "bubbleChart" => Kind::Bubble,
        "radarChart" => Kind::Radar,
        _ => return None,
    };
    let series = children(node, "ser")
        .filter_map(|ser| series(ser, kind, theme, state))
        .collect();
    let style = attr(child(node, "scatterStyle")).unwrap_or("lineMarker");
    let lines = !(kind == Kind::Scatter && style == "marker");
    let solid = matches!(node.tag_name().name(), "bar3DChart" | "pie3DChart");
    let tilt = solid.then(|| {
        let usual = if kind == Kind::Pie { 30.0 } else { 15.0 };
        let view = node
            .ancestors()
            .nth(2)
            .and_then(|chart| child(chart, "view3D"));
        view.and_then(|view| number_of(child(view, "rotX")))
            .map_or(usual, |turn| turn.clamp(0.0, 90.0) as f32)
    });
    let radar = attr(child(node, "radarStyle")).unwrap_or("standard");
    Some(Plot {
        kind,
        series,
        axes: children(node, "axId")
            .filter_map(|id| id.attribute("val")?.parse().ok())
            .collect(),
        horizontal: attr(child(node, "barDir")) == Some("bar"),
        grouping: match attr(child(node, "grouping")) {
            Some("stacked") => Grouping::Stacked,
            Some("percentStacked") => Grouping::Percent,
            _ => Grouping::Clustered,
        },
        gap: number_of(child(node, "gapWidth")).unwrap_or(150.0) as f32,
        overlap: number_of(child(node, "overlap")).map(|value| value as f32),
        vary_colors: flag_of(child(node, "varyColors"))
            .unwrap_or(matches!(kind, Kind::Pie | Kind::Doughnut)),
        hole: number_of(child(node, "holeSize")).unwrap_or(50.0) as f32,
        first_angle: number_of(child(node, "firstSliceAng")).unwrap_or(0.0) as f32,
        lines,
        smooth: style == "smoothMarker" || style == "smooth",
        filled: radar == "filled",
        bubble_scale: number_of(child(node, "bubbleScale")).unwrap_or(100.0) as f32,
        labels: child(node, "dLbls").map(|d| series_labels(node, d, theme)),
        tilt,
    })
}

fn series(node: Node<'_>, kind: Kind, theme: &dyn Theme, state: &mut State) -> Option<Series> {
    if state.series >= MAX_SERIES || state.points >= MAX_TOTAL_POINTS {
        return None;
    }
    let position = state.series;
    state.series += 1;
    let xy = matches!(kind, Kind::Scatter | Kind::Bubble);
    let (values, value_format) = numbers(child(node, if xy { "yVal" } else { "val" }));
    state.points += values.len();
    let xs = if xy {
        let xs = numbers_or_positions(child(node, "xVal"));
        state.points += xs.len();
        xs
    } else {
        Vec::new()
    };
    if state.categories.is_empty()
        && !xy
        && let Some(cat) = child(node, "cat")
    {
        let (names, nums, format) = categories(cat);
        state.categories = names;
        state.category_numbers = nums;
        state.category_format = format;
    }
    let sizes = if kind == Kind::Bubble {
        numbers(child(node, "bubbleSize")).0
    } else {
        Vec::new()
    };
    let marker_node = child(node, "marker");
    let mut points = HashMap::new();
    let mut point_markers = HashMap::new();
    let mut explosions = HashMap::new();
    for point in children(node, "dPt").take(10_000) {
        let Some(idx) = number_of(child(point, "idx")).map(|n| n.max(0.0) as usize) else {
            continue;
        };
        points.insert(idx, shape(child(point, "spPr"), theme));
        if let Some(marker_node) = child(point, "marker") {
            point_markers.insert(idx, marker(marker_node, theme));
        }
        if let Some(explosion) = number_of(child(point, "explosion")) {
            explosions.insert(idx, explosion as f32);
        }
    }
    Some(Series {
        index: number_of(child(node, "idx")).map_or(position, |n| n.max(0.0) as usize),
        name: child(node, "tx").and_then(single_text),
        values,
        xs,
        sizes,
        value_format,
        shape: shape(child(node, "spPr"), theme),
        marker: marker_node
            .map(|node| marker(node, theme))
            .unwrap_or_default(),
        points,
        point_markers,
        explosions,
        explosion: number_of(child(node, "explosion")).unwrap_or(0.0) as f32,
        labels: child(node, "dLbls").map(|d| series_labels(node, d, theme)),
        smooth: flag_of(child(node, "smooth")).unwrap_or(false),
    })
}

fn marker(node: Node<'_>, theme: &dyn Theme) -> Marker {
    let symbol = match attr(child(node, "symbol")) {
        Some("none") => Symbol::None,
        Some("circle") => Symbol::Circle,
        Some("square") => Symbol::Square,
        Some("diamond") => Symbol::Diamond,
        Some("triangle") => Symbol::Triangle,
        Some("x") => Symbol::X,
        Some("plus") => Symbol::Plus,
        Some("star") => Symbol::Star,
        Some("dash") => Symbol::Dash,
        Some("dot") => Symbol::Dot,
        _ => Symbol::Auto,
    };
    Marker {
        symbol,
        size: number_of(child(node, "size")).map_or(5.0, |size| size.clamp(2.0, 72.0) as f32),
        shape: shape(child(node, "spPr"), theme),
    }
}

/// A name given as a reference with its saved value, or as a literal.
fn single_text(node: Node<'_>) -> Option<String> {
    let found = node
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "v")?;
    let text = found.text()?.trim();
    (!text.is_empty()).then(|| text.chars().take(MAX_TEXT).collect())
}

/// The element holding `c:pt` children, below a `c:cat`, `c:val` and so on.
fn cache<'a>(holder: Node<'a>) -> Option<Node<'a>> {
    let inner = holder.children().find(|node| node.is_element())?;
    match inner.tag_name().name() {
        "numRef" => child(inner, "numCache"),
        "strRef" => child(inner, "strCache"),
        "multiLvlStrRef" => child(child(inner, "multiLvlStrCache")?, "lvl"),
        "numLit" | "strLit" => Some(inner),
        _ => None,
    }
}

fn count_of(cache: Node<'_>) -> usize {
    let counted = number_of(child(cache, "ptCount")).map_or(0, |count| count.max(0.0) as usize);
    let seen = children(cache, "pt")
        .filter_map(|pt| pt.attribute("idx")?.parse::<usize>().ok())
        .max()
        .map_or(0, |last| last.saturating_add(1));
    counted.max(seen).min(MAX_POINTS)
}

fn format_of(cache: Node<'_>) -> String {
    child(cache, "formatCode")
        .and_then(|node| node.text())
        .map_or_else(|| "General".to_string(), |text| text.trim().to_string())
}

fn numbers(holder: Option<Node<'_>>) -> (Vec<f64>, String) {
    let Some(cache) = holder.and_then(cache) else {
        return (Vec::new(), "General".to_string());
    };
    let mut values = vec![f64::NAN; count_of(cache)];
    for pt in children(cache, "pt") {
        let Some(idx) = pt
            .attribute("idx")
            .and_then(|idx| idx.parse::<usize>().ok())
        else {
            continue;
        };
        let parsed = child(pt, "v")
            .and_then(|v| v.text())
            .and_then(|text| text.trim().parse::<f64>().ok())
            .filter(|value| value.is_finite());
        if let (Some(slot), Some(parsed)) = (values.get_mut(idx), parsed) {
            *slot = parsed;
        }
    }
    (values, format_of(cache))
}

/// X values: numbers, or the positions 1, 2, 3 where the cache holds names.
fn numbers_or_positions(holder: Option<Node<'_>>) -> Vec<f64> {
    let (values, _) = numbers(holder);
    if values.iter().any(|value| value.is_finite()) || values.is_empty() {
        return values;
    }
    (1..=values.len()).map(|n| n as f64).collect()
}

fn categories(holder: Node<'_>) -> (Vec<String>, Vec<f64>, String) {
    let Some(cache) = cache(holder) else {
        return (Vec::new(), Vec::new(), String::new());
    };
    let count = count_of(cache);
    let mut names = vec![String::new(); count];
    let mut numbers = vec![f64::NAN; count];
    for pt in children(cache, "pt") {
        let Some(idx) = pt
            .attribute("idx")
            .and_then(|idx| idx.parse::<usize>().ok())
        else {
            continue;
        };
        let text = child(pt, "v").and_then(|v| v.text()).unwrap_or("");
        if let (Some(name), Some(number)) = (names.get_mut(idx), numbers.get_mut(idx)) {
            *name = text.chars().take(MAX_TEXT).collect();
            *number = text
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .unwrap_or(f64::NAN);
        }
    }
    let numeric = holder
        .children()
        .find(|node| node.is_element())
        .is_some_and(|node| matches!(node.tag_name().name(), "numRef" | "numLit"));
    let format = format_of(cache);
    if !numeric {
        numbers.clear();
    } else {
        // Names the other chart kinds show: the number as its format says.
        for (name, number) in names.iter_mut().zip(&numbers) {
            if number.is_finite() {
                *name = crate::chart::format::format_number(&format, *number);
            }
        }
    }
    (names, numbers, format)
}

/// A series' labels, with the "value from cells" fields filled from the
/// cache saved next to them.
fn series_labels(series: Node<'_>, node: Node<'_>, theme: &dyn Theme) -> Labels {
    let mut found = labels(node, theme);
    let cells: Vec<(usize, String)> = series
        .descendants()
        .find(|n| n.tag_name().name() == "dlblRangeCache")
        .map(|cache| {
            children(cache, "pt")
                .take(10_000)
                .filter_map(|pt| {
                    let idx = pt.attribute("idx")?.parse().ok()?;
                    let text = child(pt, "v")?.text()?;
                    Some((idx, text.chars().take(MAX_TEXT).collect()))
                })
                .collect()
        })
        .unwrap_or_default();
    for (idx, label) in &mut found.points {
        if let Some(text) = &mut label.text
            && text.contains("[CELLRANGE]")
        {
            let cell = cells
                .iter()
                .find(|c| c.0 == *idx)
                .map_or("", |c| c.1.as_str());
            *text = text.replace("[CELLRANGE]", cell);
        }
    }
    found
}

fn labels(node: Node<'_>, theme: &dyn Theme) -> Labels {
    let mut found = labels_flags(node, theme);
    found.points = children(node, "dLbl")
        .take(10_000)
        .filter_map(|point| {
            let idx = number_of(child(point, "idx"))? as usize;
            let mut own = labels_flags(point, theme);
            own.text = child(point, "tx").and_then(rich_text);
            if child(point, "showVal").is_none() && own.text.is_none() && !own.deleted {
                own = Labels {
                    points: Vec::new(),
                    ..found.clone()
                };
            }
            Some((idx, own))
        })
        .collect();
    found
}

fn labels_flags(node: Node<'_>, theme: &dyn Theme) -> Labels {
    let side = match attr(child(node, "dLblPos")) {
        Some("ctr") => Some(LabelSide::Center),
        Some("inEnd") => Some(LabelSide::InsideEnd),
        Some("inBase") => Some(LabelSide::InsideBase),
        Some("outEnd") => Some(LabelSide::OutsideEnd),
        Some("bestFit") => Some(LabelSide::BestFit),
        Some("l") => Some(LabelSide::Left),
        Some("r") => Some(LabelSide::Right),
        Some("t") => Some(LabelSide::Above),
        Some("b") => Some(LabelSide::Below),
        _ => None,
    };
    let format = child(node, "numFmt");
    Labels {
        value: flag_of(child(node, "showVal")).unwrap_or(false),
        category: flag_of(child(node, "showCatName")).unwrap_or(false),
        series: flag_of(child(node, "showSerName")).unwrap_or(false),
        percent: flag_of(child(node, "showPercent")).unwrap_or(false),
        side,
        format: format
            .and_then(|f| f.attribute("formatCode"))
            .map(str::to_string),
        linked: format
            .and_then(|f| flag_of_attr(f, "sourceLinked"))
            .unwrap_or(false),
        style: child(node, "txPr")
            .map(|node| text_style(node, theme))
            .unwrap_or_default(),
        separator: child(node, "separator")
            .and_then(|s| s.text())
            .map(str::to_string),
        deleted: flag_of(child(node, "delete")).unwrap_or(false),
        text: None,
        points: Vec::new(),
    }
}

fn flag_of_attr(node: Node<'_>, name: &str) -> Option<bool> {
    Some(matches!(node.attribute(name)?.trim(), "1" | "true"))
}

/// The text of a `c:tx` holding rich text, with its fields as they read.
fn rich_text(node: Node<'_>) -> Option<String> {
    let rich = child(node, "rich")?;
    let text = paragraphs(rich).join("\n");
    (!text.is_empty()).then_some(text)
}

fn paragraphs(rich: Node<'_>) -> Vec<String> {
    children(rich, "p")
        .take(50)
        .map(|paragraph| {
            let mut line = String::new();
            for part in paragraph.children().filter(|node| node.is_element()) {
                match part.tag_name().name() {
                    "r" | "fld" => {
                        if let Some(text) = child(part, "t").and_then(|t| t.text()) {
                            line.push_str(text);
                        }
                    }
                    "br" => line.push(' '),
                    _ => {}
                }
            }
            line.chars().take(MAX_TEXT).collect()
        })
        .collect()
}

fn title(node: Node<'_>, theme: &dyn Theme) -> Title {
    let text = child(node, "tx").and_then(|tx| {
        if let Some(rich) = child(tx, "rich") {
            let mut lines = paragraphs(rich);
            while lines.last().is_some_and(|line| line.is_empty()) {
                lines.pop();
            }
            let style = rich_style(rich, theme);
            return (!lines.is_empty()).then_some(Text { lines, style });
        }
        single_text(tx).map(|text| Text {
            lines: vec![text],
            style: TextStyle::default(),
        })
    });
    Title {
        text,
        style: child(node, "txPr")
            .map(|node| text_style(node, theme))
            .unwrap_or_default(),
        overlay: flag_of(child(node, "overlay")).unwrap_or(false),
        layout: child(node, "layout").and_then(manual),
    }
}

fn legend(node: Node<'_>, theme: &dyn Theme) -> Legend {
    Legend {
        side: match attr(child(node, "legendPos")) {
            Some("l") => LegendSide::Left,
            Some("t") => LegendSide::Top,
            Some("b") => LegendSide::Bottom,
            Some("tr") => LegendSide::TopRight,
            _ => LegendSide::Right,
        },
        overlay: flag_of(child(node, "overlay")).unwrap_or(false),
        style: child(node, "txPr")
            .map(|node| text_style(node, theme))
            .unwrap_or_default(),
        shape: shape(child(node, "spPr"), theme),
        hidden: children(node, "legendEntry")
            .filter(|entry| flag_of(child(*entry, "delete")).unwrap_or(false))
            .filter_map(|entry| Some(number_of(child(entry, "idx"))? as usize))
            .collect(),
        layout: child(node, "layout").and_then(manual),
    }
}

fn manual(layout: Node<'_>) -> Option<Manual> {
    let node = child(layout, "manualLayout")?;
    let fraction = |name: &str| number_of(child(node, name)).map(|v| v as f32);
    let found = Manual {
        x: fraction("x"),
        y: fraction("y"),
        width: fraction("w"),
        height: fraction("h"),
        inner: attr(child(node, "layoutTarget")) == Some("inner"),
    };
    let edge = |mode: &str| attr(child(node, mode)).is_none_or(|mode| mode == "edge");
    // Offsets from the default place are not worth guessing at.
    (edge("xMode") && edge("yMode")).then_some(found)
}

fn axis(node: Node<'_>, theme: &dyn Theme) -> Option<Axis> {
    let kind = match node.tag_name().name() {
        "catAx" => AxisKind::Category,
        "valAx" => AxisKind::Value,
        "dateAx" => AxisKind::Date,
        "serAx" => AxisKind::Series,
        _ => return None,
    };
    let scaling = child(node, "scaling");
    let format = child(node, "numFmt");
    let line = child(node, "spPr");
    let id = child(node, "axId")?.attribute("val")?.parse().ok()?;
    Some(Axis {
        id,
        kind,
        deleted: flag_of(child(node, "delete")).unwrap_or(false),
        position: attr(child(node, "axPos"))
            .and_then(|p| p.chars().next())
            .unwrap_or('b'),
        reversed: attr(scaling.and_then(|s| child(s, "orientation"))) == Some("maxMin"),
        min: number_of(scaling.and_then(|s| child(s, "min"))),
        max: number_of(scaling.and_then(|s| child(s, "max"))),
        major: number_of(child(node, "majorUnit")).filter(|m| *m > 0.0),
        log_base: number_of(scaling.and_then(|s| child(s, "logBase"))).filter(|b| *b > 1.0),
        crosses_max: attr(child(node, "crosses")) == Some("max"),
        crosses_at: number_of(child(node, "crossesAt")),
        cross_between: attr(child(node, "crossBetween")).map(|v| v == "between"),
        grid: child(node, "majorGridlines").map(|g| shape(child(g, "spPr"), theme).line),
        minor_grid: child(node, "minorGridlines").map(|g| shape(child(g, "spPr"), theme).line),
        tick: match attr(child(node, "majorTickMark")) {
            Some("none") => Tick::None,
            Some("in") => Tick::In,
            Some("cross") => Tick::Cross,
            _ => Tick::Out,
        },
        label_place: match attr(child(node, "tickLblPos")) {
            Some("low") => LabelPlace::Low,
            Some("high") => LabelPlace::High,
            Some("none") => LabelPlace::Hidden,
            _ => LabelPlace::NextTo,
        },
        format: format
            .and_then(|f| f.attribute("formatCode"))
            .map(str::to_string),
        linked: format
            .and_then(|f| flag_of_attr(f, "sourceLinked"))
            .unwrap_or(true),
        style: child(node, "txPr")
            .map(|n| text_style(n, theme))
            .unwrap_or_default(),
        title: child(node, "title").map(|n| title(n, theme)),
        line: shape(line, theme).line,
        has_line_spec: line.is_some(),
        tick_skip: number_of(child(node, "tickLblSkip")).map(|n| n.max(1.0) as usize),
    })
}

/// Text properties from a `c:txPr`: the paragraph's defaults.
fn text_style(node: Node<'_>, theme: &dyn Theme) -> TextStyle {
    let mut style = child(node, "p")
        .and_then(|p| child(p, "pPr"))
        .and_then(|ppr| child(ppr, "defRPr"))
        .map(|run| run_style(run, theme))
        .unwrap_or_default();
    style.rotation = child(node, "bodyPr")
        .and_then(|body| body.attribute("rot"))
        .and_then(|rot| rot.parse::<f32>().ok())
        .map(|rot| rot / 60_000.0);
    style
}

/// Rich text: the first run's properties over the paragraph's defaults.
fn rich_style(rich: Node<'_>, theme: &dyn Theme) -> TextStyle {
    let own = text_style(rich, theme);
    let run = child(rich, "p")
        .and_then(|p| child(p, "r"))
        .and_then(|r| child(r, "rPr"))
        .map(|rpr| run_style(rpr, theme))
        .unwrap_or_default();
    run.over(&own)
}

fn run_style(run: Node<'_>, theme: &dyn Theme) -> TextStyle {
    TextStyle {
        size: run
            .attribute("sz")
            .and_then(|sz| sz.parse::<f32>().ok())
            .map(|sz| (sz / 100.0).clamp(1.0, 400.0)),
        bold: run.attribute("b").map(|b| matches!(b, "1" | "true")),
        color: child(run, "solidFill").and_then(|fill| theme.color(fill)),
        typeface: child(run, "latin")
            .and_then(|latin| latin.attribute("typeface"))
            .filter(|face| !face.is_empty())
            .map(|face| theme.typeface(face)),
        rotation: None,
    }
}

fn shape(properties: Option<Node<'_>>, theme: &dyn Theme) -> Shape {
    let Some(properties) = properties else {
        return Shape::default();
    };
    Shape {
        fill: paint_of(properties, theme),
        line: child(properties, "ln")
            .map(|ln| line(ln, theme))
            .unwrap_or_default(),
    }
}

fn paint_of(parent: Node<'_>, theme: &dyn Theme) -> Spec {
    for node in parent.children().filter(|node| node.is_element()) {
        let found = match node.tag_name().name() {
            "noFill" => Spec::Off,
            "solidFill" => theme.color(node).map_or(Spec::Auto, Spec::Color),
            "gradFill" => child(node, "gsLst")
                .and_then(|list| children(list, "gs").next())
                .and_then(|stop| theme.color(stop))
                .map_or(Spec::Auto, Spec::Color),
            "pattFill" => child(node, "fgClr")
                .and_then(|fg| theme.color(fg))
                .map_or(Spec::Auto, Spec::Color),
            _ => continue,
        };
        return found;
    }
    Spec::Auto
}

fn line(node: Node<'_>, theme: &dyn Theme) -> LineSpec {
    let dash = match attr(child(node, "prstDash")) {
        Some("dot" | "sysDot") => vec![1.0, 1.0],
        Some("dash") => vec![4.0, 3.0],
        Some("sysDash") => vec![3.0, 1.0],
        Some("dashDot" | "sysDashDot") => vec![4.0, 3.0, 1.0, 3.0],
        Some("lgDash") => vec![8.0, 3.0],
        Some("lgDashDot") => vec![8.0, 3.0, 1.0, 3.0],
        _ => Vec::new(),
    };
    LineSpec {
        paint: paint_of(node, theme),
        width: node
            .attribute("w")
            .and_then(|w| w.parse::<f32>().ok())
            .map(|w| (w / crate::types::EMU).clamp(0.0, 100.0)),
        dash,
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;

    /// Colors as a test file writes them, with no theme behind.
    pub struct Plain;

    impl Theme for Plain {
        fn color(&self, node: Node<'_>) -> Option<Color> {
            let inner = node.children().find(|n| n.is_element())?;
            match inner.tag_name().name() {
                "srgbClr" => {
                    let hex = inner.attribute("val")?;
                    let n = u32::from_str_radix(hex, 16).ok()?;
                    Some(rgb8((n >> 16) as u8, (n >> 8) as u8, n as u8))
                }
                name => self.named(inner.attribute("val").unwrap_or(name)),
            }
        }

        fn named(&self, name: &str) -> Option<Color> {
            let index = name.strip_prefix("accent")?.parse::<usize>().ok()?;
            let (r, g, b) = *DEFAULT_ACCENTS.get(index.checked_sub(1)?)?;
            Some(rgb8(r, g, b))
        }

        fn typeface(&self, name: &str) -> String {
            if name.starts_with('+') {
                "Calibri".into()
            } else {
                name.into()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Plain;
    use super::*;

    const BAR: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"
        xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart>
        <c:title><c:tx><c:rich><a:p><a:r><a:rPr sz="1800" b="1"/><a:t>Sales</a:t></a:r></a:p></c:rich></c:tx></c:title>
        <c:autoTitleDeleted val="0"/><c:plotArea><c:barChart><c:barDir val="bar"/>
        <c:grouping val="stacked"/><c:ser><c:idx val="2"/><c:tx><c:strRef><c:strCache><c:pt idx="0"><c:v>North</c:v></c:pt></c:strCache></c:strRef></c:tx>
        <c:spPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:ln w="12700"><a:prstDash val="dash"/></a:ln></c:spPr>
        <c:cat><c:strRef><c:strCache><c:ptCount val="3"/><c:pt idx="0"><c:v>a</c:v></c:pt><c:pt idx="2"><c:v>c</c:v></c:pt></c:strCache></c:strRef></c:cat>
        <c:val><c:numRef><c:numCache><c:formatCode>0.0</c:formatCode><c:ptCount val="3"/><c:pt idx="0"><c:v>1.5</c:v></c:pt><c:pt idx="1"><c:v>#N/A</c:v></c:pt><c:pt idx="2"><c:v>3</c:v></c:pt><c:pt idx="9"><c:v>4</c:v></c:pt></c:numCache></c:numRef></c:val>
        </c:ser><c:gapWidth val="50"/><c:axId val="1"/><c:axId val="2"/></c:barChart>
        <c:catAx><c:axId val="1"/><c:scaling><c:orientation val="maxMin"/></c:scaling><c:axPos val="l"/><c:crossAx val="2"/></c:catAx>
        <c:valAx><c:axId val="2"/><c:scaling><c:max val="10"/><c:min val="0"/></c:scaling><c:axPos val="b"/><c:majorGridlines/><c:numFmt formatCode="0%" sourceLinked="0"/><c:crossAx val="1"/></c:valAx>
        </c:plotArea></c:chart></c:chartSpace>"#;

    fn chart(xml: &str) -> Chart {
        match parse(xml, &Plain) {
            Some(Parsed::Chart(chart)) => *chart,
            _ => panic!("not a chart"),
        }
    }

    #[test]
    fn reads_bars_with_gaps_and_sparse_points() {
        let chart = chart(BAR);
        let plot = &chart.plots[0];
        assert_eq!(plot.kind, Kind::Bar);
        assert!(plot.horizontal);
        assert_eq!(plot.grouping, Grouping::Stacked);
        assert_eq!(plot.gap, 50.0);
        let series = &plot.series[0];
        assert_eq!(series.index, 2);
        assert_eq!(series.name.as_deref(), Some("North"));
        // A point past the stated count still counts: the count is a hint.
        assert_eq!(series.values.len(), 10);
        assert!(series.values[1].is_nan());
        assert_eq!(series.values[2], 3.0);
        assert_eq!(series.value_format, "0.0");
        assert_eq!(chart.categories, ["a", "", "c"]);
        assert_eq!(series.shape.fill, Spec::Color(rgb8(255, 0, 0)));
        assert_eq!(series.shape.line.dash, [4.0, 3.0]);
        assert_eq!(series.shape.line.width, Some(1.0));
    }

    #[test]
    fn reads_axes_and_title() {
        let chart = chart(BAR);
        let title = chart.title.as_ref().and_then(|t| t.text.as_ref()).unwrap();
        assert_eq!(title.lines, ["Sales"]);
        assert_eq!(title.style.size, Some(18.0));
        assert_eq!(title.style.bold, Some(true));
        let value = chart
            .axes
            .iter()
            .find(|a| a.kind == AxisKind::Value)
            .unwrap();
        assert_eq!((value.min, value.max), (Some(0.0), Some(10.0)));
        assert!(value.grid.is_some());
        assert_eq!(value.format.as_deref(), Some("0%"));
        assert!(!value.linked);
        let cat = chart
            .axes
            .iter()
            .find(|a| a.kind == AxisKind::Category)
            .unwrap();
        assert!(cat.reversed);
    }

    #[test]
    fn unknown_parts_report_their_title() {
        let xml = r#"<cx:chartSpace xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex"><cx:chart>
            <cx:title><cx:tx><cx:txData><cx:v>Funnel</cx:v></cx:txData></cx:tx></cx:title></cx:chart></cx:chartSpace>"#;
        match parse(xml, &Plain) {
            Some(Parsed::Other(Some(title))) => assert_eq!(title, "Funnel"),
            _ => panic!("expected a title"),
        }
    }

    #[test]
    fn hostile_counts_stay_bounded() {
        let xml = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart><c:plotArea>
            <c:lineChart><c:ser><c:val><c:numLit><c:ptCount val="4000000000"/><c:pt idx="99999999999"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser></c:lineChart>
            </c:plotArea></c:chart></c:chartSpace>"#;
        let chart = chart(xml);
        assert!(chart.plots[0].series[0].values.len() <= MAX_POINTS);
    }

    #[test]
    fn rejects_other_xml() {
        assert!(parse("<a/>", &Plain).is_none());
        assert!(parse("not xml", &Plain).is_none());
    }

    #[test]
    fn quick_title_reads_runs_without_parsing() {
        let xml = r#"<c:chartSpace><c:chart><c:title><c:tx><c:rich><a:p><a:r><a:t>Sales &amp; </a:t></a:r><a:r><a:t>costs</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea/></c:chart></c:chartSpace>"#;
        assert_eq!(quick_title(xml).as_deref(), Some("Sales & costs"));
        assert_eq!(quick_title("<c:chartSpace/>"), None);
    }

    #[test]
    fn gridlines_take_the_line_they_state() {
        let xml = r#"<c:chartSpace xmlns:c="c" xmlns:a="a"><c:chart><c:plotArea><c:barChart><c:ser><c:idx val="0"/><c:val><c:numLit><c:pt idx="0"><c:v>1</c:v></c:pt></c:numLit></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart>
            <c:valAx><c:axId val="2"/><c:scaling/><c:axPos val="l"/><c:majorGridlines><c:spPr><a:ln w="19050"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:crossAx val="1"/></c:valAx></c:plotArea></c:chart></c:chartSpace>"#;
        let chart = chart(xml);
        let grid = chart.axes[0].grid.clone().expect("grid");
        assert_eq!(grid.width, Some(1.5));
        assert!(matches!(grid.paint, Spec::Color(c) if c.red == 1.0 && c.green == 0.0));
    }

    #[test]
    fn value_from_cells_labels_use_their_cache() {
        let xml = r#"<c:chartSpace xmlns:c="c" xmlns:a="a" xmlns:c15="d"><c:chart><c:plotArea><c:barChart><c:ser><c:idx val="0"/>
            <c:dLbls><c:dLbl><c:idx val="1"/><c:tx><c:rich><a:p><a:fld type="CELLRANGE"><a:t>[CELLRANGE]</a:t></a:fld></a:p></c:rich></c:tx><c:showVal val="0"/></c:dLbl><c:showVal val="0"/></c:dLbls>
            <c:val><c:numLit><c:pt idx="0"><c:v>1</c:v></c:pt></c:numLit></c:val>
            <c:extLst><c:ext><c15:datalabelsRange><c15:dlblRangeCache><c:ptCount val="2"/><c:pt idx="1"><c:v>19.8%</c:v></c:pt></c15:dlblRangeCache></c15:datalabelsRange></c:ext></c:extLst>
            </c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart></c:plotArea></c:chart></c:chartSpace>"#;
        let chart = chart(xml);
        let labels = chart.plots[0].series[0].labels.clone().expect("labels");
        assert_eq!(labels.points[0].1.text.as_deref(), Some("19.8%"));
    }
}
