//! Styles and what they say: colors, fills, strokes, shadows and paths.

use super::tree::El;
use crate::model::{
    Cap, Color, Fill, Gradient, Join, PictureFill, Placing, Point, Segment, Shadow, Stroke,
};

const MAX_SEGMENTS: usize = 200_000;

/// A style and those it builds on, itself first.
#[derive(Clone, Default)]
pub struct Style<'t>(pub Vec<El<'t>>);

impl<'t> Style<'t> {
    pub fn of(style: Option<El<'t>>) -> Self {
        let mut chain: Vec<El<'t>> = Vec::new();
        let mut next = style.map(El::follow);
        while let Some(style) = next {
            if chain.len() >= 64 || chain.iter().any(|known| known.at == style.at) {
                break;
            }
            chain.push(style);
            next = style.attr("parent-ident").and_then(|name| {
                let sheet = style.tree.sheet_of(style.at);
                style.tree.style(name, sheet, Some(style.at))
            });
        }
        Self(chain)
    }

    /// The value of a property. One that is written without a value was
    /// left to the style below.
    pub fn get(&self, name: &str) -> Option<El<'t>> {
        self.0
            .iter()
            .filter_map(|style| style.child("property-map")?.child(name)?.first())
            .map(El::follow)
            .next()
    }

    pub fn number(&self, name: &str) -> Option<f32> {
        self.get(name)?.float("number")
    }

    pub fn flag(&self, name: &str) -> Option<bool> {
        self.number(name).map(|n| n != 0.0)
    }

    pub fn style(&self, name: &str) -> Option<Self> {
        self.get(name)
            .filter(|value| value.name() != "null")
            .map(|value| Self::of(Some(value)))
    }

    /// The first thing a property says, where "none" is something to say.
    pub fn color(&self, name: &str) -> Option<Option<Color>> {
        self.get(name).map(color)
    }

    pub fn stroke(&self, name: &str) -> Option<Option<Stroke>> {
        self.get(name).map(stroke)
    }

    pub fn fill(&self, name: &str) -> Option<Fill> {
        self.get(name).map(fill)
    }

    pub fn shadow(&self) -> Option<Shadow> {
        self.get("shadow").and_then(shadow)
    }
}

pub fn point(of: El<'_>) -> Point {
    Point {
        x: of.float("x").unwrap_or(0.0),
        y: of.float("y").unwrap_or(0.0),
    }
}

pub fn size(of: El<'_>) -> (f32, f32) {
    let side = |name| of.float(name).unwrap_or(0.0).clamp(0.0, 100_000.0);
    (side("w"), side("h"))
}

pub fn color(of: El<'_>) -> Option<Color> {
    if of.name() != "color" {
        return None;
    }
    let share = |name| of.float(name).map(|n| n.clamp(0.0, 1.0));
    let mut color = if let Some(white) = share("w") {
        Color::grey(white)
    } else if let Some(cyan) = share("c") {
        let key = 1.0 - share("k").unwrap_or(0.0);
        let ink = |ink: Option<f32>| (1.0 - ink.unwrap_or(0.0)) * key;
        Color {
            red: ink(Some(cyan)),
            green: ink(share("m")),
            blue: ink(share("y")),
            alpha: 1.0,
        }
    } else {
        Color {
            red: share("r").unwrap_or(0.0),
            green: share("g").unwrap_or(0.0),
            blue: share("b").unwrap_or(0.0),
            alpha: 1.0,
        }
    };
    color.alpha = share("a").unwrap_or(1.0);
    Some(color)
}

/// The name of the picture's file in the package.
pub fn picture(of: El<'_>) -> Option<String> {
    // A changed picture is stored beside the one it was made from.
    let mut found = None;
    for part in ["filtered", "leveled", "unfiltered"] {
        found = found.or_else(|| of.find(part));
        let part = format!("{part}-ref");
        found = found.or_else(|| of.find(&part).map(El::follow));
    }
    let of = found.unwrap_or(of);
    std::iter::once(of)
        .chain(of.below())
        .filter(|node| matches!(node.name(), "data" | "data-ref"))
        .filter_map(|data| data.follow().attr("path"))
        .find(|path| !path.is_empty())
        .map(str::to_owned)
}

pub fn fill(of: El<'_>) -> Fill {
    match of.name() {
        "color" => color(of).map_or(Fill::None, Fill::Solid),
        "angle-gradient" | "transform-gradient" | "premium-gradient" => {
            let stops: Vec<(f32, Color)> = of
                .below()
                .filter(|stop| stop.name() == "gradient-stop")
                .take(1000)
                .filter_map(|stop| {
                    let at = stop.float("fraction")?.clamp(0.0, 1.0);
                    let mut color = stop.child("color").and_then(color)?;
                    color.alpha *= of.float("opacity").unwrap_or(1.0).clamp(0.0, 1.0);
                    Some((at, color))
                })
                .collect();
            if stops.is_empty() {
                return Fill::None;
            }
            let ends = of.child("start").zip(of.child("end")).map(|(from, to)| {
                let (width, height) = of.child("baseNaturalSize").map_or((0.0, 0.0), size);
                (point(from), point(to), width, height)
            });
            Fill::Gradient(Gradient {
                stops,
                radial: of.attr("type") == Some("radial"),
                angle: of.float("angle").unwrap_or(0.0),
                ends: ends.filter(|ends| ends.2 > 0.0 && ends.3 > 0.0),
            })
        }
        "textured-fill" => match picture(of) {
            Some(name) => Fill::Picture(PictureFill {
                name,
                placing: match of.attr("technique") {
                    Some("stretch") => Placing::Stretch,
                    Some("tile") => Placing::Tile,
                    Some("scale-to-fit" | "fit") => Placing::Fit,
                    Some("scale-to-fill" | "fill") => Placing::Cover,
                    _ => Placing::Natural,
                },
                size: of
                    .below()
                    .find(|node| node.name() == "size")
                    .map(size)
                    .filter(|size| size.0 > 0.0 && size.1 > 0.0),
                tint: of.child("color").and_then(color),
            }),
            None => of
                .child("color")
                .and_then(color)
                .map_or(Fill::None, Fill::Solid),
        },
        _ => Fill::None,
    }
}

pub fn stroke(of: El<'_>) -> Option<Stroke> {
    if of.name() != "stroke" {
        return None;
    }
    let width = of.float("width")?.clamp(0.0, 10_000.0);
    let pattern = of.child("pattern").map(El::follow);
    let kind = pattern.and_then(|pattern| pattern.attr("type"));
    if width <= 0.0 || kind == Some("empty") {
        return None;
    }
    let mut dash = Vec::new();
    if let Some(pattern) = pattern.filter(|_| kind != Some("solid")) {
        // Lengths are in widths of the line.
        dash = pattern
            .below()
            .filter_map(|part| part.float("val"))
            .map(|length| (length * width).clamp(0.0, 10_000.0))
            .take(16)
            .collect();
        if dash.iter().sum::<f32>() <= 0.0 {
            dash.clear();
        }
    }
    Some(Stroke {
        color: of
            .child("color")
            .map(El::follow)
            .and_then(color)
            .unwrap_or(Color::BLACK),
        width,
        cap: match of.attr("cap") {
            Some("round") => Cap::Round,
            Some("square") => Cap::Square,
            _ => Cap::Butt,
        },
        join: match of.attr("join") {
            Some("round") => Join::Round,
            Some("bevel") => Join::Bevel,
            _ => Join::Miter,
        },
        dash,
    })
}

pub fn shadow(of: El<'_>) -> Option<Shadow> {
    if of.name() != "shadow" || of.flag("is-null") == Some(true) {
        return None;
    }
    let mut color = of.child("color").and_then(color).unwrap_or(Color::BLACK);
    color.alpha *= of.float("opacity").unwrap_or(1.0).clamp(0.0, 1.0);
    let angle = of.float("angle").unwrap_or(315.0).to_radians();
    let offset = of.float("offset").unwrap_or(5.0).clamp(-1e4, 1e4);
    (color.alpha > 0.0).then(|| Shadow {
        color,
        dx: offset * angle.cos(),
        dy: -offset * angle.sin(),
        blur: of.float("radius").unwrap_or(1.0).clamp(0.0, 500.0),
    })
}

/// A path written as letters and numbers, as in PostScript.
pub fn path(text: &str) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let mut words = text.split_ascii_whitespace();
    while let Some(word) = words.next() {
        let mut number = || {
            words
                .next()
                .and_then(|word| word.parse().ok())
                .filter(|n: &f32| n.is_finite())
                .map(|n| n.clamp(-1e7, 1e7))
        };
        let mut point = || {
            Some(Point {
                x: number()?,
                y: number()?,
            })
        };
        let segment = match word {
            "M" => point().map(Segment::Move),
            "L" => point().map(Segment::Line),
            "C" => (|| Some(Segment::Curve(point()?, point()?, point()?)))(),
            "Z" => Some(Segment::Close),
            _ => None,
        };
        match segment {
            Some(segment) if out.len() < MAX_SEGMENTS => out.push(segment),
            _ => break,
        }
    }
    // The pen is put back to the start after the last line.
    while matches!(out.last(), Some(Segment::Move(_))) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_end_where_they_are_damaged() {
        let at = |x, y| Point { x, y };
        assert_eq!(
            path("M 0 0 L 4 0 Z M 0 0"),
            [
                Segment::Move(at(0.0, 0.0)),
                Segment::Line(at(4.0, 0.0)),
                Segment::Close
            ]
        );
        assert_eq!(path("M 0 0 L 4 5 L 4 x L 1 1").len(), 2);
        assert!(path("nan").is_empty());
    }
}
