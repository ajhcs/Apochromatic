//! Times the sheet engine on a file: `cargo run --release -p apochromatic-sheet --example
//! sheet_check -- FILE [SEARCH TEXT] [SHEET]`.
//!
//! `-- --dump FILE [SHEET] [END] [START]` prints the columns and cells instead, one
//! to a line, to compare with another reader: row, column, kind, text.
//!
//! Prints the time to open, to the first rows, to map the whole file and its
//! speed, 100 random jumps (median and worst), a search, and the peak memory
//! the process used above what it held before the file was opened. The file's
//! kind is told by its name. Run it twice to see the system's cache at work.

use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use apochromatic_sheet::{
    Block, Cancel, Column, Count, DelimitedOptions, Hit, NamedSheet, Query, Sheet, open_delimited,
    open_dta, open_parquet, open_por, open_sav, open_workbook,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: sheet_check FILE [SEARCH TEXT] [SHEET]");
        std::process::exit(2);
    };
    if path == "--dump" {
        let path = args.next().unwrap_or_default();
        let number = |text: Option<String>| text.and_then(|text| text.parse().ok());
        let index = number(args.next()).unwrap_or(0);
        if let Err(error) = dump(
            Path::new(&path),
            index as usize,
            number(args.next()),
            number(args.next()).unwrap_or(0),
        ) {
            println!("failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    let needle = args.next().unwrap_or_else(|| "zzzz-not-there".into());
    let index = args.next().and_then(|text| text.parse().ok());
    let path = Path::new(&path);
    let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
    let before = peak_memory();
    let started = Instant::now();
    let sheet = match open(path, index.unwrap_or(0)) {
        Ok(sheet) => sheet,
        Err(error) => {
            println!("open failed: {error}");
            std::process::exit(1);
        }
    };
    println!("file: {} ({:.1} MB)", path.display(), size as f64 / 1e6);
    println!("open: {}", ms(started.elapsed()));

    let started = Instant::now();
    let mut block = Block::default();
    let shape = sheet.shape();
    let width = shape.columns.min(30);
    let first = sheet.read(0..50, 0..width, &Cancel::default(), &mut block);
    println!(
        "first rows: {} (read {} cells; {first:?})",
        ms(started.elapsed()),
        block.cells().len()
    );

    let started = Instant::now();
    let mut ticks = 0;
    let mapped = sheet.map(&Cancel::default(), &mut |_| ticks += 1);
    let took = started.elapsed();
    let shape = sheet.shape();
    println!(
        "map: {} = {:.2} GB/s ({mapped:?}, {} columns, rows {:?})",
        ms(took),
        size as f64 / 1e9 / took.as_secs_f64().max(1e-9),
        shape.columns,
        shape.rows
    );

    let rows = shape.rows.rows().max(1);
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut times = Vec::new();
    for _ in 0..100 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let row = seed % rows;
        let started = Instant::now();
        let _ = sheet.read(row..row + 50, 0..width, &Cancel::default(), &mut block);
        times.push(started.elapsed());
    }
    times.sort();
    println!(
        "100 jumps: median {}, worst {}",
        ms(times[times.len() / 2]),
        ms(times[times.len() - 1])
    );

    let started = Instant::now();
    let mut hits = 0_u64;
    let mut first_hit: Option<Hit> = None;
    let query = Query {
        text: needle.clone(),
        match_case: false,
    };
    let found = sheet.find(&query, &Cancel::default(), &mut |batch| {
        hits += batch.len() as u64;
        first_hit = first_hit.or(batch.first().copied());
    });
    println!(
        "find {needle:?}: {} = {:.2} GB/s ({hits} hits, first {first_hit:?}, {found:?})",
        ms(started.elapsed()),
        size as f64 / 1e9 / started.elapsed().as_secs_f64().max(1e-9)
    );
    match (before, peak_memory()) {
        (Some(before), Some(peak)) => {
            println!(
                "peak memory above start: {:.1} MB",
                peak.saturating_sub(before) as f64 / 1e6
            );
        }
        _ => println!("peak memory: not measured on this system"),
    }
    if let Count::Exact(rows) = shape.rows {
        println!("rows: {rows}");
    }
}

fn open(path: &Path, index: usize) -> apochromatic_sheet::Result<std::sync::Arc<dyn Sheet>> {
    let sheet = sheets(path)?.into_iter().nth(index);
    sheet
        .map(|sheet| sheet.sheet)
        .ok_or_else(|| apochromatic_sheet::Error::Damaged("no sheets".into()))
}

fn sheets(path: &Path) -> apochromatic_sheet::Result<Vec<NamedSheet>> {
    let ending = path.extension().map(|ending| ending.to_ascii_lowercase());
    match ending.as_ref().and_then(|ending| ending.to_str()) {
        Some("parquet") => open_parquet(path),
        Some("sav" | "zsav") => open_sav(path),
        Some("xls" | "xlsb" | "xlsx" | "xlsm") => {
            let book = open_workbook(path)?;
            let sheets = book.sheets().iter().enumerate();
            Ok(sheets
                .filter_map(|(at, info)| {
                    Some(NamedSheet {
                        name: info.name.clone(),
                        sheet: book.sheet(at).ok()?,
                    })
                })
                .collect())
        }
        Some("por") => open_por(path),
        Some("dta") => open_dta(path),
        _ => Ok(vec![NamedSheet {
            name: String::new(),
            sheet: open_delimited(path, DelimitedOptions::default())?,
        }]),
    }
}

fn dump(
    path: &Path,
    index: usize,
    rows: Option<u64>,
    first: u64,
) -> apochromatic_sheet::Result<()> {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let cancel = Cancel::default();
    let sheets = sheets(path)?;
    for (at, sheet) in sheets.iter().enumerate() {
        let _ = writeln!(out, "# sheet {at}: {}", sheet.name);
    }
    let Some(NamedSheet { sheet, .. }) = sheets.get(index) else {
        return Ok(());
    };
    for (at, field) in sheet.layout().fields.iter().enumerate() {
        let _ = writeln!(
            out,
            "# column {at}\t{}\t{}\t{}",
            field.name, field.label, field.kind
        );
    }
    sheet.map(&cancel, &mut |_| {})?;
    let end = rows.unwrap_or_else(|| sheet.shape().rows.rows());
    let mut block = Block::default();
    for start in (first..end).step_by(1000) {
        sheet.read(
            start..end.min(start + 1000),
            0..Column::MAX,
            &cancel,
            &mut block,
        )?;
        for cell in block.cells() {
            let text = block.text(cell).replace('\\', "\\\\").replace('\n', "\\n");
            let text = text.replace('\t', "\\t").replace('\r', "\\r");
            let _ = writeln!(
                out,
                "{}\t{}\t{:?}\t{text}",
                cell.row, cell.column, cell.kind
            );
        }
    }
    Ok(())
}

fn ms(time: Duration) -> String {
    format!("{:.2} ms", time.as_secs_f64() * 1e3)
}

/// The most memory the process has held at once, in bytes. Asked of the
/// system by a helper program, as the library forbids the calls that would
/// do it here.
#[cfg(windows)]
fn peak_memory() -> Option<u64> {
    let script = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// The most memory the process has held at once, in bytes.
#[cfg(target_os = "linux")]
fn peak_memory() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    Some(line.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn peak_memory() -> Option<u64> {
    None
}
