//! Times the first fallback lookup of one character in a fresh process.
//! Arguments: index file, family to take the style from, characters.

use std::path::PathBuf;
use std::time::Instant;

use apochromatic_fonts::{FontBook, Style};

fn main() {
    let mut args = std::env::args().skip(1);
    let cache = PathBuf::from(args.next().expect("index file"));
    let family = args.next().expect("family");
    let book = FontBook::system(Some(&cache));
    let start = Instant::now();
    book.warm();
    println!("index        {:?}", start.elapsed());
    let start = Instant::now();
    let like = book.closest(&family, Style::default());
    println!("closest      {:?} -> {}", start.elapsed(), like.family);
    for text in args {
        for character in text.chars() {
            let start = Instant::now();
            let found = book.with_character(character, &like);
            println!(
                "U+{:04X}      {:?} {:?}",
                character as u32,
                start.elapsed(),
                found.map(|face| face.family.clone())
            );
        }
    }
}
