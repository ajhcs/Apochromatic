//! Launches: the time to the first picture, and what is held afterwards.
use std::collections::BTreeMap;
use std::fs;

use crate::frames::{Row, first_picture};
use crate::options::Options;
use crate::rounds::{Book, Case, measure, wait_for_quiet};
use crate::settle::{EVERY, End, OPENED, Rule, Sample};
use crate::stats::median;
use crate::viewer::{Home, Viewer, command, settle};
use crate::{Result, map, said, win};

const FULL: Rule = Rule::fixed(8.0);

const TIME: &str = "first picture ms";
const MEMORY: &str = "memory MB";

pub fn launch(o: &Options) -> Result<()> {
    let mut book = Book::open(o)?;
    let homes: Vec<Home> = o
        .builds
        .iter()
        .map(|_| Home::new())
        .collect::<Result<_>>()?;
    let rule = match (o.wait, o.full) {
        (Some(seconds), _) => Rule::fixed(seconds),
        (None, true) => FULL,
        (None, false) => OPENED,
    };
    // Fills the caches of each build; not counted.
    for build in 0..o.builds.len() {
        for case in Case::all(o) {
            wait_for_quiet(o);
            let once = Rule::fixed(1.0);
            run(o, &mut book, build, &case, "caches", &homes, once)?;
        }
    }
    measure(o, &mut book, &[TIME, MEMORY], |book, build, case, name| {
        run(o, book, build, case, name, &homes, rule)
    })
}

fn run(
    o: &Options,
    book: &mut Book,
    build: usize,
    case: &Case,
    name: &str,
    homes: &[Home],
    rule: Rule,
) -> Result<Row> {
    let mut command = command(&o.builds[build], &homes[build].0, o.hidden);
    command.args(&case.file);
    let mut viewer = Viewer::start(command, book.path(name, "log"))?;
    let shown = viewer.until("first picture", |viewer| {
        Ok(first_picture(&viewer.steps()?, case.file.is_some()))
    })?;
    let cpu = win::usage(&viewer.child)?.cpu_ms;
    let (history, end) = settle(&viewer.child, rule)?;
    let late = end == End::TimedOut;
    let (settled, memory) = history.last().copied().unwrap_or_default();
    book.history(&format!("open {name}"), &history)?;
    if late {
        println!("{name}: memory still moves after {settled:.0} s, see histories.csv");
    }
    let usage = win::usage(&viewer.child)?;
    let row = [
        (TIME, shown),
        ("CPU ms to first picture", cpu),
        (MEMORY, memory),
        ("working set MB", usage.ws_mb),
        ("peak working set MB", usage.peak_ws_mb),
        ("commit MB", usage.commit_mb),
        ("threads", win::threads(viewer.child.id()) as f64),
        ("settled s", settled),
        ("timed out", f64::from(u8::from(late))),
    ];
    let mut row = Row::from(row.map(|(name, value)| (name.to_owned(), value)));
    // When each step was done for the first time.
    for (at, what) in viewer.steps()? {
        if !what.starts_with("software draws") {
            let _ = row
                .entry(format!("at {}", what.replace(',', " ")))
                .or_insert(at);
        }
    }
    if o.map {
        let text = map::describe(&viewer.child, 16);
        fs::write(book.path(name, "map.txt"), text).map_err(said)?;
    }
    Ok(row)
}

/// Replays recorded histories with other rules: how far off is each of them
/// from what the long wait gave?
pub fn compare_rules(paths: &[String]) -> Result<()> {
    let mut kinds = BTreeMap::<String, BTreeMap<String, Vec<Sample>>>::new();
    for path in paths {
        for line in fs::read_to_string(path).map_err(said)?.lines() {
            let (run, sample) = sample(line).ok_or(format!("{path}: {line}?"))?;
            if run == "open caches" {
                continue;
            }
            let kind = run.split(',').next().unwrap_or(run).to_owned();
            let runs = kinds.entry(kind).or_default();
            runs.entry(format!("{path} {run}"))
                .or_default()
                .push(sample);
        }
    }
    for (kind, runs) in &kinds {
        println!("\n{kind}: {} histories", runs.len());
        println!("  not before, flat: median and longest wait, median and worst error, unsettled");
        for not_before in [1.0, 2.0, 3.0, 4.0, 5.0, 8.0, 10.0, 11.0, 12.0] {
            for flat in [1.0, 2.0] {
                let rule = Rule {
                    not_before,
                    flat,
                    ..OPENED
                };
                let found = replayed(rule, runs.values());
                println!("  {not_before:4} s {flat} s: {found}");
            }
        }
    }
    Ok(())
}

/// A line of `histories.csv`: the run, seconds, MB.
fn sample(line: &str) -> Option<(&str, Sample)> {
    let mut parts = line.rsplitn(3, ',');
    let mb = parts.next()?.parse().ok()?;
    let at = parts.next()?.parse().ok()?;
    Some((parts.next()?, (at, mb)))
}

fn replayed<'a>(rule: Rule, runs: impl Iterator<Item = &'a Vec<Sample>>) -> String {
    let (mut waits, mut errors, mut open) = (vec![], vec![], 0);
    for history in runs {
        let last: Vec<f64> = history.iter().rev().map(|(_, mb)| *mb).collect();
        let long = median(&last[..last.len().min((1.0 / EVERY) as usize)]);
        match rule.replay(history) {
            Some(((at, value), End::Settled)) => {
                waits.push(at);
                errors.push((value / long - 1.0) * 100.0);
            }
            _ => open += 1,
        }
    }
    let worst = errors.iter().copied();
    let worst = worst.max_by(|a, b| a.abs().total_cmp(&b.abs()));
    format!(
        "{:5.1} {:5.1} s  {:+6.2} {:+6.2} %  {open}",
        median(&waits),
        waits.iter().copied().fold(0.0, f64::max),
        median(&errors),
        worst.unwrap_or(f64::NAN)
    )
}
