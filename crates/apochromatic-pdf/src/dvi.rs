//! DVI, what TeX writes for a printer driver: characters of fonts it only
//! names, rules, and `special` notes to the driver for color and pictures.
//!
//! Written from the description of the format in Knuth's `dvitype`, and the
//! manuals of dvips and dvipdfmx for the notes. Vertical text is pTeX's.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use apochromatic_office::pdf::{Canvas, Pdf};
use apochromatic_office::types::{Affine, Color, Paint, Path as Outline};
use apochromatic_office::{Properties, Rect};

use crate::engine::{Document, Error, Result};
use crate::made_pages::{MadeDocument, MadePage, PageSource};

mod encodings;
mod fonts;
mod pictures;
mod specials;

use fonts::{Shape, TexFont};
use pictures::{Pictures, Source};
use specials::{Place, Special};

const MAX_DEPTH: usize = 10_000;
const MAX_COLORS: usize = 1_000;
const MAX_PAGES: usize = 100_000;
/// TeX puts the origin one inch from the top left of the paper.
const MARGIN: f64 = 72.0;
const A4: (f64, f64) = (595.28, 841.89);
const LETTER: (f64, f64) = (612.0, 792.0);
const MAX_SIDE: f64 = 14_400.0;

pub(crate) fn open(path: &Path, head: &[u8]) -> Result<Option<Box<dyn Document>>> {
    // The first command, and the version.
    let (Some(247), Some(version @ 2..=7)) = (head.first(), head.get(1)) else {
        return Ok(None);
    };
    if *version > 3 {
        return Err(Error::Open("this is a file for XeTeX's own driver".into()));
    }
    let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
    let source = Dvi::open(bytes, path.parent())?;
    Ok(Some(Box::new(MadeDocument::new(source)?)))
}

/// Where a page starts, and what holds from the pages before it.
struct Start {
    at: usize,
    number: i32,
    colors: Rc<Vec<Color>>,
}

struct FontNote {
    name: String,
    /// In the units of the file.
    size: f64,
}

struct Dvi {
    bytes: Vec<u8>,
    format: String,
    /// Points in one unit.
    unit: f64,
    size: (f64, f64),
    pages: Vec<Start>,
    notes: BTreeMap<u32, FontNote>,
    fonts: HashMap<u32, TexFont>,
    pictures: Pictures,
    properties: Properties,
}

/// The commands of the file, one after the other.
struct Commands<'a> {
    bytes: &'a [u8],
    at: usize,
}

enum Command<'a> {
    Character {
        code: u32,
        moves: bool,
    },
    Rule {
        height: i64,
        width: i64,
        moves: bool,
    },
    Page {
        number: i32,
    },
    PageEnd,
    Push,
    Pop,
    Right(i64),
    Down(i64),
    /// Moves by what was last given for `w`, `x`, `y` or `z`, after giving
    /// it anew if there is a number.
    Again {
        slot: usize,
        by: Option<i64>,
    },
    Font(u32),
    Special(&'a [u8]),
    FontNote {
        number: u32,
        size: i64,
        name: &'a [u8],
    },
    /// Whether text runs down from here on.
    Direction(bool),
    Nothing,
    End,
}

impl<'a> Commands<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let taken = self.bytes.get(self.at..self.at.checked_add(count)?)?;
        self.at += count;
        Some(taken)
    }

    fn unsigned(&mut self, count: usize) -> Option<u32> {
        let bytes = self.take(count)?.iter();
        Some(bytes.fold(0, |sum, byte| sum << 8 | u32::from(*byte)))
    }

    fn signed(&mut self, count: usize) -> Option<i64> {
        let shift = 32 - 8 * count as u32;
        Some(i64::from((self.unsigned(count)? << shift) as i32 >> shift))
    }

    /// `None` where the file is cut short or makes no sense.
    fn next(&mut self) -> Option<Command<'a>> {
        let code = self.unsigned(1)?;
        // Commands come in fours, with numbers of one to four bytes.
        let many = |first: u32| (code - first + 1) as usize;
        Some(match code {
            0..=127 => Command::Character { code, moves: true },
            128..=131 => Command::Character {
                code: self.unsigned(many(128))?,
                moves: true,
            },
            132 | 137 => Command::Rule {
                height: self.signed(4)?,
                width: self.signed(4)?,
                moves: code == 132,
            },
            133..=136 => Command::Character {
                code: self.unsigned(many(133))?,
                moves: false,
            },
            139 => {
                let number = self.signed(4)? as i32;
                self.take(40)?;
                Command::Page { number }
            }
            138 => Command::Nothing,
            140 => Command::PageEnd,
            141 => Command::Push,
            142 => Command::Pop,
            143..=146 => Command::Right(self.signed(many(143))?),
            157..=160 => Command::Down(self.signed(many(157))?),
            147..=156 | 161..=170 => {
                let (slot, first) = match code {
                    147..=151 => (0, 147),
                    152..=156 => (1, 152),
                    161..=165 => (2, 161),
                    _ => (3, 166),
                };
                let by = match code - first {
                    0 => None,
                    count => Some(self.signed(count as usize)?),
                };
                Command::Again { slot, by }
            }
            171..=234 => Command::Font(code - 171),
            235..=238 => Command::Font(self.unsigned(many(235))?),
            239..=242 => {
                let length = self.unsigned(many(239))? as usize;
                Command::Special(self.take(length)?)
            }
            243..=246 => {
                let number = self.unsigned(many(243))?;
                self.take(4)?;
                let size = self.signed(4)?;
                self.take(4)?;
                let length = self.unsigned(1)? as usize + self.unsigned(1)? as usize;
                Command::FontNote {
                    number,
                    size,
                    name: self.take(length)?,
                }
            }
            248 => Command::End,
            255 => Command::Direction(self.unsigned(1)? == 1),
            _ => return None,
        })
    }
}

impl Dvi {
    fn open(bytes: Vec<u8>, folder: Option<&Path>) -> Result<Self> {
        let damaged = || Error::Open("the DVI file is damaged".into());
        let mut commands = Commands {
            bytes: &bytes,
            at: 2,
        };
        let mut number = |count| commands.unsigned(count).ok_or_else(damaged);
        let (numerator, denominator, magnification) = (number(4)?, number(4)?, number(4)?);
        let length = number(1)?;
        let comment = commands.take(length as usize).ok_or_else(damaged)?;
        // The numbers give tenths of a micrometer.
        let unit = f64::from(numerator) / f64::from(denominator) * f64::from(magnification)
            / 1000.0
            / 254_000.0
            * 72.0;
        if !(1.0e-9..1.0e3).contains(&unit) {
            return Err(damaged());
        }
        let created = created(comment);

        let mut pages: Vec<Start> = Vec::new();
        let mut notes = BTreeMap::new();
        let mut used = BTreeSet::new();
        let mut colors = Rc::new(Vec::new());
        let mut paper = None;
        let mut left_out = BTreeSet::new();
        let mut whole = false;
        let mut font = None;
        while let Some(command) = commands.next() {
            match command {
                Command::Page { number } if pages.len() < MAX_PAGES => pages.push(Start {
                    at: commands.at,
                    number,
                    colors: Rc::clone(&colors),
                }),
                Command::FontNote { number, size, name } => {
                    notes.entry(number).or_insert_with(|| FontNote {
                        name: String::from_utf8_lossy(name).into_owned(),
                        size: size as f64,
                    });
                }
                Command::Font(number) => font = Some(number),
                Command::Character { .. } => used.extend(font.take()),
                Command::Special(text) => match specials::read(text) {
                    Special::Paper(width, height) => paper = paper.or(Some((width, height))),
                    Special::Unknown(kind) => {
                        left_out.insert(kind);
                    }
                    special => recolor(&mut colors, &special),
                },
                Command::End => {
                    whole = true;
                    break;
                }
                _ => {}
            }
        }
        if pages.is_empty() {
            return Err(damaged());
        }
        // After the pages: where the last starts, the units again, then the
        // height and width of the largest page.
        let mut extent = (0.0, 0.0);
        if whole && commands.take(16).is_some() {
            let mut length = || commands.signed(4).unwrap_or_default() as f64 * unit;
            let height = length();
            extent = (length(), height);
        }

        let mut fonts = HashMap::new();
        let mut replaced = BTreeSet::new();
        for number in used {
            if let Some(note) = notes.get(&number) {
                let font = fonts::load(&note.name);
                if font.replaced {
                    replaced.insert(note.name.as_str());
                }
                fonts.insert(number, font);
            }
        }
        let list = |names: BTreeSet<&str>| names.into_iter().collect::<Vec<_>>().join(", ");
        let mut format = String::from("DVI");
        if !replaced.is_empty() {
            format += ", replaced fonts: ";
            format += &list(replaced);
        }
        if !left_out.is_empty() {
            format += ", without its ";
            format += &list(left_out);
        }
        if !whole {
            format += ", cut short";
        }
        Ok(Self {
            unit,
            size: paper.unwrap_or_else(|| paper_for(extent)),
            format,
            pages,
            notes,
            fonts,
            pictures: Pictures::new(folder.map(PathBuf::from)),
            properties: Properties {
                created,
                application: "TeX".into(),
                ..Properties::default()
            },
            bytes,
        })
    }

    /// Draws a page into `pdf`. `placed` gathers the pictures on it.
    fn draw(&self, page: usize, pdf: &mut Pdf, placed: &mut BTreeMap<String, Source>) {
        let start = &self.pages[page];
        let mut pen = Pen {
            dvi: self,
            canvas: pdf.page(self.size.0 as f32, self.size.1 as f32),
            colors: Rc::clone(&start.colors),
            state: State::default(),
            stack: Vec::new(),
            font: None,
            line: Vec::new(),
        };
        let mut commands = Commands {
            bytes: &self.bytes,
            at: start.at,
        };
        while let Some(command) = commands.next() {
            match command {
                Command::Character { code, moves } => pen.character(code, moves),
                Command::Rule {
                    height,
                    width,
                    moves,
                } => pen.rule(height, width, moves),
                Command::PageEnd | Command::Page { .. } | Command::End => break,
                Command::Push if pen.stack.len() < MAX_DEPTH => pen.stack.push(pen.state),
                Command::Pop => pen.state = pen.stack.pop().unwrap_or(pen.state),
                Command::Right(by) => pen.advance(by),
                Command::Down(by) => pen.descend(by),
                Command::Again { slot, by } => {
                    let by = by.unwrap_or(pen.state.again[slot]);
                    pen.state.again[slot] = by;
                    if slot < 2 {
                        pen.advance(by);
                    } else {
                        pen.descend(by);
                    }
                }
                Command::Font(number) => {
                    pen.flush();
                    pen.font = Some(number);
                }
                Command::Direction(down) => {
                    pen.flush();
                    pen.state.down = down;
                }
                Command::Special(text) => {
                    pen.flush();
                    match specials::read(text) {
                        Special::Picture { file, page, place } => {
                            if let Some(source) = self.pictures.find(&file, page) {
                                pen.picture(pdf, source, &place, placed);
                            }
                        }
                        special => recolor(&mut pen.colors, &special),
                    }
                }
                Command::Push | Command::FontNote { .. } | Command::Nothing => {}
            }
        }
        pen.flush();
        pdf.finish_page(pen.canvas, &[]);
    }

    fn made(&self, pages: &[usize], compress: bool) -> apochromatic_office::Result<Vec<u8>> {
        let mut pdf = Pdf::new();
        let mut placed = BTreeMap::new();
        for page in pages {
            self.draw(*page, &mut pdf, &mut placed);
        }
        let bytes = pdf.finish(compress);
        if placed.is_empty() {
            return Ok(bytes);
        }
        pictures::insert(&bytes, &placed, compress)
            .map_err(|error| apochromatic_office::Error::Invalid(error.to_string()))
    }
}

/// The paper for pages up to `width` by `height`, where nothing says what it
/// was: A4, or letter for text as wide as TeX sets it on that.
fn paper_for((width, height): (f64, f64)) -> (f64, f64) {
    let (width, height) = (width + 2.0 * MARGIN, height + 1.5 * MARGIN);
    let fits = |paper: (f64, f64)| width < paper.0 + 1.0 && height < paper.1 + 1.0;
    if fits(A4) {
        A4
    } else if fits(LETTER) {
        LETTER
    } else {
        (width.clamp(A4.0, MAX_SIDE), height.clamp(A4.1, MAX_SIDE))
    }
}

/// ` TeX output 2012.09.08:2123` as a date.
fn created(comment: &[u8]) -> String {
    let digits: String = (comment.iter().filter(|byte| byte.is_ascii_digit()))
        .map(|byte| char::from(*byte))
        .collect();
    if digits.len() != 12 || !comment.starts_with(b" TeX output") {
        return String::new();
    }
    format!(
        "{}-{}-{}T{}:{}:00Z",
        &digits[..4],
        &digits[4..6],
        &digits[6..8],
        &digits[8..10],
        &digits[10..]
    )
}

fn recolor(colors: &mut Rc<Vec<Color>>, special: &Special) {
    match special {
        Special::PushColor(color) if colors.len() < MAX_COLORS => {
            Rc::make_mut(colors).push(*color);
        }
        Special::PopColor => {
            Rc::make_mut(colors).pop();
        }
        Special::Color(color) => *colors = Rc::new(vec![*color]),
        _ => {}
    }
}

#[derive(Clone, Copy, Default)]
struct State {
    h: i64,
    v: i64,
    again: [i64; 4],
    /// Text runs down the page, and lines go from right to left.
    down: bool,
}

struct Pen<'a> {
    dvi: &'a Dvi,
    canvas: Canvas,
    colors: Rc<Vec<Color>>,
    state: State,
    stack: Vec<State>,
    font: Option<u32>,
    /// Characters of one font on one line that are not drawn yet.
    line: Vec<(State, u8)>,
}

impl<'a> Pen<'a> {
    fn color(&self) -> Color {
        self.colors.last().copied().unwrap_or(Color::BLACK)
    }

    fn advance(&mut self, by: i64) {
        let along = if self.state.down {
            &mut self.state.v
        } else {
            &mut self.state.h
        };
        *along = along.saturating_add(by);
    }

    fn descend(&mut self, by: i64) {
        if self.state.down {
            self.state.h = self.state.h.saturating_sub(by);
        } else {
            self.state.v = self.state.v.saturating_add(by);
        }
    }

    fn place(&self, state: &State) -> (f32, f32) {
        let on_paper = |along: i64| (along as f64 * self.dvi.unit + MARGIN) as f32;
        (on_paper(state.h), on_paper(state.v))
    }

    fn rule(&mut self, height: i64, width: i64, moves: bool) {
        self.flush();
        let (x, y) = self.place(&self.state);
        let long = |length: i64| (length as f64 * self.dvi.unit) as f32;
        let (across, up) = (long(width), long(height));
        if across > 0.0 && up > 0.0 {
            let rect = if self.state.down {
                Rect {
                    x,
                    y,
                    width: up,
                    height: across,
                }
            } else {
                Rect {
                    x,
                    y: y - up,
                    width: across,
                    height: up,
                }
            };
            let paint = Paint::Solid(self.color());
            self.canvas.fill(&Outline::rect(rect), &paint, false);
        }
        if moves {
            self.advance(width);
        }
    }

    /// The font in use, and its size in the file's units.
    fn current(&self) -> Option<(&'a TexFont, f64)> {
        let number = self.font?;
        Some((
            self.dvi.fonts.get(&number)?,
            self.dvi.notes.get(&number)?.size,
        ))
    }

    fn character(&mut self, code: u32, moves: bool) {
        let Some((font, size)) = self.current() else {
            return;
        };
        let points = (size * self.dvi.unit) as f32;
        if !(0.01..=5000.0).contains(&points) {
            return;
        }
        let byte = u8::try_from(code).ok();
        // How far the character reaches, as a share of the size.
        let share = match (&font.shape, byte) {
            (Shape::Outlines(outlines), Some(byte)) => {
                let same_line = self.line.last().is_none_or(|(last, _)| {
                    !last.down && !self.state.down && last.v == self.state.v
                });
                if !same_line {
                    self.flush();
                }
                self.line.push((self.state, byte));
                outlines.widths[usize::from(byte)]
            }
            (
                Shape::Installed {
                    encoding,
                    look,
                    style,
                    widths,
                },
                Some(byte),
            ) => {
                let share = widths.as_ref().map(|widths| widths[usize::from(byte)]);
                let drawn = encoding.character(byte).and_then(|character| {
                    let (face, glyph) = fonts::installed(*look, *style, character)?;
                    // A wider letter is made to fit its place.
                    let fit = share.map_or(1.0, |share| share / glyph.advance);
                    let fit = if fit.is_nan() { 1.0 } else { fit };
                    let (x, y) = self.place(&self.state);
                    let turn = if self.state.down { 90.0 } else { 0.0 };
                    let transform = Affine::scale(fit.clamp(0.6, 1.0), 1.0)
                        .then(Affine::rotate(turn))
                        .then(Affine::translate(x, y));
                    let (text, color) = (character.to_string(), self.color());
                    self.canvas.save();
                    self.canvas.transform(transform);
                    self.canvas
                        .glyphs(&face, points, 0.0, 0.0, &[glyph], &text, color);
                    self.canvas.restore();
                    Some(glyph.advance)
                });
                share.or(drawn).unwrap_or_default()
            }
            (Shape::Japanese(japanese), _) => {
                let character = if japanese.unicode {
                    char::from_u32(code)
                } else {
                    encodings::japanese(code)
                };
                let Some(character) = character else {
                    return;
                };
                self.japanese(*japanese, character, points)
            }
            _ => return,
        };
        if moves {
            self.advance((f64::from(share) * size).round() as i64);
        }
    }

    /// Draws a character and gives its width as a share of the size.
    fn japanese(&mut self, font: fonts::Japanese, character: char, points: f32) -> f32 {
        // TeX sets signs with an empty half in half the width.
        let (width, shift) = match character {
            _ if !font.half_signs => (1.0, 0.0),
            '‘' | '“' | '（' | '〔' | '［' | '｛' | '〈' | '《' | '「' | '『' | '【' => {
                (0.5, -0.5)
            }
            '’' | '”' | '）' | '〕' | '］' | '｝' | '〉' | '》' | '」' | '』' | '】' | '、'
            | '，' | '。' | '．' => (0.5, 0.0),
            '・' | '：' | '；' => (0.5, -0.25),
            _ => (1.0, 0.0),
        };
        let drawn = if font.down {
            encodings::upright(character)
        } else {
            character
        };
        let found = fonts::installed_japanese(font.gothic, drawn)
            .or_else(|| fonts::installed_japanese(font.gothic, character));
        if let Some((face, glyph)) = found {
            let (x, y) = self.place(&self.state);
            let size = points * font.em;
            let (x, y) = if self.state.down {
                // The line runs through the middle of the characters.
                (x - size / 2.0, y + size * (0.88 + shift))
            } else {
                (x + size * shift, y)
            };
            let (text, color) = (character.to_string(), self.color());
            self.canvas
                .glyphs(&face, size, x, y, &[glyph], &text, color);
        }
        width * font.em
    }

    /// Draws the characters kept.
    fn flush(&mut self) {
        let line = std::mem::take(&mut self.line);
        let Some((first, _)) = line.first() else {
            return;
        };
        let Some((
            TexFont {
                shape: Shape::Outlines(font),
                ..
            },
            size,
        )) = self.current()
        else {
            return;
        };
        let size = (size * self.dvi.unit) as f32;
        let (x, y) = self.place(first);
        let turn = if first.down { 90.0 } else { 0.0 };
        let codes: Vec<_> = (line.iter())
            .map(|(state, code)| (self.place(state).0 - x, *code))
            .collect();
        let color = self.color();
        self.canvas.save();
        self.canvas
            .transform(Affine::rotate(turn).then(Affine::translate(x, y)));
        self.canvas.codes(font, size, 0.0, &codes, color);
        self.canvas.restore();
    }

    fn picture(
        &mut self,
        pdf: &mut Pdf,
        source: Source,
        place: &Place,
        placed: &mut BTreeMap<String, Source>,
    ) {
        let Some(picture) = pictures::stand_in(pdf, &source) else {
            return;
        };
        let (x, y) = self.place(&self.state);
        self.canvas.save();
        self.canvas
            .transform(Affine::rotate(-place.turn).then(Affine::translate(x, y)));
        self.canvas.picture(picture, place.area(source.size), 1.0);
        self.canvas.restore();
        placed.insert(picture.name(), source);
    }
}

impl PageSource for Dvi {
    fn format(&self) -> &str {
        &self.format
    }

    fn count(&self) -> usize {
        self.pages.len()
    }

    fn size(&self, _page: usize) -> (f32, f32) {
        (self.size.0 as f32, self.size.1 as f32)
    }

    fn page(&self, page: usize) -> apochromatic_office::Result<MadePage> {
        Ok(MadePage {
            pdf: self.made(&[page], false)?,
            links: Vec::new(),
            settled: true,
        })
    }

    fn pdf(&self, pages: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
        self.made(pages, true)
    }

    fn properties(&self) -> Properties {
        self.properties.clone()
    }

    fn label(&self, page: usize) -> Option<String> {
        let number = self.pages.get(page)?.number;
        // A title page is 0, and pages without numbers all are.
        (number > 0 && number as usize != page + 1).then(|| number.to_string())
    }
}

#[cfg(test)]
mod tests;
