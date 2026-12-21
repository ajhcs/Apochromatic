//! Rough Notation in the viewer. Only the live preview is animated.
//! The document worker always gets all the vertices in one ink item.

use std::sync::atomic::{AtomicU32, Ordering};

use super::{
    Annotation, CLICK_DISTANCE, Creation, Drag, Editing, Kind, Notation, PdfMessage, PdfViewer,
    Point, Rect, Style, Task, Tool, markup,
};

pub(super) fn next_seed() -> u32 {
    static COUNTER: AtomicU32 = AtomicU32::new(1);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn drag_rect(start: Point, current: Point) -> Rect {
    let rect = markup::normalized(start, current);
    if rect.width().hypot(rect.height()) < CLICK_DISTANCE {
        // A click places a short, resizable mark centred on the pointer.
        Rect::new(start.x - 42.0, start.y - 9.0, start.x + 42.0, start.y + 9.0)
    } else {
        rect
    }
}

impl Editing {
    pub(crate) fn notation_progress(&self) -> Option<f32> {
        let Drag::Create {
            creation: Creation::Notation(_, _, started),
            ..
        } = self.drag.as_ref()?
        else {
            return None;
        };
        if crate::ui::motion::reduced() {
            return None;
        }
        let progress = started.elapsed().as_secs_f32() / 0.32;
        (progress < 1.0).then_some(progress)
    }
}

/// Each pass gets a share of the draw time proportional to its length.
/// Interpolate the pen tip within a segment so short marks draw smoothly.
pub(super) fn reveal(strokes: &mut Vec<Vec<Point>>, progress: f32) {
    let length = |a: Point, b: Point| (a.x - b.x).hypot(a.y - b.y);
    let total: f32 = strokes
        .iter()
        .flat_map(|stroke| stroke.windows(2))
        .map(|pair| length(pair[0], pair[1]))
        .sum();
    let mut remaining = total * progress;
    for (i, stroke) in strokes.iter_mut().enumerate() {
        for j in 1..stroke.len() {
            let (a, b) = (stroke[j - 1], stroke[j]);
            let segment = length(a, b);
            if segment > remaining {
                let t = remaining / segment;
                stroke[j] = Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                stroke.truncate(j + 1);
                strokes.truncate(i + 1);
                return;
            }
            remaining -= segment;
        }
    }
}

impl PdfViewer {
    pub(super) fn notate_selection(&mut self, kind: Notation) -> Task<PdfMessage> {
        if let Some((page, rect)) = self.edit.area.take() {
            self.selection = None;
            let mark = kind.annotation(rect, self.edit.style, next_seed());
            return self.add(page, mark, None, false);
        }
        let Some(selection) = self.selection else {
            return Task::none();
        };
        let first = selection.anchor.0.min(selection.focus.0);
        let last = selection.anchor.0.max(selection.focus.0);
        let mut tasks = Vec::new();
        for page in first..=last {
            let (Some(range), Some(text)) = (self.page_selection(page), self.texts.get(&page))
            else {
                continue;
            };
            let lines = text.highlight(range).into_iter();
            if let Some(mark) = for_lines(kind, lines, self.edit.style, next_seed()) {
                tasks.push(self.add(page, mark, None, false));
            }
        }
        self.selection = None;
        // A drag over a scan or image can leave an empty text selection.
        // Keep the chosen tool armed if there was nothing to mark.
        if tasks.is_empty() {
            self.edit.tool = Tool::Notation(kind);
        }
        Task::batch(tasks)
    }
}

/// Wrap a paragraph once, but run a pen over each line individually.
/// Group those lines into one selectable and undoable mark on each page.
fn for_lines(
    kind: Notation,
    mut lines: impl Iterator<Item = Rect>,
    style: Style,
    seed: u32,
) -> Option<Annotation> {
    let first = lines.next()?;
    if matches!(kind, Notation::Box | Notation::Circle | Notation::Bracket) {
        let block = lines.fold(first, |rect, line| rect.union(&line));
        return Some(kind.annotation(block, style, seed));
    }
    let mut mark = kind.annotation(first, style, seed);
    if let Kind::Ink(strokes) = &mut mark.kind {
        for (i, line) in lines.enumerate() {
            let paths = kind.strokes(line, seed.wrapping_add(i as u32 + 1));
            let r = mark.style.line_width * 0.5;
            for path in paths {
                let b = markup::bounds(&path);
                mark.rect = mark
                    .rect
                    .union(&Rect::new(b.x0 - r, b.y0 - r, b.x1 + r, b.y1 + r));
                strokes.push(path);
            }
        }
    }
    Some(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiline_ink_follows_each_line_but_brackets_enclose_the_block() {
        let lines = [
            Rect::new(5.0, 7.0, 90.0, 17.0),
            Rect::new(5.0, 24.0, 50.0, 34.0),
        ];
        let mark = |kind| for_lines(kind, lines.into_iter(), Style::default(), 12).unwrap();
        let Kind::Ink(paths) = mark(Notation::Underline).kind else {
            panic!()
        };
        assert_eq!(paths.len(), 4);
        assert!(paths[0].iter().any(|p| p.x > 80.0));
        assert!(paths[2].iter().all(|p| p.x < 60.0 && p.y > 30.0));
        assert_eq!(
            mark(Notation::Bracket).kind,
            Kind::Ink(Notation::Bracket.strokes(lines[0].union(&lines[1]), 12))
        );
    }

    #[test]
    fn reveal_preserves_order_and_does_not_count_lifts_as_ink() {
        let p = Point::new;
        let mut strokes = vec![
            vec![p(0.0, 0.0), p(5.0, 0.0)],
            vec![p(100.0, 0.0), p(100.0, 15.0)],
        ];
        reveal(&mut strokes, 0.5);
        assert_eq!(strokes[1][1], p(100.0, 5.0));
        reveal(&mut strokes, 0.25);
        assert_eq!(strokes, vec![vec![p(0.0, 0.0), p(2.5, 0.0)]]);
    }

    #[test]
    fn reverse_drag_is_identical_and_click_produces_a_usable_mark() {
        let a = Point::new(30.0, 60.0);
        let b = Point::new(200.0, 80.0);
        assert_eq!(drag_rect(a, b), drag_rect(b, a));
        assert_eq!(drag_rect(a, a).center(), a);
        assert!(drag_rect(a, a).width() > 40.0);
    }
}
