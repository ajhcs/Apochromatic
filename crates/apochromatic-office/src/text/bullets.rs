//! Numbered bullets and the symbol fonts bullets are written in.

/// The label of item `number` in a numbering scheme such as `arabicPeriod`
/// or `romanUcParenR`.
pub fn number_text(scheme: &str, number: u32) -> String {
    let (base, before, after) = match scheme {
        s if s.ends_with("ParenBoth") => (&s[..s.len() - 9], "(", ")"),
        s if s.ends_with("ParenR") => (&s[..s.len() - 6], "", ")"),
        s if s.ends_with("Period") => (&s[..s.len() - 6], "", "."),
        s if s.ends_with("Plain") => (&s[..s.len() - 5], "", ""),
        s => (s, "", "."),
    };
    let digits = match base {
        "alphaLc" => letters(number, b'a'),
        "alphaUc" => letters(number, b'A'),
        "romanLc" => roman(number).to_lowercase(),
        "romanUc" => roman(number),
        _ => number.to_string(),
    };
    format!("{before}{digits}{after}")
}

/// a, b, … z, aa, bb, … as PowerPoint repeats the letter.
fn letters(number: u32, first: u8) -> String {
    let number = number.max(1) - 1;
    let letter = char::from(first + (number % 26) as u8);
    std::iter::repeat_n(letter, (number / 26 + 1).min(20) as usize).collect()
}

fn roman(number: u32) -> String {
    const NUMERALS: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    if number == 0 || number >= 4000 {
        return number.to_string();
    }
    let mut left = number;
    let mut text = String::new();
    for (value, numeral) in NUMERALS {
        while left >= value {
            text.push_str(numeral);
            left -= value;
        }
    }
    text
}

/// Whether a font keeps its characters in the private use area, so bullets
/// written in it need a Unicode stand-in when the font is not installed.
pub fn is_symbol_font(font: &str) -> bool {
    let font = font.to_ascii_lowercase();
    font.starts_with("wingdings") || font == "symbol" || font == "webdings"
}

/// The Unicode character that looks like `character` in a symbol font, for
/// the bullets people actually use.
pub fn symbol_to_unicode(font: &str, character: char) -> Option<char> {
    let font = font.to_ascii_lowercase();
    let code = match u32::from(character) {
        code @ 0xF000..=0xF0FF => code - 0xF000,
        code => code,
    };
    if font == "symbol" {
        return match code {
            0xB7 => Some('\u{2022}'),
            0xA7 => Some('\u{2663}'),
            0xA8 => Some('\u{2666}'),
            0xAE => Some('\u{2192}'),
            0x2D => Some('\u{2013}'),
            _ => None,
        };
    }
    if font != "wingdings" {
        return None;
    }
    Some(match code {
        0xA7 | 0x70 => '\u{25AA}',
        0xD8 => '\u{27A2}',
        0xFC => '\u{2713}',
        0xFB => '\u{2717}',
        0xFE => '\u{2611}',
        0x76 => '\u{2756}',
        0x71 => '\u{2751}',
        0xB7 | 0x9F => '\u{2022}',
        0x6E => '\u{25A0}',
        0x6C | 0x6D => '\u{25CF}',
        0x6F | 0xA8 => '\u{25A1}',
        0xE0 | 0xE8 => '\u{2192}',
        0x75 | 0x77 => '\u{25C6}',
        0xA1 => '\u{25CB}',
        0xA4 => '\u{25C9}',
        0xDC => '\u{2794}',
        0x4A => '\u{263A}',
        0x4C => '\u{2639}',
        _ => return None,
    })
}

#[derive(Debug, Clone)]
struct Count {
    scheme: String,
    start: u32,
    value: u32,
}

/// Where each level's numbering stands. Numbers continue across deeper
/// levels and start again after a paragraph that is not numbered.
#[derive(Debug, Default)]
pub struct Counters {
    levels: [Option<Count>; 9],
}

impl Counters {
    /// A paragraph at `level` begins: deeper levels start over.
    pub fn enter(&mut self, level: usize) {
        for deeper in self.levels.iter_mut().skip(level.min(8) + 1) {
            *deeper = None;
        }
    }

    /// A paragraph at `level` is not numbered.
    pub fn interrupt(&mut self, level: usize) {
        if let Some(count) = self.levels.get_mut(level) {
            *count = None;
        }
    }

    /// The number of a paragraph at `level` numbered in `scheme`.
    pub fn next(&mut self, level: usize, scheme: &str, start: u32) -> u32 {
        let Some(slot) = self.levels.get_mut(level) else {
            return start;
        };
        let value = match slot {
            Some(count) if count.scheme == scheme && count.start == start => {
                count.value.saturating_add(1)
            }
            _ => start,
        };
        *slot = Some(Count {
            scheme: scheme.to_string(),
            start,
            value,
        });
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemes_have_their_punctuation() {
        assert_eq!(number_text("arabicPeriod", 3), "3.");
        assert_eq!(number_text("arabicParenR", 3), "3)");
        assert_eq!(number_text("arabicParenBoth", 3), "(3)");
        assert_eq!(number_text("arabicPlain", 3), "3");
        assert_eq!(number_text("alphaLcPeriod", 28), "bb.");
        assert_eq!(number_text("alphaUcParenR", 1), "A)");
        assert_eq!(number_text("romanLcPeriod", 14), "xiv.");
        assert_eq!(number_text("romanUcPeriod", 1994), "MCMXCIV.");
        assert_eq!(number_text("romanUcPeriod", 5000), "5000.");
    }

    #[test]
    fn common_wingdings_bullets_map_to_unicode() {
        assert_eq!(symbol_to_unicode("Wingdings", '§'), Some('▪'));
        assert_eq!(symbol_to_unicode("Wingdings", 'Ø'), Some('➢'));
        assert_eq!(symbol_to_unicode("Wingdings", 'ü'), Some('✓'));
        assert_eq!(symbol_to_unicode("Wingdings", '\u{F0A7}'), Some('▪'));
        assert_eq!(symbol_to_unicode("Symbol", '·'), Some('•'));
        assert_eq!(symbol_to_unicode("Arial", '§'), None);
    }

    #[test]
    fn numbering_continues_across_deeper_levels_and_restarts() {
        let mut counters = Counters::default();
        let mut number = |level: usize, scheme: &str| {
            counters.enter(level);
            counters.next(level, scheme, 1)
        };
        assert_eq!(number(0, "arabicPeriod"), 1);
        assert_eq!(number(1, "alphaLcPeriod"), 1);
        assert_eq!(number(1, "alphaLcPeriod"), 2);
        assert_eq!(number(0, "arabicPeriod"), 2);
        assert_eq!(number(1, "alphaLcPeriod"), 1);
        assert_eq!(number(0, "arabicPeriod"), 3);
    }

    #[test]
    fn a_plain_paragraph_or_a_new_start_restarts_numbering() {
        let mut counters = Counters::default();
        assert_eq!(counters.next(0, "arabicPeriod", 1), 1);
        assert_eq!(counters.next(0, "arabicPeriod", 1), 2);
        counters.interrupt(0);
        assert_eq!(counters.next(0, "arabicPeriod", 1), 1);
        assert_eq!(counters.next(0, "arabicPeriod", 5), 5);
        assert_eq!(counters.next(0, "arabicPeriod", 5), 6);
    }
}
