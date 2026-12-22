//! Detects which viewer a file needs, from its leading bytes first and its
//! extension second.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Bytes read from the start of a file for detection.
pub const SNIFF_LEN: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Pdf,
    Image(ImageFormat),
    Svg,
    Mermaid,
    Comic,
    /// Shown page by page in the PDF window, view only.
    Pages(Pages),
    /// Shown as a grid, view only.
    Sheet(Sheets),
    Markdown,
    Rst,
    Asciidoc,
    /// Shown as its source, with its headings listed.
    Tex,
    /// Any other text: UTF-8 without NUL bytes, opened in the text editor.
    Text,
}

pub use apochromatic_image::ImageFormat;

/// Documents that are not PDF but have pages, or are given them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pages {
    PowerPoint,
    Word,
    Keynote,
    ApplePages,
    Epub,
    Mobi,
    FictionBook,
    Html,
    DjVu,
    PostScript,
    Dvi,
}

/// How a kind of file is named and recognized.
pub struct Naming {
    pub pages: Pages,
    /// A product or format name, which is the same in every language.
    pub name: &'static str,
    pub mime_types: &'static [&'static str],
    pub extensions: &'static [&'static str],
    /// What its files begin with. A file that begins otherwise is not one,
    /// whatever its extension.
    pub magic: &'static [&'static [u8]],
    /// Whether the first bytes are enough, without the extension.
    pub magic_is_proof: bool,
    /// Whether its files are text, in any encoding.
    pub text: bool,
}

const ZIP: &[&[u8]] = &[b"PK\x03\x04"];

/// For text, which begins with anything; see [`Naming::text`].
const ANY: &[&[u8]] = &[b""];

pub const PAGES: &[Naming] = &[
    Naming {
        pages: Pages::PowerPoint,
        name: "PowerPoint",
        mime_types: PRESENTATION_MIME_TYPES,
        // Presentations, slideshows and templates, with or without macros,
        // which are never run.
        extensions: PRESENTATION_EXTENSIONS,
        magic: ZIP,
        magic_is_proof: false,
        text: false,
    },
    Naming {
        pages: Pages::Word,
        name: "Word",
        mime_types: WORD_MIME_TYPES,
        // Documents and templates, with or without macros, which are never
        // run.
        extensions: WORD_EXTENSIONS,
        magic: ZIP,
        magic_is_proof: false,
        text: false,
    },
    Naming {
        pages: Pages::Keynote,
        name: "Keynote",
        mime_types: &[
            "application/vnd.apple.keynote",
            "application/x-iwork-keynote-sffkey",
        ],
        extensions: &["key"],
        magic: ZIP,
        magic_is_proof: false,
        text: false,
    },
    Naming {
        pages: Pages::ApplePages,
        name: "Pages",
        mime_types: &[
            "application/vnd.apple.pages",
            "application/x-iwork-pages-sffpages",
        ],
        extensions: &["pages"],
        magic: ZIP,
        magic_is_proof: false,
        text: false,
    },
    Naming {
        pages: Pages::Epub,
        name: "EPUB",
        mime_types: &["application/epub+zip"],
        extensions: &["epub"],
        magic: ZIP,
        magic_is_proof: false,
        text: false,
    },
    Naming {
        pages: Pages::Mobi,
        name: "Kindle",
        mime_types: &[
            "application/x-mobipocket-ebook",
            "application/vnd.amazon.mobi8-ebook",
        ],
        extensions: &["mobi", "azw", "azw3", "prc"],
        // Any name for the book comes first, so the reader looks further.
        magic: ANY,
        magic_is_proof: false,
        text: false,
    },
    Naming {
        pages: Pages::FictionBook,
        name: "FictionBook",
        mime_types: &["application/x-fictionbook+xml"],
        extensions: &["fb2"],
        magic: ANY,
        magic_is_proof: false,
        text: true,
    },
    Naming {
        pages: Pages::Html,
        name: "HTML",
        mime_types: &["text/html", "application/xhtml+xml"],
        extensions: &["html", "htm", "xhtml"],
        magic: ANY,
        magic_is_proof: false,
        text: true,
    },
    Naming {
        pages: Pages::DjVu,
        name: "DjVu",
        mime_types: &["image/vnd.djvu", "image/vnd.djvu+multipage", "image/x-djvu"],
        extensions: &["djvu", "djv"],
        magic: &[b"AT&TFORM"],
        magic_is_proof: true,
        text: false,
    },
    Naming {
        pages: Pages::PostScript,
        name: "PostScript",
        mime_types: &["application/postscript", "image/x-eps"],
        extensions: &["ps", "eps", "epsf"],
        magic: &[b"%!", b"\x04%!", b"\x1B%-12345X", b"\xC5\xD0\xD3\xC6"],
        magic_is_proof: false,
        text: false,
    },
    Naming {
        pages: Pages::Dvi,
        name: "DVI",
        mime_types: &["application/x-dvi"],
        extensions: &["dvi"],
        magic: &[b"\xF7\x02", b"\xF7\x03"],
        magic_is_proof: false,
        text: false,
    },
];

impl Pages {
    pub fn naming(self) -> &'static Naming {
        PAGES
            .iter()
            .find(|naming| naming.pages == self)
            .expect("every kind is in the table")
    }
}

/// Tables and workbooks, shown in the grid window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sheets {
    Csv,
    Tsv,
    Excel,
    Parquet,
    /// SPSS data, and the older portable form of it.
    Spss,
    SpssPortable,
    Stata,
    Numbers,
}

/// How a kind of sheet is named and recognized.
pub struct SheetNaming {
    pub sheets: Sheets,
    /// A product or format name, which is the same in every language.
    pub name: &'static str,
    pub mime_types: &'static [&'static str],
    pub extensions: &'static [&'static str],
    /// What its files begin with; none for text, which is the kind when it
    /// is named so and is text.
    pub magic: &'static [&'static [u8]],
}

/// The kinds of sheet.
pub const SHEETS: &[SheetNaming] = &[
    SheetNaming {
        sheets: Sheets::Csv,
        name: "CSV",
        mime_types: &["text/csv"],
        extensions: &["csv"],
        magic: &[],
    },
    SheetNaming {
        sheets: Sheets::Tsv,
        name: "TSV",
        mime_types: &["text/tab-separated-values"],
        extensions: &["tsv", "tab"],
        magic: &[],
    },
    SheetNaming {
        sheets: Sheets::Excel,
        name: "Excel",
        mime_types: EXCEL_MIME_TYPES,
        // Workbooks and templates, with or without macros, which are never
        // run.
        extensions: EXCEL_EXTENSIONS,
        magic: &[b"PK\x03\x04", b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1"],
    },
    SheetNaming {
        sheets: Sheets::Parquet,
        name: "Parquet",
        mime_types: &["application/vnd.apache.parquet"],
        extensions: &["parquet"],
        magic: &[b"PAR1"],
    },
    SheetNaming {
        sheets: Sheets::Spss,
        name: "SPSS",
        mime_types: &["application/x-spss-sav"],
        extensions: &["sav", "zsav"],
        magic: &[b"$FL2", b"$FL3"],
    },
    SheetNaming {
        sheets: Sheets::SpssPortable,
        name: "SPSS",
        mime_types: &["application/x-spss-por"],
        extensions: &["por"],
        magic: &[],
    },
    SheetNaming {
        sheets: Sheets::Stata,
        name: "Stata",
        mime_types: &["application/x-stata-dta"],
        extensions: &["dta"],
        // The older ones begin with their version, 104 to 115.
        magic: &[
            b"<stata_dta>",
            b"\x68",
            b"\x69",
            b"\x6A",
            b"\x6B",
            b"\x6C",
            b"\x6D",
            b"\x6E",
            b"\x6F",
            b"\x70",
            b"\x71",
            b"\x72",
            b"\x73",
        ],
    },
    SheetNaming {
        sheets: Sheets::Numbers,
        name: "Numbers",
        mime_types: &[
            "application/vnd.apple.numbers",
            "application/x-iwork-numbers-sffnumbers",
        ],
        extensions: &["numbers"],
        magic: ZIP,
    },
];

const EXCEL_MIME_TYPES: &[&str] = &[
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.template",
    "application/vnd.ms-excel.sheet.macroEnabled.12",
    "application/vnd.ms-excel.template.macroEnabled.12",
    "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
    "application/vnd.ms-excel",
];

const EXCEL_EXTENSIONS: &[&str] = &["xlsx", "xlsm", "xltx", "xltm", "xlsb", "xls"];

impl Sheets {
    pub fn naming(self) -> &'static SheetNaming {
        SHEETS
            .iter()
            .find(|naming| naming.sheets == self)
            .expect("every kind is in the table")
    }
}

fn sheets(header: &[u8], extension: Option<&str>) -> Option<Sheets> {
    let extension = extension?;
    SHEETS
        .iter()
        .find(|naming| {
            naming.extensions.contains(&extension)
                && if naming.sheets == Sheets::SpssPortable {
                    // It names itself in the letters of the computer that
                    // wrote it, which its reader makes out.
                    true
                } else if naming.magic.is_empty() {
                    header.is_empty() || is_text(header)
                } else {
                    naming.magic.iter().any(|magic| header.starts_with(magic))
                }
        })
        .map(|naming| naming.sheets)
}

/// The kind of a text document in markup other than Markdown.
fn markup(extension: &str) -> Option<FileKind> {
    MARKUP
        .iter()
        .find(|markup| markup.extensions.contains(&extension))
        .map(|markup| markup.kind)
}

fn pages(header: &[u8], extension: Option<&str>) -> Option<Pages> {
    if header.is_empty() {
        return None;
    }
    let wide = header.starts_with(b"\xff\xfe") || header.starts_with(b"\xfe\xff");
    let text = wide || !header.contains(&0);
    let book = header.get(60..68) == Some(b"BOOKMOBI");
    PAGES
        .iter()
        .find(|naming| {
            let named = extension.is_some_and(|ext| naming.extensions.contains(&ext));
            (!naming.text || text)
                && (naming.pages != Pages::Mobi || book)
                && naming.magic.iter().any(|magic| header.starts_with(magic))
                && (named || naming.magic_is_proof)
        })
        .map(|naming| naming.pages)
}

const RAW_EXTENSIONS: &[&str] = &[
    "3fr", "arw", "cr2", "cr3", "crw", "dcr", "dng", "erf", "iiq", "kdc", "mef", "mos", "mrw",
    "nef", "nrw", "orf", "pef", "raf", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

pub const PDF_MIME_TYPES: &[&str] = &["application/pdf"];

pub const IMAGE_MIME_TYPES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
    "image/heif",
    "image/heic",
    "image/bmp",
    "image/vnd.microsoft.icon",
    "image/x-icon",
    "image/tiff",
    "image/x-tga",
    "image/x-portable-anymap",
    "image/x-portable-bitmap",
    "image/x-portable-graymap",
    "image/x-portable-pixmap",
    "image/qoi",
    "image/vnd.radiance",
    "image/x-exr",
    "image/jp2",
    "image/jpx",
    "application/dicom",
    "image/jxl",
    "image/vnd.adobe.photoshop",
    "image/x-farbfeld",
    "application/vnd.comicbook+zip",
    "application/x-cbz",
    "text/vnd.mermaid",
    "image/x-dcraw",
    "image/x-adobe-dng",
    "image/x-canon-cr2",
    "image/x-canon-cr3",
    "image/x-canon-crw",
    "image/x-fuji-raf",
    "image/x-nikon-nef",
    "image/x-nikon-nrw",
    "image/x-olympus-orf",
    "image/x-panasonic-rw2",
    "image/x-pentax-pef",
    "image/x-sony-arw",
    "image/x-sony-sr2",
    "image/x-sony-srf",
    "image/x-samsung-srw",
    "image/x-sigma-x3f",
];

pub const SVG_MIME_TYPES: &[&str] = &["image/svg+xml", "image/svg+xml-compressed"];

pub const MARKDOWN_MIME_TYPES: &[&str] = &["text/markdown"];

/// How text in markup other than Markdown is named.
pub struct Markup {
    pub kind: FileKind,
    /// The same in every language.
    pub name: &'static str,
    pub mime_type: &'static str,
    pub extensions: &'static [&'static str],
}

/// Text documents in other markup, shown laid out as Markdown is, or as their source.
pub const MARKUP: &[Markup] = &[
    Markup {
        kind: FileKind::Rst,
        name: "reStructuredText",
        mime_type: "text/x-rst",
        extensions: &["rst", "rest"],
    },
    Markup {
        kind: FileKind::Asciidoc,
        name: "AsciiDoc",
        mime_type: "text/asciidoc",
        extensions: &["adoc", "asciidoc"],
    },
    Markup {
        kind: FileKind::Tex,
        name: "TeX",
        mime_type: "text/x-tex",
        extensions: &["tex", "ltx", "latex", "sty", "cls"],
    },
];

const PRESENTATION_MIME_TYPES: &[&str] = &[
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
    "application/vnd.openxmlformats-officedocument.presentationml.template",
    "application/vnd.ms-powerpoint.presentation.macroEnabled.12",
    "application/vnd.ms-powerpoint.slideshow.macroEnabled.12",
    "application/vnd.ms-powerpoint.template.macroEnabled.12",
];

const WORD_MIME_TYPES: &[&str] = &[
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.template",
    "application/vnd.ms-word.document.macroEnabled.12",
    "application/vnd.ms-word.template.macroEnabled.12",
];

const WORD_EXTENSIONS: &[&str] = &["docx", "docm", "dotx", "dotm"];

const PRESENTATION_EXTENSIONS: &[&str] = &["pptx", "pptm", "ppsx", "ppsm", "potx", "potm"];

/// Every MIME type Apochromatic opens, in the order listed in the desktop file.
pub fn supported_mime_types() -> impl Iterator<Item = &'static str> {
    [
        PDF_MIME_TYPES,
        IMAGE_MIME_TYPES,
        SVG_MIME_TYPES,
        MARKDOWN_MIME_TYPES,
    ]
    .into_iter()
    .chain(PAGES.iter().map(|naming| naming.mime_types))
    .chain(SHEETS.iter().map(|naming| naming.mime_types))
    .flatten()
    .copied()
    .chain(MARKUP.iter().map(|markup| markup.mime_type))
}

/// The MIME types the "make default" button claims. The kinds in
/// [`PAGES`] are left out: they are only shown, so the app is offered for
/// them (the desktop file) but never made their default. So are those in
/// other markup, which people have editors of their own for.
pub fn default_mime_types() -> impl Iterator<Item = &'static str> {
    supported_mime_types().filter(|mime| {
        !PAGES.iter().any(|kind| kind.mime_types.contains(mime))
            && !SHEETS.iter().any(|kind| kind.mime_types.contains(mime))
            && !MARKUP.iter().any(|markup| markup.mime_type == *mime)
    })
}

/// The extensions the "make default" button counts; see
/// [`default_mime_types`].
pub fn default_extensions() -> impl Iterator<Item = &'static str> {
    EXTENSIONS.iter().copied().filter(|extension| {
        !PAGES.iter().any(|kind| kind.extensions.contains(extension))
            && !SHEETS
                .iter()
                .any(|kind| kind.extensions.contains(extension))
            && markup(extension).is_none()
    })
}

pub const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd", "mkdn"];

/// Text files the Open dialog shows, where it filters by MIME type; any other text opens too.
pub const TEXT_MIME_TYPES: &[&str] = &["text/plain"];

/// Text files the Open dialog shows, where it filters by extension.
pub const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "text", "log", "conf", "cfg", "ini", "toml", "yaml", "yml", "json", "xml", "css", "js",
    "ts", "rs", "py", "rb", "go", "c", "h", "cpp", "hpp", "java", "kt", "swift", "sh", "bash",
    "zsh", "fish", "ps1", "bat", "sql", "lua", "org",
];

/// Every file extension Apochromatic opens, as the Windows installer registers
/// them and macOS maps them to content types.
pub const EXTENSIONS: &[&str] = &[
    "pdf", "png", "jpg", "jpeg", "jpe", "jfif", "gif", "webp", "avif", "heic", "heif", "bmp",
    "ico", "tif", "tiff", "tga", "pnm", "pbm", "pgm", "ppm", "qoi", "hdr", "exr", "jp2", "dcm",
    "dicom", "jxl", "psd", "ff", "cbz", "mmd", "mermaid", "svg", "svgz", "md", "markdown", "pptx",
    "pptm", "ppsx", "ppsm", "potx", "potm", "csv", "tsv", "tab", "xlsx", "xlsm", "xltx", "xltm",
    "xlsb", "xls", "parquet", "sav", "zsav", "por", "dta", "3fr", "arw", "cr2", "cr3", "crw",
    "dcr", "dng", "erf", "iiq", "kdc", "mef", "mos", "mrw", "nef", "nrw", "orf", "pef", "raf",
    "rw2", "rwl", "sr2", "srf", "srw", "x3f", "docx", "docm", "dotx", "dotm", "rst", "adoc",
    "asciidoc", "tex", "ltx", "key", "pages", "epub", "mobi", "azw", "azw3", "prc", "fb2", "html",
    "htm", "xhtml", "djvu", "djv", "ps", "eps", "epsf", "dvi", "numbers",
];

pub fn detect_path(path: &Path) -> io::Result<Option<FileKind>> {
    let mut header = Vec::with_capacity(SNIFF_LEN);
    File::open(path)?
        .take(SNIFF_LEN as u64)
        .read_to_end(&mut header)?;
    let extension = path.extension().and_then(|ext| ext.to_str());
    Ok(detect(&header, extension))
}

pub fn detect(header: &[u8], extension: Option<&str>) -> Option<FileKind> {
    let extension = extension.map(str::to_ascii_lowercase);
    let extension = extension.as_deref();
    let has_raw_extension = extension.is_some_and(|ext| RAW_EXTENSIONS.contains(&ext));

    if let Some(format) = sniff_image(header) {
        // Most camera RAW formats are TIFF containers, so trust the extension.
        if format == ImageFormat::Tiff && has_raw_extension {
            return Some(FileKind::Image(ImageFormat::Raw));
        }
        return Some(FileKind::Image(format));
    }
    if is_pdf(header) {
        return Some(FileKind::Pdf);
    }
    if is_svg(header) || (extension == Some("svgz") && header.starts_with(&[0x1f, 0x8b])) {
        return Some(FileKind::Svg);
    }

    if let Some(pages) = pages(header, extension) {
        return Some(FileKind::Pages(pages));
    }

    if let Some(sheets) = sheets(header, extension) {
        return Some(FileKind::Sheet(sheets));
    }

    match extension {
        Some("cbz") if header.starts_with(b"PK\x03\x04") => Some(FileKind::Comic),
        Some("mmd" | "mermaid") if is_text(header) => Some(FileKind::Mermaid),
        Some(ext) if MARKDOWN_EXTENSIONS.contains(&ext) => Some(FileKind::Markdown),
        Some("tga") => Some(FileKind::Image(ImageFormat::Tga)),
        Some(_) if has_raw_extension => Some(FileKind::Image(ImageFormat::Raw)),
        // An empty file is text, unless it is named as one of the others.
        _ if header.is_empty() && extension.and_then(markup).is_none() => {
            (!extension.is_some_and(|ext| EXTENSIONS.contains(&ext))).then_some(FileKind::Text)
        }
        _ if is_text(header) => extension.and_then(markup).or(Some(FileKind::Text)),
        _ => None,
    }
}

/// UTF-8 without NUL bytes, allowing a character cut off where the header ends.
fn is_text(header: &[u8]) -> bool {
    if header.contains(&0) {
        return false;
    }
    match std::str::from_utf8(header) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none() && header.len() == SNIFF_LEN,
    }
}

fn sniff_image(header: &[u8]) -> Option<ImageFormat> {
    use ImageFormat::*;
    let starts = |magic: &[u8]| header.starts_with(magic);

    // Part 10 allows an arbitrary preamble, including another image header.
    if header.get(128..132) == Some(b"DICM") {
        Some(Dicom)
    } else if starts(&[0xff, 0x0a]) || starts(b"\0\0\0\x0cJXL \r\n\x87\n") {
        Some(JpegXl)
    } else if starts(b"8BPS\0\x01") {
        Some(Psd)
    } else if starts(b"farbfeld") {
        Some(Farbfeld)
    } else if starts(b"\x89PNG\r\n\x1a\n") {
        Some(Png)
    } else if starts(&[0xff, 0xd8, 0xff]) {
        Some(Jpeg)
    } else if starts(b"GIF87a") || starts(b"GIF89a") {
        Some(Gif)
    } else if starts(b"RIFF") && header.get(8..12) == Some(b"WEBP") {
        Some(WebP)
    } else if let Some(brand) = iso_bmff_brand(header) {
        bmff_image_format(brand)
    } else if starts(b"FUJIFILMCCD-RAW") || starts(b"IIRO") || starts(b"IIRS") || starts(b"IIU\0") {
        Some(Raw)
    } else if starts(b"II*\0") || starts(b"MM\0*") || starts(b"II+\0") || starts(b"MM\0+") {
        Some(Tiff)
    } else if starts(b"BM") && header.len() >= 14 {
        Some(Bmp)
    } else if starts(&[0x00, 0x00, 0x01, 0x00])
        && header.get(4..6).is_some_and(|count| count != [0, 0])
    {
        Some(Ico)
    } else if starts(b"qoif") {
        Some(Qoi)
    } else if starts(b"#?RADIANCE") || starts(b"#?RGBE") {
        Some(Hdr)
    } else if starts(&[0x76, 0x2f, 0x31, 0x01]) {
        Some(OpenExr)
    } else if starts(&[
        0x00, 0x00, 0x00, 0x0c, b'j', b'P', b' ', b' ', 0x0d, 0x0a, 0x87, 0x0a,
    ]) || starts(&[0xff, 0x4f, 0xff, 0x51])
    {
        Some(Jpeg2000)
    } else if is_pnm(header) {
        Some(Pnm)
    } else {
        None
    }
}

/// Major brand of an ISO base media file (`....ftyp<brand>`).
fn iso_bmff_brand(header: &[u8]) -> Option<&[u8]> {
    (header.get(4..8)? == b"ftyp")
        .then(|| header.get(8..12))
        .flatten()
}

fn bmff_image_format(brand: &[u8]) -> Option<ImageFormat> {
    match brand {
        b"avif" | b"avis" => Some(ImageFormat::Avif),
        b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"hevm" | b"hevs" | b"mif1"
        | b"msf1" => Some(ImageFormat::Heif),
        b"crx " => Some(ImageFormat::Raw),
        _ => None,
    }
}

fn is_pnm(header: &[u8]) -> bool {
    matches!(header, [b'P', b'1'..=b'7', next, ..] if next.is_ascii_whitespace())
}

/// PDF readers accept up to 1024 bytes of junk before the header.
fn is_pdf(header: &[u8]) -> bool {
    let window = &header[..header.len().min(1024 + 5)];
    window.windows(5).any(|candidate| candidate == b"%PDF-")
}

/// Looks for an `<svg` root element, skipping the XML declaration,
/// doctype, comments and whitespace.
fn is_svg(header: &[u8]) -> bool {
    let mut rest = header.strip_prefix(b"\xef\xbb\xbf").unwrap_or(header);
    loop {
        rest = rest.trim_ascii_start();
        if rest.starts_with(b"<svg") {
            return rest
                .get(4)
                .is_none_or(|next| next.is_ascii_whitespace() || *next == b'>');
        }
        let closing: &[u8] = if rest.starts_with(b"<!--") {
            b"-->"
        } else if rest.starts_with(b"<?") {
            b"?>"
        } else if rest.starts_with(b"<!") {
            b">"
        } else {
            return false;
        };
        match rest
            .windows(closing.len())
            .position(|window| window == closing)
        {
            Some(end) => rest = &rest[end + closing.len()..],
            None => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use FileKind::*;
    use ImageFormat::*;

    #[test]
    fn detects_by_magic_regardless_of_extension() {
        let cases: &[(&[u8], FileKind)] = &[
            (b"%PDF-1.7\n", Pdf),
            (&[0xff, 0x0a], Image(JpegXl)),
            (b"\0\0\0\x0cJXL \r\n\x87\n", Image(JpegXl)),
            (b"8BPS\x00\x01", Image(Psd)),
            (b"farbfeld", Image(Farbfeld)),
            (b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", Image(Png)),
            (&[0xff, 0xd8, 0xff, 0xe0], Image(Jpeg)),
            (b"GIF89a", Image(Gif)),
            (b"RIFF\x10\0\0\0WEBPVP8 ", Image(WebP)),
            (b"\0\0\0\x1cftypavif\0\0\0\0", Image(Avif)),
            (b"\0\0\0\x18ftypheic\0\0\0\0", Image(Heif)),
            (b"\0\0\0\x18ftypcrx \0\0\0\x01", Image(Raw)),
            (b"II*\0\x08\0\0\0", Image(Tiff)),
            (b"MM\0*\0\0\0\x08", Image(Tiff)),
            (b"BM\x36\0\0\0\0\0\0\0\x36\0\0\0", Image(Bmp)),
            (&[0, 0, 1, 0, 1, 0, 16, 16], Image(Ico)),
            (b"qoif\0\0\0\x01", Image(Qoi)),
            (b"#?RADIANCE\n", Image(Hdr)),
            (&[0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0], Image(OpenExr)),
            (
                &[
                    0, 0, 0, 0x0c, b'j', b'P', b' ', b' ', 0x0d, 0x0a, 0x87, 0x0a,
                ],
                Image(Jpeg2000),
            ),
            (b"P6\n4 4\n255\n", Image(Pnm)),
            (b"FUJIFILMCCD-RAW 0201", Image(Raw)),
            (b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>", Svg),
        ];
        for (header, expected) in cases {
            assert_eq!(detect(header, Some("bin")), Some(*expected), "{header:?}");
        }
    }

    #[test]
    fn dicom_preamble_and_extensionless_files() {
        let mut header = vec![0; 128];
        header.extend_from_slice(b"DICM");
        assert_eq!(detect(&header, None), Some(Image(Dicom)));
        assert_eq!(detect(&header[..131], Some("dcm")), None);
        assert_eq!(detect(b"hello", Some("dicom")), Some(Text));
    }

    #[test]
    fn pdf_header_after_leading_junk() {
        let mut header = vec![b' '; 500];
        header.extend_from_slice(b"%PDF-1.4");
        assert_eq!(detect(&header, None), Some(Pdf));
        // Too far in for a PDF, it is only text.
        let mut too_far = vec![b' '; 1100];
        too_far.extend_from_slice(b"%PDF-1.4");
        assert_eq!(detect(&too_far, None), Some(Text));
    }

    #[test]
    fn tiff_based_raw_needs_raw_extension() {
        assert_eq!(detect(b"II*\0\x08\0\0\0", Some("NEF")), Some(Image(Raw)));
        assert_eq!(detect(b"II*\0\x08\0\0\0", Some("tif")), Some(Image(Tiff)));
    }

    #[test]
    fn svg_with_prolog() {
        let svg = b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<!-- drawn by hand -->\n\
<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x\">\n<svg width=\"10\">";
        assert_eq!(detect(svg, None), Some(Svg));
        // Other XML is only text, whatever its name.
        assert_eq!(
            detect(b"<?xml version=\"1.0\"?><html>", Some("svg")),
            Some(Text)
        );
        assert_eq!(detect(b"<svgfoo>", None), Some(Text));
        assert_eq!(detect(&[0x1f, 0x8b, 8, 0], Some("svgz")), Some(Svg));
    }

    #[test]
    fn extension_only_formats() {
        assert_eq!(detect(b"graph LR\nA-->B", Some("MMD")), Some(Mermaid));
        assert_eq!(detect(b"flowchart TB", Some("mermaid")), Some(Mermaid));
        assert_eq!(detect(b"PK\x03\x04\0", Some("CBZ")), Some(Comic));
        assert_eq!(detect(b"PK\x03\x04\0", Some("zip")), None);
        for extension in PRESENTATION_EXTENSIONS {
            let shouted = extension.to_uppercase();
            assert_eq!(
                detect(b"PK\x03\x04\0", Some(&shouted)),
                Some(FileKind::Pages(super::Pages::PowerPoint))
            );
        }
        for extension in WORD_EXTENSIONS {
            assert_eq!(
                detect(b"PK\x03\x04\0", Some(extension)),
                Some(FileKind::Pages(super::Pages::Word))
            );
        }
        assert_eq!(detect(b"not a zip", Some("docx")), Some(Text));
        let mut book = vec![b'a'; 60];
        book.extend(b"BOOKMOBI");
        for (header, extension, pages) in [
            (&b"PK\x03\x04\0"[..], "epub", super::Pages::Epub),
            (&book, "azw3", super::Pages::Mobi),
            (b"<?xml version=\"1.0\"?>", "fb2", super::Pages::FictionBook),
            (b"caf\xe9", "htm", super::Pages::Html),
            (b"\xff\xfe<\0", "HTML", super::Pages::Html),
        ] {
            assert_eq!(
                detect(header, Some(extension)),
                Some(FileKind::Pages(pages))
            );
        }
        assert_eq!(detect(b"GIF89a", Some("html")), Some(Image(Gif)));
        assert_eq!(detect(b"\0\x01\x02", Some("html")), None);
        assert_eq!(detect(b"\0\x01\x02", Some("mobi")), None);
        // Only a ZIP is a deck, whatever it is named.
        assert_eq!(detect(b"%PDF-1.7", Some("pptx")), Some(Pdf));
        assert_eq!(detect(b"not a deck", Some("pptx")), Some(Text));
        assert_eq!(detect(&[0xd0, 0xcf, 0x11, 0xe0], Some("ppt")), None);
        assert_eq!(detect(b"", Some("pptx")), None);
        assert_eq!(detect(b"8BPS\0\x02", Some("psb")), None);
        assert_eq!(detect(b"# Title\n", Some("md")), Some(Markdown));
        assert_eq!(detect(b"# Title\n", Some("MARKDOWN")), Some(Markdown));
        assert_eq!(detect(b"Title\n=====\n", Some("rst")), Some(Rst));
        assert_eq!(detect(b"= Title\n", Some("ADOC")), Some(Asciidoc));
        assert_eq!(detect(b"\\part{One}", Some("tex")), Some(Tex));
        assert_eq!(detect(&[0, 0xff], Some("tex")), None);
        assert_eq!(detect(&[0, 0, 2, 0], Some("tga")), Some(Image(Tga)));
    }

    #[test]
    fn sheets_are_named_by_extension_and_content() {
        for naming in SHEETS {
            for extension in naming.extensions {
                let shouted = extension.to_uppercase();
                let header: &[u8] = if naming.magic.is_empty() {
                    b"a,b\n1,2\n"
                } else {
                    naming.magic[0]
                };
                assert_eq!(
                    detect(header, Some(&shouted)),
                    Some(Sheet(naming.sheets)),
                    "{extension}"
                );
            }
        }
        assert_eq!(detect(b"", Some("csv")), Some(Sheet(Sheets::Csv)));
        assert_eq!(detect(b"a\tb\n", Some("tab")), Some(Sheet(Sheets::Tsv)));
        // Only a ZIP is a workbook, and only text is a table.
        assert_eq!(detect(b"not a workbook", Some("xlsx")), Some(Text));
        assert_eq!(detect(b"\0\x01\x02", Some("csv")), None);
        // They are shown, never made the default.
        assert!(default_extensions().all(|extension| !["csv", "xlsx"].contains(&extension)));
        assert!(default_mime_types().all(|mime| mime != "text/csv"));
    }

    #[test]
    fn other_text_opens_as_text() {
        assert_eq!(detect(b"# Title\n", Some("txt")), Some(Text));
        assert_eq!(
            detect(
                "fn main() {}\n// \u{5e9}\u{5dc}\u{5d5}\u{5dd}".as_bytes(),
                Some("rs")
            ),
            Some(Text)
        );
        assert_eq!(detect(b"[section]\nkey = 1\n", None), Some(Text));
        assert_eq!(detect(b"", None), Some(Text));
        assert_eq!(detect(b"", Some("conf")), Some(Text));
        // Empty files named as pictures or documents are not text.
        assert_eq!(detect(b"", Some("png")), None);
        assert_eq!(detect(b"text\0with a NUL", None), None);
        assert_eq!(detect(&[0xff, 0xfe, b'a', 0], None), None);
        assert_eq!(detect(b"caf\xe9", None), None);
        // A character cut off by the end of the header still counts.
        let mut cut = vec![b'a'; SNIFF_LEN - 1];
        cut.push(0xd7);
        assert_eq!(detect(&cut, None), Some(Text));
        assert_eq!(detect(&cut[SNIFF_LEN - 8..], None), None);
    }

    #[test]
    fn desktop_file_lists_every_supported_mime_type() {
        let desktop = include_str!("../../../data/io.github.ajhcs.Apochromatic.desktop");
        let listed = desktop
            .lines()
            .find_map(|line| line.strip_prefix("MimeType="))
            .expect("MimeType line");
        let listed: Vec<&str> = listed.split(';').filter(|mime| !mime.is_empty()).collect();
        let supported: Vec<&str> = supported_mime_types().collect();
        assert_eq!(listed, supported);
    }

    #[test]
    fn windows_installer_lists_every_extension() {
        let wxs = include_str!("../../../packaging/windows/apochromatic.wxs");
        let listed = wxs
            .lines()
            .find_map(|line| line.trim().strip_prefix("<?define Extensions = "))
            .and_then(|rest| rest.strip_suffix(" ?>"))
            .expect("Extensions line");
        let listed: Vec<&str> = listed.split(';').collect();
        assert_eq!(listed, EXTENSIONS);
    }

    #[test]
    fn every_page_kind_is_named_once_and_listed() {
        for naming in PAGES {
            assert_eq!(naming.pages.naming().name, naming.name);
            for extension in naming.extensions {
                assert!(EXTENSIONS.contains(extension), "{extension} is not listed");
                assert!(
                    !TEXT_EXTENSIONS.contains(extension),
                    "{extension} is also text"
                );
            }
        }
    }

    #[test]
    fn make_default_leaves_decks_alone() {
        assert!(default_mime_types().all(|mime| !mime.contains("presentation")));
        assert!(default_mime_types().any(|mime| mime == "application/pdf"));
        assert!(default_extensions().all(|ext| ext != "pptx" && ext != "tex"));
        assert!(default_extensions().any(|ext| ext == "pdf"));
    }

    #[test]
    fn short_or_truncated_headers_do_not_panic() {
        for len in 0..16 {
            let header = &b"\0\0\0\x1cftypavif\0\0\0\0"[..len];
            let _ = detect(header, Some("avif"));
            let _ = detect(&b"<!-- unterminated"[..len.min(17)], None);
        }
    }
}
