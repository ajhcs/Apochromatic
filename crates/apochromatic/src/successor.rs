//! A fresh process in place of one that showed documents.
//!
//! In the tray the app may stay for days, and one that had documents open
//! keeps three times the memory of one that did not: graphics drivers and
//! libraries never let go of all they took, and what is left in the heap lies
//! scattered over it. So after a while in the tray the app starts itself anew
//! and ends. Nobody sees it, as there is no window.
//!
//! No file may get lost on the way. The app first stops taking files from
//! other launches, then looks whether one it took before opened a window, and
//! only then starts its successor. A launch in between is not answered, and
//! tries until it can take over itself or reach the successor.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// The option the successor is started with, and then the number of the
/// process it follows.
const OPTION: &str = "--in-tray-after=";
/// How long it waits for that one to be gone. Ending can take a while.
const PATIENCE: Duration = Duration::from_secs(20);
/// Long enough for a file taken before to have opened its window.
pub const LAST_FILES: Duration = Duration::from_millis(250);

static LEAVING: AtomicBool = AtomicBool::new(false);

/// Whether files from other launches are to be left to the successor.
pub fn leaving() -> bool {
    LEAVING.load(Ordering::SeqCst)
}

pub fn set_leaving(leaving: bool) {
    LEAVING.store(leaving, Ordering::SeqCst);
}

/// The process to follow, if `argument` tells to.
pub fn asked(argument: &str) -> Option<u32> {
    argument.strip_prefix(OPTION)?.parse().ok()
}

/// Waits for a process to end, for a while. It has let go of everything then,
/// so who takes its place is settled at once.
#[allow(unsafe_code)]
pub fn wait_for(process: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    // SAFETY: takes no pointers, and the handle is closed once, here. There
    // is none if the process is gone already.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, process);
        if !process.is_null() {
            WaitForSingleObject(process, PATIENCE.as_millis() as u32);
            CloseHandle(process);
        }
    }
}

/// Starts the successor, which waits for this process to end.
pub fn start() -> std::io::Result<()> {
    Command::new(std::env::current_exe()?)
        .arg(format!("{OPTION}{}", std::process::id()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_option_makes_a_successor() {
        assert_eq!(asked("--in-tray-after=120"), Some(120));
        assert_eq!(asked("--in-tray-after="), None);
        assert_eq!(asked("--help"), None);
    }

    #[test]
    fn waits_until_the_process_is_gone() {
        let start = std::time::Instant::now();
        let mut process = Command::new("ping")
            .args(["-n", "2", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        wait_for(process.id());
        assert!(process.try_wait().unwrap().is_some());
        assert!(start.elapsed() < PATIENCE);
    }
}
