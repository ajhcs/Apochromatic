//! Just enough XML for spreadsheet parts, read as bytes without a tree.
//! Names are compared without their namespace prefix, so `x:row` is `row`.

use memchr::{memchr, memchr3, memmem};

pub(crate) fn local(name: &[u8]) -> &[u8] {
    match memchr(b':', name) {
        Some(at) => name.get(at + 1..).unwrap_or_default(),
        None => name,
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Tag<'a> {
    /// Without the prefix.
    pub name: &'a [u8],
    pub close: bool,
    pub empty: bool,
    /// Everything between the name and the `>`.
    pub attrs: &'a [u8],
    /// Where the tag starts, at its `<`.
    pub start: usize,
    /// One past its `>`.
    pub end: usize,
}

pub(crate) enum Next<'a> {
    Tag(Tag<'a>),
    /// A tag begins at this offset but the buffer ends inside it.
    Incomplete(usize),
    End,
}

/// The offset of the `>` that ends the tag whose `<` is at `from`, skipping
/// quoted values, which may hold a `>`.
pub(crate) fn tag_end(buf: &[u8], from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        let found = at + memchr3(b'>', b'"', b'\'', buf.get(at..)?)?;
        match buf.get(found)? {
            b'>' => return Some(found),
            quote => {
                let close = memchr(*quote, buf.get(found + 1..)?)?;
                at = found + 1 + close + 1;
            }
        }
    }
}

/// The next element tag at or after `from`, skipping text, comments,
/// declarations and CDATA.
pub(crate) fn next_tag(buf: &[u8], from: usize) -> Next<'_> {
    let mut at = from;
    loop {
        let Some(found) = buf.get(at..).and_then(|rest| memchr(b'<', rest)) else {
            return Next::End;
        };
        let start = at + found;
        let rest = buf.get(start + 1..).unwrap_or_default();
        let skip = |needle: &[u8], from: usize| {
            buf.get(from..)
                .and_then(|tail| memmem::find(tail, needle))
                .map(|hit| from + hit + needle.len())
        };
        let next = match rest.first() {
            None => return Next::Incomplete(start),
            Some(b'?') => skip(b"?>", start + 2),
            Some(b'!') if rest.starts_with(b"!--") => skip(b"-->", start + 4),
            Some(b'!') if rest.starts_with(b"![CDATA[") => skip(b"]]>", start + 9),
            Some(b'!') => tag_end(buf, start).map(|end| end + 1),
            Some(_) => {
                let Some(end) = tag_end(buf, start) else {
                    return Next::Incomplete(start);
                };
                return Next::Tag(make_tag(buf, start, end));
            }
        };
        match next {
            Some(after) => at = after,
            None => return Next::Incomplete(start),
        }
    }
}

fn make_tag(buf: &[u8], start: usize, end: usize) -> Tag<'_> {
    let inner = buf.get(start + 1..end).unwrap_or_default();
    let (close, inner) = match inner.split_first() {
        Some((b'/', rest)) => (true, rest),
        _ => (false, inner),
    };
    let (empty, inner) = match inner.split_last() {
        Some((b'/', rest)) => (true, rest),
        _ => (false, inner),
    };
    let name_len = inner
        .iter()
        .position(|byte| byte.is_ascii_whitespace())
        .unwrap_or(inner.len());
    let (name, attrs) = inner.split_at(name_len);
    Tag {
        name: local(name),
        close,
        empty,
        attrs,
        start,
        end: end + 1,
    }
}

/// The value of attribute `key`, written with its prefix if it has one.
pub(crate) fn attr<'a>(attrs: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    attributes(attrs)
        .find(|(name, _)| *name == key)
        .map(|(_, value)| value)
}

/// Like `attr`, ignoring any prefix, for `r:id` and the like.
pub(crate) fn attr_local<'a>(attrs: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    attributes(attrs)
        .find(|(name, _)| local(name) == key)
        .map(|(_, value)| value)
}

pub(crate) fn attributes(attrs: &[u8]) -> Attributes<'_> {
    Attributes { rest: attrs }
}

pub(crate) struct Attributes<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Attributes<'a> {
    type Item = (&'a [u8], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.rest.trim_ascii_start();
        let eq = memchr(b'=', rest)?;
        let name = rest.get(..eq)?.trim_ascii_end();
        let after = rest.get(eq + 1..)?.trim_ascii_start();
        let quote = *after.first()?;
        if quote != b'"' && quote != b'\'' {
            self.rest = &[];
            return None;
        }
        let body = after.get(1..)?;
        let close = memchr(quote, body)?;
        self.rest = body.get(close + 1..).unwrap_or_default();
        Some((name, body.get(..close)?))
    }
}

pub(crate) fn parse_u64(bytes: &[u8]) -> Option<u64> {
    let bytes = bytes.trim_ascii();
    if bytes.is_empty() || bytes.len() > 19 {
        return None;
    }
    let mut value = 0u64;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u64::from(byte - b'0');
    }
    Some(value)
}

pub(crate) fn parse_u32(bytes: &[u8]) -> Option<u32> {
    parse_u64(bytes).and_then(|value| u32::try_from(value).ok())
}

const POWERS: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

/// A number as spreadsheets write it. Short plain numbers, nearly all of
/// them, take a path that is exact without going through the general parser.
pub(crate) fn parse_f64(bytes: &[u8]) -> Option<f64> {
    let bytes = bytes.trim_ascii();
    let (negative, digits) = match bytes.split_first()? {
        (b'-', rest) => (true, rest),
        (b'+', rest) => (false, rest),
        _ => (false, bytes),
    };
    let mut mantissa = 0u64;
    let mut count = 0usize;
    let mut scale = 0i32;
    let mut seen_dot = false;
    let mut at = 0usize;
    let mut plain = true;
    while let Some(&byte) = digits.get(at) {
        match byte {
            b'0'..=b'9' => {
                if mantissa < (1 << 53) / 10 {
                    mantissa = mantissa * 10 + u64::from(byte - b'0');
                    if seen_dot {
                        scale += 1;
                    }
                } else {
                    plain = false;
                }
                count += 1;
            }
            b'.' if !seen_dot => seen_dot = true,
            _ => break,
        }
        at += 1;
    }
    if count == 0 {
        return None;
    }
    let mut exponent = 0i32;
    if let Some(&(b'e' | b'E')) = digits.get(at) {
        let tail = digits.get(at + 1..)?;
        let (sign, tail) = match tail.split_first()? {
            (b'-', rest) => (-1, rest),
            (b'+', rest) => (1, rest),
            _ => (1, tail),
        };
        if tail.is_empty() || tail.len() > 4 || !tail.iter().all(u8::is_ascii_digit) {
            return None;
        }
        exponent = sign * i32::try_from(parse_u64(tail)?).ok()?;
        at = digits.len();
    }
    if at != digits.len() {
        return None;
    }
    let net = exponent - scale;
    if plain && (-22..=22).contains(&net) {
        let value = mantissa as f64;
        let value = if net < 0 {
            value / POWERS[net.unsigned_abs() as usize]
        } else {
            value * POWERS[net as usize]
        };
        return Some(if negative { -value } else { value });
    }
    let value: f64 = std::str::from_utf8(bytes).ok()?.parse().ok()?;
    value.is_finite().then_some(value)
}

/// Appends the text of an element: entities decoded, `_xHHHH_` escapes
/// decoded, line ends made `\n`, other control characters dropped.
pub(crate) fn unescape_into(raw: &[u8], out: &mut String) {
    let clean = !raw.iter().any(|&byte| {
        byte == b'&'
            || byte == b'_'
            || byte == b'\r'
            || (byte < 0x20 && byte != b'\n' && byte != b'\t')
    });
    if clean {
        push_lossy(raw, out);
        return;
    }
    let mut at = 0usize;
    while at < raw.len() {
        let rest = &raw[at..];
        let Some(stop) = rest.iter().position(|&byte| {
            byte == b'&'
                || byte == b'_'
                || byte == b'\r'
                || (byte < 0x20 && byte != b'\n' && byte != b'\t')
        }) else {
            push_lossy(rest, out);
            return;
        };
        push_lossy(&rest[..stop], out);
        at += stop;
        let rest = &raw[at..];
        match rest[0] {
            b'&' => match rest
                .iter()
                .position(|&byte| byte == b';')
                .filter(|&end| end <= 10)
            {
                Some(end) => {
                    if let Some(decoded) = entity(&rest[1..end]) {
                        out.push(decoded);
                    } else {
                        push_lossy(&rest[..=end], out);
                    }
                    at += end + 1;
                }
                None => {
                    out.push('&');
                    at += 1;
                }
            },
            b'_' => {
                if let Some(code) = escape_code(rest) {
                    if let Some(decoded) =
                        char::from_u32(code).filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
                    {
                        out.push(decoded);
                    }
                    at += 7;
                } else {
                    out.push('_');
                    at += 1;
                }
            }
            b'\r' => {
                out.push('\n');
                at += if rest.get(1) == Some(&b'\n') { 2 } else { 1 };
            }
            _ => at += 1,
        }
    }
}

fn push_lossy(bytes: &[u8], out: &mut String) {
    match std::str::from_utf8(bytes) {
        Ok(text) => out.push_str(text),
        Err(_) => out.push_str(&String::from_utf8_lossy(bytes)),
    }
}

/// `_x0041_` is 7 bytes; `_x005F_` stands for a literal underscore.
fn escape_code(rest: &[u8]) -> Option<u32> {
    let body = rest.get(..7)?;
    if body[1] != b'x' || body[6] != b'_' {
        return None;
    }
    let mut code = 0u32;
    for &byte in &body[2..6] {
        code = code * 16 + char::from(byte).to_digit(16)?;
    }
    Some(code)
}

fn entity(name: &[u8]) -> Option<char> {
    match name {
        b"amp" => Some('&'),
        b"lt" => Some('<'),
        b"gt" => Some('>'),
        b"quot" => Some('"'),
        b"apos" => Some('\''),
        [b'#', b'x' | b'X', hex @ ..] if !hex.is_empty() && hex.len() <= 6 => {
            let mut code = 0u32;
            for &byte in hex {
                code = code * 16 + char::from(byte).to_digit(16)?;
            }
            char::from_u32(code).filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        }
        [b'#', dec @ ..] if !dec.is_empty() && dec.len() <= 7 => {
            let code = u32::try_from(parse_u64(dec)?).ok()?;
            char::from_u32(code).filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(raw: &str) -> String {
        let mut out = String::new();
        unescape_into(raw.as_bytes(), &mut out);
        out
    }

    #[test]
    fn text_is_decoded() {
        assert_eq!(text("a &amp; b &lt;c&gt; &#65;&#x42;"), "a & b <c> AB");
        assert_eq!(text("x_x000D__x000A_y_x005F_x0041_"), "x\ny_x0041_");
        assert_eq!(text("one\r\ntwo\rthree"), "one\ntwo\nthree");
        assert_eq!(text("snake_case & more; a&b"), "snake_case & more; a&b");
        assert_eq!(text("日本語_x65E5_"), "日本語日");
    }

    #[test]
    fn tags_and_attributes() {
        let xml = br#"<?xml version="1.0"?><!-- c --><x:row r="5" t='a>b' /><v>1</v></x:row>"#;
        let Next::Tag(row) = next_tag(xml, 0) else {
            panic!()
        };
        assert_eq!(row.name, b"row");
        assert!(row.empty && !row.close);
        assert_eq!(attr(row.attrs, b"r"), Some(&b"5"[..]));
        assert_eq!(attr(row.attrs, b"t"), Some(&b"a>b"[..]));
        let Next::Tag(v) = next_tag(xml, row.end) else {
            panic!()
        };
        assert_eq!(v.name, b"v");
        let cut = &xml[..xml.len() - 3];
        let Next::Tag(close_v) = next_tag(cut, v.end) else {
            panic!()
        };
        assert!(matches!(next_tag(cut, close_v.end), Next::Incomplete(_)));
    }

    #[test]
    fn numbers_parse_like_the_standard_parser() {
        for text in [
            "0",
            "1",
            "-1",
            "0.5",
            "123456.789",
            "1E-05",
            "1.5e+3",
            "0.30000000000000004",
            "123456789012345678",
            "1e300",
            "-0.000123",
            "4.9e-324",
            "9007199254740993",
        ] {
            let ours = parse_f64(text.as_bytes()).unwrap();
            let theirs: f64 = text.parse().unwrap();
            assert_eq!(ours.to_bits(), theirs.to_bits(), "{text}");
        }
        for text in ["", "-", "abc", "1e", "1.2.3", "NaN", "inf", "1e999"] {
            assert!(parse_f64(text.as_bytes()).is_none(), "{text}");
        }
    }
}
