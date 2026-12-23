//! Equations (`m:oMath`): read into a small tree, then set from the inside
//! out, each piece as a box with a baseline.
//!
//! The proportions are those of the MATH table of Cambria Math, which Word
//! sets equations in, rounded.

use std::sync::Arc;

use apochromatic_fonts::{Face, Style};

use super::marks::{Item, Mark, shift_all};
use crate::package::{self, child, children};
use crate::slide::Fonts;
use crate::types::{Affine, Color};

const FAMILY: &str = "Cambria Math";
const MAX_DEPTH: u32 = 40;
/// How far above the baseline fraction lines and operators are centered.
const AXIS: f32 = 0.27;
const RULE: f32 = 0.06;
/// Superscripts, limits and small fractions against what they belong to.
const SCRIPT: f32 = 0.73;
/// Half the height of a bracket as the font has it.
const BRACKET: f32 = 0.48;

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Row(Vec<Node>),
    Text {
        text: String,
        upright: bool,
        bold: bool,
        /// Ordinary words, with none of the spacing of operators.
        words: bool,
    },
    Fraction {
        top: Box<Node>,
        bottom: Box<Node>,
        line: bool,
        /// Side by side with a stroke between.
        beside: bool,
    },
    Script {
        base: Box<Node>,
        sub: Option<Box<Node>>,
        sup: Option<Box<Node>>,
        before: bool,
    },
    Root {
        degree: Option<Box<Node>>,
        inside: Box<Node>,
    },
    /// A sum, integral or the like.
    Large {
        sign: char,
        stacked: bool,
        sub: Box<Node>,
        sup: Box<Node>,
        inside: Box<Node>,
    },
    Fence {
        open: String,
        close: String,
        between: String,
        parts: Vec<Node>,
    },
    Grid {
        rows: Vec<Vec<Node>>,
        /// Lines of one expression, which start together.
        lines: bool,
    },
    /// Something above or below: a limit, an accent, a brace.
    Stacked {
        base: Box<Node>,
        other: Box<Node>,
        above: bool,
        kind: Other,
    },
    /// A line over or under.
    Bar {
        inside: Box<Node>,
        above: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Other {
    Limit,
    Accent,
    /// Stretched to the width of the base.
    Brace,
}

/// Reads the equations of an `m:oMath` or `m:oMathPara`.
pub fn read(root: package::Node<'_>) -> Vec<Node> {
    if root.tag_name().name() == "oMath" {
        return vec![row(root, 0)];
    }
    children(root, "oMath").map(|node| row(node, 0)).collect()
}

/// Whether there is an equation in `node`.
pub fn is_in(node: package::Node<'_>) -> bool {
    node.descendants()
        .any(|inner| inner.is_element() && inner.tag_name().name() == "oMath")
}

/// Where the equations of an `m:oMathPara` stand across the page, when it
/// is not in the middle: `left` or `right`.
pub fn side(root: package::Node<'_>) -> Option<&str> {
    value(child(root, "oMathParaPr"), "jc")
}

/// Splits an equation before its relations, where a line may end.
pub fn pieces(node: Node) -> Vec<Node> {
    let Node::Row(parts) = node else {
        return vec![node];
    };
    let mut out: Vec<Vec<Node>> = vec![Vec::new()];
    for part in parts {
        let starts = is(&part, Class::Relation) && out.last().is_some_and(|p| !p.is_empty());
        if starts {
            out.push(Vec::new());
        }
        if let Some(piece) = out.last_mut() {
            piece.push(part);
        }
    }
    out.into_iter().map(Node::Row).collect()
}

/// Splits a piece that is too wide for a line before its plus signs and the
/// like.
pub fn smaller(piece: Node) -> Vec<Node> {
    let Node::Row(parts) = piece else {
        return vec![piece];
    };
    let mut out: Vec<Vec<Node>> = vec![Vec::new()];
    let mut after_value = false;
    for part in parts {
        if after_value && is(&part, Class::Binary) {
            // Something before the operator, which gives it its room.
            out.push(vec![Node::Row(Vec::new())]);
        }
        after_value = is(&part, Class::Plain);
        if let Some(piece) = out.last_mut() {
            piece.push(part);
        }
    }
    out.into_iter().map(Node::Row).collect()
}

fn attribute<'a>(node: package::Node<'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| attribute.name() == name)
        .map(|attribute| attribute.value())
}

/// The value of a property element such as `<m:chr m:val="∑"/>`.
fn value<'a>(properties: Option<package::Node<'a>>, name: &str) -> Option<&'a str> {
    attribute(child(properties?, name)?, "val")
}

/// Whether a property that is on or off is on.
fn on(properties: Option<package::Node<'_>>, name: &str) -> bool {
    properties.and_then(|node| child(node, name)).is_some()
        && !matches!(value(properties, name), Some("0" | "off" | "false"))
}

fn row(node: package::Node<'_>, depth: u32) -> Node {
    let mut out = Vec::new();
    if depth < MAX_DEPTH {
        for part in node.children().filter(|node| node.is_element()) {
            element(part, depth, &mut out);
        }
    }
    Node::Row(out)
}

fn element(node: package::Node<'_>, depth: u32, out: &mut Vec<Node>) {
    let kind = node.tag_name().name();
    let properties = child(node, &format!("{kind}Pr"));
    let get = |name: &str| {
        let found = child(node, name).map(|inner| row(inner, depth + 1));
        Box::new(found.unwrap_or(Node::Row(Vec::new())))
    };
    let first = |name: &str| value(properties, name).and_then(|text| text.chars().next());
    let made = match kind {
        "r" => return run(node, out),
        "f" => Node::Fraction {
            top: get("num"),
            bottom: get("den"),
            line: value(properties, "type") != Some("noBar"),
            beside: matches!(value(properties, "type"), Some("lin" | "skw")),
        },
        "sSup" | "sSub" | "sSubSup" | "sPre" => Node::Script {
            base: get("e"),
            sub: (kind != "sSup").then(|| get("sub")),
            sup: (kind != "sSub").then(|| get("sup")),
            before: kind == "sPre",
        },
        "rad" => Node::Root {
            degree: (!on(properties, "degHide")).then(|| get("deg")),
            inside: get("e"),
        },
        "nary" => {
            let sign = first("chr").unwrap_or('∫');
            let limits = value(properties, "limLoc");
            Node::Large {
                sign,
                stacked: limits.map_or(!integral(sign), |place| place == "undOvr"),
                sub: get("sub"),
                sup: get("sup"),
                inside: get("e"),
            }
        }
        "d" => {
            let text =
                |name: &str, other: &str| value(properties, name).unwrap_or(other).to_string();
            Node::Fence {
                open: text("begChr", "("),
                close: text("endChr", ")"),
                between: text("sepChr", "|"),
                parts: children(node, "e").map(|e| row(e, depth + 1)).collect(),
            }
        }
        "m" => Node::Grid {
            rows: children(node, "mr")
                .map(|line| children(line, "e").map(|e| row(e, depth + 1)).collect())
                .collect(),
            lines: false,
        },
        "eqArr" => Node::Grid {
            rows: children(node, "e")
                .map(|line| vec![row(line, depth + 1)])
                .collect(),
            lines: true,
        },
        "func" => {
            out.push(*get("fName"));
            // A thin space.
            out.push(*symbol('\u{2006}'));
            *get("e")
        }
        "limLow" | "limUpp" => Node::Stacked {
            base: get("e"),
            other: get("lim"),
            above: kind == "limUpp",
            kind: Other::Limit,
        },
        "acc" => Node::Stacked {
            base: get("e"),
            other: symbol(first("chr").unwrap_or('\u{302}')),
            above: true,
            kind: Other::Accent,
        },
        "groupChr" => Node::Stacked {
            base: get("e"),
            other: symbol(first("chr").unwrap_or('⏟')),
            above: value(properties, "pos") == Some("top"),
            kind: Other::Brace,
        },
        "bar" => Node::Bar {
            inside: get("e"),
            above: value(properties, "pos") == Some("top"),
        },
        "box" | "borderBox" | "phant" => *get("e"),
        "sdt" | "sdtContent" | "ins" | "moveTo" | "smartTag" | "oMath" => row(node, depth + 1),
        _ => return,
    };
    out.push(made);
}

fn symbol(character: char) -> Box<Node> {
    Box::new(Node::Text {
        text: character.into(),
        upright: true,
        bold: false,
        words: true,
    })
}

/// A run, cut at its operators so that each gets its room.
fn run(node: package::Node<'_>, out: &mut Vec<Node>) {
    let properties = child(node, "rPr");
    let style = value(properties, "sty").unwrap_or("i");
    let words = on(properties, "nor");
    let text: String = children(node, "t").filter_map(|t| t.text()).collect();
    let mut push = |text: &str| {
        if !text.is_empty() {
            out.push(Node::Text {
                text: text.into(),
                upright: words || !style.ends_with('i'),
                bold: style.starts_with('b'),
                words,
            });
        }
    };
    let mut start = 0;
    if !words {
        for (at, character) in text.char_indices() {
            if class(character) != Class::Plain {
                push(&text[start..at]);
                start = at + character.len_utf8();
                push(&text[at..start]);
            }
        }
    }
    push(&text[start..]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Plain,
    Binary,
    Relation,
    Comma,
}

fn class(character: char) -> Class {
    match character {
        '+' | '-' | '−' | '±' | '∓' | '×' | '÷' | '⋅' | '∗' | '*' | '∩' | '∪' | '∧' | '∨' | '⊕'
        | '⊗' | '∘' | '∖' => Class::Binary,
        '='
        | '<'
        | '>'
        | '≠'
        | '∝'
        | '∈'..='∍'
        | '≈'
        | '≡'
        | '≤'
        | '≥'
        | '≪'
        | '≫'
        | '∼'
        | '≅'
        | '⊂'..='⊇'
        | '←'..='↕'
        | '⇐'..='⇔'
        | '∣'
        | '⊢'
        | '⊨' => Class::Relation,
        ',' | ';' => Class::Comma,
        _ => Class::Plain,
    }
}

fn is(node: &Node, wanted: Class) -> bool {
    let Node::Text {
        text, words: false, ..
    } = node
    else {
        return wanted == Class::Plain;
    };
    text.chars().next().map_or(Class::Plain, class) == wanted
}

fn integral(sign: char) -> bool {
    ('∫'..='∳').contains(&sign)
}

/// A piece of an equation, set: marks around a baseline at 0.
#[derive(Debug, Clone, Default)]
pub struct Set {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
    pub items: Vec<Item>,
}

fn item(mark: Mark) -> Item {
    Item {
        top: 0.0,
        bottom: 0.0,
        mark,
    }
}

impl Set {
    fn put(&mut self, mut other: Set, x: f32, y: f32) {
        shift_all(&mut other.items, x, y);
        self.items.extend(other.items);
        self.ascent = self.ascent.max(other.ascent - y);
        self.descent = self.descent.max(other.descent + y);
        self.width = self.width.max(x + other.width);
    }

    /// Puts `other` after what is here.
    fn add(&mut self, other: Set) {
        self.put(other, self.width, 0.0);
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Color) {
        self.items.push(item(Mark::Line {
            from,
            to,
            width,
            color,
            dash: 0,
        }));
    }

    /// Draws all of it through `to`.
    fn place(&mut self, to: Affine) {
        let items = std::mem::take(&mut self.items);
        self.items = vec![item(Mark::Placed {
            items,
            to,
            cut: None,
        })];
    }
}

/// Sets equations at one size and colour.
#[derive(Clone, Copy)]
pub struct Setter<'a> {
    pub fonts: &'a Fonts,
    pub size: f32,
    pub color: Color,
    /// Standing alone, with full-size fractions and limits above and below.
    pub display: bool,
    /// How deep in scripts.
    pub level: u32,
}

impl Setter<'_> {
    fn script(&self) -> Self {
        Self {
            size: self.size * if self.level < 2 { SCRIPT } else { 1.0 },
            display: false,
            level: self.level + 1,
            ..*self
        }
    }

    pub fn set(&self, node: &Node) -> Set {
        match node {
            Node::Row(parts) => {
                let mut out = Set::default();
                for (n, part) in parts.iter().enumerate() {
                    let (before, after) = self.room(parts, n);
                    out.width += before;
                    out.add(self.set(part));
                    out.width += after;
                }
                out
            }
            Node::Text {
                text,
                upright,
                bold,
                ..
            } => self.text(text, *upright, *bold),
            Node::Fraction {
                top,
                bottom,
                beside: true,
                ..
            } => {
                let mut out = self.set(top);
                out.add(self.text("/", true, false));
                out.add(self.set(bottom));
                out
            }
            Node::Fraction {
                top, bottom, line, ..
            } => self.fraction(top, bottom, *line),
            Node::Script {
                base,
                sub,
                sup,
                before,
            } => self.scripts(base, sub.as_deref(), sup.as_deref(), *before),
            Node::Root { degree, inside } => self.root(degree.as_deref(), inside),
            Node::Large {
                sign,
                stacked,
                sub,
                sup,
                inside,
            } => {
                let mut out = self.large(*sign, *stacked && self.display, sub, sup);
                out.width += self.size * 0.17;
                out.add(self.set(inside));
                out
            }
            Node::Fence {
                open,
                close,
                between,
                parts,
            } => self.fence(open, close, between, parts),
            Node::Grid { rows, lines } => self.grid(rows, *lines),
            Node::Stacked {
                base,
                other,
                above,
                kind: Other::Accent,
            } if *above => self.accent(base, other),
            Node::Stacked {
                base,
                other,
                above,
                kind,
            } => self.stacked(base, other, *above, *kind),
            Node::Bar { inside, above } => self.bar(inside, *above),
        }
    }

    /// The room before and after part `n` of a row: around operators between
    /// two things, and none around a sign.
    fn room(&self, parts: &[Node], n: usize) -> (f32, f32) {
        let em = if self.level > 0 { 0.0 } else { self.size };
        let part = &parts[n];
        let after_value = n > 0 && is(&parts[n - 1], Class::Plain);
        if is(part, Class::Relation) && parts.len() > 1 {
            (em * 0.28, em * 0.28)
        } else if is(part, Class::Binary) && after_value && n + 1 < parts.len() {
            (em * 0.22, em * 0.22)
        } else if is(part, Class::Comma) {
            (0.0, em * 0.17)
        } else {
            (0.0, 0.0)
        }
    }

    fn text(&self, text: &str, upright: bool, bold: bool) -> Set {
        let has = |face: &Face, text: &str| text.chars().all(|c| face.has(c) || c.is_whitespace());
        let style = |italic| Style { bold, italic };
        let face = self.fonts.face(FAMILY, style(false));
        let styled: String = text
            .chars()
            .map(|c| if upright { shown(c) } else { slanted(c, bold) })
            .collect();
        if has(&face, &styled) {
            return self.glyphs(&face, styled);
        }
        // Another font than Cambria Math may lack the mathematical letters.
        let plain: String = text.chars().map(shown).collect();
        let mut face = self.fonts.face(FAMILY, style(!upright));
        if let Some(missing) = plain.chars().find(|c| !face.has(*c) && !c.is_whitespace()) {
            face = self.fonts.with_character(missing, &face);
        }
        self.glyphs(&face, plain)
    }

    fn glyphs(&self, face: &Arc<Face>, text: String) -> Set {
        let glyphs = face.shape_plain(&text, false);
        // Cambria Math states very tall lines; its letters take this much.
        let small = |c: char| "acemnopqrsuvwxyz".contains(c) || ('𝑎'..='𝑧').contains(&c);
        let deep = |c: char| "gjpqy()[]{}|,;".contains(c) || ('𝑎'..='𝜛').contains(&c);
        Set {
            width: glyphs.iter().map(|g| g.advance).sum::<f32>() * self.size,
            ascent: self.size * if text.chars().all(small) { 0.55 } else { 0.72 },
            descent: self.size * if text.chars().any(deep) { 0.22 } else { 0.02 },
            items: vec![item(Mark::Glyphs {
                face: face.clone(),
                size: self.size,
                x: 0.0,
                y: 0.0,
                glyphs,
                text,
                color: self.color,
            })],
        }
    }

    fn fraction(&self, top: &Node, bottom: &Node, line: bool) -> Set {
        let inner = if self.display {
            Self {
                display: false,
                ..*self
            }
        } else {
            self.script()
        };
        let (over, under) = (inner.set(top), inner.set(bottom));
        let width = over.width.max(under.width) + self.size * 0.16;
        let gap = self.size * if self.display { 0.16 } else { 0.08 };
        let axis = -self.size * AXIS;
        let (up, down) = (axis - gap - over.descent, axis + gap + under.ascent);
        let (x0, x1) = ((width - over.width) / 2.0, (width - under.width) / 2.0);
        let mut out = Set::default();
        out.put(over, x0, up);
        out.put(under, x1, down);
        if line {
            out.line((0.0, axis), (width, axis), self.size * RULE, self.color);
        }
        out.width = width + self.size * 0.06;
        out
    }

    fn scripts(&self, base: &Node, sub: Option<&Node>, sup: Option<&Node>, before: bool) -> Set {
        let main = self.set(base);
        let small = self.script();
        let (sub, sup) = (sub.map(|n| small.set(n)), sup.map(|n| small.set(n)));
        let mut rise = (main.ascent - self.size * 0.28).max(self.size * 0.36);
        let mut drop = main.descent.max(self.size * 0.2);
        if let (Some(sub), Some(sup)) = (&sub, &sup) {
            let gap = (rise - sup.descent) + (drop - sub.ascent);
            let more = (self.size * 0.14 - gap).max(0.0) / 2.0;
            rise += more;
            drop += more;
        }
        let width = |set: &Option<Set>| set.as_ref().map_or(0.0, |set| set.width);
        let wide = width(&sub).max(width(&sup));
        let after = main.width + self.size * 0.03;
        let mut out = Set::default();
        out.put(main, if before { wide } else { 0.0 }, 0.0);
        for (set, y) in [(sup, -rise), (sub, drop)] {
            if let Some(set) = set {
                let x = if before { wide - set.width } else { after };
                out.put(set, x, y);
            }
        }
        out.width += self.size * 0.04;
        out
    }

    fn root(&self, degree: Option<&Node>, inside: &Node) -> Set {
        let body = self.set(inside);
        let weight = self.size * RULE;
        let top = -(body.ascent + self.size * 0.14).max(self.size * 0.72);
        let foot = body.descent.max(self.size * 0.05);
        let middle = foot - (foot - top) * 0.45;
        let hook = self.size * 0.5;
        let mut out = Set::default();
        let mut lead = 0.0;
        if let Some(degree) = degree {
            let small = Self {
                size: self.size * 0.6,
                level: self.level + 1,
                display: false,
                ..*self
            };
            let small = small.set(degree);
            lead = (small.width - hook * 0.45).max(0.0);
            let y = middle - small.descent - self.size * 0.06;
            out.put(small, 0.0, y);
        }
        let start = lead + hook;
        let end = start + body.width + self.size * 0.06;
        let points = [
            (lead, middle + self.size * 0.05),
            (lead + hook * 0.25, middle),
            (lead + hook * 0.55, foot),
            (start, top),
            (end, top),
        ];
        for (n, pair) in points.windows(2).enumerate() {
            let heavy = if n == 1 { 1.8 } else { 1.0 };
            out.line(pair[0], pair[1], weight * heavy, self.color);
        }
        // The sign as a letter that does not show, for text that is copied.
        let height = foot - top;
        let mut sign = Self {
            size: height / 1.02,
            color: Color {
                alpha: 0.0,
                ..self.color
            },
            ..*self
        }
        .text("√", true, false);
        let width = std::mem::take(&mut sign.width);
        (sign.ascent, sign.descent) = (0.0, 0.0);
        out.put(sign, start - width, foot - height * 0.215);
        out.put(body, start + self.size * 0.03, 0.0);
        out.width = end + self.size * 0.04;
        out.ascent = out.ascent.max(weight - top);
        out.descent = out.descent.max(foot);
        out
    }

    /// The sign of a sum or integral with its limits.
    fn large(&self, sign: char, stacked: bool, sub: &Node, sup: &Node) -> Set {
        let integral = integral(sign);
        let scale = match (self.display, integral) {
            (true, true) => 1.9,
            (true, false) => 1.5,
            _ => 1.15,
        };
        let big = Self {
            size: self.size * scale,
            ..*self
        };
        let mut mark = big.text(&sign.to_string(), true, false);
        // The sign stands around the middle of the line.
        let half = big.size * if integral { 0.55 } else { 0.47 };
        let axis = self.size * AXIS;
        shift_all(&mut mark.items, 0.0, big.size * AXIS - axis);
        mark.ascent = half + axis;
        mark.descent = half - axis;
        let small = self.script();
        let (low, high) = (small.set(sub), small.set(sup));
        let mut out = Set::default();
        let mut put = |set: Set, x: f32, y: f32| {
            if set.width > 0.0 {
                out.put(set, x, y);
            }
        };
        if stacked {
            let gap = self.size * 0.1;
            let width = mark.width.max(low.width).max(high.width);
            let up = -(mark.ascent + gap + high.descent);
            let down = mark.descent + gap + low.ascent;
            for (set, y) in [(mark, 0.0), (high, up), (low, down)] {
                let x = (width - set.width) / 2.0;
                put(set, x, y);
            }
            return out;
        }
        let x = mark.width + self.size * 0.04;
        let lean = if integral { self.size * 0.15 } else { 0.0 };
        let up = high.ascent * 0.6 - mark.ascent;
        let down = mark.descent + low.descent;
        put(mark, 0.0, 0.0);
        put(high, x, up);
        put(low, x - lean, down);
        out
    }

    /// Brackets as tall as what they hold.
    fn fence(&self, open: &str, close: &str, between: &str, parts: &[Node]) -> Set {
        let inner: Vec<Set> = parts.iter().map(|part| self.set(part)).collect();
        let axis = self.size * AXIS;
        let reach = inner
            .iter()
            .map(|set| (set.ascent - axis).max(set.descent + axis))
            .fold(self.size * BRACKET, f32::max);
        let mut out = self.bracket(open, reach);
        for (n, set) in inner.into_iter().enumerate() {
            if n > 0 {
                out.add(self.bracket(between, reach));
            }
            out.add(set);
        }
        out.add(self.bracket(close, reach));
        out
    }

    /// A bracket reaching `reach` above and below the middle of the line.
    fn bracket(&self, text: &str, reach: f32) -> Set {
        if text.trim().is_empty() {
            return Set::default();
        }
        let mut made = self.text(text, true, false);
        let axis = self.size * AXIS;
        let stretch = reach / (self.size * BRACKET);
        if stretch > 1.12 {
            made.place(
                Affine::translate(0.0, axis)
                    .then(Affine::scale(1.0, stretch))
                    .then(Affine::translate(0.0, -axis)),
            );
            made.ascent = reach + axis;
            made.descent = reach - axis;
        }
        made
    }

    fn grid(&self, rows: &[Vec<Node>], lines: bool) -> Set {
        let inner = Self {
            display: lines && self.display,
            ..*self
        };
        let sets: Vec<Vec<Set>> = rows
            .iter()
            .map(|row| row.iter().map(|cell| inner.set(cell)).collect())
            .collect();
        let count = sets.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0.0f32; count];
        for row in &sets {
            for (width, set) in widths.iter_mut().zip(row) {
                *width = width.max(set.width);
            }
        }
        let most = |row: &[Set], pick: fn(&Set) -> f32| {
            row.iter().map(pick).fold(self.size * 0.3, f32::max)
        };
        let heights: Vec<(f32, f32)> = sets
            .iter()
            .map(|row| (most(row, |s| s.ascent), most(row, |s| s.descent)))
            .collect();
        let gap = self.size * 0.25;
        let gaps = gap * heights.len().saturating_sub(1) as f32;
        let total = heights.iter().map(|(up, down)| up + down).sum::<f32>() + gaps;
        let mut y = -self.size * AXIS - total / 2.0;
        let mut out = Set::default();
        for (row, (ascent, descent)) in sets.into_iter().zip(heights) {
            let mut x = 0.0;
            for (set, width) in row.into_iter().zip(&widths) {
                let shift = if lines {
                    0.0
                } else {
                    (width - set.width) / 2.0
                };
                out.put(set, x + shift, y + ascent);
                x += width + self.size * 0.6;
            }
            y += ascent + descent + gap;
        }
        out
    }

    fn bar(&self, inside: &Node, above: bool) -> Set {
        let mut out = self.set(inside);
        let gap = self.size * 0.12;
        let y = if above {
            out.ascent += gap;
            -out.ascent
        } else {
            out.descent += gap;
            out.descent
        };
        out.line((0.0, y), (out.width, y), self.size * RULE, self.color);
        out
    }

    /// An accent over what it stands on: the font draws it at the height of
    /// a small letter, behind the pen.
    fn accent(&self, base: &Node, accent: &Node) -> Set {
        let mut out = self.set(base);
        let mark = self.set(accent);
        let lift = (out.ascent - self.size * 0.5).max(0.0);
        let x = if mark.width > 0.0 {
            (out.width - mark.width) / 2.0
        } else {
            out.width / 2.0 + self.size * 0.22
        };
        let width = out.width;
        let tall = out.ascent + self.size * 0.2;
        let flat = Set {
            items: mark.items,
            ..Set::default()
        };
        out.put(flat, x, -lift);
        out.width = width;
        out.ascent = tall;
        out
    }

    fn stacked(&self, base: &Node, other: &Node, above: bool, kind: Other) -> Set {
        let main = self.set(base);
        let mut extra = if kind == Other::Limit {
            self.script().set(other)
        } else {
            self.set(other)
        };
        if kind == Other::Brace && extra.width > 0.0 && main.width > extra.width {
            extra.place(Affine::scale(main.width / extra.width, 1.0));
            extra.width = main.width;
        }
        let width = main.width.max(extra.width);
        let gap = self.size * 0.08;
        let y = if above {
            -(main.ascent + gap + extra.descent)
        } else {
            main.descent + gap + extra.ascent
        };
        let (x0, x1) = ((width - main.width) / 2.0, (width - extra.width) / 2.0);
        let mut out = Set::default();
        out.put(main, x0, 0.0);
        out.put(extra, x1, y);
        out
    }
}

/// The hyphen of an equation is a minus sign.
fn shown(character: char) -> char {
    match character {
        '-' => '−',
        '*' => '∗',
        other => other,
    }
}

/// The mathematical italic form of a letter.
fn slanted(character: char, bold: bool) -> char {
    let from = |first: char, plain: u32, heavy: u32| {
        let base = if bold { heavy } else { plain };
        char::from_u32(base + u32::from(character) - u32::from(first)).unwrap_or(character)
    };
    match character {
        // The place of the italic h is taken by the Planck constant.
        'h' if !bold => 'ℎ',
        'A'..='Z' => from('A', 0x1D434, 0x1D468),
        'a'..='z' => from('a', 0x1D44E, 0x1D482),
        'Α'..='Ω' => from('Α', 0x1D6E2, 0x1D71C),
        'α'..='ω' => from('α', 0x1D6FC, 0x1D736),
        other => shown(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn equation(xml: &str) -> Node {
        let text = format!(r#"<m:oMath xmlns:m="m">{xml}</m:oMath>"#);
        let document = package::parse(&text).unwrap();
        read(document.root_element()).remove(0)
    }

    #[test]
    fn a_run_is_cut_at_its_operators() {
        let whole = equation("<m:r><m:t>a+b=2</m:t></m:r>");
        assert!(matches!(&whole, Node::Row(parts) if parts.len() == 5));
        assert_eq!(pieces(whole).len(), 2);
    }

    #[test]
    fn a_wide_piece_is_cut_before_operators_but_not_before_signs() {
        let whole = equation("<m:r><m:t>=-a+b-c</m:t></m:r>");
        let cut = smaller(whole);
        assert_eq!(cut.len(), 3);
        assert!(matches!(&cut[0], Node::Row(parts) if parts.len() == 3));
    }

    #[test]
    fn fractions_and_scripts_are_read_with_their_parts() {
        let Node::Row(parts) = equation(
            r#"<m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den><m:sSup><m:e><m:r><m:t>x</m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:den></m:f>"#,
        ) else {
            panic!("not a row");
        };
        let Node::Fraction { bottom, line, .. } = &parts[0] else {
            panic!("not a fraction");
        };
        assert!(*line);
        let Node::Row(bottom) = &**bottom else {
            panic!("not a row");
        };
        let raised = |node: &Node| {
            matches!(
                node,
                Node::Script {
                    sub: None,
                    sup: Some(_),
                    ..
                }
            )
        };
        assert!(raised(&bottom[0]));
    }

    #[test]
    fn letters_slant_and_digits_do_not() {
        assert_eq!(slanted('x', false), '𝑥');
        assert_eq!(slanted('h', false), 'ℎ');
        assert_eq!(slanted('2', false), '2');
        assert_eq!(slanted('-', false), '−');
    }

    #[test]
    fn an_equation_nested_too_deep_ends() {
        let deep = "<m:sSup><m:e>".repeat(60) + &"</m:e></m:sSup>".repeat(60);
        equation(&deep);
    }
}
