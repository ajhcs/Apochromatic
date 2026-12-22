//! Runs a PostScript program on a thread of its own, and hands over each
//! page as a one page PDF as soon as the program has shown it.
//!
//! The file is a program, and not a trusted one. It reaches no file but the
//! start-up files, no network and no environment, and it is stopped when a
//! page takes too long or the program takes too much memory.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use stet_core::context::Context;
use stet_core::device::{ClipParams, FillParams, ImageParams, OutputDevice, StrokeParams};
use stet_core::dict::DictKey;
use stet_core::display_list::DisplayList;
use stet_core::error::PsError;
use stet_core::file_access::FileAccess;
use stet_core::file_store::FilterKind;
use stet_core::geometry::{Matrix, PsPath};
use stet_core::object::{EntityId, ObjFlags, PsObject, PsValue};
use stet_engine::eval::{exec_sync, parse_and_exec};
use stet_pdf::PdfDevice;

use super::fonts;
use super::marks::{self, Note};

/// Fine enough that a program that rounds to whole dots places everything
/// where it should be.
const DPI: f64 = 600.0;
/// Time to finish the page a program was stopped in.
const LAST_PAGE_TIME: Duration = Duration::from_secs(2);
/// Strings and arrays of the program, in bytes.
const MAX_STRINGS: usize = 512 << 20;
const MEMORY_CHECKS: Duration = Duration::from_millis(20);
/// The longest side a PDF page may have, in points.
pub(super) const MAX_SIDE: f64 = 14_400.0;
const MAX_PAGES: usize = 20_000;
const MAX_PDF_BYTES: usize = 512 << 20;
/// Samples of one image: A3 at 600 dpi in color fits.
const MAX_SAMPLES: u64 = 256 << 20;
const MAX_COLUMNS: i32 = 100_000;
/// The interpreter calls itself up to 100 levels deep.
const STACK: usize = 64 << 20;

#[derive(Clone, Copy)]
pub(super) struct Limits {
    /// Time for one page.
    pub page: Duration,
    /// Time for all of them.
    pub total: Duration,
    /// Memory the process may gain while the program runs.
    pub memory: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            page: Duration::from_secs(20),
            total: Duration::from_secs(600),
            memory: 1536 << 20,
        }
    }
}

/// What to draw a page on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Sheet {
    pub width: f64,
    pub height: f64,
    /// The place in the program's coordinates of the lower left corner, of
    /// a picture meant to be placed on a page (EPS).
    pub corner: Option<(f64, f64)>,
}

pub(super) struct Page {
    pub pdf: Vec<u8>,
    pub width: f32,
    pub height: f32,
}

pub(super) enum Event {
    Page(Page),
    Note(Note),
    End(Ending),
}

#[derive(Default)]
pub(super) struct Ending {
    /// Why the program ended before its time.
    pub error: Option<String>,
    /// Fonts drawn with another.
    pub replaced: Vec<String>,
}

/// What stopped the program from outside.
const RUNNING: u8 = 0;
const CLOSED: u8 = 1;
const OUT_OF_MEMORY: u8 = 2;
const OUT_OF_TIME: u8 = 3;
const TOO_MANY_PAGES: u8 = 4;

/// Stops the program when dropped.
pub(super) struct Running {
    stop: Arc<Stop>,
}

struct Stop {
    flag: Arc<AtomicBool>,
    reason: AtomicU8,
    done: AtomicBool,
}

impl Stop {
    fn now(&self, reason: u8) {
        let _ = self
            .reason
            .compare_exchange(RUNNING, reason, Ordering::Relaxed, Ordering::Relaxed);
        self.flag.store(true, Ordering::Relaxed);
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.now(CLOSED);
    }
}

pub(super) fn start(
    program: Vec<u8>,
    sheet: Sheet,
    limits: Limits,
    events: Sender<Event>,
) -> std::io::Result<Running> {
    // One way and for the whole process, which has no other use of stet.
    stet_fonts::host::deny_host_access();
    let stop = Arc::new(Stop {
        flag: Arc::default(),
        reason: AtomicU8::new(RUNNING),
        done: AtomicBool::new(false),
    });
    let running = Running {
        stop: Arc::clone(&stop),
    };
    let watched = Arc::clone(&stop);
    std::thread::Builder::new()
        .name("postscript memory".into())
        .spawn(move || watch_memory(&watched, limits.memory))?;
    std::thread::Builder::new()
        .name("postscript".into())
        .stack_size(STACK)
        .spawn(move || {
            let ending = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(&program, sheet, limits, &stop, events.clone())
            }))
            .unwrap_or_else(|_| Ending {
                error: Some("the interpreter failed".into()),
                ..Ending::default()
            });
            stop.done.store(true, Ordering::Relaxed);
            let _ = events.send(Event::End(ending));
        })?;
    Ok(running)
}

/// The interpreter counts its strings and arrays, but not paths, names,
/// dictionaries or what is drawn, so the process is measured as well.
fn watch_memory(stop: &Stop, most: usize) {
    let used = || memory_stats::memory_stats().map_or(0, |stats| stats.physical_mem);
    let before = used();
    while !stop.done.load(Ordering::Relaxed) {
        if used().saturating_sub(before) > most {
            // Once: the page it was at is still finished.
            return stop.now(OUT_OF_MEMORY);
        }
        std::thread::sleep(MEMORY_CHECKS);
    }
}

/// What the replaced operators need, which can carry no state themselves.
struct Job {
    events: Sender<Event>,
    stop: Arc<Stop>,
    /// Pages shown and not made yet.
    shown: Vec<Shown>,
    pages: usize,
    bytes: usize,
    ends: Instant,
    page_time: Duration,
}

struct Shown {
    list: DisplayList,
    pixels: (u32, u32),
    points: (f64, f64),
}

thread_local! {
    static JOB: RefCell<Option<Job>> = const { RefCell::new(None) };
}

fn with_job<T>(work: impl FnOnce(&mut Job) -> T) -> Option<T> {
    JOB.with_borrow_mut(|job| job.as_mut().map(work))
}

fn run(
    program: &[u8],
    sheet: Sheet,
    limits: Limits,
    stop: &Arc<Stop>,
    events: Sender<Event>,
) -> Ending {
    let mut ctx = Context::new();
    ctx.file_access = FileAccess::Safer;
    ctx.max_local_vm = MAX_STRINGS;
    ctx.exec_sync_fn = Some(exec_sync);
    stet_ops::build_system_dict(&mut ctx);
    fonts::register(&mut ctx.files);
    ctx.font_resource_path = Some("Font".into());
    let printed = Printed::default();
    ctx.stdout = Box::new(printed.clone());
    if let Err(error) = start_up(&mut ctx) {
        return Ending {
            error: Some(format!("the interpreter did not start: {error}")),
            ..Ending::default()
        };
    }
    stet_ops::register_pdf_authoring_ops(&mut ctx);
    replace_operators(&mut ctx);
    JOB.set(Some(Job {
        events,
        stop: Arc::clone(stop),
        shown: Vec::new(),
        pages: 0,
        bytes: 0,
        ends: Instant::now() + limits.total,
        page_time: limits.page,
    }));
    ctx.interrupt_flag = Some(Arc::clone(&stop.flag));
    ctx.set_timeout(Some(limits.page));
    ctx.output_path = Some("page".into());
    ctx.device_factory = Some(Box::new(|width, height| {
        Box::new(Recorder {
            pixels: (width, height),
            points: (
                f64::from(width) * 72.0 / DPI,
                f64::from(height) * 72.0 / DPI,
            ),
        })
    }));

    let result = draw(&mut ctx, program, sheet, stop);
    let error = match stop.reason.load(Ordering::Relaxed) {
        OUT_OF_MEMORY => Some("it needs too much memory".to_owned()),
        OUT_OF_TIME => Some("it takes too long".to_owned()),
        TOO_MANY_PAGES => Some("it has too many pages".to_owned()),
        CLOSED => None,
        _ => result.err().map(|error| describe(&ctx, &error)),
    };
    JOB.set(None);
    Ending {
        error,
        replaced: printed.replaced_fonts(),
    }
}

/// Runs stet's start-up files, as its own `init.rs` does.
fn start_up(ctx: &mut Context) -> Result<(), PsError> {
    ctx.d_stack.truncate(1);
    ctx.initializing = true;
    ctx.vm_alloc_mode = true;
    parse_and_exec(ctx, b"(resources/Init/sysdict.ps) run")?;
    if ctx.d_stack.len() < 3 {
        return Err(PsError::Undefined);
    }
    for (name, field) in [
        (&b"$error"[..], 0),
        (b"errordict", 1),
        (b"FontDirectory", 2),
        (b"userdict", 3),
        (b"globaldict", 4),
    ] {
        let key = DictKey::Name(ctx.names.intern(name));
        let Some(PsValue::Dict(dict)) = ctx.dicts.get(ctx.systemdict, &key).map(|o| o.value) else {
            continue;
        };
        match field {
            0 => ctx.dollar_error = dict,
            1 => ctx.errordict = dict,
            2 => ctx.font_directory = dict,
            3 => ctx.userdict = dict,
            _ => ctx.globaldict = dict,
        }
    }
    ctx.vm_alloc_mode = false;
    ctx.initializing = false;
    ctx.dicts
        .set_access(ctx.systemdict, ObjFlags::ACCESS_READ_ONLY);
    Ok(())
}

fn draw(ctx: &mut Context, program: &[u8], sheet: Sheet, stop: &Stop) -> Result<(), PsError> {
    ctx.vm_save();
    let device = format!(
        "<< /PageSize [{} {}] /HWResolution [{DPI} {DPI}] /.IsPageDevice true \
         /Install {{}} bind /BeginPage {{pop}} bind \
         /EndPage {{exch pop 2 ne}} bind /PageCount 0 >> setpagedevice",
        sheet.width, sheet.height
    );
    ctx.allow_ps_resolution = true;
    let ready = parse_and_exec(ctx, device.as_bytes());
    ctx.allow_ps_resolution = false;
    ready?;
    // What a printer is asked, and stet leaves out.
    parse_and_exec(ctx, b"statusdict /pagecount {0} bind put")?;
    if let Some((x, y)) = sheet.corner {
        parse_and_exec(ctx, format!("{} {} translate", -x, -y).as_bytes())?;
    }
    let before = ctx.showpage_count;
    let mut result = finished(ctx, program);
    // Everything painted is worth showing: a picture need not end its page,
    // and a program cut short has drawn something.
    // Being stopped from outside looks like `quit`.
    let quit = match stop.reason.load(Ordering::Relaxed) {
        RUNNING => matches!(result, Err(PsError::Quit)),
        reason => reason == CLOSED,
    };
    let unshown = ctx.showpage_count == before || result.is_err();
    if unshown && !quit && !ctx.display_list.elements().is_empty() {
        ctx.o_stack.clear();
        ctx.e_stack.clear();
        ctx.loops.clear();
        ctx.set_timeout(Some(LAST_PAGE_TIME));
        if let Some(flag) = &ctx.interrupt_flag {
            flag.store(false, Ordering::Relaxed);
        }
        let last = parse_and_exec(ctx, b"systemdict /showpage get exec");
        result = result.and(last);
    }
    send_pages(ctx)?;
    result
}

/// Runs the program to its end. `quit` is an end like any other.
fn finished(ctx: &mut Context, program: &[u8]) -> Result<(), PsError> {
    match parse_and_exec(ctx, program) {
        Err(PsError::Stop) if !ctx.newerror() => Ok(()),
        result => result,
    }
}

fn describe(ctx: &Context, error: &PsError) -> String {
    match error {
        PsError::Timeout => "it takes too long".into(),
        PsError::Stop => {
            let name = ctx.error_name().unwrap_or_else(|| "error".into());
            match ctx.error_command() {
                Some(command) => format!("{name} in {command}"),
                None => name,
            }
        }
        error => error.to_string(),
    }
}

type Operator = fn(&mut Context) -> Result<(), PsError>;

/// Operators that do more here, or less, than stet's own.
const OPERATORS: [(&str, Operator); 11] = [
    ("showpage", |ctx| {
        stet_ops::paint_ops::op_showpage(ctx)?;
        send_pages(ctx)
    }),
    ("copypage", |ctx| {
        stet_ops::device_ops::op_copypage(ctx)?;
        send_pages(ctx)
    }),
    (".showpage_continue", |ctx| {
        stet_ops::device_ops::op_showpage_continue(ctx)?;
        send_pages(ctx)
    }),
    (".copypage_continue", |ctx| {
        stet_ops::device_ops::op_copypage_continue(ctx)?;
        send_pages(ctx)
    }),
    ("pdfmark", pdfmark),
    ("filter", filter),
    ("image", |ctx| {
        check_image(ctx, 5)?;
        stet_ops::image_ops::op_image(ctx)
    }),
    ("imagemask", |ctx| {
        check_image(ctx, 5)?;
        stet_ops::image_ops::op_imagemask(ctx)
    }),
    ("colorimage", |ctx| {
        let sources = match (ctx.o_stack.peek(0)?.value, ctx.o_stack.peek(1)?.value) {
            (PsValue::Int(colors @ 1..=4), PsValue::Bool(true)) => colors as usize,
            _ => 1,
        };
        check_image(ctx, 6 + sources)?;
        stet_ops::image_ops::op_colorimage(ctx)
    }),
    ("readstring", |ctx| {
        check_jpeg(ctx, 1)?;
        stet_ops::file_ops::op_readstring(ctx)
    }),
    ("read", |ctx| {
        check_jpeg(ctx, 0)?;
        stet_ops::file_ops::op_read(ctx)
    }),
];

fn replace_operators(ctx: &mut Context) {
    for (name, func) in OPERATORS {
        let name = ctx.names.intern(name.as_bytes());
        for entry in &mut ctx.operators {
            if entry.name == name {
                entry.func = func;
            }
        }
    }
}

/// Makes the pages shown since the last call, and gives the next page its
/// time.
fn send_pages(ctx: &mut Context) -> Result<(), PsError> {
    let shown = with_job(|job| std::mem::take(&mut job.shown)).unwrap_or_default();
    for shown in shown {
        let (width, height) = shown.points;
        let (width, height) = (width.clamp(1.0, MAX_SIDE), height.clamp(1.0, MAX_SIDE));
        let mut device = PdfDevice::in_memory(shown.pixels.0, shown.pixels.1, DPI);
        device.set_page_size_in_points(width, height);
        let pdf = device
            .replay_and_show(shown.list, "page")
            .ok()
            .and_then(|()| device.take_pdf_bytes_with_context(ctx))
            .unwrap_or_default();
        let left = with_job(|job| {
            job.pages += 1;
            job.bytes = job.bytes.saturating_add(pdf.len());
            let _ = job.events.send(Event::Page(Page {
                pdf,
                width: width as f32,
                height: height as f32,
            }));
            // The interpreter looks at the clock only now and then, less
            // often than a program can show empty pages.
            if job.pages >= MAX_PAGES || job.bytes >= MAX_PDF_BYTES {
                job.stop.now(TOO_MANY_PAGES);
            } else if Instant::now() >= job.ends {
                job.stop.now(OUT_OF_TIME);
            }
            job.page_time
        });
        ctx.set_timeout(left);
    }
    Ok(())
}

fn pdfmark(ctx: &mut Context) -> Result<(), PsError> {
    let points = 72.0 / DPI;
    let scale = Matrix::new(points, 0.0, 0.0, points, 0.0, 0.0);
    let here = scale.concat(&ctx.gstate.ctm);
    let sheet = scale.concat(&ctx.gstate.default_ctm);
    let page = with_job(|job| job.pages).unwrap_or_default();
    if let Some(note) = marks::pdfmark(ctx, page, &here, &sheet)? {
        with_job(|job| {
            let _ = job.events.send(Event::Note(note));
        });
    }
    Ok(())
}

/// JBIG2 and JPEG 2000 are not PostScript; the interpreter has them for PDF,
/// and their pictures say their own size.
fn filter(ctx: &mut Context) -> Result<(), PsError> {
    let PsValue::Name(name) = ctx.o_stack.peek(0)?.value else {
        return Err(PsError::TypeCheck);
    };
    match ctx.names.get_bytes(name) {
        b"JBIG2Decode" | b"JPXDecode" => return Err(PsError::Undefined),
        b"CCITTFaxDecode" => {
            if let Ok(PsObject {
                value: PsValue::Dict(dict),
                ..
            }) = ctx.o_stack.peek(1)
                && integer(ctx, dict, b"Columns").is_some_and(|columns| columns > MAX_COLUMNS)
            {
                return Err(PsError::LimitCheck);
            }
        }
        _ => {}
    }
    stet_ops::filter_ops::op_filter(ctx)
}

fn integer(ctx: &Context, dict: EntityId, key: &[u8]) -> Option<i32> {
    entry(ctx, dict, key)?.as_i32()
}

fn entry(ctx: &Context, dict: EntityId, key: &[u8]) -> Option<PsObject> {
    let key = DictKey::Name(ctx.names.find(key)?);
    ctx.dicts.get(dict, &key)
}

/// Refuses a picture too large to hold. `operands` is how many the operator
/// takes when it is not given a dictionary; width and height come first.
fn check_image(ctx: &mut Context, operands: usize) -> Result<(), PsError> {
    if let PsValue::Dict(dict) = ctx.o_stack.peek(0)?.value {
        for key in [&b"DataDict"[..], b"MaskDict"] {
            if let Some(PsValue::Dict(inner)) = entry(ctx, dict, key).map(|object| object.value) {
                check_image_dict(ctx, inner)?;
            }
        }
        return check_image_dict(ctx, dict);
    }
    let size = |index| ctx.o_stack.peek(index).ok().and_then(|o| o.as_i32());
    let (Some(width), Some(height)) = (size(operands - 1), size(operands - 2)) else {
        // The operator says what is wrong.
        return Ok(());
    };
    check_samples(width, height)?;
    for index in 0..operands - 4 {
        check_jpeg(ctx, index)?;
    }
    Ok(())
}

fn check_image_dict(ctx: &mut Context, dict: EntityId) -> Result<(), PsError> {
    if let (Some(width), Some(height)) =
        (integer(ctx, dict, b"Width"), integer(ctx, dict, b"Height"))
    {
        check_samples(width, height)?;
    }
    if let Some(PsValue::File(file)) = entry(ctx, dict, b"DataSource").map(|object| object.value) {
        check_jpeg_file(ctx, file)?;
    }
    Ok(())
}

fn check_samples(width: i32, height: i32) -> Result<(), PsError> {
    if width < 0 || height < 0 {
        return Err(PsError::RangeCheck);
    }
    // Up to four colors each.
    if width as u64 * height as u64 > MAX_SAMPLES / 4 {
        return Err(PsError::LimitCheck);
    }
    Ok(())
}

fn check_jpeg(ctx: &mut Context, index: usize) -> Result<(), PsError> {
    match ctx.o_stack.peek(index).map(|object| object.value) {
        Ok(PsValue::File(file)) => check_jpeg_file(ctx, file),
        _ => Ok(()),
    }
}

/// A JPEG is decoded whole, at the size it states itself. Looks at that
/// before the first byte is asked for, and puts the data back.
fn check_jpeg_file(ctx: &mut Context, file: EntityId) -> Result<(), PsError> {
    if ctx.files.name(file).is_empty() && !ctx.files.is_open(file) {
        return Ok(());
    }
    let sources = ctx.files.open_filter_sources();
    let mut at = file;
    for _ in 0..16 {
        let Some((_, source)) = sources.iter().find(|(filter, _)| *filter == at) else {
            break;
        };
        let waiting = matches!(
            ctx.files.filter_reading(at, *source),
            Some(FilterKind::DCTDecode { decoded: false, .. })
        );
        if waiting {
            ctx.pump_proc_sources(*source)?;
            let data = ctx.files.read_jpeg(*source).map_err(|_| PsError::IOError)?;
            let samples = jpeg_samples(&data);
            ctx.files.putback_bytes(*source, &data);
            if samples > MAX_SAMPLES {
                return Err(PsError::LimitCheck);
            }
        }
        at = *source;
    }
    Ok(())
}

/// Width by height by colors, by the largest frame the file states.
fn jpeg_samples(data: &[u8]) -> u64 {
    let mut most = 0;
    let mut at = 2usize;
    while let Some(&[0xFF, marker, high, low]) = data.get(at..at.saturating_add(4)) {
        if matches!(marker, 0xC0..=0xCF)
            && !matches!(marker, 0xC4 | 0xC8 | 0xCC)
            && let Some(&[_, h1, h0, w1, w0, colors]) = data.get(at + 4..at + 10)
        {
            let of = |high, low| u64::from(u16::from_be_bytes([high, low]));
            most = most.max(of(h1, h0) * of(w1, w0) * u64::from(colors));
        }
        at += 2 + usize::from(u16::from_be_bytes([high, low])).max(2);
    }
    most
}

/// Keeps what was drawn on each page.
struct Recorder {
    pixels: (u32, u32),
    points: (f64, f64),
}

impl OutputDevice for Recorder {
    fn fill_path(&mut self, _path: &PsPath, _params: &FillParams) {}
    fn stroke_path(&mut self, _path: &PsPath, _params: &StrokeParams) {}
    fn clip_path(&mut self, _path: &PsPath, _params: &ClipParams) {}
    fn init_clip(&mut self) {}
    fn erase_page(&mut self) {}
    fn show_page(&mut self, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn draw_image(&mut self, _samples: &[u8], _params: &ImageParams) {}
    fn page_size(&self) -> (u32, u32) {
        self.pixels
    }
    fn keeps_text_fonts(&self) -> bool {
        true
    }
    fn reads_display_list(&self) -> bool {
        true
    }
    fn resize_page(&mut self, pixels: (u32, u32), points: (f64, f64)) -> bool {
        self.pixels = pixels;
        self.points = points;
        true
    }
    fn replay_and_show(&mut self, list: DisplayList, _name: &str) -> Result<(), String> {
        with_job(|job| {
            job.shown.push(Shown {
                list,
                pixels: self.pixels,
                points: self.points,
            });
        });
        Ok(())
    }
}

/// What the program prints, of which only the start is kept: it says which
/// fonts were replaced.
#[derive(Clone, Default)]
struct Printed(Arc<Mutex<Vec<u8>>>);

const MAX_PRINTED: usize = 64 << 10;

impl std::io::Write for Printed {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Ok(mut printed) = self.0.lock() {
            let room = MAX_PRINTED.saturating_sub(printed.len());
            printed.extend_from_slice(&bytes[..bytes.len().min(room)]);
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Printed {
    /// Reads the message of `fontcategory.ps`.
    fn replaced_fonts(&self) -> Vec<String> {
        let Ok(printed) = self.0.lock() else {
            return Vec::new();
        };
        String::from_utf8_lossy(&printed)
            .lines()
            .filter_map(|line| {
                let (_, rest) = line.split_once("Warning: Font ")?;
                let (name, _) = rest.split_once(" not found, substituting ")?;
                Some(name.to_owned())
            })
            .collect()
    }
}
