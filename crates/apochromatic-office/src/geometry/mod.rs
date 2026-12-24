//! Outlines of shapes: Office's presets and drawn ones, both given as
//! formulas over the shape's size.
//!
//! A shape is a list of named values, each worked out from earlier ones, and
//! paths that use them. Presets are kept as short text in that same
//! language (see `presets.rs`) and drawn ones are read from the file, so one
//! interpreter serves both. Values are in EMU, as Office works them, and
//! only the finished points are turned into points.

mod presets;
mod shapes;

use std::collections::HashMap;
use std::f64::consts::PI;
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::package::{Node, child, children};
use crate::types::{EMU, Path, Point, Rect, Segment};

/// A shape's outline, from its own top left.
#[derive(Debug, Clone, Default)]
pub struct Outline {
    pub parts: Vec<Part>,
    /// Where its text goes.
    pub text: Rect,
}

#[derive(Debug, Clone)]
pub struct Part {
    pub path: Path,
    pub stroked: bool,
    /// How much lighter (above 0) or darker (below 0) than the shape's fill;
    /// `None` when it is not filled.
    pub fill: Option<f32>,
}

/// The outline of a shape `width` by `height` points, from the `a:prstGeom`
/// or `a:custGeom` in its properties. A rectangle when it has neither.
pub fn outline(properties: Option<Node<'_>>, width: f32, height: f32) -> Outline {
    let width = if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    };
    let height = if height.is_finite() {
        height.max(0.0)
    } else {
        0.0
    };
    let Some(properties) = properties else {
        return rectangle(width, height);
    };
    if let Some(custom) = child(properties, "custGeom") {
        return custom_outline(custom, width, height);
    }
    if let Some(preset) = child(properties, "prstGeom") {
        let name = preset.attribute("prst").unwrap_or("rect");
        let overrides: Vec<(&str, &str)> = child(preset, "avLst")
            .map(|list| {
                children(list, "gd")
                    .filter_map(|gd| Some((gd.attribute("name")?, gd.attribute("fmla")?)))
                    .collect()
            })
            .unwrap_or_default();
        return preset_outline(name, &overrides, width, height);
    }
    rectangle(width, height)
}

/// The outline of the preset called `name`, for the shapes drawn outside a
/// shape tree, such as chart frames.
pub fn preset_outline(name: &str, overrides: &[(&str, &str)], width: f32, height: f32) -> Outline {
    match presets::definition(name) {
        Some(text) => build(parsed(name, text), overrides, width, height),
        None => rectangle(width, height),
    }
}

/// The name of a preset's adjustment by its place, counted from one.
pub fn adjust_name(preset: &str, place: usize) -> Option<&'static str> {
    let text = presets::definition(preset)?;
    let adjust = parsed(preset, text).adjusts.get(place.checked_sub(1)?)?;
    Some(adjust.name)
}

/// A preset read once, the first time it is drawn. There are fewer than
/// two hundred, so keeping them all costs little.
fn parsed(name: &str, text: &'static str) -> &'static Definition<'static> {
    static PARSED: OnceLock<Mutex<HashMap<String, &'static Definition<'static>>>> = OnceLock::new();
    let mut cache = PARSED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = cache.get(name) {
        return found;
    }
    let definition: &'static Definition<'static> = Box::leak(Box::new(parse_text(text)));
    cache.insert(name.to_string(), definition);
    definition
}

pub fn rectangle(width: f32, height: f32) -> Outline {
    let area = Rect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    Outline {
        parts: vec![Part {
            path: Path::rect(area),
            stroked: true,
            fill: Some(0.0),
        }],
        text: area,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Val,
    Abs,
    Sqrt,
    Mul,
    Add,
    AddDiv,
    If,
    At2,
    Cat2,
    Sat2,
    Cos,
    Sin,
    Tan,
    Max,
    Min,
    Mod,
    Pin,
}

impl Op {
    fn parse(name: &str) -> Option<(Self, usize)> {
        Some(match name {
            "val" => (Self::Val, 1),
            "abs" => (Self::Abs, 1),
            "sqrt" => (Self::Sqrt, 1),
            "*/" => (Self::Mul, 3),
            "+-" => (Self::Add, 3),
            "+/" => (Self::AddDiv, 3),
            "?:" => (Self::If, 3),
            "at2" => (Self::At2, 2),
            "cat2" => (Self::Cat2, 3),
            "sat2" => (Self::Sat2, 3),
            "cos" => (Self::Cos, 2),
            "sin" => (Self::Sin, 2),
            "tan" => (Self::Tan, 2),
            "max" => (Self::Max, 2),
            "min" => (Self::Min, 2),
            "mod" => (Self::Mod, 3),
            "pin" => (Self::Pin, 3),
            _ => return None,
        })
    }
}

#[derive(Debug, Clone)]
struct Guide<'a> {
    name: &'a str,
    op: Op,
    args: [&'a str; 3],
}

#[derive(Debug, Clone, Copy)]
enum Command<'a> {
    Move([&'a str; 2]),
    Line([&'a str; 2]),
    Arc([&'a str; 4]),
    Quad([&'a str; 4]),
    Cubic([&'a str; 6]),
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum FillMode {
    None,
    Norm,
    Lighten,
    LightenLess,
    Darken,
    DarkenLess,
}

#[derive(Debug, Clone)]
struct PathDef<'a> {
    width: f64,
    height: f64,
    fill: FillMode,
    stroke: bool,
    commands: Vec<Command<'a>>,
}

#[derive(Debug, Clone, Default)]
struct Definition<'a> {
    /// Adjust values with their defaults, as formulas.
    adjusts: Vec<Guide<'a>>,
    guides: Vec<Guide<'a>>,
    text: Option<[&'a str; 4]>,
    paths: Vec<PathDef<'a>>,
}

/// Values by name, in EMU, with the built-in ones on demand.
struct Env<'a> {
    vars: HashMap<&'a str, f64>,
    width: f64,
    height: f64,
}

impl<'a> Env<'a> {
    fn value(&self, token: &str) -> f64 {
        if let Ok(number) = token.parse::<f64>() {
            return number;
        }
        if let Some(&value) = self.vars.get(token) {
            return value;
        }
        self.builtin(token).unwrap_or(0.0)
    }

    #[cfg(test)]
    fn known(&self, token: &str) -> bool {
        token.parse::<f64>().is_ok()
            || self.vars.contains_key(token)
            || self.builtin(token).is_some()
    }

    fn builtin(&self, name: &str) -> Option<f64> {
        let (w, h) = (self.width, self.height);
        let short = w.min(h);
        let long = w.max(h);
        match name {
            "l" | "t" => return Some(0.0),
            "r" | "w" => return Some(w),
            "b" | "h" => return Some(h),
            "hc" => return Some(w / 2.0),
            "vc" => return Some(h / 2.0),
            "ss" => return Some(short),
            "ls" => return Some(long),
            _ => {}
        }
        let divide = |prefix: &str, base: f64| -> Option<f64> {
            let count: f64 = name.strip_prefix(prefix)?.parse().ok()?;
            (count > 0.0).then_some(base / count)
        };
        if let Some(value) = divide("wd", w)
            .or_else(|| divide("hd", h))
            .or_else(|| divide("ssd", short))
        {
            return Some(value);
        }
        // Angles: "cd4" is a quarter turn, "3cd4" three of them.
        let at = name.find("cd")?;
        let times: f64 = if at == 0 {
            1.0
        } else {
            name[..at].parse().ok()?
        };
        let parts: f64 = name[at + 2..].parse().ok()?;
        (parts > 0.0).then_some(times * 21_600_000.0 / parts)
    }

    fn run(&self, op: Op, args: [&str; 3]) -> f64 {
        let [x, y, z] = args.map(|token| self.value(token));
        let angle = |value: f64| (value / 60_000.0).to_radians();
        let result = match op {
            Op::Val => x,
            Op::Abs => x.abs(),
            Op::Sqrt => x.max(0.0).sqrt(),
            Op::Mul => {
                if z == 0.0 {
                    0.0
                } else {
                    x * y / z
                }
            }
            Op::Add => x + y - z,
            Op::AddDiv => {
                if z == 0.0 {
                    0.0
                } else {
                    (x + y) / z
                }
            }
            Op::If => {
                if x > 0.0 {
                    y
                } else {
                    z
                }
            }
            Op::At2 => y.atan2(x).to_degrees() * 60_000.0,
            Op::Cat2 => x * z.atan2(y).cos(),
            Op::Sat2 => x * z.atan2(y).sin(),
            Op::Cos => x * angle(y).cos(),
            Op::Sin => x * angle(y).sin(),
            Op::Tan => x * angle(y).tan(),
            Op::Max => x.max(y),
            Op::Min => x.min(y),
            Op::Mod => (x * x + y * y + z * z).sqrt(),
            Op::Pin => {
                if y < x {
                    x
                } else if y > z {
                    z
                } else {
                    y
                }
            }
        };
        if result.is_finite() { result } else { 0.0 }
    }

    fn set(&mut self, guide: &Guide<'a>) {
        let value = self.run(guide.op, guide.args);
        self.vars.insert(guide.name, value);
    }
}

fn parse_formula(text: &str) -> Option<(Op, [&str; 3])> {
    let mut words = text.split_whitespace();
    let (op, arity) = Op::parse(words.next()?)?;
    let mut args = ["0"; 3];
    for slot in args.iter_mut().take(arity) {
        *slot = words.next()?;
    }
    Some((op, args))
}

fn parse_text(text: &'static str) -> Definition<'static> {
    let mut definition = Definition::default();
    for line in text.lines().skip(1) {
        let mut words = line.split_whitespace().peekable();
        match words.peek().copied() {
            Some("a") => {
                words.next();
                let (Some(name), Some(value)) = (words.next(), words.next()) else {
                    continue;
                };
                definition.adjusts.push(Guide {
                    name,
                    op: Op::Val,
                    args: [value, "0", "0"],
                });
            }
            Some("g") => {
                words.next();
                while let Some(name) = words.next() {
                    let Some((op, arity)) = words.next().and_then(Op::parse) else {
                        break;
                    };
                    let mut args = ["0"; 3];
                    for slot in args.iter_mut().take(arity) {
                        *slot = words.next().unwrap_or("0");
                    }
                    definition.guides.push(Guide { name, op, args });
                }
            }
            Some("t") => {
                words.next();
                let found: Vec<&str> = words.collect();
                if let [a, b, c, d] = found[..] {
                    definition.text = Some([a, b, c, d]);
                }
            }
            Some("p") => {
                words.next();
                let mut path = PathDef {
                    width: 0.0,
                    height: 0.0,
                    fill: FillMode::Norm,
                    stroke: true,
                    commands: Vec::new(),
                };
                for flag in words {
                    match flag {
                        "n" => path.fill = FillMode::None,
                        "s0" => path.stroke = false,
                        "lt" => path.fill = FillMode::Lighten,
                        "ll" => path.fill = FillMode::LightenLess,
                        "dk" => path.fill = FillMode::Darken,
                        "dl" => path.fill = FillMode::DarkenLess,
                        other => {
                            if let Some(value) = other.strip_prefix("w=") {
                                path.width = value.parse().unwrap_or(0.0);
                            } else if let Some(value) = other.strip_prefix("h=") {
                                path.height = value.parse().unwrap_or(0.0);
                            }
                        }
                    }
                }
                definition.paths.push(path);
            }
            Some(_) => {
                let Some(path) = definition.paths.last_mut() else {
                    continue;
                };
                let tokens: Vec<&str> = words.collect();
                parse_commands(&tokens, &mut path.commands);
            }
            None => {}
        }
    }
    definition
}

fn parse_commands<'a>(tokens: &[&'a str], into: &mut Vec<Command<'a>>) {
    let mut at = 0;
    while at < tokens.len() {
        let take = |count: usize| tokens.get(at + 1..at + 1 + count);
        let (command, used) = match tokens[at] {
            "M" => match take(2) {
                Some(&[a, b]) => (Command::Move([a, b]), 3),
                _ => return,
            },
            "L" => match take(2) {
                Some(&[a, b]) => (Command::Line([a, b]), 3),
                _ => return,
            },
            "A" => match take(4) {
                Some(&[a, b, c, d]) => (Command::Arc([a, b, c, d]), 5),
                _ => return,
            },
            "Q" => match take(4) {
                Some(&[a, b, c, d]) => (Command::Quad([a, b, c, d]), 5),
                _ => return,
            },
            "C" => match take(6) {
                Some(&[a, b, c, d, e, f]) => (Command::Cubic([a, b, c, d, e, f]), 7),
                _ => return,
            },
            "Z" => (Command::Close, 1),
            _ => return,
        };
        into.push(command);
        at += used;
    }
}

fn custom_outline(custom: Node<'_>, width: f32, height: f32) -> Outline {
    let mut definition = Definition {
        adjusts: guide_list(child(custom, "avLst")),
        guides: guide_list(child(custom, "gdLst")),
        ..Definition::default()
    };
    if let Some(rect) = child(custom, "rect")
        && let (Some(l), Some(t), Some(r), Some(b)) = (
            rect.attribute("l"),
            rect.attribute("t"),
            rect.attribute("r"),
            rect.attribute("b"),
        )
    {
        definition.text = Some([l, t, r, b]);
    }
    if let Some(list) = child(custom, "pathLst") {
        for path in children(list, "path").take(64) {
            definition.paths.push(custom_path(path));
        }
    }
    if definition.paths.is_empty() {
        return rectangle(width, height);
    }
    build(&definition, &[], width, height)
}

fn guide_list<'a>(list: Option<Node<'a>>) -> Vec<Guide<'a>> {
    list.map(|list| {
        children(list, "gd")
            .filter_map(|gd| {
                let (op, args) = parse_formula(gd.attribute("fmla")?)?;
                Some(Guide {
                    name: gd.attribute("name")?,
                    op,
                    args,
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

fn points<'a>(node: Node<'a>) -> Vec<(&'a str, &'a str)> {
    children(node, "pt")
        .filter_map(|pt| Some((pt.attribute("x")?, pt.attribute("y")?)))
        .collect()
}

fn custom_path(path: Node<'_>) -> PathDef<'_> {
    let fill = match path.attribute("fill").unwrap_or("norm") {
        "none" => FillMode::None,
        "lighten" => FillMode::Lighten,
        "lightenLess" => FillMode::LightenLess,
        "darken" => FillMode::Darken,
        "darkenLess" => FillMode::DarkenLess,
        _ => FillMode::Norm,
    };
    let number = |name: &str| {
        path.attribute(name)
            .and_then(|value| value.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let stroke = !matches!(path.attribute("stroke"), Some("0" | "false"));
    let mut commands = Vec::new();
    for node in path
        .children()
        .filter(|node| node.is_element())
        .take(100_000)
    {
        let found = points(node);
        match (node.tag_name().name(), &found[..]) {
            ("moveTo", &[(x, y)]) => commands.push(Command::Move([x, y])),
            ("lnTo", &[(x, y)]) => commands.push(Command::Line([x, y])),
            ("arcTo", _) => {
                let get = |name| node.attribute(name).unwrap_or("0");
                commands.push(Command::Arc([
                    get("wR"),
                    get("hR"),
                    get("stAng"),
                    get("swAng"),
                ]));
            }
            ("quadBezTo", &[(a, b), (c, d)]) => commands.push(Command::Quad([a, b, c, d])),
            ("cubicBezTo", &[(a, b), (c, d), (e, f)]) => {
                commands.push(Command::Cubic([a, b, c, d, e, f]));
            }
            ("close", _) => commands.push(Command::Close),
            _ => {}
        }
    }
    PathDef {
        width: number("w"),
        height: number("h"),
        fill,
        stroke,
        commands,
    }
}

fn build<'a>(
    definition: &Definition<'a>,
    overrides: &[(&str, &str)],
    width: f32,
    height: f32,
) -> Outline {
    let mut env = Env {
        vars: HashMap::with_capacity(64),
        width: f64::from(width) * f64::from(EMU),
        height: f64::from(height) * f64::from(EMU),
    };
    for adjust in &definition.adjusts {
        env.set(adjust);
    }
    for (name, formula) in overrides {
        if let Some((op, args)) = parse_formula(formula)
            && let Some(slot) = definition
                .adjusts
                .iter()
                .find(|adjust| adjust.name == *name)
        {
            let value = env.run(op, args);
            env.vars.insert(slot.name, value);
        }
    }
    for guide in &definition.guides {
        env.set(guide);
    }
    let unit = 1.0 / f64::from(EMU);
    let text = match definition.text {
        Some([l, t, r, b]) => {
            let (l, t, r, b) = (env.value(l), env.value(t), env.value(r), env.value(b));
            Rect {
                x: (l * unit) as f32,
                y: (t * unit) as f32,
                width: ((r - l).max(0.0) * unit) as f32,
                height: ((b - t).max(0.0) * unit) as f32,
            }
        }
        None => Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        },
    };
    let parts = definition
        .paths
        .iter()
        .map(|path| build_path(&env, path, width, height))
        .collect();
    Outline { parts, text }
}

fn build_path(env: &Env<'_>, path: &PathDef<'_>, width: f32, height: f32) -> Part {
    let scale_x = if path.width > 0.0 {
        f64::from(width) / path.width
    } else {
        1.0 / f64::from(EMU)
    };
    let scale_y = if path.height > 0.0 {
        f64::from(height) / path.height
    } else {
        1.0 / f64::from(EMU)
    };
    let mut segments = Vec::with_capacity(path.commands.len() + 4);
    let mut current = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    let out = |x: f64, y: f64| Point {
        x: (x * scale_x) as f32,
        y: (y * scale_y) as f32,
    };
    for command in &path.commands {
        match *command {
            Command::Move([x, y]) => {
                current = (env.value(x), env.value(y));
                start = current;
                segments.push(Segment::Move(out(current.0, current.1)));
            }
            Command::Line([x, y]) => {
                current = (env.value(x), env.value(y));
                segments.push(Segment::Line(out(current.0, current.1)));
            }
            Command::Arc([wr, hr, start_angle, sweep]) => {
                let args = [wr, hr, start_angle, sweep].map(|token| env.value(token));
                if segments.is_empty() {
                    segments.push(Segment::Move(out(current.0, current.1)));
                }
                current = arc(&mut segments, current, args, &out);
            }
            Command::Quad([a, b, c, d]) => {
                let control = (env.value(a), env.value(b));
                let end = (env.value(c), env.value(d));
                let third = |from: f64, to: f64| from + (to - from) * 2.0 / 3.0;
                segments.push(Segment::Curve(
                    out(third(current.0, control.0), third(current.1, control.1)),
                    out(third(end.0, control.0), third(end.1, control.1)),
                    out(end.0, end.1),
                ));
                current = end;
            }
            Command::Cubic([a, b, c, d, e, f]) => {
                let end = (env.value(e), env.value(f));
                segments.push(Segment::Curve(
                    out(env.value(a), env.value(b)),
                    out(env.value(c), env.value(d)),
                    out(end.0, end.1),
                ));
                current = end;
            }
            Command::Close => {
                segments.push(Segment::Close);
                current = start;
            }
        }
    }
    let fill = match path.fill {
        FillMode::None => None,
        FillMode::Norm => Some(0.0),
        FillMode::Lighten => Some(0.4),
        FillMode::LightenLess => Some(0.2),
        FillMode::Darken => Some(-0.4),
        FillMode::DarkenLess => Some(-0.2),
    };
    Part {
        path: Path(segments),
        stroked: path.stroke,
        fill,
    }
}

/// OOXML gives arc angles as seen on the page, where the ellipse is not a
/// circle; the parametric angle that reaches the same point differs.
fn parametric(angle: f64, rx: f64, ry: f64) -> f64 {
    let base = (rx * angle.sin()).atan2(ry * angle.cos());
    base + 2.0 * PI * ((angle - base) / (2.0 * PI)).round()
}

/// Appends an arc from `from` as cubic curves; returns where it ends.
fn arc(
    segments: &mut Vec<Segment>,
    from: (f64, f64),
    [rx, ry, start, sweep]: [f64; 4],
    out: &dyn Fn(f64, f64) -> Point,
) -> (f64, f64) {
    if rx <= 0.0 || ry <= 0.0 || sweep == 0.0 {
        return from;
    }
    let to_radians = |value: f64| (value / 60_000.0).to_radians();
    let (start, sweep) = (
        to_radians(start),
        to_radians(sweep).clamp(-4.0 * PI, 4.0 * PI),
    );
    let first = parametric(start, rx, ry);
    let last = parametric(start + sweep, rx, ry);
    let delta = last - first;
    let center = (from.0 - rx * first.cos(), from.1 - ry * first.sin());
    let pieces = (delta.abs() / (PI / 2.0)).ceil().max(1.0) as usize;
    let step = delta / pieces as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let mut end = from;
    for piece in 0..pieces {
        let a = first + step * piece as f64;
        let b = a + step;
        let point = |angle: f64| (center.0 + rx * angle.cos(), center.1 + ry * angle.sin());
        let tangent = |angle: f64| (-rx * angle.sin(), ry * angle.cos());
        let (p0, p3) = (point(a), point(b));
        let (t0, t3) = (tangent(a), tangent(b));
        segments.push(Segment::Curve(
            out(p0.0 + k * t0.0, p0.1 + k * t0.1),
            out(p3.0 - k * t3.0, p3.1 - k * t3.1),
            out(p3.0, p3.1),
        ));
        end = p3;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(outline: &Outline) -> (f32, f32, f32, f32) {
        let mut found = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for part in &outline.parts {
            for segment in &part.path.0 {
                let points: Vec<Point> = match *segment {
                    Segment::Move(a) | Segment::Line(a) => vec![a],
                    Segment::Curve(a, b, c) => vec![a, b, c],
                    Segment::Close => vec![],
                };
                for point in points {
                    found = (
                        found.0.min(point.x),
                        found.1.min(point.y),
                        found.2.max(point.x),
                        found.3.max(point.y),
                    );
                }
            }
        }
        found
    }

    #[test]
    fn every_preset_resolves_all_its_names() {
        let problems = std::cell::RefCell::new(Vec::new());
        for name in presets::names() {
            let text = presets::definition(name).unwrap();
            let definition = parse_text(text);
            let mut env = Env {
                vars: HashMap::new(),
                width: 100.0 * f64::from(EMU),
                height: 60.0 * f64::from(EMU),
            };
            let check = |env: &Env<'_>, token: &str| {
                if !env.known(token) {
                    problems
                        .borrow_mut()
                        .push(format!("{name}: unknown name {token}"));
                }
            };
            for adjust in &definition.adjusts {
                env.set(adjust);
            }
            for guide in &definition.guides {
                let arity = match guide.op {
                    Op::Val | Op::Abs | Op::Sqrt => 1,
                    Op::At2 | Op::Cos | Op::Sin | Op::Tan | Op::Max | Op::Min => 2,
                    _ => 3,
                };
                for token in &guide.args[..arity] {
                    check(&env, token);
                }
                env.set(guide);
            }
            if let Some(rect) = definition.text {
                rect.iter().for_each(|token| check(&env, token));
            }
            if definition.paths.is_empty() {
                problems.borrow_mut().push(format!("{name} has no path"));
            }
            for path in &definition.paths {
                for command in &path.commands {
                    let tokens: Vec<&str> = match command {
                        Command::Move(t) | Command::Line(t) => t.to_vec(),
                        Command::Arc(t) | Command::Quad(t) => t.to_vec(),
                        Command::Cubic(t) => t.to_vec(),
                        Command::Close => vec![],
                    };
                    tokens.iter().for_each(|token| check(&env, token));
                }
            }
            let outline = preset_outline(name, &[], 100.0, 60.0);
            let (x0, y0, x1, y1) = bounds(&outline);
            let slack = 60.0;
            if !(x0 >= -slack && y0 >= -slack && x1 <= 100.0 + slack && y1 <= 60.0 + slack) {
                problems
                    .borrow_mut()
                    .push(format!("{name} strays: {x0} {y0} {x1} {y1}"));
            }
        }
        let problems = problems.into_inner();
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn rounded_rectangle_follows_its_adjustment() {
        let outline = preset_outline("roundRect", &[("adj", "val 50000")], 100.0, 40.0);
        let (x0, y0, x1, y1) = bounds(&outline);
        assert!((x0 - 0.0).abs() < 0.01 && (y0 - 0.0).abs() < 0.01);
        assert!((x1 - 100.0).abs() < 0.01 && (y1 - 40.0).abs() < 0.01);
        // At 50% the left edge is a half circle: its curve reaches the middle.
        let reaches_middle = outline.parts[0].path.0.iter().any(
            |segment| matches!(segment, Segment::Curve(_, _, end) if (end.y - 20.0).abs() < 0.01),
        );
        assert!(reaches_middle);
    }

    #[test]
    fn arcs_follow_visual_angles_on_ellipses() {
        let at = |x: f64, y: f64| Point {
            x: x as f32,
            y: y as f32,
        };
        // A quarter turn from the right on a wide ellipse ends at the bottom.
        let mut segments = vec![Segment::Move(at(100.0, 0.0))];
        let end = arc(
            &mut segments,
            (100.0, 0.0),
            [100.0, 50.0, 0.0, 5_400_000.0],
            &at,
        );
        assert!(end.0.abs() < 1e-6 && (end.1 - 50.0).abs() < 1e-6, "{end:?}");
        // Half way there, as seen on the page, is on the diagonal.
        let mut segments = vec![Segment::Move(at(100.0, 0.0))];
        let end = arc(
            &mut segments,
            (100.0, 0.0),
            [100.0, 50.0, 0.0, 2_700_000.0],
            &at,
        );
        assert!(
            (end.0 - 44.72).abs() < 0.01 && (end.1 - 44.72).abs() < 0.01,
            "{end:?}"
        );
        // Backwards round to the top, and a sweep of more than half a turn.
        let mut segments = vec![Segment::Move(at(100.0, 0.0))];
        let end = arc(
            &mut segments,
            (100.0, 0.0),
            [100.0, 50.0, 0.0, -5_400_000.0],
            &at,
        );
        assert!(end.0.abs() < 1e-6 && (end.1 + 50.0).abs() < 1e-6, "{end:?}");
        let mut segments = vec![Segment::Move(at(100.0, 0.0))];
        let end = arc(
            &mut segments,
            (100.0, 0.0),
            [100.0, 50.0, 0.0, 16_200_000.0],
            &at,
        );
        assert!(end.0.abs() < 1e-6 && (end.1 + 50.0).abs() < 1e-6, "{end:?}");
    }

    #[test]
    fn drawn_shapes_scale_their_path_space() {
        let xml = r#"<a:spPr xmlns:a="x"><a:custGeom><a:avLst/><a:gdLst/><a:pathLst><a:path w="100" h="100"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="100" y="100"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom></a:spPr>"#;
        let document = roxmltree::Document::parse(xml).unwrap();
        let outline = outline(Some(document.root_element()), 50.0, 20.0);
        assert_eq!(bounds(&outline), (0.0, 0.0, 50.0, 20.0));
    }

    /// Even-odd test of `point` against the filled outline of one part.
    fn covers(part: &Part, x: f32, y: f32) -> bool {
        let mut inside = false;
        let mut edges: Vec<(Point, Point)> = Vec::new();
        let (mut at, mut start) = (Point { x: 0.0, y: 0.0 }, Point { x: 0.0, y: 0.0 });
        for segment in &part.path.0 {
            match *segment {
                Segment::Move(p) => {
                    if at != start {
                        edges.push((at, start));
                    }
                    (at, start) = (p, p);
                }
                Segment::Line(p) => {
                    edges.push((at, p));
                    at = p;
                }
                Segment::Curve(a, b, c) => {
                    let mut last = at;
                    for step in 1..=12 {
                        let t = step as f32 / 12.0;
                        let u = 1.0 - t;
                        let mix = |p0: f32, p1: f32, p2: f32, p3: f32| {
                            u * u * u * p0
                                + 3.0 * u * u * t * p1
                                + 3.0 * u * t * t * p2
                                + t * t * t * p3
                        };
                        let next = Point {
                            x: mix(at.x, a.x, b.x, c.x),
                            y: mix(at.y, a.y, b.y, c.y),
                        };
                        edges.push((last, next));
                        last = next;
                    }
                    at = c;
                }
                Segment::Close => {
                    edges.push((at, start));
                    at = start;
                }
            }
        }
        if at != start {
            edges.push((at, start));
        }
        for (p, q) in edges {
            if (p.y > y) != (q.y > y) && x < (q.x - p.x) * (y - p.y) / (q.y - p.y) + p.x {
                inside = !inside;
            }
        }
        inside
    }

    #[test]
    fn text_sits_inside_the_shape() {
        // Shapes whose text goes in a hole, on a line or beside the outline.
        let apart = [
            "frame",
            "halfFrame",
            "donut",
            "noSmoking",
            "funnel",
            "cornerTabs",
            "squareTabs",
            "plaqueTabs",
            "chartX",
            "chartStar",
            "chartPlus",
            "arc",
            "line",
            "lineInv",
            "leftBracket",
            "rightBracket",
            "leftBrace",
            "rightBrace",
            "bracketPair",
            "bracePair",
            "straightConnector1",
            "bentConnector2",
            "bentConnector3",
            "bentConnector4",
            "bentConnector5",
            "curvedConnector2",
            "curvedConnector3",
            "curvedConnector4",
            "curvedConnector5",
            "blockArc",
            "leftCircularArrow",
            "leftRightCircularArrow",
            "circularArrow",
            "swooshArrow",
            "wave",
            "doubleWave",
            "flowChartCollate",
            "mathEqual",
            "uturnArrow",
            "bentArrow",
        ];
        let mut problems = Vec::new();
        for name in presets::names() {
            if apart.contains(&name) || name.contains("allout") || name.starts_with("curved") {
                continue;
            }
            for (w, h) in [(100.0, 60.0), (60.0, 100.0), (200.0, 40.0)] {
                let outline = preset_outline(name, &[], w, h);
                let (cx, cy) = (
                    outline.text.x + outline.text.width / 2.0,
                    outline.text.y + outline.text.height / 2.0,
                );
                let hit = outline
                    .parts
                    .iter()
                    .any(|part| part.fill.is_some() && covers(part, cx, cy));
                if !hit {
                    problems.push(format!("{name} at {w}x{h}: text centre {cx:.1},{cy:.1}"));
                }
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn unknown_presets_are_rectangles() {
        let outline = preset_outline("noSuchShape", &[], 10.0, 5.0);
        assert_eq!(bounds(&outline), (0.0, 0.0, 10.0, 5.0));
    }
}
