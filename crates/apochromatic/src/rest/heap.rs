//! Return unused pages in glibc's worker heaps after a burst of closes or a
//! long read. Another document can still be open, so leave shared caches alone.

use std::ffi::OsStr;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Respect allocator replacements and the user's own heap tuning.
pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| !std::env::vars_os().any(|(key, value)| custom(&key, &value)))
}

fn custom(key: &OsStr, value: &OsStr) -> bool {
    let key = key.as_encoded_bytes();
    matches!(key, b"LD_PRELOAD" | b"LD_AUDIT")
        || key.starts_with(b"MALLOC_")
        || key == b"GLIBC_TUNABLES"
            && value
                .as_encoded_bytes()
                .split(|byte| *byte == b':')
                .any(|setting| setting.starts_with(b"glibc.malloc."))
}

/// Window contents and their decoding jobs may still be dropping.
const QUIET: Duration = Duration::from_millis(500);
static DEADLINE: Mutex<Option<Instant>> = Mutex::new(None);

/// Extend the current delay if another window closes. Trimming is optional,
/// so a failed thread start can simply leave the memory available for reuse.
pub fn trim_later() {
    if !enabled() {
        return;
    }
    let mut deadline = DEADLINE.lock().unwrap_or_else(PoisonError::into_inner);
    if deadline.replace(Instant::now() + QUIET).is_none()
        && std::thread::Builder::new()
            .name("trim".into())
            .spawn(wait_and_trim)
            .is_err()
    {
        *deadline = None;
    }
}

fn wait_and_trim() {
    loop {
        let mut deadline = DEADLINE.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(wait) = deadline.and_then(|at| at.checked_duration_since(Instant::now())) else {
            *deadline = None;
            break;
        };
        drop(deadline);
        std::thread::sleep(wait);
    }
    trim_now();
}

#[allow(unsafe_code)]
pub(super) fn trim_now() {
    if !enabled() {
        return;
    }
    // SAFETY: glibc synchronizes the heaps internally. The argument is
    // the number of extra bytes to keep, and the call takes no pointers.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respect_custom_allocators_and_heap_settings() {
        let skip = |key: &str, value: &str| custom(OsStr::new(key), OsStr::new(value));
        assert!(!skip("PATH", "/bin"));
        assert!(!skip("GLIBC_TUNABLES", "glibc.cpu.hwcaps=-AVX2"));
        assert!(skip(
            "GLIBC_TUNABLES",
            "glibc.cpu.hwcaps=-AVX2:glibc.malloc.arena_max=2"
        ));
        assert!(skip("LD_PRELOAD", "liballocator.so"));
        assert!(skip("MALLOC_MMAP_THRESHOLD_", "65536"));
        assert!(skip("MALLOC_TRIM_THRESHOLD_", "0"));
    }
}
