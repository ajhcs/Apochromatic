//! The characters of TeX's math fonts, which come without names a reader
//! could know: PDFs made by TeX seldom say what they stand for.

/// The first 128 codes of cmex10, the font of large brackets, sums and
/// integrals. What only helps to build a larger sign is a space.
const EXTENSION: &str = "()[]⌊⌋⌈⌉{}⟨⟩|‖/\\\
    ()()[]⌊⌋⌈⌉{}⟨⟩/\\\
    ()[]⌊⌋⌈⌉{}⟨⟩/\\/\\\
    ⎛⎞⎡⎤⎣⎦⎢⎥⎧⎫⎩⎭⎨⎬⎪⏐\
    ⎝⎠⎜⎟⟨⟩⨆⨆∮∮⨀⨀⨁⨁⨂⨂\
    ∑∏∫⋃⋂⨄⋀⋁∑∏∫⋃⋂⨄⋀⋁\
    ∐∐ˆˆˆ˜˜˜[]⌊⌋⌈⌉{}\
    √√√√⎷⏐⌜‖↑↓⏞⏞⏟⏟⇑⇓";

/// What `code` of the large-sign font stands for. Some programs move the
/// control codes up out of the way.
fn extension(code: u32) -> Option<char> {
    let code = match code {
        161..=170 => code - 161,
        173..=195 => code - 163,
        196 => 127,
        _ => code,
    };
    EXTENSION.chars().nth(code as usize)
}

/// What the character `code` stands for in `font`, if it is one of TeX's
/// math fonts whose names for it say nothing.
pub(crate) fn character(font: &str, code: u32) -> Option<char> {
    // A font of which only some letters are kept is called ABCDEF+NAME.
    let name = font.rsplit('+').next().unwrap_or(font).to_ascii_uppercase();
    let is = |start: &str| name.starts_with(start);
    if is("CMEX") || is("LMMATHEXTENSION") || is("EUEX") || is("TXEX") || is("PXEX") {
        return extension(code);
    }
    if is("CMMI") || is("LMMATHITALIC") {
        return (code == 126).then_some('\u{20d7}');
    }
    if is("CMSY") || is("CMBSY") || is("LMMATHSYMBOLS") {
        return match code {
            // The strokes that go through the next sign, or before it.
            54 => Some('\u{338}'),
            55 => Some('↦'),
            _ => None,
        };
    }
    None
}

/// The parts of large signs that Adobe's list of names puts in Unicode's
/// private area, from U+F8E5 on.
const PARTS: &str = "⎺⏐―®©™⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪⎮⎞⎟⎠⎤⎥⎦⎫⎬⎭";

/// The real character for one of those.
pub(crate) fn private(character: char) -> Option<char> {
    let at = u32::from(character).checked_sub(0xf8e5)?;
    PARTS.chars().nth(at as usize)
}

/// What a letter that hangs from its baseline stands for: only the large
/// signs do, whatever their font is called.
pub(crate) fn hanging(character: char) -> Option<char> {
    // A font that does name its brackets.
    if "()[]{}|/\\".contains(character) {
        return None;
    }
    let code = u32::from(character);
    let known = code < 128 || (161..=196).contains(&code);
    known.then(|| extension(code)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_signs_have_names() {
        assert_eq!(EXTENSION.chars().count(), 128);
        for (code, sign) in [
            (0, '('),
            (18, '('),
            (33, ')'),
            (48, '⎛'),
            (65, '⎠'),
            (80, '∑'),
            (88, '∑'),
            (90, '∫'),
            (97, '∐'),
            (104, '['),
            (111, '}'),
            (112, '√'),
            (127, '⇓'),
            (179, '('),
        ] {
            assert_eq!(character("ABCDEF+CMEX10", code), Some(sign), "{code}");
        }
        assert_eq!(character("XYZABC+LMMathExtension10-Regular", 82), Some('∫'));
        assert_eq!(character("CMMI10", 126), Some('\u{20d7}'));
        assert_eq!(character("Helvetica", 80), None);
        assert_eq!(private('\u{f8eb}'), Some('⎛'));
        assert_eq!(private('\u{f8f5}'), Some('⎮'));
        assert_eq!(private('\u{f8f6}'), Some('⎞'));
        assert_eq!(private('\u{f8fe}'), Some('⎭'));
        assert_eq!(private('\u{f8ff}'), None);
        assert_eq!(hanging('Z'), Some('∫'));
        assert_eq!(hanging('∑'), None);
        assert_eq!(hanging('['), None);
    }
}
