//! Apochromatic: windows that are made but never shown, to measure the app on a computer someone is using.
//!
//! While `APOCHROMATIC_HIDDEN` is set, whatever its value, nothing here shows, focuses or flashes a
//! window, sends keys or opens a menu. Windows does not paint a hidden window, so a redraw is
//! posted to it as a message instead.

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SWP_NOACTIVATE, SWP_SHOWWINDOW, WINDOWPOS, WM_PAINT,
};

use super::window_state::WindowFlags;

pub(super) fn is_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("APOCHROMATIC_HIDDEN").is_some())
}

/// Takes out the flags whose change calls `ShowWindow` with anything but `SW_HIDE`. Restoring and
/// maximizing a hidden window would show it.
pub(super) fn limit(flags: &mut WindowFlags) {
    if is_on() {
        flags.remove(WindowFlags::VISIBLE | WindowFlags::MAXIMIZED | WindowFlags::MINIMIZED);
    }
}

/// Every way to show a window asks it here first, so this refuses also what `limit` did not see.
pub(super) fn refuse(position: &mut WINDOWPOS) {
    if is_on() {
        position.flags &= !SWP_SHOWWINDOW;
        position.flags |= SWP_NOACTIVATE;
    }
}

pub(super) fn post_redraw(window: HWND) {
    unsafe { PostMessageW(window, WM_PAINT, 0, 0) };
}
