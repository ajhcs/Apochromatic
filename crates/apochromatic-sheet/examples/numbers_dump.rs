//! Prints the sheets made of Numbers documents and how long they took:
//! `numbers_dump FILE…`.

use std::time::Instant;

use apochromatic_sheet::{Block, Cancel, open_numbers};

fn main() {
    for path in std::env::args().skip(1) {
        let start = Instant::now();
        let book = match open_numbers(std::path::Path::new(&path)) {
            Ok(Some(book)) => book,
            Ok(None) => {
                println!("{path}: not a Numbers document");
                continue;
            }
            Err(error) => {
                println!("{path}: {error}");
                continue;
            }
        };
        let opened = start.elapsed();
        println!("## {path}: opened in {opened:?}");
        let mut block = Block::default();
        for (index, name) in book.names().iter().enumerate() {
            let start = Instant::now();
            let sheet = match book.sheet(index) {
                Ok(sheet) => sheet,
                Err(error) => {
                    println!("# {name}: {error}");
                    continue;
                }
            };
            let read = sheet.read(0..2000, 0..30, &Cancel::default(), &mut block);
            println!(
                "# {name}: {:?} {read:?} in {:?}",
                sheet.shape(),
                start.elapsed()
            );
            if std::env::var_os("QUIET").is_some() {
                continue;
            }
            println!("{:?}", sheet.layout());
            for row in block.rows() {
                let texts: Vec<&str> = block.row(row).iter().map(|c| block.text(c)).collect();
                println!("{row} {:?} {}", block.height(row), texts.join(" | "));
            }
            if let Some(cell) = block.cells().first() {
                println!("{:?}", sheet.style(cell.style));
            }
        }
    }
}
