//! `styles.xml`: document defaults, paragraph, character and table styles
//! with `basedOn` chains, and a table style's conditional formats.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::props::{Name, PPr, RPr, TblPr, TcPr, parse_ppr, parse_rpr, parse_tblpr, parse_tcpr};
use super::xml::{Event, Reader};
use crate::color::Palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Paragraph,
    Character,
    Table,
    Numbering,
}

/// What one part of a table style sets.
#[derive(Debug, Clone, Default)]
pub struct Format {
    pub ppr: PPr,
    pub rpr: RPr,
    pub tc: TcPr,
    pub tbl: TblPr,
}

impl Format {
    pub fn over(&mut self, top: &Format) {
        self.ppr.over(&top.ppr);
        self.rpr.over(&top.rpr);
        self.tc.over(&top.tc);
        self.tbl.over(&top.tbl);
    }
}

/// The parts of a table a style can format, from the least specific to the
/// most: the order they are laid over each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Whole,
    Band1Vert,
    Band2Vert,
    Band1Horz,
    Band2Horz,
    FirstCol,
    LastCol,
    FirstRow,
    LastRow,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

impl Part {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "wholeTable" => Self::Whole,
            "band1Vert" => Self::Band1Vert,
            "band2Vert" => Self::Band2Vert,
            "band1Horz" => Self::Band1Horz,
            "band2Horz" => Self::Band2Horz,
            "firstCol" => Self::FirstCol,
            "lastCol" => Self::LastCol,
            "firstRow" => Self::FirstRow,
            "lastRow" => Self::LastRow,
            "neCell" => Self::NorthEast,
            "nwCell" => Self::NorthWest,
            "seCell" => Self::SouthEast,
            "swCell" => Self::SouthWest,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Default)]
struct Style {
    kind: Option<Kind>,
    based_on: Option<Name>,
    format: Format,
    parts: Vec<(Part, Format)>,
    default: bool,
    name: String,
}

/// A table style with the styles it is based on laid under it.
#[derive(Debug, Clone, Default)]
pub struct TableStyle {
    pub whole: Format,
    pub parts: Vec<(Part, Format)>,
}

impl TableStyle {
    pub fn part(&self, part: Part) -> Option<&Format> {
        self.parts.iter().find(|(p, _)| *p == part).map(|(_, f)| f)
    }
}

/// A paragraph's starting point: the defaults and its style, flattened.
#[derive(Debug, Default)]
pub struct Flat {
    pub ppr: PPr,
    pub rpr: RPr,
}

#[derive(Default)]
pub struct Styles {
    defaults: Flat,
    map: HashMap<Name, Style>,
    default_paragraph: Option<Name>,
    default_table: Option<Name>,
    paragraphs: Mutex<HashMap<Option<Name>, Arc<Flat>>>,
    characters: Mutex<HashMap<Name, Arc<RPr>>>,
    tables: Mutex<HashMap<Name, Arc<TableStyle>>>,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

const MAX_STYLES: usize = 20_000;

impl Styles {
    pub fn parse(text: &str, theme: &Palette) -> Self {
        let mut styles = Styles::default();
        let mut reader = Reader::new(text);
        loop {
            match reader.next() {
                Event::Start(tag) => match tag.local() {
                    "rPrDefault" => {
                        if let Some(rpr) = Self::first_rpr(&mut reader, theme) {
                            styles.defaults.rpr = rpr;
                        }
                    }
                    "pPrDefault" => {
                        if let Some(ppr) = Self::first_ppr(&mut reader, theme) {
                            styles.defaults.ppr = ppr;
                        }
                    }
                    "style" if styles.map.len() < MAX_STYLES => {
                        let Some(id) = tag.attr("styleId") else {
                            reader.skip();
                            continue;
                        };
                        let kind = match tag.attr("type").as_deref() {
                            Some("character") => Kind::Character,
                            Some("table") => Kind::Table,
                            Some("numbering") => Kind::Numbering,
                            _ => Kind::Paragraph,
                        };
                        let default = tag.attr("default").is_some_and(|v| v == "1" || v == "true");
                        let mut style = Self::parse_style(&mut reader, theme);
                        style.kind = Some(kind);
                        style.default = default;
                        let id: Name = Arc::from(id.as_ref());
                        if default {
                            match kind {
                                Kind::Paragraph => styles.default_paragraph = Some(id.clone()),
                                Kind::Table => styles.default_table = Some(id.clone()),
                                _ => {}
                            }
                        }
                        styles.map.insert(id, style);
                    }
                    "latentStyles" => reader.skip(),
                    _ => {}
                },
                Event::Eof => return styles,
                _ => {}
            }
        }
    }

    fn first_rpr(reader: &mut Reader<'_>, theme: &Palette) -> Option<RPr> {
        let mut found = None;
        loop {
            match reader.next() {
                Event::Start(tag) if tag.local() == "rPr" => found = Some(parse_rpr(reader, theme)),
                Event::End(_) | Event::Eof => return found,
                _ => {}
            }
        }
    }

    fn first_ppr(reader: &mut Reader<'_>, theme: &Palette) -> Option<PPr> {
        let mut found = None;
        loop {
            match reader.next() {
                Event::Start(tag) if tag.local() == "pPr" => {
                    found = Some(parse_ppr(reader, theme).0);
                }
                Event::End(_) | Event::Eof => return found,
                _ => {}
            }
        }
    }

    fn parse_style(reader: &mut Reader<'_>, theme: &Palette) -> Style {
        let mut style = Style::default();
        loop {
            let (tag, start) = match reader.next() {
                Event::Start(tag) => (tag, true),
                Event::Empty(tag) => (tag, false),
                Event::End(_) | Event::Eof => return style,
                Event::Text(_) => continue,
            };
            match tag.local() {
                "name" => {
                    style.name = tag
                        .attr("val")
                        .map(|v| v.to_lowercase())
                        .unwrap_or_default()
                }
                "basedOn" => style.based_on = tag.attr("val").map(|v| Arc::from(v.as_ref())),
                "pPr" if start => style.format.ppr = parse_ppr(reader, theme).0,
                "rPr" if start => style.format.rpr = parse_rpr(reader, theme),
                "tblPr" if start => style.format.tbl = parse_tblpr(reader, theme),
                "tcPr" if start => style.format.tc = parse_tcpr(reader, theme),
                "tblStylePr" if start => {
                    let part = tag.attr("type").and_then(|v| Part::named(&v));
                    let mut format = Format::default();
                    loop {
                        match reader.next() {
                            Event::Start(inner) => match inner.local() {
                                "pPr" => format.ppr = parse_ppr(reader, theme).0,
                                "rPr" => format.rpr = parse_rpr(reader, theme),
                                "tblPr" => format.tbl = parse_tblpr(reader, theme),
                                "tcPr" => format.tc = parse_tcpr(reader, theme),
                                _ => reader.skip(),
                            },
                            Event::End(_) | Event::Eof => break,
                            _ => {}
                        }
                    }
                    if let Some(part) = part {
                        style.parts.push((part, format));
                    }
                }
                _ => {
                    if start {
                        reader.skip();
                    }
                }
            }
        }
    }

    /// The style ids from `id` up through what it is based on, most general
    /// last.
    fn chain<'a>(&'a self, id: &'a Name) -> Vec<&'a Style> {
        let mut out = Vec::new();
        let mut next = Some(id);
        while let Some(current) = next {
            let Some(style) = self.map.get(current) else {
                break;
            };
            out.push(style);
            if out.len() > 32 {
                break;
            }
            next = style.based_on.as_ref();
        }
        out
    }

    /// The defaults and the paragraph style `id`, or the default paragraph
    /// style when there is none, laid over each other.
    pub fn paragraph(&self, id: Option<&Name>) -> Arc<Flat> {
        let key = id.cloned();
        if let Some(found) = locked(&self.paragraphs).get(&key) {
            return found.clone();
        }
        let wanted = id
            .filter(|name| self.map.contains_key(*name))
            .or(self.default_paragraph.as_ref());
        let mut flat = Flat {
            ppr: self.defaults.ppr.clone(),
            rpr: self.defaults.rpr.clone(),
        };
        if let Some(wanted) = wanted {
            for style in self.chain(wanted).into_iter().rev() {
                flat.ppr.over(&style.format.ppr);
                flat.rpr.over(&style.format.rpr);
            }
        }
        flat.ppr.style = wanted.cloned();
        let flat = Arc::new(flat);
        locked(&self.paragraphs).insert(key, flat.clone());
        flat
    }

    /// Like [`Styles::paragraph`] for a paragraph in a table cell: what the
    /// table style says goes under the paragraph style and over the defaults.
    pub fn paragraph_in(&self, id: Option<&Name>, under: &Format) -> Flat {
        let wanted = id
            .filter(|name| self.map.contains_key(*name))
            .or(self.default_paragraph.as_ref());
        let mut flat = Flat {
            ppr: self.defaults.ppr.clone(),
            rpr: self.defaults.rpr.clone(),
        };
        flat.ppr.over(&under.ppr);
        flat.rpr.over(&under.rpr);
        if let Some(wanted) = wanted {
            for style in self.chain(wanted).into_iter().rev() {
                flat.ppr.over(&style.format.ppr);
                flat.rpr.over(&style.format.rpr);
            }
        }
        flat.ppr.style = wanted.cloned();
        flat
    }

    /// A character style's properties, with what it is based on.
    /// Whether this is a paragraph style of a table of contents.
    pub fn is_contents(&self, id: &Name) -> bool {
        self.map
            .get(id)
            .is_some_and(|style| style.name.starts_with("toc "))
    }

    /// Whether this is the style of links.
    pub fn is_link(&self, id: &Name) -> bool {
        self.map
            .get(id)
            .is_some_and(|style| style.name == "hyperlink")
    }

    pub fn character(&self, id: &Name) -> Option<Arc<RPr>> {
        if let Some(found) = locked(&self.characters).get(id) {
            return Some(found.clone());
        }
        if !self.map.contains_key(id) {
            return None;
        }
        let mut rpr = RPr::default();
        for style in self.chain(id).into_iter().rev() {
            rpr.over(&style.format.rpr);
        }
        let rpr = Arc::new(rpr);
        locked(&self.characters).insert(id.clone(), rpr.clone());
        Some(rpr)
    }

    /// The table style `id`, or the default one.
    pub fn table(&self, id: Option<&Name>) -> Option<Arc<TableStyle>> {
        let wanted = id
            .filter(|name| self.map.contains_key(*name))
            .or(self.default_table.as_ref())?;
        if let Some(found) = locked(&self.tables).get(wanted) {
            return Some(found.clone());
        }
        let mut result = TableStyle::default();
        for style in self.chain(wanted).into_iter().rev() {
            result.whole.over(&style.format);
            for (part, format) in &style.parts {
                match result.parts.iter_mut().find(|(p, _)| p == part) {
                    Some((_, held)) => held.over(format),
                    None => result.parts.push((*part, format.clone())),
                }
            }
        }
        if let Some(at) = result.parts.iter().position(|(p, _)| *p == Part::Whole) {
            let (_, format) = result.parts.remove(at);
            result.whole.over(&format);
        }
        let result = Arc::new(result);
        locked(&self.tables).insert(wanted.clone(), result.clone());
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<w:styles>
<w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/><w:rFonts w:ascii="Calibri"/></w:rPr></w:rPrDefault>
<w:pPrDefault><w:pPr><w:spacing w:after="160"/></w:pPr></w:pPrDefault></w:docDefaults>
<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>
<w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:keepNext/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>
<w:style w:type="paragraph" w:styleId="H2"><w:basedOn w:val="H1"/><w:rPr><w:sz w:val="26"/></w:rPr></w:style>
<w:style w:type="table" w:styleId="T"><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="8"/></w:tblBorders></w:tblPr>
<w:tblStylePr w:type="firstRow"><w:rPr><w:b/></w:rPr><w:tcPr><w:shd w:val="clear" w:fill="FF0000"/></w:tcPr></w:tblStylePr></w:style>
</w:styles>"#;

    #[test]
    fn styles_inherit_through_based_on_over_the_defaults() {
        let styles = Styles::parse(XML, &Palette::default());
        let h2 = styles.paragraph(Some(&Arc::from("H2")));
        assert_eq!(h2.rpr.size, Some(13.0));
        assert_eq!(h2.rpr.bold, Some(true));
        assert_eq!(h2.rpr.fonts[0].as_deref(), Some("Calibri"));
        assert_eq!(h2.ppr.keep_next, Some(true));
        assert_eq!(h2.ppr.after, Some(8.0));
        let plain = styles.paragraph(None);
        assert_eq!(plain.rpr.size, Some(11.0));
    }

    #[test]
    fn table_styles_keep_their_conditional_formats() {
        let styles = Styles::parse(XML, &Palette::default());
        let table = styles.table(Some(&Arc::from("T"))).unwrap();
        assert!(table.whole.tbl.borders[0].is_some());
        let first = table.part(Part::FirstRow).unwrap();
        assert_eq!(first.rpr.bold, Some(true));
        assert!(first.tc.shade.is_some());
    }
}
