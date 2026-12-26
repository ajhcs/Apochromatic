//! One process that opens and closes files: what a closed document leaves.
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::frames::Row;
use crate::options::{Build, Options};
use crate::rounds::{Book, wait_for_quiet};
use crate::settle::{CLOSED, End, OPENED, Rule};
use crate::viewer::{Home, PATIENCE, Viewer, command, settle};
use crate::win::{self, Process, Window};
use crate::{Result, map, said};

const FULL: Rule = Rule::fixed(20.0);

struct Steps<'a> {
    o: &'a Options,
    book: &'a mut Book,
    build: &'a Build,
    home: Home,
    round: usize,
}

pub fn steps(o: &Options) -> Result<()> {
    let mut book = Book::open(o)?;
    for round in 0..o.rounds.unwrap_or(1) {
        for build in &o.builds {
            wait_for_quiet(o);
            println!("{} {round}", build.name);
            println!("  memory   commit     peak  threads   waited");
            let mut steps = Steps {
                o,
                book: &mut book,
                build,
                home: Home::new()?,
                round,
            };
            steps.run()?;
        }
    }
    Ok(())
}

impl Steps<'_> {
    fn run(&mut self) -> Result<()> {
        let log = format!("steps,{},{}", self.build.name, self.round);
        let log = self.book.path(&log, "log");
        let mut viewer = Viewer::start(command(self.build, &self.home.0, true), log)?;
        viewer.window()?;
        self.line(&viewer.child, "start window", OPENED)?;
        for file in self.o.files.iter().flatten() {
            let name = file.file_name().unwrap_or_default().to_string_lossy();
            let document = self.hand_over(&mut viewer, Some(file))?;
            self.line(&viewer.child, &format!("open {name}"), OPENED)?;
            self.hand_over(&mut viewer, None)?;
            document.close();
            viewer.until("end of the window", |viewer| {
                let open = win::windows_of(viewer.child.id());
                Ok((!open.contains(&document)).then_some(()))
            })?;
            self.line(&viewer.child, &format!("closed {name}"), CLOSED)?;
        }
        for window in win::windows_of(viewer.child.id()) {
            window.close();
        }
        // It gives way to a fresh process in the tray, or simply ends.
        let end = Instant::now() + PATIENCE;
        let ended = loop {
            let ended = viewer.child.try_wait().map_err(said)?;
            if ended.is_some() || Instant::now() > end {
                break ended;
            }
            sleep(Duration::from_millis(50));
        };
        // The number stays its own for as long as `viewer` is held.
        match (win::started_by(viewer.child.id()), ended) {
            (Some(fresh), _) => {
                self.line(&fresh, "no window, started anew", OPENED)?;
                if self.o.map {
                    print!("{}", map::describe(&fresh, 12));
                }
            }
            (None, Some(ended)) => println!("  ended with {ended}, nothing in the tray"),
            (None, None) => self.line(&viewer.child, "no window", OPENED)?,
        }
        Ok(())
    }

    /// Opens a file, or a start window, the way a second launch does.
    fn hand_over(&self, viewer: &mut Viewer, file: Option<&Path>) -> Result<Window> {
        let process = viewer.child.id();
        let before = win::windows_of(process);
        let mut second = command(self.build, &self.home.0, true)
            .args(file)
            .spawn()
            .map_err(said)?;
        let opened = viewer.until("window of a second launch", |_| {
            let mut now = win::windows_of(process).into_iter();
            Ok(now.find(|window| !before.contains(window)))
        });
        if opened.is_err() {
            let _ = second.kill();
        }
        second.wait().map_err(said)?;
        opened
    }

    fn line(&mut self, process: &impl Process, what: &str, rule: Rule) -> Result<()> {
        let rule = match (self.o.wait, self.o.full) {
            (Some(seconds), _) => Rule::fixed(seconds),
            (None, true) => FULL,
            (None, false) => rule,
        };
        let (history, end) = settle(process, rule)?;
        let run = what.replace(',', "");
        let run = format!("{run},{},{}", self.build.name, self.round);
        self.book.history(&run, &history)?;
        let usage = win::usage(process)?;
        let waited = history.last().map_or(0.0, |(at, _)| *at);
        let threads = win::threads(process.number()) as f64;
        println!(
            "{:8.1} {:8.1} {:8.1} {threads:8} {waited:6.1} s  {what}{}",
            usage.private_ws_mb,
            usage.commit_mb,
            usage.peak_ws_mb,
            if end == End::TimedOut {
                "  STILL MOVES"
            } else {
                ""
            }
        );
        let row = [
            ("memory MB", usage.private_ws_mb),
            ("commit MB", usage.commit_mb),
            ("peak working set MB", usage.peak_ws_mb),
            ("threads", threads),
            ("settled s", waited),
            ("timed out", f64::from(u8::from(end == End::TimedOut))),
        ];
        let row = Row::from(row.map(|(name, value)| (name.to_owned(), value)));
        self.book.write(&run, &Ok(row))
    }
}
