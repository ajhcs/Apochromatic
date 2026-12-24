//! Shared pieces of the Apochromatic application.

pub mod default_app;
pub mod dialog;
pub mod dnd;
#[cfg(target_os = "macos")]
mod dnd_macos;
#[cfg(windows)]
mod dnd_windows;
pub mod drag;
pub mod filetype;
pub mod font_index;
pub mod i18n;
pub mod image;
pub mod info;
pub mod input;
#[cfg(unix)]
pub mod instance;
#[cfg(windows)]
#[path = "instance_windows.rs"]
pub mod instance;
pub mod markdown;
#[cfg(target_os = "macos")]
pub mod menu_macos;
pub mod omarchy;
pub mod paste;
pub mod pdf;
pub mod portal;
pub mod print;
#[cfg(target_os = "macos")]
mod print_macos;
#[cfg(windows)]
mod print_windows;
pub mod rest;
pub mod sheet;
pub mod shortcuts;
pub mod startup;
#[cfg(windows)]
pub mod successor;
#[cfg(target_os = "macos")]
pub mod title_bar_macos;
#[cfg(windows)]
#[path = "tray_windows.rs"]
pub mod tray;
pub mod ui;
// scramble-ui's layout macros, which follow the interface's direction,
// where Apochromatic's own were.
pub use scramble_ui::{column, line, row};
