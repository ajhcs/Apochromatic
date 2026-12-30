//! Input for a window, posted as messages to a process started here. The
//! mouse, the keyboard, the focus and the clipboard are left alone.
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT};
use windows_sys::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread,
    THREAD_SUSPEND_RESUME,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, MapVirtualKeyW, SetKeyboardState,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::win::Window;
use crate::{Result, read, said};

pub const F3: usize = 0x72;
pub const F6: usize = 0x75;
pub const F7: usize = 0x76;
pub const F8: usize = 0x77;
pub const F9: usize = 0x78;
pub const ESCAPE: usize = 0x1B;
pub const BACK: usize = 0x08;
pub const END: usize = 0x23;
pub const TAB: usize = 0x09;
const ENTER: usize = 0x0D;
/// Windows makes no character of this one, so the one posted with it counts.
const F13: usize = 0x7C;

/// The size the coordinates of the cases are for, at 96 dots an inch.
pub const SIZE: (i32, i32) = (1060, 760);

// PrintWindow captures the whole client on the private desktop, even on a
// smaller runner display. Keep the case coordinates and full client size.
fn offset(
    (wide, high): (i32, i32),
    (width, height): (i32, i32),
    visible: bool,
) -> Result<(i32, i32)> {
    if visible && (width > wide || height > high) {
        return Err(format!(
            "{width}x{height} do not fit the main display, {wide}x{high}"
        ));
    }
    Ok(((wide - width).max(0) / 2, (high - height).max(0) / 2))
}

#[test]
fn small_desktops_allow_only_private_runs() {
    assert_eq!(offset((1024, 720), SIZE, false), Ok((0, 0)));
    assert!(offset((1024, 720), SIZE, true).is_err());
    for visible in [false, true] {
        assert_eq!(offset((1280, 960), SIZE, visible), Ok((110, 100)));
    }
}

/// A line of text on screen and where it is, in the coordinates of the cases.
#[derive(Debug, Clone)]
pub struct Line {
    pub text: String,
    pub words: Vec<(String, [i32; 4])>,
}

pub struct Shot {
    pub width: i32,
    pub height: i32,
    /// BGRA, from the top.
    pub pixels: Vec<u8>,
}

impl Shot {
    /// Windows OCR can read the caret as part of a word. Only retry on
    /// an input field, on a copy of the capture. A caret is one logical
    /// pixel wide (sometimes split across two columns) and a full line tall.
    fn clear_caret(&mut self, scale: f64) -> Option<(usize, usize)> {
        let (w, h) = (self.width as usize, self.height as usize);
        let height = (20.0 * scale).round() as usize;
        let margin = scale.ceil() as usize + 1;
        let pixels = self.pixels.as_chunks_mut::<4>().0;
        let mut bars = vec![];
        for y in 1..h.saturating_sub(height) {
            for x in margin..w.saturating_sub(margin) {
                let i = y * w + x;
                if pixels[i][0] > 190 || pixels[i - w][0] < 220 || pixels[i + height * w][0] < 220 {
                    continue;
                }
                // Leave wider shapes such as the checkbox alone.
                if pixels[i - margin][0] < 220 || pixels[i + margin][0] < 220 {
                    continue;
                }
                if (0..height).all(|row| {
                    let [b, g, r, _] = pixels[i + row * w];
                    b <= 190 && b == g && g == r
                }) {
                    bars.push(i);
                }
            }
        }
        let first = *bars.first()?;
        for i in bars {
            for row in 0..height {
                pixels[i + row * w] = [255; 4];
            }
        }
        Some((first % w, first / w))
    }

    // Three-letter notes at 96 DPI can be too small for Windows OCR. Read
    // a larger copy of the input line, leaving the original capture intact.
    fn input_line(&self, (x, y): (usize, usize), scale: f64, zoom: usize) -> Self {
        let (w, h) = (self.width as usize, self.height as usize);
        let radius = (160.0 * scale).round() as usize;
        let pad = (10.0 * scale).round() as usize;
        let (left, right) = (x.saturating_sub(radius), w.min(x + radius));
        let (top, bottom) = (y.saturating_sub(pad), h.min(y + 3 * pad));
        let width = (right - left) * zoom;
        let height = (bottom - top) * zoom;
        let mut pixels = Vec::with_capacity(width * height * 4);
        for row in top..bottom {
            let start = pixels.len();
            for col in left..right {
                let i = (row * w + col) * 4;
                for _ in 0..zoom {
                    pixels.extend_from_slice(&self.pixels[i..i + 4]);
                }
            }
            for _ in 1..zoom {
                pixels.extend_from_within(start..start + width * 4);
            }
        }
        Self {
            width: width as i32,
            height: height as i32,
            pixels,
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut rgb = Vec::with_capacity(self.pixels.len() / 4 * 3);
        self.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .for_each(|p| rgb.extend([p[2], p[1], p[0]]));
        let file = std::fs::File::create(path).map_err(said)?;
        let mut encoder = png::Encoder::new(file, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(said)?;
        writer.write_image_data(&rgb).map_err(said)
    }

    /// Pixels that are not as in `other`.
    fn differs(&self, other: &Self) -> usize {
        let pairs = self
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.pixels.as_chunks::<4>().0);
        pairs
            .filter(|(a, b)| (0..3).any(|n| a[n].abs_diff(b[n]) > 8))
            .count()
    }
}

/// The thread of a window, held up for as long as this lives.
struct Halted(HANDLE);

impl Halted {
    fn new(hand: Hand) -> Result<Self> {
        let mut owner = 0;
        unsafe {
            let thread = GetWindowThreadProcessId(hand.handle(), &mut owner);
            if owner != hand.process {
                return Err("the window is gone".into());
            }
            let handle = OpenThread(THREAD_SUSPEND_RESUME, 0, thread);
            if handle.is_null() || SuspendThread(handle) == u32::MAX {
                return Err("cannot hold up the app".into());
            }
            Ok(Self(handle))
        }
    }
}

impl Drop for Halted {
    fn drop(&mut self) {
        unsafe {
            ResumeThread(self.0);
            CloseHandle(self.0);
        }
    }
}

/// Which modifiers count as held for the thread of a window, for as long as
/// this lives: Ctrl or none, whatever is held on the real keyboard. No other
/// program sees it.
struct Modifiers {
    thread: u32,
    before: [u8; 256],
}

impl Modifiers {
    fn new(hand: Hand, ctrl: bool) -> Result<Self> {
        let (mut owner, mut before) = (0, [0u8; 256]);
        unsafe {
            let thread = GetWindowThreadProcessId(hand.handle(), &mut owner);
            if owner != hand.process {
                return Err("the window is gone".into());
            }
            if AttachThreadInput(GetCurrentThreadId(), thread, 1) == 0 {
                return Err("cannot set the modifiers of the app".into());
            }
            GetKeyboardState(before.as_mut_ptr());
            let held = Self { thread, before };
            let mut keys = before;
            // Shift, Ctrl and Alt, the Windows keys, and the left and right ones.
            for key in [0x10, 0x11, 0x12, 0x5B, 0x5C]
                .into_iter()
                .chain(0xA0..=0xA5)
            {
                keys[key] = 0;
            }
            if ctrl {
                (keys[0x11], keys[0xA2]) = (0x80, 0x80);
            }
            match SetKeyboardState(keys.as_ptr()) {
                0 => Err("cannot set the modifiers of the app".into()),
                _ => Ok(held),
            }
        }
    }
}

impl Drop for Modifiers {
    fn drop(&mut self) {
        unsafe {
            SetKeyboardState(self.before.as_ptr());
            AttachThreadInput(GetCurrentThreadId(), self.thread, 0);
        }
    }
}

#[derive(Clone, Copy)]
pub struct Hand {
    pub window: Window,
    process: u32,
}

impl Hand {
    pub fn new(window: Window, process: u32) -> Self {
        Self { window, process }
    }

    fn handle(self) -> HWND {
        self.window.0
    }

    /// Only ever to a window of the process started here.
    fn post(self, message: u32, wide: usize, long: LPARAM) -> Result<()> {
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(self.handle(), &mut owner);
            if owner != self.process {
                return Err("the window is gone".into());
            }
            match PostMessageW(self.handle(), message, wide, long) {
                0 => Err("the message was refused".into()),
                _ => Ok(()),
            }
        }
    }

    pub fn dpi(self) -> u32 {
        unsafe { GetDpiForWindow(self.handle()) }
    }

    fn pixels(self, at: i32) -> i32 {
        (at * self.dpi() as i32 + 48) / 96
    }

    fn spot(self, (x, y): (i32, i32)) -> LPARAM {
        ((self.pixels(y) << 16) | self.pixels(x)) as LPARAM
    }

    /// To the middle of the main display, without the focus. Goes before
    /// [`fit`](Self::fit), as displays may differ in their dots an inch.
    pub fn place(self, visible: bool) -> Result<()> {
        let mut area = RECT::default();
        let (at, keep) = (SPI_GETWORKAREA, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        if unsafe { SystemParametersInfoW(at, 0, (&raw mut area).cast(), 0) } == 0 {
            return Err("no main display".into());
        }
        let (wide, high) = (area.right - area.left, area.bottom - area.top);
        let move_to = |x, y| unsafe {
            SetWindowPos(self.handle(), std::ptr::null_mut(), x, y, 0, 0, keep);
        };
        move_to(area.left, area.top);
        sleep(Duration::from_millis(200));
        let size = (self.pixels(SIZE.0), self.pixels(SIZE.1));
        let (x, y) = offset((wide, high), size, visible)?;
        move_to(area.left + x, area.top + y);
        Ok(())
    }

    pub fn fit(self) -> (i32, i32) {
        self.window
            .resize((self.pixels(SIZE.0), self.pixels(SIZE.1)))
    }

    pub fn click(self, at: (i32, i32)) -> Result<()> {
        self.drag(at, at, 0)
    }

    /// The real pointer is elsewhere, so once the app has seen a move,
    /// Windows tells it that the pointer left, which ends a drag. All of it
    /// is therefore in the queue before the app sees any. The app looks at
    /// its input after each paint, and ignores a move to the same place.
    pub fn drag(self, from: (i32, i32), to: (i32, i32), steps: i32) -> Result<()> {
        let spot = |at| self.spot(at);
        let paint = (WM_PAINT, 0, 0);
        let mut all = vec![
            (WM_MOUSEMOVE, 0, spot(from) + 1),
            paint,
            (WM_MOUSEMOVE, 0, spot(from)),
            (WM_LBUTTONDOWN, 1, spot(from)),
            paint,
        ];
        for step in 1..=steps {
            let along = |a, b| a + (b - a) * step / steps;
            all.push((
                WM_MOUSEMOVE,
                1,
                spot((along(from.0, to.0), along(from.1, to.1))),
            ));
            all.push(paint);
        }
        all.extend([(WM_LBUTTONUP, 0, spot(to)), paint]);
        let modifiers = Modifiers::new(self, false)?;
        let thread = Halted::new(self)?;
        let sent = all
            .into_iter()
            .try_for_each(|(what, wide, long)| self.post(what, wide, long));
        drop(thread);
        sleep(Duration::from_millis(100));
        drop(modifiers);
        sent
    }

    /// A key by its virtual number, without modifiers.
    pub fn key(self, key: usize) -> Result<()> {
        let modifiers = Modifiers::new(self, false)?;
        let scan = unsafe { MapVirtualKeyW(key as u32, 0) };
        let down = 1 | ((scan as LPARAM) << 16) | if key == END { 1 << 24 } else { 0 };
        self.post(WM_KEYDOWN, key, down)?;
        // The loop puts the character behind what is in the queue, and it has
        // to come before the release.
        sleep(Duration::from_millis(30));
        self.post(WM_KEYUP, key, down | (3 << 30))?;
        sleep(Duration::from_millis(10));
        drop(modifiers);
        Ok(())
    }

    /// ASCII text. Each character comes with its key, not from it, so a stall
    /// of the app cannot lose any. The app must not see the key before its
    /// character is there, or it takes the key for one without.
    pub fn text(self, text: &str) -> Result<()> {
        for letter in text.bytes() {
            let thread = Halted::new(self)?;
            let sent = self.letter(letter);
            drop(thread);
            sent?;
            sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn letter(self, letter: u8) -> Result<()> {
        self.post(WM_KEYDOWN, F13, 1)?;
        self.post(WM_CHAR, usize::from(letter), 1)?;
        self.post(WM_KEYUP, F13, 1 | (3 << 30))
    }

    /// Text and Ctrl+Enter that the app finds together, as after a stall. It
    /// handles all of its input before it draws again.
    pub fn text_and_save(self, text: &str, hold: Duration) -> Result<()> {
        let ctrl = Modifiers::new(self, true)?;
        let thread = Halted::new(self)?;
        let enter = 1 | (0x1C << 16);
        let sent = text.bytes().try_for_each(|letter| self.letter(letter));
        let sent = sent
            .and_then(|()| self.post(WM_KEYDOWN, ENTER, enter))
            .and_then(|()| self.post(WM_KEYUP, ENTER, enter | (3 << 30)));
        drop(thread);
        // PostMessage does not carry the Ctrl state. Keep it attached
        // while the app finishes the current frame and takes the keys.
        sleep(hold);
        drop(ctrl);
        sent?;
        // Any message has the app look at its modifiers again.
        self.nudge()
    }

    // Queue the checkbox edit and the start of the next comment together.
    // Waiting for a frame between them can outlast the autosave interval.
    pub fn edit_then_draft(self, field: (i32, i32), pin: (i32, i32)) -> Result<()> {
        let _modifiers = Modifiers::new(self, false)?;
        let _halt = Halted::new(self)?;
        let click = |at| {
            let pos = self.spot(at);
            self.post(WM_MOUSEMOVE, 0, pos + 1)?;
            self.post(WM_MOUSEMOVE, 0, pos)?;
            self.post(WM_LBUTTONDOWN, 1, pos)?;
            self.post(WM_LBUTTONUP, 0, pos)?;
            self.paint()
        };
        click(field)?;
        let scan = unsafe { MapVirtualKeyW(F6 as u32, 0) };
        let down = 1 | ((scan as LPARAM) << 16);
        self.post(WM_KEYDOWN, F6, down)?;
        self.post(WM_KEYUP, F6, down | (3 << 30))?;
        self.paint()?;
        click(pin)?;
        b"draft".iter().try_for_each(|&letter| self.letter(letter))
    }

    /// Asks for a paint and nothing else.
    pub fn paint(self) -> Result<()> {
        self.post(WM_PAINT, 0, 0)
    }

    /// Moves the pointer the app sees, over nothing in particular.
    pub fn nudge(self) -> Result<()> {
        self.post(WM_MOUSEMOVE, 0, self.spot((700, 700)))?;
        self.post(WM_MOUSEMOVE, 0, self.spot((702, 700)))
    }

    pub fn close(self) -> Result<()> {
        self.post(WM_CLOSE, 0, 0)
    }

    pub fn shot(self) -> Result<Shot> {
        let (width, height, pixels) = self.window.pixels()?;
        Ok(Shot {
            width,
            height,
            pixels,
        })
    }

    /// Waits until the window has stopped changing. A caret may blink.
    pub fn still(self) -> Result<Shot> {
        self.still_for(Duration::from_millis(250))
    }

    pub fn still_for(self, quiet: Duration) -> Result<Shot> {
        let limit = Duration::from_secs(8).max(quiet * 24);
        let (end, mut since) = (Instant::now() + limit, Instant::now());
        let mut last = self.shot()?;
        while since.elapsed() < quiet {
            if Instant::now() > end {
                return Err(format!("the window kept changing for {limit:?}"));
            }
            sleep(Duration::from_millis(50));
            let now = self.shot()?;
            if now.differs(&last) > 300 {
                since = Instant::now();
            }
            last = now;
        }
        Ok(last)
    }

    /// The text on screen, read by Windows.
    pub fn lines(self, shot: &Shot) -> Result<Vec<Line>> {
        let scale = f64::from(self.dpi()) / 96.0;
        shot.lines(scale)
    }

    pub fn entry(self, text: &str) -> Result<bool> {
        self.shot()?.entry(text, f64::from(self.dpi()) / 96.0)
    }
}

impl Shot {
    fn entry(mut self, text: &str, scale: f64) -> Result<bool> {
        let found = |shot: &Self| -> Result<bool> {
            let lines = shot.lines(scale)?;
            #[cfg(test)]
            println!(
                "{}x{} looking for {text:?} in {lines:?}",
                shot.width, shot.height
            );
            Ok(crate::view::places(&lines, text).next().is_some())
        };
        if found(&self)? {
            return Ok(true);
        }
        let Some(caret) = self.clear_caret(scale) else {
            return Ok(false);
        };
        for zoom in [3, 2] {
            if found(&self.input_line(caret, scale, zoom))? {
                return Ok(true);
            }
        }
        found(&self)
    }

    fn lines(&self, scale: f64) -> Result<Vec<Line>> {
        let read = || -> windows::core::Result<Vec<Line>> {
            let buffer = read::buffer(&self.pixels)?;
            let format = BitmapPixelFormat::Bgra8;
            let picture =
                SoftwareBitmap::CreateCopyFromBuffer(&buffer, format, self.width, self.height)?;
            let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
            let mut lines = vec![];
            for line in engine.RecognizeAsync(&picture)?.join()?.Lines()? {
                let mut words = vec![];
                for word in line.Words()? {
                    let at = word.BoundingRect()?;
                    let side = |n: f32| (f64::from(n) / scale).round() as i32;
                    let place = [
                        side(at.X),
                        side(at.Y),
                        side(at.X + at.Width),
                        side(at.Y + at.Height),
                    ];
                    words.push((word.Text()?.to_string(), place));
                }
                lines.push(Line {
                    text: line.Text()?.to_string(),
                    words,
                });
            }
            Ok(lines)
        };
        read().map_err(|error| format!("reading the screen: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(bytes: &[u8]) -> Shot {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; decoder.output_buffer_size().unwrap()];
        let info = decoder.next_frame(&mut pixels).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgb);
        Shot {
            width: info.width as i32,
            height: info.height as i32,
            pixels: pixels
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0], 255])
                .collect(),
        }
    }

    #[test]
    fn caret_does_not_change_the_text_of_the_card() {
        let two = include_bytes!("../../../experiments/windows-recovery/controls/two.png");
        let empty = include_bytes!("../../../experiments/windows-recovery/controls/empty.png");
        for (bytes, yes, no) in [
            (two.as_slice(), "two", "Add a comment"),
            (empty.as_slice(), "Add a comment", "two"),
        ] {
            assert!(capture(bytes).entry(yes, 1.0).unwrap(), "missing {yes:?}");
            assert!(!capture(bytes).entry(no, 1.0).unwrap(), "unexpected {no:?}");
        }
    }
}
