//! Prints what the reader makes of documents: `dump FILE…`.

use std::fs::File;
use std::sync::Arc;

use apochromatic_iwork::model::{Content, Drawable};
use apochromatic_iwork::{Document, Package};

fn show(items: &[Drawable], depth: usize) {
    for item in items {
        let frame = item.frame;
        print!(
            "{}{:.0},{:.0} {:.0}x{:.0} @{:.0} ",
            "  ".repeat(depth),
            frame.x,
            frame.y,
            frame.width,
            frame.height,
            frame.angle
        );
        match &item.content {
            Content::Shape(shape) => {
                let text = shape.text.as_ref().map(|t| t.story.plain());
                let text: String = text.unwrap_or_default().chars().take(70).collect();
                println!(
                    "shape {:?} {:?} {text:?}",
                    shape.fill,
                    shape.stroke.is_some()
                );
            }
            Content::Picture(picture) => println!("picture {:?}", picture.name),
            Content::Group(items) => {
                println!("group");
                show(items, depth + 1);
            }
            Content::Table(table) => {
                println!("table {} {}x{}", table.name, table.rows(), table.columns())
            }
            Content::Chart(chart) => println!("chart {:?} {:?}", chart.kind, chart.categories),
            Content::Nothing => println!("nothing"),
        }
    }
}

fn main() {
    for path in std::env::args().skip(1) {
        println!("## {path}");
        let opened = File::open(&path)
            .map_err(|error| error.to_string())
            .and_then(|file| Package::open(Box::new(file)).map_err(|error| error.to_string()))
            .and_then(|package| Document::open(&Arc::new(package)).map_err(|e| e.to_string()));
        match opened {
            Err(error) => println!("{error}"),
            Ok(Document::Keynote(deck)) => {
                for index in 0..deck.count() {
                    println!("# slide {} {:?}", index + 1, deck.title(index));
                    let slide = deck.slide(index).unwrap_or_default();
                    println!("{:?}", slide.fill);
                    show(&slide.items, 1);
                }
            }
            Ok(Document::Pages(pages)) => {
                println!(
                    "{}x{} {:?} {} sections",
                    pages.width,
                    pages.height,
                    pages.margins,
                    pages.sections.len()
                );
                for paragraph in pages.body.iter().flat_map(|story| &story.paragraphs) {
                    let label = paragraph.label.as_ref().map(|label| &label.kind);
                    println!("{:?} {label:?} {:?}", paragraph.before, paragraph.text);
                }
                for (page, _, item) in &pages.floating {
                    println!("page {page}");
                    show(std::slice::from_ref(item), 1);
                }
            }
            Ok(Document::Numbers(book)) => {
                for (index, (sheet, name)) in book.names().into_iter().enumerate() {
                    let table = book.table(index).unwrap_or_default();
                    println!(
                        "# {sheet} - {name} {}x{} merges {:?}",
                        table.rows(),
                        table.columns(),
                        table.merges
                    );
                    for row in 0..table.rows().min(60) {
                        let mut line = String::new();
                        for cell in table.row_cells(row) {
                            line.push_str(" | ");
                            table.write(cell, &mut line);
                        }
                        println!("{}", line.replace('\n', "⏎"));
                    }
                }
            }
        }
    }
}
