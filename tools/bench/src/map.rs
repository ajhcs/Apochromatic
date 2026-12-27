//! Which allocations and files the memory of a process is in.
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::win::{self, Process};

/// The `most` largest pieces, and the sum of each kind.
pub fn describe(process: &impl Process, most: usize) -> String {
    // The memory of each allocation, and whether it has a guard page.
    let mut found = BTreeMap::<usize, (usize, bool)>::new();
    for region in win::regions(process) {
        let (own, guard) = found.entry(region.allocation).or_default();
        *own += region.own;
        *guard |= region.guard;
    }
    let mut parts: Vec<(usize, String)> = found
        .into_iter()
        .filter(|(_, (own, _))| *own > 0)
        .map(|(at, (own, guard))| {
            let name = win::file_at(process, at)
                .or_else(|| win::heap_at(process, at).map(|heap| format!("heap {heap:x}")))
                .or_else(|| guard.then(|| "stack".into()));
            (own, name.unwrap_or("bitmaps, large blocks, drivers".into()))
        })
        .collect();
    parts.sort_by(|a, b| b.cmp(a));
    let mut sums = BTreeMap::<&str, (usize, usize)>::new();
    for (own, name) in &parts {
        let is_file = name.contains('.');
        let kind = if is_file {
            "program and libraries"
        } else {
            name
        };
        let (sum, count) = sums.entry(kind).or_default();
        *sum += own;
        *count += 1;
    }
    let mut sums: Vec<_> = sums.into_iter().collect();
    sums.sort_by_key(|(_, (sum, _))| Reverse(*sum));
    let mb = |bytes: usize| bytes as f64 / win::MB;
    let mut text = String::new();
    for (own, name) in parts.iter().take(most) {
        let _ = writeln!(text, "    {:7.2} MB  {name}", mb(*own));
    }
    text += "    in all\n";
    for (kind, (sum, count)) in sums {
        let _ = writeln!(text, "    {:7.2} MB  {kind} ({count})", mb(sum));
    }
    text
}
