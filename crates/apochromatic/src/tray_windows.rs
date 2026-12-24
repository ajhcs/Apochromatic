//! Apochromatic in the notification area of Windows' taskbar, the tray.
//!
//! After the last window closes the app can go on without any, and then an
//! icon here opens the start window or ends the app. While a window is open
//! there is no icon.
//!
//! The icon needs a window that takes its messages. It is never shown, and
//! made once on the interface thread, whose message loop winit runs, so it
//! needs no thread of its own. It is a top-level window rather than a
//! message-only one because only those hear from Windows that the taskbar
//! was made anew, that the user signs out, and that an installer wants the
//! app gone. It is there while documents are open too, for the last two.

#![allow(unsafe_code)]

use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    ENDSESSION_CLOSEAPP, HICON, IMAGE_ICON, KillTimer, LR_DEFAULTCOLOR, LoadImageW, MF_SEPARATOR,
    MF_STRING, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON,
    SetForegroundWindow, SetMenuDefaultItem, SetTimer, TPM_LAYOUTRTL, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_ENDSESSION, WM_NULL, WM_QUERYENDSESSION, WM_TIMER, WNDCLASSEXW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// What the tray, or Windows through its window, asks of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Show the start window.
    Open,
    /// End the app, asking first about work that would be lost.
    Quit,
    /// End the app at once: Windows is ending the session.
    End,
    /// There is no taskbar to put the icon on.
    NoTaskbar,
}

type Handler = Box<dyn Fn(Event) + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Calls `handler` with each event, on the interface thread.
pub fn set_handler(handler: impl Fn(Event) + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(handler));
}

fn send(event: Event) {
    if let Some(handler) = &*HANDLER.lock().unwrap_or_else(|e| e.into_inner()) {
        handler(event);
    }
}

/// The window's class, which also tells it from others in tests.
const CLASS: &str = "Apochromatic tray";
/// The message the icon sends.
const FROM_ICON: u32 = WM_APP + 1;
const ICON: u32 = 1;
/// Enter or Space on the icon; windows-sys leaves this sum to its users.
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;
const RETRY: usize = 1;
/// The taskbar can be too busy to answer, as it is while the user signs in.
const RETRY_AFTER_MS: u32 = 1000;
const TRIES: u32 = 10;

// All on the interface thread. Cells, because calls to Windows can bring the
// next message before they return.
thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    /// Whether the icon is to show.
    static WANTED: Cell<bool> = const { Cell::new(false) };
    /// Whether the taskbar has it.
    static ADDED: Cell<bool> = const { Cell::new(false) };
    static TRIED: Cell<u32> = const { Cell::new(0) };
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
    /// The message a new taskbar sends to every window.
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn hidden() -> bool {
    apochromatic_store::paths::hidden_run().is_some()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Makes the window. Called once, on the interface thread.
pub fn install() {
    let class = wide(CLASS);
    let created = wide("TaskbarCreated");
    // SAFETY: the texts outlive the calls, which copy them, and `procedure`
    // has the signature Windows calls it with.
    unsafe {
        TASKBAR_CREATED.set(RegisterWindowMessageW(created.as_ptr()));
        let instance = GetModuleHandleW(null());
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        });
        WINDOW.set(CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        ));
    }
}

/// Shows the icon or takes it away, and says whether it was to show before.
pub fn show(wanted: bool) -> bool {
    let before = WANTED.replace(wanted);
    if wanted && !before {
        TRIED.set(0);
        add();
    } else if !wanted && before {
        remove();
    }
    before
}

fn add() {
    // Never on the taskbar of someone at work; see `hidden_run`.
    if hidden() {
        return;
    }
    let window = WINDOW.get();
    let mut data = described(window);
    // SAFETY: `data` is filled in and lives through the calls, which copy
    // the icon.
    let added = !window.is_null() && unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0;
    ADDED.set(added);
    if added {
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        unsafe {
            Shell_NotifyIconW(NIM_SETVERSION, &data);
            KillTimer(window, RETRY);
        }
    } else if !window.is_null() && TRIED.get() < TRIES {
        TRIED.set(TRIED.get() + 1);
        // SAFETY: the window is this thread's own.
        unsafe { SetTimer(window, RETRY, RETRY_AFTER_MS, None) };
    } else {
        // Nothing would lead back to an app without windows or an icon.
        unsafe { KillTimer(window, RETRY) };
        send(Event::NoTaskbar);
    }
    release(data.hIcon);
}

fn remove() {
    let window = WINDOW.get();
    // SAFETY: the window is this thread's own, and the data is filled in.
    unsafe {
        KillTimer(window, RETRY);
        if ADDED.replace(false) {
            Shell_NotifyIconW(NIM_DELETE, &identity(window));
        }
    }
}

/// Draws the icon anew, for a taskbar that changed size.
fn redraw() {
    if !ADDED.get() {
        return;
    }
    let data = described(WINDOW.get());
    // SAFETY: as in `add`.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    release(data.hIcon);
}

fn release(icon: HICON) {
    if !icon.is_null() {
        // SAFETY: made by `icon`, and the taskbar has a copy.
        unsafe { DestroyIcon(icon) };
    }
}

fn identity(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON,
        ..Default::default()
    }
}

fn described(window: HWND) -> NOTIFYICONDATAW {
    let mut data = identity(window);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = FROM_ICON;
    data.hIcon = icon(window);
    for (to, from) in data.szTip.iter_mut().zip(wide("Apochromatic")) {
        *to = from;
    }
    data
}

/// The program's own icon at the size the taskbar shows. The window sits on
/// the main monitor, as the notification area does, so it has its scale.
fn icon(window: HWND) -> HICON {
    // SAFETY: takes the first icon of this program, which build.rs puts in
    // as number 1; null when there is none, as in tests.
    unsafe {
        let dpi = GetDpiForWindow(window).max(96);
        LoadImageW(
            GetModuleHandleW(null()),
            std::ptr::without_provenance(1),
            IMAGE_ICON,
            GetSystemMetricsForDpi(SM_CXSMICON, dpi),
            GetSystemMetricsForDpi(SM_CYSMICON, dpi),
            LR_DEFAULTCOLOR,
        )
    }
}

/// The entries of the icon's menu, with a line where there is none. The
/// first is what a click does.
fn entries() -> [Option<(Event, String)>; 3] {
    [
        Some((Event::Open, crate::fl!("tray-open"))),
        None,
        Some((Event::Quit, crate::fl!("menu-quit"))),
    ]
}

/// Shows the menu at a point of the screen and sends what is chosen.
fn menu(window: HWND, x: i32, y: i32) {
    if hidden() || MENU_OPEN.replace(true) {
        return;
    }
    let entries = entries();
    let mut flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
    if crate::ui::dir::mirrored() {
        flags |= TPM_LAYOUTRTL;
    }
    // SAFETY: the menu is made and destroyed here, and copies its texts.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        for (index, entry) in entries.iter().enumerate() {
            match entry {
                Some((_, text)) => {
                    // An ampersand would underline the next letter.
                    let text = wide(&text.replace('&', "&&"));
                    AppendMenuW(menu, MF_STRING, index + 1, text.as_ptr())
                }
                None => AppendMenuW(menu, MF_SEPARATOR, 0, null()),
            };
        }
        SetMenuDefaultItem(menu, 1, 0);
        // Without this and the empty message the menu would stay after a
        // click elsewhere.
        SetForegroundWindow(window);
        let chosen = TrackPopupMenuEx(menu, flags, x, y, window, null());
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen as usize
    };
    MENU_OPEN.set(false);
    if let Some(Some((event, _))) = chosen.checked_sub(1).and_then(|at| entries.get(at)) {
        send(*event);
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        FROM_ICON => {
            match lparam as u32 & 0xffff {
                NIN_SELECT | NIN_KEYSELECT => {
                    if !hidden() {
                        // The click lets this app come to the front, and
                        // being there already the window opens in front.
                        // SAFETY: the window is this thread's own.
                        unsafe { SetForegroundWindow(window) };
                    }
                    send(Event::Open);
                }
                WM_CONTEXTMENU => {
                    // Signed: a screen left of the main one is below zero.
                    let x = i32::from(wparam as u16 as i16);
                    let y = i32::from((wparam >> 16) as u16 as i16);
                    menu(window, x, y);
                }
                _ => {}
            }
            0
        }
        WM_TIMER if wparam == RETRY => {
            if WANTED.get() && !ADDED.get() {
                add();
            }
            0
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            redraw();
            0
        }
        // Nothing here holds up signing out or an installer.
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if let Some(event) = session_event(wparam != 0, lparam as u32) {
                send(event);
            }
            0
        }
        // From an installer, or from Task Manager or taskkill. The window
        // stays, to take the icon away.
        WM_CLOSE => {
            send(Event::Quit);
            0
        }
        _ if message != 0 && message == TASKBAR_CREATED.get() => {
            ADDED.set(false);
            if WANTED.get() {
                TRIED.set(0);
                add();
            }
            0
        }
        // SAFETY: passes on what Windows sent.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// What the end of a session asks, unless something called it off. An
/// installer that needs the app's files ends it with the same message, and
/// leaves time to ask about work that would be lost.
fn session_event(ending: bool, reason: u32) -> Option<Event> {
    match (ending, reason & ENDSESSION_CLOSEAPP != 0) {
        (false, _) => None,
        (true, true) => Some(Event::Quit),
        (true, false) => Some(Event::End),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_opens_and_quits() {
        crate::i18n::set_language(Some("en"));
        assert_eq!(
            entries(),
            [
                Some((Event::Open, "Open Apochromatic".to_owned())),
                None,
                Some((Event::Quit, "Quit Apochromatic".to_owned())),
            ]
        );
    }

    #[test]
    fn only_an_installer_leaves_time_to_ask() {
        assert_eq!(session_event(false, 0), None);
        assert_eq!(session_event(false, ENDSESSION_CLOSEAPP), None);
        assert_eq!(session_event(true, 0), Some(Event::End));
        assert_eq!(session_event(true, ENDSESSION_CLOSEAPP), Some(Event::Quit));
    }

    #[test]
    fn the_name_fits_the_tooltip() {
        let data = described(null_mut());
        let end = data.szTip.iter().position(|unit| *unit == 0).unwrap();
        assert_eq!(
            String::from_utf16(&data.szTip[..end]).unwrap(),
            "Apochromatic"
        );
    }
}
