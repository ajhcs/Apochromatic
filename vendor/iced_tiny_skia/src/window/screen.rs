//! Apochromatic: showing a frame on Windows without keeping it.
//!
//! Windows holds what a window shows, so a second copy here would only take
//! memory: 4 bytes for each pixel, 32 MB for a window that fills a 4K
//! screen. The pixels exist from the first thing drawn of a frame until the
//! changed parts of it are handed over. As the system gives out memory page
//! by page when it is written, a small change takes little even then.
use crate::core::{Rectangle, Size};
use crate::graphics::compositor::Window;

use raw_window_handle::RawWindowHandle;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi;

pub struct Screen {
    window: Box<dyn Window>,
}

impl Screen {
    pub fn new(window: impl Window) -> Self {
        Self {
            window: Box::new(window),
        }
    }

    fn handle(&self) -> Option<HWND> {
        match self.window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    /// The part of the window that Windows lost, or never had. A redraw the
    /// app itself asks for has none.
    #[allow(unsafe_code)]
    pub fn exposed(&self, size: Size<u32>) -> Option<Rectangle<u32>> {
        let whole = Rectangle::with_size(size);
        let Some(window) = self.handle() else {
            return Some(whole);
        };
        let mut lost = RECT::default();
        // SAFETY: the window lives as long as `self`; `lost` is written only
        // during the call.
        if unsafe { Gdi::GetUpdateRect(window, &mut lost, 0) } == 0 {
            return None;
        }
        let inside = |edge: i32, end: u32| (edge.max(0) as u32).min(end);
        let x = inside(lost.left, size.width);
        let y = inside(lost.top, size.height);
        let width = inside(lost.right, size.width) - x;
        let height = inside(lost.bottom, size.height) - y;
        (width > 0 && height > 0).then_some(Rectangle {
            x,
            y,
            width,
            height,
        })
    }

    /// Shows the given parts of a frame `width` pixels wide. False if that
    /// failed, and the window may still show the frame before.
    #[allow(unsafe_code)]
    pub fn show(&self, pixels: &[u32], width: u32, parts: &[Rectangle<u32>]) -> bool {
        let Some(window) = self.handle() else {
            return false;
        };
        // SAFETY: as above; the context is given back below.
        let context = unsafe { Gdi::GetDC(window) };
        if context.is_null() {
            return false;
        }
        let shown = copy(context, pixels, width, parts);
        // SAFETY: both came from Windows above.
        unsafe {
            let _ = Gdi::ReleaseDC(window, context);
        }
        shown
    }
}

#[allow(unsafe_code)]
fn copy(
    context: Gdi::HDC,
    pixels: &[u32],
    width: u32,
    parts: &[Rectangle<u32>],
) -> bool {
    parts.iter().all(|part| {
        // A part is given as a picture of its rows only.
        let rows = part.y as usize * width as usize
            ..(part.y + part.height) as usize * width as usize;
        let Some(rows) = pixels.get(rows) else {
            return false;
        };
        let format = Gdi::BITMAPINFO {
            bmiHeader: Gdi::BITMAPINFOHEADER {
                biSize: size_of::<Gdi::BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                // Negative: the first row is the top one.
                biHeight: -(part.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: Gdi::BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `rows` holds `part.height` rows of `width` pixels, as
        // `format` says.
        let copied = unsafe {
            Gdi::SetDIBitsToDevice(
                context,
                part.x as i32,
                part.y as i32,
                part.width,
                part.height,
                part.x as i32,
                0,
                0,
                part.height,
                rows.as_ptr().cast(),
                &format,
                Gdi::DIB_RGB_COLORS,
            )
        };
        copied != 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(unsafe_code)]
    fn the_parts_given_are_shown_where_they_are_and_nothing_else() {
        const WIDTH: u32 = 31;
        const HEIGHT: u32 = 23;
        let pixels: Vec<u32> = (0..WIDTH * HEIGHT).map(|at| 0x10_2000 + at).collect();
        let part = |x, y, width, height| Rectangle {
            x,
            y,
            width,
            height,
        };
        let parts = [part(3, 4, 10, 5), part(20, 0, 11, 23), part(0, 22, 1, 1)];
        // SAFETY: a picture in memory, of the size drawn to, let go below.
        unsafe {
            let screen = Gdi::GetDC(std::ptr::null_mut());
            let context = Gdi::CreateCompatibleDC(screen);
            let bitmap = Gdi::CreateCompatibleBitmap(screen, WIDTH as i32, HEIGHT as i32);
            let before = Gdi::SelectObject(context, bitmap);
            let _ = Gdi::PatBlt(context, 0, 0, WIDTH as i32, HEIGHT as i32, Gdi::BLACKNESS);
            assert!(copy(context, &pixels, WIDTH, &parts));
            for y in 0..HEIGHT {
                for x in 0..WIDTH {
                    let inside = parts.iter().any(|part| {
                        (part.x..part.x + part.width).contains(&x)
                            && (part.y..part.y + part.height).contains(&y)
                    });
                    let expected = if inside {
                        pixels[(y * WIDTH + x) as usize]
                    } else {
                        0
                    };
                    // Blue and red change places in a COLORREF.
                    let [red, green, blue, _] =
                        Gdi::GetPixel(context, x as i32, y as i32).to_le_bytes();
                    let found = u32::from_be_bytes([0, red, green, blue]);
                    assert_eq!(found, expected, "{x} {y}");
                }
            }
            assert!(!copy(context, &pixels, WIDTH, &[part(0, HEIGHT, 1, 1)]));
            let _ = Gdi::SelectObject(context, before);
            let _ = Gdi::DeleteObject(bitmap);
            let _ = Gdi::DeleteDC(context);
            let _ = Gdi::ReleaseDC(std::ptr::null_mut(), screen);
        }
    }
}
