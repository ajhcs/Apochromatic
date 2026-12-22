//! `numbering.xml` and the counters that turn a list paragraph into a label.
//! The counters are small and are saved at the start of every page, so a page
//! far into the document knows what number its list is at.

use std::collections::HashMap;

use super::props::{Align, PPr, RPr, parse_ppr, parse_rpr};
use super::theme::Theme;
use super::xml::{Event, Reader};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suffix {
    Tab,
    Space,
    Nothing,
}

#[derive(Debug, Clone)]
pub struct Level {
    pub start: u32,
    pub format: String,
    pub text: String,
    pub align: Align,
    pub suffix: Suffix,
    pub legal: bool,
    /// The level after which this one starts again; `None` for every higher
    /// level, `Some(0)` for never.
    pub restart: Option<u8>,
    pub ppr: PPr,
    pub rpr: RPr,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            start: 1,
            format: "decimal".into(),
            text: "%1.".into(),
            align: Align::Start,
            suffix: Suffix::Tab,
            legal: false,
            restart: None,
            ppr: PPr::default(),
            rpr: RPr::default(),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Abstract {
    levels: [Option<Level>; 9],
}

#[derive(Debug, Clone, Default)]
struct Num {
    abstract_id: i64,
    /// Levels this list starts again at a number of its own.
    starts: Vec<(u8, u32)>,
    levels: Vec<(u8, Level)>,
}

#[derive(Debug, Default)]
pub struct Numbering {
    abstracts: HashMap<i64, Abstract>,
    nums: HashMap<i64, Num>,
}

/// A paragraph's label and how it sits.
#[derive(Debug, Clone)]
pub struct Label {
    pub text: String,
    pub level: Level,
}

const MAX_LISTS: usize = 20_000;

impl Numbering {
    pub fn parse(text: &str, theme: &Theme) -> Self {
        let mut numbering = Numbering::default();
        let mut reader = Reader::new(text);
        loop {
            match reader.next() {
                Event::Start(tag) => match tag.local() {
                    "abstractNum" if numbering.abstracts.len() < MAX_LISTS => {
                        let id = tag.int("abstractNumId").unwrap_or(-1);
                        let found = Self::parse_abstract(&mut reader, theme);
                        numbering.abstracts.insert(id, found);
                    }
                    "num" if numbering.nums.len() < MAX_LISTS => {
                        let id = tag.int("numId").unwrap_or(-1);
                        let found = Self::parse_num(&mut reader, theme);
                        numbering.nums.insert(id, found);
                    }
                    _ => {}
                },
                Event::Eof => return numbering,
                _ => {}
            }
        }
    }

    fn parse_level(
        reader: &mut Reader<'_>,
        tag: &super::xml::Tag<'_>,
        theme: &Theme,
    ) -> (u8, Level) {
        let index = tag
            .int("ilvl")
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(0)
            .min(8);
        let mut level = Level::default();
        loop {
            let (inner, start) = match reader.next() {
                Event::Start(inner) => (inner, true),
                Event::Empty(inner) => (inner, false),
                Event::End(_) | Event::Eof => return (index, level),
                Event::Text(_) => continue,
            };
            match inner.local() {
                "start" => {
                    level.start = inner
                        .int("val")
                        .and_then(|v| u32::try_from(v).ok())
                        .unwrap_or(1)
                }
                "numFmt" => {
                    level.format = inner
                        .attr("val")
                        .map(|v| v.into_owned())
                        .unwrap_or_default()
                }
                "lvlText" => {
                    level.text = inner
                        .attr("val")
                        .map(|v| v.into_owned())
                        .unwrap_or_default()
                }
                "lvlJc" => {
                    level.align = match inner.attr("val").as_deref() {
                        Some("right" | "end") => Align::End,
                        Some("center") => Align::Center,
                        _ => Align::Start,
                    }
                }
                "suff" => {
                    level.suffix = match inner.attr("val").as_deref() {
                        Some("space") => Suffix::Space,
                        Some("nothing") => Suffix::Nothing,
                        _ => Suffix::Tab,
                    }
                }
                "isLgl" => level.legal = inner.on("val"),
                "lvlRestart" => {
                    level.restart = inner.int("val").and_then(|v| u8::try_from(v).ok());
                }
                "pPr" if start => level.ppr = parse_ppr(reader, theme).0,
                "rPr" if start => level.rpr = parse_rpr(reader, theme),
                _ => {
                    if start {
                        reader.skip();
                    }
                }
            }
        }
    }

    fn parse_abstract(reader: &mut Reader<'_>, theme: &Theme) -> Abstract {
        let mut found = Abstract::default();
        loop {
            match reader.next() {
                Event::Start(tag) if tag.local() == "lvl" => {
                    let (index, level) = Self::parse_level(reader, &tag, theme);
                    found.levels[usize::from(index)] = Some(level);
                }
                Event::Start(_) => {}
                Event::End(name) if name.ends_with("abstractNum") => return found,
                Event::Eof => return found,
                _ => {}
            }
        }
    }

    fn parse_num(reader: &mut Reader<'_>, theme: &Theme) -> Num {
        let mut found = Num::default();
        let mut current = 0u8;
        loop {
            match reader.next() {
                Event::Empty(tag) | Event::Start(tag) => match tag.local() {
                    "abstractNumId" => found.abstract_id = tag.int("val").unwrap_or(-1),
                    "lvlOverride" => {
                        current = tag
                            .int("ilvl")
                            .and_then(|v| u8::try_from(v).ok())
                            .unwrap_or(0)
                            .min(8);
                    }
                    "startOverride" => {
                        if let Some(start) = tag.int("val").and_then(|v| u32::try_from(v).ok()) {
                            found.starts.push((current, start));
                        }
                    }
                    "lvl" => {
                        let (index, level) = Self::parse_level(reader, &tag, theme);
                        found.levels.push((index, level));
                    }
                    _ => {}
                },
                Event::End(name) if name.ends_with(":num") || name == "num" => return found,
                Event::Eof => return found,
                _ => {}
            }
        }
    }

    /// The level of list `id`, with the list's own overrides.
    pub fn level(&self, id: i64, level: u8) -> Option<Level> {
        let num = self.nums.get(&id)?;
        let mut found = num
            .levels
            .iter()
            .find(|(index, _)| *index == level)
            .map(|(_, level)| level.clone())
            .or_else(|| {
                self.abstracts
                    .get(&num.abstract_id)?
                    .levels
                    .get(usize::from(level))?
                    .clone()
            })?;
        if let Some((_, start)) = num.starts.iter().find(|(index, _)| *index == level) {
            found.start = *start;
        }
        Some(found)
    }

    /// Lists that count on from each other share the counters of their
    /// abstract definition, unless one states a start of its own.
    fn counter_key(&self, id: i64) -> i64 {
        match self.nums.get(&id) {
            Some(num) if num.starts.is_empty() && num.levels.is_empty() => {
                -1 - num.abstract_id.max(0)
            }
            _ => id,
        }
    }
}

/// How far each list has counted, at one place in the document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Counters {
    lists: Vec<(i64, [u32; 9])>,
}

impl Counters {
    /// Counts one more paragraph of list `id` at `level`, and gives its label.
    pub fn next(&mut self, numbering: &Numbering, id: i64, level: u8) -> Option<Label> {
        let own = numbering.level(id, level)?;
        let key = numbering.counter_key(id);
        let position = match self.lists.iter().position(|(k, _)| *k == key) {
            Some(position) => position,
            None => {
                if self.lists.len() > 4096 {
                    self.lists.clear();
                }
                self.lists.push((key, [0; 9]));
                self.lists.len() - 1
            }
        };
        let slot = usize::from(level);
        let values = &mut self.lists[position].1;
        values[slot] = if values[slot] == 0 {
            own.start
        } else {
            values[slot].saturating_add(1)
        };
        for (deeper, value) in values.iter_mut().enumerate().skip(slot + 1) {
            let restarts = match numbering.level(id, deeper as u8).and_then(|l| l.restart) {
                None => true,
                Some(0) => false,
                Some(after) => slot < usize::from(after),
            };
            if restarts {
                *value = 0;
            }
        }
        let values = *values;
        let text = expand(numbering, id, &own, &values);
        Some(Label { text, level: own })
    }
}

fn expand(numbering: &Numbering, id: i64, own: &Level, values: &[u32; 9]) -> String {
    let mut out = String::new();
    let mut rest = own.text.as_str();
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let digit = after.chars().next().and_then(|c| c.to_digit(10));
        match digit {
            Some(n) if (1..=9).contains(&n) => {
                let index = (n - 1) as usize;
                let level = numbering.level(id, index as u8);
                let start = level.as_ref().map_or(1, |l| l.start);
                let count = if values[index] == 0 {
                    start
                } else {
                    values[index]
                };
                let format = match &level {
                    Some(l) if own.legal => {
                        let _ = l;
                        "decimal"
                    }
                    Some(l) => l.format.as_str(),
                    None => "decimal",
                };
                out.push_str(&number_text(format, count));
                rest = &after[1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The label for a number in one of Word's formats.
pub fn number_text(format: &str, number: u32) -> String {
    match format {
        "decimal" | "" => number.to_string(),
        "decimalZero" => format!("{number:02}"),
        "upperLetter" => letters(number, b'A'),
        "lowerLetter" => letters(number, b'a'),
        "upperRoman" => roman(number),
        "lowerRoman" => roman(number).to_lowercase(),
        "ordinal" => {
            let suffix = match (number % 100, number % 10) {
                (11..=13, _) => "th",
                (_, 1) => "st",
                (_, 2) => "nd",
                (_, 3) => "rd",
                _ => "th",
            };
            format!("{number}{suffix}")
        }
        "decimalEnclosedCircle" => char::from_u32(0x2460 + number.saturating_sub(1))
            .filter(|_| (1..=20).contains(&number))
            .map_or_else(|| number.to_string(), String::from),
        "none" | "bullet" => String::new(),
        "japaneseCounting"
        | "chineseCounting"
        | "chineseCountingThousand"
        | "ideographDigital"
        | "taiwaneseCounting"
        | "ideographTraditional"
        | "koreanCounting" => cjk(number),
        "ideographEnclosedCircle" => number.to_string(),
        "hiragana" => kana(number, 'あ', HIRAGANA),
        "katakana" => kana(number, 'ア', KATAKANA),
        _ => number.to_string(),
    }
}

const HIRAGANA: &str =
    "あいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわをん";
const KATAKANA: &str =
    "アイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワヲン";

fn kana(number: u32, fallback: char, table: &str) -> String {
    let chars: Vec<char> = table.chars().collect();
    let index = (number.max(1) - 1) as usize % chars.len().max(1);
    chars.get(index).copied().unwrap_or(fallback).to_string()
}

fn letters(number: u32, base: u8) -> String {
    if number == 0 {
        return String::new();
    }
    // A, B, ... Z, AA, BB, ... as Word repeats the letter.
    let index = (number - 1) % 26;
    let repeat = (number - 1) / 26 + 1;
    let letter = char::from(base + index as u8);
    std::iter::repeat_n(letter, repeat.min(12) as usize).collect()
}

fn roman(mut number: u32) -> String {
    if number == 0 || number >= 4000 {
        return number.to_string();
    }
    const TABLE: [(u32, &str); 13] = [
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
    let mut out = String::new();
    for (value, text) in TABLE {
        while number >= value {
            out.push_str(text);
            number -= value;
        }
    }
    out
}

fn cjk(number: u32) -> String {
    const DIGITS: [char; 10] = ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    if number == 0 {
        return "〇".into();
    }
    if number >= 10_000 {
        return number.to_string();
    }
    let mut out = String::new();
    let parts = [
        (number / 1000, '千'),
        (number / 100 % 10, '百'),
        (number / 10 % 10, '十'),
    ];
    for (digit, unit) in parts {
        match digit {
            0 => {}
            1 => out.push(unit),
            n => {
                out.push(DIGITS[n as usize]);
                out.push(unit);
            }
        }
    }
    match number % 10 {
        0 => {}
        n => out.push(DIGITS[n as usize]),
    }
    out
}

/// A bullet written in a symbol font's private range, as the character a
/// normal font has.
pub fn bullet_char(font: Option<&str>, text: &str) -> String {
    let mut chars = text.chars();
    let (Some(first), None) = (chars.next(), chars.next()) else {
        return text.to_string();
    };
    let code = u32::from(first);
    if !(0xF000..=0xF0FF).contains(&code) {
        return text.to_string();
    }
    let font = font.unwrap_or("").to_lowercase();
    let low = code & 0xFF;
    let mapped = if font.contains("wingdings") && !font.contains("2") && !font.contains("3") {
        match low {
            0xA7 => '▪',
            0xA8 => '◻',
            0x6C => '●',
            0x6E => '■',
            0x71 => '❑',
            0x76 => '❖',
            0xD8 => '➢',
            0xFC => '✓',
            0xFB => '✗',
            0x9F => '•',
            _ => '•',
        }
    } else if font.contains("symbol") {
        match low {
            0xB7 => '•',
            0xA7 => '▪',
            0xD8 => '⇒',
            0xE0 => '◊',
            0xA8 => '♦',
            _ => '•',
        }
    } else {
        return text.to_string();
    };
    mapped.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<w:numbering>
<w:abstractNum w:abstractNumId="0">
<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
<w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1.%2)"/></w:lvl>
</w:abstractNum>
<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
<w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num>
</w:numbering>"#;

    #[test]
    fn counts_levels_and_restarts_the_ones_below() {
        let numbering = Numbering::parse(XML, &Theme::default());
        let mut counters = Counters::default();
        let mut label = |level| counters.next(&numbering, 1, level).unwrap().text;
        assert_eq!(label(0), "1.");
        assert_eq!(label(1), "1.a)");
        assert_eq!(label(1), "1.b)");
        assert_eq!(label(0), "2.");
        assert_eq!(label(1), "2.a)");
    }

    #[test]
    fn a_list_with_a_start_override_counts_apart_from_its_sibling() {
        let numbering = Numbering::parse(XML, &Theme::default());
        let mut counters = Counters::default();
        assert_eq!(counters.next(&numbering, 1, 0).unwrap().text, "1.");
        assert_eq!(counters.next(&numbering, 2, 0).unwrap().text, "5.");
        assert_eq!(counters.next(&numbering, 1, 0).unwrap().text, "2.");
    }

    #[test]
    fn formats() {
        assert_eq!(number_text("upperRoman", 1994), "MCMXCIV");
        assert_eq!(number_text("lowerLetter", 27), "aa");
        assert_eq!(number_text("japaneseCounting", 12), "十二");
        assert_eq!(number_text("ordinal", 12), "12th");
    }
}
