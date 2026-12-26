//! Says where the time goes between a launch and the first picture.
//!
//! Set `APOCHROMATIC_STARTUP` to the time of the launch, in microseconds
//! since 1970, and each step is written to standard error with the
//! milliseconds since then. Without it nothing is logged, and a step costs
//! one check of a number. `apo-bench` in `tools/bench` launches the app this
//! way and sums many launches up.
//!
//! To measure without disturbing whoever uses the computer, set
//! `APOCHROMATIC_HIDDEN` to an existing folder, by its full path (Windows
//! only, not for users). No window or dialog is then shown, listed in the
//! taskbar or focused (`hidden.rs` in the vendored winit), settings and
//! caches live in that folder, and only launches with the same folder talk
//! to each other. Redraws are posted instead of asked of Windows, which
//! paints no hidden window, so the times of presenting may differ.
//!
//! Also here: what `main` starts ahead of the first window.

use std::future::Future;
use std::io;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The log target the vendored iced crates mark their steps with.
const TARGET: &str = "startup";
const VARIABLE: &str = "APOCHROMATIC_STARTUP";

struct Steps {
    launched: SystemTime,
}

impl log::Log for Steps {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target() == TARGET
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let since = self.launched.elapsed().unwrap_or_default();
            eprintln!("{:8.1} ms  {}", since.as_secs_f64() * 1000.0, record.args());
        }
    }

    fn flush(&self) {}
}

/// Listens to the steps if the environment asks for them. Called first
/// thing in `main`.
pub fn listen() {
    static STEPS: OnceLock<Steps> = OnceLock::new();
    let Some(micros) = std::env::var(VARIABLE)
        .ok()
        .and_then(|value| value.parse().ok())
    else {
        return;
    };
    let steps = STEPS.get_or_init(|| Steps {
        launched: UNIX_EPOCH + Duration::from_micros(micros),
    });
    if log::set_logger(steps).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

/// Notes that a step is done.
pub fn mark(step: &str) {
    log::info!(target: TARGET, "{step}");
}

/// Has the fonts made ready by a thread of its own, while the window is made.
/// The first text waits for it to finish. On Windows the installed ones are
/// listed ahead only if a file is `opening`, which may need them; the start
/// window seldom does, and lists them itself then.
pub fn load_fonts(opening: bool) {
    use iced::advanced::graphics::text::{font_system, read_installed};
    let started = std::thread::Builder::new()
        .name("ui-fonts".into())
        .spawn(move || {
            let _ = font_system();
            if opening {
                read_installed();
            }
        });
    // Without the thread the first text lists them.
    drop(started);
}

/// Has the installed fonts listed ahead, as above, if the interface is in a
/// language the bundled fonts have no letters for. Called once the language is
/// known.
pub fn load_fonts_of_language() {
    if in_bundled_fonts(&crate::fl!("language-name")) {
        return;
    }
    let started = std::thread::Builder::new()
        .name("ui-fonts".into())
        .spawn(iced::advanced::graphics::text::read_installed);
    drop(started);
}

/// Whether a language is written in Latin, Greek or Cyrillic letters, going by
/// its own name for itself. A wrong answer costs time or memory, not looks.
fn in_bundled_fonts(name: &str) -> bool {
    name.chars()
        .all(|letter| matches!(letter, '\0'..='\u{52f}' | '\u{1e00}'..='\u{20ff}'))
}

/// Threads for iced's futures. They only pass on what other threads work
/// out, so they need not be as many as the computer has cores.
const FUTURE_THREADS: usize = 4;

/// Runs iced's futures on a few threads. Its own executor starts one for
/// each core, 32 on some computers.
pub struct Executor(iced::futures::executor::ThreadPool);

impl iced::Executor for Executor {
    fn new() -> io::Result<Self> {
        iced::futures::executor::ThreadPool::builder()
            .pool_size(FUTURE_THREADS)
            .name_prefix("futures-")
            .create()
            .map(Self)
    }

    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        self.0.spawn_ok(future);
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        iced::futures::executor::block_on(future)
    }
}

#[cfg(test)]
mod tests {
    use super::in_bundled_fonts;

    #[test]
    fn languages_with_letters_of_their_own_want_installed_fonts() {
        for name in [
            "English",
            "Ti\u{1ebf}ng Vi\u{1ec7}t",
            "\u{420}\u{443}\u{441}",
        ] {
            assert!(in_bundled_fonts(name), "{name}");
        }
        for name in [
            "\u{d55c}\u{ad6d}\u{c5b4}",
            "\u{5e2}\u{5d1}\u{5e8}",
            "\u{4e2d}",
        ] {
            assert!(!in_bundled_fonts(name), "{name}");
        }
    }
}
