//! Pictures a DVI file names, from its own folder: pages of PDF files, and
//! EPS files. They stay drawings, so they are as sharp as the text.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use apochromatic_office::pdf::{Pdf, Picture};
use mupdf::pdf::{PdfDocument, PdfObject, PdfPage, PdfWriteOptions};
use mupdf::{Buffer, Error};

const MAX_FILE: u64 = 256 << 20;
const MAX_FILES: usize = 1_000;
const MAX_CONTENT: usize = 64 << 20;

/// A page of a PDF, read once however often it is placed.
#[derive(Clone)]
pub(super) struct Source {
    pdf: Arc<Vec<u8>>,
    page: i32,
    key: String,
    pub size: (f32, f32),
}

pub(super) struct Pictures {
    folder: Option<PathBuf>,
    /// By name and page, with those that could not be read.
    found: RefCell<HashMap<(String, usize), Option<Source>>>,
}

impl Pictures {
    pub(super) fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            found: RefCell::default(),
        }
    }

    pub(super) fn find(&self, name: &str, page: usize) -> Option<Source> {
        let key = (name.to_owned(), page);
        let mut found = self.found.borrow_mut();
        if let Some(known) = found.get(&key) {
            return known.clone();
        }
        if found.len() >= MAX_FILES {
            return None;
        }
        let source = self.load(name, page);
        found.insert(key, source.clone());
        source
    }

    fn load(&self, name: &str, page: usize) -> Option<Source> {
        let path = self.path(name)?;
        if std::fs::metadata(&path).ok()?.len() > MAX_FILE {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        let (pdf, page) = if bytes.starts_with(b"%PDF") {
            (bytes, i32::try_from(page).ok()?)
        } else {
            (crate::postscript::picture(&bytes)?, 0)
        };
        let document = PdfDocument::from_bytes(&pdf).ok()?;
        let bounds = document.load_page(page).ok()?.bounds().ok()?;
        Some(Source {
            pdf: Arc::new(pdf),
            page,
            key: format!("{name}:{page}"),
            size: (bounds.width(), bounds.height()),
        })
    }

    /// A file in the folder of the document or below it, and nowhere else.
    fn path(&self, name: &str) -> Option<PathBuf> {
        let folder = std::fs::canonicalize(self.folder.as_ref()?).ok()?;
        let name = Path::new(name);
        let inside = name
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
        if !inside {
            return None;
        }
        ["", ".eps", ".pdf"].iter().find_map(|extension| {
            let mut file = folder.join(name).into_os_string();
            file.push(extension);
            // A link may lead elsewhere.
            let path = std::fs::canonicalize(file).ok()?;
            (path.starts_with(&folder) && path.is_file()).then_some(path)
        })
    }
}

/// Holds the place of a picture on a page until `insert`.
pub(super) fn stand_in(pdf: &mut Pdf, source: &Source) -> Option<Picture> {
    let mut dot = Vec::new();
    image::DynamicImage::new_luma8(1, 1)
        .write_to(
            &mut std::io::Cursor::new(&mut dot),
            image::ImageFormat::Jpeg,
        )
        .ok()?;
    pdf.picture(&source.key, &dot)
}

/// Puts the pictures where their names stand on the pages of `pdf`.
pub(super) fn insert(
    pdf: &[u8],
    placed: &BTreeMap<String, Source>,
    compress: bool,
) -> Result<Vec<u8>, Error> {
    let mut document = PdfDocument::from_bytes(pdf)?;
    let mut forms = Vec::new();
    for (name, source) in placed {
        // The place of one that cannot be read stays empty.
        let form = match form(&mut document, source) {
            Ok(form) => form,
            Err(_) => document.new_null(),
        };
        forms.push((name.as_str(), form));
    }
    for index in 0..document.page_count()? {
        let page = PdfPage::try_from(document.load_page(index)?)?;
        let Some(resources) = page.object().get_dict("Resources")? else {
            continue;
        };
        let Some(mut named) = resources.get_dict("XObject")? else {
            continue;
        };
        for (name, form) in &forms {
            if named.get_dict(*name)?.is_some() {
                named.dict_put(*name, form.try_clone()?)?;
            }
        }
    }
    let mut options = PdfWriteOptions::default();
    if compress {
        options.set_garbage_level(2).set_compress(true);
    }
    let mut bytes = Vec::new();
    document.write_to_with_options(&mut bytes, options)?;
    Ok(bytes)
}

/// The page as a drawing one by one in size, as pictures are.
fn form(document: &mut PdfDocument, source: &Source) -> Result<PdfObject, Error> {
    let from = PdfDocument::from_bytes(&source.pdf)?;
    let page = PdfPage::try_from(from.load_page(source.page)?)?;
    let object = page.object();
    let mut content = Vec::new();
    if let Some(contents) = object.get_dict("Contents")? {
        if contents.is_array()? {
            for index in 0..contents.len()? as i32 {
                if content.len() > MAX_CONTENT {
                    break;
                }
                if let Some(part) = contents.get_array(index)? {
                    content.extend_from_slice(&part.read_stream()?);
                    content.push(b'\n');
                }
            }
        } else {
            content = contents.read_stream()?;
        }
    }
    // Takes the page, upright and from its top left, to the unit square,
    // from its lower left.
    let bounds = page.bounds()?;
    let (width, height) = (bounds.width().max(0.001), bounds.height().max(0.001));
    let mut matrix = object.page_ctm()?;
    matrix.concat(mupdf::Matrix::new(
        1.0 / width,
        0.0,
        0.0,
        -1.0 / height,
        -bounds.x0 / width,
        1.0 + bounds.y0 / height,
    ));
    let bounds = page.crop_box()?;
    let mut form = document.new_object_from_str(&format!(
        "<< /Type /XObject /Subtype /Form /BBox [{} {} {} {}] /Matrix [{} {} {} {} {} {}] >>",
        bounds.x0,
        bounds.y0,
        bounds.x1,
        bounds.y1,
        matrix.a,
        matrix.b,
        matrix.c,
        matrix.d,
        matrix.e,
        matrix.f
    ))?;
    if let Some(resources) = object.get_dict_inheritable("Resources")? {
        form.dict_put("Resources", document.graft_object(&resources)?)?;
    }
    document.add_stream(&Buffer::from_bytes(&content)?, Some(&form), false)
}
