//! Times every file in a folder through the code the app opens it with.
//!
//! ```text
//! STRESS_DIR=<folder> cargo test -p apochromatic --lib stress_folder -- --ignored --nocapture
//! ```
//!
//! Each file runs in a fresh process (STRESS_RUNS times, default 3, so
//! medians and spread can be reported) and the test binary measures one
//! file in `stress_one`. STRESS_OUT names a folder that keeps each file's
//! display PNG and the result tables; STRESS_ONLY keeps the files whose
//! path contains any of its comma separated pieces. Window startup, GPU upload
//! and presentation are outside the timings. Build with
//! CARGO_PROFILE_DEV_OPT_LEVEL=2; HEIC and AVIF need heif.dll on PATH.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use prev_pdf::engine::{Engine, page_pixels};
use prev_pdf::geometry::PixelRect;
use prev_pdf::mupdf_engine::MupdfEngine;

use super::*;
use crate::filetype::{FileKind, detect_path};

const WARM_ROUNDS: usize = 10;
/// A PDF page is drawn to fit this many pixels, about a window at fit zoom.
const FIT_BOX: (f32, f32) = (1600.0, 1000.0);
const CHILD_TIMEOUT: Duration = Duration::from_secs(240);
/// The editor refuses text files larger than this, so they never open.
const LARGEST_TEXT: u64 = 32 * 1024 * 1024;
/// Extensions the stress folder holds that other work covers.
const SKIPPED: &[&str] = &["pptx", "ppsx", "potx", "pptm", "ppsm", "potm"];

/// What opening a file leaves on screen.
struct Shown {
    width: u32,
    height: u32,
    pixels: Bytes,
    frames: usize,
    note: String,
}

fn kind_name(kind: &Option<FileKind>) -> String {
    match kind {
        Some(FileKind::Image(format)) => format!("{format:?}"),
        Some(other) => format!("{other:?}"),
        None => "undetected".into(),
    }
}

fn open_once(path: &Path, kind: &FileKind) -> Result<Shown, String> {
    match kind {
        FileKind::Image(format) => raster(path, Source::Raster(*format)),
        FileKind::Svg => raster(path, Source::Svg),
        FileKind::Mermaid => raster(path, Source::Mermaid),
        FileKind::Comic => comic(path),
        FileKind::Pdf => pdf(path),
        FileKind::Markdown => text(path, crate::markdown::Kind::Markdown),
        FileKind::Text => text(path, crate::markdown::Kind::Text),
        FileKind::Presentation => Err("skipped".into()),
    }
}

fn raster(path: &Path, source: Source) -> Result<Shown, String> {
    let image = load(path, source)?;
    let vector = image.svg.as_ref().map(|svg| svg.render(1.).unwrap());
    let (width, height, pixels) = match vector {
        Some(frame) => (frame.width, frame.height, Bytes::from(frame.pixels)),
        None => (
            image.width,
            image.height,
            image.full.clone().ok_or("no pixels")?,
        ),
    };
    Ok(Shown {
        width,
        height,
        pixels,
        frames: image.frames.len().max(1),
        note: String::new(),
    })
}

fn comic(path: &Path) -> Result<Shown, String> {
    let comic = prev_image::cbz::Comic::open(path).map_err(|error| error.describe())?;
    let frame = comic.decode_page(0).map_err(|error| error.describe())?;
    let order: Vec<&str> = (0..comic.len().min(40))
        .filter_map(|index| comic.page_name(index))
        .collect();
    Ok(Shown {
        width: frame.width,
        height: frame.height,
        pixels: Bytes::from(frame.pixels),
        frames: comic.len(),
        note: format!("pages: {}", order.join(" | ")),
    })
}

fn pdf(path: &Path) -> Result<Shown, String> {
    let document = MupdfEngine
        .open(path)
        .map_err(|error| format!("{error:?}"))?;
    let pages = document
        .page_count()
        .map_err(|error| format!("{error:?}"))?;
    let _ = document.page_sizes();
    let _ = (0..pages)
        .map(|index| document.page_label(index))
        .collect::<Vec<_>>();
    let display = document.display(0).map_err(|error| format!("{error:?}"))?;
    let size = display.size();
    let scale = (FIT_BOX.0 / size.width.max(1.0))
        .min(FIT_BOX.1 / size.height.max(1.0))
        .clamp(0.05, 4.0);
    let (width, height) = page_pixels(size, scale);
    let bitmap = display
        .render(
            scale,
            PixelRect {
                x: 0,
                y: 0,
                width,
                height,
            },
        )
        .map_err(|error| format!("{error:?}"))?;
    Ok(Shown {
        width: bitmap.width,
        height: bitmap.height,
        pixels: Bytes::from(bitmap.pixels),
        frames: pages,
        note: format!("page 1 is {:.0}x{:.0} pt", size.width, size.height),
    })
}

fn text(path: &Path, kind: crate::markdown::Kind) -> Result<Shown, String> {
    use crate::markdown::{Editing, MarkdownWindow, Message};
    let size = std::fs::metadata(path).map_or(0, |meta| meta.len());
    if kind == crate::markdown::Kind::Text && size > LARGEST_TEXT {
        return Err("too large for the editor".into());
    }
    let (mut window, _) = MarkdownWindow::open(path.to_owned(), kind, Editing::default());
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let _ = window.update(Message::Loaded(Ok(text)));
    let (words, lines) = window.counts();
    Ok(Shown {
        width: 0,
        height: 0,
        pixels: Bytes::new(),
        frames: 1,
        note: format!("{lines} lines, {words} words"),
    })
}

fn median(times: &mut [f64]) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// Measures one file in this process and prints a `STRESS` line, then waits
/// for the parent to read the peak memory.
#[test]
#[ignore = "measures STRESS_FILE; run by stress_folder"]
fn stress_one() {
    let path = PathBuf::from(std::env::var_os("STRESS_FILE").expect("STRESS_FILE"));
    let kind = detect_path(&path).ok().flatten();
    let mut fields = vec![("kind", kind_name(&kind))];
    match kind.as_ref().map(|kind| (kind, measure(&path, kind))) {
        Some((_, Ok(done))) => fields.extend(done),
        Some((_, Err(error))) => fields.push(("error", error)),
        None => fields.push(("error", "not detected".into())),
    }
    let line: Vec<String> = fields
        .into_iter()
        .map(|(key, value)| format!("{key}={}", value.replace(['\t', '\n'], " ")))
        .collect();
    println!("STRESS\t{}", line.join("\t"));
    let _ = std::io::stdout().flush();
    let mut wait = String::new();
    while std::io::stdin().read_line(&mut wait).is_ok_and(|n| n > 0) {}
}

/// How soon a large photo shows its stand-in, if it has one.
fn stand_in(path: &Path, kind: &FileKind) -> Option<String> {
    let FileKind::Image(format) = kind else {
        return None;
    };
    let start = Instant::now();
    let shown = stages::load_first(path, Source::Raster(*format), 1400).ok()?;
    let time = millis(start.elapsed());
    let (width, height) = shown.stand_in?.size();
    Some(format!("{width}x{height} shown after {time:.0} ms"))
}

fn measure(path: &Path, kind: &FileKind) -> Result<Vec<(&'static str, String)>, String> {
    let start = Instant::now();
    let first = open_once(path, kind)?;
    let first_open = millis(start.elapsed());
    let mut opens = Vec::new();
    for _ in 0..WARM_ROUNDS {
        let start = Instant::now();
        let again = open_once(path, kind)?;
        opens.push(millis(start.elapsed()));
        drop(again);
    }
    let note = stand_in(path, kind).unwrap_or(first.note);
    let mut fields = vec![
        ("first_ms", format!("{first_open:.2}")),
        ("warm_ms", format!("{:.2}", median(&mut opens))),
        ("width", first.width.to_string()),
        ("height", first.height.to_string()),
        ("frames", first.frames.to_string()),
        ("note", note),
    ];
    if first.pixels.is_empty() {
        return Ok(fields);
    }
    let target = match std::env::var_os("STRESS_PNG") {
        Some(target) => PathBuf::from(target),
        None => std::env::temp_dir().join(format!("stress-{}.png", std::process::id())),
    };
    let transfer = matches!(kind, FileKind::Image(_)) && {
        let source = match kind {
            FileKind::Image(format) => Source::Raster(*format),
            _ => Source::Svg,
        };
        source.has_photo_metadata()
    };
    let mut exports = Vec::new();
    for _ in 0..=WARM_ROUNDS {
        let start = Instant::now();
        editor::export(
            path,
            transfer,
            &target,
            SaveFormat::Png,
            (first.width, first.height),
            &first.pixels,
        )?;
        exports.push(millis(start.elapsed()));
    }
    let first_export = exports[0];
    fields.push(("export_first_ms", format!("{first_export:.2}")));
    fields.push(("export_ms", format!("{:.2}", median(&mut exports[1..]))));
    if std::env::var_os("STRESS_PNG").is_none() {
        let _ = std::fs::remove_file(&target);
    }
    Ok(fields)
}

#[derive(Default, Clone)]
struct Sample {
    fields: std::collections::BTreeMap<String, String>,
    peak_mib: f64,
}

impl Sample {
    fn number(&self, key: &str) -> Option<f64> {
        self.fields.get(key)?.parse().ok()
    }
}

fn peak_mib(pid: u32) -> f64 {
    #[cfg(windows)]
    {
        let script = format!("(Get-Process -Id {pid}).PeakWorkingSet64");
        Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .output()
            .ok()
            .and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|text| text.trim().parse::<f64>().ok())
            .map_or(0.0, |bytes| bytes / 1048576.0)
    }
    #[cfg(not(windows))]
    {
        std::fs::read_to_string(format!("/proc/{pid}/status"))
            .ok()
            .and_then(|status| {
                let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
                line.split_whitespace().nth(1)?.parse::<f64>().ok()
            })
            .map_or(0.0, |kib| kib / 1024.0)
    }
}

fn run_child(path: &Path, png: Option<&Path>) -> Sample {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--ignored",
            "--exact",
            "image::window::stress::stress_one",
            "--nocapture",
        ])
        .env("STRESS_FILE", path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(png) = png {
        command.env("STRESS_PNG", png);
    }
    let mut child = command.spawn().expect("start the measuring process");
    let stdout = child.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
        {
            if line.starts_with("STRESS\t") && sender.send(line).is_err() {
                break;
            }
        }
    });
    let mut sample = Sample::default();
    match receiver.recv_timeout(CHILD_TIMEOUT) {
        Ok(line) => {
            for pair in line.split('\t').skip(1) {
                if let Some((key, value)) = pair.split_once('=') {
                    sample.fields.insert(key.to_owned(), value.to_owned());
                }
            }
            sample.peak_mib = peak_mib(child.id());
        }
        Err(_) => {
            let message = match child.try_wait() {
                Ok(Some(status)) => format!("process ended early: {status}"),
                _ => "timed out".into(),
            };
            sample.fields.insert("error".into(), message);
        }
    }
    drop(child.stdin.take());
    let _ = child.kill();
    let _ = child.wait();
    sample
}

fn files_in(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "Sources") {
                files_in(&path, found);
            }
        } else {
            let extension = path
                .extension()
                .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !SKIPPED.contains(&extension.as_str()) {
                found.push(path);
            }
        }
    }
}

struct Row {
    name: String,
    kind: String,
    size_kib: u64,
    samples: Vec<Sample>,
}

impl Row {
    fn ok(&self) -> Vec<&Sample> {
        self.samples
            .iter()
            .filter(|sample| !sample.fields.contains_key("error") && !sample.fields.is_empty())
            .collect()
    }

    fn median_of(&self, key: &str) -> Option<f64> {
        let mut values: Vec<f64> = self.ok().iter().filter_map(|s| s.number(key)).collect();
        (!values.is_empty()).then(|| median(&mut values))
    }

    /// Whether the runs disagree by more than 30 percent of their median.
    fn varies(&self, key: &str) -> bool {
        let values: Vec<f64> = self.ok().iter().filter_map(|s| s.number(key)).collect();
        let (Some(low), Some(high)) = (
            values.iter().copied().reduce(f64::min),
            values.iter().copied().reduce(f64::max),
        ) else {
            return false;
        };
        let mut sorted = values.clone();
        let middle = median(&mut sorted);
        values.len() > 1 && middle > 0.0 && (high - low) / middle > 0.3
    }

    fn text(&self, key: &str) -> String {
        self.ok()
            .first()
            .and_then(|s| s.fields.get(key).cloned())
            .unwrap_or_default()
    }

    fn peak(&self) -> f64 {
        self.ok().iter().map(|s| s.peak_mib).fold(0.0, f64::max)
    }

    fn error(&self) -> Option<String> {
        self.samples
            .iter()
            .find_map(|sample| sample.fields.get("error").cloned())
    }
}

fn cell(value: Option<f64>, flag: bool) -> String {
    match value {
        Some(value) => format!("{value:.1}{}", if flag { "*" } else { "" }),
        None => "-".into(),
    }
}

fn table(rows: &[&Row]) -> String {
    let mut out = String::from(
        "| File | Kind | KiB | Pixels | Frames or pages | First open ms | Warm ms | Export ms | Peak MiB |\n|---|---|---:|---|---:|---:|---:|---:|---:|\n",
    );
    for row in rows {
        if let Some(error) = row.error().filter(|_| row.ok().is_empty()) {
            out += &format!(
                "| {} | {} | {} | | | FAILED: {error} | | | |\n",
                row.name, row.kind, row.size_kib
            );
            continue;
        }
        let pixels = match (row.text("width").as_str(), row.text("height").as_str()) {
            ("0", _) | ("", _) => row.text("note"),
            (w, h) => format!("{w}x{h}"),
        };
        out += &format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {:.0} |\n",
            row.name,
            row.kind,
            row.size_kib,
            pixels,
            row.text("frames"),
            cell(row.median_of("first_ms"), row.varies("first_ms")),
            cell(row.median_of("warm_ms"), row.varies("warm_ms")),
            cell(row.median_of("export_ms"), row.varies("export_ms")),
            row.peak(),
        );
    }
    out
}

/// Runs every file under STRESS_DIR in its own process and prints the tables.
#[test]
#[ignore = "requires STRESS_DIR and an optimized build"]
fn stress_folder() {
    let folder = PathBuf::from(std::env::var_os("STRESS_DIR").expect("STRESS_DIR"));
    let runs: usize = std::env::var("STRESS_RUNS")
        .ok()
        .and_then(|runs| runs.parse().ok())
        .unwrap_or(3);
    let only = std::env::var("STRESS_ONLY").ok();
    let out = std::env::var_os("STRESS_OUT").map(PathBuf::from);
    if let Some(out) = &out {
        std::fs::create_dir_all(out.join("png")).unwrap();
    }
    let mut files = Vec::new();
    files_in(&folder, &mut files);
    let mut rows = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&folder).unwrap_or(&path);
        let name = relative.to_string_lossy().replace('\\', "/");
        if only
            .as_ref()
            .is_some_and(|only| !only.split(',').any(|piece| name.contains(piece)))
        {
            continue;
        }
        let kind = kind_name(&detect_path(&path).ok().flatten());
        let png = out.as_ref().map(|out| {
            let stem = path.file_name().unwrap().to_string_lossy();
            out.join("png").join(format!("{stem}.png"))
        });
        let samples = (0..runs)
            .map(|_| run_child(&path, png.as_deref()))
            .collect();
        let row = Row {
            name: format!(
                "{}/{}",
                name.get(..2).unwrap_or_default(),
                name.rsplit('/').next().unwrap_or(&name)
            ),
            kind,
            size_kib: std::fs::metadata(&path).map_or(0, |meta| meta.len() / 1024),
            samples,
        };
        eprintln!(
            "{:<48} first {:>9} export {:>9} peak {:>6.0}",
            row.name,
            cell(row.median_of("first_ms"), row.varies("first_ms")),
            cell(row.median_of("export_ms"), row.varies("export_ms")),
            row.peak()
        );
        rows.push(row);
    }
    let key = |row: &Row, name: &str| row.median_of(name).unwrap_or(f64::MAX);
    let mut by_open: Vec<&Row> = rows.iter().collect();
    by_open.sort_by(|a, b| key(b, "first_ms").total_cmp(&key(a, "first_ms")));
    let mut by_export: Vec<&Row> = rows
        .iter()
        .filter(|r| r.median_of("export_ms").is_some())
        .collect();
    by_export.sort_by(|a, b| key(b, "export_ms").total_cmp(&key(a, "export_ms")));
    let report = format!(
        "## By first open (slowest first; * varies over 30% between runs)\n\n{}\n## By export\n\n{}",
        table(&by_open),
        table(&by_export)
    );
    println!("{report}");
    if let Some(out) = out {
        std::fs::write(out.join("results.md"), report).unwrap();
    }
}
