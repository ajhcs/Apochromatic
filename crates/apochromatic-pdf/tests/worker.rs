//! The document thread and render pool.

mod common;

use std::sync::Arc;

use apochromatic_pdf::engine::{Bitmap, Engine, Error, LinkTarget, PageDisplay};
use apochromatic_pdf::geometry::{PixelRect, Quad, Size};
use apochromatic_pdf::mupdf_engine::MupdfEngine;
use apochromatic_pdf::text::TextLayout;
use apochromatic_pdf::worker::{DocumentHandle, Opened, RenderPool, SearchEvent, Ticket, flatten};
use futures::StreamExt;
use futures::executor::block_on;

fn engine() -> Arc<dyn Engine> {
    Arc::new(MupdfEngine)
}

fn fixture(dir: &tempfile::TempDir, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.path().join("fixture.pdf");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn open_ready(dir: &tempfile::TempDir) -> (DocumentHandle, apochromatic_pdf::worker::DocumentInfo) {
    let (handle, opened) =
        DocumentHandle::open(engine(), fixture(dir, &common::navigation_fixture()));
    match flatten(block_on(opened)).unwrap() {
        Opened::Ready(info) => (handle, info),
        Opened::NeedsPassword => panic!("fixture is not encrypted"),
    }
}

#[test]
fn opens_with_layout_info() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, info) = open_ready(&dir);
    assert_eq!(
        info.page_sizes,
        vec![
            Size::new(612.0, 792.0),
            Size::new(842.0, 595.0),
            Size::new(792.0, 612.0)
        ]
    );
    assert_eq!(info.page_labels[1].as_deref(), Some("ii"));
    assert!(info.outline.is_empty(), "loaded separately");
    assert!(info.has_outline);
    assert_eq!(flatten(block_on(handle.outline())).unwrap().len(), 2);
    let links = flatten(block_on(handle.links(0))).unwrap();
    assert!(
        links
            .iter()
            .any(|link| matches!(link.target, LinkTarget::Page { index: 1, .. }))
    );
}

#[test]
fn renders_on_the_pool() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let pool = RenderPool::new(2);
    let display = flatten(block_on(handle.display(0))).unwrap();
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 306,
        height: 396,
    };
    let bitmap = flatten(block_on(pool.render(
        Arc::clone(&display),
        0.5,
        area,
        0,
        Ticket::new(),
    )))
    .unwrap();
    assert_eq!((bitmap.width, bitmap.height), (306, 396));
    let text = flatten(block_on(pool.text(display, 0, Ticket::new()))).unwrap();
    let all = text.all().unwrap();
    assert!(text.text(all).starts_with("Hello world"));
}

/// A page whose drawing says when it starts and then waits for a word.
struct Held(
    std::sync::mpsc::Sender<()>,
    std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
);

impl PageDisplay for Held {
    fn size(&self) -> Size {
        Size {
            width: 1.0,
            height: 1.0,
        }
    }

    fn search(&self, _: &str) -> Result<Vec<Quad>, Error> {
        Ok(Vec::new())
    }

    fn render(&self, _: f32, _: PixelRect) -> Result<Bitmap, Error> {
        self.0.send(()).unwrap();
        self.1.lock().unwrap().recv().unwrap();
        Err(Error::Engine("held".into()))
    }

    fn text(&self) -> Result<TextLayout, Error> {
        Err(Error::Engine("held".into()))
    }
}

#[test]
fn a_pool_let_go_ends_its_threads_and_drops_what_waits() {
    let (begun, begins) = std::sync::mpsc::channel();
    let (go_on, held) = std::sync::mpsc::channel();
    let page: Arc<dyn PageDisplay> = Arc::new(Held(begun, std::sync::Mutex::new(held)));
    let freed = Arc::downgrade(&page);
    let pool = RenderPool::new(1);
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    let running = pool.render(Arc::clone(&page), 1.0, area, 0, Ticket::new());
    begins.recv().unwrap();
    let waiting = pool.render(Arc::clone(&page), 1.0, area, 0, Ticket::new());
    drop(page);
    drop(pool);
    assert!(block_on(waiting).is_err(), "it was done or still waits");
    go_on.send(()).unwrap();
    assert!(block_on(running).unwrap().is_err());
    // The thread lets go of the page, and ends, right after it answered.
    for _ in 0..500 {
        if freed.upgrade().is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("a thread still holds the page");
}

#[test]
fn cancelled_jobs_resolve_as_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let pool = RenderPool::new(1);
    let display = flatten(block_on(handle.display(0))).unwrap();
    let ticket = Ticket::new();
    ticket.cancel();
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 10,
        height: 10,
    };
    assert!(block_on(pool.render(display, 1.0, area, 0, ticket)).is_err());
}

type Gate = Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>;

/// A page whose render waits until the gate opens, then records its name.
struct GatedPage {
    name: &'static str,
    gate: Gate,
    rendered: Arc<std::sync::Mutex<Vec<&'static str>>>,
}

impl PageDisplay for GatedPage {
    fn size(&self) -> Size {
        Size::new(1.0, 1.0)
    }

    fn render(&self, _: f32, _: PixelRect) -> apochromatic_pdf::engine::Result<Bitmap> {
        let (open, changed) = &*self.gate;
        let mut open = open.lock().unwrap();
        while !*open {
            open = changed.wait(open).unwrap();
        }
        drop(open);
        self.rendered.lock().unwrap().push(self.name);
        Ok(Bitmap {
            width: 1,
            height: 1,
            pixels: vec![255; 4],
        })
    }

    fn text(&self) -> apochromatic_pdf::engine::Result<TextLayout> {
        Ok(TextLayout::default())
    }

    fn search(&self, _: &str) -> apochromatic_pdf::engine::Result<Vec<Quad>> {
        Ok(Vec::new())
    }
}

#[test]
fn higher_priority_jobs_run_first() {
    let pool = RenderPool::new(1);
    let gate: Gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let rendered = Arc::new(std::sync::Mutex::new(Vec::new()));
    let page = |name| {
        Arc::new(GatedPage {
            name,
            gate: Arc::clone(&gate),
            rendered: Arc::clone(&rendered),
        })
    };
    let area = PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };

    let blocker = pool.render(page("blocker"), 1.0, area, 0, Ticket::new());
    // Wait until the only worker is inside the blocker, so the next two queue.
    while !pool.is_idle_queue() {
        std::thread::yield_now();
    }
    let low = pool.render(page("low"), 1.0, area, 9, Ticket::new());
    let high = pool.render(page("high"), 1.0, area, 1, Ticket::new());
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    for receiver in [blocker, low, high] {
        block_on(receiver).unwrap().unwrap();
    }
    assert_eq!(*rendered.lock().unwrap(), vec!["blocker", "high", "low"]);
}

#[test]
fn search_streams_matches_per_page() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let events: Vec<SearchEvent> = block_on(handle.search("page".into(), Ticket::new()).collect());
    let pages: Vec<usize> = events
        .iter()
        .filter_map(|event| match event {
            SearchEvent::Matches { page, quads } => {
                let original: &[Quad] = quads;
                assert!(!original.is_empty());
                Some(*page)
            }
            _ => None,
        })
        .collect();
    assert_eq!(pages, vec![1, 2]);
    assert_eq!(events.last(), Some(&SearchEvent::Finished));
    assert!(events.contains(&SearchEvent::Progress {
        searched: 3,
        total: 3
    }));
}

#[test]
fn grouped_find_and_quad_search_agree_but_only_search_reports_page_counts() {
    use apochromatic_pdf::worker::FindEvent;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let flat = block_on(
        handle
            .search("page".into(), Ticket::new())
            .collect::<Vec<_>>(),
    );
    let grouped = block_on(
        handle
            .find("page".into(), Ticket::new())
            .collect::<Vec<_>>(),
    );
    assert_eq!(grouped.last(), Some(&FindEvent::Finished));
    assert_eq!(grouped.len(), 3);
    let batches = block_on(
        handle
            .find_batches("page".into(), Ticket::new())
            .collect::<Vec<_>>(),
    );
    assert_eq!(batches.into_iter().flatten().collect::<Vec<_>>(), grouped);
    let mut groups = grouped.iter();
    for event in flat {
        if let SearchEvent::Matches { page, quads } = event {
            let Some(FindEvent::Matches { page: found, hits }) = groups.next() else {
                panic!("missing matching page");
            };
            assert_eq!(page, *found);
            assert_eq!(
                quads.iter().map(|q| q.bounds()).collect::<Vec<_>>(),
                hits.iter().flat_map(|h| h.rectangles()).collect::<Vec<_>>()
            );
        }
    }
    assert_eq!(groups.next(), Some(&FindEvent::Finished));
    assert_eq!(groups.next(), None);
}

#[test]
fn a_new_search_replaces_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let first = handle.search("page".into(), Ticket::new());
    let second = handle.search("hello".into(), Ticket::new());
    let second_events: Vec<SearchEvent> = block_on(second.collect());
    assert!(matches!(
        second_events.first(),
        Some(SearchEvent::Matches { page: 0, .. })
    ));
    let first_events: Vec<SearchEvent> = block_on(first.collect());
    assert!(
        !first_events.contains(&SearchEvent::Finished),
        "replaced search never finishes"
    );
}

#[test]
fn password_flow() {
    use mupdf::pdf::{PdfDocument, PdfWriteOptions, document::Encryption};
    let source = PdfDocument::from_bytes(&common::navigation_fixture()).unwrap();
    let mut options = PdfWriteOptions::default();
    options
        .set_encryption(Encryption::Aes256)
        .set_user_password("secret")
        .set_owner_password("owner");
    let mut bytes = Vec::new();
    source.write_to_with_options(&mut bytes, options).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let (handle, opened) = DocumentHandle::open(engine(), fixture(&dir, &bytes));
    assert_eq!(flatten(block_on(opened)).unwrap(), Opened::NeedsPassword);
    assert_eq!(
        flatten(block_on(handle.authenticate("nope".into()))).unwrap(),
        None
    );
    let info = flatten(block_on(handle.authenticate("secret".into())))
        .unwrap()
        .unwrap();
    assert_eq!(info.page_sizes.len(), 3);
}

#[test]
fn open_errors_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (_handle, opened) = DocumentHandle::open(engine(), dir.path().join("missing.pdf"));
    assert!(flatten(block_on(opened)).is_err());
}

/// Every `startxref` and `/Prev` offset points at a cross-reference table
/// or stream, so readers need no repair.
fn assert_xref_chain_intact(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let mut offsets: Vec<usize> = Vec::new();
    for (index, _) in text.match_indices("startxref") {
        let rest = text[index + "startxref".len()..].trim_start();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        offsets.push(digits.parse().unwrap());
    }
    // Only trailers: outline items have /Prev entries too.
    for (index, _) in text.match_indices("trailer") {
        let trailer = &text[index..];
        let trailer = &trailer[..trailer.find("startxref").unwrap_or(trailer.len())];
        if let Some(position) = trailer.find("/Prev") {
            let rest = trailer[position + "/Prev".len()..].trim_start();
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            offsets.push(digits.parse().unwrap());
        }
    }
    assert!(!offsets.is_empty());
    for offset in offsets {
        let at = &bytes[offset..(offset + 20).min(bytes.len())];
        let at = String::from_utf8_lossy(at);
        assert!(
            at.starts_with("xref") || at.split_whitespace().nth(2) == Some("obj"),
            "offset {offset} points at {at:?}"
        );
    }
}

#[test]
fn failed_comment_batches_restore_every_earlier_page() {
    use apochromatic_pdf::annotation::{Annotation, Kind, new_id};
    use apochromatic_pdf::geometry::Rect;
    use apochromatic_pdf::worker::CommentAction;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let note = || Annotation::new(new_id(), Kind::Note, Rect::new(52., 74., 72., 94.));
    let a = note();
    let b = note();
    let all = || flatten(block_on(handle.all_annotations())).unwrap();
    let before = all();
    let send = |action, last| {
        let changes = vec![(0, a.clone()), (last, b.clone())];
        flatten(block_on(handle.comments(action, changes.into())))
    };
    assert!(send(CommentAction::Add, 8).is_err());
    assert_eq!(all(), before);
    send(CommentAction::Add, 2).unwrap();
    let saved = all();
    assert_ne!(saved, before);
    assert!(send(CommentAction::Remove, 8).is_err());
    assert_eq!(all(), saved);
    send(CommentAction::Remove, 2).unwrap();
    assert_eq!(all(), before);
}

#[test]
fn repeated_saves_stay_valid_and_keep_every_edit() {
    use apochromatic_pdf::annotation::{Annotation, Kind, new_id};
    use apochromatic_pdf::geometry::Rect;
    use apochromatic_pdf::worker::Edit;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let path = dir.path().join("fixture.pdf");
    let mut ids = Vec::new();
    for round in 0..3 {
        let annotation = Annotation::new(
            new_id(),
            Kind::Square,
            Rect::new(
                10.0 + round as f32 * 60.0,
                10.0,
                50.0 + round as f32 * 60.0,
                50.0,
            ),
        );
        ids.push(annotation.id.clone());
        flatten(block_on(handle.edit(0, Edit::Add(annotation, None)))).unwrap();
        let target = path.clone();
        flatten(block_on(handle.save(Box::new(move |bytes| {
            std::fs::write(&target, bytes).map_err(|error| error.to_string())
        }))))
        .unwrap();
        assert_xref_chain_intact(&std::fs::read(&path).unwrap());
    }
    let reopened = MupdfEngine.open(&path).unwrap();
    let found: Vec<String> = reopened
        .annotations(0)
        .unwrap()
        .into_iter()
        .map(|annotation| annotation.id)
        .collect();
    for id in &ids {
        assert!(found.contains(id), "{id} lost, found {found:?}");
    }
    // Edits after a save still land in the document.
    let markup = flatten(block_on(handle.markup(0))).unwrap();
    assert_eq!(
        markup
            .annotations
            .iter()
            .filter(|annotation| annotation.kind == Kind::Square)
            .count(),
        3
    );
}

/// The file keeps its bytes when a write fails. The next save writes the
/// change once, whether or not there was another edit in between.
#[test]
fn a_failed_write_loses_nothing_and_leaves_a_valid_file_after_the_next_save() {
    use apochromatic_pdf::annotation::{Annotation, Kind, new_id};
    use apochromatic_pdf::geometry::Rect;
    use apochromatic_pdf::worker::Edit;
    for edits in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _) = open_ready(&dir);
        let path = dir.path().join("fixture.pdf");
        let original = std::fs::read(&path).unwrap();
        let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(20.0, 20.0, 40.0, 40.0));
        note.contents = "first".into();
        flatten(block_on(handle.edit(0, Edit::Add(note.clone(), None)))).unwrap();
        let fail = || flatten(block_on(handle.save(Box::new(|_| Err("full".into())))));
        assert!(fail().is_err());
        for edit in 0..edits {
            note.contents = format!("revised {edit}");
            flatten(block_on(handle.edit(0, Edit::Update(note.clone(), None)))).unwrap();
            assert!(fail().is_err());
        }
        assert!(fail().is_err(), "a save that never succeeded is not done");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        for _ in 0..2 {
            let target = path.clone();
            flatten(block_on(handle.save(Box::new(move |bytes| {
                std::fs::write(&target, bytes).map_err(|error| error.to_string())
            }))))
            .unwrap();
            let saved = std::fs::read(&path).unwrap();
            assert!(saved.starts_with(&original), "saved incrementally");
            assert_xref_chain_intact(&saved);
            let found = MupdfEngine.open(&path).unwrap().annotations(0).unwrap();
            let found: Vec<_> = found.iter().filter(|mark| mark.id == note.id).collect();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].contents, note.contents);
        }
        flatten(block_on(
            handle.save(Box::new(|_| panic!("nothing to save"))),
        ))
        .unwrap();
    }
}

/// Opens files, but nothing a save returned.
#[derive(Default)]
struct Forgetful(std::sync::atomic::AtomicBool);

impl Engine for Forgetful {
    fn open(
        &self,
        path: &std::path::Path,
    ) -> apochromatic_pdf::engine::Result<Box<dyn apochromatic_pdf::engine::Document>> {
        MupdfEngine.open(path)
    }

    fn open_copy(
        &self,
        path: &std::path::Path,
    ) -> apochromatic_pdf::engine::Result<Box<dyn apochromatic_pdf::engine::Document>> {
        // The first is of the file as it was opened.
        match self.0.swap(true, std::sync::atomic::Ordering::Relaxed) {
            false => MupdfEngine.open_copy(path),
            true => Err(Error::Open("gone".into())),
        }
    }

    fn open_bytes(
        &self,
        _: &[u8],
    ) -> apochromatic_pdf::engine::Result<Box<dyn apochromatic_pdf::engine::Document>> {
        Err(Error::Open("gone".into()))
    }
}

fn note(contents: &str) -> apochromatic_pdf::annotation::Annotation {
    use apochromatic_pdf::annotation::{Annotation, Kind, new_id};
    use apochromatic_pdf::geometry::Rect;
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(20.0, 20.0, 40.0, 40.0));
    note.contents = contents.into();
    note
}

fn notes(path: &std::path::Path, password: Option<&str>) -> Vec<String> {
    let mut document = MupdfEngine.open(path).unwrap();
    if let Some(password) = password {
        assert!(document.needs_password() && document.authenticate(password));
    }
    let marks = document.annotations(0).unwrap();
    let mut notes: Vec<_> = marks.into_iter().map(|mark| mark.contents).collect();
    notes.retain(|contents| !contents.is_empty());
    notes.sort();
    notes
}

fn write_to(path: &std::path::Path) -> apochromatic_pdf::worker::Writer {
    let path = path.to_owned();
    Box::new(move |bytes| std::fs::write(&path, bytes).map_err(|error| error.to_string()))
}

#[test]
fn a_version_saved_over_ours_leaves_the_edits_for_a_copy() {
    use apochromatic_pdf::worker::Edit;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let path = dir.path().join("fixture.pdf");
    let copy = dir.path().join("copy.pdf");
    let outside = common::navigation_fixture();
    flatten(block_on(handle.edit(0, Edit::Add(note("inside"), None)))).unwrap();
    let theirs = (path.clone(), outside.clone());
    let write: apochromatic_pdf::worker::Writer = Box::new(move |bytes| {
        std::fs::write(&theirs.0, bytes).unwrap();
        std::fs::remove_file(&theirs.0).unwrap();
        std::fs::write(&theirs.0, &theirs.1).map_err(|error| error.to_string())
    });
    assert!(
        flatten(block_on(
            handle.save_confirmed(write, Box::new(|| Err("replaced".into())))
        ))
        .is_err()
    );
    // Later edits build on ours, not on theirs.
    flatten(block_on(handle.edit(0, Edit::Add(note("later"), None)))).unwrap();
    flatten(block_on(handle.save_copy(write_to(&copy)))).unwrap();
    assert_eq!(notes(&copy, None), ["inside", "later"]);
    assert_xref_chain_intact(&std::fs::read(&copy).unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), outside);
    // They are still not in the original.
    let refuse = || flatten(block_on(handle.save(Box::new(|_| Err("changed".into())))));
    assert!(refuse().is_err() && refuse().is_err());
}

/// Everything about each page that a reader would notice.
fn look(path: &std::path::Path) -> Vec<String> {
    let document = MupdfEngine.open(path).unwrap();
    let pages = 0..document.page_count().unwrap();
    pages
        .map(|page| {
            let display = document.display(page).unwrap();
            let size = display.size();
            let area = PixelRect {
                x: 0,
                y: 0,
                width: size.width as u32,
                height: size.height as u32,
            };
            let pixels = display.render(1.0, area).unwrap().pixels;
            let mut sum = std::hash::DefaultHasher::new();
            std::hash::Hash::hash(&pixels, &mut sum);
            let marks = document.annotations(page).unwrap();
            let marks: Vec<_> = marks
                .iter()
                .map(|mark| (&mark.kind, &mark.contents, mark.rect))
                .collect();
            let fields = document.fields(page).unwrap();
            let fields: Vec<_> = fields
                .iter()
                .map(|field| (&field.name, &field.value, field.rect))
                .collect();
            let text = display.text().unwrap();
            let sum = std::hash::Hasher::finish(&sum);
            format!("{size:?} {sum} {marks:?} {fields:?} {text:?}")
        })
        .collect()
}

/// Edits of every kind, around a save that succeeds.
fn work_on(path: &std::path::Path, meanwhile: impl FnOnce()) -> DocumentHandle {
    use apochromatic_pdf::annotation::{Annotation, Kind, new_id};
    use apochromatic_pdf::geometry::{Point, Rect};
    use apochromatic_pdf::worker::{CommentAction, Edit, PageEdit};
    let (handle, opened) = DocumentHandle::open(engine(), path.to_owned());
    flatten(block_on(opened)).unwrap();
    let add = |page, mark| flatten(block_on(handle.edit(page, Edit::Add(mark, None)))).unwrap();
    let bytes = Arc::new(common::navigation_fixture());
    let insert = PageEdit::Insert { at: 1, bytes };
    flatten(block_on(handle.pages(insert))).unwrap();
    add(0, note("earlier"));
    flatten(block_on(handle.save(write_to(path)))).unwrap();
    meanwhile();
    let line = vec![Point::new(300.0, 300.0), Point::new(400.0, 380.0)];
    let area = Rect::new(300.0, 300.0, 400.0, 380.0);
    add(0, Annotation::new(new_id(), Kind::Ink(vec![line]), area));
    let fields = flatten(block_on(handle.markup(0))).unwrap().fields;
    let id = fields.iter().find(|field| field.name == "name").unwrap().id;
    let value = "Filled in".into();
    flatten(block_on(handle.edit(0, Edit::SetField { id, value }))).unwrap();
    let order = PageEdit::Reorder(vec![2, 0, 3, 1]);
    flatten(block_on(handle.pages(order))).unwrap();
    let targets = Arc::from(vec![(0, note("inside")), (3, note("there too"))]);
    flatten(block_on(handle.comments(CommentAction::Add, targets))).unwrap();
    handle
}

#[test]
fn a_copy_is_the_document_as_edited_whatever_was_written_over_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let expected = dir.path().join("expected.pdf");
    let path = fixture(&dir, &common::form_fixture());
    flatten(block_on(
        work_on(&path, || {}).save_copy(write_to(&expected)),
    ))
    .unwrap();
    let expected = look(&expected);
    assert_eq!(expected.len(), 4);
    let swap = |from: &'static [u8], to: &'static [u8]| {
        move |mut bytes: Vec<u8>| {
            let at = bytes.windows(from.len()).position(|part| part == from);
            let at = at.unwrap();
            bytes[at..at + from.len()].copy_from_slice(to);
            bytes
        }
    };
    let rewritten = |bytes: Vec<u8>| {
        let mut document = MupdfEngine.open_bytes(&bytes).unwrap();
        document.move_page(0, 3).unwrap();
        document.add_annotation(1, &note("outside"), None).unwrap();
        let mut options = mupdf::pdf::PdfWriteOptions::default();
        options.set_garbage_level(4).set_compress(true);
        let bytes = document.save().unwrap();
        let mut whole = Vec::new();
        let document = mupdf::pdf::PdfDocument::from_bytes(&bytes).unwrap();
        document.write_to_with_options(&mut whole, options).unwrap();
        whole
    };
    type Change = Box<dyn Fn(Vec<u8>) -> Vec<u8>>;
    let changes: [(&str, Change); 5] = [
        ("a mark", Box::new(swap(b"earlier", b"outside"))),
        ("a page", Box::new(swap(b"Annotate this", b"Replaced that"))),
        ("as many pages", Box::new(rewritten)),
        ("another", Box::new(|_| common::navigation_fixture())),
        ("nothing", Box::new(|_| Vec::new())),
    ];
    for (name, change) in &changes {
        for late in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = fixture(&dir, &common::form_fixture());
            let copy = dir.path().join("copy.pdf");
            let write_over = || {
                let time = std::fs::metadata(&path).unwrap().modified().unwrap();
                let outside = change(std::fs::read(&path).unwrap());
                std::fs::write(&path, &outside).unwrap();
                let file = std::fs::File::options().write(true).open(&path);
                file.unwrap().set_modified(time).unwrap();
            };
            let handle = work_on(&path, || {
                if !late {
                    write_over();
                }
            });
            if late {
                write_over();
            }
            let outside = std::fs::read(&path).unwrap();
            for _ in 0..2 {
                let failed = flatten(block_on(handle.save(Box::new(|_| Err("changed".into())))));
                assert!(matches!(failed, Err(Error::Write(_))), "{name} {failed:?}");
            }
            flatten(block_on(handle.save_copy(write_to(&copy)))).unwrap();
            assert_eq!(look(&copy), expected, "{name}, late: {late}");
            assert_xref_chain_intact(&std::fs::read(&copy).unwrap());
            assert_eq!(std::fs::read(&path).unwrap(), outside, "{name}");
        }
    }
}

/// Windows has the whole file in memory from the start.
#[cfg(not(windows))]
#[test]
fn a_version_gone_before_the_first_edit_takes_none() {
    use apochromatic_pdf::worker::{CommentAction, Edit, PageEdit};
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let path = dir.path().join("fixture.pdf");
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    let mut outside = std::fs::read(&path).unwrap();
    let at = outside.windows(5).position(|part| part == b"Hello");
    outside[at.unwrap()..][..5].copy_from_slice(b"Other");
    std::fs::write(&path, &outside).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(time).unwrap();
    for _ in 0..2 {
        let secured = flatten(block_on(handle.secure()));
        assert!(matches!(secured, Err(Error::Overwritten)), "{secured:?}");
        let edit = flatten(block_on(handle.edit(0, Edit::Add(note("inside"), None))));
        assert!(matches!(edit, Err(Error::Overwritten)));
        let targets = Arc::from(vec![(0, note("inside"))]);
        let comment = flatten(block_on(handle.comments(CommentAction::Add, targets)));
        assert!(matches!(comment, Err(Error::Overwritten)));
        let removed = flatten(block_on(handle.pages(PageEdit::Remove(vec![0]))));
        assert!(matches!(removed, Err(Error::Overwritten)));
        let copy = flatten(block_on(
            handle.save_copy(Box::new(|_| panic!("a mixture"))),
        ));
        assert!(matches!(copy, Err(Error::Overwritten)));
        let save = handle.save(Box::new(|_| panic!("nothing to save")));
        flatten(block_on(save)).unwrap();
    }
    assert_eq!(std::fs::read(&path).unwrap(), outside);
}

#[test]
fn a_version_replaced_or_renamed_before_the_first_edit_still_takes_it() {
    use apochromatic_pdf::worker::Edit;
    for replaced in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (handle, _) = open_ready(&dir);
        let path = dir.path().join("fixture.pdf");
        let copy = dir.path().join("copy.pdf");
        std::fs::rename(&path, dir.path().join("moved.pdf")).unwrap();
        if replaced {
            std::fs::remove_file(dir.path().join("moved.pdf")).unwrap();
            std::fs::write(&path, common::form_fixture()).unwrap();
        }
        flatten(block_on(handle.edit(0, Edit::Add(note("inside"), None)))).unwrap();
        flatten(block_on(handle.save_copy(write_to(&copy)))).unwrap();
        assert_eq!(notes(&copy, None), ["inside"]);
        let copy = MupdfEngine.open(&copy).unwrap();
        assert_eq!(copy.page_count().unwrap(), 3);
    }
}

/// Only Windows lets a program keep others out of a file.
#[cfg(windows)]
#[test]
fn a_file_held_right_after_the_write_is_not_called_replaced() {
    use apochromatic_pdf::worker::Edit;
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let path = dir.path().join("fixture.pdf");
    let original = handle.original();
    let holder = Arc::new(std::sync::Mutex::new(None));
    let save = |hold: bool| {
        let (target, known) = (path.clone(), Arc::clone(&original));
        let write: apochromatic_pdf::worker::Writer = Box::new(move |bytes| {
            let replaced = known.lock().unwrap().replace(&target, bytes);
            replaced.map_err(|error| error.to_string())
        });
        let (target, known, holder) = (path.clone(), Arc::clone(&original), Arc::clone(&holder));
        let confirm = move || {
            if hold {
                let mut alone = std::fs::File::options();
                let file = alone.read(true).share_mode(0).open(&target);
                *holder.lock().unwrap() = Some(file.unwrap());
            }
            let same = known.lock().unwrap().check(&target);
            same.map_err(|error| error.to_string())
        };
        flatten(block_on(
            handle.save_confirmed(Box::new(write), Box::new(confirm)),
        ))
    };
    flatten(block_on(handle.edit(0, Edit::Add(note("inside"), None)))).unwrap();
    let Err(Error::Write(reason)) = save(true) else {
        panic!("nobody could look");
    };
    assert!(!reason.contains("replaced"), "{reason}");
    assert_eq!(original.lock().unwrap().changed(), None);
    // The edits wait for the next try, which finds its own version.
    *holder.lock().unwrap() = None;
    save(false).unwrap();
    assert_eq!(notes(&path, None), ["inside"]);
    flatten(block_on(handle.edit(0, Edit::Add(note("later"), None)))).unwrap();
    save(false).unwrap();
    assert_eq!(notes(&path, None), ["inside", "later"]);
    assert_xref_chain_intact(&std::fs::read(&path).unwrap());
}

#[test]
fn a_private_file_opens_while_it_is_held() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let bytes = common::navigation_fixture();
    let document = dir.path().join("fixture.pdf");
    let held =
        apochromatic_store::private::PrivateFile::new(&document, |file| file.write_all(&bytes));
    let held = held.unwrap();
    let copy = MupdfEngine.open_copy(held.path()).unwrap();
    assert_eq!(copy.page_count().unwrap(), 3);
}

/// The open files of this process that have no name any more.
#[cfg(target_os = "linux")]
fn nameless_files() -> Vec<Vec<u8>> {
    let open = std::fs::read_dir("/proc/self/fd").unwrap().flatten();
    open.filter(|entry| {
        let target = std::fs::read_link(entry.path()).unwrap_or_default();
        target.to_string_lossy().ends_with("(deleted)")
    })
    .filter_map(|entry| std::fs::read(entry.path()).ok())
    .collect()
}

#[cfg(target_os = "linux")]
#[test]
fn the_private_copy_comes_with_the_first_edit_and_forgets_what_was_redacted() {
    use apochromatic_pdf::annotation::{Annotation, Kind, new_id};
    use apochromatic_pdf::geometry::Rect;
    use apochromatic_pdf::worker::{Edit, PageEdit};
    // Other tests in this process have copies of other documents.
    let secret = b"Only this very test has it";
    let copies = || {
        let files = nameless_files().into_iter();
        let ours = |file: &Vec<u8>| file.windows(secret.len()).any(|part| part == secret);
        files.filter(ours).count()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut bytes = common::form_fixture();
    let content = [b"BT /F1 9 Tf 72 700 Td (", secret.as_slice(), b") Tj ET\n"].concat();
    let old = b"BT /F1 24 Tf 72 700 Td (Annotate this line) Tj ET\n";
    let at = bytes.windows(old.len()).position(|part| part == old);
    let mut content = content;
    content.resize(old.len(), b' ');
    bytes[at.unwrap()..][..old.len()].copy_from_slice(&content);
    let path = fixture(&dir, &bytes);
    let (handle, opened) = DocumentHandle::open(engine(), path.clone());
    flatten(block_on(opened)).unwrap();
    flatten(block_on(handle.display(0))).unwrap();
    flatten(block_on(handle.all_annotations())).unwrap();
    assert_eq!(copies(), 0, "reading needs none");
    flatten(block_on(handle.edit(0, Edit::Add(note("inside"), None)))).unwrap();
    assert!(copies() > 0);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    let area = Rect::new(60.0, 70.0, 400.0, 110.0);
    let redaction = Annotation::new(new_id(), Kind::Redact, area);
    flatten(block_on(handle.edit(0, Edit::Add(redaction, None)))).unwrap();
    flatten(block_on(handle.pages(PageEdit::ApplyRedactions))).unwrap();
    flatten(block_on(handle.save(write_to(&path)))).unwrap();
    assert_eq!(copies(), 0, "the save left nothing of it");
    // What follows builds on the rewritten file.
    flatten(block_on(handle.edit(0, Edit::Add(note("later"), None)))).unwrap();
    flatten(block_on(handle.save(write_to(&path)))).unwrap();
    let saved = std::fs::read(&path).unwrap();
    assert_xref_chain_intact(&saved);
    assert!(notes(&path, None).contains(&"later".to_owned()));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn edits_that_do_not_open_again_are_only_ever_copied() {
    use apochromatic_pdf::worker::{CommentAction, Edit, PageEdit};
    let dir = tempfile::tempdir().unwrap();
    let path = fixture(&dir, &common::navigation_fixture());
    let copy = dir.path().join("copy.pdf");
    let original = std::fs::read(&path).unwrap();
    let (handle, opened) = DocumentHandle::open(Arc::new(Forgetful::default()), path.clone());
    flatten(block_on(opened)).unwrap();
    flatten(block_on(handle.edit(0, Edit::Add(note("inside"), None)))).unwrap();
    let failed = flatten(block_on(handle.save(Box::new(|_| Err("full".into())))));
    assert!(matches!(failed, Err(Error::SavedUnreadable)));
    let unreadable = |failed: bool| assert!(failed);
    for _ in 0..2 {
        let edit = handle.edit(0, Edit::Add(note("later"), None));
        unreadable(flatten(block_on(edit)).is_err());
        let targets = Arc::from(vec![(0, note("comment"))]);
        let comment = handle.comments(CommentAction::Add, targets);
        unreadable(flatten(block_on(comment)).is_err());
        let turn = PageEdit::Rotate {
            pages: vec![0],
            quarter_turns: 1,
        };
        unreadable(flatten(block_on(handle.pages(turn))).is_err());
        let save = handle.save(Box::new(|_| panic!("a damaging write")));
        unreadable(flatten(block_on(save)).is_err());
        flatten(block_on(handle.save_copy(write_to(&copy)))).unwrap();
        assert_eq!(notes(&copy, None), ["inside"]);
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
}

#[test]
fn a_protected_document_is_recovered_with_its_password() {
    use apochromatic_pdf::worker::Edit;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("locked.pdf");
    let copy = dir.path().join("copy.pdf");
    let mut options = mupdf::pdf::PdfWriteOptions::default();
    options
        .set_encryption(mupdf::pdf::Encryption::Aes256)
        .set_user_password("secret")
        .set_owner_password("owner");
    let plain = mupdf::pdf::PdfDocument::from_bytes(&common::navigation_fixture()).unwrap();
    let mut bytes = Vec::new();
    plain.write_to_with_options(&mut bytes, options).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let (handle, opened) = DocumentHandle::open(engine(), path.clone());
    assert!(matches!(
        flatten(block_on(opened)).unwrap(),
        Opened::NeedsPassword
    ));
    let info = flatten(block_on(handle.authenticate("secret".into()))).unwrap();
    assert!(info.is_some());
    for (contents, expected) in [("one", vec!["one"]), ("two", vec!["one", "two"])] {
        flatten(block_on(handle.edit(0, Edit::Add(note(contents), None)))).unwrap();
        assert!(flatten(block_on(handle.save(Box::new(|_| Err("full".into()))))).is_err());
        flatten(block_on(handle.save_copy(write_to(&copy)))).unwrap();
        assert_eq!(notes(&copy, Some("secret")), expected);
    }
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    flatten(block_on(handle.save(write_to(&path)))).unwrap();
    assert_eq!(notes(&path, Some("secret")), ["one", "two"]);
}

#[test]
fn removals_undo_after_a_save() {
    use apochromatic_pdf::annotation::{Annotation, Kind, new_id};
    use apochromatic_pdf::geometry::Rect;
    use apochromatic_pdf::worker::Edit;
    let dir = tempfile::tempdir().unwrap();
    let (handle, _) = open_ready(&dir);
    let path = dir.path().join("fixture.pdf");
    let save = |handle: &DocumentHandle| {
        let target = path.clone();
        flatten(block_on(handle.save(Box::new(move |bytes| {
            std::fs::write(&target, bytes).map_err(|error| error.to_string())
        }))))
        .unwrap();
    };
    let mut note = Annotation::new(new_id(), Kind::Note, Rect::new(20.0, 20.0, 40.0, 40.0));
    note.contents = "keep".into();
    flatten(block_on(handle.edit(0, Edit::Add(note.clone(), None)))).unwrap();
    save(&handle);
    let removed = flatten(block_on(handle.edit(0, Edit::Remove(note.id.clone()))))
        .unwrap()
        .removed
        .unwrap();
    save(&handle);
    let restored = flatten(block_on(handle.edit(0, Edit::Restore(removed)))).unwrap();
    assert!(
        restored
            .annotations
            .iter()
            .any(|annotation| annotation.id == note.id && annotation.contents == "keep")
    );
    save(&handle);
    assert_xref_chain_intact(&std::fs::read(&path).unwrap());
}

mod scheduling {
    //! The order the document thread serves requests in, with a document
    //! that only keeps a log.

    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    use apochromatic_pdf::annotation::{Annotation, Field, Removed, StampContent};
    use apochromatic_pdf::engine::{
        CropBox, Document, Engine, Error, ExportOptions, Growth, Lifted, Link, Metadata,
        OutlineItem, PageDisplay, RemovedPage, Result,
    };
    use apochromatic_pdf::geometry::{PixelRect, Quad, Rect, Size};
    use apochromatic_pdf::text::TextLayout;
    use apochromatic_pdf::worker::{DocumentHandle, Edit, Opened, SearchEvent, Ticket, flatten};
    use futures::StreamExt;
    use futures::executor::block_on;

    type Log = Arc<Mutex<Vec<String>>>;

    /// Blocks `display(0)` and the first `prepare` until opened.
    #[derive(Clone, Default)]
    struct Gate(Arc<(Mutex<bool>, Condvar)>);

    impl Gate {
        fn wait(&self) {
            let (open, changed) = &*self.0;
            let mut open = open.lock().unwrap();
            while !*open {
                open = changed.wait(open).unwrap();
            }
        }

        fn open(&self) {
            *self.0.0.lock().unwrap() = true;
            self.0.1.notify_all();
        }
    }

    struct Page;

    impl PageDisplay for Page {
        fn size(&self) -> Size {
            Size::new(1.0, 1.0)
        }

        fn render(&self, _: f32, _: PixelRect) -> Result<apochromatic_pdf::engine::Bitmap> {
            Err(Error::Engine("not drawn".into()))
        }

        fn text(&self) -> Result<TextLayout> {
            Ok(TextLayout::default())
        }

        fn search(&self, _: &str) -> Result<Vec<Quad>> {
            Ok(Vec::new())
        }
    }

    struct Scripted {
        log: Log,
        gate: Gate,
        prefetches: bool,
        /// Pages laid out so far, and in the end.
        pages: (usize, usize),
    }

    impl Engine for Scripted {
        fn open(&self, _: &std::path::Path) -> Result<Box<dyn Document>> {
            Ok(Box::new(Scripted {
                log: Arc::clone(&self.log),
                gate: self.gate.clone(),
                prefetches: self.prefetches,
                pages: self.pages,
            }))
        }
        fn open_bytes(&self, _: &[u8]) -> Result<Box<dyn Document>> {
            refused()
        }
    }

    fn refused<T>() -> Result<T> {
        Err(Error::Engine("not scripted".into()))
    }

    impl Scripted {
        fn note(&self, entry: impl Into<String>) {
            self.log.lock().unwrap().push(entry.into());
        }
    }

    impl Document for Scripted {
        fn needs_password(&self) -> bool {
            false
        }
        fn authenticate(&mut self, _: &str) -> bool {
            false
        }
        fn prefetches(&self) -> bool {
            self.prefetches
        }
        fn prepare(&mut self, page: usize) {
            self.note(format!("prepare {page}"));
        }
        fn page_count(&self) -> Result<usize> {
            Ok(self.pages.0)
        }
        fn read_only(&self) -> bool {
            self.pages.0 < self.pages.1
        }
        fn grow(&mut self) -> Growth {
            self.gate.wait();
            self.note("grow");
            self.pages.0 += 1;
            if self.pages.0 < self.pages.1 {
                Growth::More
            } else {
                Growth::Finished
            }
        }
        fn page_size(&self, _: usize) -> Result<Size> {
            Ok(Size::new(1.0, 1.0))
        }
        fn page_label(&self, _: usize) -> Option<String> {
            None
        }
        fn title(&self) -> Option<String> {
            None
        }
        fn metadata(&self) -> Metadata {
            self.note("metadata");
            Metadata::default()
        }
        fn outline(&self) -> Result<Vec<OutlineItem>> {
            self.note("outline");
            Ok(Vec::new())
        }
        fn links(&self, _: usize) -> Result<Vec<Link>> {
            Ok(Vec::new())
        }
        fn display(&self, index: usize) -> Result<Arc<dyn PageDisplay>> {
            self.note(format!("display {index}"));
            if index == 0 {
                self.gate.wait();
            }
            Ok(Arc::new(Page))
        }
        fn annotations(&self, _: usize) -> Result<Vec<Annotation>> {
            Ok(Vec::new())
        }
        fn add_annotation(
            &mut self,
            _: usize,
            _: &Annotation,
            _: Option<&StampContent>,
        ) -> Result<()> {
            refused()
        }
        fn update_annotation(
            &mut self,
            _: usize,
            _: &Annotation,
            _: Option<&StampContent>,
        ) -> Result<()> {
            refused()
        }
        fn remove_annotation(&mut self, _: usize, _: &str) -> Result<Removed> {
            refused()
        }
        fn restore_annotation(&mut self, _: usize, _: &Removed) -> Result<()> {
            refused()
        }
        fn fields(&self, _: usize) -> Result<Vec<Field>> {
            Ok(Vec::new())
        }
        fn set_field(&mut self, page: usize, _: i32, _: &str) -> Result<()> {
            self.note(format!("edit {page}"));
            Ok(())
        }
        fn has_changes(&self) -> bool {
            false
        }
        fn save(&mut self) -> Result<Vec<u8>> {
            refused()
        }
        fn rotate_page(&mut self, _: usize, _: i32) -> Result<()> {
            refused()
        }
        fn remove_page(&mut self, _: usize) -> Result<RemovedPage> {
            refused()
        }
        fn restore_page(&mut self, _: usize, _: &RemovedPage) -> Result<()> {
            refused()
        }
        fn move_page(&mut self, _: usize, _: usize) -> Result<()> {
            refused()
        }
        fn insert_blank_page(&mut self, _: usize, _: Size) -> Result<()> {
            refused()
        }
        fn insert_document(&mut self, _: usize, _: &[u8]) -> Result<usize> {
            refused()
        }
        fn extract_pages(&self, _: &[usize]) -> Result<Vec<u8>> {
            refused()
        }
        fn crop_page(&mut self, _: usize, _: Rect) -> Result<CropBox> {
            refused()
        }
        fn set_crop_box(&mut self, _: usize, _: &CropBox) -> Result<CropBox> {
            refused()
        }
        fn apply_redactions(&mut self) -> Result<usize> {
            refused()
        }
        fn lift_annotation(&self, _: usize, _: &str) -> Result<Lifted> {
            refused()
        }
        fn draft_annotation(
            &mut self,
            _: usize,
            _: &Annotation,
            _: bool,
        ) -> Result<Arc<dyn PageDisplay>> {
            refused()
        }
        fn annotation_layer(&self, _: usize) -> Result<Arc<dyn PageDisplay>> {
            refused()
        }
        fn export(&mut self, _: &ExportOptions) -> Result<Vec<u8>> {
            Ok(vec![self.pages.0 as u8])
        }
    }

    fn open(prefetches: bool) -> (DocumentHandle, Log, Gate) {
        open_growing(prefetches, (8, 8))
    }

    fn open_growing(prefetches: bool, pages: (usize, usize)) -> (DocumentHandle, Log, Gate) {
        let log = Log::default();
        let gate = Gate::default();
        let engine = Arc::new(Scripted {
            log: Arc::clone(&log),
            gate: gate.clone(),
            prefetches,
            pages,
        });
        let (handle, opened) = DocumentHandle::open(engine, "deck".into());
        assert!(matches!(flatten(block_on(opened)), Ok(Opened::Ready(_))));
        (handle, log, gate)
    }

    fn wait_for(log: &Log, entry: &str) {
        let start = Instant::now();
        while !log.lock().unwrap().iter().any(|logged| logged == entry) {
            assert!(start.elapsed() < Duration::from_secs(10), "no {entry:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn entries(log: &Log) -> Vec<String> {
        log.lock().unwrap().clone()
    }

    #[test]
    fn a_page_goes_ahead_of_the_outline() {
        let (handle, log, gate) = open(false);
        let first = handle.display(0);
        wait_for(&log, "display 0");
        // Both wait behind the first, outline asked for first.
        let outline = handle.outline();
        let metadata = handle.metadata();
        let page = handle.display(1);
        std::thread::sleep(Duration::from_millis(20));
        gate.open();
        flatten(block_on(first)).unwrap();
        flatten(block_on(page)).unwrap();
        flatten(block_on(outline)).unwrap();
        block_on(metadata).unwrap();
        assert_eq!(
            entries(&log),
            ["display 0", "display 1", "outline", "metadata"]
        );
    }

    #[test]
    fn a_slow_request_does_not_let_pages_pass_an_edit() {
        let (handle, log, gate) = open(false);
        let first = handle.display(0);
        wait_for(&log, "display 0");
        let outline = handle.outline();
        let edit = handle.edit(
            3,
            Edit::SetField {
                id: 1,
                value: "x".into(),
            },
        );
        let page = handle.display(1);
        std::thread::sleep(Duration::from_millis(20));
        gate.open();
        flatten(block_on(first)).unwrap();
        flatten(block_on(outline)).unwrap();
        flatten(block_on(edit)).unwrap();
        flatten(block_on(page)).unwrap();
        assert_eq!(
            entries(&log),
            ["display 0", "outline", "edit 3", "display 3", "display 1"]
        );
    }

    #[test]
    fn the_next_slide_is_prepared_only_when_nothing_waits() {
        let (handle, log, gate) = open(true);
        let first = handle.display(0);
        wait_for(&log, "display 0");
        let second = handle.display(1);
        std::thread::sleep(Duration::from_millis(20));
        gate.open();
        flatten(block_on(first)).unwrap();
        flatten(block_on(second)).unwrap();
        // Page 1 was asked for, so it is not made ahead; 2 is.
        wait_for(&log, "prepare 2");
        assert_eq!(entries(&log), ["display 0", "display 1", "prepare 2"]);
    }

    #[test]
    fn documents_that_do_not_prefetch_are_left_alone() {
        let (handle, log, gate) = open(false);
        gate.open();
        flatten(block_on(handle.display(0))).unwrap();
        flatten(block_on(handle.display(1))).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(entries(&log), ["display 0", "display 1"]);
    }

    #[test]
    fn new_pages_are_told_in_order_and_an_ordinary_document_says_nothing() {
        let (handle, _, gate) = open_growing(false, (2, 9));
        let growth = handle.growth(2);
        gate.open();
        let grown: Vec<_> = block_on(growth.collect());
        assert!(!grown[0].finished, "the first says there is more to come");
        let mut count = 2;
        for (index, step) in grown.iter().enumerate() {
            assert_eq!(step.first, count);
            count += step.page_sizes.len();
            assert_eq!(step.finished, index + 1 == grown.len());
        }
        assert_eq!(count, 9);
        // Asked for late, all of them come at once.
        let late: Vec<_> = block_on(handle.growth(2).collect());
        assert_eq!((late.len(), late[0].page_sizes.len()), (1, 7));

        let (handle, log, _gate) = open(false);
        assert!(block_on(handle.growth(8).collect::<Vec<_>>()).is_empty());
        assert!(entries(&log).is_empty());
    }

    #[test]
    fn a_page_waits_for_one_step_of_layout_at_most() {
        let (handle, log, gate) = open_growing(false, (2, 300));
        // The thread is inside its first step while these arrive.
        std::thread::sleep(Duration::from_millis(20));
        let export = handle.export(ExportOptions::default(), Box::new(|_| Ok(())));
        let page = handle.display(1);
        std::thread::sleep(Duration::from_millis(20));
        gate.open();
        flatten(block_on(page)).unwrap();
        assert_eq!(entries(&log)[..2], ["grow", "display 1"]);
        flatten(block_on(export)).unwrap();
    }

    #[test]
    fn search_cancelled_while_opening_a_page_sends_no_stale_results() {
        let (handle, log, gate) = open(false);
        let ticket = Ticket::new();
        let mut events = handle.search("word".into(), ticket.clone());
        wait_for(&log, "display 0");
        ticket.cancel();
        gate.open();
        assert_eq!(block_on(events.next()), None);
        assert!(!entries(&log).contains(&"display 1".to_owned()));
    }

    #[test]
    fn cancelled_find_batches_stop_before_the_next_page_and_skip_completion() {
        let (handle, log, gate) = open(false);
        let ticket = Ticket::new();
        let mut events = handle.find_batches("word".into(), ticket.clone());
        wait_for(&log, "display 0");
        ticket.cancel();
        gate.open();
        assert_eq!(block_on(events.next()), None);
        assert!(!entries(&log).contains(&"display 1".to_owned()));
    }

    #[test]
    fn search_of_a_long_document_reuses_and_keeps_the_readers_page() {
        let (handle, log, gate) = open_growing(false, (100, 100));
        gate.open();
        let first = flatten(block_on(handle.display(0))).unwrap();
        let search = handle.search("word".into(), Ticket::new());
        let events: Vec<_> = block_on(search.collect());
        assert_eq!(events.last(), Some(&SearchEvent::Finished));
        let again = flatten(block_on(handle.display(0))).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        let opened = entries(&log)
            .into_iter()
            .filter(|line| line == "display 0")
            .count();
        assert_eq!(opened, 1);
    }

    #[test]
    fn search_and_export_cover_pages_laid_out_later() {
        let (handle, _, gate) = open_growing(false, (2, 40));
        let written = Arc::new(Mutex::new(Vec::new()));
        let target = Arc::clone(&written);
        let export = handle.export(
            ExportOptions::default(),
            Box::new(move |bytes| {
                target.lock().unwrap().extend_from_slice(bytes);
                Ok(())
            }),
        );
        let settled = handle.settled();
        let search = handle.search("word".into(), Ticket::new());
        gate.open();
        flatten(block_on(export)).unwrap();
        assert_eq!(*written.lock().unwrap(), [40]);
        assert_eq!(flatten(block_on(settled)), Ok(40));
        let events: Vec<_> = block_on(
            search
                .take_while(|event| std::future::ready(*event != SearchEvent::Finished))
                .collect(),
        );
        assert_eq!(events.len(), 40, "one step of progress for each page");
    }

    #[test]
    fn an_export_is_finished_after_the_window_closes() {
        let (handle, _, gate) = open_growing(false, (2, 40));
        let export = handle.export(ExportOptions::default(), Box::new(|_| Ok(())));
        drop(handle);
        gate.open();
        flatten(block_on(export)).unwrap();
    }
}
