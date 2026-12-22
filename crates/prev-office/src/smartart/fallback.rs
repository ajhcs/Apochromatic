//! When a definition cannot be followed: the text, as a column of boxes.

use super::Input;
use super::model::{Kind, Model};
use super::solve::PT_PER_MM;
use super::style::Styles;
use super::text::{Setting, has_words, write_paragraph};
use crate::package::Node;

const EMU: f32 = 12_700.0;

fn collect<'a>(
    model: &Model<'a>,
    point: usize,
    level: u32,
    out: &mut Vec<(u32, Node<'a>)>,
    guard: &mut usize,
) {
    *guard += 1;
    if *guard > 400 {
        return;
    }
    if let Some(text) = model.points[point].text {
        for p in text
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "p")
        {
            if has_words(p) {
                out.push((level, p));
            }
        }
    }
    for c in &model.children[point] {
        if model.kind(*c) == Kind::Node || model.kind(*c) == Kind::Asst {
            collect(model, *c, level + 1, out, guard);
        }
    }
}

fn body(list: &[(u32, Node<'_>)], source: &str, size: Option<f32>) -> String {
    let setting = Setting {
        align: "ctr",
        anchor: "ctr",
        bullets: true,
        first_bullet_level: 1,
    };
    let mut paragraphs = String::new();
    for (i, (level, p)) in list.iter().enumerate() {
        let level = if *level == 0 { 0 } else { *level };
        write_paragraph(
            &mut paragraphs,
            *p,
            source,
            level,
            false,
            "ctr",
            &setting,
            i + 1 < list.len(),
            false,
        );
    }
    let sz = size.map_or(String::new(), |s| {
        let sz = (s * 100.0).round() as i64;
        format!(r#"<a:lvl1pPr><a:defRPr sz="{sz}"/></a:lvl1pPr><a:lvl2pPr><a:defRPr sz="{sz}"/></a:lvl2pPr><a:lvl3pPr><a:defRPr sz="{sz}"/></a:lvl3pPr>"#)
    });
    format!(
        r#"<dsp:txBody><a:bodyPr wrap="square" lIns="76200" tIns="38100" rIns="76200" bIns="38100" anchor="ctr"><a:noAutofit/></a:bodyPr><a:lstStyle>{sz}</a:lstStyle>{paragraphs}</dsp:txBody>"#
    )
}

pub fn list(
    input: &Input<'_>,
    model: &Model<'_>,
    styles: &Styles<'_>,
    namespaces: &str,
) -> Option<String> {
    let tops: Vec<usize> = model.children[model.root]
        .iter()
        .copied()
        .filter(|p| matches!(model.kind(*p), Kind::Node | Kind::Asst))
        .take(40)
        .collect();
    let mut boxes = Vec::new();
    for top in &tops {
        let mut list = Vec::new();
        collect(model, *top, 0, &mut list, &mut 0);
        if !list.is_empty() {
            boxes.push(list);
        }
    }
    if boxes.is_empty() {
        return None;
    }
    let count = boxes.len() as f32;
    let gap = input.height * 0.03;
    let each = ((input.height - gap * (count - 1.0)) / count).max(4.0);
    let mut size = 24.0f32;
    let fits = |size: f32| {
        boxes.iter().all(|list| {
            let xml = body(list, input.data, None).replace("dsp:", "a:");
            input.measure.height(&xml, size, input.width) <= each
        })
    };
    while size > 6.0 && !fits(size) {
        size -= 1.0;
    }
    let mut xml = format!(
        r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" {namespaces}><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/>"#
    );
    let none = r#"<a:scrgbClr r="0" g="0" b="0"/>"#;
    for (i, list) in boxes.iter().enumerate() {
        let look = styles.look("node1", i as u32, boxes.len() as u32);
        let y = (each + gap) * i as f32;
        let color = |c: &Option<String>| c.clone().unwrap_or_else(|| none.to_string());
        xml.push_str(&format!(
            r#"<dsp:sp modelId="{{SF-{i}}}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="0" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom></dsp:spPr><dsp:style><a:lnRef idx="{}">{}</a:lnRef><a:fillRef idx="{}">{}</a:fillRef><a:effectRef idx="0">{none}</a:effectRef><a:fontRef idx="minor">{}</a:fontRef></dsp:style>{}</dsp:sp>"#,
            (y * EMU) as i64,
            (input.width * EMU) as i64,
            (each * EMU) as i64,
            look.line_index,
            color(&look.line),
            look.fill_index,
            color(&look.fill),
            color(&look.text),
            body(list, input.data, Some(size)),
        ));
    }
    let _ = PT_PER_MM;
    xml.push_str("</dsp:spTree></dsp:drawing>");
    Some(xml)
}
