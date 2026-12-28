//! Gives back what documents took, once the last of them has closed: the app
//! may stay in the tray, or on the start window, for days.
//!
//! Every document frees its own when its window closes. This is about what
//! is shared between them and kept for the next one.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

#[cfg(all(target_os = "linux", target_env = "gnu"))]
pub mod heap;

/// How long after the window closes: threads of the document still end, and
/// whoever opens the next one at once has everything ready.
const SOON: Duration = Duration::from_secs(2);
/// When the graphics driver has freed its own, which it does after 6 to 8 s.
#[cfg(windows)]
const DRIVER_DONE: Duration = Duration::from_secs(8);

/// Counts openings and closings, so that a rest that is over is given up.
static TURN: AtomicU32 = AtomicU32::new(0);

type Handler = Box<dyn Fn() + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Calls `handler`, on a thread of its own, when a rest has freed all it can.
pub fn set_handler(handler: impl Fn() + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(handler));
}

/// A document opens: nothing is freed for now.
pub fn end() {
    TURN.fetch_add(1, Ordering::Relaxed);
}

/// No document is open anymore, or the last window without one has closed.
pub fn begin() {
    let turn = TURN.fetch_add(1, Ordering::Relaxed) + 1;
    let resting = move || TURN.load(Ordering::Relaxed) == turn;
    // Without the thread everything stays, as it does between documents.
    let _ = std::thread::Builder::new()
        .name("rest".into())
        .spawn(move || {
            std::thread::sleep(SOON);
            if !resting() {
                return;
            }
            release();
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            heap::trim_now();
            #[cfg(windows)]
            {
                compact();
                std::thread::sleep(DRIVER_DONE);
                if !resting() {
                    return;
                }
                compact();
                if let Some(handler) = &*HANDLER.lock().unwrap_or_else(PoisonError::into_inner) {
                    handler();
                }
            }
        });
}

/// Frees what the next document finds or makes again. Safe at any time: who
/// uses a part still holds it.
fn release() {
    crate::sheet::release_faces();
    apochromatic_pdf::fonts::release();
    apochromatic_image::svg::release_fonts();
    apochromatic_image::threads::release();
}

/// Returns the free memory of the heap to Windows, which otherwise keeps it
/// for this process.
#[cfg(windows)]
#[allow(unsafe_code)]
fn compact() {
    use windows_sys::Win32::System::Memory::{
        GetProcessHeap, HeapCompact, HeapOptimizeResources, HeapSetInformation,
    };
    // HEAP_OPTIMIZE_RESOURCES_INFORMATION: version 1, no flags.
    let how: [u32; 2] = [1, 0];
    // SAFETY: `how` is what this call reads, of the size given; without a
    // heap it is for all heaps. The process's own heap is always there and
    // is locked by the call.
    unsafe {
        HeapSetInformation(
            std::ptr::null_mut(),
            HeapOptimizeResources,
            (&raw const how).cast(),
            size_of_val(&how),
        );
        HeapCompact(GetProcessHeap(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_fonts_are_freed_and_read_again() {
        let book = apochromatic_pdf::fonts::book();
        assert!(std::sync::Arc::ptr_eq(
            &book,
            &apochromatic_pdf::fonts::book()
        ));
        let freed = std::sync::Arc::downgrade(&book);
        drop(book);
        release();
        #[cfg(windows)]
        compact();
        // Other tests run beside this one and may hold the fonts for a moment;
        // what holds them for good still fails here.
        let patience = std::time::Instant::now() + Duration::from_secs(30);
        while freed.strong_count() > 0 && std::time::Instant::now() < patience {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(freed.strong_count(), 0);
        let style = apochromatic_fonts::Style::default();
        assert!(
            !apochromatic_pdf::fonts::book()
                .closest("Arial", style)
                .family
                .is_empty()
        );
    }
}
