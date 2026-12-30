//! Drag and drop in a document window: drops of pages, images, text and
//! files where they land, and drags of pages, selected text and areas out
//! to other windows and apps.

use std::path::PathBuf;
use std::sync::Arc;

use apochromatic_pdf::engine::Bitmap;
use apochromatic_pdf::worker::PageOutcome;
use iced::Task;

use super::{Message, PdfWindow, State};
use crate::drag::{self, Action, Dropped};
use crate::image::editor::spawn;
use crate::pdf::viewer::PdfMessage;
use crate::pdf::viewer::editing::{EditMessage, Outgoing};

/// Pages this window is dragging out, until the drag ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingPages {
    pages: Vec<usize>,
    /// The exact revision from which these pages were extracted.
    generation: u64,
    pub(super) local: bool,
}

impl PdfWindow {
    /// `x`, `y` in the window as a point in document space, when over the
    /// page canvas.
    fn document_point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let State::Ready(viewer) = &self.state else {
            return None;
        };
        let bounds = self.canvas_bounds.get();
        bounds
            .contains(iced::Point::new(x, y))
            .then_some((viewer.view.x + x - bounds.x, viewer.view.y + y - bounds.y))
    }

    /// Where among the pages a drop at window height `y` on the thumbnails
    /// goes.
    fn thumbnail_gap(&self, y: f32) -> Option<usize> {
        let bounds = self.thumbnails_bounds.get();
        self.drop_gap(y - bounds.y + self.thumbnails_view.0)
    }

    /// Whether `x`, `y` in the window is over the page canvas.
    pub fn is_over_pages(&self, x: f32, y: f32) -> bool {
        self.document_point(x, y).is_some()
    }

    /// Something is dragged over the window at `x`, `y`, or has left it
    /// (`None`): over the thumbnails, a line shows where it would go.
    pub fn drag_over(&mut self, at: Option<(f32, f32)>) {
        self.drop_hover = at
            .filter(|(x, _)| self.drops_on_pages(*x) && !self.image_mode && !self.read_only)
            .and_then(|(_, y)| self.thumbnail_gap(y));
    }

    /// Takes a drop at `x`, `y` in the window. With `to_panel` (Ctrl held),
    /// a drop over the page goes among the pages, at the end, as a drop on
    /// the thumbnails would. Returns files it does not take, for the app
    /// to open.
    pub fn drop_in(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        action: Action,
        to_panel: bool,
    ) -> (Task<Message>, Vec<PathBuf>) {
        self.drop_hover = None;
        if !matches!(self.state, State::Ready(_)) || self.read_only {
            // Nothing joins a presentation; dropped files open on their own.
            return (Task::none(), dropped_files(dropped));
        }
        let on_pages = self.drops_on_pages(x) && !self.image_mode;
        let to_pages = on_pages || (to_panel && !self.image_mode);
        // Where among the pages it goes: the line on the thumbnails, else
        // the end.
        let gap = if on_pages {
            self.thumbnail_gap(y)
        } else {
            self.viewer().map(|viewer| viewer.page_count())
        };
        let at = self.document_point(x, y);
        match dropped {
            Dropped::Pages(bytes) if !self.image_mode => {
                let State::Ready(viewer) = &mut self.state else {
                    return (Task::none(), Vec::new());
                };
                let gap =
                    if to_pages { gap } else { None }.unwrap_or_else(|| viewer.insertion_point());
                // Pages of this window, dragged out and back: moved or
                // copied here.
                if let Some(outgoing) = self.outgoing_pages.take()
                    && action == Action::Move
                {
                    if outgoing.generation != self.save_generation {
                        self.notice = Some(crate::fl!("image-mark-up-wait"));
                        return (Task::none(), Vec::new());
                    }
                    let task = viewer.move_pages(&outgoing.pages, gap);
                    return (self.viewer_task(task), Vec::new());
                }
                let task = viewer.insert_document(gap, bytes);
                (self.viewer_task(task), Vec::new())
            }
            Dropped::Pages(_) => {
                self.notice = Some(crate::fl!("drag-pages-need-document"));
                (Task::none(), Vec::new())
            }
            Dropped::Image(image) if to_pages => {
                self.insert_at = gap;
                (self.insert_images(vec![image]), Vec::new())
            }
            Dropped::Image(image) => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                    Arc::new(image),
                    at,
                ))),
                Vec::new(),
            ),
            Dropped::Text(text) => (
                self.viewer_update(PdfMessage::Editing(EditMessage::PasteText(text, at))),
                Vec::new(),
            ),
            // PDFs and images go in among the pages; other files open as
            // usual.
            Dropped::Files(paths) if to_pages => {
                let (pages, others): (Vec<_>, Vec<_>) =
                    paths.into_iter().partition(|path| becomes_pages(path));
                if pages.is_empty() {
                    return (Task::none(), others);
                }
                self.insert_at = gap;
                (self.insert_files(pages), others)
            }
            // One image file dropped on a page goes on it.
            Dropped::Files(paths) if at.is_some() && paths.len() == 1 => {
                let path = paths[0].clone();
                let Ok(Some(crate::filetype::FileKind::Image(format))) =
                    crate::filetype::detect_path(&path)
                else {
                    return self.ask_about_pdfs(paths);
                };
                (
                    Task::perform(
                        spawn(move || {
                            std::fs::read(&path)
                                .ok()
                                .and_then(|bytes| crate::paste::decode(&bytes, format))
                        }),
                        move |result| Message::DroppedImage(result.ok().flatten(), at),
                    ),
                    Vec::new(),
                )
            }
            Dropped::Files(paths) => self.ask_about_pdfs(paths),
            Dropped::Nothing => (Task::none(), Vec::new()),
        }
    }

    /// Tells an image's markup whether the pointer is over the image
    /// window's sidebar.
    pub fn set_pointer_over_outer_sidebar(&mut self, over: bool) {
        self.pointer_over_sidebar = over.then_some(0);
    }

    /// Whether an image annotation is being moved by its body.
    pub(super) fn moving_image(&self) -> bool {
        self.viewer()
            .is_some_and(|viewer| viewer.moving_image().is_some())
    }

    /// An image annotation moved over the sidebar shows the line where it
    /// would go; let go there, it becomes a page (or, in an image's markup,
    /// an image of the window) instead of moving on its page. Shift, or
    /// Command on macOS, moves it there. `None` leaves the message to the
    /// viewer. The page canvas does not see where the pointer is outside
    /// it, so the sidebar tracks that.
    pub(super) fn image_to_panel(&mut self, message: &PdfMessage) -> Option<Task<Message>> {
        if !matches!(message, PdfMessage::Release { .. }) || !self.moving_image() {
            return None;
        }
        self.drop_hover = None;
        let gap = self.pointer_over_sidebar?;
        let moving = self.modifiers.shift() || (cfg!(target_os = "macos") && self.modifiers.logo());
        let State::Ready(viewer) = &mut self.state else {
            return None;
        };
        let (page, annotation) = viewer
            .moving_image()
            .map(|(page, annotation)| (page, annotation.clone()))?;
        viewer.cancel_move();
        let render = viewer.render_annotation(page, &annotation);
        let id = annotation.id;
        Some(Task::perform(render, move |result| {
            Message::AnnotationRendered(result, gap, page, id.clone(), moving)
        }))
    }

    pub(super) fn annotation_rendered(
        &mut self,
        result: Result<Bitmap, String>,
        gap: usize,
        page: usize,
        id: String,
        moving: bool,
    ) -> Task<Message> {
        let image = match result {
            Ok(image) => image,
            Err(error) => {
                self.notice = Some(error);
                return Task::none();
            }
        };
        let added = if self.image_mode {
            self.effects.push(super::Effect::ToSidebar(image));
            Task::none()
        } else {
            self.insert_at = Some(gap);
            self.insert_images(vec![image])
        };
        if !moving {
            return added;
        }
        let Some(viewer) = self.viewer_mut() else {
            return added;
        };
        let removed = viewer.remove_annotation(page, &id);
        Task::batch([added, self.viewer_task(removed)])
    }

    /// PDFs dropped on the page: the window asks whether they join this
    /// document or open in their own windows. Other files open.
    fn ask_about_pdfs(&mut self, paths: Vec<PathBuf>) -> (Task<Message>, Vec<PathBuf>) {
        if self.image_mode {
            return (Task::none(), paths);
        }
        let (pdfs, others): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| {
            matches!(
                crate::filetype::detect_path(path),
                Ok(Some(crate::filetype::FileKind::Pdf))
            )
        });
        if !pdfs.is_empty() {
            self.dropped_pdfs = Some(pdfs);
        }
        (Task::none(), others)
    }

    /// The answer about dropped PDFs: added at the end, opened in their
    /// own windows, or neither.
    pub(super) fn dropped_pdfs_choice(&mut self, choice: PdfDropChoice) -> Task<Message> {
        let Some(paths) = self.dropped_pdfs.take() else {
            return Task::none();
        };
        match choice {
            PdfDropChoice::Add => {
                self.insert_at = self.viewer().map(|viewer| viewer.page_count());
                self.insert_files(paths)
            }
            PdfDropChoice::Open => {
                self.effects.push(super::Effect::Open(paths));
                Task::none()
            }
            PdfDropChoice::Cancel => Task::none(),
        }
    }

    pub(super) fn dropped_pdfs_dialog<'a>(
        &'a self,
        base: iced::Element<'a, Message>,
    ) -> iced::Element<'a, Message> {
        use crate::ui::button::Kind as ButtonKind;
        use crate::ui::{self, Icon, component};
        let Some(paths) = &self.dropped_pdfs else {
            return base;
        };
        let body = match paths.as_slice() {
            [path] => crate::fl!(
                "drop-pdf-body",
                name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            _ => crate::fl!("drop-pdfs-body", count = paths.len()),
        };
        component::dialog(
            base,
            Some(Icon::NoteAdd),
            crate::fl!("drop-pdf-title"),
            body,
            vec![
                ui::button(ButtonKind::Outlined, crate::fl!("common-cancel"))
                    .on_press(Message::DroppedPdfs(PdfDropChoice::Cancel))
                    .into(),
                ui::button(ButtonKind::Outlined, crate::fl!("drop-pdf-open"))
                    .on_press(Message::DroppedPdfs(PdfDropChoice::Open))
                    .into(),
                ui::button(ButtonKind::Filled, crate::fl!("drop-pdf-add"))
                    .on_press(Message::DroppedPdfs(PdfDropChoice::Add))
                    .into(),
            ],
        )
    }

    pub(super) fn dropped_image(
        &mut self,
        image: Option<Bitmap>,
        at: Option<(f32, f32)>,
    ) -> Task<Message> {
        match image {
            Some(image) => self.viewer_update(PdfMessage::Editing(EditMessage::PasteImage(
                Arc::new(image),
                at,
            ))),
            None => {
                self.notice = Some(crate::fl!("drag-image-unsupported"));
                Task::none()
            }
        }
    }

    /// Starts dragging selected text or an area out of the document.
    pub(super) fn drag_out(&mut self, out: Outgoing) -> Task<Message> {
        match out {
            Outgoing::Text(text) => {
                self.start_drag(drag::text_data(&text), None, false);
                Task::none()
            }
            Outgoing::Area(page, rect) => {
                let State::Ready(viewer) = &self.state else {
                    return Task::none();
                };
                match viewer.render_area(page, rect) {
                    Some(render) => Task::perform(render, Message::AreaDragReady),
                    None => Task::none(),
                }
            }
        }
    }

    pub(super) fn area_drag_ready(&mut self, result: Result<Bitmap, String>) -> Task<Message> {
        let bitmap = match result {
            Ok(bitmap) => bitmap,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-area-failed", error = error));
                return Task::none();
            }
        };
        let Some(png) = drag::png(&bitmap) else {
            return Task::none();
        };
        let icon = drag::icon(bitmap.width, bitmap.height, &bitmap.pixels);
        self.start_drag(vec![("image/png".to_owned(), png)], icon, false);
        Task::none()
    }

    /// The pages dragged out of the window are ready to go, as a PDF.
    pub(super) fn pages_drag_ready(
        &mut self,
        pages: Vec<usize>,
        generation: u64,
        result: Result<Vec<u8>, String>,
    ) -> Task<Message> {
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(error) => {
                self.notice = Some(crate::fl!("drag-pages-failed", error = error));
                return Task::none();
            }
        };
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        if self.save_generation != generation || viewer.edit.awaiting_changes() {
            self.notice = Some(crate::fl!("image-mark-up-wait"));
            return Task::none();
        }
        let local = pages
            .iter()
            .any(|page| viewer.edit.comments.pages.contains_key(page));
        let stem = self
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| crate::fl!("drag-file-pages"));
        let labels: Vec<String> = pages.iter().map(|page| viewer.page_label(*page)).collect();
        let name = match labels.as_slice() {
            [one] => crate::fl!("drag-file-one-page", name = stem, page = one.as_str()),
            [first, .., last] => crate::fl!(
                "drag-file-page-range",
                name = stem,
                first = first.as_str(),
                last = last.as_str()
            ),
            [] => stem,
        };
        let name = format!("{name}.pdf");
        let mut data = vec![
            (crate::paste::PAGES_TYPE.to_owned(), bytes.clone()),
            ("application/pdf".to_owned(), bytes.clone()),
        ];
        // File managers take a file.
        if let Some(path) = drag::temp_file(&name, &bytes) {
            data.insert(1, ("text/uri-list".to_owned(), drag::uri_list(&path)));
        }
        let icon = pages
            .first()
            .and_then(|page| viewer.previews.get(page))
            .and_then(drag::icon_from_handle);
        // Pages of a presentation can be copied out, never moved.
        if self.start_drag(data, icon, !self.read_only) {
            self.outgoing_pages = Some(OutgoingPages {
                pages,
                generation,
                local,
            });
        }
        Task::none()
    }

    fn start_drag(
        &mut self,
        data: Vec<(String, Vec<u8>)>,
        icon: Option<drag::Icon>,
        allow_move: bool,
    ) -> bool {
        let started = drag::start(data, icon, allow_move);
        if started {
            self.drag_started = true;
        } else {
            self.notice = Some(crate::fl!("drag-start-failed"));
        }
        started
    }

    /// Whether this window started the drag under way; the app tells it
    /// how the drag ended.
    pub fn take_drag_started(&mut self) -> bool {
        std::mem::take(&mut self.drag_started)
    }

    /// An internal move takes ownership before the desktop ends the drag.
    pub fn take_pages(&mut self) -> Option<OutgoingPages> {
        self.outgoing_pages.take()
    }

    /// Only an external move still has pages for SourceEnded to remove.
    pub fn drag_ended(&mut self, action: Option<Action>) -> Task<Message> {
        let Some(outgoing) = self.take_pages() else {
            return Task::none();
        };
        if action == Some(Action::Move) {
            self.remove_moved_pages(outgoing)
        } else {
            Task::none()
        }
    }

    /// Preserve the source when a drop is refused, the worker rejects the
    /// insertion, or only some of the intended pages were inserted.
    pub fn accept_move(
        &mut self,
        x: f32,
        y: f32,
        dropped: Dropped,
        to_panel: bool,
        source: iced::window::Id,
        pages: OutgoingPages,
    ) -> Task<Message> {
        let (task, _) = self.drop_in(x, y, dropped, Action::Copy, to_panel);
        task.map(move |message| match message {
            Message::Viewer(reply) if matches!(
                &reply,
                PdfMessage::Restructured(_, Ok(result))
                    if matches!(result.outcome, PageOutcome::Inserted { count, .. } if count == pages.pages.len())
            ) => Message::MoveInserted(source, pages.clone(), Box::new(reply)),
            other => other,
        })
    }

    /// Write the accepted insertion now. A later, unrelated successful
    /// autosave cannot authorize this move if this particular write failed.
    pub(super) fn save_move(
        &mut self,
        source: iced::window::Id,
        pages: OutgoingPages,
        reply: PdfMessage,
    ) -> Task<Message> {
        let update = self.viewer_update(reply);
        let Some(save) = self.flush() else {
            return update;
        };
        let finish = save.map(move |message| match message {
            Message::Saved(generation, Ok(())) => {
                Message::MoveSaved(source, pages.clone(), generation)
            }
            other => other,
        });
        Task::batch([update, finish])
    }

    /// A local review is not part of the PDF transfer. Leave its original
    /// pages intact. Also never delete pages by index after another edit.
    pub fn remove_moved_pages(&mut self, outgoing: OutgoingPages) -> Task<Message> {
        if self.read_only {
            return Task::none();
        }
        let State::Ready(viewer) = &mut self.state else {
            return Task::none();
        };
        if outgoing.local
            || outgoing
                .pages
                .iter()
                .any(|page| viewer.edit.comments.pages.contains_key(page))
        {
            self.notice = Some(crate::fl!("pages-local-copy"));
            return Task::none();
        }
        if self.save_generation != outgoing.generation
            || viewer.edit.awaiting_changes()
            || viewer.edit.text.is_some()
            || viewer.edit.field.is_some()
        {
            self.notice = Some(crate::fl!("pages-copied", count = outgoing.pages.len()));
            return Task::none();
        }
        viewer.selected_pages = outgoing.pages.into_iter().collect();
        let task = viewer.remove_pages();
        self.viewer_task(task)
    }
}

/// What dropped PDFs become: added to the document or opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfDropChoice {
    Add,
    Open,
    Cancel,
}

/// Whether a file dropped among the pages goes in as pages: a PDF, or an
/// image as a page of its own.
fn becomes_pages(path: &std::path::Path) -> bool {
    matches!(
        crate::filetype::detect_path(path),
        Ok(Some(
            crate::filetype::FileKind::Pdf | crate::filetype::FileKind::Image(_)
        ))
    )
}

fn dropped_files(dropped: Dropped) -> Vec<PathBuf> {
    match dropped {
        Dropped::Files(paths) => paths,
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod page_moves {
    use super::*;
    use crate::pdf::viewer::editing::Destination;
    use crate::pdf::window::Effect;
    use apochromatic_pdf::annotation::{Annotation, Kind};
    use apochromatic_pdf::engine::Engine;
    use apochromatic_pdf::geometry::{Rect, Size};
    use apochromatic_pdf::mupdf_engine::MupdfEngine;
    use iced::futures::{StreamExt, executor::block_on};
    use iced::widget::text_editor;
    use iced::window::Id;

    // Only drive the actual worker replies involved in the move. No window,
    // native drag, user PDF, clipboard, or version history is needed.
    fn reply(task: Task<Message>) -> Message {
        let mut messages = iced_runtime::task::into_stream(task).expect("worker task");
        block_on(async {
            while let Some(action) = messages.next().await {
                if let iced_runtime::Action::Output(message) = action
                    && matches!(
                        message,
                        Message::Opened(..)
                            | Message::Viewer(PdfMessage::Restructured(..))
                            | Message::MoveInserted(..)
                            | Message::MoveSaved(..)
                            | Message::Saved(..)
                    )
                {
                    return message;
                }
            }
            panic!("no worker reply")
        })
    }

    fn document(folder: &tempfile::TempDir, name: &str) -> PdfWindow {
        let path = folder.path().join(name);
        let mut pdf = apochromatic_pdf::PictureDocument::new();
        let image = Bitmap {
            width: 1,
            height: 1,
            pixels: vec![90, 0, 0, 255],
        };
        for width in [120., 240.] {
            pdf.add(
                &image,
                Size::new(width, 320.),
                Rect::new(0., 0., width, 320.),
            )
            .unwrap();
        }
        std::fs::write(&path, pdf.finish().unwrap()).unwrap();
        let (mut window, open) = PdfWindow::open(path);
        let _ = window.update(reply(open));
        window.original_kept = true;
        assert_eq!(window.viewer().unwrap().page_count(), 2);
        window
    }

    fn begin(window: &mut PdfWindow, local: bool) -> Dropped {
        let viewer = window.viewer_mut().unwrap();
        if local {
            let mut note = Annotation::new("a".to_owned(), Kind::Note, Rect::new(1., 2., 25., 26.));
            note.contents = "private".to_owned();
            viewer.edit.comments.pages.insert(0, vec![note]);
        }
        let pages = vec![0];
        let bytes = block_on(viewer.handle.extract(pages.clone()))
            .unwrap()
            .unwrap();
        window.outgoing_pages = Some(OutgoingPages {
            pages,
            generation: window.save_generation,
            local,
        });
        Dropped::Pages(Arc::new(bytes))
    }

    #[test]
    fn only_a_saved_insertion_can_remove_pages_from_the_source() {
        for local in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut source = document(&dir, "from.pdf");
            let mut target = document(&dir, "to.pdf");
            let id = Id::unique();
            let bytes = begin(&mut source, local);
            let pages = source.take_pages().unwrap();
            let insert = target.accept_move(0., 0., bytes, true, id, pages);
            // The desktop can finish before the very first worker reply.
            assert_eq!(source.drag_ended(Some(Action::Move)).units(), 0);
            assert!(!source.viewer().unwrap().edit.awaiting_changes());
            let write = target.update(reply(insert));
            assert!(target.take_effects().is_empty());
            let _ = target.update(reply(write));
            let saved = MupdfEngine.open(&target.path).unwrap();
            assert_eq!(saved.page_count().unwrap(), 3);
            assert!(saved.annotations(2).unwrap().is_empty());
            let [Effect::PagesMoved(origin, moved)] = &target.take_effects()[..] else {
                panic!("missing receipt");
            };
            assert_eq!(*origin, id);
            let removal = source.remove_moved_pages(moved.clone());
            if local {
                assert_eq!(removal.units(), 0);
                assert!(
                    source
                        .viewer()
                        .unwrap()
                        .edit
                        .comments
                        .pages
                        .contains_key(&0)
                );
                assert!(source.notice.is_some() && target.notice.is_some());
                assert_eq!(source.viewer().unwrap().page_count(), 2);
            } else {
                let _ = source.update(reply(removal));
                let saved = reply(source.flush().unwrap());
                let _ = source.update(saved);
                let original = MupdfEngine.open(&source.path).unwrap();
                assert_eq!(original.page_count().unwrap(), 1);
                assert_eq!(original.page_size(0).unwrap().width, 240.);
            }
        }
    }

    #[test]
    fn refused_insert_and_failed_write_never_authorize_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = document(&dir, "from.pdf");
        let mut target = document(&dir, "to.pdf");
        let id = Id::unique();
        target.viewer_mut().unwrap().edit.area = Some((0, Rect::new(1., 2., 50., 50.)));
        for message in [
            EditMessage::SetTool(crate::pdf::markup::Tool::Comment),
            EditMessage::ChooseDestination(Some(Destination::Pdf)),
            EditMessage::TextAction(text_editor::Action::Edit(text_editor::Edit::Insert('X'))),
        ] {
            let _ = target.update(Message::Edit(message));
        }
        let dropped = begin(&mut source, false);
        let pages = source.take_pages().unwrap();
        let _ = target.accept_move(0., 0., dropped, true, id, pages);
        assert!(target.viewer().unwrap().edit.has_draft());
        assert!(!target.viewer().unwrap().edit.awaiting_changes());
        assert_eq!(source.drag_ended(Some(Action::Move)).units(), 0);
        assert!(target.take_effects().is_empty());
        let _ = target.update(Message::Edit(EditMessage::CancelText));
        let _ = begin(&mut source, false);
        let pages = source.take_pages().unwrap();
        let broken = Dropped::Pages(Arc::new(b"bad PDF".to_vec()));
        let failure = reply(target.accept_move(0., 0., broken, true, id, pages));
        assert!(matches!(
            failure,
            Message::Viewer(PdfMessage::Restructured(_, Err(_)))
        ));
        let _ = target.update(failure);
        assert!(target.take_effects().is_empty());
        assert_eq!(source.drag_ended(Some(Action::Move)).units(), 0);
        let dropped = begin(&mut source, false);
        let pages = source.take_pages().unwrap();
        let insert = target.accept_move(0., 0., dropped, true, id, pages);
        target.path = dir.path().join("absent/to.pdf");
        let write = target.update(reply(insert));
        let failed = reply(write);
        assert!(matches!(failed, Message::Saved(_, Err(_))));
        let _ = target.update(failed);
        assert!(target.take_effects().is_empty());
        assert_eq!(source.drag_ended(Some(Action::Move)).units(), 0);
        assert!(!source.viewer().unwrap().edit.awaiting_changes());
    }

    #[test]
    fn a_returning_drag_reorders_once_with_its_local_comment() {
        let dir = tempfile::tempdir().unwrap();
        let mut window = document(&dir, "from.pdf");
        let dropped = begin(&mut window, true);
        let (reorder, _) = window.drop_in(0., 0., dropped, Action::Move, true);
        assert_eq!(window.drag_ended(Some(Action::Move)).units(), 0);
        let _ = window.update(reply(reorder));
        let viewer = window.viewer().unwrap();
        assert_eq!(viewer.page_count(), 2);
        assert_eq!(viewer.info.page_sizes[1].width, 120.);
        assert_eq!(viewer.edit.comments.pages[&1][0].contents, "private");
        assert_eq!(viewer.edit.history.changes(), 1);
    }

    #[test]
    fn stale_source_indices_are_never_deleted_and_external_moves_still_work() {
        let dir = tempfile::tempdir().unwrap();
        let mut window = document(&dir, "from.pdf");
        let _ = begin(&mut window, false);
        window.save_generation += 1;
        assert_eq!(window.drag_ended(Some(Action::Move)).units(), 0);
        let _ = begin(&mut window, false);
        assert_eq!(window.drag_ended(Some(Action::Copy)).units(), 0);
        let _ = begin(&mut window, false);
        let moved = window.drag_ended(Some(Action::Move));
        let _ = window.update(reply(moved));
        assert_eq!(window.viewer().unwrap().page_count(), 1);
    }
}
