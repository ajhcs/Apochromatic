//! Input for a window, posted as messages to a process started here. The
//! mouse, the keyboard, the focus and the clipboard are left alone.
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{
    OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::MapVirtualKeyW;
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

/// The size the coordinates of the cases are for, at 96 dots an inch.
pub const SIZE: (i32, i32) = (1060, 760);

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
        let thread = Halted::new(self)?;
        let sent = all
            .into_iter()
            .try_for_each(|(what, wide, long)| self.post(what, wide, long));
        drop(thread);
        sleep(Duration::from_millis(100));
        sent
    }

    /// A key by its virtual number. No Ctrl, Shift or Alt: a posted message
    /// does not change what Windows says is held down.
    pub fn key(self, key: usize) -> Result<()> {
        let scan = unsafe { MapVirtualKeyW(key as u32, 0) };
        let down = 1 | ((scan as LPARAM) << 16) | if key == END { 1 << 24 } else { 0 };
        self.post(WM_KEYDOWN, key, down)?;
        // The loop puts the character behind what is in the queue, and it has
        // to come before the release.
        sleep(Duration::from_millis(30));
        self.post(WM_KEYUP, key, down | (3 << 30))?;
        sleep(Duration::from_millis(10));
        Ok(())
    }

    /// Small letters and spaces. The app's loop makes characters of the keys.
    pub fn text(self, text: &str) -> Result<()> {
        for letter in text.bytes() {
            self.key(usize::from(letter.to_ascii_uppercase()))?;
        }
        Ok(())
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
        let (end, mut since) = (Instant::now() + Duration::from_secs(8), Instant::now());
        let mut last = self.shot()?;
        while since.elapsed() < Duration::from_millis(250) {
            if Instant::now() > end {
                return Err("the window kept changing for 8 s".into());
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
        let read = || -> windows::core::Result<Vec<Line>> {
            let buffer = read::buffer(&shot.pixels)?;
            let format = BitmapPixelFormat::Bgra8;
            let picture =
                SoftwareBitmap::CreateCopyFromBuffer(&buffer, format, shot.width, shot.height)?;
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
