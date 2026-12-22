//! Reads HTML and XHTML as tags and text, whatever is wrong with it.

use super::charset;

/// Attributes longer than this are not style, names or addresses.
const MAX_ATTRIBUTE: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub(super) enum Token<'a> {
    Text(&'a str),
    Start {
        name: &'a str,
        attributes: &'a str,
        closed: bool,
    },
    End(&'a str),
    /// A comment, declaration or instruction.
    Nothing,
}

pub(super) struct Tokens<'a> {
    text: &'a str,
    pub at: usize,
    /// A quote was left open, so quotes no longer say where a tag ends.
    /// Looking to the end of the file for each would take forever.
    unquoted: bool,
}

impl<'a> Tokens<'a> {
    pub(super) fn new(text: &'a str, at: usize) -> Self {
        Self {
            text,
            at,
            unquoted: false,
        }
    }

    /// The end of a tag, past quoted attributes that may hold a `>`.
    fn tag_end(&mut self, text: &str) -> usize {
        if !self.unquoted {
            let mut quote = None;
            let mut after_equals = false;
            for (at, byte) in text.bytes().enumerate() {
                match quote {
                    Some(open) if byte == open => quote = None,
                    Some(_) => {}
                    None => match byte {
                        b'>' => return at,
                        b'"' | b'\'' if after_equals => quote = Some(byte),
                        _ => {}
                    },
                }
                if !byte.is_ascii_whitespace() {
                    after_equals = byte == b'=';
                }
            }
            self.unquoted = true;
        }
        text.find('>').unwrap_or(text.len())
    }
}

fn name_end(text: &str) -> usize {
    text.bytes()
        .position(|byte| byte.is_ascii_whitespace() || matches!(byte, b'>' | b'/' | b'<'))
        .unwrap_or(text.len())
}

pub(super) fn find_no_case(text: &str, needle: &str) -> Option<usize> {
    let (text, needle) = (text.as_bytes(), needle.as_bytes());
    let first = needle.first()?;
    let mut at = 0;
    loop {
        at += text
            .get(at..)?
            .iter()
            .position(|byte| byte.eq_ignore_ascii_case(first))?;
        if text
            .get(at..at + needle.len())?
            .eq_ignore_ascii_case(needle)
        {
            return Some(at);
        }
        at += 1;
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        let rest = self.text.get(self.at..)?;
        if rest.is_empty() {
            return None;
        }
        let Some(markup) = rest.strip_prefix('<') else {
            let end = rest.find('<').unwrap_or(rest.len());
            self.at += end;
            return Some(Token::Text(&rest[..end]));
        };
        if let Some(comment) = markup.strip_prefix("!--") {
            self.at += comment.find("-->").map_or(rest.len(), |end| end + 7);
            return Some(Token::Nothing);
        }
        if let Some(data) = markup.strip_prefix("![CDATA[") {
            let end = data.find("]]>").unwrap_or(data.len());
            self.at += (9 + end + 3).min(rest.len());
            return Some(Token::Text(&data[..end]));
        }
        let first = markup.bytes().next();
        if matches!(first, Some(b'!' | b'?')) {
            self.at += markup.find('>').map_or(rest.len(), |end| end + 2);
            return Some(Token::Nothing);
        }
        if let Some(end) = markup.strip_prefix('/')
            && end.starts_with(|c: char| c.is_ascii_alphabetic())
        {
            let length = end.find('>').unwrap_or(end.len());
            self.at += (length + 3).min(rest.len());
            return Some(Token::End(&end[..name_end(end).min(length)]));
        }
        if !first.is_some_and(|byte| byte.is_ascii_alphabetic()) {
            // A loose `<` in the text.
            self.at += 1;
            return Some(Token::Text(&rest[..1]));
        }
        let length = self.tag_end(markup);
        self.at += (length + 2).min(rest.len());
        let tag = &markup[..length];
        let (name, attributes) = tag.split_at(name_end(tag));
        let attributes = attributes.trim_end();
        Some(Token::Start {
            name,
            attributes: attributes.trim_end_matches('/'),
            closed: attributes.ends_with('/'),
        })
    }
}

/// The attributes of a tag, with lower case names and their values
/// decoded. The first of those repeated is kept.
pub(super) fn attributes(text: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut rest = text;
    while found.len() < 64 {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            break;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        let mut value = "";
        rest = after;
        if let Some(assigned) = after.trim_start().strip_prefix('=') {
            let assigned = assigned.trim_start();
            if let Some(quote @ ('"' | '\'')) = assigned.chars().next() {
                let inner = &assigned[1..];
                let end = inner.find(quote).unwrap_or(inner.len());
                value = &inner[..end];
                rest = inner.get(end + 1..).unwrap_or("");
            } else {
                let end = assigned.find(char::is_whitespace);
                let end = end.unwrap_or(assigned.len());
                (value, rest) = assigned.split_at(end);
            }
        }
        let name = name.to_ascii_lowercase();
        let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':');
        if name.is_empty()
            || !name.bytes().all(plain)
            || found.iter().any(|(other, _)| *other == name)
        {
            continue;
        }
        if value.len() <= MAX_ATTRIBUTE {
            found.push((name, decode(value)));
        } else if name == "src" {
            // Pictures written into the page are long.
            found.push((name, value.to_owned()));
        }
    }
    found
}

fn numbered(digits: &str) -> Option<char> {
    let number = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => digits.parse().ok()?,
    };
    // Old pages number the quotes and dashes of Windows as they are there.
    if let 128..=159 = number {
        return Some(charset::windows(number as u8));
    }
    char::from_u32(number).filter(|c| allowed(*c))
}

/// Whether XML may hold the character. The signs that join parts of a
/// formula are left out too: they show nothing, and few fonts know that.
fn allowed(c: char) -> bool {
    if matches!(c, '\u{2061}'..='\u{2064}') {
        return false;
    }
    !(c.is_control() && !matches!(c, '\t' | '\n' | '\r')) && !matches!(c, '\u{fffe}' | '\u{ffff}')
}

fn named(name: &str) -> Option<char> {
    const NAMES: &[(&str, char)] = &[
        ("amp", '&'),
        ("lt", '<'),
        ("gt", '>'),
        ("quot", '"'),
        ("apos", '\''),
        ("nbsp", '\u{a0}'),
        ("shy", '\u{ad}'),
        ("copy", '©'),
        ("reg", '®'),
        ("trade", '™'),
        ("ndash", '–'),
        ("mdash", '—'),
        ("lsquo", '‘'),
        ("rsquo", '’'),
        ("ldquo", '“'),
        ("rdquo", '”'),
        ("laquo", '«'),
        ("raquo", '»'),
        ("hellip", '…'),
        ("bull", '•'),
        ("middot", '·'),
        ("eacute", 'é'),
        ("egrave", 'è'),
        ("ecirc", 'ê'),
        ("agrave", 'à'),
        ("aacute", 'á'),
        ("acirc", 'â'),
        ("auml", 'ä'),
        ("ouml", 'ö'),
        ("uuml", 'ü'),
        ("Auml", 'Ä'),
        ("Ouml", 'Ö'),
        ("Uuml", 'Ü'),
        ("szlig", 'ß'),
        ("ccedil", 'ç'),
        ("ntilde", 'ñ'),
        ("oacute", 'ó'),
        ("ocirc", 'ô'),
        ("iacute", 'í'),
        ("icirc", 'î'),
        ("uacute", 'ú'),
        ("aring", 'å'),
        ("aelig", 'æ'),
        ("oslash", 'ø'),
        ("ensp", '\u{2002}'),
        ("emsp", '\u{2003}'),
        ("thinsp", '\u{2009}'),
        ("zwnj", '\u{200c}'),
        ("zwj", '\u{200d}'),
        ("ApplyFunction", '\u{2061}'),
        ("InvisibleTimes", '\u{2062}'),
        ("InvisibleComma", '\u{2063}'),
    ];
    NAMES
        .iter()
        .find(|(other, _)| *other == name)
        .map(|(_, c)| *c)
}

/// Splits a character reference off text that begins with `&`: what it
/// stands for, if anything, and its length.
fn reference(text: &str) -> Option<(Option<char>, usize)> {
    let end = 1 + text
        .bytes()
        .skip(1)
        .take(32)
        .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'#')
        .count();
    let name = &text[1..end];
    let ended = text.as_bytes().get(end) == Some(&b';');
    if let Some(digits) = name.strip_prefix('#').filter(|_| ended) {
        return Some((numbered(digits), end + 1));
    }
    // `&amp` without its end is common in old pages.
    named(name).map(|c| (Some(c), end + usize::from(ended)))
}

/// Text with its character references replaced.
pub(super) fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (character, length) = reference(rest).unwrap_or((Some('&'), 1));
        out.extend(character);
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
}

pub(super) fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if allowed(c) => out.push(c),
            _ => {}
        }
    }
}

/// Writes text of the file, leaving names only MuPDF knows to MuPDF.
pub(super) fn write_text(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        escape(&rest[..at], out);
        rest = &rest[at..];
        if let Some((character, length)) = reference(rest) {
            if let Some(c) = character {
                escape(c.encode_utf8(&mut [0; 4]), out);
            }
            rest = &rest[length..];
            continue;
        }
        let name = rest[1..]
            .bytes()
            .take(12)
            .take_while(u8::is_ascii_alphanumeric)
            .count();
        if name > 1 && rest.as_bytes().get(1 + name) == Some(&b';') {
            out.push_str(&rest[..name + 2]);
            rest = &rest[name + 2..];
        } else {
            out.push_str("&amp;");
            rest = &rest[1..];
        }
    }
    escape(rest, out);
}

/// Words with one space between them, for titles.
pub(super) fn tidy(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if out.len() + word.len() > 2000 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The words of some markup, without its tags.
pub(super) fn words(markup: &str) -> String {
    let mut out = String::new();
    for token in Tokens::new(markup, 0).take(4000) {
        match token {
            Token::Text(text) => out.push_str(&decode(text)),
            Token::Start { .. } => out.push(' '),
            _ => {}
        }
        if out.len() > 4000 {
            break;
        }
    }
    tidy(&out)
}
