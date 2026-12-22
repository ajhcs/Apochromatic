//! What layout produces: a flat list of simple things to draw, and the
//! shared state (fonts, colors) used to make it.

use crate::chart::model::Kind;
use crate::chart::model::{Chart, LineSpec, Marker, Plot, Series, Shape, Spec, Symbol, TextStyle};
use crate::types::{Color, Path, Point, Rect, Segment};

/// Enough for a dense chart; more would only slow drawing down.
const MAX_PRIMITIVES: usize = 400_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub text: String,
    pub face: String,
    pub size: f32,
    pub bold: bool,
    pub color: Color,
    pub x: f32,
    /// The baseline.
    pub y: f32,
    /// 0 puts `x` at the text's start, 0.5 at its middle, 1 at its end.
    pub anchor: f32,
    /// Degrees clockwise about (`x`, `y`).
    pub rotate: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Prim {
    Fill {
        path: Path,
        color: Color,
    },
    Stroke {
        path: Path,
        color: Color,
        width: f32,
        dash: Vec<f32>,
        round: bool,
    },
    /// A fill that darkens toward the bottom, as Office's "intense" chart
    /// styles draw series: `rect` is the box the shading spans.
    Shaded {
        path: Path,
        rect: Rect,
        color: Color,
    },
    Text(Label),
    /// Limits what follows, until the matching `Restore`, to a rectangle.
    Clip(Rect),
    Restore,
}

/// How wide text draws. The drawing stage answers with real fonts; tests
/// with a fixed guess.
pub trait Measure {
    fn width(&self, text: &str, face: &str, size: f32, bold: bool) -> f32;
}

#[derive(Debug, Default)]
pub struct Sheet {
    pub prims: Vec<Prim>,
}

impl Sheet {
    fn push(&mut self, prim: Prim) {
        if self.prims.len() < MAX_PRIMITIVES {
            self.prims.push(prim);
        }
    }

    pub fn fill(&mut self, path: Path, color: Color) {
        if color.alpha > 0.0 {
            self.push(Prim::Fill { path, color });
        }
    }

    /// Fills a series shape as its look says: flat or shaded.
    pub fn fill_look(&mut self, path: Path, look: &Look, color: Color) {
        if !look.shaded {
            return self.fill(path, color);
        }
        let Some(rect) = bounds(&path) else {
            return self.fill(path, color);
        };
        if color.alpha > 0.0 {
            self.push(Prim::Shaded { path, rect, color });
        }
    }

    pub fn rect(&mut self, rect: Rect, color: Color) {
        self.fill(Path::rect(rect), color);
    }

    pub fn stroke(&mut self, path: Path, line: &Line) {
        if line.width > 0.0 && line.color.alpha > 0.0 {
            self.push(Prim::Stroke {
                path,
                color: line.color,
                width: line.width,
                dash: line.dash.clone(),
                round: line.round,
            });
        }
    }

    pub fn segment(&mut self, from: (f32, f32), to: (f32, f32), line: &Line) {
        self.stroke(polyline(&[from, to]), line);
    }

    pub fn text(&mut self, label: Label) {
        if !label.text.is_empty() && label.size > 0.0 {
            self.push(Prim::Text(label));
        }
    }

    pub fn clip(&mut self, rect: Rect) {
        self.push(Prim::Clip(rect));
    }

    pub fn restore(&mut self) {
        self.push(Prim::Restore);
    }
}

/// A line to stroke, with its paint settled.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub color: Color,
    pub width: f32,
    pub dash: Vec<f32>,
    pub round: bool,
}

impl Line {
    pub fn plain(color: Color, width: f32) -> Self {
        Self {
            color,
            width,
            dash: Vec::new(),
            round: false,
        }
    }

    /// From what a file says; `None` when it asks for no line.
    pub fn from_spec(spec: &LineSpec, default: Option<Color>, width: f32) -> Option<Self> {
        let color = match spec.paint {
            Spec::Off => return None,
            Spec::Color(color) => color,
            Spec::Auto => default?,
        };
        let width = spec.width.unwrap_or(width);
        Some(Self {
            color,
            width,
            dash: spec.dash.iter().map(|part| part * width.max(1.0)).collect(),
            round: false,
        })
    }
}

/// A side of a solid that faces away from the light.
pub fn shaded(color: Color, light: f32) -> Color {
    Color {
        red: color.red * light,
        green: color.green * light,
        blue: color.blue * light,
        alpha: color.alpha,
    }
}

pub fn polyline(points: &[(f32, f32)]) -> Path {
    let mut segments = Vec::with_capacity(points.len());
    for (i, (x, y)) in points.iter().enumerate() {
        let point = Point { x: *x, y: *y };
        segments.push(if i == 0 {
            Segment::Move(point)
        } else {
            Segment::Line(point)
        });
    }
    Path(segments)
}

pub fn polygon(points: &[(f32, f32)]) -> Path {
    let mut path = polyline(points);
    if !path.0.is_empty() {
        path.0.push(Segment::Close);
    }
    path
}

pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Path {
    const K: f32 = 0.552_284_8;
    let at = |x, y| Point { x, y };
    Path(vec![
        Segment::Move(at(cx + rx, cy)),
        Segment::Curve(
            at(cx + rx, cy + K * ry),
            at(cx + K * rx, cy + ry),
            at(cx, cy + ry),
        ),
        Segment::Curve(
            at(cx - K * rx, cy + ry),
            at(cx - rx, cy + K * ry),
            at(cx - rx, cy),
        ),
        Segment::Curve(
            at(cx - rx, cy - K * ry),
            at(cx - K * rx, cy - ry),
            at(cx, cy - ry),
        ),
        Segment::Curve(
            at(cx + K * rx, cy - ry),
            at(cx + rx, cy - K * ry),
            at(cx + rx, cy),
        ),
        Segment::Close,
    ])
}

/// Text settled to what drawing needs.
#[derive(Debug, Clone)]
pub struct Font {
    pub face: String,
    pub size: f32,
    pub bold: bool,
    pub color: Color,
}

pub struct Ctx<'a> {
    pub chart: &'a Chart,
    pub measure: &'a dyn Measure,
    pub width: f32,
    pub height: f32,
}

impl Ctx<'_> {
    /// A style over the chart's own, then the defaults.
    pub fn font(&self, own: &TextStyle, size: f32, bold: bool) -> Font {
        let style = own.over(&self.chart.base);
        Font {
            face: style.typeface.unwrap_or_else(|| self.chart.font.clone()),
            size: style.size.unwrap_or(size).max(1.0),
            bold: style.bold.unwrap_or(bold),
            color: style.color.unwrap_or(self.chart.tx1),
        }
    }

    /// Axis lines and gridlines nobody styled: the text colour, lightened
    /// toward the paper (the Office 2007 tint).
    pub fn rule(&self) -> Color {
        let c = self.chart.tx1;
        let dark = (c.red + c.green + c.blue) / 3.0 < 0.5;
        let toward = if dark { 1.0 } else { 0.0 };
        let mix = |v: f32| v + (toward - v) * 0.53;
        Color {
            red: mix(c.red),
            green: mix(c.green),
            blue: mix(c.blue),
            alpha: 1.0,
        }
    }

    pub fn text_width(&self, text: &str, font: &Font) -> f32 {
        self.measure.width(text, &font.face, font.size, font.bold)
    }

    /// Draws one line with its baseline set from the middle of the text.
    pub fn label(
        &self,
        sheet: &mut Sheet,
        text: &str,
        font: &Font,
        x: f32,
        middle: f32,
        anchor: f32,
    ) {
        self.label_rotated(
            sheet,
            text,
            font,
            (x, middle + font.size * 0.34),
            anchor,
            0.0,
        );
    }

    pub fn label_rotated(
        &self,
        sheet: &mut Sheet,
        text: &str,
        font: &Font,
        at: (f32, f32),
        anchor: f32,
        rotate: f32,
    ) {
        sheet.text(Label {
            text: text.to_string(),
            face: font.face.clone(),
            size: font.size,
            bold: font.bold,
            color: font.color,
            x: at.0,
            y: at.1,
            anchor,
            rotate,
        });
    }

    /// The colour of the n-th of `count` series or points. The chart style
    /// picks the scheme: 1 is greys, 2 the accents in turn, and 3 to 8 one
    /// accent from dark to light (the same again every eight styles).
    pub fn series_color(&self, n: usize, count: usize) -> Color {
        let mode = (usize::from(self.chart.style).max(1) - 1) % 8;
        match mode {
            1 => self.accent(n),
            0 => {
                const TINTS: [f32; 6] = [0.885, 0.55, 0.78, 0.925, 0.70, 0.30];
                let grey = 1.0 - TINTS[n % 6];
                Color::rgb(grey, grey, grey)
            }
            _ => {
                let base = self.accent(mode - 2);
                if count < 2 {
                    return base;
                }
                let place = (n.min(count - 1) + 1) as f32 / (count + 1) as f32;
                let amount = (place - 0.4) * 1.4;
                let (toward, share) = if amount < 0.0 {
                    (0.0, -amount)
                } else {
                    (1.0, amount)
                };
                let mix = |v: f32| v + (toward - v) * share;
                Color {
                    red: mix(base.red),
                    green: mix(base.green),
                    blue: mix(base.blue),
                    alpha: base.alpha,
                }
            }
        }
    }

    /// The accent for the n-th series or point, and darker and lighter
    /// turns of them after the sixth, as Office does.
    pub fn accent(&self, n: usize) -> Color {
        let accents = &self.chart.accents;
        let base = accents.get(n % 6).copied().unwrap_or(Color::BLACK);
        match (n / 6) % 4 {
            0 => base,
            1 => adjust(base, 0.6, 0.0),
            2 => adjust(base, 0.8, 0.2),
            _ => adjust(base, 0.6, 0.4),
        }
    }

    /// Fill, outline and marker for a series, or one of its points.
    pub fn look(&self, plot: &Plot, series: &Series, order: usize, point: Option<usize>) -> Look {
        let color_at = point.filter(|_| plot.vary_colors).unwrap_or(order);
        let count = match point {
            Some(_) if plot.vary_colors => series.values.len(),
            _ => self.chart.plots.iter().map(|p| p.series.len()).sum(),
        };
        let base = self.series_color(color_at, count);
        let own: Option<&Shape> = point.and_then(|p| series.points.get(&p));
        let fill = match own.map(|s| s.fill).filter(|f| *f != Spec::Auto) {
            Some(spec) => spec,
            None => series.shape.fill,
        };
        let line_spec = match own.map(|s| &s.line).filter(|l| l.paint != Spec::Auto) {
            Some(line) => line,
            None => &series.shape.line,
        };
        let (fill, line) = match plot.kind {
            Kind::Line | Kind::Scatter => (
                None,
                Line::from_spec(line_spec, Some(base), style_line_width(self.chart.style))
                    .map(|l| Line { round: true, ..l }),
            ),
            Kind::Radar if !plot.filled => (
                None,
                Line::from_spec(line_spec, Some(base), style_line_width(self.chart.style))
                    .map(|l| Line { round: true, ..l }),
            ),
            Kind::Pie | Kind::Doughnut => (
                paint(fill, base),
                Line::from_spec(line_spec, Some(Color::WHITE), 1.0),
            ),
            _ => (paint(fill, base), Line::from_spec(line_spec, None, 0.75)),
        };
        let shaded = matches!(
            plot.kind,
            Kind::Bar | Kind::Area | Kind::Pie | Kind::Doughnut | Kind::Radar
        ) && own.map(|s| s.fill).filter(|f| *f != Spec::Auto).is_none()
            && series.shape.fill == Spec::Auto
            && intense(self.chart.style);
        Look {
            fill,
            shaded,
            line,
            base,
        }
    }

    /// The symbol and colors of a point's marker.
    pub fn marker(
        &self,
        series: &Series,
        order: usize,
        point: Option<usize>,
        base: Color,
    ) -> Option<Mark> {
        let marker: &Marker = point
            .and_then(|p| series.point_markers.get(&p))
            .unwrap_or(&series.marker);
        let symbol = match marker.symbol {
            Symbol::None => return None,
            Symbol::Auto => AUTO_SYMBOLS[order % AUTO_SYMBOLS.len()],
            other => other,
        };
        let fill = match marker.shape.fill {
            Spec::Off => None,
            Spec::Color(color) => Some(color),
            Spec::Auto => Some(base),
        };
        let line = Line::from_spec(&marker.shape.line, Some(base), 0.75);
        Some(Mark {
            symbol,
            size: marker.size,
            fill,
            line,
        })
    }
}

const AUTO_SYMBOLS: [Symbol; 7] = [
    Symbol::Diamond,
    Symbol::Square,
    Symbol::Triangle,
    Symbol::X,
    Symbol::Star,
    Symbol::Circle,
    Symbol::Plus,
];

fn paint(spec: Spec, base: Color) -> Option<Color> {
    match spec {
        Spec::Off => None,
        Spec::Color(color) => Some(color),
        Spec::Auto => Some(base),
    }
}

#[derive(Debug, Clone)]
pub struct Look {
    pub fill: Option<Color>,
    /// The fill is the style's own and is shaded.
    pub shaded: bool,
    pub line: Option<Line>,
    /// The color the series would have without being told.
    pub base: Color,
}

#[derive(Debug, Clone)]
pub struct Mark {
    pub symbol: Symbol,
    pub size: f32,
    pub fill: Option<Color>,
    pub line: Option<Line>,
}

/// Changes lightness as `lumMod` and `lumOff` do.
pub fn adjust(color: Color, modulate: f32, offset: f32) -> Color {
    let (h, s, l) = to_hsl(color);
    from_hsl(h, s, (l * modulate + offset).clamp(0.0, 1.0), color.alpha)
}

/// The corners of what a path covers.
pub fn bounds(path: &Path) -> Option<Rect> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for segment in &path.0 {
        let points: &[Point] = match segment {
            Segment::Move(p) | Segment::Line(p) => std::slice::from_ref(p),
            Segment::Curve(a, b, c) => &[*a, *b, *c],
            Segment::Close => &[],
        };
        for p in points {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
    }
    (x1 > x0 && y1 > y0 && x0.is_finite() && x1.is_finite()).then_some(Rect {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// Styles 17 to 32 and 41 to 48 fill series from the theme's third fill, a
/// gradient; the rest use the plain first one.
pub fn intense(style: u8) -> bool {
    (17..=32).contains(&style) || style >= 41
}

/// How wide the line of a series nobody styled is: the theme's thinnest
/// line (0.75 pt) times 3, 5 or 7 by style, as Office draws them.
pub fn style_line_width(style: u8) -> f32 {
    match style {
        25..=32 => 5.25,
        9..=24 | 33..=48 => 3.75,
        _ => 2.25,
    }
}

/// The stops of Office's third theme fill, bottom to top, for `color`: a
/// shade of 51%, 93% and 94% with a little more saturation.
pub fn shade_stops(color: Color) -> Vec<(f32, Color)> {
    let tone = |shade: f32, sat: f32| {
        let lin = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let back = |v: f32| {
            if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            }
        };
        let dim = Color {
            red: back(lin(color.red) * shade),
            green: back(lin(color.green) * shade),
            blue: back(lin(color.blue) * shade),
            alpha: color.alpha,
        };
        let (h, s, l) = to_hsl(dim);
        from_hsl(h, (s * sat).min(1.0), l, color.alpha)
    };
    vec![
        (0.0, tone(0.51, 1.3)),
        (0.8, tone(0.93, 1.3)),
        (1.0, tone(0.94, 1.35)),
    ]
}

fn to_hsl(color: Color) -> (f32, f32, f32) {
    let (r, g, b) = (color.red, color.green, color.blue);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-6 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32, alpha: f32) -> Color {
    if s <= 0.0 {
        return Color {
            red: l,
            green: l,
            blue: l,
            alpha,
        };
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |mut t: f32| {
        t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    Color {
        red: channel(h + 1.0 / 3.0),
        green: channel(h),
        blue: channel(h - 1.0 / 3.0),
        alpha,
    }
}

/// Black or white, whichever reads on `background`.
pub fn contrast(background: Color) -> Color {
    let luminance = 0.299 * background.red + 0.587 * background.green + 0.114 * background.blue;
    if luminance < 0.55 {
        Color::WHITE
    } else {
        Color::rgb(0.25, 0.25, 0.25)
    }
}

/// A marker's outline, as paths to fill and to stroke.
pub fn symbol_path(symbol: Symbol, x: f32, y: f32, size: f32) -> (Path, bool) {
    let r = size / 2.0;
    match symbol {
        Symbol::Circle | Symbol::Dot | Symbol::Auto | Symbol::None => (ellipse(x, y, r, r), true),
        Symbol::Square => (
            polygon(&[
                (x - r, y - r),
                (x + r, y - r),
                (x + r, y + r),
                (x - r, y + r),
            ]),
            true,
        ),
        Symbol::Diamond => (
            polygon(&[
                (x, y - r * 1.2),
                (x + r * 1.2, y),
                (x, y + r * 1.2),
                (x - r * 1.2, y),
            ]),
            true,
        ),
        Symbol::Triangle => (
            polygon(&[(x, y - r * 1.1), (x + r * 1.1, y + r), (x - r * 1.1, y + r)]),
            true,
        ),
        Symbol::X => (
            Path(vec![
                Segment::Move(Point { x: x - r, y: y - r }),
                Segment::Line(Point { x: x + r, y: y + r }),
                Segment::Move(Point { x: x + r, y: y - r }),
                Segment::Line(Point { x: x - r, y: y + r }),
            ]),
            false,
        ),
        Symbol::Plus => (
            Path(vec![
                Segment::Move(Point { x: x - r, y }),
                Segment::Line(Point { x: x + r, y }),
                Segment::Move(Point { x, y: y - r }),
                Segment::Line(Point { x, y: y + r }),
            ]),
            false,
        ),
        Symbol::Star => (
            Path(vec![
                Segment::Move(Point { x: x - r, y: y - r }),
                Segment::Line(Point { x: x + r, y: y + r }),
                Segment::Move(Point { x: x + r, y: y - r }),
                Segment::Line(Point { x: x - r, y: y + r }),
                Segment::Move(Point { x, y: y - r * 1.2 }),
                Segment::Line(Point { x, y: y + r * 1.2 }),
            ]),
            false,
        ),
        Symbol::Dash => (
            polygon(&[
                (x - r, y - r * 0.3),
                (x + r, y - r * 0.3),
                (x + r, y + r * 0.3),
                (x - r, y + r * 0.3),
            ]),
            true,
        ),
    }
}

/// Draws one marker.
pub fn draw_mark(sheet: &mut Sheet, mark: &Mark, x: f32, y: f32) {
    let (path, closed) = symbol_path(mark.symbol, x, y, mark.size);
    if closed {
        if let Some(color) = mark.fill {
            sheet.fill(path.clone(), color);
        }
        if let Some(line) = &mark.line {
            sheet.stroke(path, line);
        }
    } else {
        let color = mark
            .line
            .as_ref()
            .map(|l| l.color)
            .or(mark.fill)
            .unwrap_or(Color::BLACK);
        sheet.stroke(path, &Line::plain(color, 1.0));
    }
}
