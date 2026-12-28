//! Reads a deck and draws its slides: backgrounds, shapes, pictures, groups
//! and what a placeholder takes from its layout and master.

pub(crate) mod draw;
mod hatch;
mod legacy;
pub(crate) mod paint;
mod recolor;
pub(crate) mod shadow;
mod tile;

pub(crate) use draw::paint_area;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use apochromatic_fonts::{Face, FontBook, Style};

use crate::color::Palette;
use crate::image::Pictures;
use crate::package::{self, Node, Package, Relations, attr_ns, child, children, number};
use crate::pdf::{Canvas, Pdf, Picture};
use crate::types::{EMU, Rect};
use crate::{Error, Result};

const MAX_SLIDES: usize = 20_000;

/// An open deck. Slides are laid out when asked for.
pub struct Presentation {
    package: Arc<Package>,
    fonts: Fonts,
    main: String,
    size: (f32, f32),
    slides: Vec<String>,
    /// Slide part names, in lowercase, to their indexes.
    index: HashMap<String, usize>,
    /// Pictures packed for writing, kept for every slide of the deck.
    pictures: Arc<Pictures>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub area: Rect,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A slide's index.
    Slide(usize),
    Address(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Properties {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
    pub application: String,
    /// As the file has them: `2026-12-21T14:00:00Z`.
    pub created: String,
    pub modified: String,
}

/// A slide as a one page PDF, and its links.
pub struct Slide {
    pub pdf: Vec<u8>,
    pub links: Vec<Link>,
}

impl Presentation {
    /// Whether these are the first bytes and the archive of a presentation,
    /// rather than another Office file or any ZIP.
    pub fn recognizes(bytes: &[u8]) -> bool {
        package::is_presentation(bytes)
    }

    pub fn open(bytes: Vec<u8>, fonts: Arc<FontBook>) -> Result<Self> {
        let package = Arc::new(Package::open(bytes)?);
        let main = package
            .relations("")
            .of_kind("officeDocument")
            .map_or_else(|| "ppt/presentation.xml".to_string(), str::to_string);
        let text = package
            .text(&main)
            .ok_or_else(|| Error::Invalid("the file has no presentation part".into()))?;
        let document = package::parse(&text)
            .ok_or_else(|| Error::Invalid("the presentation part is not valid XML".into()))?;
        let root = document.root_element();
        let size = child(root, "sldSz")
            .and_then(|node| Some((number(node, "cx")?, number(node, "cy")?)))
            .filter(|(w, h)| *w > 0.0 && *h > 0.0)
            .map_or((720.0, 540.0), |(w, h)| (w / EMU, h / EMU));
        let relations = package.relations(&main);
        let slides: Vec<String> = child(root, "sldIdLst")
            .map(|list| {
                children(list, "sldId")
                    .filter_map(|id| relations.part(attr_ns(id, "id")?))
                    .map(str::to_string)
                    .take(MAX_SLIDES)
                    .collect()
            })
            .unwrap_or_default();
        let index = slides
            .iter()
            .enumerate()
            .map(|(at, part)| (part.to_lowercase(), at))
            .collect();
        let embedded = embedded_fonts(root, &relations);
        drop(document);
        Ok(Self {
            fonts: Fonts::new(fonts, package.clone(), embedded),
            package,
            main,
            size,
            slides,
            index,
            pictures: Arc::default(),
        })
    }

    pub fn slide_count(&self) -> usize {
        self.slides.len()
    }

    /// Width and height of every slide, in points.
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// The text of the slide's title, if it has one.
    pub fn slide_title(&self, index: usize) -> Option<String> {
        let text = self.package.peek_text(self.slides.get(index)?)?;
        let document = package::parse(&text)?;
        let tree = child(child(document.root_element(), "cSld")?, "spTree")?;
        let title = tree.descendants().find(|node| {
            node.is_element()
                && node.tag_name().name() == "sp"
                && placeholder_type(*node).is_some_and(|kind| matches!(kind, "title" | "ctrTitle"))
        })?;
        let mut collected = String::new();
        for run in title
            .descendants()
            .filter(|node| node.is_element() && matches!(node.tag_name().name(), "t" | "br"))
        {
            if run.tag_name().name() == "br" {
                collected.push(' ');
            } else if let Some(text) = run.text() {
                collected.push_str(text);
            }
        }
        let collapsed = collected.split_whitespace().collect::<Vec<_>>().join(" ");
        (!collapsed.is_empty()).then_some(collapsed)
    }

    pub fn properties(&self) -> Properties {
        properties(&self.package)
    }

    pub fn slide(&self, index: usize) -> Result<Slide> {
        let mut pdf = Pdf::with_pictures(Arc::clone(&self.pictures)).with_fonts(self.fonts.book());
        let links = self.draw_page(index, &mut pdf)?;
        Ok(Slide {
            pdf: pdf.finish(false),
            links,
        })
    }

    /// One compressed PDF with these slides, in this order.
    pub fn pdf(&self, slides: &[usize]) -> Result<Vec<u8>> {
        let mut pdf = Pdf::with_pictures(Arc::clone(&self.pictures)).with_fonts(self.fonts.book());
        for &index in slides {
            self.draw_page(index, &mut pdf)?;
        }
        Ok(pdf.finish(true))
    }

    fn draw_page(&self, index: usize, pdf: &mut Pdf) -> Result<Vec<Link>> {
        let part = self
            .slides
            .get(index)
            .ok_or_else(|| Error::Invalid(format!("there is no slide {}", index + 1)))?;
        let (width, height) = self.size;
        let mut canvas = pdf.page(width, height);
        let mut links = Vec::new();
        draw::slide(draw::Job {
            package: &self.package,
            fonts: &self.fonts,
            main: &self.main,
            part,
            number: index + 1,
            slides: &self.index,
            size: self.size,
            pdf,
            canvas: &mut canvas,
            links: &mut links,
        });
        let web: Vec<(Rect, String)> = links
            .iter()
            .filter_map(|link| match &link.target {
                Target::Address(address) => Some((link.area, address.clone())),
                Target::Slide(_) => None,
            })
            .collect();
        pdf.finish_page(canvas, &web);
        Ok(links)
    }
}

/// What the file says of itself.
pub(crate) fn properties(package: &Package) -> Properties {
    let mut found = Properties::default();
    let read = |part: &str, fields: &mut dyn FnMut(&str, &str)| {
        let Some(text) = package.text(part) else {
            return;
        };
        let Some(document) = package::parse(&text) else {
            return;
        };
        for node in document
            .root_element()
            .children()
            .filter(|n| n.is_element())
        {
            if let Some(value) = node.text() {
                fields(node.tag_name().name(), value.trim());
            }
        }
    };
    read("docProps/core.xml", &mut |name, value| match name {
        "title" => found.title = value.to_string(),
        "creator" => found.author = value.to_string(),
        "subject" => found.subject = value.to_string(),
        "keywords" => found.keywords = value.to_string(),
        "created" => found.created = value.to_string(),
        "modified" => found.modified = value.to_string(),
        _ => {}
    });
    read("docProps/app.xml", &mut |name, value| {
        if name == "Application" {
            found.application = value.to_string();
        }
    });
    found
}

/// The type of the placeholder a shape stands for, if it is one.
fn placeholder_type(shape: Node<'_>) -> Option<&str> {
    let properties = shape
        .children()
        .find(|node| node.is_element() && node.tag_name().name().starts_with("nv"))?;
    let placeholder = child(child(properties, "nvPr")?, "ph")?;
    Some(placeholder.attribute("type").unwrap_or("obj"))
}

/// Font parts by the family's name in lowercase: regular, bold, italic and
/// both.
pub(crate) type EmbeddedFonts = HashMap<String, [Option<EmbeddedFont>; 4]>;

#[derive(Debug, Clone)]
pub(crate) struct EmbeddedFont {
    pub part: String,
    /// What the start of the file is scrambled with, as Word does.
    pub key: Option<[u8; 16]>,
}

fn embedded_fonts(root: Node<'_>, relations: &Relations) -> EmbeddedFonts {
    let mut found = EmbeddedFonts::new();
    let Some(list) = child(root, "embeddedFontLst") else {
        return found;
    };
    for font in children(list, "embeddedFont").take(512) {
        let Some(name) = child(font, "font").and_then(|node| node.attribute("typeface")) else {
            continue;
        };
        let slots = found.entry(name.to_lowercase()).or_default();
        for (slot, kind) in ["regular", "bold", "italic", "boldItalic"]
            .iter()
            .enumerate()
        {
            if let Some(part) = child(font, kind)
                .and_then(|node| attr_ns(node, "id"))
                .and_then(|id| relations.part(id))
            {
                slots[slot] = Some(EmbeddedFont {
                    part: part.to_string(),
                    key: None,
                });
            }
        }
    }
    found
}

/// What drawing part of a slide needs.
pub struct Render<'d> {
    pub package: &'d Package,
    pub fonts: &'d Fonts,
    pub palette: Arc<Palette>,
    pub pdf: &'d mut Pdf,
    pub canvas: &'d mut Canvas,
    /// The part being drawn (slide, layout, master or diagram), for its
    /// relationships.
    pub relations: Arc<Relations>,
    /// Counts from 1, for slide number fields.
    pub number: usize,
    pub links: &'d mut Vec<Link>,
    /// Slide part names, in lowercase, to indexes, for links between slides.
    pub slides: &'d HashMap<String, usize>,
    /// The relationships of the layout and master, for pictures that text
    /// inherits from them (picture bullets).
    pub inherited: Vec<Arc<Relations>>,
}

impl Render<'_> {
    /// The picture a relationship id names, as a blip's `r:embed` does: first
    /// in the part being drawn, then in its layout and master. Where the ids
    /// say an ordinary picture and an SVG, the ordinary one that can be
    /// drawn comes first.
    pub fn picture_by_id(&mut self, id: &str) -> Option<Picture> {
        let part = std::iter::once(&self.relations)
            .chain(self.inherited.iter())
            .find_map(|relations| relations.part(id))?
            .to_string();
        let bytes = self.package.bytes(&part)?;
        self.pdf.picture(&part, &bytes)
    }
}

/// The fonts in the deck, then those on the computer.
pub struct Fonts {
    book: Arc<FontBook>,
    package: Arc<Package>,
    embedded: EmbeddedFonts,
    /// By family in lower case: what a file says to use, in this order,
    /// where a font is not installed.
    stand_ins: HashMap<String, Vec<String>>,
    /// By family as it was asked for, then by style as [`slot_of`] says.
    cache: Mutex<HashMap<String, [Option<Arc<Face>>; 4]>>,
}

fn slot_of(style: Style) -> usize {
    usize::from(style.bold) + 2 * usize::from(style.italic)
}

impl Fonts {
    pub(crate) fn new(book: Arc<FontBook>, package: Arc<Package>, embedded: EmbeddedFonts) -> Self {
        Self {
            book,
            package,
            embedded,
            stand_ins: HashMap::new(),
            cache: Mutex::default(),
        }
    }

    pub(crate) fn with_stand_ins(mut self, stand_ins: HashMap<String, Vec<String>>) -> Self {
        self.stand_ins = stand_ins;
        self
    }

    /// The font the file names in place of one that is not installed.
    fn stand_in(&self, family: &str, style: Style) -> Option<Arc<Face>> {
        let names = self.stand_ins.get(&family.to_lowercase())?;
        self.book
            .find(family, style)
            .or_else(|| names.iter().find_map(|name| self.book.find(name, style)))
    }

    pub fn book(&self) -> Arc<FontBook> {
        Arc::clone(&self.book)
    }

    pub fn face(&self, family: &str, style: Style) -> Arc<Face> {
        let cache = || self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = slot_of(style);
        if let Some(found) = cache().get(family).and_then(|faces| faces[slot].clone()) {
            return found;
        }
        let face = self
            .embedded_face(family, style)
            .or_else(|| self.stand_in(family, style))
            .unwrap_or_else(|| self.book.closest(family, style));
        cache().entry(family.to_string()).or_default()[slot] = Some(face.clone());
        face
    }

    fn embedded_face(&self, family: &str, style: Style) -> Option<Arc<Face>> {
        let slots = self.embedded.get(&family.to_lowercase())?;
        let font = slots[slot_of(style)].as_ref()?;
        let mut bytes = self.package.bytes(&font.part)?.to_vec();
        if let Some(key) = font.key {
            // The first 32 bytes are mixed with the key (ECMA-376 part 4,
            // 17.8.1).
            for (at, byte) in bytes.iter_mut().take(32).enumerate() {
                *byte ^= key[at % 16];
            }
        }
        Face::from_bytes(family, font_from_embedded(&bytes)?, style)
    }

    /// A face that has `character`, starting with `like` itself.
    pub fn with_character(&self, character: char, like: &Arc<Face>) -> Arc<Face> {
        if like.has(character) {
            return like.clone();
        }
        self.book
            .with_character(character, like)
            .unwrap_or_else(|| like.clone())
    }
}

/// The font inside an embedded font file: an EOT wrapper (scrambled or
/// MicroType compressed) around TrueType data, or the font itself. `None`
/// when it is damaged or its licence forbids using it.
fn font_from_embedded(bytes: &[u8]) -> Option<Vec<u8>> {
    apochromatic_fonts::eot::unwrap(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eot(data: &[u8], flags: u32) -> Vec<u8> {
        let mut file = vec![0u8; 16];
        file.extend_from_slice(&[7u8; 20]);
        file[32..34].copy_from_slice(&0u16.to_le_bytes());
        file[34..36].copy_from_slice(&0x504Cu16.to_le_bytes());
        let total = (file.len() + data.len()) as u32;
        file[0..4].copy_from_slice(&total.to_le_bytes());
        file[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
        file[12..16].copy_from_slice(&flags.to_le_bytes());
        file.extend_from_slice(data);
        file
    }

    const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

    /// A one slide deck, 100 by 100 points, with these extra parts, and
    /// the text of the page it draws.
    pub(crate) fn drawn(slide: &str, extra: &[(&str, &str)]) -> String {
        drawn_with(slide, extra, "")
    }

    /// The same, with these elements at the end of `p:presentation`.
    fn drawn_with(slide: &str, extra: &[(&str, &str)], presentation: &str) -> String {
        drawn_full(slide, extra, &[], presentation)
    }

    /// A small PNG, for parts that hold a picture.
    pub(crate) fn tiny_png() -> Vec<u8> {
        png(&image::RgbaImage::from_pixel(
            2,
            2,
            image::Rgba([200, 30, 30, 255]),
        ))
    }

    fn png(pixels: &image::RgbaImage) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// The same, with parts that are not text.
    fn drawn_full(
        slide: &str,
        extra: &[(&str, &str)],
        binary: &[(&str, Vec<u8>)],
        presentation: &str,
    ) -> String {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let mut parts: Vec<(String, Vec<u8>)> = vec![
            ("_rels/.rels".into(), r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#.into()),
            ("ppt/presentation.xml".into(), format!(r#"<p:presentation {NS}><p:sldIdLst><p:sldId id="256" r:id="r2"/></p:sldIdLst><p:sldSz cx="1270000" cy="1270000"/>{presentation}</p:presentation>"#).into_bytes()),
            ("ppt/_rels/presentation.xml.rels".into(), r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/></Relationships>"#.into()),
            ("ppt/slides/slide1.xml".into(), format!(r#"<p:sld {NS}>{slide}</p:sld>"#).into_bytes()),
        ];
        parts.extend(
            extra
                .iter()
                .map(|(n, t)| (n.to_string(), t.as_bytes().to_vec())),
        );
        parts.extend(binary.iter().map(|(n, b)| (n.to_string(), b.clone())));
        for (name, data) in parts {
            zip.start_file(name, options).unwrap();
            zip.write_all(&data).unwrap();
        }
        let bytes = zip.finish().unwrap().into_inner();
        let book = apochromatic_fonts::FontBook::system(None);
        let deck = Presentation::open(bytes, book).unwrap();
        String::from_utf8_lossy(&deck.slide(0).unwrap().pdf).into_owned()
    }

    #[test]
    fn use_bg_fill_paints_the_slide_background_in_the_shape() {
        let slide = |attribute: &str| {
            format!(
                r#"<p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></p:bgPr></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp{attribute}><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="127000" y="127000"/><a:ext cx="254000" cy="254000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></p:spPr></p:sp></p:spTree></p:cSld>"#
            )
        };
        let red = |text: &str| text.matches("1 0 0 rg").count();
        let green = |text: &str| text.matches("0 1 0 rg").count();
        let plain = drawn(&slide(""), &[]);
        assert_eq!((red(&plain), green(&plain)), (1, 1));
        // Asked to use the background, the shape drops its own fill.
        let marked = drawn(&slide(r#" useBgFill="1""#), &[]);
        assert_eq!((red(&marked), green(&marked)), (2, 0));
    }

    /// A deck whose master's title placeholder says no fill and whose
    /// theme has one solid fill, with `slide` as the slide's content.
    fn with_master(slide: &str, master_shapes: &str, master_extra: &str) -> String {
        let rels = |target: &str, kind: &str| {
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/></Relationships>"#
            )
        };
        let master = format!(
            r#"<p:sldMaster {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{master_shapes}</p:spTree></p:cSld>{master_extra}</p:sldMaster>"#
        );
        let layout = format!(
            r#"<p:sldLayout {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld></p:sldLayout>"#
        );
        let theme = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:fmtScheme><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst/><a:effectStyleLst/><a:bgFillStyleLst/></a:fmtScheme></a:themeElements></a:theme>"#;
        drawn(
            slide,
            &[
                (
                    "ppt/slides/_rels/slide1.xml.rels",
                    &rels("../slideLayouts/slideLayout1.xml", "slideLayout"),
                ),
                ("ppt/slideLayouts/slideLayout1.xml", &layout),
                (
                    "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
                    &rels("../slideMasters/slideMaster1.xml", "slideMaster"),
                ),
                ("ppt/slideMasters/slideMaster1.xml", &master),
                (
                    "ppt/slideMasters/_rels/slideMaster1.xml.rels",
                    &rels("../theme/theme1.xml", "theme"),
                ),
                ("ppt/theme/theme1.xml", theme),
            ],
        )
    }

    #[test]
    fn a_slide_shapes_style_fill_beats_no_fill_from_the_master() {
        let master = r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="t"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr></p:sp>"#;
        let slide = |style: &str| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="t"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="127000" y="127000"/><a:ext cx="254000" cy="254000"/></a:xfrm></p:spPr>{style}</p:sp></p:spTree></p:cSld>"#
            )
        };
        let style = r#"<p:style><a:lnRef idx="0"><a:srgbClr val="000000"/></a:lnRef><a:fillRef idx="1"><a:srgbClr val="00FF00"/></a:fillRef><a:effectRef idx="0"><a:srgbClr val="000000"/></a:effectRef><a:fontRef idx="minor"><a:srgbClr val="FFFFFF"/></a:fontRef></p:style>"#;
        let green = |text: &str| text.matches("0 1 0 rg").count();
        assert_eq!(green(&with_master(&slide(style), master, "")), 1);
        // Without a style of its own the shape keeps what it inherits.
        assert_eq!(green(&with_master(&slide(""), master, "")), 0);
    }

    #[test]
    fn slide_text_boxes_skip_the_masters_other_style() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="b"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US"/><a:t>Hello</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld>"#;
        let other = |size: u32| {
            format!(
                r#"<p:txStyles><p:otherStyle><a:lvl1pPr><a:defRPr sz="{size}"/></a:lvl1pPr></p:otherStyle></p:txStyles>"#
            )
        };
        let size = |text: &str| {
            text.split_whitespace()
                .collect::<Vec<_>>()
                .windows(2)
                .find(|pair| pair[1] == "Tf")
                .and_then(|pair| pair[0].parse::<f32>().ok())
        };
        // The master's other style would say 30; a text box ignores it.
        assert_eq!(size(&with_master(slide, "", &other(3000))), Some(18.0));
    }

    const RELS: &str =
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#;

    #[test]
    fn an_object_shows_the_picture_its_vml_shape_names() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="o"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="635000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/presentationml/2006/ole"><p:oleObj spid="_x0000_s7" r:id="rId9"><p:embed/></p:oleObj></a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld>"#;
        let slide_rels = format!(
            r#"{RELS}<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vml1.vml"/></Relationships>"#
        );
        let vml_rels = format!(
            r#"{RELS}<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/a.png"/></Relationships>"#
        );
        let vml = r#"<xml><v:shape id="_x0000_s7"><v:imagedata o:relid="rId1"/></v:shape></xml>"#;
        let text = drawn_full(
            slide,
            &[
                ("ppt/slides/_rels/slide1.xml.rels", &slide_rels),
                ("ppt/drawings/vml1.vml", vml),
                ("ppt/drawings/_rels/vml1.vml.rels", &vml_rels),
            ],
            &[("ppt/media/a.png", tiny_png())],
            "",
        );
        assert!(text.contains(" Do"));
        let without = drawn(slide, &[]);
        assert!(!without.contains(" Do"));
    }

    #[test]
    fn a_control_without_a_picture_shows_the_one_in_its_vml() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree><p:controls><p:control spid="7" name="c"/></p:controls></p:cSld>"#;
        let slide_rels = format!(
            r#"{RELS}<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/vmlDrawing" Target="../drawings/vml1.vml"/></Relationships>"#
        );
        let vml_rels = format!(
            r#"{RELS}<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/a.png"/></Relationships>"#
        );
        let vml = r#"<xml><v:shape id="c" o:spid="_x0000_s7" style='left:10pt;top:20pt;width:30pt;height:40pt'><v:imagedata o:relid="rId1"/></v:shape></xml>"#;
        let text = drawn_full(
            slide,
            &[
                ("ppt/slides/_rels/slide1.xml.rels", &slide_rels),
                ("ppt/drawings/vml1.vml", vml),
                ("ppt/drawings/_rels/vml1.vml.rels", &vml_rels),
            ],
            &[("ppt/media/a.png", tiny_png())],
            "",
        );
        assert!(text.contains("30 0 0 -40 10 60 cm"), "{text}");
    }

    #[test]
    fn round_dots_keep_their_pitch_and_do_not_touch() {
        let dash = |cap: &str| {
            let text = drawn(
                &format!(
                    r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:cxnSp><p:nvCxnSpPr><p:cNvPr id="2" name="l"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x="0" y="127000"/><a:ext cx="1270000" cy="0"/></a:xfrm><a:prstGeom prst="line"><a:avLst/></a:prstGeom><a:ln w="50800" cap="{cap}"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:prstDash val="sysDash"/></a:ln></p:spPr></p:cxnSp></p:spTree></p:cSld>"#
                ),
                &[],
            );
            let dashes = |line: &&str| line.contains('[') && line.ends_with(" d");
            text.lines().find(dashes).unwrap_or("none").to_string()
        };
        assert!(dash("flat").contains("[12 4]"), "{}", dash("flat"));
        assert!(dash("rnd").contains("[8 8]"), "{}", dash("rnd"));
    }

    /// A slide with one text box of these paragraphs.
    fn text_box(body: &str) -> String {
        drawn(
            &format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="b"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="1270000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody>{body}</p:txBody></p:sp></p:spTree></p:cSld>"#
            ),
            &[],
        )
    }

    /// Where each run of letters starts.
    fn starts(text: &str) -> Vec<(f32, f32)> {
        text.lines()
            .filter_map(|line| line.strip_suffix(" Tm"))
            .filter_map(|line| {
                let mut back = line.rsplit(' ').map(|value| value.parse::<f32>().ok());
                let y = back.next()??;
                Some((back.next()??, y))
            })
            .collect()
    }

    #[test]
    fn a_hanging_bullet_goes_with_centered_text() {
        let paragraph = |align: &str| {
            text_box(&format!(
                r#"<a:bodyPr/><a:p><a:pPr marL="127000" indent="-127000" algn="{align}"><a:buChar char="-"/></a:pPr><a:r><a:t>Hi</a:t></a:r></a:p>"#
            ))
        };
        let gap = |text: &str| {
            let at = starts(text);
            assert_eq!(at.len(), 2, "{at:?}");
            (at[0].0 - at[1].0).abs()
        };
        assert!((gap(&paragraph("l")) - 10.0).abs() < 0.1);
        assert!((gap(&paragraph("ctr")) - 10.0).abs() < 0.1);
    }

    #[test]
    fn a_large_bullet_leaves_the_lines_where_they_are() {
        let lowest = |size: u32| {
            let paragraph = format!(
                r#"<a:p><a:pPr marL="254000" indent="-254000"><a:buSzPct val="{size}"/><a:buChar char="-"/></a:pPr><a:r><a:t>Hi</a:t></a:r></a:p>"#
            );
            let text = text_box(&format!("<a:bodyPr/>{paragraph}{paragraph}"));
            starts(&text).iter().map(|at| at.1).fold(0.0, f32::max)
        };
        assert_eq!(lowest(100_000), lowest(200_000));
    }

    #[test]
    fn word_art_is_shapes_with_the_text_unseen_beside_them() {
        let body = |shape: &str| {
            text_box(&format!(
                r#"<a:bodyPr><a:prstTxWarp prst="{shape}"><a:avLst/></a:prstTxWarp></a:bodyPr><a:p><a:r><a:t>Hi</a:t></a:r></a:p>"#
            ))
        };
        for shape in ["textWave1", "textArchUp"] {
            let text = body(shape);
            assert!(text.contains("3 Tr") && text.contains(" Tm"), "{shape}");
            assert!(text.matches("\nf\n").count() >= 2, "{shape}");
        }
        assert!(!body("textNoShape").contains("3 Tr"));
    }

    #[test]
    fn letters_with_a_gradient_are_a_window_onto_it() {
        let body = |warp: &str, last: &str| {
            text_box(&format!(
                r#"<a:bodyPr>{warp}</a:bodyPr><a:p><a:r><a:rPr><a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"/></a:gs><a:gs pos="100000"><a:srgbClr val="{last}"/></a:gs></a:gsLst><a:lin ang="0"/></a:gradFill></a:rPr><a:t>Hi</a:t></a:r></a:p>"#
            ))
        };
        let text = body("", "0000FF");
        assert!(text.contains("7 Tr") && text.contains(" Tm"));
        assert!(text.contains("/Pattern") || text.contains(" sh"));
        // A gradient of one color is plain text.
        assert!(!body("", "FF0000").contains("7 Tr"));
        let warped = body(
            r#"<a:prstTxWarp prst="textWave1"><a:avLst/></a:prstTxWarp>"#,
            "0000FF",
        );
        assert!(warped.contains("3 Tr") && warped.contains("W n"));
        assert!(warped.contains("/Pattern") || warped.contains(" sh"));
    }

    #[test]
    fn a_pattern_fill_repeats_its_tile() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:pattFill prst="ltHorz"><a:fgClr><a:srgbClr val="FF0000"/></a:fgClr><a:bgClr><a:srgbClr val="00FF00"/></a:bgClr></a:pattFill></p:spPr></p:sp></p:spTree></p:cSld>"#;
        let text = drawn(slide, &[]);
        assert!(text.contains("/PatternType 1") && text.contains("/T0 scn"));
        assert!(text.contains("0 1 0 rg") && text.contains("1 0 0 rg"));
    }

    #[test]
    fn a_bevel_lightens_and_darkens_the_edges() {
        let slide = |solid: &str| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>{solid}</p:spPr></p:sp></p:spTree></p:cSld>"#
            )
        };
        let rims = |solid: &str| drawn(&slide(solid), &[]).matches("f*").count();
        assert_eq!(rims("<a:sp3d/>"), 0);
        assert_eq!(rims("<a:sp3d><a:bevelT/></a:sp3d>"), 6);
    }

    #[test]
    fn duotone_recolors_a_picture_fill() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:blipFill><a:blip r:embed="rId1"><a:duotone><a:srgbClr val="000000"/><a:srgbClr val="00FF00"/></a:duotone></a:blip><a:stretch><a:fillRect/></a:stretch></a:blipFill></p:spPr></p:sp></p:spTree></p:cSld>"#;
        let rels = format!(
            r#"{RELS}<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/a.png"/></Relationships>"#
        );
        let checks = image::RgbaImage::from_fn(2, 2, |x, y| {
            image::Rgba([((x + y) % 2 * 200) as u8, 30, 30, 255])
        });
        let text = drawn_full(
            slide,
            &[("ppt/slides/_rels/slide1.xml.rels", &rels)],
            &[("ppt/media/a.png", png(&checks))],
            "",
        );
        assert!(text.contains(" Do"));
        // Two pixels over fifty points would show as blocks.
        assert!(!text.contains("/Width 2 ") && !text.contains("/Width 2\n"));
        // A picture of one color stays as small as it is.
        let plain = image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 30, 30, 255]));
        let text = drawn_full(
            slide,
            &[("ppt/slides/_rels/slide1.xml.rels", &rels)],
            &[("ppt/media/a.png", png(&plain))],
            "",
        );
        assert!(text.contains("/Width 2"));
    }

    #[test]
    fn a_gradient_without_stops_leaves_the_style_fill() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:gradFill><a:lin ang="0"/></a:gradFill></p:spPr><p:style><a:lnRef idx="0"><a:srgbClr val="000000"/></a:lnRef><a:fillRef idx="1"><a:srgbClr val="FF0000"/></a:fillRef><a:effectRef idx="0"><a:srgbClr val="000000"/></a:effectRef><a:fontRef idx="minor"/></p:style></p:sp></p:spTree></p:cSld>"#;
        assert!(with_master(slide, "", "").contains("1 0 0 rg"));
    }

    #[test]
    fn a_table_fill_shows_through_cells_without_one() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="t"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="635000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr><a:solidFill><a:srgbClr val="0070C0"/></a:solidFill></a:tblPr><a:tblGrid><a:gridCol w="635000"/></a:tblGrid><a:tr h="635000"><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang="en-US"/></a:p></a:txBody><a:tcPr><a:noFill/></a:tcPr></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld>"#;
        assert!(drawn(slide, &[]).contains("0 0.439"));
    }

    #[test]
    fn a_turned_cell_makes_its_row_taller() {
        // The column has room for the text on one line in any font.
        let slide = |vert: &str| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="t"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="127000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="2540000"/></a:tblGrid><a:tr h="127000"><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Hello world</a:t></a:r></a:p></a:txBody><a:tcPr{vert}><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:tcPr></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld>"#
            )
        };
        // The red cell is a path of four points; its height is the last y.
        let height = |text: &str| {
            let at = text.find("1 0 0 rg").unwrap();
            let lines: Vec<&str> = text[at..].lines().skip(1).take(3).collect();
            lines[2]
                .split_whitespace()
                .nth(1)
                .unwrap()
                .parse::<f32>()
                .unwrap()
        };
        let flat = height(&drawn(&slide(""), &[]));
        let turned = height(&drawn(&slide(" vert=\"vert270\""), &[]));
        assert!(turned > flat + 20.0, "{flat} {turned}");
    }

    #[test]
    fn a_picture_has_its_own_fill_behind_it() {
        let slide = |fill: &str| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:pic><p:nvPicPr><p:cNvPr id="5" name="c"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{fill}</p:spPr></p:pic></p:spTree></p:cSld>"#
            )
        };
        let rels = format!(
            r#"{RELS}<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/a.png"/></Relationships>"#
        );
        let run = |fill: &str| {
            drawn_full(
                &slide(fill),
                &[("ppt/slides/_rels/slide1.xml.rels", &rels)],
                &[("ppt/media/a.png", tiny_png())],
                "",
            )
        };
        assert!(!run("").contains("0 1 0 rg"));
        assert!(
            run(r#"<a:solidFill><a:srgbClr val="00FF00"/></a:solidFill>"#).contains("0 1 0 rg")
        );
    }

    #[test]
    fn a_glow_is_drawn_as_a_blurred_halo() {
        let slide = |effects: &str| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="381000" y="381000"/><a:ext cx="508000" cy="508000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill>{effects}</p:spPr></p:sp></p:spTree></p:cSld>"#
            )
        };
        assert!(!drawn(&slide(""), &[]).contains(" Do"));
        let glow = r#"<a:effectLst><a:glow rad="101600"><a:srgbClr val="FF0000"><a:alpha val="40000"/></a:srgbClr></a:glow></a:effectLst>"#;
        assert!(drawn(&slide(glow), &[]).contains(" Do"));
    }

    #[test]
    fn a_flat_camera_turn_rotates_the_shape() {
        let slide = |scene: &str| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="381000" y="381000"/><a:ext cx="508000" cy="254000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill>{scene}</p:spPr></p:sp></p:spTree></p:cSld>"#
            )
        };
        let turned = |lat: u32| {
            format!(
                r#"<a:scene3d><a:camera prst="orthographicFront"><a:rot lat="{lat}" lon="0" rev="5400000"/></a:camera><a:lightRig rig="threePt" dir="t"/></a:scene3d>"#
            )
        };
        let plain = drawn(&slide(""), &[]);
        let flat = drawn(&slide(&turned(0)), &[]);
        let tilted = drawn(&slide(&turned(600000)), &[]);
        assert_ne!(plain, flat);
        assert_eq!(plain, tilted);
    }

    #[test]
    fn a_gradient_can_stay_put_while_its_shape_turns() {
        let slide = |with: u8, rot: u32| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm rot="{rot}"><a:off x="381000" y="381000"/><a:ext cx="508000" cy="254000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:gradFill rotWithShape="{with}"><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"/></a:gs><a:gs pos="100000"><a:srgbClr val="0000FF"/></a:gs></a:gsLst><a:lin ang="0" scaled="0"/></a:gradFill></p:spPr></p:sp></p:spTree></p:cSld>"#
            )
        };
        assert_eq!(drawn(&slide(0, 0), &[]), drawn(&slide(1, 0), &[]));
        assert_ne!(
            drawn(&slide(0, 5400000), &[]),
            drawn(&slide(1, 5400000), &[])
        );
    }

    #[test]
    fn soft_edges_draw_a_blurred_copy_of_a_solid_shape() {
        let slide = |effects: &str| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="381000" y="381000"/><a:ext cx="508000" cy="508000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill>{effects}</p:spPr></p:sp></p:spTree></p:cSld>"#
            )
        };
        let plain = drawn(&slide(""), &[]);
        assert!(plain.contains("0 1 0 rg") && !plain.contains(" Do"));
        let soft = drawn(
            &slide(r#"<a:effectLst><a:softEdge rad="63500"/></a:effectLst>"#),
            &[],
        );
        assert!(soft.contains(" Do") && !soft.contains("0 1 0 rg"));
    }

    #[test]
    fn equations_are_drawn_as_written_and_not_as_their_picture() {
        let math = r#"xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;
        let shape = |fill: &str, text: &str| {
            format!(
                r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2540000" cy="1270000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{fill}</p:spPr><p:txBody><a:bodyPr/><a:p>{text}</a:p></p:txBody></p:sp>"#
            )
        };
        let half = r#"<m:oMath><m:f><m:num><m:r><a:rPr sz="2000"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr><m:t>1</m:t></m:r></m:num><m:den><m:r><m:t>4</m:t></m:r></m:den></m:f></m:oMath>"#;
        let slide = |inner: &str| {
            let written = shape("", &format!("<a14:m {math}>{inner}</a14:m>"));
            let picture = shape(
                r#"<a:solidFill><a:srgbClr val="00FF00"/></a:solidFill>"#,
                "<a:r><a:t> </a:t></a:r>",
            );
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="a14">{written}</mc:Choice><mc:Fallback>{picture}</mc:Fallback></mc:AlternateContent></p:spTree></p:cSld>"#
            )
        };
        let drawn_at = |inner: &str| {
            let text = drawn(&slide(inner), &[]);
            assert!(!text.contains("0 1 0 rg"), "the picture is not drawn");
            // The line of the fraction, in the color of its letters.
            assert!(text.contains("1 0 0 RG"));
            text
        };
        let inline = drawn_at(half);
        let alone = drawn_at(&format!("<m:oMathPara>{half}</m:oMathPara>"));
        assert_ne!(inline, alone, "one alone is larger and in the middle");
    }

    #[test]
    fn a_control_shows_its_saved_picture() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree><p:controls><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="v"><p:control spid="1" r:id="rId9"/></mc:Choice><mc:Fallback><p:control r:id="rId9"><p:pic><p:nvPicPr><p:cNvPr id="5" name="c"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="635000" cy="635000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic></p:control></mc:Fallback></mc:AlternateContent></p:controls></p:cSld>"#;
        let rels = format!(
            r#"{RELS}<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/a.png"/></Relationships>"#
        );
        let text = drawn_full(
            slide,
            &[("ppt/slides/_rels/slide1.xml.rels", &rels)],
            &[("ppt/media/a.png", tiny_png())],
            "",
        );
        assert!(text.contains(" Do"));
    }

    #[test]
    fn table_text_takes_the_presentations_default_size() {
        let slide = r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="2" name="t"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="1000000" cy="500000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblGrid><a:gridCol w="1000000"/></a:tblGrid><a:tr h="300000"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US"/><a:t>Hello</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld>"#;
        let size = |text: &str| {
            text.split_whitespace()
                .collect::<Vec<_>>()
                .windows(2)
                .find(|pair| pair[1] == "Tf")
                .and_then(|pair| pair[0].parse::<f32>().ok())
        };
        let plain = drawn(slide, &[]);
        let styled = drawn_with(
            slide,
            &[],
            r#"<p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="1400"/></a:lvl1pPr></p:defaultTextStyle>"#,
        );
        assert_eq!(size(&plain), Some(18.0));
        assert_eq!(size(&styled), Some(14.0));
    }

    #[test]
    fn embedded_fonts_are_unwrapped() {
        let font = [0, 1, 0, 0, 9, 9, 9, 9];
        assert_eq!(
            font_from_embedded(&eot(&font, 0)).as_deref(),
            Some(&font[..])
        );
        let scrambled: Vec<u8> = font.iter().map(|byte| byte ^ 0x50).collect();
        let found = font_from_embedded(&eot(&scrambled, 0x1000_0000));
        assert_eq!(found.as_deref(), Some(&font[..]));
        assert_eq!(font_from_embedded(&eot(&font, 0x4)), None);
        assert_eq!(font_from_embedded(&[1, 2, 3]), None);
    }

    #[test]
    fn titles_collapse_whitespace() {
        let xml = r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="1" name="t"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:txBody><a:p><a:r><a:t>Hello </a:t></a:r><a:br/><a:r><a:t> world</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#;
        let document = roxmltree::Document::parse(xml).unwrap();
        let tree = child(child(document.root_element(), "cSld").unwrap(), "spTree").unwrap();
        let shape = child(tree, "sp").unwrap();
        assert_eq!(placeholder_type(shape), Some("title"));
    }
}
