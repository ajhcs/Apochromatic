//! The words a layout node shows, as the paragraphs of a drawing's text body.

use super::model::Model;
use super::tree::PNode;
use crate::package::{Node, child};

/// Source text of the paragraphs, ready to be put in a text body.
pub struct TextBody {
    paragraphs: String,
    /// Characters, to tell a longer text from a short one.
    /// Some words carry a size their author chose.
    pub fixed: bool,
}

/// How a node sets its text out.
pub struct Setting {
    pub align: &'static str,
    pub anchor: &'static str,
    pub bullets: bool,
    pub first_bullet_level: u32,
}

fn paragraphs_of(text: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    text.children()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
}

pub fn has_words(paragraph: Node<'_>) -> bool {
    paragraph.descendants().any(|n| {
        n.is_element() && n.tag_name().name() == "t" && n.text().is_some_and(|t| !t.is_empty())
    })
}

impl TextBody {
    pub fn read(model: &Model<'_>, node: &PNode<'_>, source: &str) -> Option<Self> {
        let base = node
            .shows
            .iter()
            .map(|p| model.depth(*p))
            .min()
            .unwrap_or(0);
        let setting = setting_of(node);
        let mut out = String::new();
        let mut fixed = false;
        let mut list = Vec::new();
        for point in &node.shows {
            let Some(text) = model.points[*point].text else {
                continue;
            };
            let level = model.depth(*point).saturating_sub(base);
            let custom = model.points[*point].custom_size;
            for paragraph in paragraphs_of(text) {
                if has_words(paragraph) {
                    fixed |= custom;
                    list.push((level, paragraph, custom));
                }
            }
        }
        let last = list.len();
        for (i, (level, paragraph, custom)) in list.into_iter().enumerate() {
            let own_rtl = child(paragraph, "pPr")
                .and_then(|p| p.attribute("rtl"))
                .is_some_and(|v| v == "1" || v == "true");
            let align = if own_rtl {
                node.param("parTxRTLAlign").unwrap_or("ctr")
            } else {
                node.param("parTxLTRAlign").unwrap_or(setting.align)
            };
            write_paragraph(
                &mut out,
                paragraph,
                source,
                level,
                own_rtl,
                align,
                &setting,
                i + 1 < last,
                custom,
            );
        }
        if out.is_empty() {
            return None;
        }
        Some(Self {
            paragraphs: out,
            fixed,
        })
    }

    /// A complete `a:txBody`; `size` is in points, when it is to be fixed.
    pub fn xml(&self, size: Option<f32>, insets: [f32; 4], anchor: &str) -> String {
        let [l, t, r, b] = insets.map(|v| (v * 12700.0).round() as i64);
        let list = size.map_or(String::new(), |s| {
            let sz = (s * 100.0).round() as i64;
            (1..=9)
                .map(|i| format!(r#"<a:lvl{i}pPr><a:defRPr sz="{sz}"/></a:lvl{i}pPr>"#))
                .collect()
        });
        format!(
            r#"<a:txBody><a:bodyPr spcFirstLastPara="0" vert="horz" wrap="square" lIns="{l}" tIns="{t}" rIns="{r}" bIns="{b}" numCol="1" spcCol="1270" anchor="{anchor}" anchorCtr="0"><a:noAutofit/></a:bodyPr><a:lstStyle>{list}</a:lstStyle>{}</a:txBody>"#,
            self.paragraphs
        )
    }
}

pub fn setting_of(node: &PNode<'_>) -> Setting {
    let anchor = match node.param("txAnchorVert") {
        Some("t") => "t",
        Some("b") => "b",
        _ => "ctr",
    };
    Setting {
        align: "ctr",
        anchor,
        bullets: node.vars.bullets,
        first_bullet_level: node
            .param("stBulletLvl")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1),
    }
}

pub fn anchor_of(node: &PNode<'_>) -> &'static str {
    setting_of(node).anchor
}

#[allow(clippy::too_many_arguments)]
pub fn write_paragraph(
    out: &mut String,
    paragraph: Node<'_>,
    source: &str,
    level: u32,
    rtl: bool,
    align: &str,
    setting: &Setting,
    more: bool,
    keep_size: bool,
) {
    let bullet = setting.bullets && level >= setting.first_bullet_level;
    let (margin, indent) = if bullet {
        let steps = i64::from(level + 1 - setting.first_bullet_level);
        (114_300 * steps, -114_300)
    } else {
        (0, 0)
    };
    let lvl = level.min(8);
    let after = if more { 35_000 } else { 0 };
    let bullet_xml = if bullet {
        r#"<a:buFont typeface="Arial"/><a:buChar char="&#8226;"/>"#
    } else {
        "<a:buNone/>"
    };
    let rtl_attr = if rtl { r#" rtl="1""# } else { "" };
    out.push_str(&format!(
        r#"<a:p><a:pPr marL="{margin}" lvl="{lvl}" indent="{indent}" algn="{align}"{rtl_attr}><a:lnSpc><a:spcPct val="90000"/></a:lnSpc><a:spcBef><a:spcPct val="0"/></a:spcBef><a:spcAft><a:spcPct val="{after}"/></a:spcAft>{bullet_xml}</a:pPr>"#
    ));
    for run in paragraph.children().filter(|n| n.is_element()) {
        if matches!(run.tag_name().name(), "r" | "br" | "fld" | "endParaRPr")
            && let Some(slice) = source.get(run.range())
        {
            if keep_size {
                out.push_str(slice);
            } else {
                out.push_str(&without_size(slice));
            }
        }
    }
    out.push_str("</a:p>");
}

/// The run's markup without the sizes it states.
fn without_size(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(" sz=\"") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 5..];
        match after.find('"') {
            Some(end) => rest = &after[end + 1..],
            None => {
                rest = &rest[at..];
                break;
            }
        }
    }
    out.push_str(rest);
    out
}
