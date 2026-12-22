//! Hands MuPDF a page of text with its pictures and fonts, as a book of
//! one chapter kept in memory: it reads those only from inside a file.

use std::collections::HashSet;

pub(super) const TEXT: &str = "t.xhtml";

const CONTAINER: &str = "<container xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\
    <rootfiles><rootfile full-path=\"b.opf\"/></rootfiles></container>";
const PACKAGE: &str = "<package><manifest><item id=\"t\" href=\"t.xhtml\"/></manifest>\
    <spine><itemref idref=\"t\"/></spine></package>";

/// A ZIP file whose entries are stored as they are.
pub(super) struct Pack {
    bytes: Vec<u8>,
    directory: Vec<u8>,
    names: HashSet<String>,
}

impl Pack {
    pub(super) fn new(text: &str) -> Self {
        let mut pack = Self {
            bytes: Vec::with_capacity(text.len() + 2048),
            directory: Vec::new(),
            names: HashSet::new(),
        };
        pack.add("META-INF/container.xml", CONTAINER.as_bytes());
        pack.add("b.opf", PACKAGE.as_bytes());
        pack.add(TEXT, text.as_bytes());
        pack
    }

    pub(super) fn add(&mut self, name: &str, data: &[u8]) {
        let (Ok(at), Ok(size)) = (u32::try_from(self.bytes.len()), u32::try_from(data.len()))
        else {
            return;
        };
        if !self.names.insert(name.to_owned()) || self.names.len() > 60_000 {
            return;
        }
        // Version, flags, method, time and date; then the checksum, which
        // MuPDF does not look at, both sizes and the lengths of the names.
        let mut fields = vec![20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        fields.extend(size.to_le_bytes());
        fields.extend(size.to_le_bytes());
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend([0, 0]);

        self.bytes.extend(b"PK\x03\x04");
        self.bytes.extend(&fields);
        self.bytes.extend(name.as_bytes());
        self.bytes.extend(data);

        self.directory.extend(b"PK\x01\x02\x14\0");
        self.directory.extend(&fields);
        self.directory.extend([0; 10]);
        self.directory.extend(at.to_le_bytes());
        self.directory.extend(name.as_bytes());
    }

    pub(super) fn finish(mut self) -> Vec<u8> {
        let at = self.bytes.len() as u32;
        let count = (self.names.len() as u16).to_le_bytes();
        self.bytes.extend(&self.directory);
        self.bytes.extend(b"PK\x05\x06\0\0\0\0");
        self.bytes.extend(count);
        self.bytes.extend(count);
        self.bytes
            .extend((self.directory.len() as u32).to_le_bytes());
        self.bytes.extend(at.to_le_bytes());
        self.bytes.extend([0, 0]);
        self.bytes
    }
}

/// The kind of a picture MuPDF can draw, by its first bytes.
pub(super) fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    let starts = |magic: &[u8]| bytes.starts_with(magic);
    if starts(b"\x89PNG") {
        Some("png")
    } else if starts(b"\xff\xd8") {
        Some("jpg")
    } else if starts(b"GIF8") {
        Some("gif")
    } else if starts(b"BM") {
        Some("bmp")
    } else if starts(b"II*\0") || starts(b"MM\0*") {
        Some("tif")
    } else {
        let head = &bytes[..bytes.len().min(1024)];
        let head = String::from_utf8_lossy(head);
        let head = head.trim_start_matches('\u{feff}').trim_start();
        (head.starts_with('<') && head.contains("<svg")).then_some("svg")
    }
}

pub(super) fn is_font(bytes: &[u8]) -> bool {
    [&b"\0\x01\0\0"[..], b"OTTO", b"true", b"ttcf"]
        .iter()
        .any(|magic| bytes.starts_with(magic))
}

/// A file written into its address, as `data:image/png;base64,…`.
pub(super) fn data_address(address: &str) -> Option<Vec<u8>> {
    let (kind, data) = address.trim().strip_prefix("data:")?.split_once(',')?;
    if kind.ends_with(";base64") {
        return Some(base64(data));
    }
    Some(percent_decode(data).into_bytes())
}

pub(super) fn base64(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0u32, 0);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        count += 1;
        if count == 4 {
            out.extend(&bits.to_be_bytes()[1..]);
            (bits, count) = (0, 0);
        }
    }
    match count {
        3 => out.extend(&(bits << 6).to_be_bytes()[1..3]),
        2 => out.extend(&(bits << 12).to_be_bytes()[1..2]),
        _ => {}
    }
    out
}

pub(super) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |byte: Option<&u8>| byte.and_then(|b| (*b as char).to_digit(16));
        if bytes[at] == b'%'
            && let (Some(high), Some(low)) = (hex(bytes.get(at + 1)), hex(bytes.get(at + 2)))
        {
            out.push((high * 16 + low) as u8);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The name of a file by its address in another, both inside the book.
/// `None` when it leads outside.
pub(super) fn join(base: &str, address: &str) -> Option<String> {
    let path = address.split(['#', '?']).next().unwrap_or("");
    if path.contains(':') || path.contains('\\') {
        return None;
    }
    let path = percent_decode(path);
    let mut parts: Vec<&str> = if path.starts_with('/') {
        Vec::new()
    } else {
        base.rsplit_once('/')
            .map_or(Vec::new(), |(folder, _)| folder.split('/').collect())
    };
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_stay_inside() {
        assert_eq!(
            join("OPS/a.html", "img/b%20c.png").unwrap(),
            "OPS/img/b c.png"
        );
        assert_eq!(join("OPS/a.html", "../b.png#x").unwrap(), "b.png");
        for outside in ["../../b", "file:///b", "C:\\b", "..\\b"] {
            assert_eq!(join("OPS/a.html", outside), None);
        }
    }

    #[test]
    fn data_is_read_out_of_an_address() {
        assert_eq!(data_address("data:x;base64,TWFu\nTWE=").unwrap(), b"ManMa");
        assert_eq!(data_address("data:x,a%20b").unwrap(), b"a b");
        assert_eq!(data_address("a.png"), None);
    }
}
