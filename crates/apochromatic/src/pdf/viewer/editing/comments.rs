//! A comment starts as a target, with no change to the document or the
//! review file until there is a comment to save. Local targets stay out of
//! the document worker entirely, including for undo, export and printing.
use apochromatic_pdf::geometry::Size;
use apochromatic_pdf::worker::{CommentAction, CommentTargets, PageEdit};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::i18n::Describe;
use apochromatic_store::reviews::{Comment, Review, Target};

use super::{
    Annotation, Change, Editing, Kind, PdfMessage, PdfViewer, Point, Quad, Rect, Request, Rgb,
    Stack, Task, TextEdit, TextMarkup, Tool, markup, new_id,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Local,
    Pdf,
}

impl Destination {
    pub fn label(self) -> String {
        match self {
            Self::Local => crate::fl!("markup-comments-local"),
            Self::Pdf => crate::fl!("markup-comments-pdf"),
        }
    }
}

/// A new target can continue on other pages. Already saved comments never
/// change destination when the setting for new ones changes.
pub(super) enum Source {
    New(Vec<(usize, Annotation)>),
    Local,
    Document,
}

impl TextEdit {
    pub fn is_local(&self) -> bool {
        matches!(self.source, Source::Local)
    }

    pub fn is_comment(&self) -> bool {
        self.annotation.kind != Kind::FreeText
    }

    pub fn unsaved_comment(&self) -> bool {
        self.is_comment() && self.content.text().trim_end_matches('\n') != self.shown
    }

    pub fn can_save(&self) -> bool {
        !self.annotation.is_comment() || !self.content.text().trim().is_empty()
    }

    pub fn is_new_comment(&self) -> bool {
        matches!(self.source, Source::New(_))
    }

    pub fn destination(&self, editing: &Editing) -> Option<Destination> {
        match self.source {
            Source::New(_) => editing.comments.destination,
            Source::Local => Some(Destination::Local),
            Source::Document => Some(Destination::Pdf),
        }
    }

    pub fn last_page(&self) -> usize {
        match &self.source {
            Source::New(others) => others.last().map_or(self.page, |(page, _)| *page),
            _ => self.page,
        }
    }

    pub fn draft_on(&self, page: usize) -> Option<&Annotation> {
        let Source::New(others) = &self.source else {
            return None;
        };
        if self.page == page {
            return Some(&self.annotation);
        }
        let index = others.binary_search_by_key(&page, |(p, _)| *p).ok()?;
        Some(&others[index].1)
    }
}

#[derive(Default)]
pub struct Comments {
    pub destination: Option<Destination>,
    // Kept separate even when an external PDF has an annotation of the same name.
    pub pages: BTreeMap<usize, Vec<Annotation>>,
    file: Option<Arc<Mutex<LocalFile>>>,
    layout: u64,
    pub revision: u64,
    error: Option<String>,
    pending: Option<Box<Pending>>,
}

struct Pending {
    targets: Targets,
    origin: Origin,
}

enum Targets {
    Pdf(CommentTargets),
    Local(Arc<Delta>),
}

#[derive(Clone)]
struct Delta {
    remove: Vec<Comment>,
    add: Vec<Comment>,
}

pub(super) enum Origin {
    Draft(Box<TextEdit>),
    History(Stack),
}

struct LocalFile {
    review: Review,
    layout: u64,
    /// Layout and error of a PDF write whose review has not caught up.
    error: Option<(u64, String)>,
}

fn failed(error: impl ToString) -> String {
    crate::fl!("markup-review-failed", error = error.to_string())
}

impl Comments {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn open(&mut self, path: &Path, page_count: usize) -> Option<String> {
        match Review::open(path, page_count) {
            Ok(file) => {
                self.attach(file);
            }
            Err(error) => self.error = Some(failed(error)),
        }
        self.error.clone()
    }

    pub fn can_save_local(&self) -> bool {
        self.file.is_some()
    }

    fn attach(&mut self, review: Review) {
        self.pages = by_page(review.comments());
        self.revision += 1;
        self.file = Some(Arc::new(Mutex::new(LocalFile {
            review,
            layout: 0,
            error: None,
        })));
    }

    pub(in crate::pdf::viewer) fn entries(&self) -> Vec<Comment> {
        self.pages
            .iter()
            .flat_map(|(&page, entries)| entries.iter().map(move |entry| local(page, entry)))
            .collect()
    }

    /// The document worker calls this only after writing the PDF, even on
    /// close. A local review failure must not make a successful PDF save
    /// look like it failed or cause another PDF rewrite.
    pub fn after_save(&self, count: usize) -> Option<impl FnOnce() + Send + use<>> {
        let file = self.file.clone()?;
        let layout = self.layout;
        let remap = (layout != 0 && file.lock().ok()?.layout != layout).then(|| self.entries());
        Some(move || {
            let Ok(mut file) = file.lock() else {
                return;
            };
            let result = match remap {
                Some(entries) if file.layout != layout => {
                    file.review.remap_document(count, entries)
                }
                _ => file.review.refresh_document(),
            };
            match result {
                Ok(()) => {
                    file.layout = layout;
                    file.error = None;
                }
                Err(error) => file.error = Some((layout, failed(error))),
            }
        })
    }

    pub fn save_error(&self) -> Option<String> {
        self.file
            .as_ref()?
            .lock()
            .ok()?
            .error
            .as_ref()
            .map(|(_, error)| error.clone())
    }

    /// Check again on the writer thread before a subsequent queued PDF
    /// save. The matching source must remain on disk until we have retried.
    pub fn check_review(&self) -> impl FnOnce() -> Result<(), String> + Send + use<> {
        let store = self.file.clone();
        move || {
            let Some(store) = store else { return Ok(()) };
            let mut file = store.lock().map_err(failed)?;
            if let Some((layout, error)) = file.error.clone() {
                if !file.review.needs_retry() {
                    return Err(error);
                }
                file.review.retry_document().map_err(failed)?;
                file.layout = layout;
                file.error = None;
            }
            Ok(())
        }
    }

    pub fn detach(&mut self) {
        // An explicit decision to close despite a failed review save.
        // Never let the following PDF flush replace the stale review.
        self.file = None;
    }

    pub(in crate::pdf::viewer) fn restructure(
        &mut self,
        change: &PageEdit,
        new_of: &HashMap<usize, usize>,
        sizes: &[Size],
        restore: Option<Vec<Comment>>,
    ) {
        if self.file.is_none() {
            return;
        }
        self.layout += 1;
        if let Some(entries) = restore {
            self.pages = by_page(&entries);
            return;
        }
        self.pages = std::mem::take(&mut self.pages)
            .into_iter()
            .filter_map(|(old, mut entries)| {
                let new = *new_of.get(&old)?;
                match change {
                    PageEdit::Rotate {
                        pages,
                        quarter_turns,
                    } if pages.contains(&old) => {
                        for entry in &mut entries {
                            rotate(entry, sizes[old], *quarter_turns);
                        }
                    }
                    PageEdit::Crop { pages, rect } if pages.contains(&old) => {
                        for entry in &mut entries {
                            *entry = entry.translated(-rect.x0, -rect.y0);
                        }
                    }
                    _ => {}
                }
                Some((new, entries))
            })
            .collect();
    }

    /// Never let a cropped-out pin point to a different line or show up
    /// on the next page. Keep the original geometry for undo and the sidebar.
    pub fn visible(mark: &Annotation, page: Size) -> bool {
        let rect = mark.rect;
        if mark.kind == Kind::Note {
            return (0. ..=page.width).contains(&rect.x0) && (0. ..=page.height).contains(&rect.y1);
        }
        rect.x1 > 0. && rect.y1 > 0. && rect.x0 < page.width && rect.y0 < page.height
    }

    pub fn on_pages(&self, pages: &[Size]) -> BTreeMap<usize, Vec<Annotation>> {
        self.pages
            .iter()
            .filter_map(|(&page, entries)| {
                let size = *pages.get(page)?;
                let visible: Vec<_> = entries
                    .iter()
                    .filter(|entry| Self::visible(entry, size))
                    .cloned()
                    .collect();
                (!visible.is_empty()).then_some((page, visible))
            })
            .collect()
    }

    pub fn hit(&self, page: usize, point: Point, slop: f32) -> Option<&Annotation> {
        markup::hit_annotation(self.pages.get(&page)?, point, slop)
    }

    fn apply(&mut self, delta: &Delta) {
        for entry in &delta.remove {
            if let Some(marks) = self.pages.get_mut(&entry.page) {
                marks.retain(|mark| mark.id != entry.id);
                if marks.is_empty() {
                    self.pages.remove(&entry.page);
                }
            }
        }
        for (page, entries) in by_page(&delta.add) {
            self.pages.entry(page).or_default().extend(entries);
        }
        self.revision += 1;
    }
}

impl LocalFile {
    fn replace(&mut self, layout: u64, delta: &Delta) -> Result<(), String> {
        if self.layout != layout {
            return Err(crate::fl!("image-mark-up-wait"));
        }
        let ids: std::collections::HashSet<_> = delta.remove.iter().map(|c| &c.id).collect();
        let mut next: Vec<_> = self
            .review
            .comments()
            .iter()
            .filter(|c| !ids.contains(&c.id))
            .cloned()
            .collect();
        next.extend_from_slice(&delta.add);
        self.review.replace(next).map_err(failed)
    }
}

/// A pin points at its lower-left corner, even after page rotation.
fn pin_at(point: Point, side: f32) -> Rect {
    Rect::new(point.x, point.y - side, point.x + side, point.y)
}

fn rotate(mark: &mut Annotation, size: Size, turns: i32) {
    let turn = |point: Point| match turns.rem_euclid(4) {
        1 => Point::new(size.height - point.y, point.x),
        2 => Point::new(size.width - point.x, size.height - point.y),
        3 => Point::new(point.y, size.width - point.x),
        _ => point,
    };
    let rect = mark.rect;
    if mark.kind == Kind::Note {
        mark.rect = pin_at(turn(Point::new(rect.x0, rect.y1)), rect.width());
        return;
    }
    mark.rect = markup::normalized(
        turn(Point::new(rect.x0, rect.y0)),
        turn(Point::new(rect.x1, rect.y1)),
    );
    if let Kind::Markup { quads, .. } = &mut mark.kind {
        for quad in quads {
            quad.ul = turn(quad.ul);
            quad.ur = turn(quad.ur);
            quad.ll = turn(quad.ll);
            quad.lr = turn(quad.lr);
        }
    }
}

fn by_page(comments: &[Comment]) -> BTreeMap<usize, Vec<Annotation>> {
    let mut pages = BTreeMap::<usize, Vec<Annotation>>::new();
    for comment in comments {
        let [x0, y0, x1, y1] = comment.rect;
        let kind = match comment.target {
            Target::Pin => Kind::Note,
            Target::Area => Kind::Square,
            Target::Text => Kind::Markup {
                style: TextMarkup::Highlight,
                quads: comment
                    .quads
                    .iter()
                    .map(|&[a, b, c, d, e, f, g, h]| Quad {
                        ul: Point::new(a, b),
                        ur: Point::new(c, d),
                        ll: Point::new(e, f),
                        lr: Point::new(g, h),
                    })
                    .collect(),
            },
        };
        let mut mark = target(&comment.id, kind, Rect::new(x0, y0, x1, y1));
        mark.contents.clone_from(&comment.contents);
        pages.entry(comment.page).or_default().push(mark);
    }
    pages
}

fn local(page: usize, annotation: &Annotation) -> Comment {
    let rect = annotation.rect;
    let (target, quads) = match &annotation.kind {
        Kind::Note => (Target::Pin, Vec::new()),
        Kind::Square => (Target::Area, Vec::new()),
        Kind::Markup { quads, .. } => (
            Target::Text,
            quads
                .iter()
                .map(|q| {
                    [
                        q.ul.x, q.ul.y, q.ur.x, q.ur.y, q.ll.x, q.ll.y, q.lr.x, q.lr.y,
                    ]
                })
                .collect(),
        ),
        _ => unreachable!("only a comment can be saved locally"),
    };
    Comment {
        id: annotation.id.clone(),
        page,
        rect: [rect.x0, rect.y0, rect.x1, rect.y1],
        quads,
        contents: annotation.contents.clone(),
        target,
    }
}

/// Standard annotations so other PDF readers can show the target and note.
pub(super) fn target(id: &str, kind: Kind, rect: Rect) -> Annotation {
    let mut mark = Annotation::new(id, kind, rect);
    mark.style.color = Some(if matches!(mark.kind, Kind::Markup { .. }) {
        Rgb::from_rgb8(186, 185, 255)
    } else {
        Rgb::IRIS
    });
    mark.subject = Some(Annotation::COMMENT_SUBJECT.into());
    mark
}

impl PdfViewer {
    pub(super) fn comment_at(&self, page: usize, start: Point, end: Point) -> Annotation {
        let size = self.info.page_sizes[page];
        let distance = 4.0 * self.points_per_pixel();
        let bound = |p: Point| Point::new(p.x.clamp(0., size.width), p.y.clamp(0., size.height));
        let rect = markup::normalized(bound(start), bound(end));
        if !self.edit.flat && rect.width() >= distance && rect.height() >= distance {
            return target("", Kind::Square, rect);
        }
        let side = if self.edit.flat {
            markup::NOTE_SIZE
        } else {
            markup::NOTE_ICON
        };
        let side = side.min(size.width).min(size.height);
        let point = bound(start);
        let side = side
            .min(point.y.max(8.))
            .min((size.width - point.x).max(8.));
        target("", Kind::Note, pin_at(point, side))
    }

    pub(super) fn begin_comment(&mut self, mut marks: Vec<(usize, Annotation)>) {
        self.edit.tool = Tool::Select;
        self.edit.area = None;
        if marks.is_empty() {
            self.edit.tool = Tool::Comment;
            return;
        }
        let (page, mut annotation) = marks.remove(0);
        if annotation.id.is_empty() {
            annotation.id = new_id();
        }
        self.open_text(page, &annotation);
        self.edit.selected = None;
        if let Some(edit) = &mut self.edit.text {
            edit.source = Source::New(marks);
            edit.fresh = true;
        }
    }

    pub(super) fn open_local(&mut self, page: usize, annotation: &Annotation) {
        self.selection = None;
        self.edit.area = None;
        self.edit.tool = Tool::Select;
        self.open_text(page, annotation);
        self.edit.selected = None;
        if let Some(edit) = &mut self.edit.text {
            edit.source = Source::Local;
        }
    }

    pub(super) fn save_comment(&mut self, edit: TextEdit, text: String) -> Task<PdfMessage> {
        if text.trim().is_empty() {
            return Task::none();
        }
        let Some(destination) = edit.destination(&self.edit) else {
            self.edit.text = Some(edit);
            return Task::none();
        };
        let mut before = Vec::new();
        let mut targets = vec![(edit.page, edit.annotation.clone())];
        match &edit.source {
            Source::New(others) => targets.extend_from_slice(others),
            Source::Local => {
                if edit.shown == text {
                    return Task::none();
                }
                before.push(local(edit.page, &edit.annotation));
            }
            Source::Document => unreachable!("document edits use commit_text"),
        }
        for (_, annotation) in &mut targets {
            annotation.contents.clone_from(&text);
        }
        match destination {
            Destination::Local => {
                let after = targets
                    .iter()
                    .map(|(page, mark)| local(*page, mark))
                    .collect();
                self.save_local(before, after, Origin::Draft(Box::new(edit)))
            }
            Destination::Pdf => self.pdf_comments(targets, Origin::Draft(Box::new(edit))),
        }
    }

    pub(super) fn remove_local(&mut self, edit: TextEdit) -> Task<PdfMessage> {
        let before = vec![local(edit.page, &edit.annotation)];
        self.save_local(before, Vec::new(), Origin::Draft(Box::new(edit)))
    }

    /// Only an explicit edit starts a writer. A slow filesystem never
    /// stops a page from scrolling. Keep the draft until the write succeeds.
    pub(super) fn save_local(
        &mut self,
        remove: Vec<Comment>,
        add: Vec<Comment>,
        origin: Origin,
    ) -> Task<PdfMessage> {
        let comments = &mut self.edit.comments;
        debug_assert!(!comments.busy());
        let delta = Arc::new(Delta { remove, add });
        comments.pending = Some(Box::new(Pending {
            targets: Targets::Local(Arc::clone(&delta)),
            origin,
        }));
        let Some(file) = comments.file.clone() else {
            let error = comments
                .error
                .clone()
                .unwrap_or_else(|| crate::fl!("pdf-bookmarks-no-home"));
            return self.commented(Err(error));
        };
        let layout = comments.layout;
        let saved = crate::image::editor::spawn(move || {
            file.lock().map_err(failed)?.replace(layout, &delta)
        });
        Task::perform(saved, |result| {
            PdfMessage::Commented(
                result.unwrap_or_else(|_| Err(crate::fl!("markup-document-closed"))),
            )
        })
    }

    pub(super) fn pdf_comments(
        &mut self,
        targets: Vec<(usize, Annotation)>,
        origin: Origin,
    ) -> Task<PdfMessage> {
        debug_assert!(!self.edit.comments.busy());
        let action = match &origin {
            Origin::Draft(draft) if !draft.is_new_comment() => CommentAction::Update,
            Origin::History(Stack::Undone) => CommentAction::Remove,
            _ => CommentAction::Add,
        };
        let targets = CommentTargets::from(targets);
        let receiver = self.handle.comments(action, Arc::clone(&targets));
        self.edit.comments.pending = Some(Box::new(Pending {
            targets: Targets::Pdf(targets),
            origin,
        }));
        Task::perform(receiver, |result| {
            PdfMessage::Commented(match result {
                Ok(result) => result.map_err(|error| error.describe()),
                Err(_) => Err(crate::fl!("markup-document-closed")),
            })
        })
    }

    pub(in crate::pdf::viewer) fn commented(
        &mut self,
        result: Result<(), String>,
    ) -> Task<PdfMessage> {
        let Some(pending) = self.edit.comments.pending.take() else {
            return Task::none();
        };
        let Pending { targets, origin } = *pending;
        if let Err(error) = result {
            match origin {
                Origin::Draft(draft) => self.edit.text = Some(*draft),
                Origin::History(Stack::Done) => {
                    self.edit.history.undo();
                }
                Origin::History(Stack::Undone) => {
                    self.edit.history.redo();
                }
            }
            self.requests.push(Request::Notice(crate::fl!(
                "markup-change-failed",
                error = error
            )));
            return Task::none();
        }
        let targets = match targets {
            Targets::Pdf(targets) => targets,
            Targets::Local(delta) => {
                self.edit.comments.apply(&delta);
                if matches!(origin, Origin::Draft(_)) {
                    let Delta { remove, add } = Arc::unwrap_or_clone(delta);
                    self.edit.history.record(Change::Local {
                        before: remove,
                        after: add,
                    });
                }
                return Task::none();
            }
        };
        if let Origin::Draft(draft) = origin {
            let change = if draft.is_new_comment() {
                Change::Comments(targets.to_vec())
            } else {
                Change::Updated {
                    page: draft.page,
                    before: Box::new(draft.annotation),
                    after: Box::new(targets[0].1.clone()),
                    content_before: None,
                    content_after: None,
                }
            };
            self.edit.history.record(change);
        }
        for (page, _) in targets.iter() {
            self.outdate(*page);
            self.markup.remove(page);
            self.markup_requested.remove(page);
        }
        self.requests.push(Request::Changed);
        self.schedule()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::viewer::editing::EditMessage;
    use crate::pdf::viewer::selection::tests::{PROSE, click, drag, notices, reader, spot};
    use iced::widget::text_editor::{Action, Edit};

    fn perform(viewer: &mut PdfViewer, action: EditMessage) {
        use iced::futures::{StreamExt, executor::block_on};
        let task = viewer.update(PdfMessage::Editing(action));
        if viewer.edit.comments.busy() {
            let mut stream = iced_runtime::task::into_stream(task).unwrap();
            let result = block_on(stream.next()).unwrap();
            let iced_runtime::Action::Output(message) = result else {
                panic!("expected a save reply")
            };
            let _ = viewer.update(message);
        }
    }

    fn type_in(viewer: &mut PdfViewer, message: &str) {
        perform(
            viewer,
            EditMessage::TextAction(Action::Edit(Edit::Paste(Arc::new(message.to_owned())))),
        );
    }

    fn pin(viewer: &mut PdfViewer) {
        perform(viewer, EditMessage::SetTool(Tool::Comment));
        let at = spot(viewer, 0, 1, 4.);
        click(viewer, at, 1);
    }

    #[test]
    fn a_click_a_drag_and_an_area_use_the_same_composer_and_cancel_cleanly() {
        let mut viewer = reader(&[PROSE]);
        pin(&mut viewer);
        let entry = viewer.edit.text.as_ref().unwrap();
        assert_eq!(entry.annotation.kind, Kind::Note);
        assert_eq!(entry.destination(&viewer.edit), None);
        assert!(viewer.edit.selected.is_none());
        assert_eq!(viewer.edit.tool, Tool::Select);
        perform(&mut viewer, EditMessage::CancelText);
        let a = spot(&viewer, 0, 2, 10.);
        let b = spot(&viewer, 0, 0, 0.);
        perform(&mut viewer, EditMessage::SetTool(Tool::Comment));
        drag(&mut viewer, a, b, 1);
        let entry = viewer.edit.text.as_ref().unwrap();
        assert_eq!(entry.annotation.kind, Kind::Square);
        let rect = entry.annotation.rect;
        assert!(rect.width() > 50. && rect.height() > 20.);
        perform(
            &mut viewer,
            EditMessage::ChooseDestination(Some(Destination::Pdf)),
        );
        type_in(&mut viewer, "discard this");
        perform(&mut viewer, EditMessage::CancelText);
        viewer.edit.area = Some((0, rect));
        perform(&mut viewer, EditMessage::SetTool(Tool::Comment));
        assert_eq!(viewer.edit.text.as_ref().unwrap().annotation.rect, rect);
        perform(&mut viewer, EditMessage::CommitText);
        assert!(viewer.edit.text.is_none());
        assert!(!viewer.edit.history.can_undo());
        assert!(
            !viewer
                .take_requests()
                .iter()
                .any(|r| matches!(r, Request::Changed))
        );
    }

    #[test]
    fn local_edits_delete_undo_and_redo_do_not_request_a_pdf_write() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("review.pdf");
        std::fs::write(&path, b"original").unwrap();
        let open = || Review::in_folder(&path, 2, &folder.path().join("comments")).unwrap();
        let mut viewer = reader(&[PROSE, PROSE]);
        viewer.edit.comments.attach(open());
        pin(&mut viewer);
        perform(
            &mut viewer,
            EditMessage::ChooseDestination(Some(Destination::Local)),
        );
        type_in(&mut viewer, "wording");
        perform(&mut viewer, EditMessage::CommitText);
        let stored = open();
        assert_eq!(stored.comments().len(), 1);
        let id = stored.comments()[0].id.clone();
        let open_pin = EditMessage::OpenLocal(0, id.clone());
        perform(&mut viewer, open_pin.clone());
        type_in(&mut viewer, " revised");
        perform(&mut viewer, EditMessage::CommitText);
        assert_eq!(open().comments()[0].contents, "wording revised");
        perform(&mut viewer, EditMessage::Undo);
        assert_eq!(open().comments(), stored.comments());
        perform(&mut viewer, open_pin);
        perform(&mut viewer, EditMessage::Delete);
        assert!(!stored.path().exists());
        perform(&mut viewer, EditMessage::Undo);
        assert_eq!(open().comments(), stored.comments());
        perform(&mut viewer, EditMessage::Redo);
        assert!(open().comments().is_empty());
        viewer.select_all();
        perform(&mut viewer, EditMessage::SetTool(Tool::Comment));
        type_in(&mut viewer, "Move this");
        perform(&mut viewer, EditMessage::CommitText);
        assert_eq!(open().comments().len(), 2);
        assert!(
            open()
                .comments()
                .iter()
                .all(|c| c.target == Target::Text && c.contents == "Move this")
        );
        perform(&mut viewer, EditMessage::Undo);
        assert!(open().comments().is_empty());
        assert_eq!(std::fs::read(path).unwrap(), b"original");
        assert!(
            !viewer
                .take_requests()
                .iter()
                .any(|r| matches!(r, Request::Changed))
        );
    }

    #[test]
    fn the_shortcut_saves_a_comment_but_leaves_an_empty_card_open() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("review.pdf");
        std::fs::write(&path, b"original").unwrap();
        let open = || Review::in_folder(&path, 1, &folder.path().join("comments")).unwrap();
        let mut viewer = reader(&[PROSE]);
        viewer.edit.comments.attach(open());
        perform(&mut viewer, EditMessage::SaveComment);
        pin(&mut viewer);
        perform(
            &mut viewer,
            EditMessage::ChooseDestination(Some(Destination::Local)),
        );
        for blank in ["", "  "] {
            type_in(&mut viewer, blank);
            perform(&mut viewer, EditMessage::SaveComment);
            assert!(viewer.edit.text.is_some() && open().comments().is_empty());
        }
        type_in(&mut viewer, "wording");
        perform(&mut viewer, EditMessage::SaveComment);
        assert!(viewer.edit.text.is_none());
        assert_eq!(open().comments()[0].contents.trim(), "wording");
    }

    #[test]
    fn stale_review_keeps_the_unsaved_text_and_does_not_fall_back_to_the_pdf() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("review.pdf");
        std::fs::write(&path, b"original").unwrap();
        let mut viewer = reader(&[PROSE]);
        viewer
            .edit
            .comments
            .attach(Review::in_folder(&path, 1, &folder.path().join("comments")).unwrap());
        pin(&mut viewer);
        perform(
            &mut viewer,
            EditMessage::ChooseDestination(Some(Destination::Local)),
        );
        type_in(&mut viewer, "preserve me");
        std::fs::write(&path, b"a new document").unwrap();
        perform(&mut viewer, EditMessage::CommitText);
        assert!(
            viewer
                .edit
                .text
                .as_ref()
                .unwrap()
                .content
                .text()
                .contains("preserve me")
        );
        assert!(!viewer.edit.history.can_undo());
        assert!(viewer.edit.comments.pages.is_empty());
        assert!(!notices(&mut viewer).is_empty());
        assert_eq!(std::fs::read(path).unwrap(), b"a new document");
    }

    #[test]
    fn cropping_a_page_never_attaches_a_hidden_pin_to_a_nearby_word() {
        let size = Size::new(600., 800.);
        let mut pin = target("pin", Kind::Note, pin_at(Point::new(100., 100.), 24.));
        assert!(Comments::visible(&pin, size));
        rotate(&mut pin, size, 1);
        assert_eq!(pin.rect, Rect::new(700., 76., 724., 100.));
        rotate(&mut pin, Size::new(800., 600.), -1);
        assert_eq!(pin.rect, Rect::new(100., 76., 124., 100.));
        assert!(!Comments::visible(&pin.translated(-101., 0.), size));
    }

    #[test]
    fn a_page_move_and_rotation_follow_the_document_only_after_its_save() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("review.pdf");
        std::fs::write(&path, b"original").unwrap();
        let open = || Review::in_folder(&path, 2, &folder.path().join("comments")).unwrap();
        let mut viewer = reader(&[PROSE, PROSE]);
        viewer.edit.comments.attach(open());
        pin(&mut viewer);
        perform(
            &mut viewer,
            EditMessage::ChooseDestination(Some(Destination::Local)),
        );
        type_in(&mut viewer, "fix");
        perform(&mut viewer, EditMessage::CommitText);
        let comments = &mut viewer.edit.comments;
        let before = open().comments().to_vec();
        let sizes = [Size::new(600., 800.); 2];
        comments.restructure(
            &PageEdit::Reorder(vec![1, 0]),
            &HashMap::from([(0, 1), (1, 0)]),
            &sizes,
            None,
        );
        comments.restructure(
            &PageEdit::Rotate {
                pages: vec![1],
                quarter_turns: 1,
            },
            &HashMap::from([(0, 0), (1, 1)]),
            &sizes,
            None,
        );
        assert_eq!(open().comments(), before);
        let saved = comments.after_save(2).unwrap();
        std::fs::write(&path, b"updated PDF").unwrap();
        saved();
        let moved = open();
        let [l, _, r, b] = before[0].rect;
        assert_eq!(moved.comments()[0].page, 1);
        let [left, top, right, bottom] = moved.comments()[0].rect;
        assert_eq!([left, bottom], [800. - b, l]);
        assert_eq!([right - left, bottom - top], [r - l; 2]);
        comments.restructure(
            &PageEdit::Reorder(vec![1, 0]),
            &HashMap::from([(0, 1), (1, 0)]),
            &sizes,
            Some(before.clone()),
        );
        comments.after_save(2).unwrap()();
        assert_eq!(open().comments(), before);
    }
}
