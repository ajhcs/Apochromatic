//! Apochromatic: for tests, has everything drawn by tiny-skia itself, without
//! the shortcuts of this copy, to compare with.
#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// Whether to take no shortcuts.
#[cfg(test)]
pub fn on() -> bool {
    ON.get()
}

#[cfg(not(test))]
pub const fn on() -> bool {
    false
}

/// Takes no shortcuts during `draw`.
#[cfg(test)]
pub fn draw<T>(draw: impl FnOnce() -> T) -> T {
    ON.set(true);
    let drawn = draw();
    ON.set(false);
    drawn
}
