//! Writing a sheet out as CSV, a few rows at a time, so a sheet of any size
//! takes no more memory than its longest cells.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use apochromatic_sheet::{Block, Cancel, Count, Error, Sheet, WHOLE_CHARS};

/// Rows read at once.
const ROWS: u64 = 128;
const TELL_EVERY: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Cancelled,
    /// The file named is the one the sheet is read from.
    SameFile,
    /// A cell is longer than is read, and would be written cut short.
    TooLong,
    Other(String),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Cancelled => Self::Cancelled,
            error => Self::Other(error.to_string()),
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::Other(error.to_string())
    }
}

/// Writes what `sheet` shows to `target`, as UTF-8 with commas and the line
/// ends of the standard. The rows go to a file beside it that takes its name
/// when all of them are there, so a failure leaves what was there before.
pub fn to_csv(
    sheet: &dyn Sheet,
    source: &Path,
    target: &Path,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    let same = match (source.canonicalize(), target.canonicalize()) {
        (Ok(source), Ok(target)) => source == target,
        _ => false,
    };
    if same {
        return Err(Failure::SameFile);
    }
    let part = beside(target);
    let result = File::create_new(&part)
        .map_err(Failure::from)
        .and_then(|file| {
            let mut out = BufWriter::with_capacity(1 << 16, file);
            write_rows(sheet, &mut out, cancel, progress)?;
            out.flush()?;
            Ok(())
        })
        .and_then(|()| std::fs::rename(&part, target).map_err(Failure::from));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn beside(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    let moment = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    name.push(format!(".{}-{moment}.part", std::process::id()));
    target.with_file_name(name)
}

/// Waits for the row count, which the window's own thread is finding.
fn counted(sheet: &dyn Sheet, cancel: &Cancel) -> Result<(), Failure> {
    while !matches!(sheet.shape().rows, Count::Exact(_)) {
        cancel.check()?;
        match sheet.map(cancel, &mut |_| {}) {
            Ok(()) => break,
            // Another thread is at it.
            Err(Error::Unsupported(_)) => std::thread::sleep(Duration::from_millis(40)),
            // The rows before the damage are written; the window says that the
            // file breaks off.
            Err(Error::Damaged(_)) if sheet.shape().rows.rows() > 0 => break,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn write_rows(
    sheet: &dyn Sheet,
    out: &mut impl Write,
    cancel: &Cancel,
    progress: &mut dyn FnMut(f32),
) -> Result<(), Failure> {
    counted(sheet, cancel)?;
    let shape = sheet.shape();
    let (rows, columns) = (shape.rows.rows(), shape.columns);
    let layout = sheet.layout();
    if !layout.fields.is_empty() {
        for (at, field) in layout.fields.iter().enumerate() {
            if at > 0 {
                out.write_all(b",")?;
            }
            write_field(out, &field.name)?;
        }
        out.write_all(b"\r\n")?;
    }
    let mut block = Block::default();
    let mut told = Instant::now();
    let mut row = 0;
    while row < rows {
        let end = (row + ROWS).min(rows);
        sheet.read_whole(row..end, 0..columns, cancel, &mut block)?;
        for line in row..end {
            let mut next = 0;
            for cell in block.row(line) {
                let text = block.text(cell);
                if text.len() > WHOLE_CHARS && text.chars().count() > WHOLE_CHARS {
                    return Err(Failure::TooLong);
                }
                while next < cell.column {
                    out.write_all(b",")?;
                    next += 1;
                }
                write_field(out, text)?;
            }
            while next + 1 < columns {
                out.write_all(b",")?;
                next += 1;
            }
            out.write_all(b"\r\n")?;
        }
        row = end;
        if told.elapsed() >= TELL_EVERY {
            told = Instant::now();
            progress((row as f64 / rows as f64) as f32);
        }
    }
    Ok(())
}

fn write_field(out: &mut impl Write, text: &str) -> std::io::Result<()> {
    if !text.contains([',', '"', '\n', '\r']) {
        return out.write_all(text.as_bytes());
    }
    out.write_all(b"\"")?;
    for (at, piece) in text.split('"').enumerate() {
        if at > 0 {
            out.write_all(b"\"\"")?;
        }
        out.write_all(piece.as_bytes())?;
    }
    out.write_all(b"\"")
}

#[cfg(test)]
mod tests {
    use apochromatic_sheet::{DelimitedOptions, open_delimited};

    use super::*;

    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn a_sheet_is_written_as_the_standard_says() {
        let folder = folder();
        let source = folder.path().join("a.tsv");
        std::fs::write(&source, "a\tb,c\td\n1\t\t\"x \"\"y\"\"\nz\"\n\tlast\n").unwrap();
        let sheet = open_delimited(&source, DelimitedOptions::default()).unwrap();
        let target = folder.path().join("out.csv");
        std::fs::write(&target, "old").unwrap();
        let cancel = Cancel::default();
        to_csv(&*sheet, &source, &target, &cancel, &mut |_| {}).unwrap();
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            "a,\"b,c\",d\r\n1,,\"x \"\"y\"\"\nz\"\r\n,last,\r\n"
        );
        // Not over the file it is reading, and nothing is left when stopped.
        let refused = to_csv(&*sheet, &source, &source, &cancel, &mut |_| {});
        assert_eq!(refused, Err(Failure::SameFile));
        cancel.cancel();
        let stopped = to_csv(&*sheet, &source, &target, &cancel, &mut |_| {});
        assert_eq!(stopped, Err(Failure::Cancelled));
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
    }
}
