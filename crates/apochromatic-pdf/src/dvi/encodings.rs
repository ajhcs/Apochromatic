//! What the character codes of TeX's fonts stand for, from the encoding
//! files that come with TeX. `\0` is a code with no character in Unicode.

/// Accents, quotes and ligatures of the encodings with 256 characters.
const WIDE_LOW: &str = "`´ˆ˜¨˝˚ˇ˘¯˙¸˛‚‹›“”„«»–—\u{200c}\0ı\0ﬀﬁﬂﬃﬄ";
const CYRILLIC_LOW: &str = "`´ˆ˜¨˝˚ˇ˘¯˙¸˛Ӏ〈〉“”\0\0\0–—\u{200c}\0ı\0ﬀﬁﬂﬃﬄ";
const GREEK: &str = "ΓΔΘΛΞΠΣΥΦΨΩ";
const ACCENTS: &str = "ı\0`´ˇ˘¯˚¸ßæœøÆŒØ";
const CYRILLIC: &str = "АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя";

const LATIN: &str = "ĂĄĆČĎĚĘĞĹĽŁŃŇŊŐŔŘŚŠŞŤŢŰŮŸŹŽŻĲİđ§ăąćčďěęğĺľłńňŋőŕřśšşťţűůÿźžżĳ¡¿£\
    ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖŒØÙÚÛÜÝÞẞàáâãäåæçèéêëìíîïðñòóôõöœøùúûüýþß";
const CZECH: &str = "…†‡•£¶€\0™©®\0\0‰‹›\0\0\0\0\0ſ\0ƒÀ\0‚\0-˛«»\u{a0}Ą˘Ł¤ĽŚ§¨ŠŞŤŹ\u{ad}ŽŻ°ą˛ł´ľśˇ¸šşťź˝žż\
    ŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎÐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢ\0ŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüý„“";
const T2A: &str = "ҐҒЂЋҺҖҘЉЇҚҠҜӔҢҤЅӨҪЎҮҰҲЏҸҶЄӘЊЁ№¤§ґғђћһҗҙљїқҡҝӕңҥѕөҫўүұҳџҹҷєәњё„«»";
const T2B: &str =
    "\0Ғ\0ҔҺҖ\0ӠЉҚ\0Ӄ\0ҢҤӇӨ\0ЎҮ\0Ҳ\0ӋҶЊӘ\0Ё№¤§\0ғ\0ҕһҗ\0ӡљқ\0ӄ\0ңҥӈө\0ўү\0ҳ\0ӌҷњә\0ё„«»";
const T2C: &str =
    "ҦҴҬҔҺ\0ҎӠ\0Қ\0Ҟ\0Ң\0ӇӨҼҾҌ\0ҲЏҨҶ\0Ә\0Ё№¤§ҧҵҭҕһ\0ҏӡ\0қ\0ҟ\0ң\0ӈөҽҿҍ\0ҳџҩҷ\0ә\0ё„«»";
const SYMBOLS_80: &str = "˘ˇ˝\0†‡‖‰•℃$¢ƒ₡₩₦₲₱₤℞‽⸘₫™‱¶฿№\0℮◦℠⁅⁆¢£¤¥¦§¨©ª🄯¬℗®¯°±²³´µ¶·※¹º√¼½¾€";
const MATH_LETTERS: &str = "αβγδϵζηθικλμνξπρστυφχψωεϑϖϱςϕ↼↽⇀⇁\0\0▷◁\u{e030}\u{e031}\u{e032}\u{e033}\u{e034}\u{e035}\u{e036}\u{e037}\u{e038}\u{e039}.,</>⋆";
const MATH_SYMBOLS: &str = "−·×∗÷⋄±∓⊕⊖⊗⊘⊙○∘•≍≡⊆⊇≤≥≼≽∼≈⊂⊃≪≫≺≻←→↑↓↔↗↘≃⇐⇒⇑⇓⇔↖↙∝′∞∈∋△▽\0\0∀∃¬∅ℜℑ⊤⊥\
    ℵABCDEFGHIJKLMNOPQRSTUVWXYZ∪∩⊎∧∨⊢⊣⌊⌋⌈⌉{}⟨⟩|∥↕⇕\\≀√∐∇∫⊔⊓⊑⊒§†‡¶♣♦♥♠";

/// How a font's codes are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Encoding {
    /// Knuth's, for text (OT1).
    Text,
    /// The same for typewriter fonts.
    Typewriter,
    MathLetters,
    MathSymbols,
    /// Pieces of large signs, which stand for nothing alone.
    MathParts,
    /// T1.
    Latin,
    /// Czech and Slovak fonts: Knuth's, then ISO 8859-2.
    Czech,
    CzechTypewriter,
    /// TS1.
    Symbols,
    T2A,
    T2B,
    T2C,
    Unknown,
}

fn at(table: &str, index: usize) -> Option<char> {
    table.chars().nth(index).filter(|found| *found != '\0')
}

impl Encoding {
    pub(super) fn character(self, code: u8) -> Option<char> {
        let (code, index) = (char::from(code), usize::from(code));
        match self {
            Self::Text | Self::Czech => match index {
                0..=10 => at(GREEK, index),
                11..=15 => at("ﬀﬁﬂﬃﬄ", index - 11),
                16..=31 => at(ACCENTS, index - 16),
                0x22 => Some('”'),
                0x27 => Some('’'),
                0x3C => Some('¡'),
                0x3E => Some('¿'),
                0x5C => Some('“'),
                0x5E => Some('ˆ'),
                0x5F => Some('˙'),
                0x60 => Some('‘'),
                0x7B..=0x7F => at("–—˝˜¨", index - 0x7B),
                0x21..=0x7A => Some(code),
                0x80.. if self == Self::Czech => at(CZECH, index - 0x80),
                _ => None,
            },
            Self::Typewriter | Self::CzechTypewriter => match index {
                0..=10 => at(GREEK, index),
                11..=15 => at("↑↓'¡¿", index - 11),
                16..=31 => at(ACCENTS, index - 16),
                0x20 => Some('␣'),
                0x27 => Some('’'),
                0x60 => Some('‘'),
                0x7F => Some('¨'),
                0x21..=0x7E => Some(code),
                _ if self == Self::CzechTypewriter => at(CZECH, index - 0x80),
                _ => None,
            },
            Self::MathLetters => match index {
                0..=10 => at(GREEK, index),
                11..=0x3F => match at(MATH_LETTERS, index - 11)? {
                    // Old style digits.
                    digit @ '\u{e030}'..='\u{e039}' => char::from_u32(digit as u32 - 0xE000),
                    other => Some(other),
                },
                0x40 => Some('∂'),
                0x5B..=0x5F => at("♭♮♯⌣⌢", index - 0x5B),
                0x60 => Some('ℓ'),
                0x7B..=0x7F => at("ı\0℘\0\0", index - 0x7B),
                0x41..=0x7A => Some(code),
                _ => None,
            },
            Self::MathSymbols => at(MATH_SYMBOLS, index),
            Self::MathParts => None,
            Self::Symbols => match index {
                0..=12 => at(WIDE_LOW, index),
                0x18 => Some('←'),
                0x19 => Some('→'),
                0x24 => Some('$'),
                0x27 => Some('\''),
                0x2A => Some('∗'),
                0x2C => Some(','),
                0x2D => Some('⹀'),
                0x2E => Some('.'),
                0x2F => Some('⁄'),
                0x30..=0x39 => Some(code),
                0x4F => Some('◯'),
                0x57 => Some('Ω'),
                0x5E => Some('↑'),
                0x5F => Some('↓'),
                0x80..=0xBF => at(SYMBOLS_80, index - 0x80),
                0xD6 => Some('×'),
                0xF6 => Some('÷'),
                _ => None,
            },
            Self::Latin | Self::T2A | Self::T2B | Self::T2C => match index {
                0..=31 if self == Self::Latin => at(WIDE_LOW, index),
                0..=31 => at(CYRILLIC_LOW, index),
                0x20 => Some('␣'),
                0x27 => Some('’'),
                0x60 => Some('‘'),
                0x21..=0x7E => Some(code),
                0x7F => Some('-'),
                0x80.. if self == Self::Latin => at(LATIN, index - 0x80),
                0xC0.. => at(CYRILLIC, index - 0xC0),
                _ => at(
                    match self {
                        Self::T2A => T2A,
                        Self::T2B => T2B,
                        _ => T2C,
                    },
                    index - 0x80,
                ),
            },
            Self::Unknown => matches!(index, 0x21..=0x7E).then_some(code),
        }
    }
}

/// A character of JIS X 0208 by its two bytes, 0x21 to 0x7E each.
pub(super) fn japanese(code: u32) -> Option<char> {
    let row = (code >> 8).checked_sub(0x21)?;
    let cell = (code & 0xFF).checked_sub(0x21)?;
    if row >= 94 || cell >= 94 {
        return None;
    }
    let found = encoding_index_japanese::jis0208::forward((row * 94 + cell) as u16);
    char::from_u32(found).filter(|_| found != 0xFFFF)
}

/// The form a sign has in text set downward.
pub(super) fn upright(character: char) -> char {
    let across = "、。（）「」『』〔〕【】〈〉《》｛｝…‥ー—―～";
    let down = "︑︒︵︶﹁﹂﹃﹄︹︺︻︼︿﹀︽︾︷︸︙︰｜︱︱≀";
    let found = across.chars().position(|other| other == character);
    found
        .and_then(|index| down.chars().nth(index))
        .unwrap_or(character)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_line_up() {
        for (table, length) in [
            (WIDE_LOW, 32),
            (CYRILLIC_LOW, 32),
            (GREEK, 11),
            (ACCENTS, 16),
            (CYRILLIC, 64),
            (LATIN, 128),
            (CZECH, 128),
            (T2A, 64),
            (T2B, 64),
            (T2C, 64),
            (SYMBOLS_80, 64),
            (MATH_LETTERS, 53),
            (MATH_SYMBOLS, 128),
        ] {
            assert_eq!(table.chars().count(), length, "{table}");
        }
        assert_eq!(Encoding::Latin.character(0xFF), Some('ß'));
        assert_eq!(Encoding::Czech.character(0xF8), Some('ř'));
        assert_eq!(Encoding::T2A.character(0xBC), Some('ё'));
        assert_eq!(Encoding::MathLetters.character(0x31), Some('1'));
        assert_eq!(Encoding::MathSymbols.character(0x31), Some('∞'));
        assert_eq!(japanese(0x2422), Some('あ'));
        assert_eq!(japanese(0x7F7F), None);
        assert_eq!(upright('～'), '≀');
    }
}
