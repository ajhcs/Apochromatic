//! The outlines VML shapes describe themselves: a path of short commands
//! whose numbers may come from formulas and from handles the author moved.

use crate::package::{Node, child};
use crate::types::{Path, Point, Segment};

/// More commands or formulas than any real shape has.
const MAX_STEPS: usize = 50_000;
const MAX_FORMULAS: usize = 1_000;

/// A part of an outline, in shares of the shape's width and height.
#[derive(Debug, Clone)]
pub struct Piece {
    pub path: Path,
    pub filled: bool,
    pub stroked: bool,
}

/// Reads the outline of `shape`, taking what it does not say from its `kind`.
pub fn outline(shape: Node<'_>, kind: Option<Node<'_>>) -> Vec<Piece> {
    let nodes = || [Some(shape), kind].into_iter().flatten();
    let stated = |key: &str| nodes().find_map(|node| node.attribute(key));
    let Some(path) = nodes().find_map(|node| {
        node.attribute("path")
            .or_else(|| child(node, "path")?.attribute("v"))
    }) else {
        return Vec::new();
    };
    let pair = |key: &str, usual: f32| {
        let mut found = stated(key)
            .unwrap_or("")
            .split(',')
            .map(|v| v.trim().parse().ok());
        let mut next = || found.next().flatten().unwrap_or(usual);
        (next(), next())
    };
    let size = pair("coordsize", 1000.0);
    let origin = pair("coordorigin", 0.0);
    let mut handles = Vec::new();
    for node in [kind, Some(shape)].into_iter().flatten() {
        for (n, value) in node
            .attribute("adj")
            .unwrap_or("")
            .split(',')
            .take(20)
            .enumerate()
        {
            if handles.len() <= n {
                handles.push(0.0);
            }
            if let Ok(value) = value.trim().parse::<f32>() {
                handles[n] = value;
            }
        }
    }
    let mut values = Values {
        handles,
        formulas: Vec::new(),
        size,
    };
    if let Some(list) = nodes().find_map(|node| child(node, "formulas")) {
        let equations = list.children().filter_map(|f| f.attribute("eqn"));
        for equation in equations.take(MAX_FORMULAS) {
            let value = values.formula(equation);
            values.formulas.push(value);
        }
    }
    let mut pen = Pen {
        origin,
        size,
        ..Pen::default()
    };
    pen.follow(path, &values);
    pen.end();
    pen.pieces
}

struct Values {
    handles: Vec<f32>,
    formulas: Vec<f32>,
    size: (f32, f32),
}

impl Values {
    fn value(&self, text: &str) -> f32 {
        let (width, height) = self.size;
        let found = |list: &[f32], n: &str| {
            let n = n.parse::<usize>().ok()?;
            list.get(n).copied()
        };
        let value = match text {
            "width" => Some(width),
            "height" => Some(height),
            "xcenter" => Some(width / 2.0),
            "ycenter" => Some(height / 2.0),
            _ => match (text.strip_prefix('@'), text.strip_prefix('#')) {
                (Some(n), _) => found(&self.formulas, n),
                (_, Some(n)) => found(&self.handles, n),
                _ => text.parse().ok(),
            },
        };
        value.filter(|v: &f32| v.is_finite()).unwrap_or(0.0)
    }

    fn formula(&self, equation: &str) -> f32 {
        let mut words = equation.split_whitespace();
        let name = words.next().unwrap_or("");
        let mut next = || words.next().map_or(0.0, |word| self.value(word));
        let (a, b, c) = (next(), next(), next());
        // Angles count in parts of 65536 of a degree.
        let angle = |v: f32| (v / 65536.0).to_radians();
        let value = match name {
            "val" => a,
            "sum" => a + b - c,
            "prod" => a * b / if c == 0.0 { 1.0 } else { c },
            "mid" => (a + b) / 2.0,
            "abs" => a.abs(),
            "min" => a.min(b),
            "max" => a.max(b),
            "if" if a > 0.0 => b,
            "if" => c,
            "mod" => (a * a + b * b + c * c).sqrt(),
            "sqrt" => a.max(0.0).sqrt(),
            "atan2" => b.atan2(a).to_degrees() * 65536.0,
            "sin" => a * angle(b).sin(),
            "cos" => a * angle(b).cos(),
            "tan" => a * angle(b).tan(),
            "sinatan2" => a * c.atan2(b).sin(),
            "cosatan2" => a * c.atan2(b).cos(),
            "sumangle" => a + (b - c) * 65536.0,
            "ellipse" if b != 0.0 => c * (1.0 - (a / b).powi(2)).max(0.0).sqrt(),
            _ => 0.0,
        };
        if value.is_finite() { value } else { 0.0 }
    }
}

#[derive(Default)]
struct Pen {
    origin: (f32, f32),
    size: (f32, f32),
    path: Vec<Segment>,
    unfilled: bool,
    unstroked: bool,
    at: (f32, f32),
    start: (f32, f32),
    pieces: Vec<Piece>,
    steps: usize,
}

impl Pen {
    fn follow(&mut self, path: &str, values: &Values) {
        let mut rest = path.trim();
        while !rest.is_empty() && self.steps < MAX_STEPS {
            let named = |c: char| c.is_ascii_alphabetic();
            let mut name = &rest[..rest.find(|c| !named(c)).unwrap_or(rest.len())];
            if name.is_empty() {
                // Something unknown between two commands.
                let skip = rest.chars().next().map_or(1, char::len_utf8);
                rest = &rest[skip..];
                continue;
            }
            // Commands without numbers run together: `xe`, `nfe`.
            let two = [
                "nf", "ns", "ae", "al", "at", "ar", "wa", "wr", "qx", "qy", "qb",
            ];
            let long = name.get(..2).is_some_and(|name| two.contains(&name));
            name = name.get(..if long { 2 } else { 1 }).unwrap_or(name);
            rest = &rest[name.len()..];
            let end = rest.find(named).unwrap_or(rest.len());
            let numbers = numbers(&rest[..end], values);
            rest = &rest[end..];
            self.step(name, &numbers);
        }
    }

    fn step(&mut self, name: &str, numbers: &[f32]) {
        self.steps += 1 + numbers.len();
        let at = self.at;
        match name {
            "m" => {
                if let [x, y, ..] = numbers {
                    self.move_to((*x, *y));
                }
            }
            "t" => {
                if let [x, y, ..] = numbers {
                    self.move_to((at.0 + x, at.1 + y));
                }
            }
            "l" => numbers
                .as_chunks::<2>()
                .0
                .iter()
                .for_each(|p| self.line_to((p[0], p[1]))),
            "r" => {
                for p in numbers.as_chunks::<2>().0 {
                    self.line_to((self.at.0 + p[0], self.at.1 + p[1]));
                }
            }
            "c" => {
                for p in numbers.as_chunks::<6>().0 {
                    self.curve_to((p[0], p[1]), (p[2], p[3]), (p[4], p[5]));
                }
            }
            "v" => {
                for p in numbers.as_chunks::<6>().0 {
                    let from = self.at;
                    let by = |n: usize| (from.0 + p[n], from.1 + p[n + 1]);
                    self.curve_to(by(0), by(2), by(4));
                }
            }
            "x" => {
                if !self.path.is_empty() {
                    self.path.push(Segment::Close);
                    self.at = self.start;
                }
            }
            "e" => self.end(),
            "nf" => self.unfilled = true,
            "ns" => self.unstroked = true,
            "at" | "ar" | "wa" | "wr" => {
                for p in numbers.as_chunks::<8>().0 {
                    let center = ((p[0] + p[2]) / 2.0, (p[1] + p[3]) / 2.0);
                    let radius = ((p[2] - p[0]).abs() / 2.0, (p[3] - p[1]).abs() / 2.0);
                    if radius.0 <= 0.0 || radius.1 <= 0.0 {
                        continue;
                    }
                    let angle = |x: f32, y: f32| {
                        ((y - center.1) / radius.1).atan2((x - center.0) / radius.0)
                    };
                    let (from, to) = (angle(p[4], p[5]), angle(p[6], p[7]));
                    let turn = std::f32::consts::TAU;
                    let mut swing = (to - from).rem_euclid(turn);
                    if name.starts_with('a') {
                        swing -= turn;
                    }
                    self.arc(center, radius, from, swing, name.ends_with('r'));
                }
            }
            "ae" | "al" => {
                for p in numbers.as_chunks::<6>().0 {
                    let angle = |v: f32| -(v / 65536.0).to_radians();
                    let swing = angle(p[5]).clamp(-std::f32::consts::TAU, std::f32::consts::TAU);
                    self.arc((p[0], p[1]), (p[2], p[3]), angle(p[4]), swing, name == "al");
                }
            }
            "qx" | "qy" => {
                // A quarter of an ellipse; those that follow turn the other
                // way each time.
                let mut across = name == "qx";
                for p in numbers.as_chunks::<2>().0 {
                    let (from, to) = (self.at, (p[0], p[1]));
                    let corner = if across {
                        (to.0, from.1)
                    } else {
                        (from.0, to.1)
                    };
                    let near = |end: (f32, f32)| {
                        let share = |a: f32, b: f32| a + (b - a) * 0.5523;
                        (share(end.0, corner.0), share(end.1, corner.1))
                    };
                    self.curve_to(near(from), near(to), to);
                    across = !across;
                }
            }
            _ => {}
        }
    }

    fn point(&self, (x, y): (f32, f32)) -> Point {
        let share = |v: f32, origin: f32, size: f32| {
            let share = (v - origin) / if size == 0.0 { 1.0 } else { size };
            if share.is_finite() {
                share.clamp(-1e4, 1e4)
            } else {
                0.0
            }
        };
        Point {
            x: share(x, self.origin.0, self.size.0),
            y: share(y, self.origin.1, self.size.1),
        }
    }

    fn move_to(&mut self, to: (f32, f32)) {
        self.path.push(Segment::Move(self.point(to)));
        (self.at, self.start) = (to, to);
    }

    fn line_to(&mut self, to: (f32, f32)) {
        self.path.push(Segment::Line(self.point(to)));
        self.at = to;
    }

    fn curve_to(&mut self, a: (f32, f32), b: (f32, f32), to: (f32, f32)) {
        self.path
            .push(Segment::Curve(self.point(a), self.point(b), self.point(to)));
        self.at = to;
    }

    /// An arc from the angle `from` on by `swing`, both in radians.
    fn arc(&mut self, center: (f32, f32), radius: (f32, f32), from: f32, swing: f32, jumps: bool) {
        let on = |angle: f32| {
            let (sin, cos) = angle.sin_cos();
            (center.0 + radius.0 * cos, center.1 + radius.1 * sin)
        };
        if jumps || self.path.is_empty() {
            self.move_to(on(from));
        } else {
            self.line_to(on(from));
        }
        let pieces = (swing.abs() / std::f32::consts::FRAC_PI_2)
            .ceil()
            .clamp(1.0, 4.0);
        let step = swing / pieces;
        let reach = 4.0 / 3.0 * (step / 4.0).tan();
        for n in 0..pieces as u32 {
            let (a, b) = (from + step * n as f32, from + step * (n + 1) as f32);
            let ahead = |angle: f32, reach: f32| {
                let ((sin, cos), at) = (angle.sin_cos(), on(angle));
                (at.0 - radius.0 * sin * reach, at.1 + radius.1 * cos * reach)
            };
            self.curve_to(ahead(a, reach), ahead(b, -reach), on(b));
        }
    }

    fn end(&mut self) {
        let path = std::mem::take(&mut self.path);
        if path.len() > 1 {
            self.pieces.push(Piece {
                path: Path(path),
                filled: !self.unfilled,
                stroked: !self.unstroked,
            });
        }
        (self.unfilled, self.unstroked) = (false, false);
    }
}

/// The numbers after a command. One left out is 0, and `@` and `#` start a
/// new one without a comma.
fn numbers(text: &str, values: &Values) -> Vec<f32> {
    let text = text.trim();
    let mut out = Vec::new();
    if text.is_empty() {
        return out;
    }
    let mut word = String::new();
    // Whether a number stands where the next comma would close it.
    let mut open = true;
    for c in text.chars().chain([',']) {
        if out.len() >= MAX_STEPS {
            break;
        }
        let starts = matches!(c, '@' | '#' | '-') && !word.is_empty();
        if c == ',' || c.is_whitespace() || starts {
            if !word.is_empty() {
                out.push(values.value(&word));
                word.clear();
                open = false;
            } else if c == ',' && open {
                out.push(0.0);
            }
            if c == ',' {
                open = true;
            }
        }
        if !(c == ',' || c.is_whitespace()) {
            word.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package;

    fn read(xml: &str) -> Vec<Piece> {
        let document = package::parse(xml).unwrap();
        outline(document.root_element(), None)
    }

    #[test]
    fn a_path_takes_numbers_from_handles_and_formulas() {
        let found = read(
            r##"<shape coordsize="200,100" adj="50" path="m@0,l200,@1,,100xe"><formulas><f eqn="val #0"/><f eqn="prod @0 2 1"/></formulas></shape>"##,
        );
        let at = |x, y| Point { x, y };
        let lines = vec![
            Segment::Move(at(0.25, 0.0)),
            Segment::Line(at(1.0, 1.0)),
            Segment::Line(at(0.0, 1.0)),
            Segment::Close,
        ];
        assert_eq!(found[0].path, Path(lines));
    }

    #[test]
    fn parts_of_an_outline_may_be_only_filled_or_only_ruled() {
        let found = read(r#"<shape coordsize="10,10" path="m0,0l10,10nse m0,0r5,5nfe"/>"#);
        let kinds: Vec<_> = found.iter().map(|p| (p.filled, p.stroked)).collect();
        assert_eq!(kinds, [(true, false), (false, true)]);
        let half = Point { x: 0.5, y: 0.5 };
        assert_eq!(found[1].path.0[1], Segment::Line(half));
    }

    #[test]
    fn a_whole_turn_ends_where_it_starts() {
        let found = read(r#"<shape coordsize="10,10" path="al5,5,5,5,0,23592960xe"/>"#);
        let Some(Segment::Curve(_, _, end)) = found[0].path.0.iter().rev().nth(1) else {
            panic!("no arc");
        };
        assert!((end.x - 1.0).abs() < 1e-3 && (end.y - 0.5).abs() < 1e-3);
    }

    #[test]
    fn broken_paths_make_no_trouble() {
        for path in [
            "",
            "m",
            "l1",
            "c1,2,3",
            "zz9",
            "@,,#",
            "wa1,1,1,1,1,1,1,1",
            "mé,1l@99,#9e",
        ] {
            read(&format!(r#"<shape coordsize="0,x" path="{path}"/>"#));
        }
    }
}
