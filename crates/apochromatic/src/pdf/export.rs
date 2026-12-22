//! Exporting pages as images, and the choices the export dialog offers.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::i18n::Describe;
use apochromatic_image::decode::Frame;
use apochromatic_image::encode::{self, SaveFormat};
use apochromatic_pdf::engine::{Bitmap, PageDisplay, page_pixels};
use apochromatic_pdf::geometry::PixelRect;

/// What the export dialog writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pdf,
    Png,
    Jpeg,
    Tiff,
    WebP,
    OpenExr,
}

impl Format {
    pub const ALL: [Format; 6] = [
        Format::Pdf,
        Format::Png,
        Format::Jpeg,
        Format::Tiff,
        Format::WebP,
        Format::OpenExr,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Format::Pdf => "PDF",
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Tiff => "TIFF",
            Format::WebP => "WebP",
            Format::OpenExr => "OpenEXR",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Pdf => "pdf",
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Tiff => "tiff",
            Format::WebP => "webp",
            Format::OpenExr => "exr",
        }
    }

    /// Whether every page goes into one file.
    pub fn is_multipage(self) -> bool {
        matches!(self, Format::Pdf | Format::Tiff)
    }

    fn save_format(self, quality: u8) -> SaveFormat {
        match self {
            Format::Jpeg => SaveFormat::Jpeg { quality },
            Format::WebP => SaveFormat::WebP,
            Format::OpenExr => SaveFormat::OpenExr,
            Format::Tiff => SaveFormat::Tiff,
            Format::Pdf | Format::Png => SaveFormat::Png,
        }
    }
}

pub const RESOLUTIONS: [f32; 4] = [72.0, 150.0, 300.0, 600.0];
/// JPEG quality choices as (label, quality).
pub fn qualities() -> [(String, u8); 4] {
    [
        (crate::fl!("pages-export-quality-low"), 50),
        (crate::fl!("pages-export-quality-medium"), 75),
        (crate::fl!("pages-export-quality-high"), 92),
        (crate::fl!("pages-export-quality-best"), 98),
    ]
}

/// The file for page `index` of `count` when each page gets its own:
/// "name.png" becomes "name-3.png".
pub fn page_path(target: &Path, index: usize, count: usize) -> PathBuf {
    if count <= 1 {
        return target.to_owned();
    }
    let stem = target
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let digits = count.to_string().len();
    let name = match target.extension() {
        Some(extension) => format!(
            "{stem}-{:0digits$}.{}",
            index + 1,
            extension.to_string_lossy()
        ),
        None => format!("{stem}-{:0digits$}", index + 1),
    };
    target.with_file_name(name)
}

fn render(display: &Arc<dyn PageDisplay>, dpi: f32) -> Result<Bitmap, String> {
    let scale = dpi / 72.0;
    let (width, height) = page_pixels(display.size(), scale);
    display
        .render(
            scale,
            PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
        )
        .map_err(|error| error.describe())
}

fn rgb(bitmap: &Bitmap) -> Vec<u8> {
    let (pixels, _) = bitmap.pixels.as_chunks::<4>();
    pixels
        .iter()
        .flat_map(|[red, green, blue, _]| [*red, *green, *blue])
        .collect()
}

/// Bytes of rendered pages that may be in flight at once. A page at 600
/// dpi is over 100 MB, so what counts is pixels, not pages; one page is
/// always allowed, however large.
const PIXEL_BUDGET: u64 = 256 << 20;

/// How many pages are rendered at once: a core is left for the window.
fn export_workers(pages: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |count| count.get());
    cores.saturating_sub(1).clamp(1, pages.max(1))
}

/// Bytes the bitmap of each page takes at `dpi`.
fn bitmap_costs(pages: &[Arc<dyn PageDisplay>], dpi: f32) -> Vec<u64> {
    pages
        .iter()
        .map(|display| {
            let (width, height) = page_pixels(display.size(), dpi / 72.0);
            (u64::from(width) * u64::from(height)).saturating_mul(4)
        })
        .collect()
}

/// Hands out pages to render in order, as long as the bitmaps in flight
/// fit the budget. In order, so the page that is wanted first is never
/// kept waiting by pages after it.
struct Admission {
    costs: Vec<u64>,
    limit: u64,
    state: std::sync::Mutex<Admitted>,
    changed: std::sync::Condvar,
}

struct Admitted {
    next: usize,
    used: u64,
    stopped: bool,
}

impl Admission {
    fn new(costs: Vec<u64>, limit: u64) -> Self {
        Self {
            costs,
            limit,
            state: std::sync::Mutex::new(Admitted {
                next: 0,
                used: 0,
                stopped: false,
            }),
            changed: std::sync::Condvar::new(),
        }
    }

    /// The next page, once there is room for it; `None` when none are left
    /// or the export was stopped.
    fn claim(&self) -> Option<usize> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        loop {
            if state.stopped || state.next >= self.costs.len() {
                return None;
            }
            let cost = self.costs[state.next];
            if state.used == 0 || state.used.saturating_add(cost) <= self.limit {
                state.used = state.used.saturating_add(cost);
                state.next += 1;
                return Some(state.next - 1);
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(|poison| poison.into_inner());
        }
    }

    /// The page's bitmap is gone.
    fn release(&self, page: usize) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        state.used = state.used.saturating_sub(self.costs[page]);
        self.changed.notify_all();
    }

    fn stop(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        state.stopped = true;
        self.changed.notify_all();
    }
}

/// Runs `work`, turning a panic in it into an export error: a page that
/// cannot be drawn must stop the export, not leave the others waiting.
fn caught<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(crate::fl!("pages-export-stopped")))
}

/// Runs `job` on every page with `workers` threads, results in page order.
/// After a failure no page is started; the failure of the lowest page is
/// the one returned.
fn run_pages<T: Send>(
    admission: &Admission,
    workers: usize,
    job: impl Fn(usize) -> Result<T, String> + Sync,
) -> Result<Vec<T>, String> {
    let results = std::sync::Mutex::new(
        std::iter::repeat_with(|| None)
            .take(admission.costs.len())
            .collect::<Vec<Option<Result<T, String>>>>(),
    );
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(page) = admission.claim() {
                    let result = caught(|| job(page));
                    admission.release(page);
                    if result.is_err() {
                        admission.stop();
                    }
                    results.lock().unwrap_or_else(|poison| poison.into_inner())[page] =
                        Some(result);
                }
            });
        }
    });
    let results = results
        .into_inner()
        .unwrap_or_else(|poison| poison.into_inner());
    // Pages are started in order, so those never started come last.
    results.into_iter().map_while(|result| result).collect()
}

/// One TIFF with a page per image, LZW compressed. Pages are rendered
/// ahead on other threads, within the budget, and written in order.
fn write_tiff(
    target: &Path,
    pages: &[Arc<dyn PageDisplay>],
    dpi: f32,
    workers: usize,
    limit: u64,
) -> Result<(), String> {
    use tiff::encoder::{Compression, Rational, TiffEncoder, colortype};
    use tiff::tags::ResolutionUnit;
    let error = |error: tiff::TiffError| error.to_string();
    let admission = Admission::new(bitmap_costs(pages, dpi), limit);
    let rendered = std::sync::Mutex::new(
        std::iter::repeat_with(|| None)
            .take(pages.len())
            .collect::<Vec<Option<Result<Bitmap, String>>>>(),
    );
    let ready = std::sync::Condvar::new();
    let mut bytes = std::io::Cursor::new(Vec::new());
    let written = std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(page) = admission.claim() {
                    let result = caught(|| render(&pages[page], dpi));
                    if result.is_err() {
                        admission.stop();
                    }
                    rendered.lock().unwrap_or_else(|poison| poison.into_inner())[page] =
                        Some(result);
                    ready.notify_all();
                }
            });
        }
        let outcome = caught(|| {
            let mut encoder = TiffEncoder::new(&mut bytes)
                .map_err(error)?
                .with_compression(Compression::Lzw);
            for page in 0..pages.len() {
                let bitmap = {
                    let mut slots = rendered.lock().unwrap_or_else(|poison| poison.into_inner());
                    loop {
                        if let Some(result) = slots[page].take() {
                            break result?;
                        }
                        slots = ready
                            .wait(slots)
                            .unwrap_or_else(|poison| poison.into_inner());
                    }
                };
                let mut image = encoder
                    .new_image::<colortype::RGB8>(bitmap.width, bitmap.height)
                    .map_err(error)?;
                image.resolution(
                    ResolutionUnit::Inch,
                    Rational {
                        n: dpi.round() as u32,
                        d: 1,
                    },
                );
                image.write_data(&rgb(&bitmap)).map_err(error)?;
                drop(bitmap);
                admission.release(page);
            }
            Ok::<(), String>(())
        });
        // However it ended, workers waiting for room must not wait on.
        admission.stop();
        outcome
    });
    written?;
    apochromatic_store::atomic::write(target, bytes.get_ref()).map_err(|error| error.to_string())
}

/// Renders `pages` at `dpi` and writes them to `target`: one TIFF, or a
/// file per page for other formats. Returns the files written. Pages are
/// rendered and encoded on several threads, though never more bitmaps at
/// once than fit a budget of memory.
pub fn write_images(
    target: &Path,
    pages: &[Arc<dyn PageDisplay>],
    format: Format,
    dpi: f32,
    quality: u8,
) -> Result<Vec<PathBuf>, String> {
    write_pages(
        target,
        pages,
        (format, dpi, quality),
        export_workers(pages.len()),
        PIXEL_BUDGET,
    )
}

fn write_pages(
    target: &Path,
    pages: &[Arc<dyn PageDisplay>],
    (format, dpi, quality): (Format, f32, u8),
    workers: usize,
    limit: u64,
) -> Result<Vec<PathBuf>, String> {
    if format == Format::Tiff {
        write_tiff(target, pages, dpi, workers, limit)?;
        return Ok(vec![target.to_owned()]);
    }
    let admission = Admission::new(bitmap_costs(pages, dpi), limit);
    run_pages(&admission, workers, |index| {
        let bitmap = render(&pages[index], dpi)?;
        let frame = Frame {
            width: bitmap.width,
            height: bitmap.height,
            pixels: bitmap.pixels,
            delay: std::time::Duration::ZERO,
        };
        let bytes = encode::encode(&frame, format.save_format(quality))
            .map_err(|error| error.describe())?;
        let path = page_path(target, index, pages.len());
        apochromatic_store::atomic::write(&path, &bytes).map_err(|error| error.to_string())?;
        Ok(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_files_are_numbered() {
        let target = Path::new("/tmp/report.png");
        assert_eq!(page_path(target, 0, 1), target);
        assert_eq!(page_path(target, 2, 12), Path::new("/tmp/report-03.png"));
        assert_eq!(page_path(target, 0, 3), Path::new("/tmp/report-1.png"));
    }

    use apochromatic_pdf::engine::Error;
    use apochromatic_pdf::geometry::{Quad, Size};
    use apochromatic_pdf::text::TextLayout;

    /// A page that draws a pattern of its own and may fail to render.
    struct Pattern {
        seed: u8,
        size: Size,
        fails: bool,
        panics: bool,
    }

    impl PageDisplay for Pattern {
        fn size(&self) -> Size {
            self.size
        }

        fn render(&self, scale: f32, area: PixelRect) -> apochromatic_pdf::engine::Result<Bitmap> {
            if self.panics {
                panic!("a bug in page {}", self.seed);
            }
            if self.fails {
                return Err(Error::Engine(format!("page {} failed", self.seed)));
            }
            let mut pixels = Vec::new();
            for y in 0..area.height {
                for x in 0..area.width {
                    let value = (x * 7 + y * 3) as u8 ^ self.seed.wrapping_mul(31);
                    pixels.extend_from_slice(&[value, value / 2, self.seed, 255]);
                }
            }
            let _ = scale;
            Ok(Bitmap {
                width: area.width,
                height: area.height,
                pixels,
            })
        }

        fn text(&self) -> apochromatic_pdf::engine::Result<TextLayout> {
            Ok(TextLayout::default())
        }

        fn search(&self, _: &str) -> apochromatic_pdf::engine::Result<Vec<Quad>> {
            Ok(Vec::new())
        }
    }

    fn pages(count: u8, failing: &[u8]) -> Vec<Arc<dyn PageDisplay>> {
        (0..count)
            .map(|seed| {
                Arc::new(Pattern {
                    seed,
                    size: Size::new(
                        40.0 + f32::from(seed) * 9.0,
                        60.0 - f32::from(seed % 4) * 7.0,
                    ),
                    fails: failing.contains(&seed),
                    panics: false,
                }) as Arc<dyn PageDisplay>
            })
            .collect()
    }

    /// How export wrote pages before it used several threads.
    fn write_in_turn(
        target: &Path,
        pages: &[Arc<dyn PageDisplay>],
        format: Format,
        dpi: f32,
        quality: u8,
    ) -> Result<Vec<PathBuf>, String> {
        let mut written = Vec::new();
        for (index, display) in pages.iter().enumerate() {
            let bitmap = render(display, dpi)?;
            let frame = Frame {
                width: bitmap.width,
                height: bitmap.height,
                pixels: bitmap.pixels,
                delay: std::time::Duration::ZERO,
            };
            let bytes = encode::encode(&frame, format.save_format(quality))
                .map_err(|error| error.describe())?;
            let path = page_path(target, index, pages.len());
            apochromatic_store::atomic::write(&path, &bytes).map_err(|error| error.to_string())?;
            written.push(path);
        }
        Ok(written)
    }

    fn folder_contents(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                (
                    path.file_name().unwrap().to_string_lossy().into_owned(),
                    std::fs::read(path).unwrap(),
                )
            })
            .collect();
        files.sort();
        files
    }

    /// How a TIFF was written before pages were rendered ahead.
    fn tiff_in_turn(target: &Path, pages: &[Arc<dyn PageDisplay>], dpi: f32) {
        use tiff::encoder::{Compression, Rational, TiffEncoder, colortype};
        use tiff::tags::ResolutionUnit;
        let mut bytes = std::io::Cursor::new(Vec::new());
        {
            let mut encoder = TiffEncoder::new(&mut bytes)
                .unwrap()
                .with_compression(Compression::Lzw);
            for display in pages {
                let bitmap = render(display, dpi).unwrap();
                let mut image = encoder
                    .new_image::<colortype::RGB8>(bitmap.width, bitmap.height)
                    .unwrap();
                image.resolution(
                    ResolutionUnit::Inch,
                    Rational {
                        n: dpi.round() as u32,
                        d: 1,
                    },
                );
                image.write_data(&rgb(&bitmap)).unwrap();
            }
        }
        apochromatic_store::atomic::write(target, bytes.get_ref()).unwrap();
    }

    #[test]
    fn parallel_export_writes_the_same_bytes_as_one_page_at_a_time() {
        let displays = pages(11, &[]);
        for format in [Format::Png, Format::Jpeg, Format::WebP] {
            let before = tempfile::tempdir().unwrap();
            let after = tempfile::tempdir().unwrap();
            let name = format!("out.{}", format.extension());
            let expected =
                write_in_turn(&before.path().join(&name), &displays, format, 96.0, 80).unwrap();
            let written = write_pages(
                &after.path().join(&name),
                &displays,
                (format, 96.0, 80),
                4,
                // Room for about three pages at a time.
                60_000,
            )
            .unwrap();
            let names = |paths: &[PathBuf]| -> Vec<String> {
                paths
                    .iter()
                    .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                    .collect()
            };
            assert_eq!(names(&written), names(&expected), "{format:?} page order");
            assert_eq!(
                folder_contents(before.path()),
                folder_contents(after.path()),
                "{format:?}"
            );
        }
    }

    #[test]
    fn tiff_export_writes_the_same_bytes_as_one_page_at_a_time() {
        let displays = pages(9, &[]);
        let dir = tempfile::tempdir().unwrap();
        let before = dir.path().join("before.tiff");
        tiff_in_turn(&before, &displays, 96.0);
        for (workers, limit) in [(1, u64::MAX), (5, 1), (5, 60_000), (3, u64::MAX)] {
            let after = dir.path().join("after.tiff");
            write_pages(&after, &displays, (Format::Tiff, 96.0, 90), workers, limit).unwrap();
            assert_eq!(
                std::fs::read(&before).unwrap(),
                std::fs::read(&after).unwrap(),
                "{workers} workers, room for {limit}"
            );
        }
    }

    #[test]
    fn the_lowest_failing_page_is_reported_and_the_rest_stopped() {
        let displays = pages(12, &[3, 8]);
        for (format, workers, limit) in [
            (Format::Png, 1, u64::MAX),
            (Format::Png, 4, 1),
            (Format::Png, 4, u64::MAX),
            (Format::Tiff, 1, u64::MAX),
            (Format::Tiff, 4, 1),
            (Format::Tiff, 4, u64::MAX),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join(format!("out.{}", format.extension()));
            let error =
                write_pages(&target, &displays, (format, 72.0, 90), workers, limit).unwrap_err();
            assert!(error.contains("page 3 failed"), "{format:?}: {error}");
            if format == Format::Png {
                // Nothing past the failure is started once it is known;
                // with one worker, nothing past it exists.
                let files = folder_contents(dir.path()).len();
                assert!(files < 12, "{files} written");
                if workers == 1 {
                    assert_eq!(files, 3);
                }
            } else {
                assert!(!target.exists(), "a partial TIFF was written");
            }
        }
    }

    #[test]
    fn a_panic_in_a_page_is_an_export_error_and_nothing_waits() {
        let panicking = |at: u8| -> Vec<Arc<dyn PageDisplay>> {
            (0..12u8)
                .map(|seed| {
                    Arc::new(Pattern {
                        seed,
                        size: Size::new(50.0, 50.0),
                        fails: false,
                        panics: seed == at,
                    }) as Arc<dyn PageDisplay>
                })
                .collect()
        };
        for format in [Format::Png, Format::Tiff] {
            // Room for one page at a time is where a lost release hangs.
            for (workers, limit) in [(1, u64::MAX), (4, 1), (4, u64::MAX)] {
                let dir = tempfile::tempdir().unwrap();
                let target = dir.path().join(format!("out.{}", format.extension()));
                let pages = panicking(5);
                let error =
                    write_pages(&target, &pages, (format, 72.0, 90), workers, limit).unwrap_err();
                assert_eq!(error, crate::fl!("pages-export-stopped"), "{format:?}");
            }
        }
    }

    #[test]
    fn pages_are_admitted_in_order_within_the_budget() {
        let admission = Admission::new(vec![100, 100, 100, 100], 250);
        assert_eq!(admission.claim(), Some(0));
        assert_eq!(admission.claim(), Some(1));
        let waiting = std::thread::scope(|scope| {
            let third = scope.spawn(|| admission.claim());
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(!third.is_finished(), "300 bytes do not fit 250");
            admission.release(0);
            third.join().unwrap()
        });
        assert_eq!(waiting, Some(2));
        // A page bigger than the whole budget still goes, alone.
        let big = Admission::new(vec![900, 10], 100);
        assert_eq!(big.claim(), Some(0));
        big.release(0);
        assert_eq!(big.claim(), Some(1));
        big.stop();
        assert_eq!(big.claim(), None);
    }

    /// Times exporting a real PDF, one page at a time and in parallel:
    /// `APOCHROMATIC_EXPORT_PDF=file.pdf` (and `APOCHROMATIC_EXPORT_PAGES=60` to stop there)
    /// `cargo test --release -p apochromatic
    /// export_timing -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a PDF of 50 pages or more in APOCHROMATIC_EXPORT_PDF"]
    fn export_timing() {
        use apochromatic_pdf::engine::Engine;
        let path = std::env::var_os("APOCHROMATIC_EXPORT_PDF").expect("APOCHROMATIC_EXPORT_PDF");
        let document = apochromatic_pdf::mupdf_engine::MupdfEngine
            .open(Path::new(&path))
            .unwrap();
        let cap = std::env::var("APOCHROMATIC_EXPORT_PAGES")
            .ok()
            .and_then(|pages| pages.parse().ok())
            .unwrap_or(usize::MAX);
        let count = document.page_count().unwrap().min(cap);
        let displays: Vec<_> = (0..count)
            .map(|page| document.display(page).unwrap())
            .collect();
        println!("{count} pages, {} workers", export_workers(count));
        for dpi in [150.0, 300.0] {
            let one = tempfile::tempdir().unwrap();
            let start = std::time::Instant::now();
            write_in_turn(&one.path().join("p.png"), &displays, Format::Png, dpi, 90).unwrap();
            let before = start.elapsed();
            let many = tempfile::tempdir().unwrap();
            let start = std::time::Instant::now();
            write_images(&many.path().join("p.png"), &displays, Format::Png, dpi, 90).unwrap();
            let after = start.elapsed();
            assert_eq!(folder_contents(one.path()), folder_contents(many.path()));
            println!("{dpi} dpi PNG: {before:.2?} one at a time, {after:.2?} in parallel");
        }
    }
}
