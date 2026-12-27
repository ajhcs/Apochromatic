//! What the command line asks for.
use std::path::PathBuf;

use crate::Result;

pub const USAGE: &str = "apo-bench paint  --build NAME=EXE[,ENV=VALUE]... --file FILE... --out DIR
    [--size 3840x2160]... [--cores 16-19|all]... [--notches 60] [--seconds 3]
    [--delta -240] [--sideways] [--backend tiny-skia] [--shot]
        scrolls each file and times the frames drawn on the CPU
apo-bench launch --build NAME=EXE[,ENV=VALUE]... [--file FILE|none]... --out DIR
    [--hidden] [--map]
        times launches up to the first picture, then what the app holds once
        it has settled; --map lists the largest pieces of memory
apo-bench steps  --build NAME=EXE... --file FILE... --out DIR [--map]
        opens and closes the files in one process: what stays behind
apo-bench settle DIR/histories.csv...
        replays recorded memory with other rules for when it has settled

for the first three
    --quick         the default: few runs, until the difference is known to
                    within --precision percent (3), and adaptive waits
    --full          8 rounds and fixed waits, for before a release
    --rounds N      that many, whatever the spread
    --wait SECONDS  fixed waits of that length instead
    --when-quiet    holds each run back while a compiler or linker runs, and repeats
                    it if one started meanwhile
    --wait-while F  holds each run back while the file F exists
Builds take turns. The first one is what the others are compared with. DIR gets
runs.csv, histories.csv and the log of each run.";

#[derive(Clone, Debug)]
pub struct Build {
    pub name: String,
    pub exe: PathBuf,
    pub env: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct Options {
    pub command: String,
    pub builds: Vec<Build>,
    pub files: Vec<Option<PathBuf>>,
    pub out: PathBuf,
    pub full: bool,
    pub rounds: Option<usize>,
    pub precision: f64,
    pub wait: Option<f64>,
    pub when_quiet: bool,
    pub wait_while: Option<PathBuf>,
    pub sizes: Vec<(i32, i32)>,
    pub cores: Vec<(String, usize)>,
    pub notches: u32,
    pub seconds: f64,
    pub delta: i16,
    pub sideways: bool,
    pub backend: String,
    pub shot: bool,
    pub hidden: bool,
    pub map: bool,
}

impl Options {
    pub fn read(args: &[String]) -> Result<Self> {
        let mut args = args.iter();
        let command = args.next().cloned().unwrap_or_default();
        if !["paint", "launch", "steps"].contains(&command.as_str()) {
            return Err(USAGE.into());
        }
        let mut o = Self {
            command,
            builds: vec![],
            files: vec![],
            out: PathBuf::new(),
            full: false,
            rounds: None,
            precision: 0.03,
            wait: None,
            when_quiet: false,
            wait_while: None,
            sizes: vec![],
            cores: vec![],
            notches: 60,
            seconds: 3.0,
            delta: -240,
            sideways: false,
            backend: "tiny-skia".into(),
            shot: false,
            hidden: false,
            map: false,
        };
        while let Some(name) = args.next() {
            match name.as_str() {
                "--quick" => o.full = false,
                "--full" => o.full = true,
                "--when-quiet" => o.when_quiet = true,
                "--sideways" => o.sideways = true,
                "--shot" => o.shot = true,
                "--hidden" => o.hidden = true,
                "--map" => o.map = true,
                _ => {
                    let value = args
                        .next()
                        .ok_or(format!("{name} needs a value\n{USAGE}"))?;
                    o.set(name, value)?;
                }
            }
        }
        if o.builds.is_empty() || o.out.as_os_str().is_empty() {
            return Err(USAGE.into());
        }
        if o.command == "launch" && o.files.is_empty() {
            o.files.push(None);
        }
        if o.files.is_empty() || o.command != "launch" && o.files.contains(&None) {
            return Err(format!("{} needs a --file\n{USAGE}", o.command));
        }
        if o.sizes.is_empty() {
            o.sizes.push((3840, 2160));
        }
        if o.cores.is_empty() {
            o.cores.push(("16-19".into(), mask("16-19")?));
        }
        Ok(o)
    }

    fn set(&mut self, name: &str, value: &str) -> Result<()> {
        fn number<T: std::str::FromStr>(name: &str, value: &str) -> Result<T> {
            value.parse().map_err(|_| format!("{name} {value}?"))
        }
        match name {
            "--build" => self.builds.push(build(value)?),
            "--file" => self.files.push((value != "none").then(|| value.into())),
            "--out" => self.out = value.into(),
            "--rounds" => self.rounds = Some(number::<usize>(name, value)?.max(1)),
            "--precision" => self.precision = number::<f64>(name, value)? / 100.0,
            "--wait" => self.wait = Some(number(name, value)?),
            "--wait-while" => self.wait_while = Some(value.into()),
            "--size" => {
                let (w, h) = value.split_once('x').ok_or("--size WxH")?;
                self.sizes.push((number(name, w)?, number(name, h)?));
            }
            "--cores" => self.cores.push((value.into(), mask(value)?)),
            "--notches" => self.notches = number(name, value)?,
            "--seconds" => self.seconds = number(name, value)?,
            "--delta" => self.delta = number(name, value)?,
            "--backend" => self.backend = value.into(),
            _ => return Err(format!("{name}?\n{USAGE}")),
        }
        Ok(())
    }
}

fn build(value: &str) -> Result<Build> {
    let mut parts = value.split(',');
    let (name, exe) = parts
        .next()
        .and_then(|first| first.split_once('='))
        .ok_or("--build NAME=EXE[,ENV=VALUE]...")?;
    let env = parts
        .map(|pair| pair.split_once('=').ok_or(format!("{pair}? NAME=VALUE")))
        .map(|pair| pair.map(|(name, value)| (name.into(), value.into())))
        .collect::<Result<_>>()?;
    let exe = std::path::absolute(exe).map_err(crate::said)?;
    let name = name.into();
    Ok(Build { name, exe, env })
}

/// The processors `a-b`, or 0 for all of them.
fn mask(range: &str) -> Result<usize> {
    if range == "all" {
        return Ok(0);
    }
    let number = |text: &str| text.parse::<u32>().ok().filter(|n| *n < usize::BITS);
    match range.split_once('-').map(|(a, b)| (number(a), number(b))) {
        Some((Some(a), Some(b))) if a <= b => Ok((a..=b).fold(0, |mask, core| mask | 1 << core)),
        _ => Err(format!("--cores {range}? A-B or all")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Result<Options> {
        let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
        Options::read(&args)
    }

    #[test]
    fn processors_are_read_as_a_mask() {
        assert_eq!(mask("16-19"), Ok(0xF0000));
        assert_eq!(mask("all"), Ok(0));
        assert!(mask("3-1").is_err() && mask("0-64").is_err() && mask("x").is_err());
    }

    #[test]
    fn a_build_may_bring_an_environment() {
        let o = read("launch --build a=C:/a.exe,ICED_BACKEND=wgpu --out x").unwrap();
        assert_eq!(o.builds[0].name, "a");
        assert_eq!(o.builds[0].env, [("ICED_BACKEND".into(), "wgpu".into())]);
        assert_eq!(o.files, [None]);
        assert!(read("launch --build a=C:/a.exe,ICED --out x").is_err());
    }

    #[test]
    fn what_is_missing_is_said() {
        assert!(read("paint --build a=a.exe --out x").is_err());
        assert!(read("steps --build a=a.exe --out x --file none").is_err());
        assert!(read("paint --file f --out x").is_err());
        assert!(read("jump --build a=a.exe --file f --out x").is_err());
        assert!(read("paint --build a=a.exe --file f --out x").is_ok());
    }
}
