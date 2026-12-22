//! Vim's visual line mode shows whole lines, measured on the pixels drawn.

use iced::advanced::renderer::{Headless, Style};
use iced::futures::executor::block_on;
use iced::mouse::Cursor;
use iced::{Color, Event, Font, Size, window};
use iced_runtime::{UserInterface, user_interface::Cache};

use crate::ui::scheme;
use crate::ui::source_editor::{Look, Message, SourceEditor, Syntax, vim};

const SIZE: Size = Size::new(300.0, 200.0);
const TEXT: f32 = 14.0;

/// How many lines are highlighted at the left edge, in the middle and at the
/// right edge of the text. Unselected text must stay clear of all three.
fn highlighted(editor: &SourceEditor) -> [usize; 3] {
    let renderer = iced::Renderer::new(crate::ui::font::TEXT, 14.into(), Some("tiny-skia"));
    let mut renderer = block_on(renderer).expect("the software renderer");
    let theme = scheme::theme("lines".into(), scheme::DEFAULT_SEED, false);
    let view = editor.view(Look {
        id: None,
        font: Font::MONOSPACE,
        size: TEXT,
        padding: 0.into(),
        syntax: Syntax::Plain,
    });
    let mut interface = UserInterface::build(view, SIZE, Cache::default(), &mut renderer);
    let now = iced::time::Instant::now();
    let _ = interface.update(
        &[Event::Window(window::Event::RedrawRequested(now))],
        Cursor::Unavailable,
        &mut renderer,
        &mut iced::advanced::clipboard::Null,
        &mut Vec::new(),
    );
    let style = Style {
        text_color: Color::BLACK,
    };
    interface.draw(&mut renderer, &theme, &style, Cursor::Unavailable);
    let pixels = Size::new(SIZE.width as u32, SIZE.height as u32);
    let rgba = renderer.screenshot(pixels, 1.0, Color::WHITE);
    let at = |x: u32, y: u32| {
        let at = (y * pixels.width + x) as usize * 4;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    };
    // Nothing is written or selected in the last row.
    let plain = at(pixels.width - 2, pixels.height - 2);
    [1, pixels.width / 2, pixels.width - 2].map(|x| {
        let rows = (0..pixels.height).filter(|y| at(x, *y) != plain).count();
        (rows as f32 / (TEXT * 1.3)).round() as usize
    })
}

/// Presses `keys` in an editor with `text`, and counts what shows.
fn after(text: &str, keys: &str) -> [usize; 3] {
    let mut editor = SourceEditor::new(text);
    editor.set_vim(true);
    for key in keys.chars() {
        editor.update(Message::Vim(vim::Key::Char(key)));
    }
    highlighted(&editor)
}

#[test]
fn visual_line_mode_shows_every_line_from_edge_to_edge() {
    let text = " one\n\n three and more\n last";
    assert_eq!(after(text, "V"), [1; 3]);
    // An empty line, the last one of the file, and all of them.
    assert_eq!(after(text, "jV"), [1; 3]);
    assert_eq!(after(text, "GV"), [1; 3]);
    assert_eq!(after(text, "Vjjj"), [4; 3]);
    assert_eq!(after(text, "GVkk"), [3; 3], "from below");
    assert_eq!(after("", "V"), [1; 3]);
}

#[test]
fn wrapped_and_right_to_left_lines_are_shown_whole() {
    let [left, middle, right] = after(&" some words".repeat(8), "V");
    assert!(left >= 2 && (middle, right) == (left, left));
    let right_to_left = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
    assert_eq!(after(right_to_left, "V"), [1; 3]);
    assert_eq!(after(&format!(" a\n{right_to_left}"), "Vj"), [2; 3]);
}

#[test]
fn character_mode_ends_at_the_cursor() {
    let text = " one\n two\n three";
    assert_eq!(after(text, "vj"), [2, 1, 1]);
    // From lines to characters and back.
    assert_eq!(after(text, "Vv"), [1, 0, 0]);
    assert_eq!(after(text, "vV"), [1; 3]);
}
