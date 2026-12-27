//! A viewer that was started to be measured.
use std::fs::{self, File};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::frames::{Step, steps};
use crate::options::Build;
use crate::settle::{EVERY, End, Rule, Sample};
use crate::win::{self, Window};
use crate::{Result, said};

/// Longest wait for a window or a picture.
pub const PATIENCE: Duration = Duration::from_secs(25);
const NO_CONSOLE: u32 = 0x0800_0000;

/// A folder that goes away with this.
pub struct Home(pub PathBuf);

impl Home {
    pub fn new() -> Result<Self> {
        let home = std::env::temp_dir().join(format!("apo-bench-{}", now().as_nanos()));
        fs::create_dir_all(&home).map_err(said)?;
        Ok(Self(home))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // The viewer that was ended may hold a file a moment longer.
        for _ in 0..20 {
            if fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            sleep(Duration::from_millis(50));
        }
    }
}

fn now() -> Duration {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default()
}

/// The app with settings, caches and an instance name of its own. `hidden`
/// has it show no window at all, see `startup.rs` of the app.
pub fn command(build: &Build, home: &Path, hidden: bool) -> Command {
    let mut command = Command::new(&build.exe);
    let name = home.file_name().unwrap_or_default();
    command
        .env_remove("WGPU_BACKEND")
        .env_remove("ICED_BACKEND")
        .env_remove("APOCHROMATIC_HIDDEN")
        .env_remove("APOCHROMATIC_STARTUP")
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home)
        .env("USERNAME", name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(NO_CONSOLE);
    if hidden {
        command.env("APOCHROMATIC_HIDDEN", home);
    }
    command.envs(build.env.iter().map(|(name, value)| (name, value)));
    command
}

pub struct Viewer {
    pub child: Child,
    log: PathBuf,
    /// When it was asked for. The log counts from here.
    asked: Duration,
}

impl Viewer {
    pub fn start(mut command: Command, log: PathBuf) -> Result<Self> {
        let output = File::create(&log).map_err(said)?;
        let asked = now();
        let child = command
            .env("APOCHROMATIC_STARTUP", asked.as_micros().to_string())
            .stderr(output)
            .spawn()
            .map_err(said)?;
        Ok(Self { child, log, asked })
    }

    /// What `found` gives, once it gives something.
    pub fn until<T>(
        &mut self,
        what: &str,
        mut found: impl FnMut(&Self) -> Result<Option<T>>,
    ) -> Result<T> {
        let end = Instant::now() + PATIENCE;
        loop {
            if let Some(found) = found(self)? {
                return Ok(found);
            }
            if let Some(ended) = self.child.try_wait().map_err(said)? {
                return Err(format!("no {what}, the viewer ended with {ended}"));
            }
            if Instant::now() > end {
                return Err(format!("no {what} after {} s", PATIENCE.as_secs()));
            }
            sleep(Duration::from_millis(5));
        }
    }

    pub fn window(&mut self) -> Result<Window> {
        self.until("window", |viewer| {
            Ok(win::windows_of(viewer.child.id()).first().copied())
        })
    }

    pub fn steps(&self) -> Result<Vec<Step>> {
        let text = fs::read(&self.log).map_err(said)?;
        Ok(steps(&String::from_utf8_lossy(&text)))
    }

    /// Milliseconds since it was asked for, as in its log.
    pub fn clock(&self) -> f64 {
        now().saturating_sub(self.asked).as_secs_f64() * 1000.0
    }

    /// Waits until the viewer has nothing left to do: hardly any processor
    /// time for 0.4 s. Goes on after `most` seconds in any case.
    pub fn idle(&self, most: f64) -> Result<()> {
        let end = Instant::now() + Duration::from_secs_f64(most);
        let (mut before, mut calm) = (win::usage(&self.child)?.cpu_ms, 0);
        while calm < 4 && Instant::now() < end {
            sleep(Duration::from_millis(100));
            let cpu = win::usage(&self.child)?.cpu_ms;
            calm = if cpu - before < 5.0 { calm + 1 } else { 0 };
            before = cpu;
        }
        Ok(())
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        // Only the process started here.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Samples the memory of a process until the rule ends it.
pub fn settle(process: &impl win::Process, rule: Rule) -> Result<(Vec<Sample>, End)> {
    let start = Instant::now();
    let mut history = vec![];
    loop {
        let at = start.elapsed().as_secs_f64();
        history.push((at, win::usage(process)?.private_ws_mb));
        if let Some(end) = rule.ended(&history) {
            return Ok((history, end));
        }
        let next = start + Duration::from_secs_f64(history.len() as f64 * EVERY);
        sleep(next.saturating_duration_since(Instant::now()));
    }
}
