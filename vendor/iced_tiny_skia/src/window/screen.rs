//! Apochromatic: showing a frame on Windows without keeping it.
//!
//! Windows holds what a window shows, so a second copy here would only take
//! memory: 4 bytes for each pixel, 32 MB for a window that fills a 4K
//! screen. The pixels exist from the first thing drawn of a frame until the
//! changed parts of it are handed over. As the system gives out memory page
//! by page when it is written, a small change takes little even then.
//! What a scroll moves is moved inside the window itself.
use crate::core::{Rectangle, Size};
use crate::graphics::compositor::Window;
use crate::scroll::Move;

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

    /// The part of the window whose pixels can be read back from it. Those off
    /// the screens or, without composition, under other windows cannot.
    #[allow(unsafe_code)]
    pub fn readable(&self, size: Size<u32>) -> Option<Rectangle<u32>> {
        let window = self.handle()?;
        // SAFETY: as above; the context is given back below.
        let context = unsafe { Gdi::GetDC(window) };
        if context.is_null() {
            return None;
        }
        let readable = visible(context, size);
        // SAFETY: both came from Windows above.
        unsafe {
            let _ = Gdi::ReleaseDC(window, context);
        }
        readable
    }

    /// Moves what the window shows, then shows the given parts of a frame
    /// `width` pixels wide. False if that failed, and the window may still
    /// show the frame before, or some of both.
    #[allow(unsafe_code)]
    pub fn show(
        &self,
        pixels: &[u32],
        width: u32,
        moves: &[Move],
        parts: &[Rectangle<u32>],
    ) -> bool {
        let Some(window) = self.handle() else {
            return false;
        };
        // SAFETY: as above; the context is given back below.
        let context = unsafe { Gdi::GetDC(window) };
        if context.is_null() {
            return false;
        }
        let shown = shift(context, moves, parts)
            && copy(context, pixels, width, parts);
        // SAFETY: both came from Windows above.
        unsafe {
            let _ = Gdi::ReleaseDC(window, context);
        }
        shown
    }
}

/// The visible part of what `context` draws on, if it is one rectangle.
#[allow(unsafe_code)]
fn visible(context: Gdi::HDC, size: Size<u32>) -> Option<Rectangle<u32>> {
    let mut seen = RECT::default();
    // SAFETY: `seen` is written only during the call.
    if unsafe { Gdi::GetClipBox(context, &mut seen) } != Gdi::SIMPLEREGION {
        return None;
    }
    let inside = |edge: i32, end: u32| (edge.max(0) as u32).min(end);
    let x = inside(seen.left, size.width);
    let y = inside(seen.top, size.height);
    let width = inside(seen.right, size.width) - x;
    let height = inside(seen.bottom, size.height) - y;
    (width > 0 && height > 0).then_some(Rectangle {
        x,
        y,
        width,
        height,
    })
}

/// A move in pieces that do not lie over where they come from, in the order
/// that reads each before it is written over. The graphics card has to put a
/// piece that does aside first, and the next frame may wait for that.
fn strips(step: &Move) -> impl Iterator<Item = Move> {
    /// Not worth a piece.
    const THIN: u32 = 8;

    let Move { to, by } = *step;
    let down = by.1 != 0;
    let (by_far, length) = if down { (by.1, to.height) } else { (by.0, to.width) };
    let each = match by_far.unsigned_abs() {
        thin if thin < THIN => length,
        each => each,
    };
    (0..length.div_ceil(each)).map(move |at| {
        // From the side it moves to.
        let near = at * each;
        let size = each.min(length - near);
        let start = if by_far > 0 { length - near - size } else { near };
        let to = if down {
            Rectangle {
                y: to.y + start,
                height: size,
                ..to
            }
        } else {
            Rectangle {
                x: to.x + start,
                width: size,
                ..to
            }
        };
        Move { to, by }
    })
}

/// Moves pixels, all but those that `parts` will cover. What stays put over
/// something that moves would otherwise be seen to jump until it is drawn.
#[allow(unsafe_code)]
fn shift(context: Gdi::HDC, moves: &[Move], parts: &[Rectangle<u32>]) -> bool {
    if moves.is_empty() {
        return true;
    }
    // Windows may have been moved about since the frame was planned.
    let all = Size::new(i32::MAX as u32, i32::MAX as u32);
    let Some(seen) = visible(context, all) else {
        return false;
    };
    let readable = |from: Rectangle<u32>| {
        from.x >= seen.x
            && from.y >= seen.y
            && from.x + from.width <= seen.x + seen.width
            && from.y + from.height <= seen.y + seen.height
    };
    if !moves.iter().all(|step| readable(step.from())) {
        return false;
    }
    // SAFETY: only `context` and numbers are handed over. The clip, which
    // holds for what is written and not for what is read, ends with this.
    unsafe {
        let mut done = parts.iter().all(|part| {
            Gdi::ExcludeClipRect(
                context,
                part.x as i32,
                part.y as i32,
                (part.x + part.width) as i32,
                (part.y + part.height) as i32,
            ) != Gdi::RGN_ERROR
        });
        for step in moves.iter().flat_map(strips) {
            let (from, to) = (step.from(), step.to);
            done = done
                && Gdi::BitBlt(
                    context,
                    to.x as i32,
                    to.y as i32,
                    to.width as i32,
                    to.height as i32,
                    context,
                    from.x as i32,
                    from.y as i32,
                    Gdi::SRCCOPY,
                ) != 0;
        }
        let _ = Gdi::SelectClipRgn(context, std::ptr::null_mut());
        done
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

    #[test]
    #[allow(unsafe_code)]
    fn a_move_takes_all_pixels_along_but_those_to_be_painted() {
        const SIDE: u32 = 40;
        let rectangle = |x, y, width, height| Rectangle {
            x,
            y,
            width,
            height,
        };
        let pixels: Vec<u32> = (0..SIDE * SIDE).map(|at| 0x10_2000 + at * 3).collect();
        let part = rectangle(12, 15, 9, 6);
        for by in [(0, 3), (0, -3), (5, 0), (-5, 0), (4, -7), (-2, 9), (0, -9), (-9, 0), (8, 0)] {
            let step = Move {
                to: rectangle(10, 11, 20, 17),
                by,
            };
            // SAFETY: as above.
            unsafe {
                let screen = Gdi::GetDC(std::ptr::null_mut());
                let context = Gdi::CreateCompatibleDC(screen);
                let bitmap = Gdi::CreateCompatibleBitmap(screen, SIDE as i32, SIDE as i32);
                let before = Gdi::SelectObject(context, bitmap);
                assert!(copy(context, &pixels, SIDE, &[rectangle(0, 0, SIDE, SIDE)]));
                assert!(shift(context, &[step], &[part]));
                for y in 0..SIDE {
                    for x in 0..SIDE {
                        let inside = |r: Rectangle<u32>| {
                            (r.x..r.x + r.width).contains(&x) && (r.y..r.y + r.height).contains(&y)
                        };
                        let (from_x, from_y) = if inside(step.to) && !inside(part) {
                            (x.wrapping_add_signed(-by.0), y.wrapping_add_signed(-by.1))
                        } else {
                            (x, y)
                        };
                        let [red, green, blue, _] =
                            Gdi::GetPixel(context, x as i32, y as i32).to_le_bytes();
                        let found = u32::from_be_bytes([0, red, green, blue]);
                        assert_eq!(found, pixels[(from_y * SIDE + from_x) as usize], "{x} {y} {by:?}");
                    }
                }
                // What is not there cannot be moved.
                let outside = Move {
                    to: rectangle(0, 0, 30, 30),
                    by: (0, -20),
                };
                assert!(!shift(context, &[outside], &[]));
                let _ = Gdi::SelectObject(context, before);
                let _ = Gdi::DeleteObject(bitmap);
                let _ = Gdi::DeleteDC(context);
                let _ = Gdi::ReleaseDC(std::ptr::null_mut(), screen);
            }
        }
    }
}
