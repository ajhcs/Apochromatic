//! The theme's fonts and colours, which styles name instead of stating.

use std::sync::Arc;

use super::props::{Name, parse_hex};
use super::xml::{Event, Reader};
use crate::types::Color;

#[derive(Debug, Clone, Default)]
pub struct Theme {
    /// dk1, lt1, dk2, lt2, accent1 to accent6, hlink, folHlink.
    colors: [Option<Color>; 12],
    /// Major then minor: Latin, East Asian, complex script.
    fonts: [Option<Name>; 6],
}

const COLOR_NAMES: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

impl Theme {
    pub fn parse(text: &str) -> Self {
        let mut theme = Theme::default();
        let mut reader = Reader::new(text);
        let mut scheme = None::<usize>;
        let mut font_group = None::<usize>;
        loop {
            match reader.next() {
                Event::Start(tag) => match tag.local() {
                    "majorFont" => font_group = Some(0),
                    "minorFont" => font_group = Some(3),
                    name => {
                        if let Some(slot) = COLOR_NAMES.iter().position(|n| *n == name) {
                            scheme = Some(slot);
                        }
                    }
                },
                Event::Empty(tag) => match (tag.local(), scheme, font_group) {
                    ("srgbClr", Some(slot), _) => {
                        theme.colors[slot] = tag.attr("val").and_then(|v| parse_hex(&v));
                    }
                    ("sysClr", Some(slot), _) => {
                        theme.colors[slot] = tag.attr("lastClr").and_then(|v| parse_hex(&v));
                    }
                    ("latin", _, Some(base)) => theme.set_font(base, &tag),
                    ("ea", _, Some(base)) => theme.set_font(base + 1, &tag),
                    ("cs", _, Some(base)) => theme.set_font(base + 2, &tag),
                    _ => {}
                },
                Event::End(name) => {
                    let local = name.rsplit(':').next().unwrap_or(name);
                    if COLOR_NAMES.contains(&local) {
                        scheme = None;
                    }
                    if matches!(local, "majorFont" | "minorFont") {
                        font_group = None;
                    }
                }
                Event::Eof => return theme,
                Event::Text(_) => {}
            }
        }
    }

    fn set_font(&mut self, slot: usize, tag: &super::xml::Tag<'_>) {
        if let Some(face) = tag.attr("typeface").filter(|v| !v.trim().is_empty()) {
            self.fonts[slot] = Some(Arc::from(face.trim()));
        }
    }

    /// A colour by the name a document uses: `accent1`, `text1`, `bg2`.
    pub fn color(&self, name: &str) -> Option<Color> {
        let slot = match name {
            "dark1" | "dk1" | "text1" | "tx1" => 0,
            "light1" | "lt1" | "background1" | "bg1" => 1,
            "dark2" | "dk2" | "text2" | "tx2" => 2,
            "light2" | "lt2" | "background2" | "bg2" => 3,
            "accent1" => 4,
            "accent2" => 5,
            "accent3" => 6,
            "accent4" => 7,
            "accent5" => 8,
            "accent6" => 9,
            "hyperlink" | "hlink" => 10,
            "followedHyperlink" | "folHlink" => 11,
            _ => return None,
        };
        self.colors[slot].or(match slot {
            0 => Some(Color::BLACK),
            1 => Some(Color::WHITE),
            10 => Some(Color::rgb(0.02, 0.39, 0.76)),
            _ => None,
        })
    }

    /// A family by the name a document uses: `minorHAnsi`, `majorEastAsia`.
    pub fn font(&self, name: &str) -> Option<Name> {
        let base = if name.starts_with("major") { 0 } else { 3 };
        let slot = if name.ends_with("EastAsia") {
            base + 1
        } else if name.ends_with("Bidi") {
            base + 2
        } else {
            base
        };
        self.fonts[slot]
            .clone()
            .or_else(|| self.fonts[base].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_scheme_colours_and_font_groups() {
        let theme = Theme::parse(
            r#"<a:theme><a:themeElements><a:clrScheme><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:accent1><a:srgbClr val="4472C4"/></a:accent1></a:clrScheme><a:fontScheme><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface="MS Gothic"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#,
        );
        assert!(theme.color("accent1").is_some());
        assert_eq!(theme.font("minorHAnsi").as_deref(), Some("Calibri"));
        assert_eq!(theme.font("majorHAnsi").as_deref(), Some("Calibri Light"));
        assert_eq!(theme.font("majorEastAsia").as_deref(), Some("MS Gothic"));
    }
}
