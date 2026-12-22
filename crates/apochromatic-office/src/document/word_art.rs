//! Words bent along a shape (WordArt): the text of a shape in a Word drawing,
//! rewritten as presentations hold it, so that the code for slides bends it.

use std::fmt::Write as _;

use crate::package::{Node, child};

/// More runs than this are not words along a shape.
const MAX_RUNS: usize = 200;

/// The `a:bodyPr` of a shape whose text is bent.
pub fn bent<'a>(shape: Node<'a>) -> Option<Node<'a>> {
    let body = child(shape, "bodyPr")?;
    let warp = child(body, "prstTxWarp")?;
    (warp.attribute("prst") != Some("textNoShape")).then_some(body)
}

/// The text of `shape` as an `a:txBody` without its `a:bodyPr`. Only what the
/// runs say themselves counts: Word writes the look of WordArt there.
pub fn text_body(shape: Node<'_>) -> Option<String> {
    let content = child(child(shape, "txbx")?, "txbxContent")?;
    let mut xml = String::from(
        r#"<a:txBody xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">"#,
    );
    let named = |node: &Node<'_>, name: &str| node.is_element() && node.tag_name().name() == name;
    let mut left = MAX_RUNS;
    for paragraph in content.children().filter(|node| named(node, "p")) {
        let align = child(paragraph, "pPr")
            .and_then(|pr| child(pr, "jc"))
            .and_then(|jc| value(jc, "val"));
        let align = match align {
            Some("center") => "ctr",
            Some("right" | "end") => "r",
            _ => "l",
        };
        let _ = write!(xml, r#"<a:p><a:pPr algn="{align}"/>"#);
        for run in paragraph.descendants().filter(|node| named(node, "r")) {
            let text: String = run
                .children()
                .filter(|node| named(node, "t"))
                .filter_map(|node| node.text())
                .collect();
            if text.is_empty() || left == 0 {
                continue;
            }
            left -= 1;
            let look = child(run, "rPr").map(look).unwrap_or_default();
            let _ = write!(xml, "<a:r>{look}<a:t>{}</a:t></a:r>", escaped(&text));
        }
        xml.push_str("</a:p>");
    }
    xml.push_str("</a:txBody>");
    (left < MAX_RUNS).then_some(xml)
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// An attribute by its name, whatever its namespace.
fn value<'a>(node: Node<'a>, name: &str) -> Option<&'a str> {
    let found = node.attributes().find(|a| a.name() == name)?;
    Some(found.value())
}

fn look(properties: Node<'_>) -> String {
    let mut xml = String::from("<a:rPr");
    let half_points = child(properties, "sz")
        .and_then(|node| value(node, "val"))
        .and_then(|size| size.parse::<u16>().ok());
    if let Some(size) = half_points {
        let _ = write!(xml, r#" sz="{}""#, u32::from(size) * 50);
    }
    for name in ["b", "i"] {
        let on = child(properties, name)
            .is_some_and(|node| !matches!(value(node, "val"), Some("0" | "false" | "off")));
        if on {
            let _ = write!(xml, r#" {name}="1""#);
        }
    }
    xml.push('>');
    if let Some(line) = child(properties, "textOutline") {
        let color = line
            .descendants()
            .find(|node| matches!(node.tag_name().name(), "schemeClr" | "srgbClr"));
        if let Some((node, color)) = color.and_then(|node| Some((node, value(node, "val")?))) {
            let width = value(line, "w").and_then(|w| w.parse::<u32>().ok());
            let _ = write!(
                xml,
                r#"<a:ln w="{}"><a:solidFill><a:{} val="{}"/></a:solidFill></a:ln>"#,
                width.unwrap_or(9525),
                node.tag_name().name(),
                escaped(color)
            );
        }
    }
    if let Some(node) = child(properties, "color") {
        let scheme = value(node, "themeColor").map(|name| match name {
            "text1" => "tx1",
            "text2" => "tx2",
            "background1" => "bg1",
            "background2" => "bg2",
            "dark1" => "dk1",
            "dark2" => "dk2",
            "light1" => "lt1",
            "light2" => "lt2",
            other => other,
        });
        let plain = value(node, "val").filter(|color| *color != "auto");
        let color = match (plain, scheme) {
            // Word stores what the theme colour came to, shade and all.
            (Some(color), _) => Some(("srgbClr", color)),
            (None, Some(name)) => Some(("schemeClr", name)),
            _ => None,
        };
        if let Some((kind, color)) = color {
            let color = escaped(color);
            let _ = write!(
                xml,
                r#"<a:solidFill><a:{kind} val="{color}"/></a:solidFill>"#
            );
        }
    }
    let font = child(properties, "rFonts").and_then(|node| value(node, "ascii"));
    if let Some(font) = font {
        let _ = write!(xml, r#"<a:latin typeface="{}"/>"#, escaped(font));
    }
    xml.push_str("</a:rPr>");
    xml
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bent_words_are_rewritten_with_their_look() {
        let shape = |warp: &str| {
            format!(
                r#"<wsp xmlns:w="w" xmlns:a="a" xmlns:w14="x"><txbx><w:txbxContent><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/><w:color w:val="ED7D31"/><w:sz w:val="72"/></w:rPr><w:t>Up &amp; over</w:t></w:r></w:p></w:txbxContent></txbx><bodyPr><a:prstTxWarp prst="{warp}"/></bodyPr></wsp>"#
            )
        };
        let text = shape("textArchUp");
        let document = roxmltree::Document::parse(&text).unwrap();
        let root = document.root_element();
        assert!(bent(root).is_some());
        let body = text_body(root).unwrap();
        assert!(body.contains(r#"algn="ctr""#), "{body}");
        assert!(body.contains(r#"sz="3600" b="1""#), "{body}");
        assert!(body.contains(r#"<a:srgbClr val="ED7D31"/>"#), "{body}");
        assert!(body.contains("Up &amp; over"), "{body}");
        let plain = shape("textNoShape");
        let document = roxmltree::Document::parse(&plain).unwrap();
        assert!(bent(document.root_element()).is_none());
    }
}
