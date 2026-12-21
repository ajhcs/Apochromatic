//! Writes the solved layout as the drawing part PowerPoint would have saved,
//! so that the ordinary shape and text code draws it.

use super::solve::Solver;
use super::style::Styles;
use super::tree::AlgKind;

const EMU_PER_MM: f32 = 36_000.0;

pub struct Out {
    pub id: String,
    pub prst: String,
    pub adjust: Vec<(i32, f32)>,
    pub rect: [f32; 4],
    pub rot: f32,
    pub look_of: usize,
    pub text: Option<TextOut>,
    pub bare: bool,
}

pub struct TextOut {
    pub node: usize,
    pub rect: [f32; 4],
    pub turn: f32,
}

/// Absolute rectangles in millimetres, from the placements relative to parents.
pub fn absolute(s: &Solver<'_, '_>) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::with_capacity(s.tree.nodes.len());
    for (i, node) in s.tree.nodes.iter().enumerate() {
        let (w, h) = s.size(i);
        let (px, py) = node.parent.map_or((0.0, 0.0), |p| (out[p][0], out[p][1]));
        let (x, y) = if node.parent.is_some() {
            (s.st[i].x, s.st[i].y)
        } else {
            (0.0, 0.0)
        };
        out.push([px + x, py + y, w, h]);
    }
    out
}

pub fn shapes(s: &Solver<'_, '_>, rects: &[[f32; 4]]) -> Vec<Out> {
    let mut list: Vec<Out> = Vec::new();
    // For each shape made, the node and the node whose text it carries.
    for (i, node) in s.tree.nodes.iter().enumerate() {
        let has_text = s.texts[i];
        let spec = node.shape.as_ref();
        let kind = spec.and_then(|sp| sp.kind);
        let hidden = spec.is_some_and(|sp| sp.hide_geom);
        let rot = spec.map_or(0.0, |sp| sp.rot);
        let visible = kind.is_some() && !hidden && rects[i][2] > 0.0 && rects[i][3] > 0.0;
        if visible {
            let (prst, rot, rect) = if kind == Some("conn") {
                super::conn::arrow(s, i, rects)
            } else {
                (kind.unwrap_or("rect").to_string(), rot, rects[i])
            };
            let mut out = Out {
                id: format!("{{SA-{i}}}"),
                prst,
                adjust: spec.map(|sp| sp.adjust.clone()).unwrap_or_default(),
                rect,
                rot,
                look_of: i,
                text: None,
                bare: false,
            };
            if has_text {
                out.text = Some(TextOut {
                    node: i,
                    rect: rects[i],
                    turn: -rot,
                });
            }
            let at = (list.len() as i32 + spec.map_or(0, |sp| sp.z_off)).clamp(0, list.len() as i32)
                as usize;
            list.insert(at, out);
        } else if has_text && rects[i][2] > 0.0 {
            // Text without a shape of its own rides on the nearest shape
            // before it that shows the same words.
            let first = node.shows.first().copied();
            let owner = list.iter().rposition(|o| {
                o.text.is_none()
                    && s.tree.nodes[o.look_of].shows.first().copied() == first
                    && !o.bare
            });
            let turn = match owner {
                Some(at) => -list[at].rot,
                None => 0.0,
            };
            let text = TextOut {
                node: i,
                rect: rects[i],
                turn,
            };
            match owner {
                Some(at) => list[at].text = Some(text),
                None => list.push(Out {
                    id: format!("{{SA-{i}}}"),
                    prst: "rect".into(),
                    adjust: Vec::new(),
                    rect: rects[i],
                    rot: 0.0,
                    look_of: i,
                    text: Some(text),
                    bare: true,
                }),
            }
        }
    }
    list
}

fn emu(v: f32) -> i64 {
    (v * EMU_PER_MM).round() as i64
}

fn degrees(rot: f32) -> String {
    let mut r = rot % 360.0;
    if r > 180.0 {
        r -= 360.0;
    } else if r <= -180.0 {
        r += 360.0;
    }
    if r.abs() < 0.01 {
        String::new()
    } else {
        format!(r#" rot="{}""#, (r * 60_000.0).round() as i64)
    }
}

fn adjust_names(prst: &str, idx: i32) -> String {
    let single = matches!(
        prst,
        "roundRect"
            | "round1Rect"
            | "snip1Rect"
            | "triangle"
            | "parallelogram"
            | "trapezoid"
            | "chevron"
            | "homePlate"
            | "donut"
            | "plaque"
            | "can"
            | "cube"
            | "octagon"
            | "bevel"
    );
    if single && idx == 1 {
        "adj".into()
    } else {
        format!("adj{idx}")
    }
}

pub fn document(s: &Solver<'_, '_>, list: &[Out], styles: &Styles<'_>, namespaces: &str) -> String {
    let mut xml = format!(
        r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" {namespaces}><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/>"#
    );
    for out in list {
        let node = &s.tree.nodes[out.look_of];
        let look = styles.look(node.style, node.style_index, node.style_count);
        let [x, y, w, h] = out.rect;
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let swapped = (out.rot.rem_euclid(180.0) - 90.0).abs() < 1.0;
        let (ew, eh) = if swapped { (h, w) } else { (w, h) };
        let (ox, oy) = (cx - ew / 2.0, cy - eh / 2.0);
        let adj: String = out
            .adjust
            .iter()
            .map(|(i, v)| {
                format!(
                    r#"<a:gd name="{}" fmla="val {}"/>"#,
                    adjust_names(&out.prst, *i),
                    (v * 100_000.0).round() as i64
                )
            })
            .collect();
        let fill = if out.bare || look.fill.is_none() {
            "<a:noFill/>"
        } else {
            ""
        };
        let line = if out.bare || look.line.is_none() {
            "<a:ln><a:noFill/></a:ln>"
        } else {
            ""
        };
        let none = r#"<a:scrgbClr r="0" g="0" b="0"/>"#;
        let color = |c: &Option<String>| c.clone().unwrap_or_else(|| none.to_string());
        xml.push_str(&format!(
            r#"<dsp:sp modelId="{id}"><dsp:nvSpPr><dsp:cNvPr id="0" name="{pname}"/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm{rot}><a:off x="{ox}" y="{oy}"/><a:ext cx="{ew}" cy="{eh}"/></a:xfrm><a:prstGeom prst="{prst}"><a:avLst>{adj}</a:avLst></a:prstGeom>{fill}{line}</dsp:spPr><dsp:style><a:lnRef idx="{li}">{lc}</a:lnRef><a:fillRef idx="{fi}">{fc}</a:fillRef><a:effectRef idx="{ei}">{none}</a:effectRef><a:fontRef idx="minor">{tc}</a:fontRef></dsp:style>"#,
            id = out.id,
            pname = node.name,
            rot = degrees(out.rot),
            ox = emu(ox),
            oy = emu(oy),
            ew = emu(ew),
            eh = emu(eh),
            prst = out.prst,
            li = look.line_index,
            fi = look.fill_index,
            ei = look.effect_index,
            lc = color(&look.line),
            fc = color(&look.fill),
            tc = color(&look.text),
        ));
        if let Some(text) = &out.text {
            xml.push_str(&text_part(s, text, out));
        }
        xml.push_str("</dsp:sp>");
    }
    xml.push_str("</dsp:spTree></dsp:drawing>");
    xml
}

fn text_part(s: &Solver<'_, '_>, text: &super::emit::TextOut, out: &Out) -> String {
    let node = &s.tree.nodes[text.node];
    let Some(body) = &s.body[text.node] else {
        return String::new();
    };
    let font = s
        .get(text.node, super::solve::PRIM)
        .filter(|f| f.is_finite())
        .unwrap_or(18.0);
    let insets = s.insets(text.node, font);
    let xml = body.xml(Some(font), insets, super::text::anchor_of(node));
    let xml =
        xml.replacen("<a:txBody>", "<dsp:txBody>", 1)
            .replacen("</a:txBody>", "</dsp:txBody>", 1);
    let [x, y, w, h] = text.rect;
    let own = out.look_of == text.node && out.rot.abs() < 0.01 && text.rect == out.rect;
    let tx = if own {
        String::new()
    } else {
        format!(
            r#"<dsp:txXfrm{}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></dsp:txXfrm>"#,
            degrees(text.turn),
            emu(x),
            emu(y),
            emu(w),
            emu(h)
        )
    };
    let _ = AlgKind::Tx;
    format!("{xml}{tx}")
}
