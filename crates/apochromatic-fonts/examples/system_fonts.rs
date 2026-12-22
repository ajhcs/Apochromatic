//! Times the font index on this machine. Run with `--release`; the first
//! argument is the index file, then any family names to look up.

use std::path::PathBuf;
use std::time::Instant;

use apochromatic_fonts::{FontBook, Style};

fn main() {
    let mut args = std::env::args().skip(1);
    let cache = args.next().map(PathBuf::from);
    let start = Instant::now();
    let book = FontBook::system(cache.as_deref());
    let faces = book.warm();
    println!("index with {faces} faces ready in {:?}", start.elapsed());
    for name in args {
        let start = Instant::now();
        let found = book.find(&name, Style::default());
        let first = start.elapsed();
        let start = Instant::now();
        let _ = book.find(&name, Style::default());
        let again = start.elapsed();
        let closest = book.closest(&name, Style::default());
        println!(
            "{name}: find {:?} then {again:?}; {}; closest {}",
            first,
            found.map_or("not installed".into(), |face| face.family.clone()),
            closest.family
        );
    }
    let like = book.closest("Segoe UI", Style::default());
    for character in ['한', 'ก', 'ש', '😀', '→', 'अ', '宋'] {
        let start = Instant::now();
        let face = book.with_character(character, &like);
        println!(
            "{character}: {:?} in {:?}",
            face.map(|face| face.family.clone()),
            start.elapsed()
        );
    }
}
