//! The app on one PDF, with settings, caches and an instance name of its own.
use std::fs::{self, File};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::hand::{Hand, Line, Shot};
use crate::{Result, said, win};

const NO_CONSOLE: u32 = 0x0800_0000;

/// The app can use either profile, depending on how it was built.
pub const PROFILES: [&str; 2] = ["Apochromatic", "Apochromatic-dev"];

/// Shortcuts without Ctrl, which a posted message cannot hold, one colour
/// for everybody, and no notification area to stay in.
const SETTINGS: &str = r##"appearance = "light"
language = "en"
system-accent = false
animations = false
keep-in-tray = false

[keys]
comment = "F6"
markup = "F7"
thumbnails = "F8"
hide-sidebar = "F9"
close-window = "F4"
quit = "F3"
"##;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Renderer {
    Cpu,
    Gpu,
}

/// What `probe` gives, once it gives something.
pub fn until<T>(
    what: &str,
    seconds: f64,
    mut probe: impl FnMut() -> Result<Option<T>>,
) -> Result<T> {
    let end = Instant::now() + Duration::from_secs_f64(seconds);
    loop {
        if let Some(found) = probe()? {
            return Ok(found);
        }
        if Instant::now() > end {
            return Err(format!("no {what} after {seconds} s"));
        }
        sleep(Duration::from_millis(20));
    }
}

pub struct View {
    pub child: Child,
    pub hand: Hand,
    log: PathBuf,
    /// Where pictures go, and how many there are.
    shots: PathBuf,
    count: usize,
}

impl View {
    /// `folder` has the profile and gets the logs and pictures.
    pub fn open(
        exe: &Path,
        folder: &Path,
        pdf: &Path,
        renderer: Renderer,
        visible: bool,
    ) -> Result<Self> {
        let view = Self::launch(exe, folder, Some(pdf), renderer)?;
        until("first page", 25.0, || {
            Ok(view.log()?.contains("pages whole").then_some(()))
        })?;
        view.settled(visible)
    }

    /// The same without a document.
    pub fn open_empty(
        exe: &Path,
        folder: &Path,
        renderer: Renderer,
        visible: bool,
    ) -> Result<Self> {
        Self::launch(exe, folder, None, renderer)?.settled(visible)
    }

    fn launch(exe: &Path, folder: &Path, pdf: Option<&Path>, renderer: Renderer) -> Result<Self> {
        let home = folder.join("profile");
        for name in PROFILES {
            let settings = home.join(name).join(format!("{name}.toml"));
            if !settings.exists() {
                fs::create_dir_all(home.join(name)).map_err(said)?;
                fs::write(settings, SETTINGS).map_err(said)?;
            }
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let log = folder.join(format!("startup-{}.log", now.as_millis()));
        let mut child = Command::new(exe)
            .args(pdf)
            .env_remove("WGPU_BACKEND")
            .env_remove("APOCHROMATIC_HIDDEN")
            .env(
                "ICED_BACKEND",
                if renderer == Renderer::Cpu {
                    "tiny-skia"
                } else {
                    "wgpu"
                },
            )
            .env("APOCHROMATIC_LANG", "en")
            .env("APOCHROMATIC_STARTUP", now.as_micros().to_string())
            .env("APPDATA", &home)
            .env("LOCALAPPDATA", &home)
            .env("USERNAME", format!("apo-recovery-{}", now.as_nanos()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&log).map_err(said)?)
            .creation_flags(NO_CONSOLE)
            .spawn()
            .map_err(said)?;
        let number = child.id();
        let window = until("window", 25.0, || match child.try_wait().map_err(said)? {
            Some(code) => Err(format!("the app ended with {code}")),
            None => Ok(win::windows_of(number).first().copied()),
        });
        let window = window.inspect_err(|_| {
            let _ = child.kill();
        })?;
        let hand = Hand::new(window, number);
        let count = fs::read_dir(folder).map_err(said)?.count();
        Ok(Self {
            child,
            hand,
            log,
            shots: folder.to_owned(),
            count,
        })
    }

    /// At the size of the cases, and still.
    fn settled(self, visible: bool) -> Result<Self> {
        let hand = self.hand;
        hand.place(visible)?;
        let size = hand.fit();
        let want = |n: i32| (n * hand.dpi() as i32 + 48) / 96;
        if size != (want(crate::hand::SIZE.0), want(crate::hand::SIZE.1)) {
            return Err(format!("the window stays at {size:?}"));
        }
        hand.still()?;
        Ok(self)
    }

    pub fn log(&self) -> Result<String> {
        Ok(String::from_utf8_lossy(&fs::read(&self.log).map_err(said)?).into_owned())
    }

    /// What the log says draws: the renderer, the adapter and its interface.
    pub fn drawn_by(&self, renderer: Renderer) -> Result<String> {
        let log = self.log()?;
        let after = |what: &str| {
            log.lines()
                .rfind(|line| line.contains(what))
                .and_then(|line| line.split(what).nth(1))
        };
        let software = log.contains("software compositor");
        match (renderer, after("adapter found: ")) {
            (Renderer::Cpu, None) if software => Ok("tiny-skia".into()),
            (Renderer::Gpu, Some(adapter)) if !software => {
                let warp = ["Microsoft Basic", "WARP", "llvmpipe"]
                    .iter()
                    .any(|name| adapter.contains(name));
                Ok(format!(
                    "wgpu{}: {adapter}",
                    if warp { " SOFTWARE FALLBACK" } else { "" }
                ))
            }
            (Renderer::Gpu, _) if software => Ok("SOFTWARE FALLBACK: tiny-skia".into()),
            _ => Err(format!("the log does not say what draws: {log}")),
        }
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// A picture of the window at rest, kept under this name.
    pub fn snap(&mut self, name: &str) -> Result<Shot> {
        let shot = self.hand.still()?;
        self.count += 1;
        shot.save(&self.shots.join(format!("{:02}-{name}.png", self.count)))?;
        Ok(shot)
    }

    pub fn lines(&self) -> Result<Vec<Line>> {
        self.hand.lines(&self.hand.shot()?)
    }

    pub fn says(&self, text: &str) -> Result<bool> {
        Ok(places(&self.lines()?, text).next().is_some())
    }

    pub fn warp(&self) -> Result<bool> {
        Ok(self.log()?.contains("Microsoft Basic Render Driver"))
    }

    pub fn text_and_save(&self, text: &str) -> Result<()> {
        let hold = if self.warp()? { 3000 } else { 200 };
        self.hand.text_and_save(text, Duration::from_millis(hold))
    }

    /// On WARP a single frame took 450–700 ms in CI. A quarter second of
    /// unchanged pixels can still be the frame before a form or toolbar edit.
    pub fn after_edit(&self) -> Result<()> {
        if self.warp()? {
            self.hand.still_for(Duration::from_millis(1500))?;
        } else {
            self.hand.still()?;
        }
        Ok(())
    }

    /// Check text under a caret, keeping the unmodified frame as evidence.
    /// Buttons and transient notices always use the ordinary screen reader.
    pub fn wait_entry(&mut self, text: &str) -> Result<()> {
        until(&format!("“{text}” in the comment"), 12.0, || {
            if !self.running() {
                return Err("the app closed while typing".into());
            }
            Ok(self.hand.entry(text)?.then_some(()))
        })
        .inspect_err(|_| {
            let _ = self.snap("missing-entry");
        })
    }

    pub fn wait_for(&mut self, text: &str, seconds: f64) -> Result<Vec<Line>> {
        // Leave the duration tests and their clocks alone. A posted click
        // may have to wait behind several frames before a dialog opens.
        let seconds = if self.warp()? && text != "Could not save" {
            seconds.max(20.0)
        } else {
            seconds
        };
        let found = until(&format!("“{text}” on screen"), seconds, || {
            if !self.running() {
                return Err(format!("the app ended instead of saying “{text}”"));
            }
            let lines = self.lines()?;
            let there = places(&lines, text).next().is_some();
            Ok(there.then_some(lines))
        });
        found.or_else(|error| {
            let _ = self.snap("missing");
            // What brings it back says who lost it.
            type Nudge = fn(Hand) -> Result<()>;
            let nudges: [(&str, Nudge); 2] =
                [("a paint", Hand::paint), ("a pointer move", Hand::nudge)];
            for (name, nudge) in nudges {
                nudge(self.hand)?;
                sleep(Duration::from_millis(500));
                if self.says(text)? {
                    println!("     LATE: “{text}” came only after {name}");
                    let _ = self.snap("late");
                    return Err(format!("{error}, but after {name}"));
                }
            }
            Err(error)
        })
    }

    /// Clicks what reads so, by itself rather than in a sentence if there is
    /// a choice, and the last one: dialogs are drawn last and low.
    pub fn press(&mut self, label: &str) -> Result<()> {
        self.wait_for(label, 8.0)?;
        let lines = self.hand.lines(&self.hand.still()?)?;
        let (alone, others): (Vec<_>, Vec<_>) = lines
            .into_iter()
            .partition(|line| plain(&line.text) == plain(label));
        let place = places(&alone, label)
            .last()
            .or_else(|| places(&others, label).last());
        let [x, y, u, v] = place.ok_or(format!("“{label}” went away"))?;
        self.hand.click(((x + u) / 2, (y + v) / 2))
    }

    pub fn wait_exit(&mut self, seconds: f64) -> Result<()> {
        until("end of the app", seconds, || {
            Ok((!self.running()).then_some(()))
        })
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // Only the process started here.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Where whole words in a line read like `label`, whatever is between them.
pub fn places<'a>(lines: &'a [Line], label: &str) -> impl Iterator<Item = [i32; 4]> + 'a {
    let label = plain(label);
    lines.iter().flat_map(move |line| {
        let label = label.clone();
        (0..line.words.len()).filter_map(move |first| {
            let mut text = String::new();
            for (last, word) in line.words.iter().enumerate().skip(first) {
                text += &plain(&word.0);
                if text == label {
                    let (a, b) = (line.words[first].1, line.words[last].1);
                    return Some([a[0], a[1].min(b[1]), b[2], a[3].max(b[3])]);
                }
                if !label.starts_with(&text) {
                    break;
                }
            }
            None
        })
    })
}
