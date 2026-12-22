//! Font names as people write them: with suffixes, in any case, in PDF and
//! PostScript spelling.

/// The name with case, spaces and punctuation gone, as index keys are kept.
/// "Segoe UI", "segoe-ui" and "SegoeUI" are the same family.
pub(crate) fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The family with a trailing "(Headings)", "(Body)" or similar removed, and
/// a PDF subset tag such as "ABCDEF+" dropped.
pub(crate) fn clean_family(name: &str) -> &str {
    let mut name = name.trim();
    if let Some((tag, rest)) = name.split_once('+')
        && tag.len() == 6
        && tag.bytes().all(|b| b.is_ascii_uppercase())
    {
        name = rest.trim();
    }
    while name.ends_with(')')
        && let Some(open) = name.rfind('(')
    {
        name = name[..open].trim_end();
    }
    name
}

/// What a trailing style word asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub weight: Option<u16>,
    pub italic: bool,
}

const WEIGHT_WORDS: &[(&str, u16)] = &[
    ("extralight", 200),
    ("ultralight", 200),
    ("semibold", 600),
    ("demibold", 600),
    ("extrabold", 800),
    ("ultrabold", 800),
    ("hairline", 100),
    ("regular", 400),
    ("medium", 500),
    ("normal", 400),
    ("light", 300),
    ("black", 900),
    ("heavy", 900),
    ("bold", 700),
    ("thin", 100),
    ("book", 400),
    ("roman", 400),
];

const ITALIC_WORDS: &[&str] = &["italic", "oblique", "slanted"];

/// Reads `text` as a run of style words such as "BoldItalic" or "SemiBoldMT".
/// `None` when something else is in it.
pub(crate) fn parse_style(text: &str) -> Option<Wanted> {
    let mut rest = text.trim().to_ascii_lowercase();
    rest.retain(|c| c.is_ascii_alphanumeric());
    for suffix in ["psmt", "mt", "ps"] {
        if let Some(stripped) = rest.strip_suffix(suffix) {
            rest = stripped.to_string();
        }
    }
    let mut wanted = Wanted::default();
    'words: while !rest.is_empty() {
        for word in ITALIC_WORDS {
            if let Some(next) = rest.strip_prefix(word) {
                wanted.italic = true;
                rest = next.to_string();
                continue 'words;
            }
        }
        for (word, weight) in WEIGHT_WORDS {
            if let Some(next) = rest.strip_prefix(word) {
                wanted.weight = Some(*weight);
                rest = next.to_string();
                continue 'words;
            }
        }
        if let Some(next) = rest.strip_prefix("it") {
            wanted.italic = true;
            rest = next.to_string();
            continue;
        }
        return None;
    }
    Some(wanted)
}

/// Splits "Graphik Trial Bold" into the name without its style words and
/// what they ask for. Returns the name unchanged when there are none.
pub(crate) fn split_trailing_style(name: &str) -> (&str, Wanted) {
    let mut end = name.len();
    let mut wanted = Wanted::default();
    loop {
        let head = name[..end].trim_end();
        let start = head
            .rfind(|c: char| c.is_whitespace() || c == '-')
            .map_or(0, |at| at + 1);
        let word = &head[start..];
        if start == 0 || word.is_empty() {
            break;
        }
        let Some(found) = parse_style(word) else {
            break;
        };
        wanted.weight = wanted.weight.or(found.weight);
        wanted.italic |= found.italic;
        end = start;
    }
    (
        name[..end].trim_end_matches(|c: char| c.is_whitespace() || c == '-'),
        wanted,
    )
}

/// A PDF or PostScript font name taken apart.
pub(crate) struct PdfName<'a> {
    /// Without a subset tag.
    pub whole: &'a str,
    pub family: &'a str,
    pub wanted: Wanted,
}

/// "ABCDEF+Calibri-Bold" → "Calibri" and bold, "Arial,Italic" → "Arial" and
/// italic, "ArialMT" → "Arial".
pub(crate) fn parse_pdf_name(name: &str) -> PdfName<'_> {
    let whole = clean_family(name);
    let (family, style) = match whole.find([',', '-']) {
        Some(at) => (&whole[..at], &whole[at + 1..]),
        None => (whole, ""),
    };
    let wanted = parse_style(style.replace([',', '-'], "").as_str()).unwrap_or_default();
    let family = family.trim();
    let stripped =
        ["MT", "PS"]
            .iter()
            .fold(family, |name, suffix| match name.strip_suffix(suffix) {
                Some(rest) if rest.trim_end().len() > 2 => rest.trim_end(),
                _ => name,
            });
    PdfName {
        whole,
        family: stripped,
        wanted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_across_spelling() {
        assert_eq!(normalize("Segoe UI"), normalize("segoe-ui"));
        assert_eq!(normalize("宋体"), "宋体");
    }

    #[test]
    fn cleans_decorations() {
        assert_eq!(clean_family("Calibri Light (Headings)"), "Calibri Light");
        assert_eq!(clean_family("ABCDEF+Arial"), "Arial");
        assert_eq!(clean_family("Abcdef+Arial"), "Abcdef+Arial");
    }

    #[test]
    fn peels_style_words() {
        let (base, wanted) = split_trailing_style("Graphik Trial Bold Italic");
        assert_eq!(base, "Graphik Trial");
        assert_eq!(wanted.weight, Some(700));
        assert!(wanted.italic);
        assert_eq!(split_trailing_style("Bold").0, "Bold");
        assert_eq!(split_trailing_style("Segoe UI").0, "Segoe UI");
    }

    #[test]
    fn parses_postscript_names() {
        let name = parse_pdf_name("ABCDEF+Calibri-BoldItalic");
        assert_eq!(name.family, "Calibri");
        assert_eq!(name.wanted.weight, Some(700));
        assert!(name.wanted.italic);
        let name = parse_pdf_name("ArialMT");
        assert_eq!((name.family, name.wanted), ("Arial", Wanted::default()));
        let name = parse_pdf_name("TimesNewRomanPS-BoldMT");
        assert_eq!(name.family, "TimesNewRoman");
        assert_eq!(name.wanted.weight, Some(700));
        assert!(parse_pdf_name("Arial,Italic").wanted.italic);
    }
}
