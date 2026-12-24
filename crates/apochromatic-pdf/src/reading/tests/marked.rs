//! What a mark means, drawn as roughly as people draw.

use super::*;
use crate::reading::Reach;

const LINES: &[&str] = &[
    "The coating proves that wear drops. Smith et al. Found it",
    "in Fig. 3 as well. The coating is thin.",
];

/// The box of the letters `from..to` of row `row`, as `plain` sets them.
fn letters(row: usize, from: usize, to: usize) -> Rect {
    let y = 0.1 + row as f32 * 0.024;
    let (a, b) = (
        share(0.1 + from as f32 * 0.01, y),
        share(0.1 + to as f32 * 0.01, y + 0.018),
    );
    Rect::new(a.x, a.y, b.x, b.y)
}

fn grown(rect: Rect, by: f32) -> Rect {
    Rect::new(rect.x0 - by, rect.y0 - by, rect.x1 + by, rect.y1 + by)
}

fn means(text: &PageText, reach: Reach) -> String {
    text.quote(&text.marked(&reach))
}

/// A line at `share` of the height of the row, from letter to letter.
fn drawn(row: usize, from: usize, to: usize, share: f32) -> Rect {
    let rect = letters(row, from, to);
    let y = rect.y0 + rect.height() * share;
    Rect::new(rect.x0, y, rect.x1, y)
}

#[test]
fn a_rough_circle_means_the_words_in_it() {
    let text = plain(LINES);
    assert_eq!(
        means(&text, Reach::Over(vec![grown(letters(0, 12, 18), 4.0)])),
        "proves"
    );
    // Cutting into the words at both ends.
    let loose = Rect {
        x0: letters(0, 14, 18).x0,
        ..letters(0, 12, 22)
    };
    assert_eq!(means(&text, Reach::Over(vec![loose])), "proves that");
    // A small one inside a word means the word.
    assert_eq!(
        means(&text, Reach::Over(vec![letters(0, 14, 16)])),
        "proves"
    );
    // Nothing there.
    assert_eq!(means(&text, Reach::Over(vec![letters(20, 0, 9)])), "");
}

#[test]
fn a_line_belongs_to_the_words_above_it_or_through_it() {
    let text = plain(LINES);
    for depth in [0.85, 1.05, 1.4] {
        let line = drawn(0, 12, 18, depth);
        assert_eq!(means(&text, Reach::Under(vec![line])), "proves", "{depth}");
        assert!(!text.runs_through(&line), "{depth}");
    }
    for depth in [0.35, 0.5, 0.65] {
        let line = drawn(0, 12, 18, depth);
        assert_eq!(
            means(&text, Reach::Through(vec![line])),
            "proves",
            "{depth}"
        );
        assert!(text.runs_through(&line), "{depth}");
    }
}

#[test]
fn a_place_means_its_sentence_and_so_does_one_in_the_margin() {
    let text = plain(LINES);
    let sentence = "Smith et al. Found it in Fig. 3 as well.";
    assert_eq!(
        means(&text, Reach::At(letters(0, 40, 41).center())),
        sentence
    );
    let margin = Point::new(letters(1, 0, 1).x0 - 30.0, letters(1, 0, 1).center().y);
    assert_eq!(means(&text, Reach::At(margin)), sentence);
    assert_eq!(means(&text, Reach::At(share(0.5, 0.9))), "");
}

#[test]
fn a_box_around_a_column_leaves_the_others_out() {
    let text = plain(&["alpha 10 left", "gamma 20 more", "delta 30 last"]);
    let column = letters(0, 6, 8).union(&letters(2, 6, 8));
    assert_eq!(means(&text, Reach::Over(vec![column])), "10 | 20 | 30");
}

#[test]
fn context_puts_the_words_back_in_their_sentence() {
    let text = plain(LINES);
    let marked = |reach| text.marked(&Reach::Over(vec![reach]))[0];
    let proves = marked(letters(0, 12, 18));
    let context = text.context(proves);
    assert_eq!(context.before, "The coating");
    assert_eq!(context.after, "that wear drops.");
    assert_eq!(text.occurrence(proves), None);
    // The first sentence whole, with only the next one to go by.
    let context = text.context(marked(letters(0, 0, 35)));
    assert_eq!(context.before, "");
    assert_eq!(context.after, "Smith et al. Found it in Fig. 3 as well.");
    // "coating" is on the page twice.
    assert_eq!(text.occurrence(marked(letters(0, 4, 11))), Some((1, 2)));
    let second = marked(letters(1, 23, 30));
    assert_eq!(text.quote(&[second]), "coating");
    assert_eq!(text.occurrence(second), Some((2, 2)));
}
