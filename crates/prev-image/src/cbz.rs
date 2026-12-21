//! Read individual comic pages from a ZIP directory. No temporary extraction.

use std::cmp::Ordering;
use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use zip::ZipArchive;

use crate::decode::{DecodeError, Frame, Result, to_frame};

const MAX_ENTRIES: usize = 4096;
const MAX_DIRECTORY_BYTES: u32 = 4 * 1024 * 1024;
const MAX_PAGE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_PIXELS: u64 = 24 * 1024 * 1024;

fn invalid(reason: &str) -> DecodeError {
    DecodeError::Invalid(reason.into())
}

fn io(error: std::io::Error) -> DecodeError {
    DecodeError::Io(error.to_string())
}

/// The archive directory is read once. Share this handle across the image
/// sidebar and viewer. Each call to `decode_page` returns one still frame.
pub struct Comic {
    archive: Mutex<ZipArchive<BufReader<File>>>,
    pages: Vec<(String, usize)>,
}

impl std::fmt::Debug for Comic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Comic").field("pages", &self.len()).finish()
    }
}

impl Comic {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).map_err(io)?;
        let count = check_directory(&mut file)?;
        let archive = ZipArchive::new(BufReader::new(file))
            .map_err(|_| invalid("cannot read CBZ directory"))?;
        if archive.len() != count || archive.has_duplicate_names() {
            return Err(invalid("inconsistent or duplicate CBZ entries"));
        }
        let mut pages = Vec::new();
        for index in 0..count {
            // Consult just the central directory. Opening the local header for
            // every page would cause one seek per image before the first draw.
            let entry = archive
                .by_index_data(index)
                .map_err(|_| invalid("invalid CBZ entry"))?;
            if !entry.is_file() || entry.name_raw().len() > 1024 {
                continue;
            }
            let Ok(name) = entry.name() else { continue };
            if is_page(&name) {
                pages.push((name.into_owned(), index));
            }
        }
        if pages.is_empty() {
            return Err(invalid("no supported image pages in CBZ"));
        }
        pages.sort_unstable_by(|a, b| natural(&a.0, &b.0).then(a.1.cmp(&b.1)));
        Ok(Self {
            archive: Mutex::new(archive),
            pages,
        })
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    /// For display only. This string is a ZIP member name, never a disk path.
    pub fn page_name(&self, index: usize) -> Option<&str> {
        self.pages.get(index).map(|(name, _)| name.as_str())
    }

    pub fn decode_page(&self, index: usize) -> Result<Frame> {
        let (_, entry) = self
            .pages
            .get(index)
            .ok_or_else(|| invalid("unknown CBZ page"))?;
        let bytes = {
            let mut archive = self
                .archive
                .lock()
                .map_err(|_| invalid("cannot access CBZ"))?;
            let page = archive
                .by_index(*entry)
                .map_err(|_| invalid("unsupported, encrypted or invalid CBZ member"))?;
            let size = page.size();
            if size > MAX_PAGE_BYTES || page.compressed_size() > MAX_PAGE_BYTES {
                return Err(invalid("CBZ member is too large"));
            }
            // Bound the actual decompressed stream even when the header lies.
            let mut bytes = Vec::with_capacity(size as usize + 1);
            page.take(size + 1).read_to_end(&mut bytes).map_err(io)?;
            if bytes.len() as u64 != size {
                return Err(invalid("CBZ member size mismatch"));
            }
            bytes
        };
        // Release the file lock before spending CPU time on image decoding.
        decode_still(&bytes)
    }
}

// The ZIP reader allocates its index during construction. Check classic ZIP's
// end record first so an enormous directory can't allocate before our cap.
fn check_directory(file: &mut File) -> Result<usize> {
    const END: usize = 22;
    let len = file.metadata().map_err(io)?.len();
    let n = len.min((END + u16::MAX as usize) as u64);
    let mut tail = vec![0; n as usize];
    file.seek(SeekFrom::End(-(n as i64))).map_err(io)?;
    file.read_exact(&mut tail).map_err(io)?;
    let offset = tail
        .windows(END)
        .rposition(|record| record.starts_with(b"PK\x05\x06"))
        .ok_or_else(|| invalid("missing CBZ directory"))?;
    let end = &tail[offset..];
    let entries = u16::from_le_bytes([end[10], end[11]]) as usize;
    let size = u32::from_le_bytes(end[12..16].try_into().unwrap());
    let start = u32::from_le_bytes(end[16..20].try_into().unwrap());
    let comment = u16::from_le_bytes([end[20], end[21]]) as usize;
    if entries > MAX_ENTRIES
        || size > MAX_DIRECTORY_BYTES
        || u64::from(start) + u64::from(size) != len - n + offset as u64
        || END + comment != end.len()
    {
        return Err(invalid("unsupported or oversized CBZ directory"));
    }
    Ok(entries)
}

fn is_page(name: &str) -> bool {
    if name.contains([':', '\0'])
        || name.split(['/', '\\']).any(|part| {
            part.is_empty()
                || (part.starts_with('.') && part != ".")
                || part.eq_ignore_ascii_case("__MACOSX")
        })
    {
        return false;
    }
    matches!(ImageFormat::from_path(name), Ok(format) if supported(format))
}

fn supported(format: ImageFormat) -> bool {
    matches!(
        format,
        ImageFormat::Jpeg
            | ImageFormat::Png
            | ImageFormat::WebP
            | ImageFormat::Gif
            | ImageFormat::Bmp
    )
}

fn decode_still(bytes: &[u8]) -> Result<Frame> {
    let format = image::guess_format(bytes)?;
    if !supported(format) {
        return Err(invalid("unsupported CBZ page image"));
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    if !(1..=MAX_PIXELS).contains(&(u64::from(w) * u64::from(h)))
        || decoder.total_bytes() > MAX_PIXELS * 4
    {
        return Err(invalid("CBZ image is too large"));
    }
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(to_frame(image))
}

// Compare digit runs by value without parsing integers or allocating sort keys.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.as_bytes(), b.as_bytes());
    while let (Some(&x), Some(&y)) = (left.first(), right.first()) {
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (m, n) = (digit_run(&mut left), digit_run(&mut right));
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            left = &left[1..];
            right = &right[1..];
            x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len()).then_with(|| a.cmp(b))
}

fn digit_run<'a>(bytes: &mut &'a [u8]) -> &'a [u8] {
    let n = bytes.iter().take_while(|c| c.is_ascii_digit()).count();
    let (digits, rest) = bytes.split_at(n);
    *bytes = rest;
    &digits[digits.iter().take_while(|&&c| c == b'0').count()..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    fn comic(files: &[(&str, &[u8])]) -> NamedTempFile {
        let mut file = NamedTempFile::new().unwrap();
        let mut writer = ZipWriter::new(file.as_file_mut());
        for (i, &(name, bytes)) in files.iter().enumerate() {
            let compression = if i % 2 == 0 {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
            writer
                .start_file(
                    name,
                    SimpleFileOptions::default().compression_method(compression),
                )
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
        file
    }

    #[test]
    fn lists_pages_without_decoding_and_seeks_on_demand() {
        let mut png = Cursor::new(Vec::new());
        let image = image::RgbaImage::from_pixel(2, 3, image::Rgba([7, 8, 9, 255]));
        image.write_to(&mut png, ImageFormat::Png).unwrap();
        let bytes = png.into_inner();
        let file = comic(&[
            ("Chapter 2/10.png", &bytes),
            ("chapter 2/02.PNG", &bytes),
            ("Chapter 11/01.jpg", b"broken image"),
            ("ComicInfo.xml", b""),
            ("__MACOSX/cover.jpg", b""),
            ("chapter 2/._02.PNG", b""),
            ("book.zip", b""),
        ]);
        let book = Comic::open(file.path()).unwrap();
        assert_eq!(book.len(), 3);
        assert_eq!(book.page_name(0), Some("chapter 2/02.PNG"));
        assert_eq!(book.page_name(1), Some("Chapter 2/10.png"));
        assert_eq!(book.page_name(2), Some("Chapter 11/01.jpg"));
        assert_eq!(book.page_name(3), None);
        assert!(book.decode_page(2).is_err());
        assert!(book.decode_page(3).is_err());
        for index in [1, 0, 1] {
            let page = book.decode_page(index).unwrap();
            assert_eq!((page.width, page.height), (2, 3));
            assert_eq!(&page.pixels, image.as_raw());
        }
    }

    #[test]
    fn excludes_non_pages_and_honors_directory_limit() {
        for name in [
            "../x.jpg",
            "/a.png",
            "c:\\x.png",
            "dir/../x.gif",
            "file.svg",
        ] {
            assert!(!is_page(name));
        }
        let mut file = comic(&[("info.xml", b"")]);
        assert!(Comic::open(file.path()).is_err());
        let end = file.as_file_mut();
        end.seek(SeekFrom::End(-12)).unwrap();
        end.write_all(&((MAX_ENTRIES + 1) as u16).to_le_bytes())
            .unwrap();
        assert!(check_directory(end).is_err());
    }

    #[test]
    fn rejects_large_surfaces_before_reading_pixel_data() {
        let mut gif = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut gif, ImageFormat::Gif)
            .unwrap();
        let mut bytes = gif.into_inner();
        assert!(decode_still(&bytes).is_ok());
        // Enlarge the logical screen to 6000 × 6000 without changing the frame.
        bytes[6..10].copy_from_slice(&[0x70, 0x17, 0x70, 0x17]);
        assert!(decode_still(&bytes).is_err());
    }
}
