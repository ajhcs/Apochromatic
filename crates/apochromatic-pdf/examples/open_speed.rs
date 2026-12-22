//! Times what a viewer waits for: opening a document, laying it out, and
//! drawing its first page. Run with `--release` and one or more paths.

use std::path::Path;
use std::time::{Duration, Instant};

use apochromatic_pdf::engine::{Engine, page_pixels};
use apochromatic_pdf::geometry::PixelRect;
use apochromatic_pdf::mupdf_engine::MupdfEngine;

const ROUNDS: usize = 7;
const SCALE: f32 = 2.0;

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn main() {
    println!(
        "{:>9} {:>6} | {:>7} {:>7} {:>7} {:>7} | {:>8} {:>8} {:>8}",
        "KiB", "pages", "open", "layout", "parse", "draw", "first", "median", "outline"
    );
    for path in std::env::args().skip(1) {
        let mut rounds: Vec<[f64; 6]> = Vec::new();
        let mut pages = 0;
        for _ in 0..ROUNDS {
            let start = Instant::now();
            let document = match MupdfEngine.open(Path::new(&path)) {
                Ok(document) => document,
                Err(error) => {
                    println!("{path}: {error}");
                    break;
                }
            };
            let opened = start.elapsed();
            pages = document.page_count().unwrap_or(0);
            let _ = document.page_sizes();
            let _ = (0..pages)
                .map(|i| document.page_label(i))
                .collect::<Vec<_>>();
            let laid_out = start.elapsed();
            let Ok(display) = document.display(0) else {
                println!("{path}: page 1 does not parse");
                break;
            };
            let parsed = start.elapsed();
            let (width, height) = page_pixels(display.size(), SCALE);
            let _ = display.render(
                SCALE,
                PixelRect {
                    x: 0,
                    y: 0,
                    width,
                    height,
                },
            );
            let drawn = start.elapsed();
            let _ = document.outline();
            let outlined = start.elapsed();
            rounds.push([
                millis(opened),
                millis(laid_out - opened),
                millis(parsed - laid_out),
                millis(drawn - parsed),
                millis(drawn),
                millis(outlined - drawn),
            ]);
        }
        if rounds.is_empty() {
            continue;
        }
        let column = |index: usize| median(rounds.iter().map(|round| round[index]).collect());
        println!(
            "{:>9} {pages:>6} | {:>7.1} {:>7.1} {:>7.1} {:>7.1} | {:>8.1} {:>8.1} {:>8.1}  {}",
            std::fs::metadata(&path).map_or(0, |file| file.len() / 1024),
            column(0),
            column(1),
            column(2),
            column(3),
            rounds[0][4],
            column(4),
            column(5),
            Path::new(&path)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy(),
        );
    }
}
