//! Whether a file is the outside version, or the user's.
use std::collections::BTreeMap;

use crate::fixture::{self, OURS, PAGES};
use crate::{Result, read};

pub fn check(good: bool, otherwise: impl Into<String>) -> Result<()> {
    good.then_some(()).ok_or_else(|| otherwise.into())
}

/// What a version of the document has to hold, besides its pages.
#[derive(Clone)]
pub struct Want {
    pub order: [usize; PAGES],
    /// The form.
    pub name: &'static str,
    pub agree: &'static str,
    /// By the alphabet.
    pub notes: Vec<&'static str>,
    pub drawings: usize,
}

impl Want {
    /// These comments and no other edits.
    pub fn notes(notes: &[&'static str]) -> Self {
        Self {
            order: [1, 2, 3, 4, 5, 6],
            name: "before",
            agree: "Off",
            notes: notes.to_vec(),
            drawings: 0,
        }
    }
}

/// The user's version: the pages as they were opened, in this order, and
/// these edits, no more and no less.
pub fn ours(bytes: &[u8], want: &Want) -> Result<()> {
    let (base, have) = (read::contents(&fixture::review())?, read::contents(bytes)?);
    let wrong = |what: &str| format!("{what}: {}", read::brief(&have));
    check(
        have.order() == want.order.map(|page| OURS + page),
        wrong("other pages"),
    )?;
    for page in &have.pages {
        let was = base.pages.iter().find(|was| was.number == page.number);
        let same = was.is_some_and(|was| page.title == was.title && page.content == was.content);
        check(
            same,
            wrong(&format!("the text of page {} changed", page.number)),
        )?;
    }
    let form = [("agree", want.agree), ("name", want.name)];
    let form = BTreeMap::from(form.map(|(name, value)| (name.to_owned(), value.to_owned())));
    check(have.form == form, wrong("other form values"))?;
    check(
        have.notes() == want.notes && have.drawings() == want.drawings,
        wrong("other marks"),
    )?;
    // As Windows draws them. All marks are on page 1.
    let (was, now) = (read::drawn(&fixture::review())?, read::drawn(bytes)?);
    for (now, page) in now.iter().zip(want.order) {
        let same = was[page - 1] == *now;
        let looks = if same { "as before" } else { "different" };
        check(same == (page != 1), format!("page {page} looks {looks}"))?;
    }
    Ok(())
}

/// The other program's version, byte for byte.
pub fn theirs(have: &[u8], external: &[u8]) -> Result<()> {
    let holds = || read::contents(have).map_or_else(|error| error, |all| read::brief(&all));
    check(
        have == external,
        format!("this is not the outside version: {}", holds()),
    )?;
    let all = read::contents(have)?;
    check(
        all.notes() == ["outside"],
        format!("the outside version has {}", read::brief(&all)),
    )
}

/// Shows the checks what they have to refuse, made from a real result.
/// Gives what they say.
pub fn can_fail(external: &[u8], copy: &[u8], want: &Want) -> Result<Vec<String>> {
    ours(copy, want)?;
    theirs(external, external)?;
    let mut flipped = external.to_vec();
    flipped[external.len() / 2] ^= 1;
    let damaged = |old: &str, new: &str| -> Result<()> {
        let place = copy
            .windows(old.len())
            .position(|part| part == old.as_bytes());
        let place = place.ok_or(format!("no {old} in the copy"))?;
        let mut bytes = copy.to_vec();
        bytes[place..place + new.len()].copy_from_slice(new.as_bytes());
        ours(&bytes, want)
    };
    let unlike = |change: fn(&mut Want)| {
        let mut other = want.clone();
        change(&mut other);
        ours(copy, &other)
    };
    let trials = [
        (
            "one other bit in the outside version",
            theirs(&flipped, external),
        ),
        ("our copy as the outside version", theirs(copy, external)),
        ("the outside version as our copy", ours(external, want)),
        (
            "the PDF before the edits as our copy",
            ours(&fixture::review(), want),
        ),
        (
            "an outside note in our copy",
            damaged("(earlier)", "(outside)"),
        ),
        (
            "outside text on page 5",
            damaged("number 1005", "number 9005"),
        ),
        (
            "a letter changed on page 3",
            damaged("03 contains", "03 confains"),
        ),
        ("a lost comment", unlike(|want| want.notes.push("later"))),
        ("a lost drawing", unlike(|want| want.drawings = 2)),
        ("a lost form value", unlike(|want| want.name = "typed")),
        (
            "a lost change of the order",
            unlike(|want| want.order = [1, 2, 3, 4, 5, 6]),
        ),
    ];
    let noticed = trials.into_iter().map(|(what, result)| match result {
        Ok(()) => Err(format!("{what} went unnoticed")),
        Err(error) if error.starts_with("no (") || error.starts_with("no number") => Err(error),
        Err(error) => Ok(format!(
            "{what}: {}",
            error.chars().take(60).collect::<String>()
        )),
    });
    noticed.collect()
}
