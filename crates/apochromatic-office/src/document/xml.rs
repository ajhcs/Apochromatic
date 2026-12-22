//! A forward XML reader over text held in memory. A document body can be
//! tens of megabytes, so it is read as events and never built into a tree;
//! the reader's position can be saved and returned to, which is how a page is
//! made again from where it began.

use std::borrow::Cow;

/// An opening or empty tag: its name and the unparsed attributes.
#[derive(Debug, Clone, Copy)]
pub struct Tag<'a> {
    pub name: &'a str,
    attrs: &'a str,
}

impl<'a> Tag<'a> {
    /// The name without its prefix.
    pub fn local(&self) -> &'a str {
        local(self.name)
    }

    /// The value of an attribute. A key without a colon matches the name in
    /// any prefix; a key with one (`r:id`) must match as written.
    pub fn attr(&self, key: &str) -> Option<Cow<'a, str>> {
        let exact = key.contains(':');
        let mut rest = self.attrs;
        loop {
            rest = rest.trim_start();
            let equals = rest.find('=')?;
            let name = rest[..equals].trim_end();
            let after = rest[equals + 1..].trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let body = &after[1..];
            let end = body.find(quote)?;
            let hit = if exact {
                name == key
            } else {
                local(name) == key
            };
            if hit {
                return Some(unescape(&body[..end]));
            }
            rest = &body[end + 1..];
        }
    }

    /// The namespaces it declares, as they are written.
    pub fn declarations(&self) -> String {
        let mut out = String::new();
        let mut rest = self.attrs.trim();
        while let Some(equals) = rest.find('=') {
            let after = rest[equals + 1..].trim_start();
            let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                break;
            };
            let Some(end) = after[1..].find(quote) else {
                break;
            };
            let name = rest[..equals].trim();
            if name.starts_with("xmlns") {
                out.push_str(name);
                out.push('=');
                out.push_str(&after[..end + 2]);
                out.push(' ');
            }
            rest = after[end + 2..].trim_start();
        }
        out
    }

    /// An attribute as a number; hexadecimal colour values do not parse.
    pub fn num(&self, key: &str) -> Option<f32> {
        let value = self.attr(key)?;
        let number = value.trim().parse().ok().or_else(|| measured(&value))?;
        number.is_finite().then_some(number)
    }

    pub fn int(&self, key: &str) -> Option<i64> {
        let value = self.attr(key)?;
        let value = value.trim();
        value
            .parse::<i64>()
            .ok()
            .or_else(|| value.parse::<f64>().ok().map(|v| v as i64))
            .or_else(|| measured(value).map(|v| v.round() as i64))
    }

    /// An on/off attribute (`w:val`), true when absent or not false.
    pub fn on(&self, key: &str) -> bool {
        self.attr(key)
            .is_none_or(|value| !matches!(value.trim(), "0" | "false" | "off" | "none" | "False"))
    }
}

fn local(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    Start(Tag<'a>),
    Empty(Tag<'a>),
    End(&'a str),
    Text(&'a str),
    Eof,
}

pub struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { text, at: 0 }
    }

    /// Starts at a byte offset taken from [`Reader::position`] of a reader
    /// over the same text.
    pub fn from(text: &'a str, at: usize) -> Self {
        let at = at.min(text.len());
        Self { text, at }
    }

    pub fn position(&self) -> usize {
        self.at
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    pub fn next(&mut self) -> Event<'a> {
        loop {
            let bytes = self.text.as_bytes();
            let Some(&first) = bytes.get(self.at) else {
                return Event::Eof;
            };
            if first != b'<' {
                let end = self.text[self.at..]
                    .find('<')
                    .map_or(self.text.len(), |at| self.at + at);
                let text = &self.text[self.at..end];
                self.at = end;
                return Event::Text(text);
            }
            let rest = &self.text[self.at..];
            if rest.starts_with("<!--") {
                self.at = skip_past(self.text, self.at, "-->");
                continue;
            }
            if rest.starts_with("<![CDATA[") {
                let start = self.at + 9;
                let end = self.text[start..]
                    .find("]]>")
                    .map_or(self.text.len(), |at| start + at);
                self.at = (end + 3).min(self.text.len());
                return Event::Text(&self.text[start..end]);
            }
            if rest.starts_with("<?") {
                self.at = skip_past(self.text, self.at, "?>");
                continue;
            }
            if rest.starts_with("<!") {
                self.at = skip_past(self.text, self.at, ">");
                continue;
            }
            if let Some(closing) = rest.strip_prefix("</") {
                let end = closing.find('>').unwrap_or(closing.len());
                let name = closing[..end].trim();
                self.at = (self.at + 2 + end + 1).min(self.text.len());
                return Event::End(name);
            }
            return self.tag();
        }
    }

    fn tag(&mut self) -> Event<'a> {
        let start = self.at + 1;
        let bytes = self.text.as_bytes();
        let mut at = start;
        let mut quote = 0u8;
        while let Some(&byte) = bytes.get(at) {
            if quote != 0 {
                if byte == quote {
                    quote = 0;
                }
            } else if byte == b'"' || byte == b'\'' {
                quote = byte;
            } else if byte == b'>' {
                break;
            }
            at += 1;
        }
        let inner = &self.text[start..at.min(self.text.len())];
        self.at = (at + 1).min(self.text.len());
        let (inner, empty) = match inner.strip_suffix('/') {
            Some(trimmed) => (trimmed, true),
            None => (inner, false),
        };
        let split = inner
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(inner.len());
        let tag = Tag {
            name: &inner[..split],
            attrs: &inner[split..],
        };
        if empty || self.closes(tag) {
            Event::Empty(tag)
        } else {
            Event::Start(tag)
        }
    }

    /// Whether the end tag of `tag` follows at once, and if so passes it:
    /// some programs write every empty element so. Space between the two is
    /// only text where it can be the text of a run.
    fn closes(&mut self, tag: Tag<'_>) -> bool {
        let mut rest = &self.text[self.at..];
        if !matches!(tag.local(), "t" | "delText" | "instrText") {
            rest = rest.trim_ascii_start();
        }
        let after = rest
            .strip_prefix("</")
            .and_then(|rest| rest.strip_prefix(tag.name))
            .and_then(|rest| rest.trim_ascii_start().strip_prefix('>'));
        if let Some(after) = after {
            self.at = self.text.len() - after.len();
        }
        after.is_some()
    }

    /// Skips to just after the end of the element whose start tag was read.
    pub fn skip(&mut self) {
        let mut depth = 1usize;
        loop {
            match self.next() {
                Event::Start(_) => depth += 1,
                Event::End(_) => {
                    depth -= 1;
                    if depth == 0 {
                        return;
                    }
                }
                Event::Eof => return,
                _ => {}
            }
        }
    }
}

/// Whether elements in `text` stand inside each other deeper than `limit`.
pub fn deeper_than(text: &str, limit: usize) -> bool {
    let mut reader = Reader::new(text);
    let mut depth = 0usize;
    loop {
        match reader.next() {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Eof => return false,
            _ => {}
        }
        if depth > limit {
            return true;
        }
    }
}

fn skip_past(text: &str, from: usize, end: &str) -> usize {
    text[from..]
        .find(end)
        .map_or(text.len(), |at| from + at + end.len())
}

/// Replaces the five entities and character references.
pub fn unescape(raw: &str) -> Cow<'_, str> {
    if !raw.contains('&') {
        return Cow::Borrowed(raw);
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|end| *end <= 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let replaced = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name.strip_prefix('#').and_then(|number| {
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => number.parse().ok()?,
                };
                char::from_u32(code)
            }),
        };
        match replaced {
            Some(character) => {
                out.push(character);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// A length with its unit in twips, and a share in fiftieths of a percent:
/// files of the strict kind write `72pt` and `50%` for 1440 and 2500.
fn measured(value: &str) -> Option<f32> {
    let value = value.trim();
    let units = [
        ("pt", 20.0),
        ("in", 1440.0),
        ("cm", 1440.0 / 2.54),
        ("mm", 144.0 / 2.54),
        ("pc", 240.0),
        ("pi", 240.0),
        ("%", 50.0),
    ];
    let (number, twips) = units
        .iter()
        .find_map(|(unit, twips)| Some((value.strip_suffix(unit)?, twips)))?;
    Some(number.trim().parse::<f32>().ok()? * twips)
}

#[cfg(test)]
mod tests {
    #[test]
    fn lengths_may_have_units() {
        assert_eq!(super::measured("72pt"), Some(1440.0));
        assert_eq!(super::measured("50%"), Some(2500.0));
        assert_eq!(super::measured("a5"), None);
    }

    use super::*;

    #[test]
    fn reads_tags_attributes_and_text() {
        let mut reader = Reader::new(
            r#"<?xml version="1.0"?><w:p w:a='1' r:id="x&amp;y"><w:t>a &lt; b</w:t><w:br/></w:p>"#,
        );
        let Event::Start(tag) = reader.next() else {
            panic!("start")
        };
        assert_eq!(tag.local(), "p");
        assert_eq!(tag.attr("a").as_deref(), Some("1"));
        assert_eq!(tag.attr("r:id").as_deref(), Some("x&y"));
        assert!(tag.attr("id").is_some());
        assert!(matches!(reader.next(), Event::Start(_)));
        let Event::Text(text) = reader.next() else {
            panic!("text")
        };
        assert_eq!(unescape(text), "a < b");
        assert!(matches!(reader.next(), Event::End("w:t")));
        assert!(matches!(reader.next(), Event::Empty(_)));
        assert!(matches!(reader.next(), Event::End("w:p")));
        assert!(matches!(reader.next(), Event::Eof));
    }

    #[test]
    fn an_element_closed_at_once_is_an_empty_one() {
        let mut reader = Reader::new("<a x=\"1\"></a><b>\n </b><w:t> </w:t>");
        assert!(matches!(reader.next(), Event::Empty(tag) if tag.int("x") == Some(1)));
        assert!(matches!(reader.next(), Event::Empty(tag) if tag.name == "b"));
        assert!(matches!(reader.next(), Event::Start(tag) if tag.name == "w:t"));
        assert!(matches!(reader.next(), Event::Text(" ")));
    }

    #[test]
    fn a_greater_than_sign_inside_a_quoted_value_does_not_end_the_tag() {
        let mut reader = Reader::new(r#"<a b="x>y" c="2"/>"#);
        let Event::Empty(tag) = reader.next() else {
            panic!("empty")
        };
        assert_eq!(tag.attr("c").as_deref(), Some("2"));
    }

    #[test]
    fn truncated_input_ends_without_panicking() {
        for text in ["<a", "<a b=", "<a b=\"", "</", "<!--", "<![CDATA[x", "&#"] {
            let mut reader = Reader::new(text);
            for _ in 0..8 {
                reader.next();
            }
        }
        assert_eq!(unescape("&#x41;&#66;&bad;&"), "AB&bad;&");
    }

    #[test]
    fn skip_passes_a_whole_element_and_a_position_can_be_returned_to() {
        let text = "<a><b><c/></b>x</a><d/>";
        let mut reader = Reader::new(text);
        reader.next();
        let at = reader.position();
        reader.skip();
        assert!(matches!(reader.next(), Event::Empty(_)));
        let mut again = Reader::from(text, at);
        assert!(matches!(again.next(), Event::Start(_)));
    }
}
