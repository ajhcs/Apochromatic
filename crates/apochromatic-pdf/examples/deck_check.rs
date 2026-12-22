//! Runs real presentations through the engine: first page timing, what
//! the time goes on, and whether search, text, extract and export work.
//! Decks are listed one per line in the file `DECKS`, and shown by line
//! number only. Run with `--release`:
//!
//! `DECKS=list.txt cargo run --release -p apochromatic-pdf --example deck_check -- time`
//! `... -- split 3 5 9`, `... -- check 1 2 3`, `... -- paging 33`.

use std::path::{Path, PathBuf};
use std::time::Instant;

use apochromatic_pdf::engine::{Engine, ExportOptions, page_pixels};
use apochromatic_pdf::geometry::PixelRect;
use apochromatic_pdf::mupdf_engine::MupdfEngine;
use mupdf::pdf::PdfDocument;

const SCALE: f32 = 2.0;
const ROUNDS: usize = 7;

fn decks() -> Vec<PathBuf> {
    let list = std::env::var("DECKS").expect("DECKS names the file listing the decks");
    std::fs::read_to_string(list)
        .expect("readable list")
        .lines()
        .map(|line| PathBuf::from(line.trim()))
        .collect()
}

fn millis(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn first_page(path: &Path) -> Option<f64> {
    let start = Instant::now();
    let document = MupdfEngine.open(path).ok()?;
    let display = document.display(0).ok()?;
    let (width, height) = page_pixels(display.size(), SCALE);
    display
        .render(
            SCALE,
            PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
        )
        .ok()?;
    Some(millis(start))
}

fn time(decks: &[PathBuf]) {
    // Builds the font index if it is missing, so every deck sees it warm.
    let _ = first_page(&decks[0]);
    let mut medians = Vec::new();
    for (line, path) in decks.iter().enumerate() {
        let rounds: Vec<f64> = (0..ROUNDS).filter_map(|_| first_page(path)).collect();
        if rounds.is_empty() {
            println!("line {}: does not open", line + 1);
            continue;
        }
        let cold = rounds[0];
        let median = median(rounds);
        println!(
            "line {:>2}: first page {median:>8.1} ms (first try {cold:.1})",
            line + 1
        );
        medians.push((median, line + 1));
    }
    medians.sort_by(|a, b| a.0.total_cmp(&b.0));
    let at = |share: f64| medians[((medians.len() as f64 * share) as usize).min(medians.len() - 1)];
    println!(
        "{} decks: median {:.1} ms, 90th percentile {:.1} ms, worst {:.1} ms",
        medians.len(),
        at(0.5).0,
        at(0.9).0,
        at(1.0).0
    );
    let worst: Vec<usize> = medians
        .iter()
        .rev()
        .take(3)
        .map(|(_, line)| *line)
        .collect();
    println!("worst three: lines {worst:?}");
}

/// Where the first page's time goes: reading the deck, making the slide,
/// MuPDF parsing it, drawing it.
fn split(decks: &[PathBuf], lines: &[usize]) {
    for line in lines {
        let bytes = std::fs::read(&decks[line - 1]).expect("deck");
        let (mut open, mut make, mut parse, mut draw) = (vec![], vec![], vec![], vec![]);
        for _ in 0..ROUNDS {
            let start = Instant::now();
            let deck = apochromatic_office::Presentation::open(
                bytes.clone(),
                apochromatic_pdf::fonts::book(),
            )
            .expect("opens");
            open.push(millis(start));
            let start = Instant::now();
            let slide = deck.slide(0).expect("slide");
            make.push(millis(start));
            let start = Instant::now();
            let document = PdfDocument::from_bytes(&slide.pdf).expect("pdf");
            let page = document.load_page(0).expect("page");
            let list = page.to_display_list(true).expect("list");
            parse.push(millis(start));
            let start = Instant::now();
            let bounds = page.bounds().expect("bounds");
            let rect = mupdf::IRect {
                x0: 0,
                y0: 0,
                x1: (bounds.width() * SCALE).ceil() as i32,
                y1: (bounds.height() * SCALE).ceil() as i32,
            };
            let mut pixmap =
                mupdf::Pixmap::new_with_rect(&mupdf::Colorspace::device_rgb(), rect, false)
                    .expect("pixmap");
            pixmap.clear_with(0xff).expect("clear");
            let device = mupdf::Device::from_pixmap(&pixmap).expect("device");
            let ctm = mupdf::Matrix::new_scale(SCALE, SCALE);
            let clip = mupdf::Rect::new(0.0, 0.0, rect.x1 as f32, rect.y1 as f32);
            list.run(&device, &ctm, clip).expect("draw");
            draw.push(millis(start));
        }
        println!(
            "line {line:>2}: read deck {:.1}, make slide {:.1}, MuPDF parse {:.1}, draw {:.1} ms (medians)",
            median(open),
            median(make),
            median(parse),
            median(draw)
        );
    }
}

/// A word of four letters or more on the first slide with text, and the
/// slide.
fn some_word(document: &dyn apochromatic_pdf::engine::Document) -> Option<(usize, String)> {
    for page in 0..document.page_count().ok()?.min(30) {
        let text = document.display(page).ok()?.text().ok()?;
        for line in &text.lines {
            let line: String = line.chars.iter().map(|char| char.character).collect();
            let word = line
                .split(|c: char| !c.is_alphabetic())
                .find(|word| word.chars().count() >= 4);
            if let Some(word) = word {
                return Some((page, word.to_owned()));
            }
        }
    }
    None
}

fn check(decks: &[PathBuf], lines: &[usize]) {
    for line in lines {
        let path = &decks[line - 1];
        let mut document = MupdfEngine.open(path).expect("opens");
        let count = document.page_count().unwrap();
        let mut report = format!("line {line:>2}: {count} pages;");
        let Some((page, word)) = some_word(document.as_ref()) else {
            println!("{report} no text found on the first slides");
            continue;
        };
        let display = document.display(page).unwrap();
        let hits = display.search(&word).unwrap();
        let text = display.text().unwrap();
        // The word as the selection layer reads it, in line order.
        let in_line = text.lines.iter().position(|text_line| {
            let line: String = text_line.chars.iter().map(|c| c.character).collect();
            line.to_lowercase().contains(&word.to_lowercase())
        });
        let hit_in_line = in_line.is_some_and(|index| {
            let bounds = text.lines[index].bounds;
            hits.iter().any(|hit| {
                let center = hit.bounds().center();
                center.x >= bounds.x0 - 2.0
                    && center.x <= bounds.x1 + 2.0
                    && center.y >= bounds.y0 - 2.0
                    && center.y <= bounds.y1 + 2.0
            })
        });
        let tops: Vec<f32> = text.lines.iter().map(|l| l.bounds.y0).collect();
        let ordered = tops
            .windows(2)
            .filter(|pair| pair[1] + 1.0 < pair[0])
            .count();
        report += &format!(
            " search found {} hit(s) for a word on slide {}; hit lies on its text line: {hit_in_line}; lines out of top-to-bottom order: {ordered} of {}",
            hits.len(),
            page + 1,
            text.lines.len()
        );
        let temp = std::env::temp_dir().join(format!("deck-check-{line}.pdf"));
        let pages = |bytes: &[u8]| -> usize {
            std::fs::write(&temp, bytes).unwrap();
            MupdfEngine.open(&temp).unwrap().page_count().unwrap()
        };
        let want = [0, count - 1];
        let extracted = pages(&document.extract_pages(&want).unwrap());
        let all = pages(&document.export(&ExportOptions::default()).unwrap());
        let some = pages(
            &document
                .export(&ExportOptions {
                    pages: Some(vec![0, count / 2]),
                    ..ExportOptions::default()
                })
                .unwrap(),
        );
        let locked = ExportOptions {
            password: Some("x".into()),
            ..ExportOptions::default()
        };
        let encrypted = MupdfEngine
            .open(&{
                std::fs::write(&temp, document.export(&locked).unwrap()).unwrap();
                temp.clone()
            })
            .map(|doc| doc.needs_password())
            .unwrap_or(false);
        let _ = std::fs::remove_file(&temp);
        println!(
            "{report}\n         extract 2 -> {extracted} pages; export all -> {all} (want {count}); export 2 -> {some}; encrypted export asks for a password: {encrypted}"
        );
    }
}

fn paging(decks: &[PathBuf], line: usize) {
    let start = Instant::now();
    let document = MupdfEngine.open(&decks[line - 1]).expect("opens");
    let count = document.page_count().unwrap();
    for page in 0..count {
        let display = document.display(page).unwrap();
        let _ = document.links(page);
        let (width, height) = page_pixels(display.size(), 1.0);
        let _ = display.render(
            1.0,
            PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
        );
    }
    println!(
        "line {line}: opened and paged through {count} slides in {:.1} s",
        start.elapsed().as_secs_f64()
    );
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id()),
        ])
        .output();
    if let Ok(out) = out
        && let Ok(bytes) = String::from_utf8_lossy(&out.stdout).trim().parse::<u64>()
    {
        println!("peak memory {:.0} MiB", bytes as f64 / 1048576.0);
    }
}

fn main() {
    if let Some(dir) = std::env::var_os("FONT_INDEX") {
        apochromatic_pdf::fonts::keep_index_at(PathBuf::from(dir));
    }
    let decks = decks();
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let lines: Vec<usize> = args.filter_map(|arg| arg.parse().ok()).collect();
    match mode.as_str() {
        "time" => time(&decks),
        "split" => split(&decks, &lines),
        "check" => check(&decks, &lines),
        "paging" => paging(&decks, lines[0]),
        _ => eprintln!("modes: time, split LINES, check LINES, paging LINE"),
    }
}
