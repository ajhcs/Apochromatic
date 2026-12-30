use std::cell::Cell;
use std::process::Command;

use super::*;
use crate::atomic::checksum;

thread_local! {
    pub(super) static NO_FLAGS: Cell<bool> = const { Cell::new(false) };
    pub(super) static FAIL_PARENT_SYNC: Cell<bool> = const { Cell::new(false) };
}

pub(super) const JOURNAL: &str = "APOCHROMATIC_LINUX_TEST_JOURNAL";
const STOP: &str = "APOCHROMATIC_LINUX_TEST_STOP";
const STOPPED: i32 = 43;

/// The child stops without running destructors, including for temp files
/// and locks. Its parent inspects the actual directory after the exit.
#[test]
fn interrupted_child() {
    let Ok(stop) = std::env::var(STOP) else {
        return;
    };
    let path = PathBuf::from(std::env::var_os("APOCHROMATIC_LINUX_TEST_FILE").unwrap());
    let end = || std::process::exit(STOPPED);
    if stop == "recover" {
        recover_with(Some(&path), &mut |step| {
            if step == Step::Moved {
                end()
            }
        });
        panic!("no recovery move");
    }
    let gap = matches!(stop.as_str(), "gap" | "identical");
    NO_FLAGS.set(gap);
    let mut original = Original::of(&path);
    let mut rollback = false;
    let result = original.replace_while(&path, b"inside", &mut |step| match step {
        Step::Staged if stop == "staged" => end(),
        Step::Checked if matches!(stop.as_str(), "outside" | "rollback" | "third") => {
            fs::write(&path, b"theirs").unwrap();
        }
        Step::Swapped if matches!(stop.as_str(), "saved" | "outside") => end(),
        Step::PuttingBack => {
            rollback = true;
            if stop == "third" {
                fs::write(&path, b"third!").unwrap();
            }
        }
        Step::Moved if gap || rollback => end(),
        _ => {}
    });
    panic!("{stop} never reached: {result:?}");
}

fn interrupt(path: &Path, stop: &str) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "atomic::linux::tests::interrupted_child",
            "--nocapture",
        ])
        .env("APOCHROMATIC_LINUX_TEST_FILE", path)
        .env(JOURNAL, directory().unwrap())
        .env(STOP, stop)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(STOPPED), "{stop} {output:?}");
}

#[test]
fn restarting_recovers_displaced_files_and_complete_edits_once() {
    for stop in [
        "staged",
        "saved",
        "gap",
        "identical",
        "outside",
        "rollback",
        "third",
        "recover",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(
            &path,
            if stop == "identical" {
                b"inside"
            } else {
                b"opened"
            },
        )
        .unwrap();
        if stop == "recover" {
            interrupt(&path, "outside");
        }
        interrupt(&path, stop);
        if matches!(stop, "rollback" | "third" | "gap" | "identical" | "recover") {
            assert!(!path.exists(), "{stop}");
        }
        recover(None);
        recover(Some(&path));
        let expected = match stop {
            "staged" | "gap" => b"opened",
            "saved" | "identical" => b"inside",
            "third" => b"third!",
            _ => b"theirs",
        };
        assert_eq!(fs::read(&path).unwrap(), expected, "{stop}");
        let done = recovered(&path).unwrap_or_else(|| panic!("no notice after {stop}"));
        assert_eq!(done.finished, matches!(stop, "saved" | "identical"));
        if !done.finished {
            let (label, contents) = if stop == "third" {
                ("other version", b"theirs")
            } else {
                ("recovered", b"inside")
            };
            let other = dir.path().join(format!("doc ({label}).pdf"));
            assert_eq!(fs::read(&other).unwrap(), contents);
            assert_eq!(done.aside, [other]);
        }
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            1 + done.aside.len()
        );
        assert_eq!(fs::read_dir(directory().unwrap()).unwrap().count(), 0);
        assert!(recovered(&path).is_none());
    }
}

#[test]
fn opening_waits_for_startup_to_put_back_only_this_document() {
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let notes = directory().unwrap();
    let path = dir.path().join("doc.pdf");
    let unrelated = dir.path().join("other.pdf");
    fs::write(&path, b"opened").unwrap();
    interrupt(&path, "outside");
    let (ready, opening) = mpsc::channel();
    let (send, receive) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut started = false;
        recover_with(None, &mut |step| {
            if started || step != Step::Moved {
                return;
            }
            started = true;
            assert!(!path.exists());
            recover(Some(&unrelated));
            scope.spawn(|| {
                ready.send(()).unwrap();
                recover_in(&notes, Some(&path), &mut |_| {});
                send.send(fs::read(&path)).unwrap();
            });
            opening.recv().unwrap();
            assert!(
                matches!(
                    receive.recv_timeout(Duration::from_millis(100)),
                    Err(mpsc::RecvTimeoutError::Timeout)
                ),
                "open returned while the name was empty"
            );
        });
        assert!(started);
        assert_eq!(
            receive
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap(),
            b"theirs"
        );
    });
    assert!(recovered(&path).is_some());
}

#[test]
fn a_writer_in_the_fallback_gap_keeps_the_name() {
    NO_FLAGS.set(true);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.pdf");
    let taken = dir.path().join("doc (other version).pdf");
    fs::write(&taken, b"keep").unwrap();
    fs::write(&path, b"opened").unwrap();
    let mut original = Original::of(&path);
    original.replace(&path, b"first!").unwrap();
    let mut intervened = false;
    let result = original.replace_while(&path, b"inside", &mut |step| match step {
        Step::Checked => fs::write(&path, b"theirs").unwrap(),
        Step::Moved if !intervened => {
            assert!(!path.exists());
            fs::write(&path, b"third!").unwrap();
            intervened = true;
        }
        _ => {}
    });
    assert!(intervened && result.is_err());
    assert!(original.set_aside());
    assert_eq!(original.changed(), Some(Changed::Modified));
    assert_eq!(fs::read(&path).unwrap(), b"third!");
    assert_eq!(fs::read(&taken).unwrap(), b"keep");
    assert_eq!(
        fs::read(dir.path().join("doc (other version) 2.pdf")).unwrap(),
        b"theirs"
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn a_retry_recognizes_our_install_even_when_the_folder_sync_failed() {
    for outside in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.pdf");
        fs::write(&path, b"opened").unwrap();
        let mut original = Original::of(&path);
        original.replace(&path, b"first!").unwrap();
        FAIL_PARENT_SYNC.set(true);
        let error = original.replace(&path, b"second").unwrap_err();
        assert!(error.to_string().contains("folder sync"));
        assert_eq!(original.changed(), None);
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::read_dir(directory().unwrap()).unwrap().count(), 0);
        if outside {
            fs::write(&path, b"theirs").unwrap();
            assert!(original.replace(&path, b"third!").is_err());
            assert_eq!(original.changed(), Some(Changed::Modified));
            assert_eq!(fs::read(&path).unwrap(), b"theirs");
        } else {
            original.replace(&path, b"third!").unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"third!");
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn a_failed_record_leaves_the_pdf_alone_and_the_draft_can_be_retried() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("doc.pdf");
    fs::write(&path, b"opened").unwrap();
    let mut original = Original::of(&path);
    let notes = directory().unwrap();
    fs::write(&notes, b"occupied").unwrap();
    let saved = original.replace_while(&path, b"inside", &mut |_| panic!("already staged"));
    assert!(saved.unwrap_err().to_string().contains("recovery note"));
    assert_eq!(original.changed(), None);
    assert_eq!(fs::read(&path).unwrap(), b"opened");
    assert_eq!(fs::read(&notes).unwrap(), b"occupied");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    fs::remove_file(&notes).unwrap();
    original.replace(&path, b"inside").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"inside");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn a_start_during_staging_does_nothing_and_a_half_write_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .join(OsString::from_vec(b"doc-\xff.pdf".to_vec()));
    fs::write(&path, b"opened").unwrap();
    let process = std::process::id();
    let number = temp_number();
    let f = Files::new(absolute(&path).unwrap(), process, number);
    fs::create_dir(&f.folder).unwrap();
    let save = Save {
        path: f.path.as_os_str().as_bytes().to_vec(),
        process,
        number,
        // Device and inode numbers have changed on remount.
        folder: [[0; 8]; 2],
        token: [7; 16],
        known: Version::new(6, checksum(b"opened")),
        ours: Version::new(6, checksum(b"inside")),
    };
    File::create_new(save.marker(&f)).unwrap();
    let (note, held) = save.record().unwrap();
    fs::write(&f.writing, b"ins").unwrap();
    recover(Some(&path));
    assert!(note.exists() && f.writing.exists());
    drop(held);
    let away = dir.path().join("moved");
    fs::rename(&f.folder, &away).unwrap();
    recover(None);
    assert!(note.exists(), "an offline drive may still need recovery");
    fs::create_dir(&f.folder).unwrap();
    fs::write(&f.writing, b"other").unwrap();
    recover(None);
    assert_eq!(fs::read(&f.writing).unwrap(), b"other");
    fs::rename(&f.folder, dir.path().join("other")).unwrap();
    fs::rename(away, &f.folder).unwrap();
    recover(None);
    assert!(!f.folder.exists() && !note.exists());
    assert_eq!(fs::read(&path).unwrap(), b"opened");
    assert!(recovered(&path).is_none());

    // If all bytes were written, even an unrecognised checksum must
    // leave a separate copy. The original stays at its own path.
    fs::create_dir(&f.folder).unwrap();
    File::create_new(save.marker(&f)).unwrap();
    drop(save.record().unwrap());
    fs::write(&f.writing, b"edited").unwrap();
    recover(None);
    let done = recovered(&path).unwrap();
    assert_eq!(done.aside.len(), 1);
    assert_eq!(fs::read(&done.aside[0]).unwrap(), b"edited");
    assert_eq!(fs::read(&path).unwrap(), b"opened");
    assert!(!f.folder.exists() && !note.exists());
}
