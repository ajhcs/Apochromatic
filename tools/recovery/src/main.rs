//! Edits a PDF in the real app on Windows while another program changes the
//! file, and checks what is on disk afterwards.
//!
//! Everything runs on a desktop of its own that is never shown, or with
//! `--visible` on the screen. Input goes to the windows of the processes
//! started here, as messages: the real mouse and keyboard are not touched,
//! and neither is the clipboard or any other process.
#[cfg(not(windows))]
compile_error!("apo-recovery drives the Windows app, on Windows");

mod cases;
mod checks;
mod fixture;
mod hand;
mod read;
mod view;
#[allow(dead_code)]
#[path = "../../bench/src/win.rs"]
mod win;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use cases::Case;
use view::Renderer;

pub type Result<T> = std::result::Result<T, String>;

/// The errors of files and processes as text.
pub fn said(error: impl std::fmt::Display) -> String {
    error.to_string()
}

const USAGE: &str = "apo-recovery --exe PATH --out FOLDER [--visible] [--renderer cpu|wgpu] \
                     [--only CASE,CASE] [--rounds N]";

struct Options {
    exe: PathBuf,
    out: PathBuf,
    visible: bool,
    renderers: Vec<Renderer>,
    only: Vec<String>,
    rounds: usize,
}

impl Options {
    fn read(args: &[String]) -> Result<Self> {
        let (mut exe, mut out) = (None, None);
        let (mut visible, mut only, mut rounds) = (false, vec![], 6);
        let mut renderers = vec![Renderer::Cpu, Renderer::Gpu];
        let mut args = args.iter();
        while let Some(name) = args.next() {
            if name == "--visible" {
                visible = true;
                continue;
            }
            let value = args.next().ok_or(USAGE)?;
            match (name.as_str(), value.as_str()) {
                ("--exe", _) => exe = Some(std::path::absolute(value).map_err(said)?),
                ("--out", _) => out = Some(std::path::absolute(value).map_err(said)?),
                ("--rounds", _) => rounds = value.parse().map_err(said)?,
                ("--only", _) => only = value.split(',').map(str::to_owned).collect(),
                ("--renderer", "cpu") => renderers = vec![Renderer::Cpu],
                ("--renderer", "wgpu") => renderers = vec![Renderer::Gpu],
                _ => return Err(USAGE.into()),
            }
        }
        let names: Vec<_> = cases::ALL.iter().map(|case| case.0).collect();
        if let Some(name) = only.iter().find(|name| !names.contains(&name.as_str())) {
            return Err(format!("no case {name}, only {}", names.join(", ")));
        }
        Ok(Self {
            exe: exe.ok_or(USAGE)?,
            out: out.ok_or(USAGE)?,
            visible,
            renderers,
            only,
            rounds,
        })
    }
}

fn run(options: &Options) -> Result<()> {
    win::see_pixels();
    println!(
        "{} SHA-256 {}",
        options.exe.display(),
        read::sha_of(&options.exe)?
    );
    let version = Command::new("cmd")
        .args(["/d", "/c", "ver"])
        .output()
        .map_err(said)?;
    let place = if options.visible {
        "on the screen"
    } else {
        "on a desktop never shown"
    };
    println!(
        "{}, {place}",
        String::from_utf8_lossy(&version.stdout).trim()
    );
    let (begun, mut failed) = (Instant::now(), 0);
    let wanted = |name: &str| options.only.is_empty() || options.only.iter().any(|o| o == name);
    let cases: Vec<_> = cases::ALL.iter().filter(|case| wanted(case.0)).collect();
    let (mut number, count) = (0, cases.len() * options.renderers.len());
    for renderer in options.renderers.iter().copied() {
        for (name, case) in cases.iter().copied() {
            number += 1;
            println!("{number} of {count}: {name}, {renderer:?}");
            let folder = options
                .out
                .join(format!("{name}-{renderer:?}").to_lowercase());
            if folder.exists() {
                return Err(format!("{} is from another run", folder.display()));
            }
            fs::create_dir_all(&folder).map_err(said)?;
            let (exe, rounds) = (&*options.exe, options.rounds);
            let mut state = Case {
                exe,
                renderer,
                visible: options.visible,
                folder,
                rounds,
                drawn: "nothing drawn".into(),
                facts: vec![],
            };
            let start = Instant::now();
            let result = case(&mut state);
            let verdict = if result.is_ok() { "pass" } else { "FAIL" };
            println!(
                "{verdict} {name} [{}] {:.0} s",
                state.drawn,
                start.elapsed().as_secs_f64()
            );
            state.facts.iter().for_each(|fact| println!("     {fact}"));
            if let Err(error) = result {
                println!("     {error}");
                failed += 1;
                // Nobody should have to watch the rest of a broken run.
                if options.visible {
                    return Err(format!("stopped after {number} of {count} cases"));
                }
            }
        }
    }
    println!("{failed} failed, {:.0} s", begun.elapsed().as_secs_f64());
    checks::check(failed == 0, "not all passed")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        // Again, but on the desktop made for it.
        Some("--unseen") => Options::read(&args[1..]).and_then(|options| run(&options)),
        _ => Options::read(&args).and_then(|options| match options.visible {
            true => win::end_together().and_then(|()| run(&options)),
            false => win::on_own_desktop(&args),
        }),
    };
    if let Err(error) = done {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
