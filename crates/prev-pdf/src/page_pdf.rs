//! Writes PDFs of pages that are pictures with invisible text over them.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use crate::engine::{Link, LinkTarget};
use crate::made_pages::assemble;

/// The catalog and the page tree come first.
const PAGE_TREE: usize = 2;
/// Characters in each font for invisible text.
const FONT_CHARS: usize = 255;
/// How far letters reach below the line they stand on, of their height.
const DESCENT: f32 = 0.22;

struct Page {
    object: usize,
    size: (f32, f32),
    turn: u32,
    content: usize,
    images: Vec<usize>,
    annotations: Vec<usize>,
}

pub(crate) struct PagePdf {
    /// Object 1 is the first.
    objects: Vec<Vec<u8>>,
    pages: Vec<Page>,
    /// Where each character of the invisible text is in the fonts.
    chars: HashMap<char, usize>,
    order: Vec<char>,
}

impl PagePdf {
    pub(crate) fn new() -> Self {
        Self {
            objects: vec![Vec::new(); PAGE_TREE],
            pages: Vec::new(),
            chars: HashMap::new(),
            order: Vec::new(),
        }
    }

    fn object(&mut self, body: Vec<u8>) -> usize {
        self.objects.push(body);
        self.objects.len()
    }

    pub(crate) fn stream(&mut self, dictionary: &str, data: &[u8]) -> usize {
        let mut body = Vec::with_capacity(dictionary.len() + data.len() + 64);
        let _ = write!(body, "<< {dictionary} /Length {} >>\nstream\n", data.len());
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.object(body)
    }

    /// Adds a page of `size` points, turned clockwise by `turn` degrees when
    /// it shows. `images` are the objects `content` names `/I` and their
    /// number; `notes` are the entries of annotations.
    pub(crate) fn page(
        &mut self,
        size: (f32, f32),
        turn: u32,
        content: &str,
        images: &[usize],
        notes: &[String],
    ) {
        let data = compressed(content.as_bytes(), true);
        let content = self.stream("/Filter /FlateDecode", &data);
        let annotations = notes
            .iter()
            .map(|note| self.object(format!("<< /Type /Annot /F 4 {note} >>").into_bytes()))
            .collect();
        let object = self.object(Vec::new());
        self.pages.push(Page {
            object,
            size,
            turn,
            content,
            images: images.to_vec(),
            annotations,
        });
    }

    /// Adds the links of every page. `numbers` are the pages' numbers in the
    /// document they come from, which is what the links go by.
    pub(crate) fn link(&mut self, numbers: &[usize], links: &[Vec<Link>]) {
        let places: HashMap<usize, usize> = numbers
            .iter()
            .zip(&self.pages)
            .rev()
            .map(|(number, page)| (*number, page.object))
            .collect();
        for (index, links) in links.iter().enumerate() {
            for link in links {
                let action = match &link.target {
                    LinkTarget::Page { index, .. } => match places.get(index) {
                        Some(object) => format!("/Dest [{object} 0 R /Fit]"),
                        None => continue,
                    },
                    LinkTarget::Uri(uri) => {
                        let ascii = uri.chars().filter(char::is_ascii_graphic);
                        let ascii: String = ascii.collect();
                        format!("/A << /S /URI /URI {} >>", hex_bytes(ascii.as_bytes()))
                    }
                };
                let Some((width, height, turn)) = self
                    .pages
                    .get(index)
                    .map(|page| (page.size.0, page.size.1, page.turn))
                else {
                    continue;
                };
                let area = link.bounds;
                // Back from the page as it shows to the page as it is.
                let [x0, y0, x1, y1] = match turn {
                    90 => [area.y0, area.x0, area.y1, area.x1],
                    180 => [width - area.x1, area.y0, width - area.x0, area.y1],
                    270 => [
                        width - area.y1,
                        height - area.x1,
                        width - area.y0,
                        height - area.x0,
                    ],
                    _ => [area.x0, height - area.y1, area.x1, height - area.y0],
                }
                .map(number);
                let body = format!(
                    "<< /Type /Annot /Subtype /Link /Border [0 0 0] \
                     /Rect [{x0} {y0} {x1} {y1}] {action} >>"
                );
                let object = self.object(body.into_bytes());
                self.pages[index].annotations.push(object);
            }
        }
    }

    /// Adds a line of text that is found and selected but not seen. `words`
    /// are the left, right and text of each word; the line's letters are
    /// `height` tall from `bottom` up.
    pub(crate) fn hidden_line(
        &mut self,
        content: &mut String,
        bottom: f32,
        height: f32,
        words: &[(f32, f32, &str)],
    ) {
        if height <= 0.0 {
            return;
        }
        let base = number(bottom + height * DESCENT);
        let _ = write!(content, "BT 3 Tr ");
        for (index, (left, right, word)) in words.iter().enumerate() {
            self.hidden_word(content, word, *left, *right, height, &base);
            // The gap to the next word is a space, so words stay apart when
            // they are copied.
            if let Some((next, _, _)) = words.get(index + 1) {
                self.hidden_word(content, " ", *right, next.max(right + 0.1), height, &base);
            }
        }
        content.push_str("ET\n");
    }

    fn hidden_word(
        &mut self,
        content: &mut String,
        word: &str,
        left: f32,
        right: f32,
        height: f32,
        base: &str,
    ) {
        let natural: u32 = word.chars().map(width_of).sum();
        if natural == 0 || right <= left {
            return;
        }
        let stretch = (right - left) / (natural as f32 / 1000.0);
        let _ = write!(
            content,
            "{} 0 0 {} {} {base} Tm ",
            number(stretch),
            number(height),
            number(left)
        );
        let mut open = None;
        for char in word.chars() {
            let place = *self.chars.entry(char).or_insert_with(|| {
                self.order.push(char);
                self.order.len() - 1
            });
            let (font, code) = (place / FONT_CHARS, place % FONT_CHARS);
            if open != Some(font) {
                if open.is_some() {
                    content.push_str("> Tj ");
                }
                let _ = write!(content, "/T{font} 1 Tf <");
                open = Some(font);
            }
            let _ = write!(content, "{code:02X}");
        }
        content.push_str("> Tj\n");
    }

    /// The fonts of the invisible text: nothing but widths, and which
    /// characters the codes stand for.
    fn fonts(&mut self) -> Vec<usize> {
        let order = std::mem::take(&mut self.order);
        if order.is_empty() {
            return Vec::new();
        }
        let bottom = -(DESCENT * 1000.0) as i32;
        let top = ((1.0 - DESCENT) * 1000.0) as i32;
        // It paints nothing, but says it has a size: MuPDF skips text that
        // covers no area.
        let empty = self.stream("", format!("1000 0 0 {bottom} 1000 {top} d1").as_bytes());
        order
            .chunks(FONT_CHARS)
            .map(|chars| {
                let widths: Vec<String> = chars
                    .iter()
                    .map(|char| width_of(*char).to_string())
                    .collect();
                let mut map = String::from(
                    "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
                     /CMapName /Text def /CMapType 2 def\n\
                     1 begincodespacerange <00> <FF> endcodespacerange\n",
                );
                for (index, part) in chars.chunks(100).enumerate() {
                    let _ = writeln!(map, "{} beginbfchar", part.len());
                    for (offset, char) in part.iter().enumerate() {
                        let _ = write!(map, "<{:02X}> <", index * 100 + offset);
                        for unit in char.encode_utf16(&mut [0; 2]) {
                            let _ = write!(map, "{unit:04X}");
                        }
                        map.push_str(">\n");
                    }
                    map.push_str("endbfchar\n");
                }
                map.push_str("endcmap end end\n");
                let map = self.stream("/Filter /FlateDecode", &compressed(map.as_bytes(), true));
                let body = format!(
                    "<< /Type /Font /Subtype /Type3 /FontMatrix [0.001 0 0 0.001 0 0] \
                     /FontBBox [0 {bottom} 1000 {top}] /Resources << >> \
                     /CharProcs << /g {empty} 0 R >> /Encoding << /Type /Encoding \
                     /Differences [0 {}] >> /FirstChar 0 /LastChar {} /Widths [{}] \
                     /ToUnicode {map} 0 R >>",
                    "/g ".repeat(chars.len()),
                    chars.len() - 1,
                    widths.join(" ")
                );
                self.object(body.into_bytes())
            })
            .collect()
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        let mut fonts = String::new();
        for (index, object) in self.fonts().into_iter().enumerate() {
            let _ = write!(fonts, "/T{index} {object} 0 R ");
        }
        let list = |objects: &[usize]| {
            let objects = objects.iter().map(|object| format!("{object} 0 R"));
            objects.collect::<Vec<_>>().join(" ")
        };
        let mut kids = Vec::new();
        for page in std::mem::take(&mut self.pages) {
            let mut images = String::new();
            for image in &page.images {
                let _ = write!(images, "/I{image} {image} 0 R ");
            }
            let body = format!(
                "<< /Type /Page /Parent {PAGE_TREE} 0 R /MediaBox [0 0 {} {}] /Rotate {} \
                 /Contents {} 0 R /Resources << /XObject << {images}>> /Font << {fonts}>> \
                 /ExtGState << /Multiply << /BM /Multiply >> >> >> /Annots [{}] >>",
                number(page.size.0),
                number(page.size.1),
                page.turn,
                page.content,
                list(&page.annotations),
            );
            self.objects[page.object - 1] = body.into_bytes();
            kids.push(page.object);
        }
        self.objects[0] = format!("<< /Type /Catalog /Pages {PAGE_TREE} 0 R >>").into_bytes();
        self.objects[PAGE_TREE - 1] = format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            list(&kids),
            kids.len()
        )
        .into_bytes();
        assemble(&self.objects)
    }
}

/// A plausible width for a letter in thousandths of its height, so the
/// place of each letter in a word is about right.
fn width_of(char: char) -> u32 {
    match char {
        'i' | 'j' | 'l' | 'I' | '|' | '!' | '\'' | '.' | ',' | ':' | ';' | ' ' => 280,
        'f' | 't' | 'r' | '(' | ')' | '[' | ']' | '-' | '/' => 360,
        'm' | 'w' | 'M' | 'W' | '@' | '%' | 'ш' | 'щ' | 'ж' | 'ю' | 'ы' | 'Ш' | 'Щ' | 'Ж' | 'Ю' => {
            850
        }
        char if char.is_uppercase() => 690,
        // Han, Kana and Hangul are as wide as they are tall.
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{d7ff}' | '\u{f900}'..='\u{ffef}' => 1000,
        char if char.is_control() => 0,
        _ => 530,
    }
}

/// `data` for `/FlateDecode`: quickly, or as small as is reasonable.
pub(crate) fn compressed(data: &[u8], small: bool) -> Vec<u8> {
    let level = if small {
        Compression::default()
    } else {
        Compression::fast()
    };
    let mut encoder = ZlibEncoder::new(Vec::new(), level);
    // Writing to memory cannot fail.
    let _ = encoder.write_all(data);
    encoder.finish().unwrap_or_default()
}

/// A number as PDF has it: a few decimals, and never `NaN` or an exponent.
pub(crate) fn number(value: f32) -> String {
    let value = if value.is_finite() {
        value.clamp(-1.0e6, 1.0e6)
    } else {
        0.0
    };
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut text = String::from("<");
    for byte in bytes {
        let _ = write!(text, "{byte:02X}");
    }
    text + ">"
}

/// Text for people, in any script.
pub(crate) fn hex_text(text: &str) -> String {
    let mut bytes = vec![0xfe, 0xff];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    hex_bytes(&bytes)
}
