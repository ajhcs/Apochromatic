//! Measures Apochromatic on Windows: how fast it paints, starts and settles.
//!
//! Everything runs on a desktop of its own that is never shown. Input goes to
//! the windows of the processes started here, as messages: the real mouse and
//! keyboard are not touched, and no other process is.
#[cfg(not(windows))]
compile_error!("apo-bench measures the Windows app, on Windows");

mod frames;
mod launch;
mod map;
mod options;
mod paint;
mod rounds;
mod settle;
mod stats;
mod steps;
mod viewer;
mod win;

use options::Options;

pub type Result<T> = std::result::Result<T, String>;

/// The errors of files and processes as text.
pub fn said(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("settle") => launch::compare_rules(&args[1..]),
        // Again, but on the desktop made for it.
        Some("--unseen") => Options::read(&args[1..]).and_then(|o| {
            win::see_pixels();
            match o.command.as_str() {
                "paint" => paint::paint(&o),
                "launch" => launch::launch(&o),
                _ => steps::steps(&o),
            }
        }),
        _ => Options::read(&args).and_then(|_| win::on_own_desktop(&args)),
    };
    if let Err(error) = done {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
