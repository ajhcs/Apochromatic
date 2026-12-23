//! What a file says about itself in comments: its size, title and page
//! numbers. The program is what counts, so these only fill in what it
//! leaves out.

use apochromatic_office::Properties;

use super::program::{MAX_SIDE, Sheet};

/// An EPS file with a preview starts with this, and where the program is.
pub(super) const PREVIEW: [u8; 4] = [0xC5, 0xD0, 0xD3, 0xC6];

const LETTER: (f64, f64) = (612.0, 792.0);
const A4: (f64, f64) = (595.0, 842.0);
/// Bytes looked through at the start and at the end.
const HEADER: usize = 64 << 10;
const MAX_LABELS: usize = 20_000;
/// Longer page names are not numbers.
const MAX_LABEL: usize = 8;

pub(super) struct Comments {
    pub sheet: Sheet,
    pub properties: Properties,
    pub labels: Vec<Option<String>>,
}

/// The program itself: an EPS file may have a preview before or after it.
pub(super) fn program(bytes: &[u8]) -> &[u8] {
    let number = |at: usize| {
        let four = bytes.get(at..at + 4)?;
        Some(u32::from_le_bytes(four.try_into().ok()?) as usize)
    };
    if bytes.starts_with(&PREVIEW)
        && let (Some(start), Some(length)) = (number(4), number(8))
    {
        let end = start.saturating_add(length).min(bytes.len());
        return bytes.get(start..end).unwrap_or_default();
    }
    // A print job says which language follows before it starts.
    let head = &bytes[..bytes.len().min(HEADER)];
    match head.windows(2).position(|part| part == b"%!") {
        Some(start) => &bytes[start..],
        None => bytes,
    }
}

fn lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|byte| matches!(byte, b'\n' | b'\r'))
        .filter(|line| line.starts_with(b"%%"))
}

fn four(text: &str) -> Option<[f64; 4]> {
    let mut numbers = text
        .split_ascii_whitespace()
        .map_while(|word| word.parse::<f64>().ok())
        .filter(|number| number.is_finite());
    let bounds = [
        numbers.next()?,
        numbers.next()?,
        numbers.next()?,
        numbers.next()?,
    ];
    (bounds[2] > bounds[0] && bounds[3] > bounds[1]).then_some(bounds)
}

impl Comments {
    pub(super) fn read(program: &[u8], eps: bool) -> Self {
        let head = &program[..program.len().min(HEADER)];
        let tail = &program[program.len().saturating_sub(HEADER).max(head.len())..];
        let first = head
            .split(|byte| matches!(byte, b'\n' | b'\r'))
            .next()
            .unwrap_or_default();
        let eps = eps || first.windows(4).any(|part| part == b"EPSF");

        let mut bounds = None;
        let mut exact = None;
        let mut paper = None;
        let mut properties = Properties::default();
        for line in lines(head).chain(lines(tail)) {
            // Files of this age are in Latin-1, if not in plain ASCII.
            let line: String = line.iter().map(|byte| char::from(*byte)).collect();
            let Some((key, value)) = line[2..].split_once(':') else {
                continue;
            };
            let value = value.trim();
            // The value at the start counts, unless it says to look at the
            // end, where a picture inside may have left its own.
            match key {
                "BoundingBox" => bounds = bounds.or_else(|| four(value)),
                "HiResBoundingBox" => exact = exact.or_else(|| four(value)),
                "DocumentMedia" => {
                    let mut words = value.split_ascii_whitespace().skip(1);
                    let mut number = || words.next()?.parse::<f64>().ok();
                    if let (Some(width), Some(height)) = (number(), number()) {
                        paper = paper.or(Some((width, height)));
                    }
                }
                "DocumentPaperSizes" => {
                    paper = paper.or(match value.to_ascii_lowercase().as_str() {
                        "letter" => Some(LETTER),
                        "legal" => Some((612.0, 1008.0)),
                        "a3" => Some((842.0, 1191.0)),
                        "a4" => Some(A4),
                        "a5" => Some((420.0, 595.0)),
                        _ => None,
                    });
                }
                "Title" => fill(&mut properties.title, value),
                "For" => fill(&mut properties.author, value),
                "Creator" => fill(&mut properties.application, value),
                _ => {}
            }
        }

        let sheet = match exact.or(bounds) {
            Some([x0, y0, x1, y1]) if eps => Sheet {
                width: (x1 - x0).min(MAX_SIDE),
                height: (y1 - y0).min(MAX_SIDE),
                corner: Some((x0, y0)),
            },
            bounds => {
                let fits = |(width, height): (f64, f64)| {
                    bounds.is_none_or(|[_, _, x1, y1]| x1 <= width && y1 <= height)
                };
                let sane = |side: f64| (1.0..=MAX_SIDE).contains(&side);
                let (width, height) = paper
                    .filter(|(width, height)| sane(*width) && sane(*height))
                    .unwrap_or(if fits(LETTER) || !fits(A4) {
                        LETTER
                    } else {
                        A4
                    });
                Sheet {
                    width,
                    height,
                    corner: None,
                }
            }
        };
        Self {
            labels: if eps { Vec::new() } else { labels(program) },
            sheet,
            properties,
        }
    }

    pub(super) fn format(&self) -> &'static str {
        if self.sheet.corner.is_some() {
            "Encapsulated PostScript"
        } else {
            "PostScript"
        }
    }
}

fn fill(field: &mut String, value: &str) {
    let value = value
        .strip_prefix('(')
        .and_then(|value| value.strip_suffix(')'))
        .unwrap_or(value);
    if field.is_empty() && value != "atend" {
        *field = value.to_owned();
    }
}

/// The page numbers of `%%Page: iv 4`, where any is not its position.
fn labels(program: &[u8]) -> Vec<Option<String>> {
    let mut labels = Vec::new();
    for line in lines(program) {
        let Some(value) = line.strip_prefix(b"%%Page:") else {
            continue;
        };
        if labels.len() == MAX_LABELS {
            break;
        }
        let value = String::from_utf8_lossy(value);
        let label = value.split_ascii_whitespace().next().unwrap_or("?");
        let label = label.trim_matches(['(', ')']);
        let told = !label.is_empty() && label != "?" && label.chars().count() <= MAX_LABEL;
        labels.push(told.then(|| label.to_owned()));
    }
    let position = |(index, label): (usize, &Option<String>)| {
        label
            .as_ref()
            .is_none_or(|label| *label == (index + 1).to_string())
    };
    if labels.iter().enumerate().all(position) {
        labels.clear();
    }
    labels
}
