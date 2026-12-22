//! What the interpreter reads by name: stet's start-up files, and the 14
//! standard fonts, taken from MuPDF so they are built in only once.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::{Arc, Mutex};

use mupdf::Font;
use mupdf::pdf::PdfDocument;
use stet_core::file_store::FileStore;

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$((
            concat!("resources/", $name),
            include_bytes!(concat!("../../resources/postscript/", $name)),
        )),*]
    };
}

const FILES: &[(&str, &[u8])] = files![
    "Init/sysdict.ps",
    "Init/resourcecategories.ps",
    "Init/fontcategory.ps",
    "Init/fontmapping.ps",
    "Init/pdfextensions.ps",
    "Encoding/StandardEncoding.ps",
    "Encoding/ISOLatin1Encoding.ps",
    "Encoding/SymbolEncoding.ps",
    "ProcSet/CIDInit.ps",
    "ProcSet/FontSetInit.ps",
    "ProcSet/ColorRendering.ps",
    "ColorRendering/DefaultColorRendering.ps",
    "CMap/Identity-H.ps",
    "CMap/Identity-V.ps",
    "ColorSpace/DefaultCMYK.ps",
    "ColorSpace/DefaultGray.ps",
    "ColorSpace/DefaultRGB.ps",
    "OutputDevice/null.ps",
    "OutputDevice/pdf.ps",
];

/// The names stet's `fontmapping.ps` looks for, and MuPDF's.
const FONTS: [(&str, &str); 14] = [
    ("NimbusRoman-Regular", "Times-Roman"),
    ("NimbusRoman-Italic", "Times-Italic"),
    ("NimbusRoman-Bold", "Times-Bold"),
    ("NimbusRoman-BoldItalic", "Times-BoldItalic"),
    ("NimbusSans-Regular", "Helvetica"),
    ("NimbusSans-Italic", "Helvetica-Oblique"),
    ("NimbusSans-Bold", "Helvetica-Bold"),
    ("NimbusSans-BoldItalic", "Helvetica-BoldOblique"),
    ("NimbusMonoPS-Regular", "Courier"),
    ("NimbusMonoPS-Italic", "Courier-Oblique"),
    ("NimbusMonoPS-Bold", "Courier-Bold"),
    ("NimbusMonoPS-BoldItalic", "Courier-BoldOblique"),
    ("StandardSymbolsPS", "Symbol"),
    ("D050000L", "ZapfDingbats"),
];

pub(super) fn register(files: &mut FileStore) {
    for (name, data) in FILES {
        files.add_embedded_file(name, data);
    }
    let made: Mutex<HashMap<&'static str, Arc<[u8]>>> = Mutex::default();
    files.set_embedded_provider(Some(Box::new(move |path| {
        let wanted = path.strip_prefix("resources/Font/")?.strip_suffix(".t1")?;
        let (name, base) = FONTS.iter().find(|(name, _)| *name == wanted)?;
        let mut made = made.lock().ok()?;
        if let Some(file) = made.get(name) {
            return Some(Arc::clone(file));
        }
        let file: Arc<[u8]> = font_program(name, base)?.into();
        made.insert(name, Arc::clone(&file));
        Some(file)
    })));
}

/// A PostScript program that defines the font from its compact form.
fn font_program(name: &str, base: &str) -> Option<Vec<u8>> {
    let data = base_font(base)?;
    let mut program = format!(
        "%!PS-Adobe-3.0 Resource-FontSet\n\
         /FontSetInit /ProcSet findresource begin\n\
         /{name} {} StartData ",
        data.len()
    )
    .into_bytes();
    program.extend_from_slice(&data);
    // Drawing programs of the time count on the braces a Type 1 font has
    // here: `[FontBBox]` is then four numbers.
    write!(
        program,
        "\nFontDirectory /{name} get dup /FontBBox get cvx /FontBBox exch put\n"
    )
    .ok()?;
    Some(program)
}

/// MuPDF gives out no font data, but it writes the font into a PDF.
fn base_font(name: &str) -> Option<Vec<u8>> {
    let font = Font::new(name).ok()?;
    let mut document = PdfDocument::new();
    let object = document.add_font(&font).ok()?;
    let descriptor = object
        .get_dict("DescendantFonts")
        .ok()??
        .get_array(0)
        .ok()??
        .get_dict("FontDescriptor")
        .ok()??;
    for key in ["FontFile3", "FontFile"] {
        if let Ok(Some(file)) = descriptor.get_dict(key) {
            return file.read_stream().ok();
        }
    }
    None
}
