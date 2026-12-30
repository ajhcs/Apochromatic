//! What a PDF holds, by two readers that have nothing in common with each
//! other or the app's MuPDF: lopdf and hayro-syntax. Windows' own reader
//! draws the pages.
use std::collections::BTreeMap;
use std::path::Path;

use hayro_syntax::object::{Array, Dict, Name, Object as Item, String as Text};
use lopdf::{Dictionary, Document, Object};
use sha2::{Digest, Sha256};
use windows::Data::Pdf::PdfDocument;
use windows::Graphics::Imaging::{BitmapDecoder, BitmapPixelFormat};
use windows::Storage::Streams::{DataWriter, IBuffer, InMemoryRandomAccessStream};

use crate::{Result, said};

#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub kind: String,
    pub text: String,
    pub rect: Vec<i32>,
    /// Points of a drawing.
    pub ink: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// The number in its sentence, and the first word.
    pub number: usize,
    pub title: String,
    pub content: Vec<u8>,
    pub marks: Vec<Mark>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Contents {
    pub pages: Vec<Page>,
    pub form: BTreeMap<String, String>,
}

impl Contents {
    pub fn order(&self) -> Vec<usize> {
        self.pages.iter().map(|page| page.number).collect()
    }

    /// The text of all comments, in order of the alphabet.
    pub fn notes(&self) -> Vec<&str> {
        let marks = self.pages.iter().flat_map(|page| &page.marks);
        let mut notes: Vec<_> = marks
            .filter(|mark| mark.kind == "Text")
            .map(|mark| &*mark.text)
            .collect();
        notes.sort_unstable();
        notes
    }

    pub fn drawings(&self) -> usize {
        let marks = self.pages.iter().flat_map(|page| &page.marks);
        marks.filter(|mark| mark.kind == "Ink").count()
    }
}

pub fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn sha_of(path: &Path) -> Result<String> {
    Ok(sha(&std::fs::read(path).map_err(said)?))
}

/// Both readers have to agree on everything.
pub fn contents(bytes: &[u8]) -> Result<Contents> {
    let one = by_lopdf(bytes).map_err(|error| format!("lopdf: {error}"))?;
    let two = by_hayro(bytes).map_err(|error| format!("hayro: {error}"))?;
    if one != two {
        return Err(format!(
            "the readers differ: lopdf {}, hayro {}",
            brief(&one),
            brief(&two)
        ));
    }
    Ok(one)
}

pub fn brief(all: &Contents) -> String {
    let marks: Vec<_> = all.pages.iter().flat_map(|page| &page.marks).collect();
    format!(
        "pages {:?}, form {:?}, marks {marks:?}",
        all.order(),
        all.form
    )
}

fn page(content: Vec<u8>, mut marks: Vec<Mark>) -> Result<Page> {
    let text = String::from_utf8_lossy(&content);
    let sentence = text
        .split('(')
        .nth(1)
        .ok_or("a page without its sentence")?;
    let title = sentence.split(' ').next().unwrap_or_default().to_owned();
    let (_, rest) = sentence
        .split_once("specimen number ")
        .ok_or("another sentence")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    marks.sort_by(|a, b| (&a.kind, &a.text, &a.rect).cmp(&(&b.kind, &b.text, &b.rect)));
    // A reader may end a stream with the line break before its end or not.
    let content = content.trim_ascii().to_vec();
    Ok(Page {
        number: digits.parse().map_err(said)?,
        title,
        content,
        marks,
    })
}

/// A PDF string: UTF-16 or, for the letters used here, ASCII.
fn string(bytes: &[u8]) -> String {
    match bytes.strip_prefix(&[0xFE, 0xFF]) {
        Some(wide) => {
            let units: Vec<_> = wide
                .as_chunks::<2>()
                .0
                .iter()
                .map(|two| u16::from_be_bytes(*two))
                .collect();
            String::from_utf16_lossy(&units)
        }
        None => String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
            .into_owned(),
    }
}

/// In tenths of a point, as readers keep numbers with different precision.
fn tenths(number: f32) -> i32 {
    (number * 10.0).round() as i32
}

fn by_lopdf(bytes: &[u8]) -> Result<Contents> {
    let pdf = Document::load_mem(bytes).map_err(said)?;
    let get = |dict: &Dictionary, key: &[u8]| -> Option<Object> {
        let (_, value) = pdf.dereference(dict.get(key).ok()?).ok()?;
        Some(value.clone())
    };
    let numbers = |object: Object| -> Vec<i32> {
        let items = object.as_array().cloned().unwrap_or_default();
        items
            .iter()
            .filter_map(|item| item.as_float().ok())
            .map(tenths)
            .collect()
    };
    let words = |object: Object| match object {
        Object::String(bytes, _) | Object::Name(bytes) => string(&bytes),
        other => format!("{other:?}"),
    };
    let (mut pages, mut form) = (vec![], BTreeMap::new());
    for (_, id) in pdf.get_pages() {
        let dict = pdf.get_dictionary(id).map_err(said)?;
        let annots = get(dict, b"Annots").and_then(|all| all.as_array().cloned().ok());
        let mut marks = vec![];
        for item in annots.unwrap_or_default() {
            let (_, item) = pdf.dereference(&item).map_err(said)?;
            let item = item.as_dict().map_err(said)?;
            let kind = get(item, b"Subtype").map(words).unwrap_or_default();
            match kind.as_str() {
                "Popup" => {}
                "Widget" => {
                    let name = get(item, b"T").map(words).unwrap_or_default();
                    form.insert(name, get(item, b"V").map(words).unwrap_or_default());
                }
                _ => {
                    let lines = get(item, b"InkList").and_then(|all| all.as_array().cloned().ok());
                    marks.push(Mark {
                        kind,
                        text: get(item, b"Contents").map(words).unwrap_or_default(),
                        rect: get(item, b"Rect").map(numbers).unwrap_or_default(),
                        ink: lines
                            .unwrap_or_default()
                            .into_iter()
                            .flat_map(numbers)
                            .collect(),
                    });
                }
            }
        }
        pages.push(page(pdf.get_page_content(id), marks)?);
    }
    Ok(Contents { pages, form })
}

fn by_hayro(bytes: &[u8]) -> Result<Contents> {
    let pdf = hayro_syntax::Pdf::new(bytes.to_vec()).map_err(|error| format!("{error:?}"))?;
    let words = |dict: &Dict<'_>, key: &str| match dict.get::<Item<'_>>(key) {
        Some(Item::String(text)) => string(Text::as_bytes(&text)),
        Some(Item::Name(name)) => string(Name::as_ref(&name)),
        Some(other) => format!("{other:?}"),
        None => String::new(),
    };
    let numbers = |array: Array<'_>| -> Vec<i32> { array.iter::<f32>().map(tenths).collect() };
    let (mut pages, mut form) = (vec![], BTreeMap::new());
    for one in pdf.pages().iter() {
        let annots = one.raw().get::<Array<'_>>("Annots");
        let mut marks = vec![];
        for item in annots.iter().flat_map(|all| all.iter::<Dict<'_>>()) {
            let kind = words(&item, "Subtype");
            match kind.as_str() {
                "Popup" => {}
                "Widget" => {
                    form.insert(words(&item, "T"), words(&item, "V"));
                }
                _ => {
                    let lines = item.get::<Array<'_>>("InkList");
                    marks.push(Mark {
                        kind,
                        text: words(&item, "Contents"),
                        rect: item.get("Rect").map(numbers).unwrap_or_default(),
                        ink: (lines
                            .iter()
                            .flat_map(|all| all.iter::<Array<'_>>())
                            .flat_map(numbers))
                        .collect(),
                    });
                }
            }
        }
        pages.push(page(one.page_stream().unwrap_or_default().to_vec(), marks)?);
    }
    Ok(Contents { pages, form })
}

pub fn buffer(bytes: &[u8]) -> windows::core::Result<IBuffer> {
    let writer = DataWriter::new()?;
    writer.WriteBytes(bytes)?;
    writer.DetachBuffer()
}

/// A page as Windows draws it, 612 by 792 pixels of BGRA.
pub fn drawn(bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
    let draw = || -> windows::core::Result<Vec<Vec<u8>>> {
        let file = InMemoryRandomAccessStream::new()?;
        file.WriteAsync(&buffer(bytes)?)?.join()?;
        file.Seek(0)?;
        let pdf = PdfDocument::LoadFromStreamAsync(&file)?.join()?;
        let options = windows::Data::Pdf::PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(612)?;
        options.SetDestinationHeight(792)?;
        let mut pages = vec![];
        for index in 0..pdf.PageCount()? {
            let picture = InMemoryRandomAccessStream::new()?;
            pdf.GetPage(index)?
                .RenderWithOptionsToStreamAsync(&picture, &options)?
                .join()?;
            picture.Seek(0)?;
            let decoder = BitmapDecoder::CreateAsync(&picture)?.join()?;
            assert_eq!(decoder.BitmapPixelFormat()?, BitmapPixelFormat::Bgra8);
            pages.push(
                decoder
                    .GetPixelDataAsync()?
                    .join()?
                    .DetachPixelData()?
                    .to_vec(),
            );
        }
        Ok(pages)
    };
    draw().map_err(|error| format!("Windows' reader: {error}"))
}
