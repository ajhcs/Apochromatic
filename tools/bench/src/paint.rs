//! How fast a document scrolls when it is drawn on the CPU.
use std::fs;
use std::thread::sleep;
use std::time::Duration;

use crate::frames::{Row, frames};
use crate::options::Options;
use crate::rounds::{Book, Case, measure};
use crate::viewer::{Home, Viewer, command};
use crate::{Result, said, win};

pub fn paint(o: &Options) -> Result<()> {
    let mut book = Book::open(o)?;
    measure(o, &mut book, &["total"], |book, build, case, name| {
        run(o, book, build, case, name)
    })
}

fn run(o: &Options, book: &Book, build: usize, case: &Case, name: &str) -> Result<Row> {
    let home = Home::new()?;
    let settings = home.0.join("Apochromatic-dev");
    fs::create_dir_all(&settings).map_err(said)?;
    let text = "animations = true\n";
    fs::write(settings.join("Apochromatic-dev.toml"), text).map_err(said)?;
    let mut command = command(&o.builds[build], &home.0, false);
    command.env("ICED_BACKEND", &o.backend).args(&case.file);
    let mut viewer = Viewer::start(command, book.path(name, "log"))?;
    let window = viewer.window()?;
    // A quick run goes on as soon as the viewer has nothing left to do.
    let wait = |viewer: &Viewer, seconds: f64| {
        if o.wait.is_none() && !o.full {
            return viewer.idle(seconds);
        }
        sleep(Duration::from_secs_f64(o.wait.unwrap_or(seconds)));
        Ok(())
    };
    if case.cores != 0 {
        win::keep_to(&viewer.child, case.cores)?;
    }
    wait(&viewer, 2.0)?;
    let got = window.resize(case.size);
    if got != case.size {
        return Err(format!("the window is {got:?}"));
    }
    wait(&viewer, 2.5)?;
    window.wheel(20, 1.0, o.delta, o.sideways);
    wait(&viewer, 1.5)?;
    let (before, from) = (win::usage(&viewer.child)?, viewer.clock());
    window.wheel(o.notches, o.seconds, o.delta, o.sideways);
    let (after, to) = (win::usage(&viewer.child)?, viewer.clock());
    if o.shot {
        sleep(Duration::from_millis(1500));
        window.shot(&book.path(name, "bmp"))?;
    }
    // Without the start of the movement.
    let mut row = frames(&viewer.steps()?, from + 200.0, to).ok_or("too few frames")?;
    let cpu = (after.cpu_ms - before.cpu_ms) / (to - from) * 1000.0;
    row.extend([
        ("cpu_ms_per_s".into(), cpu),
        ("private_ws_mb".into(), after.private_ws_mb),
        ("peak_ws_mb".into(), after.peak_ws_mb),
    ]);
    Ok(row)
}
