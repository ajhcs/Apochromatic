//! The headings of a TeX file, for its table of contents. The file itself shows as its source.

use super::page::Entry;

const HEADINGS: [&str; 6] = [
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
];
/// A longer title is something else.
const LONGEST: usize = 2000;
/// Commands whose text in braces is not a part of the title.
const HIDDEN: [&str; 6] = ["index", "label", "footnote", "thanks", "cite", "vspace"];

/// Each heading with the line it is on. The highest level in the file is the first.
pub fn outline(text: &str) -> Vec<Entry> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut verbatim = false;
    for (at, line) in text.split_inclusive('\n').enumerate() {
        let from = start;
        start += line.len();
        if line.contains("{verbatim") || line.contains("{lstlisting") {
            verbatim = !line.contains("\\end{") && (verbatim || line.contains("\\begin{"));
            continue;
        }
        if verbatim {
            continue;
        }
        let line = uncommented(line);
        for (offset, _) in line.match_indices('\\') {
            let rest = &line[offset + 1..];
            let end = rest
                .find(|letter: char| !letter.is_ascii_alphabetic())
                .unwrap_or(rest.len());
            let Some(level) = HEADINGS.iter().position(|name| *name == &rest[..end]) else {
                continue;
            };
            // `\newcommand\section` and the like define it.
            let before = line[..offset].trim_end();
            if before.ends_with("def") || before.ends_with("command") || before.ends_with('{') {
                continue;
            }
            let after = &text[from + offset + 1 + end..];
            if let Some(title) = argument(after)
                .map(readable)
                .filter(|title| !title.is_empty())
            {
                found.push(Entry {
                    level: level as u8 + 1,
                    title,
                    at,
                });
            }
        }
    }
    let highest = found.iter().map(|entry| entry.level).min().unwrap_or(1);
    for entry in &mut found {
        entry.level -= highest - 1;
    }
    found
}

/// The line up to a comment.
fn uncommented(line: &str) -> &str {
    let mut escaped = false;
    for (at, byte) in line.bytes().enumerate() {
        match byte {
            b'%' if !escaped => return &line[..at],
            b'\\' => escaped = !escaped,
            _ => escaped = false,
        }
    }
    line
}

/// The title that follows a heading's name, past its star and its short form.
fn argument(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let text = text.strip_prefix('*').unwrap_or(text).trim_start();
    let text = match text.starts_with('[') {
        true => text[enclosed(text, b'[', b']')? + 1..].trim_start(),
        false => text,
    };
    if !text.starts_with('{') {
        return None;
    }
    enclosed(text, b'{', b'}').map(|end| &text[1..end])
}

/// Where the bracket `text` starts with closes.
fn enclosed(text: &str, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0_usize;
    let mut braces = 0_usize;
    let mut escaped = false;
    for (at, byte) in text.bytes().enumerate().take(LONGEST) {
        if std::mem::take(&mut escaped) {
            continue;
        }
        if byte == b'\\' {
            escaped = true;
        } else if byte == open && braces == 0 {
            depth += 1;
        } else if byte == close && braces == 0 {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        } else if byte == b'{' {
            braces += 1;
        } else if byte == b'}' {
            braces = braces.saturating_sub(1);
        }
    }
    None
}

/// A title without its commands.
fn readable(title: &str) -> String {
    let mut out = String::new();
    let mut rest = title;
    while let Some(letter) = rest.chars().next() {
        rest = &rest[letter.len_utf8()..];
        match letter {
            '\\' => {
                let end = rest
                    .find(|letter: char| !letter.is_ascii_alphabetic())
                    .unwrap_or(rest.len());
                let name = &rest[..end];
                rest = &rest[end..];
                if name.is_empty() {
                    let Some(mark) = rest.chars().next() else {
                        break;
                    };
                    rest = &rest[mark.len_utf8()..];
                    let accent = match mark {
                        '\'' => '\u{301}',
                        '`' => '\u{300}',
                        '^' => '\u{302}',
                        '"' => '\u{308}',
                        '~' => '\u{303}',
                        '\\' | ',' | ' ' | '\n' => {
                            out.push(' ');
                            continue;
                        }
                        '/' | '-' | '@' | '!' | '(' | ')' => continue,
                        other => {
                            out.push(other);
                            continue;
                        }
                    };
                    rest = rest.trim_start_matches('{');
                    if let Some(base) = rest.chars().next().filter(|base| base.is_alphabetic()) {
                        out.push(base);
                        out.push(accent);
                        rest = &rest[base.len_utf8()..];
                    }
                    continue;
                }
                match name {
                    "TeX" | "LaTeX" | "LaTeXe" | "BibTeX" | "METAFONT" | "MF" | "AmS" => {
                        out.push_str(if name == "LaTeXe" { "LaTeX2e" } else { name });
                        rest = rest.strip_prefix("{}").unwrap_or(rest);
                    }
                    "ldots" | "dots" => out.push('\u{2026}'),
                    "ss" => out.push('\u{df}'),
                    // The name of a command, which shows with its backslash.
                    "cs" | "cmd" | "csname" | "string" | "textbackslash" | "ics" | "cn" => {
                        out.push('\\');
                        rest = rest.trim_start_matches(['{', '\\']);
                    }
                    _ if HIDDEN.contains(&name) => {
                        if rest.starts_with('{')
                            && let Some(end) = enclosed(rest, b'{', b'}')
                        {
                            rest = &rest[end + 1..];
                        }
                    }
                    _ => rest = rest.strip_prefix(' ').unwrap_or(rest),
                }
            }
            '{' | '}' | '$' => {}
            '~' | '\n' | '\r' | '\t' => out.push(' '),
            '%' => rest = rest.find('\n').map_or("", |end| &rest[end..]),
            other => out.push(other),
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    words
        .join(" ")
        .replace("---", "\u{2014}")
        .replace("--", "\u{2013}")
        .replace("``", "\u{201c}")
        .replace("''", "\u{201d}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        let shown: Vec<String> = outline(text)
            .iter()
            .map(|entry| format!("{}@{} {}", entry.level, entry.at, entry.title))
            .collect();
        shown.join("; ")
    }

    #[test]
    fn finds_headings_with_readable_titles() {
        let text = "\\newcommand\\section{x}\n% \\section{No}\n\\section[S]{The \\TeX{} \\emph{way}\n of 50\\% \\label{a}}\n\
                    \\begin{verbatim}\n\\section{No}\n\\end{verbatim}\n\\subsection*{Caf\\'e~$x$}\\paragraph{P}";
        assert_eq!(
            read(text),
            "1@2 The TeX way of 50%; 2@7 Cafe\u{301} x; 4@7 P"
        );
    }

    #[test]
    fn any_text_is_read() {
        let text = "\\chapter[a{]}]{b\\'{e}\\cs{c}\\index{d}} \\section{\u{e9}\\^}\n\\part{%\n}";
        super::super::page::mangled(text, |text| {
            outline(text);
        });
        outline(&"\\section{".repeat(50_000));
        outline(&"\\".repeat(100_000));
    }
}
