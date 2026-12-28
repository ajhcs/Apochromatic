//! Marking the selected text: for redaction, as a highlight, or with a
//! notation. A page that was never on screen has no text yet. Then the
//! marks wait until every selected page was read, and a page that cannot
//! be read is named rather than left out in silence.

use std::collections::BTreeSet;

use apochromatic_pdf::reading::{PageText, Selection};

use super::{
    Annotation, Editing, Kind, Notation, PdfMessage, PdfViewer, Quad, Request, Rgb, Style, Task,
    TextMarkup, Tool, new_id, redaction, rough,
};
use crate::pdf::viewer::TextSelection;

/// What selected text is marked with, in the colors that were chosen when
/// it was asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Marker {
    /// One mark per line.
    Redact,
    /// One mark per page.
    Highlight(TextMarkup, Rgb),
    Comment,
    Notation(Notation, Style),
}

/// Marks asked for before the text of every selected page was there.
#[derive(Debug)]
pub(super) struct Waiting {
    marker: Marker,
    /// What was selected then, which is marked whatever is selected since.
    selection: TextSelection,
    /// Pages whose text has yet to come.
    missing: BTreeSet<usize>,
    /// How many changes were made before.
    changes: usize,
}

impl Marker {
    /// The marks for the text in `range` of a page.
    fn marks(self, text: &PageText, range: Selection) -> Vec<Annotation> {
        let rects = text.rects(range);
        match self {
            Marker::Redact => rects.into_iter().map(redaction).collect(),
            Marker::Comment | Marker::Highlight(..) => {
                let quads: Vec<Quad> = rects.into_iter().map(Quad::from).collect();
                let Some(rect) = quads.iter().map(Quad::bounds).reduce(|a, b| a.union(&b)) else {
                    return Vec::new();
                };
                let Marker::Highlight(style, color) = self else {
                    return vec![super::comments::target(
                        &new_id(),
                        Kind::Markup {
                            style: TextMarkup::Highlight,
                            quads,
                        },
                        rect,
                    )];
                };
                let mut annotation = Annotation::new(new_id(), Kind::Markup { style, quads }, rect);
                annotation.style.color = Some(color);
                annotation.contents = text.text(range);
                annotation.subject = Some(
                    match style {
                        TextMarkup::Highlight => "Highlight",
                        TextMarkup::Underline => "Underline",
                        TextMarkup::StrikeOut => "Strikethrough",
                        TextMarkup::Squiggly => "Squiggly",
                    }
                    .into(),
                );
                vec![annotation]
            }
            Marker::Notation(kind, style) => {
                rough::for_lines(kind, rects.into_iter(), style, rough::next_seed())
                    .into_iter()
                    .collect()
            }
        }
    }
}

impl Editing {
    /// Whether there is something to undo: a change, or marks on their way.
    pub fn can_undo(&self) -> bool {
        !self.waiting.is_empty() || self.history.can_undo()
    }

    /// Whether marks on their way were asked for after every change that
    /// was made, so that undoing takes them back first.
    pub(super) fn marks_came_last(&self) -> bool {
        (self.waiting.last()).is_some_and(|marks| marks.changes >= self.history.changes())
    }
}

impl PdfViewer {
    /// Marks the selected text, once the text of every selected page is
    /// there. Until then it stays selected.
    pub(super) fn mark_selection(&mut self, marker: Marker) -> Task<PdfMessage> {
        let Some(selection) = self.selection else {
            return Task::none();
        };
        let missing = self.unread(&selection);
        if missing.is_empty() {
            return self.mark(marker, selection);
        }
        let mut waiting = self.edit.waiting.iter();
        if waiting.any(|marks| marks.marker == marker && marks.selection == selection) {
            // Asked for twice, as nothing showed yet.
            return Task::none();
        }
        let load = self.load_texts(&missing);
        self.edit.waiting.push(Waiting {
            marker,
            selection,
            missing,
            changes: self.edit.history.changes(),
        });
        load
    }

    /// The text of `page` came, or never will. Makes the marks that waited
    /// for nothing else.
    pub(in crate::pdf::viewer) fn mark_when_read(&mut self, page: usize) -> Task<PdfMessage> {
        let ready = self.edit.waiting.extract_if(.., |marks| {
            marks.missing.remove(&page);
            marks.missing.is_empty()
        });
        let mut ready: Vec<Waiting> = ready.collect();
        // One notice shows at a time, and one about a redaction must.
        ready.sort_by_key(|marks| marks.marker == Marker::Redact);
        Task::batch((ready.into_iter()).map(|marks| self.mark(marks.marker, marks.selection)))
    }

    /// Whether marks wait for the text of `page`.
    pub(in crate::pdf::viewer) fn marks_wait_for(&self, page: usize) -> bool {
        let mut waiting = self.edit.waiting.iter();
        waiting.any(|marks| marks.missing.contains(&page))
    }

    /// Whether marks that were asked for are not made yet.
    pub fn is_marking(&self) -> bool {
        !self.edit.waiting.is_empty()
    }

    pub(super) fn cancel_pending_comments(&mut self) {
        self.edit
            .waiting
            .retain(|pending| pending.marker != Marker::Comment);
    }

    /// Takes back the marks that are not made yet. Returns whether there
    /// were any.
    pub fn cancel_marks(&mut self) -> bool {
        !std::mem::take(&mut self.edit.waiting).is_empty()
    }

    /// Marks `selection` on every page whose text is there, and says which
    /// pages that leaves out.
    fn mark(&mut self, marker: Marker, selection: TextSelection) -> Task<PdfMessage> {
        let mut marks = Vec::new();
        for page in selection.pages() {
            // A page without text, such as a scan, has no range.
            let Some((text, range)) = (self.texts.get(&page).cloned())
                .and_then(|text| Some((text, self.selected_on(&selection, page)?)))
            else {
                continue;
            };
            marks.extend((marker.marks(&text, range).into_iter()).map(|mark| (page, mark)));
        }
        // Only an explicit Comment opens a composer. It is still a draft
        // and should not interrupt someone who selected something else.
        if marker == Marker::Comment {
            if self.selection == Some(selection)
                && self.edit.text.is_none()
                && self.edit.drag.is_none()
            {
                let unread = self.unread(&selection);
                if !unread.is_empty() {
                    self.requests.push(Request::Notice(crate::fl!(
                        "markup-text-unread",
                        count = unread.len(),
                        pages = self.page_names(&unread)
                    )));
                } else {
                    self.selection = None;
                    self.begin_comment(marks);
                }
            }
            return Task::none();
        }
        let tasks: Vec<_> = marks
            .into_iter()
            .map(|(page, mark)| self.add(page, mark, None, false))
            .collect();
        let unread = self.unread(&selection);
        if !unread.is_empty() {
            let (count, pages) = (unread.len(), self.page_names(&unread));
            self.requests.push(Request::Notice(match marker {
                Marker::Redact => {
                    crate::fl!("markup-redact-unread", count = count, pages = pages)
                }
                _ => crate::fl!("markup-text-unread", count = count, pages = pages),
            }));
        }
        // Something else may be selected by now, which stays so.
        if self.selection == Some(selection) {
            self.selection = None;
            // A drag over a scan or image can leave an empty text selection.
            // Keep the chosen tool armed if there was nothing to mark.
            if let Marker::Notation(kind, _) = marker
                && tasks.is_empty()
                && self.edit.tool == Tool::Select
            {
                self.edit.tool = Tool::Notation(kind);
            }
        }
        Task::batch(tasks)
    }

    /// The labels of `pages`, a run of them as its first and last.
    pub(in crate::pdf::viewer) fn page_names(&self, pages: &BTreeSet<usize>) -> String {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for &page in pages {
            match runs.last_mut() {
                Some((_, last)) if *last + 1 == page => *last = page,
                _ => runs.push((page, page)),
            }
        }
        let name = |&(first, last): &(usize, usize)| {
            let first_label = self.page_label(first);
            if first == last {
                return first_label;
            }
            format!("{first_label}–{}", self.page_label(last))
        };
        runs.iter().map(name).collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use apochromatic_pdf::engine::Engine;
    use apochromatic_pdf::mupdf_engine::MupdfEngine;
    use apochromatic_pdf::text::TextLayout;
    use apochromatic_pdf::worker::{DocumentHandle, Edit, Opened, RenderPool};
    use iced::futures::executor::block_on;

    use super::super::EditMessage;
    use super::*;
    use crate::pdf::history::Step;
    use crate::pdf::viewer::Extend;
    use crate::pdf::viewer::selection::tests::{
        PROSE, Running, click, drag, notices, reader, selected, spot,
    };
    use crate::pdf::viewer::tests::PAGE;

    /// The tools that mark selected text, and how many marks each makes of
    /// a page of `PROSE`.
    const TOOLS: [(Tool, usize); 3] = [
        (Tool::Redact, 3),
        (Tool::Highlight(TextMarkup::Highlight), 1),
        (Tool::Notation(Notation::Underline), 1),
    ];

    fn choose(viewer: &mut PdfViewer, tool: Tool) -> Task<PdfMessage> {
        viewer.update(PdfMessage::Editing(EditMessage::SetTool(tool)))
    }

    /// The pages of `PROSE`, all selected with the keyboard, with the text
    /// of page 1 not there yet.
    fn unseen_page() -> (PdfViewer, Arc<PageText>) {
        let mut viewer = reader(&[PROSE, PROSE, PROSE]);
        let missing = viewer.texts.remove(&1).unwrap();
        let start = spot(&viewer, 0, 0, 0.0);
        click(&mut viewer, start, 1);
        let _ = viewer.update(PdfMessage::Extend(Extend::Document { end: true }));
        viewer.take_requests();
        (viewer, missing)
    }

    /// The page of every mark made, first to last. Undoes them.
    fn marks(viewer: &mut PdfViewer) -> Vec<usize> {
        let mut pages = Vec::new();
        while let Some(step) = viewer.edit.history.undo() {
            match step {
                Step::Annotation(page, edit) if matches!(*edit, Edit::Remove(_)) => {
                    pages.push(page);
                }
                step => panic!("{step:?} is not a mark"),
            }
        }
        pages.reverse();
        pages
    }

    #[test]
    fn marks_wait_for_pages_never_seen() {
        for (tool, each) in TOOLS {
            let (mut viewer, missing) = unseen_page();
            let _ = choose(&mut viewer, tool);
            assert!(!viewer.edit.history.can_undo(), "{tool:?} left a page out");
            let _ = viewer.update(PdfMessage::TextReady(1, Some(missing)));
            let expected: Vec<usize> = (0..3).flat_map(|page| vec![page; each]).collect();
            assert_eq!(marks(&mut viewer), expected, "{tool:?}");
            assert_eq!(viewer.selection, None);
            assert_eq!(notices(&mut viewer), [""; 0]);
        }
    }

    #[test]
    fn a_page_that_cannot_be_read_is_named() {
        let unread = [
            PdfMessage::TextReady(1, None),
            // Without the page there is no text either.
            PdfMessage::DisplayReady(1, None),
        ];
        for (tool, each) in TOOLS {
            for answer in unread.clone() {
                let (mut viewer, _) = unseen_page();
                let _ = choose(&mut viewer, tool);
                let _ = viewer.update(answer.clone());
                let expected: Vec<usize> =
                    [0, 2].iter().flat_map(|&page| vec![page; each]).collect();
                assert_eq!(marks(&mut viewer), expected, "{tool:?}, {answer:?}");
                let notices = notices(&mut viewer);
                assert_eq!(notices.len(), 1, "{tool:?}, {answer:?}");
                assert!(notices[0].contains("page 2"), "{}", notices[0]);
                assert_eq!(viewer.selection, None);
                // It is not asked for over and over.
                assert!(!viewer.texts_requested.contains(&1));
            }
        }
    }

    #[test]
    fn a_page_without_text_has_nothing_to_mark() {
        for (tool, each) in TOOLS {
            let (mut viewer, _) = unseen_page();
            let _ = choose(&mut viewer, tool);
            let scan = PageText::new(&TextLayout::default(), PAGE);
            let _ = viewer.update(PdfMessage::TextReady(1, Some(Arc::new(scan))));
            let expected: Vec<usize> = [0, 2].iter().flat_map(|&page| vec![page; each]).collect();
            assert_eq!(marks(&mut viewer), expected, "{tool:?}");
            assert_eq!(notices(&mut viewer), [""; 0]);
            // Nor does it count as unread when it was there all along.
            let mut viewer = reader(&[PROSE, &[]]);
            viewer.select_all();
            let _ = choose(&mut viewer, tool);
            assert_eq!(marks(&mut viewer), vec![0; each], "{tool:?}");
            assert_eq!(notices(&mut viewer), [""; 0]);
        }
    }

    #[test]
    fn what_was_selected_is_marked_whatever_is_selected_since() {
        let (mut viewer, missing) = unseen_page();
        let _ = choose(&mut viewer, Tool::Redact);
        // Until then it stays selected, and asking again changes nothing.
        assert!(viewer.selection.is_some());
        let _ = choose(&mut viewer, Tool::Redact);
        let (from, to) = (spot(&viewer, 0, 0, 4.0), spot(&viewer, 0, 0, 9.0));
        click(&mut viewer, from, 1);
        assert_eq!(viewer.selection, None);
        drag(&mut viewer, from, to, 1);
        assert_eq!(selected(&viewer), "first");
        // Even if page 2 has left the view, the pending redaction needs it.
        viewer.let_go_of_text(|page| page == 0);
        let _ = viewer.update(PdfMessage::TextReady(1, Some(missing)));
        assert_eq!(selected(&viewer), "first");
        assert_eq!(marks(&mut viewer), [0, 0, 0, 1, 1, 1, 2, 2, 2]);
    }

    #[test]
    fn marks_that_wait_for_different_pages_are_all_made() {
        let mut viewer = reader(&[PROSE, PROSE, PROSE, PROSE]);
        let (one, two) = (viewer.texts.remove(&1), viewer.texts.remove(&2));
        let _ = viewer.update(PdfMessage::ViewChanged(viewer.view, (0.0, 0.0)));
        let highlighter = Tool::Highlight(TextMarkup::Highlight);
        let _ = choose(&mut viewer, highlighter);
        let _ = viewer.update(PdfMessage::Secured(Ok(())));
        for (from, to) in [(0, 1), (2, 3)] {
            let (from, to) = (spot(&viewer, from, 0, 2.0), spot(&viewer, to, 1, 9.0));
            drag(&mut viewer, from, to, 1);
        }
        assert!(viewer.marks_wait_for(1) && viewer.marks_wait_for(2));
        let _ = viewer.update(PdfMessage::TextReady(2, two));
        assert!(viewer.edit.history.can_undo() && viewer.is_marking());
        let _ = viewer.update(PdfMessage::TextReady(1, one));
        assert!(!viewer.is_marking());
        assert_eq!(marks(&mut viewer), [2, 3, 0, 1]);
        assert_eq!(viewer.edit.tool, highlighter);
    }

    #[test]
    fn a_click_with_the_highlighter_waits_for_nothing() {
        let mut viewer = reader(&[PROSE]);
        viewer.texts.clear();
        let _ = choose(&mut viewer, Tool::Highlight(TextMarkup::Highlight));
        let _ = viewer.update(PdfMessage::Secured(Ok(())));
        let at = spot(&viewer, 0, 0, 2.0);
        click(&mut viewer, at, 1);
        assert!(!viewer.is_marking());
        assert_eq!(viewer.selection, None);
        assert_eq!(notices(&mut viewer), [""; 0]);
    }

    #[test]
    fn a_copy_that_waits_too_still_has_its_selection() {
        let (mut viewer, missing) = unseen_page();
        let _ = viewer.copy_selection();
        let _ = choose(&mut viewer, Tool::Redact);
        let _ = viewer.update(PdfMessage::TextReady(1, Some(missing)));
        assert!(!viewer.cancel_copy());
        assert_eq!(marks(&mut viewer).len(), 9);
    }

    #[test]
    fn marks_on_their_way_can_be_taken_back() {
        let (mut viewer, missing) = unseen_page();
        let _ = viewer.add(0, redaction(Default::default()), None, false);
        let _ = choose(&mut viewer, Tool::Redact);
        let _ = viewer.add(2, redaction(Default::default()), None, false);
        // Undo goes back in the order things were asked for.
        let _ = viewer.update(PdfMessage::Editing(EditMessage::Undo));
        assert!(viewer.is_marking() && viewer.edit.history.changes() == 1);
        let _ = viewer.update(PdfMessage::Editing(EditMessage::Undo));
        assert!(!viewer.is_marking() && viewer.edit.history.changes() == 1);
        let _ = choose(&mut viewer, Tool::Redact);
        assert!(viewer.cancel_marks());
        let _ = viewer.update(PdfMessage::TextReady(1, Some(missing)));
        assert_eq!(marks(&mut viewer), [0]);
    }

    #[test]
    fn unread_pages_are_named_in_short() {
        let mut viewer = reader(&[PROSE; 9]);
        viewer.info.page_labels[0] = Some("iv".into());
        let names = |pages: &[usize]| viewer.page_names(&pages.iter().copied().collect());
        assert_eq!(names(&[0]), "iv");
        assert_eq!(names(&[0, 2, 3, 4, 8]), "iv, 3–5, 9");
    }

    /// A PDF of `count` pages with `lines` lines of secrets each.
    fn secrets(count: usize, lines: usize) -> Vec<u8> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!(
                "<< /Type /Pages /Count {count} /Kids [{}] >>",
                (0..count)
                    .map(|page| format!("{} 0 R ", 4 + page * 2))
                    .collect::<String>()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        for page in 0..count {
            let text: String = (0..lines)
                .map(|line| {
                    let y = 700 - line * 14;
                    format!("BT /F1 12 Tf 72 {y} Td (SECRET {page} {line}) Tj ET\n")
                })
                .collect();
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents {} 0 R \
                 /Resources << /Font << /F1 3 0 R >> >> >>",
                5 + page * 2
            ));
            let length = text.len();
            objects.push(format!("<< /Length {length} >>\nstream\n{text}\nendstream"));
        }
        let mut pdf = "%PDF-1.7\n".to_owned();
        let mut table = String::new();
        for (index, object) in objects.iter().enumerate() {
            table += &format!("{:010} 00000 n \n", pdf.len());
            pdf += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
        }
        let (size, start) = (objects.len() + 1, pdf.len());
        pdf += &format!(
            "xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n\
             << /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
        );
        pdf.into_bytes()
    }

    /// All the way with a real document: nothing of what was selected is
    /// left in the file, on pages that were never on screen neither.
    #[test]
    fn redacting_everything_leaves_no_text_in_the_file() {
        const PAGES: usize = 30;
        const LINES: usize = 5;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("secrets.pdf");
        std::fs::write(&path, secrets(PAGES, LINES)).unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path.clone());
        let Ok(Ok(Opened::Ready(info))) = block_on(opened) else {
            panic!("the document does not open");
        };
        let mut running = Running::new(PdfViewer::new(handle, info, RenderPool::new(2)));
        running.viewer.select_all();
        let task = choose(&mut running.viewer, Tool::Redact);
        running.start(task);
        // The window does not offer to apply them before.
        running.until(|viewer| !viewer.is_marking());
        let task = running.viewer.apply_redactions();
        running.start(task);
        running.until(|viewer| {
            let notices = notices(viewer);
            assert!(
                notices.iter().all(|notice| notice.contains("150")),
                "{notices:?}"
            );
            !notices.is_empty()
        });
        let to = path.clone();
        let write =
            move |bytes: &[u8]| std::fs::write(to, bytes).map_err(|error| error.to_string());
        block_on(running.viewer.handle.save(Box::new(write)))
            .unwrap()
            .unwrap();
        let saved = MupdfEngine.open(&path).unwrap();
        for page in 0..PAGES {
            let text = saved.display(page).unwrap().text().unwrap();
            assert!(text.lines.is_empty(), "page {page} still has text");
        }
    }

    /// A new viewer of a real document with `pages` pages of text.
    fn opened(folder: &tempfile::TempDir, pages: usize, lines: usize) -> Running {
        let path = folder.path().join("secrets.pdf");
        std::fs::write(&path, secrets(pages, lines)).unwrap();
        let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
        let Ok(Ok(Opened::Ready(info))) = block_on(opened) else {
            panic!("the document does not open");
        };
        Running::new(PdfViewer::new(handle, info, RenderPool::new(2)))
    }

    /// Completing an ordinary mark must not open a composer, even when
    /// its last page had to be read in the background.
    #[test]
    fn marking_without_commenting_leaves_the_editor_closed() {
        let folder = tempfile::tempdir().unwrap();
        for (tool, _) in TOOLS {
            let mut running = opened(&folder, 3, 2);
            running.viewer.select_all();
            let task = choose(&mut running.viewer, tool);
            assert!(running.viewer.is_marking());
            running.start(task);
            let made = if tool == Tool::Redact { 2 } else { 1 };
            running.until(|viewer| {
                (0..3).all(|page| {
                    let markup = viewer.markup.get(&page);
                    markup.is_some_and(|markup| markup.annotations.len() == made)
                })
            });
            assert!(running.viewer.edit.text.is_none(), "{tool:?}");
        }
    }

    #[test]
    fn a_comment_waits_for_every_page_then_opens_one_unsaved_draft() {
        let (mut viewer, missing) = unseen_page();
        let _ = choose(&mut viewer, Tool::Comment);
        assert!(viewer.is_marking());
        assert!(viewer.edit.text.is_none());
        let _ = viewer.update(PdfMessage::TextReady(1, Some(missing)));
        let entry = viewer.edit.text.as_ref().unwrap();
        assert!(entry.is_new_comment());
        assert_eq!(entry.destination(&viewer.edit), None);
        assert_eq!(entry.last_page(), 2);
        for page in 0..3 {
            let annotation = entry.draft_on(page).unwrap();
            assert!(matches!(&annotation.kind, Kind::Markup { quads, .. } if quads.len() == 3));
            assert!(annotation.contents.is_empty());
        }
        assert!(!viewer.edit.history.can_undo());
        assert!(!viewer.is_marking());
    }

    #[test]
    fn a_late_comment_never_overwrites_a_newer_selection_or_partially_anchors() {
        for changed in [true, false] {
            let (mut viewer, missing) = unseen_page();
            let _ = choose(&mut viewer, Tool::Comment);
            if changed {
                viewer.selection = None;
            }
            let _ = viewer.update(PdfMessage::TextReady(1, changed.then_some(missing)));
            assert!(viewer.edit.text.is_none());
            assert!(!viewer.edit.history.can_undo());
            if !changed {
                assert!(!notices(&mut viewer).is_empty());
                assert!(viewer.selection.is_some());
            }
        }
    }

    #[test]
    fn an_embedded_comment_groups_pages_through_undo_and_redo() {
        use super::super::Destination;
        use iced::widget::text_editor::{Action, Edit};
        let folder = tempfile::tempdir().unwrap();
        let mut running = opened(&folder, 3, 2);
        running.viewer.select_all();
        running.update(PdfMessage::Editing(EditMessage::SetTool(Tool::Comment)));
        running.until(|viewer| viewer.edit.text.is_some());
        assert!(!running.viewer.edit.history.can_undo());
        for action in [
            EditMessage::ChooseDestination(Some(Destination::Pdf)),
            EditMessage::TextAction(Action::Edit(Edit::Paste(Arc::new("New text".into())))),
            EditMessage::CommitText,
        ] {
            running.update(PdfMessage::Editing(action));
        }
        let comments = |running: &mut Running| {
            running.until(|viewer| !viewer.edit.awaiting_changes());
            block_on(running.viewer.handle.all_annotations())
                .unwrap()
                .unwrap()
        };
        let added = comments(&mut running);
        assert_eq!(added.len(), 3);
        for (page, entries) in &added {
            assert!(*page < 3);
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].contents, "New text");
        }
        assert_eq!(running.viewer.edit.history.changes(), 1);
        running.update(PdfMessage::Editing(EditMessage::Undo));
        assert!(comments(&mut running).is_empty());
        running.update(PdfMessage::Editing(EditMessage::Redo));
        assert_eq!(comments(&mut running), added);
    }

    #[test]
    fn inserting_three_documents_preserves_order_and_one_undo_per_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut running = opened(&folder, 1, 1);
        let files = vec![secrets(1, 2), secrets(1, 3), secrets(1, 4)];
        let task = running.viewer.insert_documents(1, files);
        running.start(task);
        let check = |running: &mut Running, expected: &[usize]| {
            running.until(|viewer| !viewer.edit.awaiting_changes());
            let lines: Vec<_> = (0..running.viewer.page_count())
                .map(|page| {
                    let display = block_on(running.viewer.handle.display(page))
                        .unwrap()
                        .unwrap();
                    display.text().unwrap().lines.len()
                })
                .collect();
            assert_eq!(lines, expected);
        };
        check(&mut running, &[1, 2, 3, 4]);
        assert_eq!(running.viewer.edit.history.changes(), 3);
        running.update(PdfMessage::Editing(EditMessage::Undo));
        check(&mut running, &[1, 3, 4]);
        running.update(PdfMessage::Editing(EditMessage::Redo));
        check(&mut running, &[1, 2, 3, 4]);
    }

    /// Somebody who went on to something else is not interrupted.
    #[test]
    fn no_note_opens_for_marks_that_came_after_another_selection() {
        let folder = tempfile::tempdir().unwrap();
        let mut running = opened(&folder, 3, 2);
        running.viewer.select_all();
        let task = choose(&mut running.viewer, Tool::Highlight(TextMarkup::Highlight));
        running.viewer.selection = None;
        running.start(task);
        running.until(|viewer| (0..3).all(|page| viewer.markup.contains_key(&page)));
        assert!(running.viewer.edit.text.is_none());
    }
}
