//! Numbers of lists and pages.

/// The digits a number is written in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Numbering {
    #[default]
    Decimal,
    RomanUpper,
    RomanLower,
    LetterUpper,
    LetterLower,
}

impl Numbering {
    pub fn write(self, number: u32) -> String {
        match self {
            Self::Decimal => number.to_string(),
            Self::RomanUpper => roman(number),
            Self::RomanLower => roman(number).to_lowercase(),
            Self::LetterUpper => letters(number, b'A'),
            Self::LetterLower => letters(number, b'a'),
        }
    }
}

/// a, b, … z, aa, ab, …
fn letters(mut number: u32, first: u8) -> String {
    let mut out = Vec::new();
    while number > 0 {
        number -= 1;
        out.push(first + (number % 26) as u8);
        number /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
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
    let mut out = String::new();
    for (value, numeral) in NUMERALS {
        while left >= value {
            out.push_str(numeral);
            left -= value;
        }
    }
    out
}

/// What surrounds a list number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Around {
    #[default]
    Period,
    Both,
    Right,
    Nothing,
}

/// The numbers of the list a story is in, by level.
#[derive(Debug, Default)]
pub struct Counters([u32; 9]);

impl Counters {
    /// Whether nothing was counted at `level` yet.
    pub fn is_new(&self, level: usize) -> bool {
        self.0[level.min(8)] == 0
    }

    /// Counts an item at `level`. Deeper levels start over.
    pub fn next(&mut self, level: usize, start: Option<u32>) {
        let level = level.min(8);
        self.0[level] = start.unwrap_or_else(|| self.0[level].saturating_add(1));
        self.0[level + 1..].fill(0);
    }

    /// An item at `level` without a number.
    pub fn skip(&mut self, level: usize) {
        self.0[level.min(8) + 1..].fill(0);
    }

    pub fn clear(&mut self) {
        self.0 = [0; 9];
    }

    /// The label of the current item, with those above it when `tiered`.
    pub fn label(
        &self,
        level: usize,
        numbering: Numbering,
        around: Around,
        tiered: bool,
    ) -> String {
        let level = level.min(8);
        let mut text = String::new();
        if tiered {
            for above in &self.0[..level] {
                text.push_str(&numbering.write((*above).max(1)));
                text.push('.');
            }
        }
        text.push_str(&numbering.write(self.0[level]));
        match around {
            Around::Period => text.push('.'),
            Around::Right => text.push(')'),
            Around::Both => return format!("({text})"),
            Around::Nothing => {}
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_letters_and_numerals() {
        assert_eq!(Numbering::LetterLower.write(28), "ab");
        assert_eq!(Numbering::RomanUpper.write(1994), "MCMXCIV");
        assert_eq!(Numbering::RomanLower.write(0), "0");
    }

    #[test]
    fn deeper_levels_start_over() {
        let mut counters = Counters::default();
        for level in [0, 1, 1] {
            counters.next(level, None);
        }
        let plain = |counters: &Counters, level| {
            counters.label(level, Numbering::Decimal, Around::Period, true)
        };
        assert_eq!(plain(&counters, 1), "1.2.");
        counters.next(0, None);
        counters.next(1, None);
        assert_eq!(plain(&counters, 1), "2.1.");
        let label = counters.label(0, Numbering::Decimal, Around::Both, false);
        assert_eq!(label, "(2)");
    }
}
