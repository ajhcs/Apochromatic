//! Times the first edit of a PDF, which takes a private copy, and the next.
//! Usage: cargo run --release -p apochromatic-pdf --example edit_bench -- <file.pdf>

use std::sync::Arc;
use std::time::Instant;

use apochromatic_pdf::annotation::{Annotation, Kind, new_id};
use apochromatic_pdf::geometry::Rect;
use apochromatic_pdf::mupdf_engine::MupdfEngine;
use apochromatic_pdf::worker::{DocumentHandle, Edit, flatten};
use futures::executor::block_on;

fn main() {
    let path = std::env::args_os()
        .nth(1)
        .expect("usage: edit_bench <file.pdf>");
    let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.into());
    flatten(block_on(opened)).expect("open");
    flatten(block_on(handle.display(0))).expect("page");
    let time = |name: &str, step: &dyn Fn()| {
        let start = Instant::now();
        step();
        println!("{name}: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    };
    time("private copy", &|| {
        flatten(block_on(handle.secure())).expect("copy")
    });
    for name in ["first edit", "second edit"] {
        time(name, &|| {
            let area = Rect::new(20.0, 20.0, 40.0, 40.0);
            let note = Annotation::new(new_id(), Kind::Note, area);
            flatten(block_on(handle.edit(0, Edit::Add(note, None)))).expect("edit");
        });
    }
}
