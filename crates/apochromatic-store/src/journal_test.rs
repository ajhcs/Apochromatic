use std::cell::{Cell, RefCell};
use std::io::BufRead;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::*;
use crate::atomic::Original;

thread_local! {
    static OWN: tempfile::TempDir = tempfile::tempdir().unwrap();
    static SET: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static FAIL: Cell<Option<Fault>> = const { Cell::new(None) };
    pub(super) static FIRST: RefCell<Option<Names>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fault {
    Write,
    Sync,
    Claim,
    SyncClaim,
    Shorten,
    SyncRefusal,
}

pub(super) fn inject(point: Fault) -> io::Result<()> {
    if FAIL.get() == Some(point) {
        FAIL.set(None);
        return Err(io::Error::other(format!("simulated {point:?} failure")));
    }
    Ok(())
}

/// Each test has its own, never the user's.
pub fn folder() -> PathBuf {
    let set = SET.with_borrow(Clone::clone);
    set.unwrap_or_else(|| OWN.with(|own| own.path().join(FOLDER)))
}

pub fn use_folder(folder: &Path) {
    SET.set(Some(folder.to_owned()));
}

type Files = Vec<(String, String)>;

fn files(folder: &Path) -> Files {
    let mut files: Files = (fs::read_dir(folder).into_iter().flatten().flatten())
        .filter(|file| file.path().is_file())
        .map(|file| {
            let name = file.file_name().to_string_lossy().into_owned();
            (name, fs::read_to_string(file.path()).unwrap_or_default())
        })
        .collect();
    files.sort();
    files
}

fn named(files: &[(&str, &str)]) -> Files {
    let owned = |(name, text): &(&str, &str)| (name.to_string(), text.to_string());
    files.iter().map(owned).collect()
}

fn outside(path: &Path, contents: &str) {
    let other = path.with_extension("other");
    fs::write(&other, contents).unwrap();
    fs::rename(other, path).unwrap();
}

fn version(contents: &str) -> Version {
    Version {
        size: contents.len() as u64,
        sum: checksum(contents.as_bytes()),
    }
}

/// For a process of its own, which waits at one step to be killed.
const CRASH: &str = "APOCHROMATIC_CRASH";
const WAITING: &str = "waiting to be killed";

#[test]
fn crashing_child() {
    let Ok(what) = std::env::var(CRASH) else {
        return;
    };
    let mut what = what.splitn(3, '|');
    let scene = what.next().unwrap();
    let mut steps: usize = what.next().unwrap().parse().unwrap();
    let dir = PathBuf::from(what.next().unwrap());
    let path = dir.join("doc.pdf");
    let mut wait = move || {
        if steps == 0 {
            println!("\n{WAITING}");
            loop {
                std::thread::park();
            }
        }
        steps -= 1;
    };
    if scene == "recover" {
        recover_in(&dir.join(FOLDER), None, &mut |_| wait());
        return;
    }
    if matches!(scene, "refusal" | "refusal-fallback") {
        if scene == "refusal-fallback" {
            FAIL.set(Some(Fault::Shorten));
        }
        let _held = refuse_while_held(&dir, wait);
        return;
    }
    use_folder(&dir.join(FOLDER));
    let mut original = Original::of(&path);
    original.read(fs::read(&path).unwrap());
    if scene == "again" {
        original.replace(&path, b"before").unwrap();
    }
    let rival = matches!(scene, "foreign" | "empty").then(|| {
        let names = Names::of(&path, 7, [1, 2, 3, 4]);
        let sibling = names.new.clone();
        FIRST.set(Some(names));
        sibling
    });
    let _ = original.replace_while(&path, b"inside", &mut |step| match step {
        Step::Moved if rival.is_some() => {
            fs::write(
                rival.as_ref().unwrap(),
                if scene == "empty" { "" } else { "x" },
            )
            .unwrap();
            wait();
        }
        Step::Checked if matches!(scene, "outside" | "third") => outside(&path, "theirs"),
        Step::Checked => {}
        Step::PuttingBack if scene == "third" => {
            outside(&path, "third!");
            wait();
        }
        _ => wait(),
    });
}

/// Whether it came to that step.
fn crash(dir: &Path, scene: &str, step: usize) -> bool {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "journal::tests::crashing_child", "--nocapture"])
        .env(CRASH, format!("{scene}|{step}|{}", dir.display()))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = io::BufReader::new(child.stdout.take().unwrap());
    let waits = (output.lines()).any(|line| line.is_ok_and(|line| line == WAITING));
    if waits {
        child.kill().unwrap();
    }
    assert_eq!(child.wait().unwrap().success(), !waits);
    waits
}

/// The file is there with the right contents, and so is every version that
/// was anywhere before.
fn assert_recovered(dir: &Path, scene: &str, before: &Files, when: &str) {
    let now = files(dir);
    let has = |files: &Files, text: &str| files.iter().any(|file| file.1 == text);
    let place = now.iter().find(|file| file.0 == "doc.pdf");
    let place = &place
        .unwrap_or_else(|| panic!("missing, {when}: {now:?}"))
        .1;
    for text in ["inside", "theirs", "third!"] {
        assert_eq!(has(&now, text), has(before, text), "{when}: {now:?}");
    }
    if !has(before, "inside") && !has(before, "theirs") {
        // Nothing was written yet.
        let known = if scene == "again" { "before" } else { "opened" };
        assert_eq!(now, named(&[("doc.pdf", known)]), "{when}");
    } else if matches!(scene, "save" | "again") {
        assert_eq!(now, named(&[("doc.pdf", "inside")]), "{when}");
    } else {
        assert!(!["opened", "before"].contains(&place.as_str()), "{when}");
    }
    assert!(now.iter().all(|file| !file.0.ends_with(".tmp")), "{now:?}");
    assert_eq!(files(&dir.join(FOLDER)), [], "{when}");
}

fn new_file() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("doc.pdf"), "opened").unwrap();
    dir
}

#[test]
fn no_staging_or_move_without_a_durable_note() {
    for fault in [None, Some(Fault::Write), Some(Fault::Sync)] {
        let dir = new_file();
        let path = dir.path().join("doc.pdf");
        let blocked = dir.path().join(FOLDER);
        use_folder(&blocked);
        if fault.is_none() {
            fs::write(&blocked, b"file, not a directory").unwrap();
        }
        FAIL.set(fault);
        let mut original = Original::of(&path);
        original.read(fs::read(&path).unwrap());
        let error = original
            .replace_while(&path, b"inside", &mut |step| {
                panic!("unexpected {step:?} after {fault:?}");
            })
            .unwrap_err();
        assert!(FAIL.get().is_none(), "fault not reached");
        assert!(error.to_string().contains("recovery note"), "{error}");
        assert_eq!(original.changed(), None);
        if fault.is_none() {
            assert_eq!(fs::read(&blocked).unwrap(), b"file, not a directory");
            fs::remove_file(&blocked).unwrap();
        }
        assert_eq!(files(dir.path()), named(&[("doc.pdf", "opened")]));
        assert_eq!(files(&folder()), []);
        recover(None);
        original.replace(&path, b"inside").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().file_attributes() & FILE_ATTRIBUTE_TEMPORARY,
            0
        );
        assert_eq!(files(dir.path()), named(&[("doc.pdf", "inside")]));
        assert_eq!(files(&folder()), []);
    }
}

#[test]
fn a_failed_claim_leaves_no_stub_and_never_writes_the_edit() {
    for fault in [Fault::Claim, Fault::SyncClaim] {
        let dir = new_file();
        let path = dir.path().join("doc.pdf");
        use_folder(&dir.path().join(FOLDER));
        let mut original = Original::of(&path);
        original.read(fs::read(&path).unwrap());
        FAIL.set(Some(fault));
        let error = original
            .replace_while(&path, b"inside", &mut |step| {
                assert_eq!(step, Step::Moved);
            })
            .unwrap_err();
        assert!(FAIL.get().is_none());
        assert!(error.to_string().contains("recovery note"), "{error}");
        recover(None);
        assert_eq!(files(dir.path()), named(&[("doc.pdf", "opened")]));
        assert_eq!(files(&folder()), []);
    }
}

#[test]
fn a_crash_before_exclusive_create_leaves_the_winning_file_alone() {
    for (scene, contents) in [("foreign", "x"), ("empty", "")] {
        let dir = new_file();
        let dir = dir.path();
        let path = dir.join("doc.pdf");
        let sibling = Names::of(&path, 7, [1, 2, 3, 4]).new;
        use_folder(&dir.join(FOLDER));
        assert!(crash(dir, scene, 0));
        assert_eq!(fs::read_to_string(&sibling).unwrap(), contents);
        for _ in 0..2 {
            recover(None);
            assert_eq!(fs::read_to_string(&sibling).unwrap(), contents);
            assert_eq!(fs::read(&path).unwrap(), b"opened");
            assert_eq!(files(dir).len(), 2);
            assert_eq!(files(&folder()), []);
        }
    }
}

#[test]
fn a_reused_name_never_makes_a_foreign_file_ours() {
    for late in [false, true] {
        let dir = new_file();
        let dir = dir.path();
        use_folder(&dir.join(FOLDER));
        let path = dir.join("doc.pdf");
        let names = Names::beside(&path);
        let sibling = names.new.clone();
        FIRST.set(Some(names));
        let mut original = Original::of(&path);
        original.read(fs::read(&path).unwrap());
        if !late {
            fs::write(&sibling, "x").unwrap();
        }
        let mut after_note = false;
        let result = original.replace_while(&path, b"inside", &mut |step| {
            if late && !after_note && step == Step::Moved {
                after_note = true;
                fs::write(&sibling, "x").unwrap();
            }
        });
        assert_eq!(after_note, late);
        assert_eq!(result.is_err(), late);
        for _ in 0..2 {
            recover(None);
            assert_eq!(fs::read(&sibling).unwrap(), b"x");
            let expected = if late { b"opened" } else { b"inside" };
            assert_eq!(fs::read(&path).unwrap(), expected);
            assert_eq!(files(dir).len(), 2);
            assert_eq!(files(&folder()), []);
        }
    }
}

#[test]
fn an_abandoned_note_never_claims_a_sibling() {
    let dir = new_file();
    let dir = dir.path();
    let path = dir.join("doc.pdf");
    use_folder(&dir.join(FOLDER));
    let entry = Entry::new(
        &path,
        Names::beside(&path),
        version("opened"),
        version("inside"),
    )
    .unwrap();
    let sibling = entry.names.new.clone();
    fs::write(&sibling, "x").unwrap();
    // The process ends before it can remove the cancelled note.
    entry.mark(b'x').unwrap();
    entry.file.sync_all().unwrap();
    drop(entry);
    recover(None);
    assert_eq!(fs::read(sibling).unwrap(), b"x");
    assert_eq!(fs::read(path).unwrap(), b"opened");
    assert_eq!(files(&folder()), []);
}

const SCENES: [&str; 4] = ["save", "again", "outside", "third"];

#[test]
fn a_save_ended_at_any_step_is_recovered() {
    let (mut crashes, mut missing) = (0, 0);
    for scene in SCENES {
        for step in 0.. {
            let dir = new_file();
            let dir = dir.path();
            if !crash(dir, scene, step) {
                assert!(step > 3, "{scene}: {step} steps");
                assert_eq!(files(&dir.join(FOLDER)), [], "{scene}");
                break;
            }
            crashes += 1;
            missing += usize::from(!dir.join("doc.pdf").exists());
            let before = files(dir);
            assert_eq!(files(&dir.join(FOLDER)).len(), 1);
            let when = format!("{scene} {step} {before:?}");
            for _ in 0..2 {
                recover_in(&dir.join(FOLDER), None, &mut |_| {});
                assert_recovered(dir, scene, &before, &when);
            }
        }
    }
    println!("{crashes} crashes, {missing} left no file under the name");
    assert!(missing >= 4);
}

#[test]
fn a_recovery_ended_at_any_step_is_recovered() {
    let mut crashes = 0;
    for scene in SCENES {
        for step in 0.. {
            let mut saved = false;
            for again in 0.. {
                let dir = new_file();
                let dir = dir.path();
                saved = !crash(dir, scene, step);
                let before = files(dir);
                if saved || !crash(dir, "recover", again) {
                    break;
                }
                crashes += 1;
                let when = format!("{scene} {step} {again} {before:?}");
                recover_in(&dir.join(FOLDER), None, &mut |_| {});
                assert_recovered(dir, scene, &before, &when);
            }
            if saved {
                break;
            }
        }
    }
    println!("{crashes} crashes while recovering");
    assert!(crashes > 10);
}

/// As if the app had ended with these files there: the file itself, new, old,
/// out and older.
fn left(dir: &Path, files: [Option<&str>; 5]) -> (PathBuf, Names) {
    let path = dir.join("doc.pdf");
    let names = Names::of(&path, 7, [1, 2, 3, 4]);
    let places = [&path, &names.new, &names.old, &names.out, &names.older];
    for (place, contents) in places.into_iter().zip(files) {
        if let Some(contents) = contents {
            fs::write(place, contents).unwrap();
        }
    }
    use_folder(&dir.join(FOLDER));
    let entry = Entry::record(&path, &names, version("opened"), version("inside")).unwrap();
    entry.claim().unwrap();
    drop(entry.file);
    (path, names)
}

fn only_note() -> PathBuf {
    let mut notes = fs::read_dir(folder()).unwrap().flatten();
    let note = notes.next().unwrap().path();
    assert!(notes.next().is_none());
    note
}

#[test]
fn versions_go_where_they_belong() {
    let (doc, other) = ("doc.pdf", "doc (other version).pdf");
    let ours_aside = "doc (recovered).pdf";
    let (o, i) = (Some("opened"), Some("inside"));
    let (t, u) = (Some("theirs"), Some("third!"));
    let done = (doc, "inside");
    for (there, expected) in [
        ([None, i, o, None, None], vec![done]),
        ([None, None, o, None, None], vec![(doc, "opened")]),
        ([None; 5], vec![]),
        ([o, i, None, None, None], vec![done]),
        ([o, None, None, i, None], vec![done]),
        ([o, None, i, None, None], vec![done]),
        ([i, None, o, None, None], vec![done]),
        (
            [None, i, t, None, None],
            vec![(ours_aside, "inside"), (doc, "theirs")],
        ),
        (
            [t, i, o, None, None],
            vec![(ours_aside, "inside"), (doc, "theirs")],
        ),
        ([i, None, t, None, None], vec![(other, "theirs"), done]),
        ([o, i, t, None, None], vec![(other, "theirs"), done]),
        (
            [None, None, None, u, t],
            vec![(other, "theirs"), (doc, "third!")],
        ),
        (
            [u, None, t, None, None],
            vec![(other, "theirs"), (doc, "third!")],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = left(dir.path(), there);
        // Another file is opened first.
        recover(Some(&dir.path().join("else.pdf")));
        assert!(only_note().exists());
        recover(Some(&path));
        assert_eq!(files(dir.path()), named(&expected), "{there:?}");
        assert_eq!(files(&folder()), [], "{there:?}");
        let aside = expected.iter().filter(|file| file.0 != doc).count();
        let finished = expected.contains(&done) && there[0] != i;
        let spelled = path.with_file_name("DOC.pdf");
        let told = recovered(&spelled).unwrap_or_default();
        assert_eq!((told.finished, told.aside.len()), (finished, aside));
        assert_eq!(recovered(&path), None);
    }
}

/// Only the new contents can be there in part.
#[test]
fn half_written_contents_never_get_a_name_of_a_pdf() {
    let (o, t, half) = (Some("opened"), Some("theirs"), Some("ins"));
    for (there, expected) in [
        ([o, half, None, None, None], vec![("doc.pdf", "opened")]),
        ([o, Some(""), None, None, None], vec![("doc.pdf", "opened")]),
        ([t, half, None, None, None], vec![("doc.pdf", "theirs")]),
        // The user removed the PDF since.
        ([None, half, None, None, None], vec![]),
        // As long as it should be, so it may be of use. A power cut does that.
        (
            [o, Some("ins\0\0\0"), None, None, None],
            vec![("doc (recovered).pdf", "ins\0\0\0"), ("doc.pdf", "opened")],
        ),
        (
            [None, Some("ins\0\0\0"), None, None, None],
            vec![("doc (recovered).pdf", "ins\0\0\0")],
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (path, _) = left(dir.path(), there);
        recover(Some(&path));
        assert_eq!(files(dir.path()), named(&expected), "{there:?}");
        assert_eq!(files(&folder()), [], "{there:?}");
        assert!(!recovered(&path).unwrap_or_default().finished);
    }
}

/// Refuse an actual outside edit while a scanner holds the staged file.
/// Pause just after revocation, after its sync, and after cleanup failed.
fn refuse_while_held(dir: &Path, mut wait: impl FnMut()) -> File {
    use_folder(&dir.join(FOLDER));
    let path = dir.join("doc.pdf");
    let mut original = Original::of(&path);
    original.read(fs::read(&path).unwrap());
    let mut held = None;
    let result = original.replace_while(&path, b"inside", &mut |step| match step {
        Step::Staged => {
            let staged = fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.extension().is_some_and(|end| end == "tmp"))
                .unwrap();
            held = Some(
                File::options()
                    .read(true)
                    .share_mode(3)
                    .open(staged)
                    .unwrap(),
            );
            outside(&path, "theirs");
        }
        Step::Moved if held.is_some() => wait(),
        _ => {}
    });
    assert!(result.is_err());
    assert!(FAIL.get().is_none(), "fault not reached");
    held.unwrap()
}

fn check_refusal(dir: &Path, restore: bool) {
    let path = dir.join("doc.pdf");
    use_folder(&dir.join(FOLDER));
    let note = fs::read_to_string(only_note()).unwrap();
    assert!(Save::of(&note).unwrap().refused);
    assert_eq!(fs::read(&path).unwrap(), b"theirs");
    if restore {
        // Even a reader that restores the original bytes has not asked
        // for a refused edit to be silently applied.
        outside(&path, "opened");
    }
    fs::write(dir.join("doc (recovered).pdf"), "existing").unwrap();
    let expected = named(&[
        ("doc (recovered 2).pdf", "inside"),
        ("doc (recovered).pdf", "existing"),
        ("doc.pdf", if restore { "opened" } else { "theirs" }),
    ]);
    for _ in 0..2 {
        recover(None);
        assert_eq!(files(dir), expected);
        assert_eq!(files(&folder()), []);
    }
    let done = recovered(&path).unwrap();
    assert!(!done.finished);
    assert_eq!(done.aside, [dir.join("doc (recovered 2).pdf")]);
    assert_eq!(recovered(&path), None);
}

#[test]
fn interrupted_refusal_keeps_a_readable_note() {
    for scene in ["refusal", "refusal-fallback"] {
        for step in 0..3 {
            let dir = new_file();
            assert!(crash(dir.path(), scene, step), "{scene} {step}");
            check_refusal(dir.path(), true);
        }
    }
}

#[test]
fn refused_save_survives_a_note_io_error_and_a_failed_cleanup() {
    for fault in [Fault::Shorten, Fault::SyncRefusal] {
        let dir = new_file();
        FAIL.set(Some(fault));
        let held = refuse_while_held(dir.path(), || {});
        recover(None);
        assert!(only_note().exists());
        drop(held);
        check_refusal(dir.path(), fault == Fault::Shorten);
    }
}

#[test]
fn older_notes_and_incomplete_pending_markers() {
    let dir = new_file();
    left(
        dir.path(),
        [Some("opened"), Some("inside"), None, None, None],
    );
    let new = fs::read_to_string(only_note()).unwrap();
    assert!(!Save::of(&new).unwrap().refused);
    let refused = new.strip_suffix(PENDING).unwrap();
    for n in 0..PENDING.len() {
        let cut = &new[..refused.len() + n];
        assert!(Save::of(cut).unwrap().refused);
    }
    let refused = refused.strip_prefix("# claimed=1\n").unwrap();
    let old = refused.replace("refused = true", "refused = false");
    assert!(!Save::of(&old).unwrap().refused);
    let oldest = refused.replace("refused = true", "");
    assert!(!Save::of(&oldest).unwrap().refused);
}

/// As a virus scanner does it, which lets nobody remove the file meanwhile.
#[test]
fn refused_contents_that_are_held_are_kept_aside_but_never_saved() {
    let staged = |dir: &Path| {
        let mut all = fs::read_dir(dir).unwrap().flatten().map(|file| file.path());
        all.find(|path| path.extension().is_some_and(|end| end == "tmp"))
    };
    for (theirs, shortly) in [(true, false), (false, false), (true, true)] {
        let dir = new_file();
        let dir = dir.path();
        let path = dir.join("doc.pdf");
        use_folder(&dir.join(FOLDER));
        let mut original = Original::of(&path);
        original.read(fs::read(&path).unwrap());
        let (mut holder, mut other) = (None, None);
        let refused = original.replace_while(&path, b"inside", &mut |step| {
            let hold = |path: &Path| {
                let mut options = OpenOptions::new();
                options.read(true).share_mode(1).open(path).unwrap()
            };
            match step {
                Step::Staged if theirs => outside(&path, "theirs"),
                Step::Staged => other = Some(hold(&path)),
                _ => return,
            }
            // Windows lets a file be read with this while it is written.
            let mut options = OpenOptions::new();
            let file = options.read(true).share_mode(3).open(staged(dir).unwrap());
            if shortly {
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(150));
                    drop(file);
                });
            } else {
                holder = Some(file.unwrap());
            }
        });
        assert!(refused.is_err());
        drop((holder, other));
        let doc = ("doc.pdf", if theirs { "theirs" } else { "opened" });
        if shortly {
            assert_eq!(files(dir), named(&[doc]));
            assert_eq!(files(&folder()), []);
            continue;
        }
        assert!(staged(dir).is_some());
        recover(Some(&path));
        let expected = [("doc (recovered).pdf", "inside"), doc];
        assert_eq!(files(dir), named(&expected));
        assert_eq!(files(&folder()), []);
        assert!(!recovered(&path).unwrap().finished);
    }
}

#[test]
fn a_save_under_way_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let there = [None, Some("inside"), Some("opened"), None, None];
    let (path, names) = left(dir.path(), there);
    remove(&only_note());
    let entry = Entry::record(&path, &names, version("opened"), version("inside")).unwrap();
    entry.claim().unwrap();
    let before = files(dir.path());
    for only in [None, Some(path.as_path())] {
        recover(only);
        assert_eq!(files(dir.path()), before);
        assert!(entry.path.exists());
    }
    drop(entry);
    recover(None);
    assert_eq!(files(dir.path()), named(&[("doc.pdf", "inside")]));
}

/// Nor is anything done by halves.
#[test]
fn what_cannot_be_reached_waits() {
    let dir = tempfile::tempdir().unwrap();
    let place = dir.path().join("place");
    fs::create_dir(&place).unwrap();
    let there = [None, Some("inside"), Some("theirs"), None, None];
    let (path, names) = left(&place, there);
    use_folder(&dir.path().join(FOLDER));
    fs::rename(place.join(FOLDER), folder()).unwrap();
    let before = files(&place);
    let away = dir.path().join("away");
    fs::rename(&place, &away).unwrap();
    recover(None);
    assert!(only_note().exists());
    assert_eq!(files(&away), before);
    fs::rename(&away, &place).unwrap();
    for held in [&names.new, &names.old] {
        let holder = open(OpenOptions::new().read(true), held).unwrap();
        recover(None);
        drop(holder);
        assert!(only_note().exists());
        assert_eq!(files(&place), before);
    }
    recover(None);
    assert_eq!(files(&folder()), []);
    assert_eq!(fs::read_to_string(path).unwrap(), "theirs");
}

#[test]
fn nothing_goes_if_sums_no_longer_mean_the_same() {
    for (from, to) in [("format = 1", "format = 2"), ("probe = \"", "probe = \"0")] {
        let dir = tempfile::tempdir().unwrap();
        let there = [Some("inside"), Some("inside"), Some("opened"), None, None];
        left(dir.path(), there);
        let note = only_note();
        let text = fs::read_to_string(&note).unwrap();
        assert!(text.contains(from));
        fs::write(note, text.replacen(from, to, 1)).unwrap();
        recover(None);
        let expected = [
            ("doc (other version).pdf", "opened"),
            ("doc (recovered).pdf", "inside"),
            ("doc.pdf", "inside"),
        ];
        assert_eq!(files(dir.path()), named(&expected));
        assert_eq!(files(&folder()), []);
    }
}

#[test]
fn damaged_and_foreign_notes_do_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let there = [None, Some("inside"), Some("opened"), None, None];
    let (path, _) = left(dir.path(), there);
    fs::create_dir(dir.path().join("inner")).unwrap();
    let note = only_note();
    let text = fs::read_to_string(&note).unwrap();
    let line = text.lines().find(|line| line.starts_with("path"));
    let with = |path: &str| text.replace(line.unwrap(), &format!("path = '{path}'"));
    let here = dir.path().display();
    let before = files(dir.path());
    for text in [
        String::new(),
        "\0\0\0\0".to_owned(),
        text[..text.len() / 2].to_owned(),
        text.replace("numbers = [", "numbers = [-"),
        text.replace("numbers = [", r"numbers = ['..\x', "),
        with("doc.pdf"),
        with(r"\doc.pdf"),
        with("C:doc.pdf"),
        with(&format!(r"{here}\inner\..\doc.pdf")),
        with(&format!(r"{here}\doc.pdf:stream")),
        with(&format!(r"\\.\{here}\doc.pdf")),
        with(&format!(r"{here}\..")),
        with(&format!(r"{here}\else.pdf")),
    ] {
        fs::write(&note, &text).unwrap();
        recover(None);
        assert_eq!(files(dir.path()), before, "{text}");
        let _ = fs::remove_file(&note);
    }
    // A good one, but under names that are not ours.
    for name in ["1-2.txt", "1-02.toml", "note.toml"] {
        fs::write(folder().join(name), &text).unwrap();
    }
    recover(None);
    assert_eq!(files(dir.path()), before);
    assert_eq!(files(&folder()).len(), 3);
    fs::write(&note, &text).unwrap();
    recover(None);
    assert_eq!(fs::read_to_string(path).unwrap(), "inside");
}

/// Run with `--release`, `--ignored` and `--nocapture`.
#[test]
#[ignore = "measures"]
fn cost_of_saves() {
    fn median(mut times: Vec<Duration>) -> Duration {
        times.sort();
        times[times.len() / 2]
    }
    fn time(run: impl FnOnce()) -> Duration {
        let start = Instant::now();
        run();
        start.elapsed()
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.pdf");
    // A save without a recovery note is now refused before any PDF write.
    use_folder(&dir.path().join(FOLDER));
    for (size, rounds) in [(100_000, 200), (24_000_000, 40)] {
        let mut times = Vec::new();
        fs::write(&path, vec![0; size]).unwrap();
        let mut original = Original::of(&path);
        original.read(vec![0; size]);
        for round in 0..rounds {
            let contents = vec![round as u8; size];
            times.push(time(|| original.replace(&path, &contents).unwrap()));
        }
        println!("{size} bytes: {:?} with a recovery note", median(times));
    }
    for (place, what) in [("none", "no folder"), (FOLDER, "an empty folder")] {
        use_folder(&dir.path().join(place));
        let times = (0..2000).map(|_| time(|| recover(Some(&path))));
        println!("nothing to recover, {what}: {:?}", median(times.collect()));
    }
}
