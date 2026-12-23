//! The list of installed fonts, kept between runs so a deck's fonts are
//! found without reading every font file.

use std::sync::Once;

/// Says where the index is kept. Called first thing, before anything looks
/// a font up.
pub fn keep() {
    let Some(dir) = apochromatic_store::paths::cache_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_ok() {
        apochromatic_pdf::fonts::keep_index_at(dir.join("fonts.index"));
    }
}

/// Reads, or builds, the index on a thread of its own, so the first deck or
/// PDF with fonts it does not carry does not wait for it. Only the first
/// call does anything; the app calls it once its first window is open, so
/// that window is not slowed down.
pub fn warm() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let started = std::thread::Builder::new().name("fonts".into()).spawn(|| {
            let _ = apochromatic_pdf::fonts::book()
                .find("Segoe UI", apochromatic_fonts::Style::default());
        });
        // Without the thread the index is read when first needed.
        drop(started);
    });
}
