//! Colors and quick styles: which fill, line and font a style label gets.

use crate::package::{Node, child};
use crate::types::Color;

pub struct Styles<'a> {
    pub colors: Option<Node<'a>>,
    pub quick: Option<Node<'a>>,
    pub resolve: &'a dyn Fn(Node<'_>) -> Option<Color>,
    pub source: &'a str,
    pub quick_source: &'a str,
}

pub struct Look {
    pub fill: Option<String>,
    pub line: Option<String>,
    pub text: Option<String>,
    pub line_index: i64,
    pub fill_index: i64,
    pub effect_index: i64,
}

fn label<'a>(root: Option<Node<'a>>, name: &str) -> Option<Node<'a>> {
    let root = root?;
    let find = |wanted: &str| {
        root.children().find(|n| {
            n.is_element()
                && n.tag_name().name() == "styleLbl"
                && n.attribute("name") == Some(wanted)
        })
    };
    find(name).or_else(|| find("node1"))
}

fn hsl(c: Color) -> (f32, f32, f32) {
    let (r, g, b) = (c.red, c.green, c.blue);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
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
    let h = if (max - r).abs() < 1e-6 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, s, l)
}

impl Styles<'_> {
    fn slice(&self, node: Node<'_>) -> String {
        self.source
            .get(node.range())
            .unwrap_or_default()
            .to_string()
    }

    /// The color of the `index`th of `count` nodes, as XML for a style reference.
    fn pick(&self, list: Option<Node<'_>>, index: u32, count: u32) -> Option<String> {
        let list = list?;
        let colors: Vec<Node<'_>> = list.children().filter(|n| n.is_element()).collect();
        let first = *colors.first()?;
        if colors.len() == 1 {
            return Some(self.slice(first));
        }
        let span = list.attribute("meth").is_none_or(|m| m == "span");
        if !span || count <= 1 {
            let at = if span {
                0
            } else {
                index as usize % colors.len()
            };
            return Some(self.slice(colors[at]));
        }
        let along = index as f32 / (count - 1) as f32 * (colors.len() - 1) as f32;
        let at = (along.floor() as usize).min(colors.len() - 2);
        let frac = along - at as f32;
        let (a, b) = (colors[at], colors[at + 1]);
        let (Some(ca), Some(cb)) = ((self.resolve)(a), (self.resolve)(b)) else {
            return Some(self.slice(a));
        };
        let ((ha, sa, la), (hb, sb, lb)) = (hsl(ca), hsl(cb));
        let hue = ((hb - ha) * frac * 60_000.0).round() as i64;
        let sat = ((sb - sa) * frac * 100_000.0).round() as i64;
        let lum = ((lb - la) * frac * 100_000.0).round() as i64;
        let text = self.slice(a);
        // Put the offsets inside the first color's element.
        let offsets =
            format!(r#"<a:hueOff val="{hue}"/><a:satOff val="{sat}"/><a:lumOff val="{lum}"/>"#);
        Some(match text.strip_suffix("/>") {
            Some(open) => format!("{open}>{offsets}</{}>", element_name(&text)),
            None => match text.rfind("</") {
                Some(at) => format!("{}{offsets}{}", &text[..at], &text[at..]),
                None => text,
            },
        })
    }

    pub fn look(&self, name: &str, index: u32, count: u32) -> Look {
        let colors = label(self.colors, name);
        let list = |tag: &str| colors.and_then(|c| child(c, tag));
        let quick = label(self.quick, name).and_then(|q| child(q, "style"));
        let idx = |tag: &str, fallback: i64| {
            quick
                .and_then(|q| child(q, tag))
                .and_then(|n| n.attribute("idx"))
                .and_then(|v| v.parse().ok())
                .unwrap_or(fallback)
        };
        let font_color = quick
            .and_then(|q| child(q, "fontRef"))
            .and_then(|f| f.children().find(|n| n.is_element()))
            .map(|n| {
                self.quick_source
                    .get(n.range())
                    .unwrap_or_default()
                    .to_string()
            });
        Look {
            fill: self.pick(list("fillClrLst"), index, count),
            line: self.pick(list("linClrLst"), index, count),
            text: self.pick(list("txFillClrLst"), index, count).or(font_color),
            fill_index: idx("fillRef", 1),
            line_index: idx("lnRef", 2),
            effect_index: idx("effectRef", 0),
        }
    }
}

fn element_name(text: &str) -> String {
    text.trim_start_matches('<')
        .split(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .next()
        .unwrap_or("")
        .to_string()
}
