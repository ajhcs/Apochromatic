//! The pictures of common kinds of file, for the document inspector.
use std::sync::LazyLock;

use iced::widget::image;

#[derive(Debug, Clone, Copy)]
pub enum Format {
    Pdf,
    Png,
    Jpeg,
    Svg,
    Text,
}

pub fn texture(bytes: &'static [u8]) -> image::Handle {
    let pixels = ::image::load_from_memory(bytes)
        .expect("embedded file icon")
        .into_rgba8();
    image::Handle::from_rgba(pixels.width(), pixels.height(), pixels.into_raw())
}

/// Decode just the formats that have been displayed. Handles are cheap to clone.
pub fn icon(format: Format) -> image::Handle {
    static PDF: LazyLock<image::Handle> =
        LazyLock::new(|| texture(include_bytes!("../../assets/PDF.png")));
    static PNG: LazyLock<image::Handle> =
        LazyLock::new(|| texture(include_bytes!("../../assets/PNG.png")));
    static JPEG: LazyLock<image::Handle> =
        LazyLock::new(|| texture(include_bytes!("../../assets/JPG.png")));
    static SVG: LazyLock<image::Handle> =
        LazyLock::new(|| texture(include_bytes!("../../assets/SVG.png")));
    static TEXT: LazyLock<image::Handle> =
        LazyLock::new(|| texture(include_bytes!("../../assets/TXT.png")));
    match format {
        Format::Pdf => PDF.clone(),
        Format::Png => PNG.clone(),
        Format::Jpeg => JPEG.clone(),
        Format::Svg => SVG.clone(),
        Format::Text => TEXT.clone(),
    }
}
