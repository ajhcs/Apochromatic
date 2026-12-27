//! Runs the builds in turns, writes down each run and sums them up.
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write as _;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::Duration;

use crate::frames::Row;
use crate::options::{Build, Options};
use crate::settle::Sample;
use crate::stats::{Estimate, median};
use crate::{Result, said, win};

const FULL: usize = 8;
/// Fewer say nothing about the spread, more are for `--full`.
const QUICK: std::ops::RangeInclusive<usize> = 3..=6;
/// Marks a run that had to share the machine with a compiler.
const DISTURBED: &str = "compiling";
const TRIES: usize = 4;

pub struct Case {
    pub name: String,
    pub file: Option<PathBuf>,
    pub size: (i32, i32),
    pub cores: usize,
}

impl Case {
    pub fn all(o: &Options) -> Vec<Self> {
        let mut cases = vec![];
        for file in &o.files {
            let stem = file.as_ref().and_then(|file| file.file_stem());
            let stem = stem.map_or("none".into(), |stem| stem.to_string_lossy());
            for &size in &o.sizes {
                for (cores, mask) in &o.cores {
                    let name = match o.command.as_str() {
                        "paint" => format!("{stem} {}x{} {cores}", size.0, size.1),
                        _ => stem.to_string(),
                    };
                    cases.push(Self {
                        name: name.replace(',', "_"),
                        file: file.clone(),
                        size,
                        cores: *mask,
                    });
                }
            }
        }
        cases
    }
}

/// The files of a measurement.
pub struct Book {
    out: PathBuf,
    runs: File,
    histories: File,
}

impl Book {
    pub fn open(o: &Options) -> Result<Self> {
        fs::create_dir_all(&o.out).map_err(said)?;
        let open = |name| {
            let mut options = File::options();
            options.create(true).append(true).open(o.out.join(name))
        };
        Ok(Self {
            out: std::path::absolute(&o.out).map_err(said)?,
            runs: open("runs.csv").map_err(said)?,
            histories: open("histories.csv").map_err(said)?,
        })
    }

    /// Where something about a run goes.
    pub fn path(&self, run: &str, kind: &str) -> PathBuf {
        let run = run.replace([' ', ',', ':'], "_");
        self.out.join(format!("{run}.{kind}"))
    }

    pub fn write(&mut self, run: &str, row: &Result<Row>) -> Result<()> {
        let mut line = run.to_owned();
        match row {
            Ok(row) => row.iter().for_each(|(name, value)| {
                let _ = write!(line, ",{name}={value:.2}");
            }),
            Err(error) => line += &format!(",error={}", error.replace(['\n', ','], " ")),
        }
        writeln!(self.runs, "{line}").map_err(said)
    }

    /// One line for each sample: what it is of, seconds, MB.
    pub fn history(&mut self, run: &str, history: &[Sample]) -> Result<()> {
        let mut text = String::new();
        for (at, value) in history {
            let _ = writeln!(text, "{run},{at:.3},{value:.4}");
        }
        self.histories.write_all(text.as_bytes()).map_err(said)
    }
}

/// Holds a run back for as long as the options say.
pub fn wait_for_quiet(o: &Options) {
    let mut told = false;
    loop {
        let file = o.wait_while.as_ref().is_some_and(|file| file.exists());
        if !file && !(o.when_quiet && win::compiling()) {
            return;
        }
        if !told {
            println!("(waiting for quiet)");
            told = true;
        }
        sleep(Duration::from_secs(1));
    }
}

/// Runs of one case: for each round, a row for each build.
type Rounds = Vec<Vec<Option<Row>>>;

/// The values of the first build and of `build`, from the rounds that both
/// finished.
fn pairs(rounds: &Rounds, build: usize, name: &str) -> (Vec<f64>, Vec<f64>) {
    let both = rounds.iter().filter_map(|round| {
        let value = |of: usize| round[of].as_ref()?.get(name).copied();
        Some((value(0)?, value(build)?))
    });
    both.unzip()
}

fn enough(o: &Options, rounds: &Rounds, deciding: &[&str]) -> bool {
    if let Some(count) = o.rounds.or(o.full.then_some(FULL)) {
        return rounds.len() >= count;
    }
    let known = |name: &&str| {
        if o.builds.len() == 1 {
            // Alone it is only as sure as its runs agree.
            return Estimate::of(&pairs(rounds, 0, name).0).is_within(o.precision);
        }
        (1..o.builds.len()).all(|build| {
            let (base, values) = pairs(rounds, build, name);
            Estimate::of_pairs(&base, &values).is_within(o.precision)
        })
    };
    rounds.len() >= *QUICK.end() || rounds.len() >= *QUICK.start() && deciding.iter().all(known)
}

/// Measures every case until there are enough runs. `deciding` are the values
/// that have to be known well; the first of them is printed after each run.
pub fn measure(
    o: &Options,
    book: &mut Book,
    deciding: &[&str],
    mut run: impl FnMut(&mut Book, usize, &Case, &str) -> Result<Row>,
) -> Result<()> {
    let cases = Case::all(o);
    let mut results: Vec<Rounds> = cases.iter().map(|_| vec![]).collect();
    let mut open = true;
    while open {
        open = false;
        for (case, rounds) in cases.iter().zip(&mut results) {
            if enough(o, rounds, deciding) {
                continue;
            }
            let round = rounds.len();
            let mut rows = vec![None; o.builds.len()];
            for turn in 0..o.builds.len() {
                let which = (turn + round) % o.builds.len();
                let name = format!("{},{},{round}", case.name, o.builds[which].name);
                let row = undisturbed(o, book, &name, |book| run(book, which, case, &name))?;
                match row {
                    Ok(row) => {
                        let value = row.get(deciding[0]).copied().unwrap_or(f64::NAN);
                        println!("{name}: {} {value:.1}", deciding[0]);
                        rows[which] = Some(row);
                    }
                    Err(error) => println!("{name}: FAILED {error}"),
                }
            }
            rounds.push(rows);
            open = true;
        }
    }
    for (case, rounds) in cases.iter().zip(&results) {
        println!("{}", sum_up(&o.builds, &case.name, rounds, deciding));
    }
    Ok(())
}

/// Does a run, again for a few times if a compiler came in between and the
/// options ask for quiet. Each try is written down.
fn undisturbed(
    o: &Options,
    book: &mut Book,
    name: &str,
    mut run: impl FnMut(&mut Book) -> Result<Row>,
) -> Result<Result<Row>> {
    for tries_left in (0..TRIES).rev() {
        wait_for_quiet(o);
        let busy = win::compiling();
        let mut row = run(book);
        let disturbed = busy || win::compiling();
        if let Ok(row) = &mut row
            && disturbed
        {
            row.insert(DISTURBED.into(), 1.0);
        }
        book.write(name, &row)?;
        if !(disturbed && o.when_quiet && tries_left > 0) {
            return Ok(row);
        }
    }
    unreachable!("the last try returns")
}

fn sum_up(builds: &[Build], case: &str, rounds: &Rounds, deciding: &[&str]) -> String {
    let mut text = format!("\n{case}: medians of {} rounds", rounds.len());
    let rows = || rounds.iter().flatten().flatten();
    let failed = rounds.len() * builds.len() - rows().count();
    if failed > 0 {
        let _ = write!(text, ", {failed} runs FAILED");
    }
    let disturbed = rows().filter(|row| row.contains_key(DISTURBED)).count();
    if disturbed > 0 {
        let _ = write!(text, ", {disturbed} runs DISTURBED by a compiler");
    }
    let names: BTreeSet<&String> = rows().flat_map(|row| row.keys()).collect();
    let _ = write!(text, "\n{:28}", "");
    for build in builds {
        let _ = write!(text, " {:>10}", build.name);
    }
    for name in names.into_iter().filter(|name| *name != DISTURBED) {
        let _ = write!(text, "\n{name:28}");
        for build in 0..builds.len() {
            let values = rounds.iter().filter_map(|round| round[build].as_ref());
            let values: Vec<f64> = values.filter_map(|row| row.get(name).copied()).collect();
            let _ = write!(text, " {:10.1}", median(&values));
        }
        if !deciding.contains(&name.as_str()) {
            continue;
        }
        for (at, build) in builds.iter().enumerate().skip(1) {
            let (base, values) = pairs(rounds, at, name);
            if !base.is_empty() {
                let change = Estimate::of_pairs(&base, &values).as_change();
                let _ = write!(text, "  {}: {change}", build.name);
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(more: &str) -> Options {
        let line = format!("launch --build a=a.exe --build b=b.exe --out x{more}");
        let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
        Options::read(&args).unwrap()
    }

    fn round(a: f64, b: Option<f64>) -> Vec<Option<Row>> {
        let row = |value| Row::from([("ms".to_owned(), value)]);
        vec![Some(row(a)), b.map(row)]
    }

    #[test]
    fn quick_runs_stop_once_the_ratio_is_known() {
        let o = options("");
        let steady = |n| vec![round(10.0, Some(12.0)); n];
        assert!(!enough(&o, &steady(2), &["ms"]));
        assert!(enough(&o, &steady(3), &["ms"]));
        let mut noisy = steady(3);
        noisy[1] = round(10.0, Some(14.0));
        assert!(!enough(&o, &noisy, &["ms"]));
        noisy.extend(steady(3));
        assert!(enough(&o, &noisy, &["ms"]));
    }

    #[test]
    fn counts_that_were_asked_for_are_kept_to() {
        let steady = |n| vec![round(10.0, Some(12.0)); n];
        assert!(!enough(&options(" --full"), &steady(7), &["ms"]));
        assert!(enough(&options(" --full"), &steady(8), &["ms"]));
        assert!(enough(&options(" --full --rounds 1"), &steady(1), &["ms"]));
    }

    #[test]
    fn a_failed_run_leaves_its_round_out_of_the_comparison() {
        let rounds = vec![round(10.0, None), round(20.0, Some(40.0))];
        assert_eq!(pairs(&rounds, 1, "ms"), (vec![20.0], vec![40.0]));
        let text = sum_up(&options("").builds, "x", &rounds, &["ms"]);
        assert!(text.contains("1 runs FAILED"), "{text}");
    }
}
