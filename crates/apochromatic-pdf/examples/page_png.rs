//! Writes pages of any document as pictures, drawn as the app draws them:
//! `page_png FILE OUT_PREFIX SCALE [PAGE…]`, pages counted from 1.

use std::path::Path;

use apochromatic_pdf::engine::{Engine, page_pixels};
use apochromatic_pdf::geometry::PixelRect;
use apochromatic_pdf::mupdf_engine::MupdfEngine;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, out, scale, pages @ ..] = &args[..] else {
        panic!("page_png FILE OUT_PREFIX SCALE [PAGE…]");
    };
    let scale: f32 = scale.parse().expect("a scale");
    let mut document = match MupdfEngine.open(Path::new(file)) {
        Ok(document) => document,
        Err(error) => return println!("{file}: {error}"),
    };
    while document.grow() == apochromatic_pdf::engine::Growth::More {}
    let count = document.page_count().expect("pages");
    println!("{file}: {count} pages");
    let pages: Vec<usize> = if pages.is_empty() {
        (0..count).collect()
    } else {
        pages
            .iter()
            .map(|page| page.parse::<usize>().expect("a page") - 1)
            .collect()
    };
    for page in pages.into_iter().filter(|page| *page < count) {
        let display = document.display(page).expect("a page");
        let (width, height) = page_pixels(display.size(), scale);
        let area = PixelRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let bitmap = display.render(scale, area).expect("a picture");
        image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.pixels)
            .expect("as many pixels")
            .save(format!("{out}-{:03}.png", page + 1))
            .expect("a file");
    }
}
