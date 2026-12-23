//! Decodes embedded font parts (`.fntdata`) given on the command line, times
//! each one and reads it back with the font reader.
//!
//! `cargo run --release -p apochromatic-fonts --example embedded_fonts -- a.fntdata ...`

use std::time::Instant;

use rustybuzz::ttf_parser::Face;

fn main() {
    for path in std::env::args().skip(1) {
        let Ok(bytes) = std::fs::read(&path) else {
            println!("{path}: unreadable");
            continue;
        };
        let started = Instant::now();
        let font = apochromatic_fonts::eot::unwrap(&bytes);
        let took = started.elapsed();
        let summary = match font.as_deref().map(|font| Face::parse(font, 0)) {
            None => "not used".to_string(),
            Some(Err(error)) => format!("decoded but unreadable: {error}"),
            Some(Ok(face)) => format!(
                "{} glyphs, {} bytes, outlines of {} sampled glyphs",
                face.number_of_glyphs(),
                font.as_ref().map_or(0, Vec::len),
                (0..face.number_of_glyphs())
                    .step_by(7)
                    .filter(|&id| face
                        .outline_glyph(rustybuzz::ttf_parser::GlyphId(id), &mut Sink)
                        .is_some())
                    .count()
            ),
        };
        println!("{path}: {:.2} ms, {summary}", took.as_secs_f64() * 1000.0);
    }
}

struct Sink;

impl rustybuzz::ttf_parser::OutlineBuilder for Sink {
    fn move_to(&mut self, _: f32, _: f32) {}
    fn line_to(&mut self, _: f32, _: f32) {}
    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
    fn close(&mut self) {}
}
