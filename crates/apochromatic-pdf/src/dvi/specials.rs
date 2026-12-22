//! Notes to the printer driver that this reader follows: colors, pictures
//! and the paper size, in the forms of dvips and dvipdfmx.

use apochromatic_office::Rect;
use apochromatic_office::types::Color;

const MAX_SIDE: f64 = 14_400.0;

#[derive(Debug)]
pub(super) enum Special {
    PushColor(Color),
    PopColor,
    Color(Color),
    Paper(f64, f64),
    Picture {
        file: String,
        /// From 0.
        page: usize,
        place: Place,
    },
    /// Changes nothing that is seen, or nothing known.
    Quiet,
    /// Left out, and what it would have been.
    Unknown(&'static str),
}

/// How a picture is set at the current point.
#[derive(Debug, PartialEq)]
pub(super) struct Place {
    /// The part of the picture that sits at the point and has the size
    /// given, from the picture's lower left; the whole if not given.
    pub bounds: Option<[f32; 4]>,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub scale: (f32, f32),
    /// Counterclockwise, in degrees.
    pub turn: f32,
    pub offset: (f32, f32),
}

impl Default for Place {
    fn default() -> Self {
        Self {
            bounds: None,
            width: None,
            height: None,
            scale: (1.0, 1.0),
            turn: 0.0,
            offset: (0.0, 0.0),
        }
    }
}

impl Place {
    /// Where the whole picture of `size` goes, from the current point; down
    /// is positive.
    pub(super) fn area(&self, size: (f32, f32)) -> Rect {
        let [x0, y0, x1, y1] = self.bounds.unwrap_or([0.0, 0.0, size.0, size.1]);
        let (across, up) = ((x1 - x0).max(0.001), (y1 - y0).max(0.001));
        let (sx, sy) = match (self.width, self.height) {
            (Some(width), Some(height)) => (width / across, height / up),
            (Some(width), None) => (width / across, width / across),
            (None, Some(height)) => (height / up, height / up),
            (None, None) => (1.0, 1.0),
        };
        let (sx, sy) = (sx * self.scale.0, sy * self.scale.1);
        Rect {
            x: self.offset.0 - x0 * sx,
            y: y0 * sy - self.offset.1 - size.1 * sy,
            width: size.0 * sx,
            height: size.1 * sy,
        }
    }
}

pub(super) fn read(text: &[u8]) -> Special {
    let text = String::from_utf8_lossy(text);
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    if let Some(size) = lower.strip_prefix("papersize=") {
        let mut sides = size.split(',').map(|side| length(side.trim()));
        let good = |side: &f64| (1.0..=MAX_SIDE).contains(side);
        let mut side = || sides.next().flatten().filter(good);
        return match (side(), side()) {
            (Some(width), Some(height)) => Special::Paper(width, height),
            _ => Special::Quiet,
        };
    }
    if lower.starts_with("psfile=") {
        return ps_file(text);
    }
    if ["\"", "ps:", "pst:"]
        .iter()
        .any(|start| lower.starts_with(start))
    {
        return Special::Unknown("PostScript drawings");
    }
    if ["pn ", "pa ", "fp", "ip", "da ", "dt ", "sp", "ar ", "ia "]
        .iter()
        .any(|start| lower.starts_with(start))
    {
        return Special::Unknown("tpic drawings");
    }
    if lower.starts_with("em:") {
        return Special::Unknown("emTeX drawings");
    }

    let words = words(text);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["color", "push", color @ ..] => Special::PushColor(color_of(color)),
        ["color", "pop", ..] => Special::PopColor,
        ["color", color @ ..] => Special::Color(color_of(color)),
        // A blank may follow the colon.
        ["pdf:", command, rest @ ..] => pdf(command, rest),
        [first, rest @ ..] => match first.strip_prefix("pdf:") {
            Some(command) => pdf(command, rest),
            None => Special::Quiet,
        },
        [] => Special::Quiet,
    }
}

fn pdf(command: &str, rest: &[&str]) -> Special {
    match command {
        "epdf" | "image" => pdf_picture(rest),
        "bc" | "bcolor" | "begincolor" => Special::PushColor(pdf_color(rest)),
        "ec" | "ecolor" | "endcolor" => Special::PopColor,
        "content" | "literal" | "code" | "bcontent" | "btrans" | "bt" | "begintransform" => {
            Special::Unknown("PDF drawings")
        }
        _ => Special::Quiet,
    }
}

/// Words, where `(…)`, `"…"` and `[…]` hold together.
fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut inside = None;
    for character in text.chars() {
        match (inside, character) {
            (Some(end), _) if character == end => inside = None,
            (None, '(') => inside = Some(')'),
            (None, '[') => inside = Some(']'),
            (None, '"') => inside = Some('"'),
            (None, _) if character.is_whitespace() => words.push(std::mem::take(&mut word)),
            _ => word.push(character),
        }
    }
    words.push(word);
    words.retain(|word| !word.is_empty());
    words
}

/// A length in points of PDF.
fn length(text: &str) -> Option<f64> {
    let end = text
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let unit = unit.strip_prefix("true").unwrap_or(unit);
    let points = match unit.trim() {
        "" | "bp" => 1.0,
        "pt" => 72.0 / 72.27,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "pc" => 12.0 * 72.0 / 72.27,
        "sp" => 72.0 / 72.27 / 65536.0,
        _ => return None,
    };
    let value = number.trim().parse::<f64>().ok()? * points;
    value.is_finite().then_some(value)
}

fn number(text: &str) -> Option<f32> {
    text.parse().ok().filter(|number: &f32| number.is_finite())
}

fn numbers<const N: usize>(words: &[&str]) -> Option<[f32; N]> {
    let mut found = [0.0; N];
    for (slot, word) in found.iter_mut().zip(words.get(..N)?) {
        *slot = number(word)?;
    }
    Some(found)
}

fn cmyk([c, m, y, k]: [f32; 4]) -> Color {
    let left = |ink: f32| (1.0 - ink) * (1.0 - k);
    Color::rgb(left(c), left(m), left(y))
}

/// A color as dvips has it: a model and its numbers, or a name.
fn color_of(words: &[&str]) -> Color {
    let color = match words {
        ["rgb", rest @ ..] => numbers(rest).map(|[r, g, b]| Color::rgb(r, g, b)),
        ["gray", rest @ ..] => numbers(rest).map(|[gray]| Color::rgb(gray, gray, gray)),
        ["cmyk", rest @ ..] => numbers(rest).map(cmyk),
        ["hsb", rest @ ..] => numbers(rest).map(|[hue, saturation, bright]| {
            let part = |shift: f32| {
                let k = (shift + hue * 6.0).rem_euclid(6.0);
                bright * (1.0 - saturation * k.min(4.0 - k).clamp(0.0, 1.0))
            };
            Color::rgb(part(5.0), part(3.0), part(1.0))
        }),
        [name, ..] => NAMED
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, ink)| cmyk(ink.map(|percent| f32::from(percent) / 100.0))),
        [] => None,
    };
    color.unwrap_or(Color::BLACK)
}

/// A color as dvipdfmx has it: the count of numbers says which model.
fn pdf_color(words: &[&str]) -> Color {
    let words: Vec<&str> = words
        .iter()
        .flat_map(|word| word.split_whitespace())
        .collect();
    if let Some(ink) = numbers::<4>(&words) {
        cmyk(ink)
    } else if let Some([r, g, b]) = numbers::<3>(&words) {
        Color::rgb(r, g, b)
    } else if let Some([gray]) = numbers::<1>(&words) {
        Color::rgb(gray, gray, gray)
    } else {
        color_of(&words)
    }
}

/// The names most used of those dvips knows, in percent of ink.
const NAMED: [(&str, [u8; 4]); 24] = [
    ("Black", [0, 0, 0, 100]),
    ("White", [0, 0, 0, 0]),
    ("Gray", [0, 0, 0, 50]),
    ("Red", [0, 100, 100, 0]),
    ("Green", [100, 0, 100, 0]),
    ("Blue", [100, 100, 0, 0]),
    ("Cyan", [100, 0, 0, 0]),
    ("Magenta", [0, 100, 0, 0]),
    ("Yellow", [0, 0, 100, 0]),
    ("Orange", [0, 61, 87, 0]),
    ("Brown", [0, 81, 100, 60]),
    ("Purple", [45, 86, 0, 0]),
    ("Violet", [79, 88, 0, 0]),
    ("Maroon", [0, 87, 68, 32]),
    ("BrickRed", [0, 89, 94, 28]),
    ("RedOrange", [0, 77, 87, 0]),
    ("NavyBlue", [94, 54, 0, 0]),
    ("RoyalBlue", [100, 50, 0, 0]),
    ("MidnightBlue", [98, 13, 0, 43]),
    ("ForestGreen", [91, 0, 88, 12]),
    ("OliveGreen", [64, 0, 95, 40]),
    ("Turquoise", [85, 0, 20, 0]),
    ("Pink", [0, 63, 0, 0]),
    ("Goldenrod", [0, 10, 84, 0]),
];

/// `PSfile="a.eps" llx=0 lly=0 urx=100 ury=80 rwi=1000`, for dvips.
fn ps_file(text: &str) -> Special {
    let mut place = Place::default();
    let mut bounds = [None; 4];
    let mut file = String::new();
    for word in words(text) {
        let (key, value) = word.split_once('=').unwrap_or((&word, ""));
        let number = number(value);
        match key.to_ascii_lowercase().as_str() {
            "psfile" => file = value.to_owned(),
            "llx" => bounds[0] = number,
            "lly" => bounds[1] = number,
            "urx" => bounds[2] = number,
            "ury" => bounds[3] = number,
            // Tenths of a point.
            "rwi" => place.width = number.map(|tenths| tenths / 10.0),
            "rhi" => place.height = number.map(|tenths| tenths / 10.0),
            "hscale" => place.scale.0 = number.unwrap_or(100.0) / 100.0,
            "vscale" => place.scale.1 = number.unwrap_or(100.0) / 100.0,
            "hoffset" => place.offset.0 = number.unwrap_or_default(),
            "voffset" => place.offset.1 = number.unwrap_or_default(),
            "angle" => place.turn = number.unwrap_or_default(),
            _ => {}
        }
    }
    if let [Some(x0), Some(y0), Some(x1), Some(y1)] = bounds {
        // They are the file's own, to which it is cropped already.
        place.bounds = Some([0.0, 0.0, x1 - x0, y1 - y0]);
    }
    match file.as_str() {
        "" => Special::Quiet,
        // A command to run, in old files.
        command if command.starts_with('`') => Special::Unknown("pictures made by programs"),
        _ => Special::Picture {
            file,
            page: 0,
            place,
        },
    }
}

/// `pdf:epdf page 1 bbox 0 0 51 51 width 51pt (a.pdf)`, for dvipdfmx.
fn pdf_picture(words: &[&str]) -> Special {
    let mut place = Place::default();
    let mut file = None;
    let mut page = 0;
    let mut rest = words;
    while let Some((word, after)) = rest.split_first() {
        let value = after.first().copied().unwrap_or_default();
        let points = || length(value).map(|points| points as f32);
        let share = || number(value).unwrap_or(1.0);
        let mut taken = 1;
        match *word {
            "page" => page = value.parse::<usize>().unwrap_or(1).saturating_sub(1),
            "bbox" => {
                place.bounds = numbers(after);
                taken = 4;
            }
            "width" => place.width = points(),
            "height" => place.height = points(),
            "scale" => place.scale = (share(), share()),
            "xscale" => place.scale.0 = share(),
            "yscale" => place.scale.1 = share(),
            "rotate" => place.turn = number(value).unwrap_or_default(),
            "depth" | "clip" | "pagebox" => {}
            name => {
                taken = 0;
                // A name with `@` is for using the picture again.
                if !name.starts_with('@') {
                    file.get_or_insert(name.to_owned());
                }
            }
        }
        rest = after.get(taken..).unwrap_or_default();
    }
    match file {
        Some(file) => Special::Picture { file, page, place },
        None => Special::Quiet,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_come_in_several_ways() {
        for text in [
            "color push rgb 1 0 0",
            "color push cmyk 0 1 1 0",
            "color push hsb 0 1 1",
            "color push  Red",
            "pdf:bc [1 0 0]",
        ] {
            let Special::PushColor(color) = read(text.as_bytes()) else {
                panic!("{text}")
            };
            assert_eq!(color, Color::rgb(1.0, 0.0, 0.0), "{text}");
        }
        assert!(matches!(read(b"color pop"), Special::PopColor));
        let paper = read(b"papersize=8.5in,11in");
        assert!(matches!(paper, Special::Paper(612.0, 792.0)));
    }

    #[test]
    fn pictures_are_placed_by_width() {
        let twice = Rect {
            x: 0.0,
            y: -100.0,
            width: 200.0,
            height: 100.0,
        };
        for (text, name, number) in [
            (
                "PSfile=\"a b.eps\" llx=10 lly=20 urx=110 ury=70 rwi=2000",
                "a b.eps",
                0,
            ),
            (
                "pdf:epdf page 3 pagebox cropbox bbox 0 0 100 50 clip 0 width 200bp (c.pdf) ",
                "c.pdf",
                2,
            ),
        ] {
            let Special::Picture { file, page, place } = read(text.as_bytes()) else {
                panic!("{text}")
            };
            assert_eq!((file.as_str(), page), (name, number));
            assert_eq!(place.area((100.0, 50.0)), twice, "{text}");
        }
    }
}
