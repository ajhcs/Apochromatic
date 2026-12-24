use std::time::{Duration, Instant};

use super::outline::{Selected, join, trace};
use super::*;
use crate::text::{TextChar, TextLine};

mod equations;
mod marked;

const PAGE: Size = Size::new(612.0, 792.0);

/// A line of evenly wide letters `length` long and `height` high, around
/// `center`, turned clockwise by `degrees`.
fn turned(text: &str, center: Point, length: f32, height: f32, degrees: f32) -> TextLine {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let place = |along: f32, up: f32| {
        Point::new(
            center.x + along * cos + up * sin,
            center.y + along * sin - up * cos,
        )
    };
    let advance = length / text.chars().count() as f32;
    let chars: Vec<TextChar> = text
        .chars()
        .enumerate()
        .map(|(at, character)| {
            let left = at as f32 * advance - length / 2.0;
            TextChar {
                character,
                quad: Quad {
                    ul: place(left, height / 2.0),
                    ur: place(left + advance, height / 2.0),
                    ll: place(left, height / -2.0),
                    lr: place(left + advance, height / -2.0),
                },
                origin: place(left, height * -0.29),
                size: height,
                tall: false,
            }
        })
        .collect();
    TextLine {
        bounds: union_all(&chars.iter().map(|c| c.quad.bounds()).collect::<Vec<_>>()),
        chars,
    }
}

/// A line of text in a box given as shares of the page.
fn line(text: &str, x: f32, y: f32, width: f32, height: f32) -> TextLine {
    let (length, tall) = (width * PAGE.width, height * PAGE.height);
    let center = Point::new(x * PAGE.width + length / 2.0, y * PAGE.height + tall / 2.0);
    turned(text, center, length, tall, 0.0)
}

fn tall(text: &str, x: f32, y: f32, width: f32, height: f32) -> TextLine {
    let mut line = line(text, x, y, width, height);
    for char in &mut line.chars {
        char.tall = true;
        char.size = 10.0;
    }
    line
}

fn share(x: f32, y: f32) -> Point {
    Point::new(x * PAGE.width, y * PAGE.height)
}

fn page(lines: Vec<TextLine>) -> PageText {
    ruled(lines, Vec::new())
}

fn ruled(lines: Vec<TextLine>, rules: Vec<Rect>) -> PageText {
    let text = TextLayout {
        lines,
        rules,
        scanned: false,
    };
    PageText::new(&text, PAGE)
}

/// One line below the other, every letter as wide as a hundredth of the
/// page.
fn plain(lines: &[&str]) -> PageText {
    let line = |(at, text): (usize, &&str)| {
        let width = text.chars().count() as f32 * 0.01;
        line(text, 0.1, 0.1 + at as f32 * 0.024, width, 0.018)
    };
    page(lines.iter().enumerate().map(line).collect())
}

fn run_text(text: &PageText, run: usize) -> String {
    let letters = text.letters(run).iter();
    letters.map(|letter| letter.character).collect()
}

fn runs(text: &PageText) -> Vec<String> {
    (0..text.runs.len())
        .map(|run| run_text(text, run))
        .collect()
}

/// The caret before letter `offset` of the run that reads `run`.
fn at(text: &PageText, run: &str, offset: usize) -> Caret {
    let found = runs(text).iter().position(|other| other == run);
    Caret {
        run: found.unwrap_or_else(|| panic!("no run {run:?}")),
        offset,
    }
}

fn copied(text: &PageText) -> String {
    text.all().map_or(String::new(), |all| text.text(all))
}

fn select(text: &PageText, from: Point, to: Point) -> String {
    let (start, hold) = text.follow(from, None).unwrap();
    let (end, _) = text.follow(to, Some(hold)).unwrap();
    text.text(Selection::new(start, end))
}

const ROWS: &[&str] = &["one", "two", "three"];

fn two_columns(top: f32) -> Vec<TextLine> {
    let mut lines = Vec::new();
    for (row, name) in ROWS.iter().enumerate() {
        let y = top + row as f32 * 0.03;
        lines.push(line(
            &format!("Left column line {name}"),
            0.08,
            y,
            0.36,
            0.018,
        ));
        lines.push(line(
            &format!("Right column line {name}"),
            0.56,
            y,
            0.36,
            0.018,
        ));
    }
    lines
}

#[test]
fn columns_are_read_one_after_the_other() {
    let mut lines = two_columns(0.2);
    lines.insert(
        0,
        line("Full width title and abstract text", 0.1, 0.08, 0.8, 0.02),
    );
    lines.push(line("Left column short.", 0.08, 0.29, 0.18, 0.018));
    lines.push(line("Right column line four", 0.56, 0.29, 0.36, 0.018));
    let text = page(lines);
    assert_eq!(
        runs(&text),
        [
            "Full width title and abstract text",
            "Left column line one",
            "Left column line two",
            "Left column line three",
            "Left column short.",
            "Right column line one",
            "Right column line two",
            "Right column line three",
            "Right column line four",
        ]
    );
    // A drag that goes past the short last line stays in its column.
    let (_, hold) = text.follow(share(0.2, 0.21), None).unwrap();
    let (caret, _) = text.follow(share(0.45, 0.299), Some(hold)).unwrap();
    assert_eq!(caret, at(&text, "Left column short.", 18));
    // Over the letters of the other column it goes there.
    let (caret, _) = text.follow(share(0.6, 0.209), Some(hold)).unwrap();
    assert_eq!(text.runs[caret.run].line, 5);
}

#[test]
fn columns_between_lines_across_the_page() {
    let mut lines = vec![
        line("Abstract", 0.1, 0.14, 0.8, 0.016),
        line("Abstract's", 0.1, 0.16, 0.72, 0.016),
    ];
    for row in 0..4 {
        let y = 0.184 + row as f32 * 0.021;
        let width = if row == 3 { 0.2 } else { 0.37 };
        lines.push(line(&format!("L{row}"), 0.08, y, width, 0.015));
        lines.push(line(&format!("R{row}"), 0.55, y, 0.37, 0.015));
    }
    lines.push(line("Footer", 0.15, 0.92, 0.7, 0.012));
    let text = page(lines);
    let order = runs(&text);
    assert_eq!(
        order[2..10],
        ["L0", "L1", "L2", "L3", "R0", "R1", "R2", "R3"]
    );
    assert!(order[0].starts_with("Abstract"));
    assert_eq!(order[10], "Footer");
}

#[test]
fn a_title_in_pieces_crosses_the_gutter() {
    let mut lines = vec![
        line("A", 0.18, 0.08, 0.04, 0.022),
        line("Fragmented", 0.24, 0.08, 0.14, 0.022),
        line("Multi-Span", 0.40, 0.08, 0.14, 0.022),
        line("Paper", 0.56, 0.08, 0.09, 0.022),
        line("Title", 0.67, 0.08, 0.09, 0.022),
    ];
    lines.extend(two_columns(0.15));
    let text = page(lines);
    let order = runs(&text);
    assert!(
        order[5..8].iter().all(|run| run.starts_with("Left")),
        "{order:?}"
    );
    assert!(
        order[8..].iter().all(|run| run.starts_with("Right")),
        "{order:?}"
    );
}

#[test]
fn figures_in_both_columns_keep_the_columns_whole() {
    let left = [0.1, 0.14, 0.38, 0.62, 0.66, 0.88];
    let right = [0.1, 0.14, 0.26, 0.44, 0.48, 0.88];
    let column = |name: char, x: f32, heights: &[f32]| -> Vec<TextLine> {
        let rows = heights.iter().enumerate();
        rows.map(|(at, y)| line(&format!("{name}{at}"), x, *y, 0.36, 0.016))
            .collect()
    };
    let text = page([column('L', 0.08, &left), column('R', 0.56, &right)].concat());
    assert_eq!(runs(&text).concat(), "L0L1L2L3L4L5R0R1R2R3R4R5");
}

#[test]
fn words_in_pieces_are_whole() {
    let text = page(vec![
        line("Kubický", 0.1, 0.2, 0.09, 0.02),
        line("spl", 0.21, 0.2, 0.03, 0.02),
        line("i", 0.24, 0.2, 0.01, 0.02),
        line("nu", 0.25, 0.2, 0.025, 0.02),
        line("řeší", 0.295, 0.2, 0.05, 0.02),
    ]);
    let caret = at(&text, "i", 0);
    assert_eq!(text.text(text.word(caret)), "splinu");
    assert_eq!(text.text(text.line(caret)), "Kubický splinu řeší");
    assert_eq!(text.paragraph(caret), text.all().unwrap());
    // And one stop of the keys.
    let caret = text.step(at(&text, "spl", 0), Step::Word { forward: true }, 0.0);
    assert_eq!(caret, Some(at(&text, "nu", 2)));
}

#[test]
fn a_double_click_takes_one_word() {
    let text = page(vec![
        line("official,", 0.1, 0.2, 0.09, 0.018),
        line("efficient,", 0.191, 0.2, 0.09, 0.018),
        line("workflow", 0.282, 0.2, 0.09, 0.018),
        line("tailword", 0.42, 0.2, 0.09, 0.018),
    ]);
    let word = |run: &str, offset: usize| text.text(text.word(at(&text, run, offset)));
    assert_eq!(word("efficient,", 5), "efficient");
    assert_eq!(word("efficient,", 9), "efficient");
    assert_eq!(word("workflow", 8), "workflow");

    let text = plain(&["one two, three 1,000 isn't a,b"]);
    let word = |offset: usize| text.text(text.word(Caret { run: 0, offset }));
    assert_eq!(word(5), "two");
    assert_eq!(word(7), "two");
    assert_eq!(word(14), "three");
    assert_eq!(word(17), "1,000");
    assert_eq!(word(22), "isn't");
    assert_eq!(word(27), "a");
    assert_eq!(word(30), "b");
}

#[test]
fn watermarks_do_not_take_part() {
    let text = page(vec![
        turned("CONFIDENTIAL", share(0.5, 0.39), 460.0, 60.0, -35.0),
        line("Normal prose line over watermark.", 0.1, 0.35, 0.5, 0.018),
        line("Second line of normal prose.", 0.1, 0.38, 0.45, 0.018),
    ]);
    assert_eq!(
        copied(&text),
        "Normal prose line over watermark. Second line of normal prose."
    );
    let caret = text.caret_at(share(0.72, 0.36)).unwrap();
    assert_eq!(
        run_text(&text, caret.run),
        "Normal prose line over watermark."
    );
    // Up and down never end on it.
    let mut caret = at(&text, "Normal prose line over watermark.", 3);
    while let Some(next) = text.step(caret, Step::Line { down: true }, 100.0) {
        caret = next;
        assert!(!text.block_of(caret.run).background);
    }
    // Pressed on, away from other text, it can be selected by itself.
    let letter = text.letters(at(&text, "CONFIDENTIAL", 0).run)[10];
    let caret = text.caret_at(letter.quad.bounds().center()).unwrap();
    assert_eq!(text.text(text.word(caret)), "CONFIDENTIAL");
}

#[test]
fn stamps_in_the_margin_stay_out_and_columns_run_on() {
    let text = page(vec![
        turned(
            "arXiv:2401.12345v1 [cs.CL]",
            share(0.03, 0.4),
            320.0,
            9.0,
            -90.0,
        ),
        line("Left col line one", 0.1, 0.15, 0.35, 0.016),
        line("Left col line two", 0.1, 0.18, 0.35, 0.016),
        line("Left col inter-", 0.1, 0.21, 0.35, 0.016),
        line("polation continues", 0.55, 0.15, 0.35, 0.016),
        line("Right col line two", 0.55, 0.18, 0.35, 0.016),
        line("Right col line three.", 0.55, 0.21, 0.35, 0.016),
    ]);
    let copied = copied(&text);
    assert!(!copied.contains("arXiv"), "{copied}");
    assert!(copied.contains("interpolation continues"), "{copied}");
}

#[test]
fn headings_brackets_and_labels_are_no_background() {
    let text = page(vec![
        line("Body line one", 0.1, 0.1, 0.3, 0.016),
        line("Architecture", 0.2, 0.3, 0.5, 0.08),
        tall("∫", 0.2, 0.45, 0.02, 0.075),
        turned("Diagram Label", share(0.42, 0.6), 100.0, 12.0, 20.0),
        line("Body line two", 0.1, 0.9, 0.3, 0.016),
    ]);
    assert!(text.blocks.iter().all(|block| !block.background));
}

#[test]
fn turned_pages_read_forward() {
    // Upside down, the first line is at the bottom.
    let text = page(vec![
        turned("Second line", share(0.7, 0.785), 200.0, 14.0, 180.0),
        turned("First line", share(0.7, 0.81), 200.0, 14.0, 180.0),
    ]);
    assert_eq!(copied(&text), "First line Second line");
    // Columns on a page set sideways, reading upwards.
    let sideways = |name: &str, along: f32, across: f32| {
        turned(name, share(across, 1.0 - along), 280.0, 12.0, -90.0)
    };
    let mut lines = Vec::new();
    for row in 0..4 {
        let across = 0.3 + row as f32 * 0.03;
        lines.push(sideways(&format!("L{row}"), 0.25, across));
        lines.push(sideways(&format!("R{row}"), 0.75, across));
    }
    let text = page(lines);
    assert_eq!(runs(&text).concat(), "L0L1L2L3R0R1R2R3");
    // A drag past the end of a line stays in its column there too.
    let (start, end) = (share(0.3, 1.0 - 0.1), share(0.33, 1.0 - 0.46));
    assert!(!select(&text, start, end).contains('R'));
}

#[test]
fn vertical_writing_goes_down_the_line() {
    let column = |letters: &str, x: f32| {
        let mut line = line(letters, x, 0.1, 0.02, 0.02);
        for (at, char) in line.chars.iter_mut().enumerate() {
            let y = 80.0 + at as f32 * 12.0;
            char.quad = Rect::new(x, y, x + 12.0, y + 12.0).into();
            char.origin = Point::new(x + 6.0, y);
            char.size = 12.0;
        }
        line
    };
    let text = page(vec![
        column("縦書きの文", 400.0),
        column("次の行です", 380.0),
    ]);
    assert_eq!(copied(&text), "縦書きの文次の行です");
    let caret = text.caret_at(Point::new(406.0, 80.0 + 25.0)).unwrap();
    assert_eq!(caret, Caret { run: 0, offset: 2 });
}

fn matrix() -> Vec<TextLine> {
    let mut lines = vec![tall("(", 0.28, 0.3, 0.015, 0.075)];
    for (row, digits) in [["1", "2"], ["3", "4"], ["5", "6"]].iter().enumerate() {
        let y = 0.302 + row as f32 * 0.028;
        lines.push(line(digits[0], 0.31, y, 0.015, 0.016));
        lines.push(line(digits[1], 0.36, y, 0.015, 0.016));
    }
    lines
}

#[test]
fn dots_lead_to_page_numbers() {
    let mut lines = Vec::new();
    for (row, (name, width)) in [
        ("Colors", 0.1),
        ("Lengths", 0.2),
        ("Types", 0.15),
        ("Codes", 0.1),
    ]
    .iter()
    .enumerate()
    {
        let y = 0.1 + row as f32 * 0.022;
        lines.push(line(name, 0.1, y, *width, 0.016));
        for column in 0..14 {
            let x = 0.32 + column as f32 * 0.035;
            lines.push(line(".", x, y, 0.005, 0.016));
        }
        lines.push(line(&format!("4{row}"), 0.82, y, 0.03, 0.016));
    }
    let copied = copied(&page(lines));
    let rows: Vec<&str> = copied.lines().collect();
    assert_eq!(rows.len(), 4, "{copied}");
    assert!(
        rows[1].starts_with("Lengths") && rows[1].ends_with("41"),
        "{copied}"
    );
}

#[test]
fn matrices_are_read_row_by_row() {
    // With only one bracket the rows are lines of their own.
    let text = page(matrix());
    let digits: String = runs(&text).into_iter().filter(|run| run != "(").collect();
    assert_eq!(digits, "123456");
    assert_eq!(text.lines.len(), 3);

    // Between two they are part of the line around them.
    let mut lines = matrix();
    lines.push(tall(")", 0.39, 0.3, 0.015, 0.075));
    lines.push(line("A =", 0.22, 0.33, 0.04, 0.016));
    let text = page(lines);
    assert_eq!(text.lines.len(), 1);
    assert_eq!(copied(&text), "A = (1 2; 3 4; 5 6)");
    // The row under the pointer counts.
    let caret = text.caret_at(share(0.33, 0.366)).unwrap();
    assert_eq!(run_text(&text, caret.run), "5");
}

#[test]
fn limits_follow_their_sum() {
    let text = page(vec![
        line(
            "Body text above the equation to give a size",
            0.1,
            0.2,
            0.7,
            0.016,
        ),
        line("x =", 0.3, 0.304, 0.05, 0.016),
        tall("∑", 0.37, 0.294, 0.035, 0.036),
        line("i=1", 0.375, 0.333, 0.025, 0.01),
        line("n", 0.383, 0.282, 0.009, 0.01),
        line("a", 0.415, 0.304, 0.012, 0.016),
        line(
            "Body text below the equation goes on here",
            0.1,
            0.4,
            0.7,
            0.016,
        ),
    ]);
    let caret = at(&text, "∑", 0);
    assert_eq!(text.text(text.line(caret)), "x = ∑_(i=1)^n a");
}

#[test]
fn copied_text_is_clean() {
    assert_eq!(
        copy::tidy("ef\u{fb01}cient work\u{fb02}ow v\u{b4}yhody"),
        "efficient workflow výhody"
    );
    assert_eq!(copy::tidy("po\u{2c7}cet m\u{b4}\u{131}sto"), "počet místo");
    assert_eq!(copy::tidy("it\u{b4}s working"), "it's working");

    let text = page(vec![
        line("Cubic inter-", 0.1, 0.2, 0.3, 0.018),
        line("polation works", 0.1, 0.222, 0.32, 0.018),
        line("reliably.", 0.44, 0.222, 0.15, 0.018),
    ]);
    assert_eq!(copied(&text), "Cubic interpolation works reliably.");

    let pages = [
        "End of page one contin-",
        "",
        "ues on page two.",
        "New paragraph.",
    ];
    assert_eq!(
        join_pages(pages.map(str::to_owned)),
        "End of page one continues on page two.\n\nNew paragraph."
    );
}

#[test]
fn paragraphs_and_lines_that_end_early() {
    let text = page(vec![
        line("Para one line one.", 0.1, 0.1, 0.4, 0.016),
        line("Para one line two.", 0.1, 0.122, 0.4, 0.016),
        line("Para two line one.", 0.1, 0.18, 0.4, 0.016),
    ]);
    let first = text.paragraph(Caret { run: 0, offset: 2 });
    assert_eq!(text.text(first), "Para one line one. Para one line two.");
    assert_eq!(
        copied(&text),
        "Para one line one. Para one line two.\n\nPara two line one."
    );

    // An address or a program keeps its lines.
    let text = plain(&[
        "let a = 1;",
        "let b = 2;",
        "let total = a + something.long();",
        "end",
    ]);
    assert_eq!(
        copied(&text),
        "let a = 1;\nlet b = 2;\nlet total = a + something.long();\nend"
    );
}

#[test]
fn selecting_with_the_pointer() {
    let text = plain(&["hello world, and more", "a second line of text"]);
    let y = 0.109;
    assert_eq!(select(&text, share(0.101, y), share(0.152, y)), "hello");
    assert_eq!(select(&text, share(0.152, y), share(0.101, y)), "hello");
    // Blank space belongs to the nearest line.
    let last = text.caret_at(share(0.9, 0.13)).unwrap();
    assert_eq!(last, Caret { run: 1, offset: 21 });
    let first = text.caret_at(share(0.0, 0.0)).unwrap();
    assert_eq!(first, Caret { run: 0, offset: 0 });
    assert!(text.is_over_text(share(0.12, y)));
    assert!(!text.is_over_text(share(0.5, y)));
    assert!(text.is_near_text(share(0.32, y)));
    assert!(!text.is_near_text(share(0.5, 0.5)));

    let word = Selection::new(Caret { run: 0, offset: 0 }, Caret { run: 0, offset: 5 });
    let rects = text.rects(word);
    assert_eq!(rects.len(), 1);
    assert!((rects[0].x1 - 0.15 * PAGE.width).abs() < 0.01, "{rects:?}");
}

#[test]
fn the_next_line_starts_halfway_to_it() {
    let text = page(vec![
        line("First line text", 0.1, 0.2, 0.6, 0.016),
        line("Second line text", 0.1, 0.224, 0.6, 0.016),
    ]);
    let (_, hold) = text.follow(share(0.15, 0.208), None).unwrap();
    let (caret, _) = text.follow(share(0.15, 0.222), Some(hold)).unwrap();
    assert_eq!(text.runs[caret.run].line, 1);
}

#[test]
fn nothing_to_select() {
    let empty = page(Vec::new());
    assert!(empty.is_empty());
    assert_eq!(empty.all(), None);
    assert_eq!(empty.caret_at(Point::default()), None);
    let blank = page(vec![line("   ", 0.1, 0.1, 0.1, 0.02)]);
    assert!(blank.is_empty());
}

const LONG: &str = "The quick brown fox jumps over it";
const OTHER: &str = "Pack my box with five dozen jugs!";

#[test]
fn down_and_up_keep_their_place() {
    let text = plain(&[LONG, "short", OTHER]);
    let start = at(&text, LONG, 20);
    let along = text.along(start);
    let step = |caret, down| text.step(caret, Step::Line { down }, along);
    let short = step(start, true).unwrap();
    assert_eq!(short, at(&text, "short", 5));
    let other = step(short, true).unwrap();
    assert_eq!(other, at(&text, OTHER, 20));
    assert_eq!(step(other, true), None);
    assert_eq!(step(short, false), Some(start));
    assert_eq!(text.enter(true, along), Some(start));
    assert_eq!(text.enter(false, along), Some(other));
}

#[test]
fn steps_by_word_and_letter() {
    let text = plain(&["one two, three", "four"]);
    let stops = |mut caret: Caret, forward: bool| {
        let mut stops = Vec::new();
        while let Some(next) = text.step(caret, Step::Word { forward }, 0.0) {
            caret = next;
            stops.push((caret.run, caret.offset));
        }
        stops
    };
    let (start, end) = (at(&text, "one two, three", 0), at(&text, "four", 4));
    assert_eq!(stops(start, true), [(0, 3), (0, 7), (0, 14), (1, 4)]);
    assert_eq!(stops(end, false), [(1, 0), (0, 9), (0, 4), (0, 0)]);

    let letter = |caret, forward| text.step(caret, Step::Letter { forward }, 0.0);
    let line_end = at(&text, "one two, three", 14);
    assert_eq!(letter(line_end, true), Some(at(&text, "four", 0)));
    assert_eq!(letter(at(&text, "four", 0), false), Some(line_end));
    assert_eq!(letter(end, true), None);
    let edge = |forward| text.step(at(&text, "four", 2), Step::LineEnd { forward }, 0.0);
    assert_eq!(
        (edge(false), edge(true)),
        (Some(at(&text, "four", 0)), Some(end))
    );
}

#[test]
fn accents_stay_with_their_letters() {
    let text = plain(&["e\u{301}a"]);
    let start = Caret { run: 0, offset: 0 };
    let next = text.step(start, Step::Letter { forward: true }, 0.0);
    assert_eq!(next, Some(Caret { run: 0, offset: 2 }));
}

fn shares(x: f32, y: f32, width: f32, height: f32) -> Rect {
    let (a, b) = (share(x, y), share(x + width, y + height));
    spanning(a, b)
}

fn math(rect: Rect) -> Selected {
    Selected {
        rect,
        math: true,
        block: 0,
    }
}

#[test]
fn a_fraction_is_one_shape_unless_something_is_between() {
    let parts = [
        math(shares(0.3, 0.4, 0.22, 0.018)),
        math(shares(0.31, 0.428, 0.2, 0.018)),
    ];
    let column = PAGE.width * 0.8;
    assert_eq!(join(&parts, &[], 14.0, column).len(), 1);
    let between = shares(0.35, 0.419, 0.1, 0.008);
    assert_eq!(join(&parts, &[between], 14.0, column).len(), 2);
}

/// The area inside an outline, without the corners its curves cut off.
fn covers(outline: &[Vec<Corner>], point: Point) -> bool {
    let mut inside = false;
    for contour in outline {
        for (at, corner) in contour.iter().enumerate() {
            let (a, b) = (corner.corner, contour[(at + 1) % contour.len()].corner);
            if (a.y > point.y) != (b.y > point.y)
                && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
            {
                inside = !inside;
            }
        }
    }
    inside
}

#[test]
fn outlines_join_what_is_close() {
    let near = [
        shares(0.1, 0.1, 0.4, 0.02),
        shares(0.1, 0.125, 0.4, 0.02),
        shares(0.1, 0.163, 0.35, 0.02),
        shares(0.1, 0.188, 0.4, 0.02),
    ];
    assert_eq!(trace(&near, &[], 15.0).len(), 1);
    let apart = [near[0], near[1], shares(0.1, 0.3, 0.4, 0.02)];
    assert_eq!(trace(&apart, &[], 15.0).len(), 2);
    // Nothing thin reaches down from the limit of an integral.
    let limit = [
        shares(0.25, 0.2, 0.5, 0.02),
        shares(0.35, 0.22, 0.022, 0.018),
        shares(0.1, 0.266, 0.7, 0.02),
    ];
    assert_eq!(trace(&limit, &[], 15.0).len(), 2);
    // Nor over something that is not selected.
    let lines = [shares(0.1, 0.1, 0.5, 0.016), shares(0.1, 0.14, 0.5, 0.016)];
    let between = shares(0.15, 0.12, 0.3, 0.014);
    assert_eq!(trace(&lines, &[between], 12.0).len(), 2);
}

#[test]
fn outlines_keep_short_lines_short() {
    let lines = [
        shares(0.1, 0.2, 0.6, 0.015),
        shares(0.1, 0.22, 0.15, 0.015),
        shares(0.1, 0.24, 0.6, 0.015),
    ];
    let outline = trace(&lines, &[], 12.0);
    assert_eq!(outline.len(), 1);
    assert!(outline[0].len() >= 8);
    assert!(!covers(&outline, share(0.5, 0.2275)));
    assert!(covers(&outline, share(0.2, 0.2275)));
}

#[test]
fn outlines_have_only_numbers_and_holes() {
    let odd = [
        shares(0.1, 0.2, 0.6, 0.02),
        shares(0.1, 0.220001, 0.6, 0.02),
        shares(0.7, 0.24, 0.0001, 0.02),
    ];
    for corner in trace(&odd, &[], 15.0).iter().flatten() {
        for point in [corner.from, corner.corner, corner.to] {
            assert!(point.x.is_finite() && point.y.is_finite());
        }
    }
    let frame = [
        Rect::new(100.0, 100.0, 300.0, 130.0),
        Rect::new(100.0, 270.0, 300.0, 300.0),
        Rect::new(100.0, 100.0, 130.0, 300.0),
        Rect::new(270.0, 100.0, 300.0, 300.0),
    ];
    let outline = trace(&frame, &[], 15.0);
    assert_eq!(outline.len(), 2);
    assert!(!covers(&outline, Point::new(200.0, 200.0)));
    assert!(covers(&outline, Point::new(200.0, 115.0)));
}

#[test]
fn a_selection_covers_its_letters_and_no_others() {
    let text = page(vec![
        line("Unselected prefix selected tail", 0.1, 0.2, 0.6, 0.02),
        line("Full second line selected here", 0.1, 0.225, 0.6, 0.02),
        line("Nothing here", 0.1, 0.25, 0.24, 0.02),
    ]);
    let selection = Selection::new(Caret { run: 0, offset: 18 }, Caret { run: 1, offset: 30 });
    let outline = text.outline(selection);
    assert_eq!(outline.contours.len(), 1);
    for run in 0..3 {
        for (offset, letter) in text.letters(run).iter().enumerate() {
            let caret = Caret { run, offset };
            let selected = caret >= selection.start && caret < selection.end;
            let center = letter.quad.bounds().center();
            if !letter.character.is_whitespace() {
                assert_eq!(covers(&outline.contours, center), selected, "{caret:?}");
            }
        }
    }
    // Asked for again, it is the same one.
    assert!(Arc::ptr_eq(&outline, &text.outline(selection)));
}

#[test]
fn a_line_added_below_leaves_the_corners_above_alone() {
    let one = shares(0.1, 0.2, 0.8, 0.015);
    let two = shares(0.1, 0.222, 0.35, 0.015);
    let single = trace(&[one], &[], 14.0);
    let both = trace(&[one, two], &[], 14.0);
    assert_eq!(single[0][..2], both[0][..2]);
}

#[test]
fn full_pages_are_quick() {
    let mut lines = Vec::new();
    for row in 0..100 {
        for column in 0..50 {
            let (x, y) = (0.05 + column as f32 * 0.018, 0.05 + row as f32 * 0.009);
            lines.push(line("x", x, y, 0.015, 0.007));
        }
    }
    // The best of a few: a busy machine slows down some, a slower way of
    // doing it all of them.
    let best = (0..5).map(|_| {
        let start = Instant::now();
        let text = page(lines.clone());
        assert!(!text.outline(text.all().unwrap()).contours.is_empty());
        start.elapsed()
    });
    let best = best.min().unwrap();
    // Without optimizations, too.
    assert!(best < Duration::from_millis(1500), "{best:?}");
}
