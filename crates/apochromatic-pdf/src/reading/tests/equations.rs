//! Equations, placed the way TeX, Word and browsers place them.

use super::*;

/// Letters half as wide as their size, from `x` on, on a baseline.
fn set(text: &str, x: f32, baseline: f32, size: f32) -> TextLine {
    let chars: Vec<TextChar> = (text.chars().enumerate())
        .map(|(at, character)| {
            let left = x + at as f32 * size * 0.5;
            let (right, top, foot) = (left + size * 0.5, baseline - size * 0.8, baseline);
            let foot = foot + size * 0.2;
            TextChar {
                character,
                quad: Quad {
                    ul: Point::new(left, top),
                    ur: Point::new(right, top),
                    ll: Point::new(left, foot),
                    lr: Point::new(right, foot),
                },
                origin: Point::new(left, baseline),
                size,
                tall: false,
            }
        })
        .collect();
    TextLine {
        bounds: union_all(&chars.iter().map(|c| c.quad.bounds()).collect::<Vec<_>>()),
        chars,
    }
}

fn rule(x0: f32, x1: f32, y: f32) -> Rect {
    Rect::new(x0, y, x1, y + 0.5)
}

/// Prose of size 10, so that the page has that for its text.
fn prose() -> TextLine {
    set(
        "Prose above says what the page is set in.",
        100.0,
        60.0,
        10.0,
    )
}

/// The last line of what is copied from a page with prose above.
fn reads(mut lines: Vec<TextLine>, rules: Vec<Rect>) -> String {
    lines.insert(0, prose());
    let text = copied(&ruled(lines, rules));
    text.lines().last().unwrap_or_default().to_owned()
}

/// "y =", (a+b) over c, and what the test adds.
fn fraction() -> Vec<TextLine> {
    vec![
        set("y =", 100.0, 120.0, 10.0),
        set("a+b", 120.0, 113.0, 10.0),
        set("c", 125.0, 127.0, 10.0),
    ]
}

#[test]
fn fractions_are_written_with_a_slash() {
    let bar = rule(120.0, 135.0, 117.0);
    assert_eq!(reads(fraction(), vec![bar]), "y = (a+b)/c");

    // A letter beside it is no part of it.
    let mut lines = fraction();
    lines.push(set("x", 138.0, 120.0, 10.0));
    assert_eq!(reads(lines, vec![bar]), "y = (a+b)/c x");

    // The denominator alone is just that.
    let text = ruled(fraction(), vec![bar]);
    let below = Selection::new(at(&text, "c", 0), at(&text, "c", 1));
    assert_eq!(text.text(below), "c");
}

#[test]
fn a_fraction_within_another_has_brackets() {
    let lines = vec![
        set("1", 118.0, 113.0, 10.0),
        set("1+", 108.0, 131.0, 10.0),
        set("1", 122.0, 126.0, 7.0),
        set("x", 122.0, 135.0, 7.0),
    ];
    let bars = vec![rule(108.0, 128.0, 117.0), rule(121.0, 127.0, 128.5)];
    assert_eq!(reads(lines, bars), "1/(1+ 1/x)");
}

#[test]
fn other_lines_are_no_fractions() {
    // Under a word, through the space for descenders.
    let under = vec![
        set("see this word", 100.0, 113.0, 10.0),
        set("and the rest", 100.0, 125.0, 10.0),
    ];
    let line = rule(120.0, 140.0, 114.2);
    assert_eq!(reads(under, vec![line]), "see this word and the rest");

    // The cells of a table.
    let cells = || vec![set("7", 120.0, 113.0, 10.0), set("9", 120.0, 127.0, 10.0)];
    let side = |x: f32| Rect::new(x, 100.0, x + 0.5, 135.0);
    let across = rule(118.0, 127.0, 117.0);
    assert_eq!(reads(cells(), vec![across]), "7/9");
    assert_eq!(
        reads(cells(), vec![across, side(118.0), side(127.0)]),
        "7 9"
    );
}

#[test]
fn roots_cover_what_is_under_their_line() {
    let lines = || {
        vec![
            set("√", 100.0, 120.0, 10.0),
            set("a+b", 105.0, 120.0, 10.0),
            set("c", 124.0, 120.0, 10.0),
        ]
    };
    let over = rule(105.0, 120.0, 111.8);
    assert_eq!(reads(lines(), vec![over]), "√(a+b) c");

    let mut cube = lines();
    cube.push(set("3", 100.5, 114.0, 5.0));
    assert_eq!(reads(cube, vec![over]), "³√(a+b) c");
}

#[test]
fn indices_and_exponents() {
    let small = |text: &str, x: f32, up: f32| set(text, x, 120.0 - up, 7.0);
    let x = || set("x", 100.0, 120.0, 10.0);
    assert_eq!(reads(vec![x(), small("2", 105.0, 4.0)], vec![]), "x²");
    assert_eq!(reads(vec![x(), small("k", 105.0, -2.0)], vec![]), "x_k");
    assert_eq!(
        reads(vec![x(), small("n+1", 105.0, 4.0)], vec![]),
        "x^(n+1)"
    );
    // The lower one is written first, and what follows stays below.
    let both = vec![
        x(),
        small("T", 105.0, 4.0),
        small("i", 105.0, -2.5),
        set("y", 109.0, 120.0, 10.0),
    ];
    assert_eq!(reads(both, vec![]), "x_i^T y");
}

#[test]
fn other_small_letters_stay_as_they_are() {
    // The end of "1st", and a word in small letters behind a large initial.
    let ordinal = vec![
        set("1", 100.0, 120.0, 10.0),
        set("st", 105.0, 116.0, 7.0),
        set("of May", 114.0, 120.0, 10.0),
    ];
    assert_eq!(reads(ordinal, vec![]), "1st of May");
    let initial = vec![
        set("T", 100.0, 130.0, 30.0),
        set("he first line", 115.0, 114.0, 10.0),
    ];
    assert_eq!(reads(initial, vec![]), "The first line");

    // Letters read from a scan are of any size.
    let text = TextLayout {
        lines: vec![
            prose(),
            set("sca", 100.0, 120.0, 10.0),
            set("n", 115.0, 117.0, 8.0),
        ],
        rules: Vec::new(),
        scanned: true,
    };
    assert!(copied(&PageText::new(&text, PAGE)).ends_with("scan"));
}

#[test]
fn labels_below_words_and_sums() {
    let lines = vec![
        set("max", 100.0, 120.0, 10.0),
        set("x∈A", 102.0, 128.0, 7.0),
        set("f", 118.0, 120.0, 10.0),
    ];
    assert_eq!(reads(lines, vec![]), "max_(x∈A) f");
}

#[test]
fn accents_go_onto_their_letters() {
    let mut line = set("xy", 100.0, 120.0, 10.0);
    let mut accent = line.chars[0];
    accent.character = '˙';
    line.chars.insert(0, accent);
    assert_eq!(reads(vec![line], vec![]), "x\u{307}y");
}

#[test]
fn a_mark_on_part_of_a_fraction_gives_the_whole_of_it() {
    let mut lines = fraction();
    lines.insert(0, prose());
    let text = ruled(lines, vec![rule(119.0, 136.0, 117.0)]);
    let above = Rect::new(119.0, 105.0, 136.0, 115.0);
    let marked = text.marked(&crate::reading::Reach::Over(vec![above]));
    assert_eq!(text.quote(&marked), "a+b");
    assert_eq!(
        text.context(marked[0]).within.as_deref(),
        Some("y = (a+b)/c")
    );
}
