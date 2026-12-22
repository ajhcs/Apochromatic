//! Tries the Excel reader on a file and prints what it finds and how long it
//! takes. Not part of the program.
//!
//!   xlsx_check info FILE
//!   xlsx_check rows FILE SHEET START COUNT [FIRST_COLUMN LAST_COLUMN]
//!   xlsx_check dump FILE SHEET START COUNT      (row, column, text; tab separated)
//!   xlsx_check map FILE SHEET
//!   xlsx_check find FILE SHEET TEXT
//!   xlsx_check bench FILE SHEET                  (open, first rows, map, jumps, find)

use std::path::Path;
use std::time::{Duration, Instant};

use apochromatic_sheet::{Block, Cancel, Query, Visibility, open_workbook};

fn arg(args: &[String], at: usize) -> &str {
    args.get(at).map_or("", String::as_str)
}

fn number(args: &[String], at: usize, default: u64) -> u64 {
    args.get(at)
        .and_then(|text| text.parse().ok())
        .unwrap_or(default)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = run(&args) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn run(args: &[String]) -> apochromatic_sheet::Result<()> {
    let file = Path::new(arg(args, 1));
    let start = Instant::now();
    let book = open_workbook(file)?;
    let opened = start.elapsed();
    let index = number(args, 2, u64::MAX);
    let index = if index == u64::MAX {
        book.first_visible().unwrap_or(0)
    } else {
        index as usize
    };
    match arg(args, 0) {
        "info" => {
            println!(
                "opened in {:.2} ms; {} sheets, active {}, 1904: {}",
                ms(opened),
                book.sheets().len(),
                book.active(),
                book.date1904()
            );
            for (at, info) in book.sheets().iter().enumerate().take(60) {
                let hidden = match info.visibility {
                    Visibility::Visible => "",
                    Visibility::Hidden => " [hidden]",
                    Visibility::VeryHidden => " [very hidden]",
                };
                println!(
                    "  {at}: {:?} {:?} tab {:?}{hidden}",
                    info.name, info.kind, info.tab_color
                );
            }
            if let Ok(sheet) = book.sheet(index) {
                println!("shape {:?}", sheet.shape());
                println!("layout {:?}", sheet.layout());
                println!("unshown {:?}", book.unshown(index)?);
            }
        }
        "rows" | "dump" => {
            let sheet = book.sheet(index)?;
            let first = number(args, 3, 0);
            let count = number(args, 4, 20);
            let columns = number(args, 5, 0) as u32..number(args, 6, 40) as u32;
            let mut block = Block::default();
            let begin = Instant::now();
            sheet.read(
                first..first + count,
                columns,
                &Cancel::default(),
                &mut block,
            )?;
            let took = begin.elapsed();
            let dump = arg(args, 0) == "dump";
            for cell in block.cells() {
                if dump {
                    println!(
                        "{}\t{}\t{}",
                        cell.row,
                        cell.column,
                        block.text(cell).replace('\n', "\\n")
                    );
                } else {
                    println!(
                        "{:>8} {:>3} {:?} s{} {:?}",
                        cell.row + 1,
                        cell.column,
                        cell.kind,
                        cell.style.0,
                        block.text(cell)
                    );
                }
            }
            eprintln!(
                "read {} rows in {:.2} ms, {} cells",
                block.rows().end - block.rows().start,
                ms(took),
                block.cells().len()
            );
        }
        "map" => {
            let sheet = book.sheet(index)?;
            let begin = Instant::now();
            sheet.map(&Cancel::default(), &mut |shape| {
                eprintln!("  {:.0}% {:?}", shape.progress * 100.0, shape.rows)
            })?;
            println!(
                "mapped in {:.1} ms: {:?}",
                ms(begin.elapsed()),
                sheet.shape()
            );
            println!(
                "layout merged {} widths {}",
                sheet.layout().merged.len(),
                sheet.layout().widths.len()
            );
            println!("unshown {:?}", book.unshown(index)?);
        }
        "find" => {
            let sheet = book.sheet(index)?;
            let text = arg(args, 3).to_owned();
            let begin = Instant::now();
            sheet.map(&Cancel::default(), &mut |_| {})?;
            let mapped = begin.elapsed();
            let begin = Instant::now();
            let mut hits = 0usize;
            let mut first = None;
            sheet.find(
                &Query {
                    text,
                    match_case: false,
                },
                &Cancel::default(),
                &mut |batch| {
                    hits += batch.len();
                    first = first.or(batch.first().copied());
                },
            )?;
            println!(
                "map {:.0} ms; find {:.0} ms: {hits} hits, first {first:?}",
                ms(mapped),
                ms(begin.elapsed())
            );
        }
        "bench" => bench(&book, index, opened)?,
        other => eprintln!("unknown command {other:?}"),
    }
    Ok(())
}

fn bench(
    book: &apochromatic_sheet::Workbook,
    index: usize,
    opened: Duration,
) -> apochromatic_sheet::Result<()> {
    println!("open {:.2} ms", ms(opened));
    let begin = Instant::now();
    let sheet = book.sheet(index)?;
    println!("sheet {:.2} ms", ms(begin.elapsed()));
    let mut block = Block::default();
    for round in 0..3 {
        let begin = Instant::now();
        sheet.read(0..60, 0..30, &Cancel::default(), &mut block)?;
        println!(
            "first 60 rows (try {round}) {:.2} ms ({} cells)",
            ms(begin.elapsed()),
            block.cells().len()
        );
    }
    let begin = Instant::now();
    sheet.map(&Cancel::default(), &mut |_| {})?;
    println!("map {:.0} ms {:?}", ms(begin.elapsed()), sheet.shape());
    let rows = sheet.shape().rows.rows();
    let mut times = Vec::new();
    let mut seed = 12345u64;
    for _ in 0..200 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let row = (seed >> 33) % rows.max(1);
        let begin = Instant::now();
        sheet.read(row..row + 50, 0..30, &Cancel::default(), &mut block)?;
        times.push(ms(begin.elapsed()));
    }
    times.sort_by(f64::total_cmp);
    println!(
        "jump best {:.2} median {:.2} worst {:.2} ms",
        times[0],
        times[times.len() / 2],
        times[times.len() - 1]
    );
    let begin = Instant::now();
    let mut hits = 0usize;
    sheet.find(
        &Query {
            text: "alpha 1".into(),
            match_case: false,
        },
        &Cancel::default(),
        &mut |batch| hits += batch.len(),
    )?;
    println!("find 'alpha 1' {:.0} ms, {hits} hits", ms(begin.elapsed()));
    Ok(())
}
