//! Marks as instructions: which words each one is about, and all of them in
//! one numbered message that tells a model what to change.
//!
//! Nothing of this is kept in the file. A mark is a standard annotation
//! with its note as its contents, and its words are looked up when they are
//! asked for, so a mark that was moved never speaks of where it used to be.
//! The message is in English whatever the interface is in: it is for a
//! model, and the notes and the words marked stay as they were written.

use std::fmt::Write;
use std::sync::Arc;

use apochromatic_pdf::annotation::{Annotation, Kind, LineEnd, TextMarkup};
use apochromatic_pdf::geometry::{Point, Rect, Size};
use apochromatic_pdf::reading::{Context, PageText, Reach};
use apochromatic_pdf::worker::{DocumentHandle, RenderPool, Ticket, flatten};

use super::markup::bounds;
use super::notation::Notation;

/// The longest text quoted whole, in characters. Its beginning and end are
/// enough to find a longer one by.
const QUOTE: usize = 600;

/// Whether `annotation` says something about the page, rather than being
/// put on it, as a signature is, or hiding part of it.
pub fn is_mark(annotation: &Annotation) -> bool {
    !matches!(annotation.kind, Kind::Stamp | Kind::Redact | Kind::Other(_))
}

/// Whether `annotation` is a drawing or a highlight, whose note opens in a
/// card beside it.
pub fn takes_note(annotation: &Annotation) -> bool {
    is_mark(annotation) && !matches!(annotation.kind, Kind::FreeText | Kind::Note)
}

fn notation(annotation: &Annotation) -> Option<Notation> {
    let subject = annotation.subject.as_deref()?;
    Notation::ALL
        .into_iter()
        .find(|notation| notation.subject() == subject)
}

/// Where a mark is, and what it does to its words.
fn reach(annotation: &Annotation, text: &PageText) -> (Reach, &'static str) {
    let rect = annotation.rect;
    match &annotation.kind {
        Kind::Markup { style, quads } => (
            Reach::Over(quads.iter().map(|quad| quad.bounds()).collect()),
            match style {
                TextMarkup::Highlight => "highlighted",
                TextMarkup::Underline => "underlined",
                TextMarkup::StrikeOut => "struck through",
                TextMarkup::Squiggly => "underlined with a wavy line",
            },
        ),
        Kind::Ink(strokes) => match notation(annotation) {
            Some(notation) => rough(notation, strokes, annotation),
            None => freehand(strokes, rect, text),
        },
        Kind::Line {
            start,
            end,
            endings,
        } => {
            let tip = |ending| ending != LineEnd::None;
            match (tip(endings.0), tip(endings.1)) {
                (_, true) => (Reach::At(*end), "arrow pointing here"),
                (true, false) => (Reach::At(*start), "arrow pointing here"),
                (false, false) => freehand(&[vec![*start, *end]], bounds(&[*start, *end]), text),
            }
        }
        Kind::Square => (Reach::Over(vec![rect]), "boxed"),
        Kind::Circle => (Reach::Over(vec![rect]), "circled"),
        Kind::Note => (
            // Its lower left corner is where the page was clicked.
            Reach::At(Point::new(rect.x0, rect.y1)),
            "note placed here",
        ),
        Kind::FreeText => (
            Reach::At(Point::new(rect.x0, rect.center().y)),
            "text written beside this",
        ),
        _ => (Reach::Over(vec![rect]), "shape drawn around this"),
    }
}

/// A hand-drawn notation goes over each line with as many strokes.
fn rough(
    notation: Notation,
    strokes: &[Vec<Point>],
    annotation: &Annotation,
) -> (Reach, &'static str) {
    let lines = |strokes_each: usize| -> Vec<Rect> {
        (strokes.chunks(strokes_each))
            .filter_map(|line| {
                line.iter()
                    .filter(|stroke| !stroke.is_empty())
                    .map(|stroke| bounds(stroke))
                    .reduce(|a, b| a.union(&b))
            })
            .collect()
    };
    let enclosed = notation.enclosed(annotation.rect, annotation.style.line_width);
    match notation {
        Notation::Underline => (Reach::Under(lines(2)), "underlined"),
        Notation::StrikeThrough => (Reach::Through(lines(2)), "struck through"),
        Notation::CrossedOff => (Reach::Over(lines(4)), "crossed out"),
        Notation::Highlight => {
            // The pen is as wide as the line of text, and its round ends
            // reach past the strokes.
            let half = annotation.style.line_width / 2.0;
            let inked = |r: Rect| Rect::new(r.x0 - half, r.y0 - half, r.x1 + half, r.y1 + half);
            (
                Reach::Over(lines(2).into_iter().map(inked).collect()),
                "highlighted",
            )
        }
        Notation::Circle => (Reach::Over(vec![enclosed]), "circled"),
        Notation::Box => (Reach::Over(vec![enclosed]), "boxed"),
        Notation::Bracket => (Reach::Over(vec![enclosed]), "in brackets"),
    }
}

/// Something drawn with the pen: a line, or else whatever it goes around.
fn freehand(strokes: &[Vec<Point>], rect: Rect, text: &PageText) -> (Reach, &'static str) {
    let flat = |stroke: &Vec<Point>| {
        let bounds = bounds(stroke);
        bounds.width() > 6.0 && bounds.height() <= (bounds.width() * 0.25).min(8.0)
    };
    if !strokes.is_empty() && strokes.iter().all(|s| !s.is_empty() && flat(s)) {
        let lines: Vec<Rect> = strokes.iter().map(|stroke| bounds(stroke)).collect();
        return if lines.iter().all(|line| text.runs_through(line)) {
            (Reach::Through(lines), "struck through by hand")
        } else {
            (Reach::Under(lines), "underlined by hand")
        };
    }
    (Reach::Over(vec![rect]), "drawn around or over by hand")
}

/// The words `annotation` is about, on one line; empty if there are none.
pub fn words(annotation: &Annotation, text: &PageText) -> String {
    text.quote(&text.marked(&reach(annotation, text).0))
}

/// A pin can name a nearby sentence even when the pin itself is on
/// whitespace. Leave that sentence readable while composing the comment.
pub fn caption(annotation: &Annotation, text: &PageText) -> (String, Rect) {
    let found = text.marked(&reach(annotation, text).0);
    let mut clear = annotation.rect;
    if annotation.kind == Kind::Note {
        for line in found.iter().flat_map(|part| text.rects(*part)) {
            clear.y0 = clear.y0.min(line.y0);
            clear.y1 = clear.y1.max(line.y1);
        }
    }
    (text.quote(&found), clear)
}

/// What was asked for with `annotation`. A highlight has the words it is on
/// for its contents until something else is written there, here as in other
/// apps, which is no instruction.
pub fn note<'a>(annotation: &'a Annotation, text: Option<&PageText>) -> &'a str {
    let note = annotation.contents.trim();
    if annotation.is_comment() || !matches!(annotation.kind, Kind::Markup { .. }) {
        return note;
    }
    let letters = |text: &str| -> String { text.chars().filter(|c| c.is_alphanumeric()).collect() };
    let quoted = text.is_some_and(|text| letters(&words(annotation, text)) == letters(note));
    if quoted { "" } else { note }
}

/// One mark, ready to be written down.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    page: String,
    does: &'static str,
    /// The words, or where on the page it is if it is on none.
    marked: Result<String, String>,
    /// Which of several places that read the same.
    occurrence: Option<(usize, usize)>,
    context: Context,
    note: String,
    author: Option<String>,
}

/// The marks among a page's annotations, in the order the page is read.
pub fn of_page(annotations: &[Annotation], text: &PageText, label: &str, size: Size) -> Vec<Mark> {
    let mut marks: Vec<_> = (annotations.iter())
        .filter(|annotation| is_mark(annotation))
        .map(|annotation| {
            let (reach, does) = reach(annotation, text);
            let found = text.marked(&reach);
            let whole = match found[..] {
                [only] => Some(only),
                _ => None,
            };
            let start = (found.first().map(|part| part.start))
                .or_else(|| text.caret_at(annotation.rect.center()));
            let mark = Mark {
                page: label.to_owned(),
                does,
                marked: if found.is_empty() {
                    Err(place(annotation.rect, size))
                } else {
                    Ok(shortened(&text.quote(&found)))
                },
                occurrence: whole.and_then(|part| text.occurrence(part)),
                context: whole.map_or_else(Context::default, |part| text.context(part)),
                note: note(annotation, Some(text)).to_owned(),
                author: annotation.author.clone(),
            };
            (start, mark)
        })
        .collect();
    marks.sort_by_key(|(start, _)| *start);
    marks.into_iter().map(|(_, mark)| mark).collect()
}

/// The message for every mark in the document, and how many there are, read
/// from the document with the text around them.
pub fn gather(
    handle: DocumentHandle,
    pool: Arc<RenderPool>,
    labels: Vec<Option<String>>,
    file: String,
    mut local: std::collections::BTreeMap<usize, Vec<Annotation>>,
) -> impl Future<Output = Result<(String, usize), String>> {
    // Asked for right away, so that it follows the edits sent before it.
    let annotations = handle.all_annotations();
    async move {
        let failed = |_| crate::fl!("markup-marks-failed");
        let mut found = Vec::new();
        for (page, annotations) in flatten(annotations.await).map_err(failed)? {
            local.entry(page).or_default().extend(annotations);
        }
        for (page, annotations) in local {
            if !annotations.iter().any(is_mark) {
                continue;
            }
            let display = flatten(handle.display(page).await).map_err(failed)?;
            let size = display.size();
            let text = pool.text(display, 1, Ticket::new());
            let text = flatten(text.await).map_err(failed)?;
            let label = labels.get(page).cloned().flatten();
            let label = label.unwrap_or_else(|| (page + 1).to_string());
            found.extend(of_page(&annotations, &text, &label, size));
        }
        Ok((message(&file, &found), found.len()))
    }
}

/// Where on the page `rect` is, for a mark on a picture or a scan.
fn place(rect: Rect, page: Size) -> String {
    let share = |at: f32, of: f32| (at / of.max(1.0) * 100.0).clamp(0.0, 100.0).round();
    format!(
        "from {}% to {}% of the page's width and {}% to {}% of its height",
        share(rect.x0, page.width),
        share(rect.x1, page.width),
        share(rect.y0, page.height),
        share(rect.y1, page.height),
    )
}

fn shortened(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    if characters.len() <= QUOTE {
        return text.to_owned();
    }
    let words = text.split_whitespace().count();
    let start: String = characters[..QUOTE / 2].iter().collect();
    let end: String = characters[characters.len() - QUOTE / 2..].iter().collect();
    let start = start.rsplit_once(' ').map_or(&*start, |(start, _)| start);
    let end = end.split_once(' ').map_or(&*end, |(_, end)| end);
    format!("{start} […{words} words in all…] {end}")
}

/// The message for a model: every mark with its words, what is around them
/// and what to do about it.
pub fn message(file: &str, marks: &[Mark]) -> String {
    let mut message = match marks.len() {
        1 => format!("1 mark to act on in {file}\n"),
        count => format!("{count} marks to act on in {file}\n"),
    };
    // Writing to a string cannot fail.
    for (index, mark) in marks.iter().enumerate() {
        let _ = write!(
            message,
            "\n{}. Page {}, {}",
            index + 1,
            mark.page,
            mark.does
        );
        if let Some(author) = &mark.author {
            let _ = write!(message, ", by {}", author.trim());
        }
        message.push('\n');
        let mut line = |name: &str, value: &str| {
            let _ = writeln!(message, "   {name:<8}{value}");
        };
        match &mark.marked {
            Ok(words) => {
                let which = mark.occurrence.map_or(String::new(), |(at, of)| {
                    format!(" (number {at} of {of} on the page)")
                });
                line("Marked:", &format!("“{words}”{which}"));
            }
            Err(place) => line("Marked:", &format!("no text, but the area {place}")),
        }
        if let Some(sentence) = &mark.context.within {
            line("Within:", &format!("“{sentence}”"));
        }
        if !mark.context.before.is_empty() {
            line("Before:", &format!("“{}”", mark.context.before));
        }
        if !mark.context.after.is_empty() {
            line("After:", &format!("“{}”", mark.context.after));
        }
        if mark.note.is_empty() {
            line("Change:", "(not stated)");
        } else {
            // Further lines stand under the first, so that a number at the
            // start of one is not taken for the next mark.
            let note: Vec<&str> = mark.note.lines().map(str::trim_end).collect();
            line("Change:", &note.join("\n           "));
        }
    }
    message
}

#[cfg(test)]
mod tests {
    use apochromatic_pdf::annotation::{Style, new_id};
    use apochromatic_pdf::mupdf_engine::MupdfEngine;
    use apochromatic_pdf::worker::{Edit, Opened};
    use iced::futures::executor::block_on;

    use super::*;

    const PRACTICE: &[u8] = include_bytes!("../../assets/Markup playground.pdf");

    /// The practice PDF, and a way to find words on its first page.
    struct Practice {
        _dir: tempfile::TempDir,
        handle: DocumentHandle,
        pool: Arc<RenderPool>,
    }

    impl Practice {
        fn open() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("practice.pdf");
            std::fs::write(&path, PRACTICE).unwrap();
            let (handle, opened) = DocumentHandle::open(Arc::new(MupdfEngine), path);
            assert!(matches!(
                flatten(block_on(opened)).unwrap(),
                Opened::Ready(_)
            ));
            Self {
                _dir: dir,
                handle,
                pool: RenderPool::new(1),
            }
        }

        fn find(&self, words: &str) -> Rect {
            let display = flatten(block_on(self.handle.display(0))).unwrap();
            let found = display.search(words).unwrap();
            assert!(!found.is_empty(), "no {words:?}");
            found[0].bounds()
        }

        fn add(&self, mark: Annotation) {
            flatten(block_on(self.handle.edit(0, Edit::Add(mark, None)))).unwrap();
        }

        fn message(&self) -> (String, usize) {
            let (handle, pool) = (self.handle.clone(), Arc::clone(&self.pool));
            block_on(gather(
                handle,
                pool,
                Vec::new(),
                "practice.pdf".into(),
                Default::default(),
            ))
            .unwrap()
        }
    }

    fn drawn(notation: Notation, over: Rect, note: &str) -> Annotation {
        let mut mark = notation.annotation(over, Style::default(), 7);
        mark.contents = note.to_owned();
        mark
    }

    #[test]
    fn every_kind_of_mark_comes_back_from_the_file_with_its_words() {
        let practice = Practice::open();
        let find = |words| practice.find(words);
        // Added in another order than they are read in.
        for (notation, over, note) in [
            (Notation::Bracket, find("Find a star."), ""),
            (
                Notation::StrikeThrough,
                find("up up").union(&find("up up")),
                "Once is enough.\n1. Really",
            ),
            (Notation::Circle, find("favorite"), "Least favorite"),
            (Notation::Underline, find("June 12"), "Make it the 13th"),
            (Notation::Highlight, find("9:30 p.m."), "10 p.m."),
            (Notation::Box, find("Comet Hill"), ""),
            (Notation::CrossedOff, find("Pretzels"), ""),
        ] {
            practice.add(drawn(notation, over, note));
        }
        let (message, count) = practice.message();
        assert_eq!(count, 7, "{message}");
        assert_eq!(
            message,
            "\
7 marks to act on in practice.pdf

1. Page 1, circled
   Marked: “favorite”
   Before: “Circle your”
   After:  “planet.”
   Change: Least favorite

2. Page 1, underlined
   Marked: “June 12”
   Before: “Friday,”
   Change: Make it the 13th

3. Page 1, highlighted
   Marked: “9:30 p.m.”
   Change: 10 p.m.

4. Page 1, boxed
   Marked: “Comet Hill”
   Change: (not stated)

5. Page 1, crossed out
   Marked: “Pretzels”
   Before: “Popcorn”
   Change: (not stated)

6. Page 1, struck through
   Marked: “up up”
   Before: “Look”
   After:  “high.”
   Change: Once is enough.
           1. Really

7. Page 1, in brackets
   Marked: “Find a star.”
   After:  “Make a wish.”
   Change: (not stated)
"
        );
    }

    #[test]
    fn a_highlight_has_no_instruction_until_one_is_written() {
        let practice = Practice::open();
        let over = practice.find("Comet Hill");
        let kind = Kind::Markup {
            style: TextMarkup::Highlight,
            quads: vec![over.into()],
        };
        let mut mark = Annotation::new(new_id(), kind, over);
        mark.contents = "Comet  Hill".into();
        practice.add(mark.clone());
        let message = practice.message().0;
        assert!(message.contains("Marked: “Comet Hill”"), "{message}");
        assert!(message.contains("Change: (not stated)"), "{message}");
        mark.contents = "Somewhere warmer".into();
        flatten(block_on(practice.handle.edit(0, Edit::Update(mark, None)))).unwrap();
        let message = practice.message().0;
        assert!(message.contains("Change: Somewhere warmer"), "{message}");
    }

    #[test]
    fn a_mark_on_no_text_says_where_it_is() {
        let practice = Practice::open();
        let corner = Rect::new(0.0, 0.0, 20.0, 12.0);
        practice.add(Annotation::new(new_id(), Kind::Square, corner));
        let message = practice.message().0;
        assert!(
            message.contains("no text, but the area from 0%"),
            "{message}"
        );
        // What hides or signs the page is no instruction.
        let redaction = Annotation::new(new_id(), Kind::Redact, corner);
        practice.add(redaction);
        assert_eq!(practice.message().1, 1);
    }

    #[test]
    fn long_texts_keep_their_beginning_and_end() {
        let long = format!("Start {} finish", "word ".repeat(300));
        let short = shortened(&long);
        assert!(
            short.starts_with("Start word") && short.ends_with("word  finish"),
            "{short}"
        );
        assert!(short.contains("302 words in all") && short.chars().count() < 660);
    }
}
