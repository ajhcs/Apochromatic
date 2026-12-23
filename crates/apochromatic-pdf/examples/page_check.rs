//! Opens documents with the real engine, for looking at what it draws and
//! how long that takes. Run with `--release`:
//!
//! `page_check draw OUT PAGES FILE...` writes PNGs, `PAGES` as `1,3-5`,
//! `page_check time FILE...`, `page_check text PAGES FILE...`,
//! `page_check about FILE...`, `page_check pdf OUT.pdf FILE` exports,
//! `page_check select OUT PAGE X0,Y0,X1,Y1 FILE...` draws the outline of a
//! drag between two points and prints its text; `all` selects the page.

use std::path::Path;
use std::time::Instant;

use apochromatic_pdf::engine::{
    Bitmap, Document, Engine, ExportOptions, Growth, PageDisplay, page_pixels,
};
use apochromatic_pdf::geometry::{PixelRect, Point};
use apochromatic_pdf::mupdf_engine::MupdfEngine;
use apochromatic_pdf::reading::{Outline, PageText, Selection};

const SCALE: f32 = 2.0;
const ROUNDS: usize = 5;

fn draw(display: &dyn PageDisplay, scale: f32) -> Bitmap {
    let (width, height) = page_pixels(display.size(), scale);
    let area = PixelRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    display.render(scale, area).expect("the page draws")
}

fn pages(list: &str) -> Vec<usize> {
    list.split(',')
        .flat_map(|part| {
            let (from, to) = part.split_once('-').unwrap_or((part, part));
            from.parse().unwrap_or(1)..=to.parse().unwrap_or(1)
        })
        .collect()
}

/// Opens a document and lets it grow until it has `wanted` pages.
fn open(path: &str, wanted: usize) -> Option<Box<dyn Document>> {
    let mut document = match MupdfEngine.open(Path::new(path)) {
        Ok(document) => document,
        Err(error) => {
            println!("{path}: {error}");
            return None;
        }
    };
    while document.page_count().unwrap_or(0) < wanted && document.grow() == Growth::More {}
    Some(document)
}

fn millis(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// The best and the median.
fn sum_up(mut times: Vec<f64>) -> String {
    times.sort_by(f64::total_cmp);
    match times.as_slice() {
        [] => "-".into(),
        times => format!("{:.1}/{:.1}", times[0], times[times.len() / 2]),
    }
}

fn time(path: &str) {
    let (mut opened, mut first, mut thumbnail, mut zoomed, mut later, mut all) =
        (vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut count = 0;
    for _ in 0..ROUNDS {
        let start = Instant::now();
        let Some(mut document) = open(path, 1) else {
            return;
        };
        opened.push(millis(start));
        let display = document.display(0).expect("page 1");
        draw(display.as_ref(), SCALE);
        first.push(millis(start));
        let start = Instant::now();
        draw(display.as_ref(), 0.2);
        thumbnail.push(millis(start));
        let start = Instant::now();
        let area = PixelRect {
            x: 1000,
            y: 1000,
            width: 1024,
            height: 1024,
        };
        display.render(8.0, area).expect("zoomed");
        zoomed.push(millis(start));
        let start = Instant::now();
        while document.grow() == Growth::More {}
        all.push(millis(start));
        count = document.page_count().unwrap_or(0);
        let page = count.saturating_sub(1).min(count / 2 + 1);
        let start = Instant::now();
        draw(document.display(page).expect("a page").as_ref(), SCALE);
        later.push(millis(start));
    }
    println!(
        "{count:>4} pages | open {:>13} | first page {:>13} | thumbnail {:>9} | 8x tile {:>9} | rest found {:>13} | later page {:>13} | {}",
        sum_up(opened),
        sum_up(first),
        sum_up(thumbnail),
        sum_up(zoomed),
        sum_up(all),
        sum_up(later),
        Path::new(path).file_name().unwrap_or_default().display()
    );
}

fn write_png(name: &str, bitmap: &Bitmap) {
    let file = std::fs::File::create(name).expect("the output");
    let mut encoder = png::Encoder::new(file, bitmap.width, bitmap.height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&bitmap.pixels).unwrap();
    println!("{name}");
}

/// Tints what is inside an outline.
fn tint(bitmap: &mut Bitmap, outline: &Outline, scale: f32) {
    let mut sides: Vec<(Point, Point)> = Vec::new();
    for contour in &outline.contours {
        let mut points = Vec::new();
        for corner in contour {
            for step in 0..=4 {
                let t = step as f32 / 4.0;
                let bend = |a: f32, b: f32, c: f32| {
                    ((1.0 - t) * (1.0 - t) * a + 2.0 * t * (1.0 - t) * b + t * t * c) * scale
                };
                points.push(Point::new(
                    bend(corner.from.x, corner.corner.x, corner.to.x),
                    bend(corner.from.y, corner.corner.y, corner.to.y),
                ));
            }
        }
        sides.extend(
            points
                .iter()
                .copied()
                .zip(points.iter().copied().cycle().skip(1)),
        );
    }
    for row in 0..bitmap.height as usize {
        let y = row as f32 + 0.5;
        let mut crossings: Vec<f32> = sides
            .iter()
            .filter(|(a, b)| (a.y > y) != (b.y > y))
            .map(|(a, b)| (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x)
            .collect();
        crossings.sort_by(f32::total_cmp);
        for inside in crossings.as_chunks::<2>().0 {
            let end = (inside[1].round() as usize).min(bitmap.width as usize);
            for column in inside[0].round().max(0.0) as usize..end {
                let at = (row * bitmap.width as usize + column) * 4;
                for (channel, tint) in bitmap.pixels[at..at + 3].iter_mut().zip([70, 130, 255]) {
                    *channel = (f32::from(*channel) * 0.65 + tint as f32 * 0.35) as u8;
                }
            }
        }
    }
}

fn select(out: &str, page: usize, drag: &str, path: &str) {
    const SCALE: f32 = 1.5;
    let Some(document) = open(path, page) else {
        return;
    };
    let display = document.display(page - 1).expect("a page");
    let start = Instant::now();
    let layout = display.text().expect("its text");
    let read = millis(start);
    let start = Instant::now();
    let text = PageText::new(&layout, display.size());
    let laid = millis(start);
    let numbers: Vec<f32> = drag.split(',').filter_map(|n| n.parse().ok()).collect();
    let selection = match numbers[..] {
        [x0, y0, x1, y1] => text.follow(Point::new(x0, y0), None).and_then(|(a, hold)| {
            let (b, _) = text.follow(Point::new(x1, y1), Some(hold))?;
            Some(Selection::new(a, b))
        }),
        _ => text.all(),
    };
    let Some(selection) = selection else {
        println!("{path}: no text");
        return;
    };
    let start = Instant::now();
    let outline = text.outline(selection);
    println!(
        "{path}: text {read:.1} ms, order {laid:.1} ms, outline {:.1} ms, {} contours",
        millis(start),
        outline.contours.len()
    );
    let mut bitmap = draw(display.as_ref(), SCALE);
    tint(&mut bitmap, &outline, SCALE);
    let stem = Path::new(path).file_stem().unwrap().display();
    write_png(&format!("{out}/{stem}-{page}-selected.png"), &bitmap);
    println!("{}\n", text.text(selection));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["draw", out, list, files @ ..] => {
            let scale = std::env::var("SCALE").map_or(1.5, |scale| scale.parse().unwrap());
            for file in files {
                let wanted = pages(list);
                let Some(document) = open(file, *wanted.iter().max().unwrap()) else {
                    continue;
                };
                for page in wanted {
                    let Ok(display) = document.display(page - 1) else {
                        break;
                    };
                    let bitmap = draw(display.as_ref(), scale);
                    let stem = Path::new(file).file_stem().unwrap().display().to_string();
                    let name = format!("{out}/{stem}-{page}.png");
                    write_png(&name, &bitmap);
                }
            }
        }
        ["text", list, files @ ..] => {
            for file in files {
                let wanted = pages(list);
                let Some(document) = open(file, *wanted.iter().max().unwrap()) else {
                    continue;
                };
                let outline = document.outline().unwrap_or_default();
                println!("{file}\n{:?}\n{outline:?}", document.metadata());
                for page in wanted {
                    println!("--- {page} label {:?}", document.page_label(page - 1));
                    let text = document.display(page - 1).unwrap().text().unwrap();
                    for line in &text.lines {
                        let line_text: String = line.chars.iter().map(|c| c.character).collect();
                        println!("{:.0?} {line_text}", line.bounds);
                    }
                    println!("{:?}", document.links(page - 1).unwrap());
                }
            }
        }
        ["about", files @ ..] => {
            for file in files {
                let Some(document) = open(file, usize::MAX) else {
                    continue;
                };
                let count = document.page_count().unwrap_or(0);
                let links = |page| document.links(page).map_or(0, |links| links.len());
                let links: usize = (0..count).map(links).sum();
                println!(
                    "{file}\n  {count} pages, {links} links, {} outline items, {:?}, {:?}",
                    document.outline().map_or(0, |items| items.len()),
                    document.page_size(0),
                    document.metadata()
                );
            }
        }
        ["pdf", out, file] => {
            let mut document = open(file, usize::MAX).expect("opens");
            let bytes = document.export(&ExportOptions::default()).expect("exports");
            println!("{} bytes", bytes.len());
            std::fs::write(out, bytes).expect("the output");
        }
        ["select", out, page, drag, files @ ..] => {
            let page = page.parse().expect("a page number");
            files.iter().for_each(|file| select(out, page, drag, file));
        }
        ["time", files @ ..] => files.iter().for_each(|file| time(file)),
        _ => eprintln!("modes: draw, time, text, about, pdf, select"),
    }
}
