//! Text of files from before UTF-8 was usual.

use encoding::DecoderTrap;
use encoding::label::encoding_from_whatwg_label;
use encoding::types::EncodingRef;

/// How the texts of a file are encoded. `None` is UTF-8 where that fits, or
/// else the Windows characters of Western Europe: for files that do not say.
#[derive(Clone, Copy)]
pub(crate) struct Text(Option<EncodingRef>);

impl std::fmt::Debug for Text {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0.map_or("unknown", |set| set.name()))
    }
}

impl Text {
    pub const UNKNOWN: Self = Self(None);
    pub const UTF_8: Self = Self(Some(encoding::all::UTF_8));

    /// By the names programs use. `None` for one that is not known.
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim_matches(|c: char| c.is_whitespace() || c == '\0');
        let name = name.to_ascii_lowercase();
        let digits = name.trim_start_matches(|c: char| !c.is_ascii_digit());
        known(&name)
            .or_else(|| known(&name.replace('_', "-")))
            .or_else(|| digits.parse().ok().and_then(Self::page))
    }

    /// By the number Windows gives a character set.
    pub fn page(number: u32) -> Option<Self> {
        let name = match number {
            65001 => "utf-8",
            1200 => "utf-16le",
            1201 => "utf-16be",
            874 => "windows-874",
            932 | 943 => "shift_jis",
            936 | 51936 => "gbk",
            949 | 51949 => "euc-kr",
            950 => "big5",
            866 => "ibm866",
            10000 | 32768 => "macintosh",
            10007 => "x-mac-cyrillic",
            20866 => "koi8-r",
            21866 => "koi8-u",
            20932 | 51932 => "euc-jp",
            50220..=50222 => "iso-2022-jp",
            52936 | 54936 => "gb18030",
            32769 => "windows-1252",
            20127 | 367 => return Some(Self::UNKNOWN),
            1250..=1258 => return known(&format!("windows-{number}")),
            28591..=28606 => return known(&format!("iso-8859-{}", number - 28590)),
            _ => return None,
        };
        known(name)
    }

    /// Appends the text of `bytes`; what makes no sense becomes U+FFFD.
    pub fn write(self, bytes: &[u8], out: &mut String) {
        // These give ASCII letters another meaning.
        let apart = self
            .0
            .is_some_and(|set| matches!(set.name(), "utf-16le" | "utf-16be" | "iso-2022-jp"));
        if !apart && let Some(text) = ascii(bytes) {
            out.push_str(text);
            return;
        }
        let set = self.0.unwrap_or_else(|| {
            if std::str::from_utf8(bytes).is_ok() {
                encoding::all::UTF_8
            } else {
                encoding::all::WINDOWS_1252
            }
        });
        let mut bytes = bytes;
        // Programs that fill a field of so many bytes may cut the last letter.
        if set.name() == "utf-8"
            && let Err(error) = std::str::from_utf8(bytes)
            && error.error_len().is_none()
        {
            bytes = &bytes[..error.valid_up_to()];
        }
        match set.decode(bytes, DecoderTrap::Replace) {
            Ok(text) => out.push_str(&text),
            Err(_) => out.push('\u{FFFD}'),
        }
    }

    pub fn decode(self, bytes: &[u8]) -> String {
        let mut out = String::new();
        self.write(bytes, &mut out);
        out
    }
}

fn known(name: &str) -> Option<Text> {
    encoding_from_whatwg_label(name).map(|set| Text(Some(set)))
}

fn ascii(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes)
        .ok()
        .filter(|text| text.is_ascii())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_numbers_lead_to_the_same_text() {
        let text = |set: Option<Text>, bytes: &[u8]| set.unwrap().decode(bytes);
        assert_eq!(text(Text::named("windows-1251"), &[0xCF, 0xF0]), "Пр");
        assert_eq!(text(Text::page(1251), &[0xCF, 0xF0]), "Пр");
        assert_eq!(text(Text::named("CP1251"), &[0xCF, 0xF0]), "Пр");
        assert_eq!(text(Text::named("SJIS"), &[0x93, 0xFA]), "日");
        assert_eq!(text(Text::named("ISO_8859-15"), &[0xA4]), "€");
        assert_eq!(text(Text::page(28592), &[0xE6]), "ć");
        assert_eq!(text(Text::page(936), &[0xD6, 0xD0, b'a']), "中a");
        assert_eq!(text(Text::page(949), &[0xC7, 0xD1]), "한");
        assert_eq!(text(Text::page(950), &[0xA4, 0xA4]), "中");
        assert_eq!(text(Text::page(1200), b"a\0"), "a");
        assert_eq!(Text::UTF_8.decode(b"a\xE0\xB1"), "a");
        assert!(Text::named("martian").is_none());
        assert_eq!(Text::UNKNOWN.decode("é".as_bytes()), "é");
        assert_eq!(Text::UNKNOWN.decode(&[0x80, b'a']), "€a");
    }
}
