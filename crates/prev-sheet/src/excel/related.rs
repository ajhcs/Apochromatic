//! Relationships between the parts of a package, and what a sheet is joined
//! to that the engine does not show.

use super::xml::{self, Next, attr, attr_local};
use super::zip::Archive;

const MAX_PART: u64 = 32 << 20;

#[derive(Debug, Clone)]
pub(crate) struct Rel {
    pub id: String,
    /// The last word of the type: `worksheet`, `drawing`, `sharedStrings`.
    pub kind: String,
    pub target: String,
    pub external: bool,
}

pub(crate) fn parse_rels(xml_bytes: &[u8]) -> Vec<Rel> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while let Next::Tag(tag) = xml::next_tag(xml_bytes, at) {
        at = tag.end;
        if tag.close || tag.name != b"Relationship" || out.len() >= 100_000 {
            continue;
        }
        let text = |key: &[u8]| {
            attr(tag.attrs, key).map(|value| {
                let mut text = String::new();
                xml::unescape_into(value, &mut text);
                text
            })
        };
        let (Some(id), Some(kind), Some(target)) = (text(b"Id"), text(b"Type"), text(b"Target"))
        else {
            continue;
        };
        out.push(Rel {
            id,
            kind: kind.rsplit('/').next().unwrap_or("").to_owned(),
            target,
            external: attr(tag.attrs, b"TargetMode") == Some(b"External"),
        });
    }
    out
}

/// A target as an archive path, from the part whose relationships name it.
pub(crate) fn resolve(from_part: &str, target: &str) -> String {
    let target = target.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    if !target.starts_with('/') {
        parts.extend(from_part.split('/'));
        parts.pop();
    }
    for piece in target.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// The path of the relationships part of `part`.
pub(crate) fn rels_path(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, name)) => format!("{dir}/_rels/{name}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Related {
    pub charts: u32,
    pub pictures: u32,
    pub shapes: u32,
    pub comments: u32,
    pub pivot_tables: u32,
    pub tables: u32,
}

/// Counts what the sheet at `path` is joined to.
pub(crate) fn count(archive: &Archive, path: &str) -> Related {
    let mut related = Related::default();
    let Ok(Some(rels)) = archive.read_named(&rels_path(path), MAX_PART) else {
        return related;
    };
    for rel in parse_rels(&rels).iter().filter(|rel| !rel.external) {
        let target = resolve(path, &rel.target);
        match rel.kind.as_str() {
            "drawing" => {
                if let Ok(Some(xml_bytes)) = archive.read_named(&target, MAX_PART) {
                    count_drawing(&xml_bytes, &mut related);
                }
            }
            "comments" => {
                if let Ok(Some(xml_bytes)) = archive.read_named(&target, MAX_PART) {
                    count_tags(&xml_bytes, b"comment", &mut related.comments);
                }
            }
            "pivotTable" => related.pivot_tables += 1,
            "table" => related.tables += 1,
            _ => {}
        }
    }
    related
}

fn count_tags(xml_bytes: &[u8], name: &[u8], count: &mut u32) {
    let mut at = 0usize;
    while let Next::Tag(tag) = xml::next_tag(xml_bytes, at) {
        at = tag.end;
        if !tag.close && tag.name == name {
            *count = count.saturating_add(1);
        }
    }
}

fn count_drawing(xml_bytes: &[u8], related: &mut Related) {
    let mut at = 0usize;
    while let Next::Tag(tag) = xml::next_tag(xml_bytes, at) {
        at = tag.end;
        if tag.close {
            continue;
        }
        match tag.name {
            b"pic" => related.pictures = related.pictures.saturating_add(1),
            b"chart" if attr_local(tag.attrs, b"id").is_some() => {
                related.charts = related.charts.saturating_add(1)
            }
            b"sp" | b"cxnSp" | b"contentPart" => related.shapes = related.shapes.saturating_add(1),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_from_their_part() {
        assert_eq!(
            resolve("xl/workbook.xml", "worksheets/sheet1.xml"),
            "xl/worksheets/sheet1.xml"
        );
        assert_eq!(
            resolve("xl/worksheets/sheet1.xml", "../drawings/drawing1.xml"),
            "xl/drawings/drawing1.xml"
        );
        assert_eq!(
            resolve("xl/workbook.xml", "/xl/styles.xml"),
            "xl/styles.xml"
        );
        assert_eq!(
            rels_path("xl/worksheets/sheet1.xml"),
            "xl/worksheets/_rels/sheet1.xml.rels"
        );
        assert_eq!(resolve("a.xml", "../../../x.xml"), "x.xml");
    }

    #[test]
    fn drawings_are_counted() {
        let xml = br#"<xdr:wsDr><xdr:twoCellAnchor><xdr:pic/></xdr:twoCellAnchor>
<xdr:twoCellAnchor><xdr:graphicFrame><a:graphic><a:graphicData><c:chart r:id="rId1"/></a:graphicData></a:graphic></xdr:graphicFrame></xdr:twoCellAnchor>
<xdr:twoCellAnchor><xdr:sp/></xdr:twoCellAnchor></xdr:wsDr>"#;
        let mut related = Related::default();
        count_drawing(xml, &mut related);
        assert_eq!(
            (related.pictures, related.charts, related.shapes),
            (1, 1, 1)
        );
    }
}
