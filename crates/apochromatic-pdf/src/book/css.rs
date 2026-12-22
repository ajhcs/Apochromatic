//! Makes a style sheet safe to hand to MuPDF, which would open a font it
//! names from anywhere on the disk. Only fonts from the book itself are left.

use super::tokens::find_no_case;

fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        out.push(' ');
        rest = match rest[at + 2..].find("*/") {
            Some(end) => &rest[at + 2 + end + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// The addresses in the `url(…)`s of some CSS.
fn addresses(css: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = css;
    while let Some(at) = find_no_case(rest, "url(")
        && found.len() < 16
    {
        rest = &rest[at + 4..];
        let end = rest.find(')').unwrap_or(rest.len());
        found.push(rest[..end].trim().trim_matches(['"', '\'']).trim());
        rest = &rest[end..];
    }
    found
}

/// Writes a font rule anew around a font the book has.
fn font_face(block: &str, font: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let name = addresses(block).into_iter().find_map(font)?;
    let mut out = String::from("@font-face{");
    for declaration in block.split(';') {
        let Some((key, value)) = declaration.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let safe = !value.contains(['{', '}', '@', '\\', '(']);
        if matches!(key.as_str(), "font-family" | "font-weight" | "font-style") && safe {
            out.push_str(&format!("{key}:{};", value.trim()));
        }
    }
    out.push_str(&format!("src:url({name})}}"));
    Some(out)
}

/// The sheets a sheet imports at its start.
pub(super) fn imports(css: &str) -> Vec<String> {
    let css = without_comments(css);
    let mut found = Vec::new();
    let mut rest = css.as_str();
    while let Some(at) = find_no_case(rest, "@import")
        && found.len() < 16
    {
        rest = &rest[at + 7..];
        let end = rest.find(';').unwrap_or(rest.len());
        let rule = &rest[..end];
        let address = match addresses(rule).first() {
            Some(address) => (*address).to_owned(),
            None => rule
                .trim()
                .trim_matches(['"', '\''])
                .split(['"', '\''])
                .next()
                .unwrap_or("")
                .to_owned(),
        };
        found.push(address);
        rest = &rest[end..];
    }
    found
}

/// The sheet with its fonts renamed by `font`, which returns `None` for
/// one that is not in the book.
pub(super) fn clean(css: &str, font: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let css = without_comments(css);
    let mut out = String::with_capacity(css.len());
    let mut rest = css.as_str();
    while let Some(at) = rest.find('@') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(rest.len());
        let name = rest[..end].to_ascii_lowercase();
        match name.as_str() {
            "font-face" => {
                let close = rest.find('}').unwrap_or(rest.len());
                let block = &rest[end..close];
                let block = block.split_once('{').map_or("", |(_, block)| block);
                out.extend(font_face(block, font));
                rest = rest.get(close + 1..).unwrap_or("");
            }
            "import" | "charset" | "namespace" => {
                let close = rest.find(';').unwrap_or(rest.len());
                rest = rest.get(close + 1..).unwrap_or("");
            }
            // A rule spelled with escapes could be any of the above.
            _ if rest[end..].starts_with('\\') || name.is_empty() => {}
            _ => {
                out.push('@');
                out.push_str(&name);
                rest = &rest[end..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The elements a style sheet puts at the top of a page. MuPDF 1.27 knows
/// the rule but does not follow it, so `markup` breaks the page itself.
#[derive(Debug, Default)]
pub(super) struct Breaks(Vec<(String, bool)>);

/// Whether the declarations ask for a new page before the element, or ask
/// for none; `None` when they do not say.
fn breaks(block: &str) -> Option<bool> {
    block.split(';').rev().find_map(|rule| {
        let (property, value) = rule.split_once(':')?;
        let property = property.trim();
        let named = ["page-break-before", "break-before"]
            .iter()
            .any(|name| property.eq_ignore_ascii_case(name));
        let value = value.trim().to_ascii_lowercase();
        named.then(|| {
            ["always", "left", "right", "page", "recto", "verso"]
                .iter()
                .any(|name| value.starts_with(name))
        })
    })
}

impl Breaks {
    pub(super) fn read(css: &str) -> Self {
        let css = without_comments(css);
        let mut found = Vec::new();
        for rule in css.split('}') {
            let Some((selectors, block)) = rule.rsplit_once('{') else {
                continue;
            };
            let Some(before) = breaks(block) else {
                continue;
            };
            for selector in selectors.split(',') {
                let selector = selector.trim();
                // Those that ask for what is around the element are left out.
                let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.#".contains(&b) || b >= 0x80;
                let inner = selector.strip_prefix("body ").unwrap_or(selector).trim();
                if !inner.is_empty() && inner.bytes().all(plain) && found.len() < 1000 {
                    found.push((inner.to_owned(), before));
                }
            }
        }
        Self(found)
    }

    pub(super) fn before(&self, name: &str, class: &str, id: &str, style: &str) -> bool {
        if let Some(own) = breaks(style) {
            return own;
        }
        let mut best = (0, false);
        for (selector, before) in &self.0 {
            let start = selector.find(['.', '#']).unwrap_or(selector.len());
            let (tag, mut rest) = selector.split_at(start);
            if !tag.is_empty() && !tag.eq_ignore_ascii_case(name) {
                continue;
            }
            let mut weight = 1;
            let mut fits = true;
            while !rest.is_empty() {
                let end = rest[1..].find(['.', '#']).map_or(rest.len(), |at| at + 1);
                let word = &rest[1..end];
                if rest.starts_with('.') {
                    fits &= class.split_whitespace().any(|class| class == word);
                    weight += 10;
                } else {
                    fits &= id == word;
                    weight += 100;
                }
                rest = &rest[end..];
            }
            if fits && weight >= best.0 {
                best = (weight, *before);
            }
        }
        best.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fonts_of_the_book_are_left() {
        let mut font = |address: &str| (address == "a.ttf").then(|| "f0".to_owned());
        assert_eq!(
            clean(
                "p{x:y}@font-face{font-family:'A';src:url('a.ttf')} q{}",
                &mut font
            ),
            "p{x:y}@font-face{font-family:'A';src:url(f0)} q{}"
        );
        for outside in [
            "@font-face{font-family:A;src:url(/etc/b.ttf)}",
            "@FONT-FACE {src:'C:/b.ttf'}",
            "@/**/font-face{src:url(b)}",
            "@\\66ont-face{src:url(b)}",
            "@font\\-face{src:url(b)}",
            "@import url(b.css);",
        ] {
            assert!(!clean(outside, &mut font).contains('@'), "{outside}");
        }
        assert_eq!(
            imports("@import \"a.css\"; @import url(b.css) all;"),
            ["a.css", "b.css"]
        );
    }

    #[test]
    fn the_heaviest_rule_breaks_the_page() {
        let breaks = Breaks::read(
            "h1,h2 {color:red;page-break-before:always}.near{page-break-before:avoid}\
             div.part{break-before:page}td p{page-break-before:always}",
        );
        assert!(breaks.before("h2", "", "", ""));
        assert!(!breaks.before("h2", "big near", "", ""));
        assert!(breaks.before("h2", "near", "", "page-break-before: always"));
        assert!(breaks.before("div", "a part", "", ""));
        assert!(!breaks.before("p", "part", "", ""));
    }

    #[test]
    fn rules_cut_short_do_no_harm() {
        let css = "@font-face{font-family:a;src:url(a.ttf)}/* c */@media x{p{}}@import 'é';";
        for (end, _) in css.char_indices() {
            clean(&css[..end], &mut |_| Some("f".into()));
            imports(&css[..end]);
        }
    }
}
