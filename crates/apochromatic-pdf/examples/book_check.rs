//! Opens documents that are laid out as they are read (books, web pages)
//! and times it, or draws their pages. Run with `--release`:
//!
//! `cargo run --release -p apochromatic-pdf --example book_check -- time FILE…`
//! `... -- draw FOLDER FILE 1 2 40`, `... -- about FILE…`, `... -- peak FILE`.

use std::path::{Path, PathBuf};
use std::time::Instant;

use apochromatic_pdf::engine::{
    Document, Engine, ExportOptions, Growth, LinkTarget, OutlineItem, page_pixels,
};
use apochromatic_pdf::geometry::PixelRect;
use apochromatic_pdf::mupdf_engine::MupdfEngine;

const SCALE: f32 = 2.0;
const ROUNDS: usize = 5;

fn millis(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn spread(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    format!("{:.1}/{:.1}", times[0], times[times.len() / 2])
}

fn draw(document: &dyn Document, page: usize) -> apochromatic_pdf::engine::Bitmap {
    let display = document.display(page).expect("page");
    let (width, height) = page_pixels(display.size(), SCALE);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    display.render(SCALE, area).expect("drawing")
}

fn grow(document: &mut dyn Document) -> (usize, f64) {
    let (mut steps, mut longest) = (0, 0.0f64);
    loop {
        let start = Instant::now();
        let growth = document.grow();
        longest = longest.max(millis(start));
        steps += 1;
        if growth == Growth::Finished {
            return (steps, longest);
        }
    }
}

fn time(path: &Path) {
    let [mut open, mut first, mut all, mut later, mut longest] = [const { Vec::new() }; 5];
    let mut pages = 0;
    for _ in 0..ROUNDS {
        let start = Instant::now();
        let mut document = MupdfEngine.open(path).expect("opens");
        open.push(millis(start));
        draw(document.as_ref(), 0);
        first.push(millis(start));
        let start = Instant::now();
        longest.push(grow(document.as_mut()).1);
        all.push(millis(start));
        pages = document.page_count().unwrap();
        let mut worst = 0.0f64;
        for page in (0..pages).step_by((pages / 9).max(1)) {
            let start = Instant::now();
            draw(document.as_ref(), page);
            worst = worst.max(millis(start));
        }
        later.push(worst);
    }
    println!(
        "{}: {pages} pages; best/median ms: open {}, first page {}, any page {}, all pages {}, longest step {}",
        path.file_name().unwrap().to_string_lossy(),
        spread(open),
        spread(first),
        spread(later),
        spread(all),
        spread(longest)
    );
}

fn entries(items: &[OutlineItem]) -> (usize, usize) {
    items.iter().fold((0, 0), |(all, lost), item| {
        let (more, more_lost) = entries(&item.children);
        (
            all + 1 + more,
            lost + usize::from(item.target.is_none()) + more_lost,
        )
    })
}

fn about(path: &Path) {
    let mut document = MupdfEngine.open(path).expect("opens");
    grow(document.as_mut());
    let pages = document.page_count().unwrap();
    println!("{}: {pages} pages", path.display());
    println!("  {:?}", document.metadata());
    let outline = document.outline().unwrap();
    let (all, lost) = entries(&outline);
    println!("  contents: {all} entries, {lost} without a page");
    for item in outline.iter().take(6) {
        println!("    {:?} -> {:?}", item.title, item.target);
    }
    let (mut inner, mut outer) = (0, 0);
    for page in 0..pages {
        for link in document.links(page).unwrap() {
            match link.target {
                LinkTarget::Page { index, point } => {
                    if inner < 4 {
                        println!("  link on {} -> {} {point:?}", page + 1, index + 1);
                    }
                    inner += 1;
                }
                LinkTarget::Uri(uri) => {
                    if outer < 3 {
                        println!("  link on {} -> {uri}", page + 1);
                    }
                    outer += 1;
                }
            }
        }
    }
    println!("  links: {inner} inside, {outer} outside");
    let start = Instant::now();
    let bytes = document.export(&ExportOptions::default()).unwrap();
    if let Some(file) = std::env::var_os("EXPORT") {
        std::fs::write(file, &bytes).unwrap();
    }
    println!(
        "  export: {} KB in {:.0} ms",
        bytes.len() / 1024,
        millis(start)
    );
}

/// The text of every page, to compare with what the file holds.
fn text(path: &Path) {
    let mut document = MupdfEngine.open(path).expect("opens");
    grow(document.as_mut());
    for page in 0..document.page_count().unwrap() {
        for line in document.display(page).unwrap().text().unwrap().lines {
            let line: String = line.chars.iter().map(|c| c.character).collect();
            println!("{line}");
        }
    }
}

/// Opens altered copies of the file, which may fail but must come to an end.
fn damage(path: &Path) {
    let seed = std::fs::read(path).expect("read");
    let name = format!("damaged.{}", path.extension().unwrap().display());
    let copy = std::env::temp_dir().join(format!("apo-{}-{name}", std::process::id()));
    let mut state = 77u64;
    let mut next = |below: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) as usize % below.max(1)
    };
    let (mut opened, mut slowest) = (0, 0.0f64);
    for round in 0..150 {
        let mut bytes = seed.clone();
        for _ in 0..1 + round % 8 {
            // The first record says how to read the others.
            let near = if round % 2 == 0 { 9000 } else { bytes.len() };
            let at = next(near.min(bytes.len()));
            bytes[at] = next(256) as u8;
        }
        if round % 10 == 0 {
            bytes.truncate(next(seed.len()));
        }
        std::fs::write(&copy, bytes).unwrap();
        let start = Instant::now();
        if let Ok(mut document) = MupdfEngine.open(&copy) {
            opened += 1;
            grow(document.as_mut());
            let _ = document.outline();
            let _ = document.display(document.page_count().unwrap() - 1);
        }
        slowest = slowest.max(millis(start));
    }
    let _ = std::fs::remove_file(&copy);
    println!(
        "{}: {opened} of 150 opened, slowest {slowest:.0} ms",
        path.display()
    );
}

fn main() {
    if let Some(file) = std::env::var_os("FONT_INDEX") {
        apochromatic_pdf::fonts::keep_index_at(PathBuf::from(file));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let files = || args[1..].iter().map(PathBuf::from);
    match args.first().map(String::as_str) {
        Some("time") => {
            // The index of fonts is read before the first file is timed.
            apochromatic_pdf::fonts::book().warm();
            files().for_each(|path| time(&path));
        }
        Some("about") => files().for_each(|path| about(&path)),
        Some("damage") => files().for_each(|path| damage(&path)),
        Some("text") => files().for_each(|path| text(&path)),
        Some("draw") => {
            let mut document = MupdfEngine.open(Path::new(&args[2])).expect("opens");
            grow(document.as_mut());
            for page in args[3..].iter().filter_map(|page| page.parse().ok()) {
                let drawn = draw(document.as_ref(), page);
                let out = Path::new(&args[1]).join(format!("{page}.png"));
                image::save_buffer(
                    out,
                    &drawn.pixels,
                    drawn.width,
                    drawn.height,
                    image::ColorType::Rgba8,
                )
                .expect("written");
            }
        }
        Some("peak") => {
            let mut document = MupdfEngine.open(Path::new(&args[1])).expect("opens");
            grow(document.as_mut());
            draw(document.as_ref(), 0);
            println!("ready");
            std::thread::sleep(std::time::Duration::from_secs(4));
        }
        _ => eprintln!("modes: time, about, damage, text, draw, peak"),
    }
}
