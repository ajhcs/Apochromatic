//! Opening a PDF whose last save was cut off, in an app folder of its own.
#![cfg(windows)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use apochromatic_pdf::mupdf_engine::MupdfEngine;
use apochromatic_pdf::worker::{DocumentHandle, Opened};
use apochromatic_store::journal::recovered;

const FOLDER: &str = "APOCHROMATIC_INTERRUPTED";

/// The app looks for its folder in the environment.
#[test]
fn opening_finds_a_pdf_that_lost_its_name() {
    if let Some(folder) = std::env::var_os(FOLDER) {
        return open(&PathBuf::from(folder));
    }
    let dir = tempfile::tempdir().unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "opening_finds_a_pdf_that_lost_its_name"])
        .env(FOLDER, dir.path())
        .env("APPDATA", dir.path())
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success(), "{output}");
}

fn open(folder: &Path) {
    let data = apochromatic_store::paths::data_dir().unwrap();
    assert!(data.starts_with(folder));
    let path = folder.join("doc.pdf");
    let new = folder.join(".doc.pdf.apochromatic-7-1.tmp");
    std::fs::write(&new, common::navigation_fixture()).unwrap();
    std::fs::create_dir_all(data.join("saving")).unwrap();
    let contents = "{ size = 0, sum = '0' }";
    let note = format!(
        "format = 0\nprobe = ''\npath = '{}'\nprocess = 7\nnumbers = [1, 2, 3, 4]\n\
         known = {contents}\nours = {contents}\n",
        path.display()
    );
    let place = data.join("saving").join("7-5.toml");
    std::fs::write(&place, note).unwrap();
    let (_handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
    let opened = futures::executor::block_on(opened).unwrap();
    assert!(matches!(opened, Ok(Opened::Ready(_))));
    assert!(path.exists() && !new.exists() && !place.exists());
    assert!(recovered(&path).unwrap().finished);
}
