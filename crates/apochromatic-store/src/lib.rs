//! Autosave, version history, settings and the signature library.

pub mod atomic;
pub mod bookmarks;
#[cfg(windows)]
pub mod journal;
pub mod paths;
pub mod private;
pub mod reviews;
pub mod settings;
pub mod signatures;
#[cfg(windows)]
mod swap;
pub mod versions;
