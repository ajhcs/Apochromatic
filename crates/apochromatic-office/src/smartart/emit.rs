//! Writes the solved layout as the drawing part PowerPoint would have saved,
//! so that the ordinary shape and text code draws it.

use super::conn::{self, Drawn, Line};
use super::solve::Solver;
use super::style::Styles;
use super::tree::AlgKind;
use crate::geometry;
use crate::package::Node;

const EMU_PER_MM: f32 = 36_000.0;

pub struct Out {
    prst: String,
    adjust: Vec<(i32, f32)>,
    line: Option<Line>,
    rect: [f32; 4],
    rot: f32,
    /// The part of `rot` the author added, which words follow.
    spun: f32,
    /// The node whose style it has.
    look_of: usize,
    text: Option<TextOut>,
    /// Only words: no fill and no outline.
    bare: bool,
}

struct TextOut {
    node: usize,
    rect: [f32; 4],
}

/// Absolute rectangles in millimetres, from the placements relative to parents.
pub fn absolute(s: &Solver<'_, '_>) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::with_capacity(s.tree.nodes.len());
    let [_, _, width, height] = s.st[0].rect;
    for (st, node) in s.st.iter().zip(&s.tree.nodes) {
        let origin = node.parent.map_or([0.0; 2], |p| [out[p][0], out[p][1]]);
        let mut rect = st.rect;
        let own = [rect[2], rect[3]];
        let mut moved = node.tweak.moved(own);
        if let Some(next) = neighbor(s, out.len()) {
            // As with its own size, what the author made of it is left out.
            let (rect, scale) = (s.st[next].rect, s.node(next).tweak.scale);
            let size = [rect[2] / scale[0], rect[3] / scale[1]];
            moved = [0, 1].map(|a| {
                let tweak = &node.tweak;
                tweak.shift[a] * own[a] / tweak.scale[a] + tweak.beside[a] * size[a]
            });
        }
        for (axis, room) in [width, height].into_iter().enumerate() {
            rect[axis] += origin[axis];
            let by = moved[axis];
            if by != 0.0 {
                // What the author made larger stays within the diagram.
                let most = room - rect[axis + 2];
                let larger = node.tweak.scale[axis] > 1.0;
                let most = if larger { most } else { most.max(rect[axis]) };
                rect[axis] = (rect[axis] + by).clamp(rect[axis].min(0.0), most.max(0.0));
            }
        }
        out.push(rect);
    }
    out
}

/// The node beside `n` in a line, by whose size its move goes.
fn neighbor(s: &Solver<'_, '_>, n: usize) -> Option<usize> {
    let line = s.node(n).parent.map(|p| s.node(p));
    let line = line.filter(|p| p.alg == AlgKind::Lin)?;
    let at = line.children.iter().position(|c| *c == n)?;
    let before = || line.children.get(at.checked_sub(1)?);
    line.children.get(at + 1).or_else(before).copied()
}

pub fn shapes(s: &Solver<'_, '_>, rects: &[[f32; 4]]) -> Vec<Out> {
    // Each node has its place from the back to the front, drawn or not, as
    // moves to the front or back count them all.
    let mut slots: Vec<(usize, Option<Out>)> = Vec::new();
    let mut words = Vec::new();
    for i in back_to_front(s) {
        let node = s.node(i);
        let spec = node.shape.as_ref();
        let kind = spec.and_then(|p| p.kind);
        let hidden = spec.is_some_and(|p| p.hide_geom);
        let sized = rects[i][2] > 0.0 && rects[i][3] > 0.0;
        let mut out = Out {
            prst: kind.unwrap_or("rect").to_string(),
            adjust: s.adjust_of(i).to_vec(),
            line: None,
            rect: rects[i],
            rot: spec.map_or(0.0, |p| p.rot) + s.turn[i] + node.tweak.turn,
            spun: node.tweak.turn,
            look_of: i,
            text: None,
            bare: false,
        };
        if node.alg == AlgKind::Conn && kind.is_some() {
            match conn::drawn(s, i, rects) {
                Some(Drawn::Arrow(_, rect, rot)) if !hidden && kind != Some("conn") => {
                    let [w, h] = s.size(i);
                    let (x, y) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
                    out.rect = [x - w / 2.0, y - h / 2.0, w, h];
                    out.rot += rot;
                }
                Some(Drawn::Arrow(name, rect, rot)) if !hidden => {
                    (out.prst, out.rect, out.rot) = (name.to_string(), rect, rot);
                    out.adjust = conn::STEM_AND_HEAD.to_vec();
                }
                Some(Drawn::Ring(name, rect, adjust)) if !hidden => {
                    (out.prst, out.rect, out.adjust) = (name.to_string(), rect, adjust);
                    out.rot = 0.0;
                }
                Some(Drawn::Line(line)) if !hidden => {
                    out.rect = bounds(&line);
                    out.line = Some(line);
                }
                _ => {
                    slots.push((i, None));
                    continue;
                }
            }
        } else if kind.is_none() || kind == Some("conn") || hidden || !sized {
            if s.texts[i] && sized {
                words.push(i);
            }
            if node.children.is_empty() || s.texts[i] {
                put(&mut slots, i, spec.map_or(0, |p| p.z_off), None);
            }
            continue;
        } else if (out.rot - out.spun - s.turn[i]) % 90.0 != 0.0 {
            out.rect = turned_within(rects[i], out.rot - out.spun - s.turn[i]);
        }
        if s.texts[i] {
            let rect = s.text_area(i, rects[i]);
            out.text = Some(TextOut { node: i, rect });
        }
        put(&mut slots, i, spec.map_or(0, |p| p.z_off), Some(out));
    }
    words.sort_unstable();
    for i in words {
        ride(s, &mut slots, i, rects);
    }
    slots.into_iter().filter_map(|(_, out)| out).collect()
}

/// The nodes in the order they are drawn: children after their parent, the
/// first of them last where the layout asks for that.
fn back_to_front(s: &Solver<'_, '_>) -> Vec<usize> {
    let mut out = Vec::with_capacity(s.tree.nodes.len());
    let mut waiting = vec![0];
    while let Some(n) = waiting.pop() {
        out.push(n);
        let node = s.node(n);
        if node.first_on_top {
            waiting.extend(node.children.iter());
        } else {
            waiting.extend(node.children.iter().rev());
        }
    }
    out
}

fn put(slots: &mut Vec<(usize, Option<Out>)>, i: usize, z_off: i32, out: Option<Out>) {
    let last = slots.len() as i32;
    let at = last.saturating_add(z_off).clamp(0, last);
    slots.insert(at as usize, (i, out));
}

/// The largest box of the same shape that stays within `rect` when turned.
fn turned_within(rect: [f32; 4], rot: f32) -> [f32; 4] {
    let [x, y, w, h] = rect;
    let (sin, cos) = rot.to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    let by = (w / (w * cos + h * sin)).min(h / (w * sin + h * cos));
    if !by.is_finite() {
        return rect;
    }
    let (tw, th) = (w * by, h * by);
    [x + (w - tw) / 2.0, y + (h - th) / 2.0, tw, th]
}

/// Words without a shape of their own go on the nearest shape before them
/// that shows the same, or stand alone.
fn ride(s: &Solver<'_, '_>, slots: &mut [(usize, Option<Out>)], i: usize, rects: &[[f32; 4]]) {
    let first = s.node(i).shows.first();
    let mut rect = s.text_area(i, rects[i]);
    let shapes = slots
        .iter_mut()
        .filter_map(|(n, out)| Some((*n, out.as_mut()?)));
    let fit = shapes.filter(|(n, o)| {
        let shows = s.node(*n).shows.first() == first;
        o.text.is_none() && shows && !o.bare && s.body[*n].is_none()
    });
    let owner = fit.max_by_key(|(n, _)| if *n < i { *n } else { 0 });
    let Some((_, owner)) = owner else {
        let bare = Out {
            prst: "rect".into(),
            adjust: Vec::new(),
            line: None,
            rect: rects[i],
            rot: s.node(i).tweak.turn,
            spun: s.node(i).tweak.turn,
            look_of: i,
            text: Some(TextOut { node: i, rect }),
            bare: true,
        };
        if let Some((_, slot)) = slots.iter_mut().find(|(n, _)| *n == i) {
            *slot = Some(bare);
        }
        return;
    };
    if s.node(owner.look_of).alg == AlgKind::Conn {
        // An arrow's words sit in the arrow, whatever its direction.
        rect = conn::arrow_words(&owner.prst, owner.rect, owner.rot);
    }
    owner.text = Some(TextOut { node: i, rect });
}

fn bounds(line: &Line) -> [f32; 4] {
    let edge = |axis: usize, start: f32, pick: fn(f32, f32) -> f32| {
        line.points.iter().map(|p| p[axis]).fold(start, pick)
    };
    let low = [0, 1].map(|a| edge(a, f32::INFINITY, f32::min));
    let high = [0, 1].map(|a| edge(a, f32::NEG_INFINITY, f32::max));
    [low[0], low[1], high[0] - low[0], high[1] - low[1]]
}

fn emu(v: f32) -> i64 {
    (v * EMU_PER_MM).round() as i64
}

fn degrees(rot: f32) -> String {
    let turned = (rot.rem_euclid(360.0) * 60_000.0).round() as i64 % 21_600_000;
    if turned == 0 {
        String::new()
    } else {
        format!(r#" rot="{turned}""#)
    }
}

/// Adjustments by name. A definition gives angles in degrees and all else
/// as shares.
pub fn adjustments(prst: &str, adjust: &[(i32, f32)]) -> Vec<(&'static str, String)> {
    let angle = |place: i32| match prst {
        "pie" | "arc" | "chord" => true,
        "blockArc" => place <= 2,
        "circularArrow" | "leftCircularArrow" | "leftRightCircularArrow" => {
            (2..=4).contains(&place)
        }
        _ => false,
    };
    adjust
        .iter()
        .filter_map(|(place, value)| {
            let name = geometry::adjust_name(prst, usize::try_from(*place).ok()?)?;
            let unit = if angle(*place) { 60_000.0 } else { 100_000.0 };
            Some((name, format!("val {}", (value * unit).round() as i64)))
        })
        .collect()
}

pub fn document(
    s: &Solver<'_, '_>,
    list: &[Out],
    styles: &Styles<'_>,
    source: &str,
    head: &str,
) -> String {
    let mut xml = head.to_string();
    for out in list {
        shape(&mut xml, s, out, styles, source);
    }
    xml.push_str("</dsp:spTree></dsp:drawing>");
    xml
}

/// The start of a drawing, with the diagram's own background behind all.
pub fn head(root: Node<'_>, source: &str, namespaces: &str, size: [f32; 2]) -> String {
    let start = format!(
        r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" {namespaces}><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/>"#
    );
    start + &background(root, source, size).unwrap_or_default()
}

/// The fill and outline of the diagram as a whole, as a shape.
fn background(root: Node<'_>, source: &str, size: [f32; 2]) -> Option<String> {
    let part = |name: &str, want: fn(&str) -> bool| {
        crate::package::child(root, name)?
            .children()
            .find(|n| n.is_element() && want(n.tag_name().name()))
    };
    let fill = part("bg", |n| n.ends_with("Fill") && n != "noFill");
    let line = part("whole", |n| n == "ln");
    if fill.is_none() && line.is_none() {
        return None;
    }
    let slice = |node: Option<Node<'_>>, none: &'static str| -> String {
        let text = node.and_then(|n| source.get(n.range()));
        text.unwrap_or(none).to_string()
    };
    Some(format!(
        r#"<dsp:sp modelId="{{SA-BG}}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{}{}</dsp:spPr></dsp:sp>"#,
        emu(size[0]),
        emu(size[1]),
        slice(fill, "<a:noFill/>"),
        slice(line, "<a:ln><a:noFill/></a:ln>"),
    ))
}

/// A drawing of the background alone, for a diagram with a saved drawing:
/// PowerPoint saves the shapes there without it.
pub fn background_only(
    root: Node<'_>,
    source: &str,
    namespaces: &str,
    size: [f32; 2],
) -> Option<String> {
    background(root, source, size)?;
    Some(head(root, source, namespaces, size) + "</dsp:spTree></dsp:drawing>")
}

fn geometry_xml(out: &Out) -> String {
    let Some(line) = &out.line else {
        let values: String = adjustments(&out.prst, &out.adjust)
            .iter()
            .map(|(name, value)| format!(r#"<a:gd name="{name}" fmla="{value}"/>"#))
            .collect();
        return format!(
            r#"<a:prstGeom prst="{}"><a:avLst>{values}</a:avLst></a:prstGeom>"#,
            out.prst
        );
    };
    let [x, y, w, h] = out.rect;
    let at = |p: &[f32; 2]| {
        let (px, py) = (emu(p[0] - x), emu(p[1] - y));
        format!(r#"<a:pt x="{px}" y="{py}"/>"#)
    };
    let mut path = String::new();
    let (first, last) = (line.points.first(), line.points.last());
    if let (Some(first), Some(last)) = (first, last) {
        path.push_str(&format!("<a:moveTo>{}</a:moveTo>", at(first)));
        if let Some(middle) = line.around {
            // One curve whose ends run along the circle.
            let from = |p: &[f32; 2]| [p[0] - middle[0], p[1] - middle[1]];
            let (a, b) = (from(first), from(last));
            let angle = (a[0] * b[1] - a[1] * b[0]).atan2(a[0] * b[0] + a[1] * b[1]);
            let k = 4.0 / 3.0 * (angle / 4.0).tan();
            let c = [first[0] - a[1] * k, first[1] + a[0] * k];
            let d = [last[0] + b[1] * k, last[1] - b[0] * k];
            path.push_str(&format!(
                "<a:cubicBezTo>{}{}{}</a:cubicBezTo>",
                at(&c),
                at(&d),
                at(last)
            ));
        } else {
            for p in &line.points[1..] {
                path.push_str(&format!("<a:lnTo>{}</a:lnTo>", at(p)));
            }
        }
    }
    format!(
        r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst><a:path w="{}" h="{}" fill="none">{path}</a:path></a:pathLst></a:custGeom>"#,
        emu(w),
        emu(h)
    )
}

fn shape(xml: &mut String, s: &Solver<'_, '_>, out: &Out, styles: &Styles<'_>, source: &str) {
    let node = s.node(out.look_of);
    let look = styles.look(node.style, node.style_index, node.style_count);
    // A rectangle turned on its side is stated as it was before the turn;
    // arrows already are.
    let [x, y, w, h] = out.rect;
    let base = out.rot - out.spun;
    let tall = (base.rem_euclid(180.0) - 90.0).abs() < 1.0 && node.alg != AlgKind::Conn;
    let (ew, eh) = if tall { (h, w) } else { (w, h) };
    let (ox, oy) = (x + (w - ew) / 2.0, y + (h - eh) / 2.0);
    let sides = ["flipH", "flipV"].into_iter().zip(node.tweak.flip);
    let flips: String = sides
        .filter(|(_, on)| *on && node.alg != AlgKind::Conn && !out.bare)
        .map(|(name, _)| format!(r#" {name}="1""#))
        .collect();
    // The author's own fill and outline win over the style's.
    let point = node.shows.first().and_then(|p| s.model.points[*p].format);
    let own = |want: fn(&str) -> bool| {
        let formats = node.tweak.format.into_iter().chain(point);
        let mut found = formats.flat_map(|f| f.children());
        let node = found.find(|n| n.is_element() && want(n.tag_name().name()))?;
        source.get(node.range())
    };
    let fill = match own(|n| n.ends_with("Fill")) {
        _ if out.bare || out.line.is_some() => "<a:noFill/>",
        Some(fill) => fill,
        None if look.fill.is_none() => "<a:noFill/>",
        None => "",
    };
    let line = match (own(|n| n == "ln"), &out.line) {
        _ if out.bare => "<a:ln><a:noFill/></a:ln>".to_string(),
        (Some(line), _) => line.to_string(),
        (None, Some(line)) => {
            let ends = ["headEnd", "tailEnd"];
            let arrows = ends.iter().zip(line.arrows).filter(|(_, on)| *on);
            let arrows = arrows.map(|(name, _)| format!(r#"<a:{name} type="arrow"/>"#));
            format!("<a:ln>{}</a:ln>", arrows.collect::<String>())
        }
        (None, None) if look.line.is_none() => "<a:ln><a:noFill/></a:ln>".to_string(),
        _ => String::new(),
    };
    let none = r#"<a:scrgbClr r="0" g="0" b="0"/>"#;
    let color = |c: &Option<String>| c.clone().unwrap_or_else(|| none.to_string());
    xml.push_str(&format!(
        r#"<dsp:sp modelId="{{SA-{id}}}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm{rot}{flips}><a:off x="{ox}" y="{oy}"/><a:ext cx="{ew}" cy="{eh}"/></a:xfrm>{geometry}{fill}{line}</dsp:spPr><dsp:style><a:lnRef idx="{li}">{lc}</a:lnRef><a:fillRef idx="{fi}">{fc}</a:fillRef><a:effectRef idx="{ei}">{none}</a:effectRef><a:fontRef idx="minor">{tc}</a:fontRef></dsp:style>"#,
        id = out.look_of,
        rot = degrees(out.rot),
        flips = flips,
        ox = emu(ox),
        oy = emu(oy),
        ew = emu(ew),
        eh = emu(eh),
        geometry = geometry_xml(out),
        li = look.line_index,
        fi = look.fill_index,
        ei = look.effect_index,
        lc = color(&look.line),
        fc = color(&look.fill),
        tc = color(&look.text),
    ));
    if let Some(text) = &out.text {
        xml.push_str(&text_xml(s, text, out, source));
    }
    xml.push_str("</dsp:sp>");
}

fn text_xml(s: &Solver<'_, '_>, text: &TextOut, out: &Out, source: &str) -> String {
    let n = text.node;
    let Some(body) = &s.body[n] else {
        return String::new();
    };
    let font = s.font(n);
    let words = body.xml(source, font, s.second(n, font), s.insets(n, font));
    let [x, y, w, h] = text.rect;
    format!(
        r#"{words}<dsp:txXfrm{}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></dsp:txXfrm>"#,
        degrees(out.spun - out.rot),
        emu(x),
        emu(y),
        emu(w),
        emu(h)
    )
}
