//! The installed fonts are listed only once text needs one, and text looks the
//! same as if they had been there from the start (vendor/PATCHES.md).

use std::sync::{Arc, OnceLock};

use iced::advanced::graphics::text::cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, Weight, fontdb,
};

fn installed() -> Vec<fontdb::FaceInfo> {
    static FACES: OnceLock<Vec<fontdb::FaceInfo>> = OnceLock::new();
    FACES
        .get_or_init(|| {
            let mut db = fontdb::Database::new();
            db.load_system_fonts();
            db.faces().cloned().collect()
        })
        .clone()
}

/// Those of the interface, and the icons iced puts first, which have few
/// characters.
fn bundled() -> impl Iterator<Item = fontdb::Source> {
    let icons = include_bytes!("../../../vendor/iced_graphics/fonts/Iced-Icons.ttf").as_slice();
    [icons]
        .into_iter()
        .chain(scramble_ui::font::FILES)
        .map(|bytes| fontdb::Source::Binary(Arc::new(bytes)))
}

fn interface(weight: Weight) -> Attrs<'static> {
    Attrs::new()
        .family(Family::Name("Roboto Flex"))
        .weight(weight)
}

/// The face, glyph and place of everything drawn.
fn shaped(
    fonts: &mut FontSystem,
    text: &str,
    attrs: &Attrs<'_>,
    shaping: Shaping,
) -> Vec<(String, u16, [i32; 3])> {
    let mut buffer = Buffer::new(fonts, Metrics::new(16.0, 20.0));
    buffer.set_size(fonts, Some(400.0), None);
    buffer.set_text(fonts, text, attrs, shaping, None);
    buffer.shape_until_scroll(fonts, false);
    let mut found = Vec::new();
    for run in buffer.layout_runs() {
        for glyph in run.glyphs {
            let face = fonts.db().face(glyph.font_id).unwrap();
            let place = [glyph.x, glyph.w, run.line_y].map(|value| (value * 64.0).round() as i32);
            found.push((face.post_script_name.clone(), glyph.glyph_id, place));
        }
    }
    found
}

const COVERED: &[&str] = &[
    "",
    "Open a file\n\tor drop one here",
    "R\u{e9}sum\u{e9} \u{2013} 2.pdf \u{2026} \u{201c}\u{17d}\u{201d}",
    "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}, \u{39a}\u{3b1}\u{3bb}\u{3b7}",
];
const CHINESE: &str = "\u{4e2d}\u{6587}\u{6587}\u{4ef6} a.docx";
const UNCOVERED: &[&str] = &[
    CHINESE,
    "\u{62a}\u{642}\u{631}\u{64a}\u{631} 2.pdf",
    "\u{5e9}\u{5dc}\u{5d5}\u{5dd}.xlsx",
    "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{30e1}\u{30e2}",
    "\u{d55c}\u{ae00} \u{e2a}\u{e27}\u{e31}\u{e2a} \u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}",
    "\u{1f600} \u{1f469}\u{200d}\u{1f4bb} \u{2708}\u{fe0f}",
    "a \u{2192} b \u{2713} \u{221e} \u{e800} \u{f0000} \u{2603}",
];

/// Each text gets a font system of its own, so that every one of them starts
/// without the installed fonts.
#[test]
fn text_is_drawn_the_same_whenever_the_fonts_are_listed() {
    let mut whole = FontSystem::new_with_fonts(bundled());
    let mut cases = Vec::new();
    for weight in [400, 500, 600, 700].map(Weight) {
        cases.push(interface(weight));
        cases.push(interface(weight).style(Style::Italic));
    }
    for family in [
        Family::Name("Segoe UI"),
        Family::Name("Georgia"),
        Family::Name("Not Installed"),
        Family::Monospace,
        Family::SansSerif,
    ] {
        cases.push(Attrs::new().family(family));
        cases.push(Attrs::new().family(family).weight(Weight::BOLD));
    }
    for text in COVERED.iter().chain(UNCOVERED) {
        for attrs in &cases {
            for shaping in [Shaping::Basic, Shaping::Advanced] {
                let mut later = FontSystem::new_listing_later(bundled(), installed);
                let regular = interface(Weight::NORMAL);
                let label = shaped(&mut later, "Open", &regular, Shaping::Advanced);
                assert!(!later.is_listed());
                assert_eq!(
                    shaped(&mut later, text, attrs, shaping),
                    shaped(&mut whole, text, attrs, shaping),
                    "{text:?} {attrs:?} {shaping:?}"
                );
                // What was shaped before is still what would be.
                let again = shaped(&mut later, "Open", &regular, Shaping::Advanced);
                assert_eq!(again, label);
            }
        }
    }
}

#[test]
fn a_character_no_bundled_font_has_lists_the_fonts() {
    let mut fonts = FontSystem::new_listing_later(bundled(), installed);
    for text in COVERED {
        for weight in [Weight::NORMAL, Weight::BOLD] {
            shaped(&mut fonts, text, &interface(weight), Shaping::Advanced);
        }
    }
    assert!(!fonts.is_listed(), "the interface needs no installed font");
    let attrs = interface(Weight::NORMAL);
    let glyphs = shaped(&mut fonts, CHINESE, &attrs, Shaping::Advanced);
    assert!(fonts.is_listed());
    if cfg!(windows) {
        assert!(glyphs.iter().all(|(_, glyph, _)| *glyph != 0), "{glyphs:?}");
    }
}

/// The font system of the program, from its start on.
#[cfg(windows)]
#[test]
fn the_program_lists_the_fonts_once_a_name_needs_them() {
    use iced::advanced::graphics::text::{font_system, to_attributes};
    use scramble_ui::font::{Type, files, measure};

    for file in files() {
        font_system().write().unwrap().load_font(file);
    }
    for style in [Type::TitleLarge, Type::LabelLarge, Type::BodyMedium] {
        assert!(measure("Open a file\u{2026}", style) > 10.0);
    }
    let slanted = |family| {
        let font = iced::Font {
            style: iced::font::Style::Italic,
            ..iced::Font::with_name(family)
        };
        !to_attributes(font).cache_key_flags.is_empty()
    };
    assert!(slanted("Roboto Flex"), "it has no italic of its own");
    assert!(!font_system().write().unwrap().raw().is_listed());

    // Before any text of theirs is shaped.
    assert!(!slanted("Segoe UI"));
    assert!(slanted("Segoe UI Symbol"));

    let mut fonts = font_system().write().unwrap();
    let version = fonts.version();
    let attrs = to_attributes(iced::Font::with_name("Segoe UI"));
    let glyphs = shaped(fonts.raw(), "Name", &attrs, Shaping::Advanced);
    assert!(glyphs.iter().all(|(face, ..)| face == "SegoeUI"));
    assert!(fonts.raw().is_listed());
    assert!(fonts.installed().len() > 20);
    // Nothing on screen has to be laid out again.
    assert_eq!(fonts.version(), version);
}
