//! Which parts of a line of reStructuredText, AsciiDoc or TeX the editor colors.

use super::highlight::{Block, Kind, Pieces};

/// The block of a TeX environment whose text is as written.
const VERBATIM: Block = Block::Fence {
    mark: b'\\',
    length: 0,
};

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The character `line` repeats and how often, if it is punctuation and nothing else.
fn repeated(line: &str) -> Option<(u8, usize)> {
    let first = *line.as_bytes().first()?;
    (first.is_ascii_punctuation() && line.bytes().all(|byte| byte == first))
        .then_some((first, line.len()))
}

/// The width of a list item's mark at the start of `text`.
fn list_mark(text: &str, marks: &[u8]) -> Option<usize> {
    let first = *text.as_bytes().first()?;
    let width = if marks.contains(&first) {
        text.bytes().take_while(|byte| *byte == first).count()
    } else {
        let digits = text.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || !text[digits..].starts_with(['.', ')']) {
            return None;
        }
        digits + 1
    };
    (width <= 6 && text[width..].starts_with(' ')).then_some(width)
}

/// Text between a mark and the same or another one.
struct Pair {
    open: &'static str,
    close: &'static str,
    kind: Kind,
}

const RST: [Pair; 4] = [
    pair("``", "``", Kind::Code),
    pair("**", "**", Kind::Strong),
    pair("*", "*", Kind::Emphasis),
    pair("`", "`", Kind::Link),
];

const ASCIIDOC: [Pair; 7] = [
    pair("<<", ">>", Kind::Link),
    pair("``", "``", Kind::Code),
    pair("`", "`", Kind::Code),
    pair("**", "**", Kind::Strong),
    pair("*", "*", Kind::Strong),
    pair("__", "__", Kind::Emphasis),
    pair("_", "_", Kind::Emphasis),
];

const fn pair(open: &'static str, close: &'static str, kind: Kind) -> Pair {
    Pair { open, close, kind }
}

/// Marks the text between the marks of `pairs`, and addresses, from `from` on.
fn inline(line: &str, from: usize, pairs: &[Pair], pieces: &mut Pieces) {
    let bytes = line.as_bytes();
    let mut endless = [false; 8];
    let mut at = from;
    while at < bytes.len() {
        let rest = &line[at..];
        let word = at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        if bytes[at] == b'\\' {
            at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
            continue;
        }
        if !word && (rest.starts_with("http://") || rest.starts_with("https://")) {
            let end = rest
                .find(|letter: char| letter.is_whitespace() || "[]<>`".contains(letter))
                .unwrap_or(rest.len());
            pieces.push((at..at + end, Kind::Address));
            at += end;
            continue;
        }
        let found = pairs.iter().enumerate().find_map(|(index, pair)| {
            let inner = rest.strip_prefix(pair.open)?;
            if endless[index] || word || inner.starts_with(char::is_whitespace) {
                return None;
            }
            match inner.find(pair.close) {
                Some(length) if length > 0 => Some((pair, length)),
                Some(_) => None,
                None => {
                    endless[index] = true;
                    None
                }
            }
        });
        if let Some((pair, length)) = found {
            let start = at + pair.open.len();
            let end = start + length;
            let close = end + pair.close.len();
            pieces.push((at..start, Kind::Mark));
            pieces.push((start..end, pair.kind));
            pieces.push((end..close, Kind::Mark));
            at = close;
            continue;
        }
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
}

pub(super) fn rst_line(line: &str, block: Block) -> (Pieces, Block) {
    let line = line.trim_end();
    let indent = indent_of(line);
    let text = &line[indent..];
    if let Block::Indented(outer) = block {
        if text.is_empty() {
            return (Vec::new(), block);
        }
        if indent > outer {
            return (vec![(0..line.len(), Kind::Code)], block);
        }
    }
    if repeated(text).is_some_and(|(_, count)| count >= 3) {
        return (vec![(0..line.len(), Kind::Mark)], Block::Text);
    }
    if let Some(explicit) = text.strip_prefix(".. ") {
        let start = indent + 3;
        let mut pieces = vec![(indent..indent + 2, Kind::Mark)];
        let name = explicit
            .find("::")
            .filter(|end| !explicit[..*end].contains(' ') || explicit.starts_with('|'));
        if explicit.starts_with(['_', '[']) {
            pieces.push((start..line.len(), Kind::Address));
        } else if let Some(end) = name {
            pieces.push((start..start + end + 2, Kind::Heading));
            pieces.push((start + end + 2..line.len(), Kind::Address));
            let literal = [
                "code",
                "sourcecode",
                "math",
                "raw",
                "parsed-literal",
                "doctest",
            ];
            if literal.iter().any(|name| explicit[..end].starts_with(name)) {
                return (pieces, Block::Indented(indent));
            }
        } else {
            pieces.push((start..line.len(), Kind::Html));
        }
        return (pieces, Block::Text);
    }
    let mut pieces = Vec::new();
    let mut from = indent;
    if let Some(field) = text.strip_prefix(':')
        && let Some(end) = field.find(':')
        && end > 0
        && !field[end + 1..].starts_with('`')
    {
        from = indent + end + 2;
        pieces.push((indent..from, Kind::Link));
    } else if let Some(width) = list_mark(text, b"*-+#|") {
        from = indent + width;
        pieces.push((indent..from, Kind::Mark));
    }
    inline(line, from, &RST, &mut pieces);
    let next = if text.ends_with("::") {
        Block::Indented(indent)
    } else {
        Block::Text
    };
    (pieces, next)
}

pub(super) fn asciidoc_line(line: &str, block: Block) -> (Pieces, Block) {
    let line = line.trim_end();
    let whole = |kind| vec![(0..line.len(), kind)];
    let fence = repeated(line);
    if let Block::Fence { mark, length } = block {
        if fence == Some((mark, length)) {
            return (whole(Kind::Mark), Block::Text);
        }
        let kind = if mark == b'/' { Kind::Html } else { Kind::Code };
        return (whole(kind), block);
    }
    if let Some((mark, length)) = fence
        && length >= 3
    {
        let holds_text = length >= 4 && b"-.+/".contains(&mark);
        let next = if holds_text || (mark == b'`' && length == 3) {
            Block::Fence { mark, length }
        } else {
            Block::Text
        };
        return (whole(Kind::Mark), next);
    }
    if line.starts_with("```") {
        return (
            vec![(0..3, Kind::Mark), (3..line.len(), Kind::Address)],
            Block::Fence {
                mark: b'`',
                length: 3,
            },
        );
    }
    if line.starts_with("//") {
        return (whole(Kind::Html), Block::Text);
    }
    if line == "--" || line == "+" || line == "|===" {
        return (whole(Kind::Mark), Block::Text);
    }
    let level = line.bytes().take_while(|byte| *byte == b'=').count();
    if (1..=6).contains(&level) && line[level..].starts_with(' ') {
        return (
            vec![(0..level, Kind::Mark), (level..line.len(), Kind::Heading)],
            Block::Text,
        );
    }
    if line.starts_with('[') && line.ends_with(']') {
        return (whole(Kind::Address), Block::Text);
    }
    if line.starts_with('.') && !line[1..].starts_with(['.', ' ']) {
        return (
            vec![(0..1, Kind::Mark), (1..line.len(), Kind::Strong)],
            Block::Text,
        );
    }
    let mut pieces = Vec::new();
    let mut from = 0;
    if let Some(entry) = line.strip_prefix(':')
        && let Some(end) = entry.find(':')
        && end > 0
        && !entry[..end].contains(' ')
    {
        from = end + 2;
        pieces.push((0..from, Kind::Link));
    } else if let Some(at) = line.find("::")
        && at > 0
        && line.ends_with(']')
        && line[..at].bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        return (
            vec![
                (0..at + 2, Kind::Heading),
                (at + 2..line.len(), Kind::Address),
            ],
            Block::Text,
        );
    } else {
        let indent = indent_of(line);
        if let Some(width) = list_mark(&line[indent..], b"*-.") {
            from = indent + width;
            pieces.push((indent..from, Kind::Mark));
        }
    }
    inline(line, from, &ASCIIDOC, &mut pieces);
    (pieces, Block::Text)
}

pub(super) fn tex_line(line: &str, block: Block) -> (Pieces, Block) {
    let mut pieces = Vec::new();
    let verbatim = |text: &str| text.starts_with("{verbatim") || text.starts_with("{lstlisting");
    let mut at = 0;
    if block == VERBATIM {
        match line.find("\\end{") {
            Some(end) if verbatim(&line[end + 4..]) => {
                pieces.push((0..end, Kind::Code));
                at = end;
            }
            _ => return (vec![(0..line.len(), Kind::Code)], block),
        }
    }
    let mut next = Block::Text;
    let mut endless = false;
    while at < line.len() {
        let rest = &line[at..];
        let letter = rest.chars().next().unwrap_or(' ');
        let taken = match letter {
            '%' => {
                pieces.push((at..line.len(), Kind::Html));
                break;
            }
            '\\' => {
                let name = rest[1..]
                    .bytes()
                    .take_while(|byte| byte.is_ascii_alphabetic() || *byte == b'@')
                    .count();
                let end = match name {
                    0 => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                    name => 1 + name,
                };
                let word = &rest[1..end];
                let heading = matches!(
                    word,
                    "part"
                        | "chapter"
                        | "section"
                        | "subsection"
                        | "subsubsection"
                        | "paragraph"
                        | "title"
                );
                pieces.push((
                    at..at + end,
                    if heading { Kind::Heading } else { Kind::Link },
                ));
                let after = &rest[end..];
                let close = after.find('}').filter(|_| after.starts_with('{'));
                match close {
                    Some(close) if matches!(word, "begin" | "end") => {
                        if word == "begin" && verbatim(after) {
                            next = VERBATIM;
                        }
                        pieces.push((at + end..at + end + close + 1, Kind::Address));
                        end + close + 1
                    }
                    Some(close) if heading => {
                        pieces.push((at + end..at + end + 1, Kind::Mark));
                        pieces.push((at + end + 1..at + end + close, Kind::Heading));
                        end + close
                    }
                    _ => end,
                }
            }
            '$' if !endless => {
                let marks = if rest.starts_with("$$") { 2 } else { 1 };
                match rest[marks..].find(&rest[..marks]) {
                    Some(end) => {
                        let end = end + 2 * marks;
                        pieces.push((at..at + end, Kind::Code));
                        end
                    }
                    None => {
                        endless = true;
                        marks
                    }
                }
            }
            '{' | '}' | '[' | ']' | '&' => {
                pieces.push((at..at + 1, Kind::Mark));
                1
            }
            other => other.len_utf8(),
        };
        at += taken;
    }
    (pieces, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colored parts of each line.
    fn colored(text: &str, read: fn(&str, Block) -> (Pieces, Block)) -> String {
        let mut block = Block::Text;
        let mut out = String::new();
        for line in text.lines() {
            let (pieces, next) = read(line, block);
            for (range, kind) in pieces {
                if !range.is_empty() && kind != Kind::Mark {
                    out.push_str(&format!("{kind:?}({}) ", &line[range]));
                }
            }
            block = next;
        }
        out
    }

    #[test]
    fn colors_each_language() {
        assert_eq!(
            colored("a *b* ``c``::\n\n  x\ny\n.. code:: z\n  w\n:f: v", rst_line),
            "Emphasis(b) Code(c) Code(  x) Heading(code::) Address( z) Code(  w) Link(:f:) "
        );
        assert_eq!(
            colored("== T\n----\n*x*\n----\n* a *b* `c`\n:n: v", asciidoc_line),
            "Heading( T) Code(*x*) Strong(b) Code(c) Link(:n:) "
        );
        assert_eq!(
            colored(
                "\\section{A} $x$ % c\n\\begin{verbatim}\n\\a\n\\end{verbatim}",
                tex_line
            ),
            "Heading(\\section) Heading(A) Code($x$) Html(% c) Link(\\begin) Address({verbatim}) \
             Code(\\a) Link(\\end) Address({verbatim}) "
        );
    }

    #[test]
    fn any_line_is_read() {
        let text = "\\\u{e9} .. \u{e9}:: `\u{e9}` :\u{e9}: <<\u{e9}>> $\u{e9}$ {[*__``|===";
        for (from, _) in text.char_indices() {
            for (to, _) in text.char_indices().filter(|(to, _)| *to >= from) {
                for read in [rst_line, asciidoc_line, tex_line] {
                    for block in [Block::Text, VERBATIM, Block::Indented(1)] {
                        for (range, _) in read(&text[from..to], block).0 {
                            assert!(text[from..to].get(range).is_some());
                        }
                    }
                }
            }
        }
    }
}
