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

/// Checks the index file on a thread of its own and renews it if fonts were
/// installed or removed, which takes a while. The index itself is not kept: it
/// is 1 MB, and the start window needs none of it.
pub fn renew() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let started = std::thread::Builder::new()
            .name("fonts".into())
            .spawn(|| apochromatic_pdf::fonts::book().save_ahead());
        drop(started);
    });
}

/// Reads, or builds, the index on a thread of its own, so the first deck or
/// PDF with fonts it does not carry does not wait for it. Only the first
/// call does anything; the app calls it once the first window with a document
/// is open, so that window is not slowed down.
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
