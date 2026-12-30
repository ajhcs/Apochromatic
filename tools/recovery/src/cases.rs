//! What must hold when another program changes the PDF that is being edited.
use std::fs::{self, File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::TerminateProcess;

use crate::checks::{Want, check, ours, theirs};
use crate::fixture::{self, OURS};
use crate::hand::{self, Hand};
use crate::read::{self, Contents};
use crate::view::{PROFILES, Renderer, View, until};
use crate::{Result, said, win};

/// Blank places on page 1, in the window as it opens.
const PLACES: [(i32, i32); 4] = [(355, 160), (640, 600), (500, 520), (720, 170)];
const CHECKBOX: (i32, i32) = (605, 413);

/// What the button and the message about the other version say.
const ASKED: &str = "Save a Copy";
const WAITING: &str = "Close the window to save them in a copy";
const COPY: &str = "Review (edited).pdf";

pub struct Case<'a> {
    pub exe: &'a Path,
    pub renderer: Renderer,
    pub visible: bool,
    /// Its PDF, profile, logs and pictures.
    pub folder: PathBuf,
    pub rounds: usize,
    /// What draws, at which size.
    pub drawn: String,
    pub facts: Vec<String>,
}

pub type Run = fn(&mut Case<'_>) -> Result<()>;

pub const ALL: [(&str, Run); 19] = [
    ("control", control),
    ("touched", touched),
    ("same-length-first", same_length_first),
    ("same-length-later", same_length_later),
    ("replaced-while-saving", replaced_while_saving),
    ("crash-while-saving", crash_while_saving),
    ("held-exclusive", |t| held(t, 0)),
    ("held-for-reading", |t| held(t, 1)),
    ("journal-retry", |t| blocked_journal(t, true)),
    ("journal-copy", |t| blocked_journal(t, false)),
    ("second-notice", second_notice),
    ("close", close),
    ("copy", copy),
    ("copy-in-window", copy_in_window),
    ("draft", draft),
    ("local", local),
    ("save-in-a-stall", save_in_a_stall),
    ("checks-can-fail", checks_can_fail),
    ("run-can-fail", run_can_fail),
];

impl Case<'_> {
    fn pdf(&self) -> PathBuf {
        self.folder.join("Review.pdf")
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        fs::read(self.pdf()).map_err(said)
    }

    fn open(&mut self) -> Result<View> {
        let view = View::open(
            self.exe,
            &self.folder,
            &self.pdf(),
            self.renderer,
            self.visible,
        )?;
        let ((width, height), dpi) = (view.hand.window.size(), view.hand.dpi());
        self.drawn = format!(
            "{}, {width}x{height} at {dpi} DPI",
            view.drawn_by(self.renderer)?
        );
        Ok(view)
    }

    fn start(&mut self) -> Result<View> {
        fs::write(self.pdf(), fixture::review()).map_err(said)?;
        self.open()
    }

    /// Waits until the PDF on disk is as it should be.
    fn stored(&self, what: &str, good: impl Fn(&Contents) -> bool) -> Result<()> {
        until(&format!("{what} in the PDF"), 10.0, || {
            // It may be in the middle of being replaced.
            let all = self.bytes().and_then(|bytes| read::contents(&bytes));
            Ok(all.is_ok_and(|all| good(&all)).then_some(()))
        })
    }

    fn noted(&self, notes: &[&str]) -> Result<()> {
        self.stored(&format!("{notes:?}"), |all| all.notes() == notes)?;
        // The app looks at what it wrote once more.
        sleep(Duration::from_millis(400));
        Ok(())
    }

    /// Writes into the open file, as `copy` and some editors do, and sets
    /// its time back.
    fn write_in_place(&self, data: &[u8]) -> Result<()> {
        let time = |path: &Path| fs::metadata(path).and_then(|about| about.modified());
        let before = time(&self.pdf()).map_err(said)?;
        fs::write(self.pdf(), data).map_err(said)?;
        set_time(&self.pdf(), before)?;
        check(
            time(&self.pdf()).ok() == Some(before),
            "the time was not set back",
        )?;
        fs::write(self.folder.join("External.pdf"), data).map_err(said)
    }

    /// The same, for the PDF as the cases begin. Later on it is filled up
    /// to the length the file has by then.
    fn same_length(&self) -> Result<Vec<u8>> {
        let (old, mut new) = (self.bytes()?, fixture::same_length(&fixture::review())?);
        new.resize(old.len(), b'\n');
        check(old != new, "the outside version is not another one")?;
        self.write_in_place(&new)?;
        Ok(new)
    }

    fn copies(&self) -> Result<Vec<String>> {
        let items = fs::read_dir(&self.folder).map_err(said)?.flatten();
        let mut names: Vec<_> = items
            .map(|item| item.file_name().to_string_lossy().into_owned())
            .collect();
        names.retain(|name| name.starts_with("Review (edited)"));
        names.sort();
        Ok(names)
    }

    fn untouched(&self, external: &[u8], copies: &[&str]) -> Result<()> {
        theirs(&self.bytes()?, external)?;
        check(
            self.copies()? == copies,
            format!("there are the copies {:?}", self.copies()?),
        )
    }

    fn no_leftovers(&self) -> Result<()> {
        let left = staged(&self.folder);
        check(left.is_none(), format!("{left:?} stayed"))
    }

    /// The outside version is there and the edits are in the first of
    /// these copies.
    fn both(&self, external: &[u8], copies: &[&str], want: &Want) -> Result<()> {
        self.untouched(external, copies)?;
        let first = copies.first().ok_or("no copy")?;
        ours(&fs::read(self.folder.join(first)).map_err(said)?, want)?;
        self.no_leftovers()
    }
}

fn set_time(path: &Path, time: SystemTime) -> Result<()> {
    let file = OpenOptions::new().write(true).open(path).map_err(said)?;
    file.set_modified(time).map_err(said)
}

/// A file the app has staged beside the PDF.
fn staged(folder: &Path) -> Option<PathBuf> {
    let mut items = fs::read_dir(folder).ok()?.flatten();
    let found = items.find(|item| {
        let name = item.file_name();
        let name = name.to_string_lossy();
        name.starts_with('.') && name.contains(".apochromatic-") && name.ends_with(".tmp")
    });
    found.map(|item| item.path())
}

// -------------------------------------------------------------- the edits

/// Opens a card for a comment. `home` is chosen in a window's
/// first one.
fn open_card(v: &mut View, at: usize, home: Option<&str>) -> Result<()> {
    v.hand.key(hand::F6)?;
    let hint = v.wait_for("Click to pin", 3.0);
    // Now and then the app missed the first shortcut after opening, for a
    // reason not found. Any later one has to work.
    if home.is_none() {
        hint?;
    } else if hint.is_err() {
        println!("     a second F6, as the first did nothing");
        v.hand.key(hand::F6)?;
        v.wait_for("Click to pin", 5.0)?;
    }
    v.hand.click(PLACES[at])?;
    if let Some(home) = home {
        v.press(home)?;
    }
    v.wait_entry("Add a comment")?;
    v.hand.still().map(drop)
}

fn type_comment(v: &mut View, at: usize, text: &str, home: Option<&str>) -> Result<()> {
    open_card(v, at, home)?;
    v.hand.text(text)?;
    v.wait_entry(text)
}

fn post(v: &mut View) -> Result<()> {
    v.press("Save")?;
    no_card(v)
}

fn no_card(v: &View) -> Result<()> {
    // The card names where the comment goes.
    let seconds = if v.warp()? { 20.0 } else { 5.0 };
    until("end of the card", seconds, || {
        Ok((!v.says("In the PDF")? && !v.says("Local file")?).then_some(()))
    })
}

/// Pins a comment that goes into the PDF.
fn comment(v: &mut View, at: usize, text: &str) -> Result<()> {
    type_comment(v, at, text, (at == 0).then_some("In the PDF"))?;
    post(v)
}

fn fill_name(v: &View) -> Result<()> {
    v.hand.click((186, 417))?;
    v.after_edit()?;
    v.hand.key(hand::END)?;
    (0.."before".len()).try_for_each(|_| v.hand.key(hand::BACK))?;
    v.hand.text("after")?;
    v.hand.key(hand::TAB)?;
    v.hand.still().map(drop)
}

fn fill_form(v: &View) -> Result<()> {
    fill_name(v)?;
    v.hand.click(CHECKBOX)
}

fn draw(v: &View) -> Result<()> {
    v.hand.key(hand::F7)?;
    v.after_edit()?;
    v.hand.click((103, 64))?;
    v.after_edit()?;
    v.hand.drag((200, 560), (420, 600), 12)?;
    v.after_edit()?;
    for key in [hand::ESCAPE, hand::ESCAPE, hand::F7] {
        v.hand.key(key)?;
        v.after_edit()?;
    }
    Ok(())
}

/// Drags the first page behind the second in the sidebar.
fn move_page(v: &View) -> Result<()> {
    v.hand.key(hand::F8)?;
    v.after_edit()?;
    v.hand.drag((110, 150), (110, 560), 12)?;
    v.after_edit()?;
    v.hand.key(hand::F9)?;
    v.after_edit()
}

/// What the document has after all of these.
fn all_edits() -> Want {
    Want {
        order: [2, 1, 3, 4, 5, 6],
        name: "after",
        agree: "Yes",
        drawings: 1,
        ..Want::notes(&["earlier", "inside"])
    }
}

// ------------------------------------------------------------- the dialog

fn asked(v: &mut View, name: &str) -> Result<()> {
    let lines = v.wait_for(ASKED, 10.0)?;
    let reason = lines
        .iter()
        .any(|line| line.text.contains("Another program changed this PDF"));
    v.snap(name)?;
    check(reason, "the dialog does not name the other program")
}

fn cancel(v: &mut View) -> Result<()> {
    v.press("Cancel")?;
    v.wait_for(WAITING, 5.0).map(drop)
}

/// Close, and the copy that is then offered.
fn close_into_copy(v: &mut View) -> Result<()> {
    v.hand.close()?;
    asked(v, "closing")?;
    v.press(ASKED)?;
    v.wait_exit(10.0)
}

// -------------------------------------------------------------- the cases

/// All kinds of edits with no other program: they are saved in place.
fn control(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    v.snap("opened")?;
    fill_form(&v)?;
    v.after_edit()?;
    draw(&v)?;
    comment(&mut v, 0, "inside")?;
    move_page(&v)?;
    v.snap("edited")?;
    let order = all_edits().order.map(|page| OURS + page);
    t.stored("all edits", |all| {
        all.order() == order && all.notes().len() == 2
    })?;
    v.hand.close()?;
    v.wait_exit(10.0)?;
    ours(&t.bytes()?, &all_edits())?;
    check(t.copies()?.is_empty(), "an ordinary save made a copy")?;
    t.no_leftovers()
}

/// A new time alone, as from programs that synchronize, is no conflict.
fn touched(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    comment(&mut v, 0, "one")?;
    t.noted(&["earlier", "one"])?;
    set_time(&t.pdf(), SystemTime::now() - Duration::from_secs(3600))?;
    comment(&mut v, 1, "two")?;
    t.noted(&["earlier", "one", "two"])?;
    v.hand.close()?;
    v.wait_exit(10.0)?;
    ours(&t.bytes()?, &Want::notes(&["earlier", "one", "two"]))?;
    check(t.copies()?.is_empty(), "an ordinary save made a copy")
}

/// The file changes before anything was edited. On Windows the app has all
/// of it in memory by then, so it takes the edit and the conflict shows on
/// saving. On Linux it refuses the edit.
fn same_length_first(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    let external = t.same_length()?;
    comment(&mut v, 0, "inside")?;
    asked(&mut v, "asked")?;
    t.untouched(&external, &[])?;
    cancel(&mut v)?;
    v.snap("cancelled")?;
    close_into_copy(&mut v)?;
    t.both(&external, &[COPY], &Want::notes(&["earlier", "inside"]))
}

/// The same after two saves of ours.
fn same_length_later(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    comment(&mut v, 0, "one")?;
    t.noted(&["earlier", "one"])?;
    comment(&mut v, 1, "two")?;
    t.noted(&["earlier", "one", "two"])?;
    let external = t.same_length()?;
    comment(&mut v, 2, "three")?;
    asked(&mut v, "asked")?;
    t.untouched(&external, &[])?;
    cancel(&mut v)?;
    close_into_copy(&mut v)?;
    t.both(
        &external,
        &[COPY],
        &Want::notes(&["earlier", "one", "three", "two"]),
    )
}

/// When another version took the name of the PDF, from the moment the
/// app's staged file was seen.
struct Swap {
    after: Duration,
    /// The staged file was still there, so the app had not renamed it.
    in_time: bool,
    /// How long the staged file was there in all.
    staged: Duration,
}

fn swap_when_staged(folder: &Path, other: &Path, pdf: &Path, stop: &AtomicBool) -> Result<Swap> {
    let temp = loop {
        if let Some(temp) = staged(folder) {
            break temp;
        }
        if stop.load(Ordering::Relaxed) {
            return Err("nothing was staged".into());
        }
    };
    let seen = Instant::now();
    // The app may be reading the file.
    while let Err(error) = fs::rename(other, pdf) {
        if seen.elapsed() > Duration::from_secs(2) {
            return Err(format!(
                "the outside version could not be put there: {error}"
            ));
        }
    }
    let (after, in_time) = (seen.elapsed(), temp.exists());
    while temp.exists() && seen.elapsed() < Duration::from_secs(10) {
        std::hint::spin_loop();
    }
    Ok(Swap {
        after,
        in_time,
        staged: seen.elapsed(),
    })
}

/// Another version takes the PDF's name between the staging of an autosave
/// and its rename, or as near to that as it gets.
fn replaced_while_saving(t: &mut Case<'_>) -> Result<()> {
    let (mut hits, mut lost, mut late, mut wrong, top) = (0, 0, 0, vec![], t.folder.clone());
    for round in 1..=t.rounds {
        t.folder = top.join(format!("round-{round}"));
        fs::create_dir_all(&t.folder).map_err(said)?;
        // Every second PDF takes longer to write.
        let ballast = if round % 2 == 0 { 24 << 20 } else { 0 };
        fs::write(t.pdf(), fixture::pdf("Chapter", OURS, "earlier", ballast)).map_err(said)?;
        let (other, external) = (t.folder.join("Other.pdf"), fixture::unrelated());
        fs::write(&other, &external).map_err(said)?;
        let mut v = t.open()?;
        let (stop, folder, pdf) = (AtomicBool::new(false), t.folder.clone(), t.pdf());
        let swap = std::thread::scope(|scope| {
            let swap = scope.spawn(|| swap_when_staged(&folder, &other, &pdf, &stop));
            let done = comment(&mut v, 0, "inside")
                .and_then(|()| until("staged file", 10.0, || Ok(swap.is_finished().then_some(()))));
            stop.store(true, Ordering::Relaxed);
            let swap = swap.join().map_err(|_| "the other program failed")?;
            done.and(swap)
        })?;
        hits += usize::from(swap.in_time);
        t.facts.push(format!(
            "round {round}: {} KiB, replaced {:.1} ms after the staged file was seen, which was {} then; \
             it was there for {:.1} ms",
            ballast >> 10,
            swap.after.as_secs_f64() * 1e3,
            if swap.in_time { "still there" } else { "gone" },
            swap.staged.as_secs_f64() * 1e3,
        ));
        let result = asked(&mut v, "asked").and_then(|()| {
            t.untouched(&external, &[])?;
            close_into_copy(&mut v)?;
            t.untouched(&external, &[COPY])?;
            t.no_leftovers()?;
            let copy = fs::read(t.folder.join(COPY)).map_err(said)?;
            match ballast {
                0 => ours(&copy, &Want::notes(&["earlier", "inside"])),
                _ => check(
                    read::contents(&copy)?.notes() == ["earlier", "inside"],
                    "the copy lacks the edit",
                ),
            }
        });
        if let Err(error) = result {
            let _ = v.snap("failed");
            // Ours over theirs: the change fell between the app's last look
            // and its rename. Theirs over ours: it came after the save, which
            // the next edit has to notice.
            let now = t.bytes()?;
            if ours(&now, &Want::notes(&["earlier", "inside"])).is_ok() {
                lost += 1;
            } else if now == external && !swap.in_time && t.copies()?.is_empty() {
                comment(&mut v, 1, "later")?;
                asked(&mut v, "asked-later")?;
                close_into_copy(&mut v)?;
                t.untouched(&external, &[COPY])?;
                let copy = fs::read(t.folder.join(COPY)).map_err(said)?;
                ours(&copy, &Want::notes(&["earlier", "inside", "later"]))?;
                late += 1;
                continue;
            }
            wrong.push(format!("round {round}: {error}"));
        }
    }
    t.folder = top;
    t.facts.push(format!(
        "of {} rounds the staged file was still there after the replacement in {hits}, the outside version was \
         silently overwritten in {lost}, and it came after the save in {late}",
        t.rounds
    ));
    check(wrong.is_empty(), wrong.join("; "))
}

/// When a round of `crash-while-saving` ends the app.
#[derive(Clone, Copy, Debug)]
enum Aim {
    /// This long after the staged file was seen.
    Staged(Duration),
    /// As soon as the PDF has no file under its name.
    Gap,
    /// The same, while the staged file is held, as by a virus scanner. The
    /// app then tries again and again, and has more such moments.
    HeldGap,
}

/// Ends the app at the aimed moment of a save. With `other`, that takes the
/// name of the PDF as the staged file is seen. Says whether the PDF had no
/// file under its name just before, or nothing if the save was not seen.
fn end_while_saving(
    app: usize,
    folder: &Path,
    pdf: &Path,
    other: Option<&Path>,
    aim: Aim,
    stop: &AtomicBool,
) -> Result<Option<bool>> {
    let end = || match unsafe { TerminateProcess(app as HANDLE, 1) } {
        0 => Err(format!(
            "cannot end the app: {}",
            std::io::Error::last_os_error()
        )),
        _ => Ok(()),
    };
    let temp = loop {
        if let Some(temp) = staged(folder) {
            break temp;
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
    };
    let seen = Instant::now();
    if let Some(other) = other {
        while fs::rename(other, pdf).is_err() && seen.elapsed() < Duration::from_secs(1) {}
    }
    let _held = match aim {
        Aim::HeldGap => OpenOptions::new()
            .read(true)
            .share_mode(1 | 2)
            .open(&temp)
            .ok(),
        _ => None,
    };
    let gone = match aim {
        Aim::Staged(wait) => {
            while seen.elapsed() < wait {
                std::hint::spin_loop();
            }
            !pdf.exists()
        }
        // The save may be over before a gap was seen.
        Aim::Gap | Aim::HeldGap => loop {
            if !pdf.exists() {
                break true;
            }
            if seen.elapsed() > Duration::from_millis(700) {
                break false;
            }
        },
    };
    end()?;
    Ok(Some(gone))
}

/// What the rounds of `crash-while-saving` came upon.
#[derive(Default)]
struct Seen {
    nameless: usize,
    missed: usize,
}

/// The app ends in the middle of a save. The next start has the PDF whole
/// under its name, as it was or with the edit, and tidies up.
fn crash_while_saving(t: &mut Case<'_>) -> Result<()> {
    let (mut seen, mut wrong, top) = (Seen::default(), vec![], t.folder.clone());
    for round in 1..=t.rounds {
        t.folder = top.join(format!("round-{round}"));
        fs::create_dir_all(&t.folder).map_err(said)?;
        let aim = match round % 4 {
            1 => Aim::HeldGap,
            2 => Aim::Gap,
            3 => Aim::Staged(Duration::from_micros(200 * round as u64)),
            _ => Aim::Staged(Duration::ZERO),
        };
        let outside = round % 3 == 0;
        let without = round % 5 > 2;
        let result = crash(t, aim, outside, without, &mut seen);
        if let Err(error) = result {
            t.facts.push(format!("round {round} FAILED: {error}"));
            wrong.push(round);
        }
    }
    t.folder = top;
    t.facts.push(format!(
        "of {} rounds, {} left no file under the name of the PDF, and in {} the save was over too soon to end the app",
        t.rounds, seen.nameless, seen.missed
    ));
    check(wrong.is_empty(), format!("rounds {wrong:?} failed"))
}

fn crash(t: &mut Case<'_>, aim: Aim, outside: bool, without: bool, seen: &mut Seen) -> Result<()> {
    let (before, external) = (fixture::review(), fixture::unrelated());
    let other = t.folder.join("Other.pdf");
    if outside {
        fs::write(&other, &external).map_err(said)?;
    }
    let mut v = t.start()?;
    let (stop, folder, pdf) = (AtomicBool::new(false), t.folder.clone(), t.pdf());
    let app = v.child.as_raw_handle() as usize;
    let gone = std::thread::scope(|scope| {
        let ending = scope.spawn(|| {
            let other = outside.then_some(&*other);
            end_while_saving(app, &folder, &pdf, other, aim, &stop)
        });
        let done = comment(&mut v, 0, "inside").and_then(|()| {
            until("staged file", 10.0, || {
                Ok(ending.is_finished().then_some(()))
            })
        });
        stop.store(true, Ordering::Relaxed);
        let ended = ending.join().map_err(|_| "the crash failed")?;
        match ended? {
            None => Ok(None),
            gone => done.map(|()| gone),
        }
    })?;
    let Some(gone) = gone else {
        t.facts.push("the save was over before it was seen".into());
        seen.missed += 1;
        return Ok(());
    };
    v.wait_exit(5.0)?;
    drop(v);
    let what = |path: &Path| -> &str {
        match fs::read(path) {
            Err(_) => "unreadable",
            Ok(bytes) if bytes == before => "before",
            Ok(bytes) if bytes == external => "outside",
            Ok(bytes) if ours(&bytes, &Want::notes(&["earlier", "inside"])).is_ok() => {
                "with the edit"
            }
            Ok(_) => "NOT WHOLE",
        }
    };
    // Everything in the folder that may be a version of the PDF.
    let state = || -> Result<Vec<(String, &str)>> {
        let mut all = vec![];
        for item in fs::read_dir(&folder).map_err(said)?.flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let ours = name.contains("Review") || name.contains("apochromatic");
            if ours {
                all.push((name, what(&item.path())));
            }
        }
        all.sort();
        Ok(all)
    };
    let left = state()?;
    let nameless = !pdf.exists();
    seen.nameless += usize::from(nameless);
    t.facts.push(format!(
        "{aim:?}{}: {} then, and after the end {left:?}; started again {} the PDF",
        if outside { " with another version" } else { "" },
        if gone { "no PDF" } else { "a PDF" },
        if without { "without" } else { "on" },
    ));
    let tidy = || -> Result<bool> {
        let clean = state()?.iter().all(|(name, _)| !name.starts_with('.'));
        // The app notes there which files a save is moving.
        let notes = profile_files(&folder, "saving").len();
        Ok(pdf.exists() && clean && notes == 0)
    };
    let mut again = if without {
        View::open_empty(t.exe, &t.folder, t.renderer, t.visible)?
    } else {
        t.open()?
    };
    let tidied = until("tidy folder", 8.0, || Ok(tidy()?.then_some(())));
    again.snap("again")?;
    if !without {
        let page = if what(&pdf) == "outside" {
            "Volume 01"
        } else {
            "Chapter 01"
        };
        again.wait_for(page, 5.0)?;
    }
    let end = state()?;
    drop(again);
    tidied.map_err(|error| format!("{error}: {end:?}"))?;
    let allowed: &[&str] = if outside {
        &["before", "with the edit", "outside"]
    } else {
        &["before", "with the edit"]
    };
    check(
        end.iter().all(|(_, what)| allowed.contains(what)),
        format!("other contents: {end:?}"),
    )?;
    let edited = |all: &[(String, &str)]| all.iter().any(|(_, what)| *what == "with the edit");
    check(
        edited(&end) || !edited(&left),
        format!("the edit was on disk and is gone: {end:?}"),
    )?;
    if outside {
        let kept = end.iter().any(|(_, what)| *what == "outside") || other.exists();
        check(kept, format!("the outside version is gone: {end:?}"))
    } else {
        check(end.len() == 1, format!("more than the PDF: {end:?}"))
    }
}

/// The first edit must have made it past keeping a version of the original.
fn check_backup(versions: &Path, before: &[u8]) -> Result<()> {
    for entry in fs::read_dir(versions).map_err(said)? {
        let folder = entry.map_err(said)?.path();
        if !folder.join("index.toml").is_file() {
            continue;
        }
        for item in fs::read_dir(folder).map_err(said)? {
            let file = item.map_err(said)?.path();
            if file.extension().is_some_and(|ext| ext == "pdf")
                && fs::read(file).map_err(said)? == before
            {
                return Ok(());
            }
        }
    }
    Err("the original was not kept in version history".into())
}

/// A regular file occupies only the journal directory. Close offers both a
/// retry after repair and an independent copy while the journal is blocked.
fn blocked_journal(t: &mut Case<'_>, retry: bool) -> Result<()> {
    let mut v = t.start()?;
    let before = t.bytes()?;
    let profile = t.folder.join("profile");
    let journals = PROFILES.map(|name| profile.join(name).join("saving"));
    for journal in &journals {
        File::create_new(journal).map_err(said)?;
    }
    comment(&mut v, 0, "inside")?;
    let notice = v.wait_for("Could not save", 10.0);
    check(t.bytes()? == before, "the PDF changed without a journal")?;
    let lines = notice?;
    v.snap("journal-blocked")?;
    let message = lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    check(
        message.to_lowercase().contains("recovery note"),
        "the notice did not explain the journal failure",
    )?;
    let journal = journals
        .iter()
        .find(|path| path.with_file_name("versions").is_dir())
        .ok_or("no version history in the private profile")?;
    check_backup(&journal.with_file_name("versions"), &before)?;
    v.hand.close()?;
    v.wait_for("Close Anyway", 10.0)?;
    v.snap("closing-without-journal")?;
    for label in ["Cancel", "Retry", ASKED] {
        check(v.says(label)?, format!("no {label} on Close"))?;
    }
    check(t.bytes()? == before, "Close changed the PDF")?;
    check(t.copies()?.is_empty(), "an unrequested copy was made")?;
    t.no_leftovers()?;
    if retry {
        fs::remove_file(journal).map_err(said)?;
        v.press("Retry")?;
    } else {
        v.press(ASKED)?;
    }
    v.wait_exit(10.0)?;
    let status = v.child.try_wait().map_err(said)?;
    check(
        status.is_some_and(|exit| exit.success()),
        "the app did not exit cleanly after saving",
    )?;
    let want = Want::notes(&["earlier", "inside"]);
    if retry {
        check(journal.is_dir(), "Retry bypassed the journal")?;
        check(t.copies()?.is_empty(), "Retry made a copy")?;
        ours(&t.bytes()?, &want)?;
    } else {
        check(journal.is_file(), "Save a Copy removed the obstruction")?;
        check(t.bytes()? == before, "Save a Copy changed the original")?;
        check(t.copies()? == [COPY], "expected one edited copy")?;
        ours(&fs::read(t.folder.join(COPY)).map_err(said)?, &want)?;
    }
    check(
        profile_files(&t.folder, "saving").is_empty(),
        "a recovery note stayed",
    )?;
    t.no_leftovers()
}

/// Another program holds the PDF: the save fails and says so, Close asks,
/// and both the next edit and Close save once the file is free.
fn held(t: &mut Case<'_>, share: u32) -> Result<()> {
    let hold = |t: &Case<'_>| -> Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(share)
            .open(t.pdf());
        file.map_err(|error| format!("cannot hold the PDF: {error}"))
    };
    let mut v = t.start()?;
    comment(&mut v, 0, "one")?;
    t.noted(&["earlier", "one"])?;
    let before = t.bytes()?;
    let other = hold(t)?;
    comment(&mut v, 1, "two")?;
    let lines = v.wait_for("Could not save", 10.0)?;
    v.snap("held")?;
    let notice = lines
        .iter()
        .find(|line| line.text.contains("Could not save"));
    t.facts
        .extend(notice.map(|line| format!("it says: {}", line.text)));
    v.hand.close()?;
    v.wait_for("Close Anyway", 10.0)?;
    v.snap("closing-while-held")?;
    v.press("Cancel")?;
    v.hand.still()?;
    check(v.running(), "the window closed over unsaved edits")?;
    drop(other);
    check(t.bytes()? == before, "a refused save changed the PDF")?;
    t.no_leftovers()?;
    // The next edit saves the refused one as well.
    comment(&mut v, 2, "three")?;
    t.noted(&["earlier", "one", "three", "two"])?;
    // And again, but now Close itself tries once more.
    let other = hold(t)?;
    comment(&mut v, 3, "four")?;
    v.wait_for("Could not save", 10.0)?;
    drop(other);
    v.hand.close()?;
    v.wait_exit(10.0)?;
    ours(
        &t.bytes()?,
        &Want::notes(&["earlier", "four", "one", "three", "two"]),
    )?;
    check(t.copies()?.is_empty(), "a held file made a copy")?;
    t.no_leftovers()
}

/// A save that fails again says so again, for as long as the first time. The
/// second failure comes shortly before the first message would go away.
fn second_notice(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    let _other = OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(t.pdf())
        .map_err(said)?;
    comment(&mut v, 0, "one")?;
    v.wait_for("Could not save", 10.0)?;
    let first = Instant::now();
    let at = |seconds: f64| {
        sleep(Duration::from_secs_f64(seconds).saturating_sub(first.elapsed()));
    };
    if v.warp()? {
        // A second edit must reach the app before the first timer fires.
        // Opening and reading a second card took 13 s on WARP. The checkbox
        // uses the same save path and needs just one click.
        at(5.0);
        v.hand.click(CHECKBOX)?;
    } else {
        type_comment(&mut v, 1, "two", None)?;
        at(7.0);
        v.text_and_save("")?;
    }
    let edited = first.elapsed().as_secs_f64();
    // Autosave and its tries take 2 s, and a message stays for 10.
    at(12.0);
    let shown = v.says("Could not save")?;
    v.snap("after-the-second")?;
    t.facts.push(format!(
        "second edit {edited:.1} s after the first message; at 12 s it says so: {shown}"
    ));
    check(edited < 8.0, "too slow to tell")?;
    check(shown, "the second failure was not left on screen")
}

/// Close right after an edit, over another version, again and again. The
/// name of the copy is taken.
fn close(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    let taken = t.folder.join(COPY);
    fs::write(&taken, b"not yours").map_err(said)?;
    let external = t.same_length()?;
    comment(&mut v, 0, "inside")?;
    for round in 0..3 {
        match round {
            2 => v.hand.key(hand::F3)?, // Quit
            _ => v.hand.close()?,
        }
        asked(&mut v, &format!("asked-{round}"))?;
        v.wait_for("Close Anyway", 5.0)?;
        t.untouched(&external, &[COPY])?;
        cancel(&mut v)?;
        check(v.running(), "Cancel closed the window")?;
    }
    close_into_copy(&mut v)?;
    check(
        fs::read(&taken).map_err(said)? == b"not yours",
        "the copy replaced a file",
    )?;
    t.both(
        &external,
        &["Review (edited) 2.pdf", COPY],
        &Want::notes(&["earlier", "inside"]),
    )
}

/// Edits of every kind, some of them saved, and then an unrelated document
/// is written into the open file.
fn edited_copy(t: &mut Case<'_>) -> Result<Vec<u8>> {
    let mut v = t.start()?;
    fill_form(&v)?;
    v.after_edit()?;
    draw(&v)?;
    t.stored("the form and the drawing", |all| {
        all.drawings() == 1 && all.form["agree"] == "Yes" && all.form["name"] == "after"
    })
    .inspect_err(|_| {
        let _ = v.snap("form-drawing");
        if let Ok(bytes) = t.bytes()
            && let Ok(pdf) = read::contents(&bytes)
        {
            t.facts
                .push(format!("form {:?}, drawings {}", pdf.form, pdf.drawings()));
        }
    })?;
    sleep(Duration::from_millis(400));
    let external = fixture::unrelated();
    t.write_in_place(&external)?;
    comment(&mut v, 0, "inside")?;
    asked(&mut v, "asked")?;
    cancel(&mut v)?;
    move_page(&v)?;
    v.snap("page-moved")?;
    t.untouched(&external, &[])?;
    close_into_copy(&mut v)?;
    Ok(external)
}

fn copy(t: &mut Case<'_>) -> Result<()> {
    let external = edited_copy(t)?;
    t.both(&external, &[COPY], &all_edits())?;
    // It opens again as it was left.
    let mut v = View::open(
        t.exe,
        &t.folder,
        &t.folder.join(COPY),
        t.renderer,
        t.visible,
    )?;
    v.snap("copy-reopened")?;
    check(v.says("Chapter 02")?, "the copy does not begin with page 2")
}

/// Save a Copy without Close goes on in the copy, in a window of its own.
fn copy_in_window(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    let external = t.same_length()?;
    comment(&mut v, 0, "inside")?;
    asked(&mut v, "asked")?;
    let (first, process) = (v.hand.window, v.child.id());
    v.press(ASKED)?;
    let window = until("window with the copy alone", 15.0, || {
        let all = win::windows_of(process);
        Ok(all.first().copied().filter(|_| !all.contains(&first)))
    })?;
    v.hand = Hand::new(window, process);
    v.wait_for("Chapter 01", 10.0)?;
    v.hand.fit();
    v.snap("copy-window")?;
    let path = t.folder.join(COPY);
    ours(
        &fs::read(&path).map_err(said)?,
        &Want::notes(&["earlier", "inside"]),
    )?;
    type_comment(&mut v, 1, "later", Some("In the PDF"))?;
    post(&mut v)?;
    until("next edit in the copy", 10.0, || {
        let all = fs::read(&path)
            .map_err(said)
            .and_then(|bytes| read::contents(&bytes));
        Ok(all.is_ok_and(|all| all.notes().len() == 3).then_some(()))
    })?;
    v.hand.close()?;
    v.wait_exit(10.0)?;
    t.both(
        &external,
        &[COPY],
        &Want::notes(&["earlier", "inside", "later"]),
    )
}

/// The dialog comes over a comment being typed. Save a Copy is refused, as
/// it would lack the comment, which stays and can be saved.
fn draft(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    comment(&mut v, 0, "one")?;
    t.noted(&["earlier", "one"])?;
    let external = fixture::unrelated();
    if v.warp()? {
        fill_name(&v)?;
        t.stored("the new name", |all| all.form["name"] == "after")?;
        v.after_edit()?;
        t.write_in_place(&external)?;
        v.hand.edit_then_draft(CHECKBOX, PLACES[1])?;
    } else {
        t.write_in_place(&external)?;
        fill_form(&v)?;
        // The autosave comes 1.5 s after the last edit, so there is no time to
        // look between these.
        v.hand.key(hand::F6)?;
        v.hand.click(PLACES[1])?;
        v.hand.text("draft")?;
    }
    asked(&mut v, "asked-over-draft")?;
    v.press(ASKED)?;
    v.wait_for("Save or cancel your comment first", 5.0)?;
    v.wait_entry("draft")?;
    v.snap("refused")?;
    t.untouched(&external, &[])?;
    v.hand.close()?;
    sleep(Duration::from_secs(1));
    check(v.running(), "Close lost the draft")?;
    v.wait_entry("draft")?;
    v.hand.text(" kept")?;
    v.wait_entry("draft kept")?;
    post(&mut v)?;
    t.untouched(&external, &[])?;
    close_into_copy(&mut v)?;
    let want = Want {
        name: "after",
        agree: "Yes",
        ..Want::notes(&["draft kept", "earlier", "one"])
    };
    t.both(&external, &[COPY], &want)
}

/// Ctrl+Enter saves a comment, also one whose text comes with it, as after a
/// stall. An empty card stays.
fn save_in_a_stall(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    let mut notes = vec!["earlier"];
    for (at, text) in ["one", "more"].into_iter().enumerate() {
        open_card(&mut v, at, (at == 0).then_some("In the PDF"))?;
        v.text_and_save("")?;
        v.hand.still()?;
        v.snap("empty-card")?;
        check(v.says("Save")?, "Ctrl+Enter closed an empty card")?;
        v.text_and_save(text)?;
        no_card(&v).inspect_err(|_| drop(v.snap("card-stayed")))?;
        notes.push(text);
        notes.sort();
        t.noted(&notes)?;
    }
    type_comment(&mut v, 2, "zebra", None)?;
    v.text_and_save("")?;
    no_card(&v)?;
    notes.push("zebra");
    notes.sort();
    t.noted(&notes)?;
    v.snap("saved")?;
    v.hand.close()?;
    v.wait_exit(10.0)?;
    ours(&t.bytes()?, &Want::notes(&notes))
}

/// Comments kept outside the PDF never write it, whoever else does.
fn local(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    let state = |t: &Case<'_>| -> Result<(Vec<u8>, SystemTime)> {
        let time = fs::metadata(t.pdf())
            .and_then(|about| about.modified())
            .map_err(said)?;
        Ok((t.bytes()?, time))
    };
    let before = state(t)?;
    type_comment(&mut v, 0, "first", Some("Local file"))?;
    post(&mut v)?;
    until("review with the comment", 10.0, || {
        Ok(reviews(&t.folder).contains("first").then_some(()))
    })?;
    // Longer than an autosave waits.
    sleep(Duration::from_secs(2));
    check(state(t)? == before, "a local comment changed the PDF")?;
    v.hand.close()?;
    v.wait_exit(10.0)?;
    check(state(t)? == before, "closing changed the PDF")?;
    let mut v = t.open()?;
    v.snap("reopened")?;
    let external = fixture::unrelated();
    t.write_in_place(&external)?;
    type_comment(&mut v, 1, "second", Some("Local file"))?;
    v.press("Save")?;
    sleep(Duration::from_secs(2));
    v.snap("after-another-version")?;
    let stored = reviews(&t.folder).contains("second");
    // A caret next to a word can make it another one.
    let shown = v.wait_entry("second").is_ok();
    t.facts.push(format!(
        "a comment made over another version: in the review {stored}, in the window {shown}"
    ));
    check(
        stored || shown,
        "the second comment is neither in the window nor in the review",
    )?;
    check(
        reviews(&t.folder).contains("first"),
        "the first comment is gone",
    )?;
    t.untouched(&external, &[])
}

/// All local reviews of the profile as text.
fn reviews(folder: &Path) -> String {
    let files = profile_files(folder, "reviews");
    files
        .iter()
        .filter_map(|path| fs::read_to_string(path).ok())
        .collect()
}

/// The files in every folder of this name in the profile.
fn profile_files(folder: &Path, name: &str) -> Vec<PathBuf> {
    let (mut files, mut folders) = (vec![], vec![folder.join("profile")]);
    while let Some(folder) = folders.pop() {
        for item in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = item.path();
            if path.is_dir() {
                folders.push(path);
            } else if folder.ends_with(name) {
                files.push(path);
            }
        }
    }
    files
}

/// The checks report every kind of damage to a real result.
fn checks_can_fail(t: &mut Case<'_>) -> Result<()> {
    let external = edited_copy(t)?;
    let copy = fs::read(t.folder.join(COPY)).map_err(said)?;
    t.facts = crate::checks::can_fail(&external, &copy, &all_edits())?;
    Ok(())
}

/// The run for an outside edit that never came has to fail.
fn run_can_fail(t: &mut Case<'_>) -> Result<()> {
    let mut v = t.start()?;
    comment(&mut v, 0, "inside")?;
    match asked(&mut v, "never") {
        Ok(()) => return Err("a dialog about no other program".into()),
        Err(error) => t.facts.push(format!("without another program: {error}")),
    }
    match theirs(&t.bytes()?, &fixture::same_length(&fixture::review())?) {
        Ok(()) => Err("an outside version nobody wrote".into()),
        Err(_) => Ok(()),
    }
}
