//! Text shaping, in vendor/rustybuzz, takes any text and any font: files
//! bring both, and neither may stop the app.

use rustybuzz::ttf_parser::Tag;
use rustybuzz::{Face, UnicodeBuffer, shape};

const FONTS: [&[u8]; 3] = [
    include_bytes!("../../apochromatic/assets/fonts/DancingScript.ttf"),
    include_bytes!("../../apochromatic/assets/fonts/PatrickHand-Regular.ttf"),
    include_bytes!("../../apochromatic/assets/DMSerifDisplay-Regular.ttf"),
];

/// Where the font keeps its substitutions.
fn substitutions(font: &[u8]) -> std::ops::Range<usize> {
    let face = Face::from_slice(font, 0).expect("a font");
    let table = face
        .raw_face()
        .table(Tag::from_bytes(b"GSUB"))
        .expect("substitutions");
    let start = table.as_ptr() as usize - font.as_ptr() as usize;
    start..start + table.len()
}

fn glyphs(font: &[u8], text: &str) -> Option<usize> {
    let face = Face::from_slice(font, 0)?;
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    Some(shape(&face, &[], buffer).len())
}

/// One syllable can hold more letters than a byte counts.
#[test]
fn long_indic_syllables() {
    // The font says that it knows Devanagari, so its rules apply.
    let mut font = FONTS[0].to_vec();
    let table = substitutions(&font);
    let latin = font[table.clone()]
        .windows(4)
        .position(|tag| tag == b"latn")
        .expect("a Latin script");
    font[table.start + latin..][..4].copy_from_slice(b"dev2");
    let text = format!("\u{915}{}", "\u{93f}".repeat(600));
    assert!(glyphs(&font, &text).is_some_and(|glyphs| glyphs >= 601));
}

/// Tables that point at nothing, or list things backwards, match nothing.
#[test]
fn damaged_fonts() {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    for font in FONTS {
        let table = substitutions(font);
        let mut damaged = font.to_vec();
        for _ in 0..1000 {
            for _ in 0..1 + random(12) {
                let at = table.start + random(table.len());
                damaged[at] = [0, 0xff, damaged[at] ^ 1, random(256) as u8][random(4)];
            }
            glyphs(
                &damaged,
                "The first office staff: 1/2 cafe\u{301}, AVATAR 3rd",
            );
            damaged[table.clone()].copy_from_slice(&font[table.clone()]);
        }
    }
}
