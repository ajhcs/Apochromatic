//! SPSS portable files, `.por`: lines of 80 characters, whose ends mean
//! nothing, with numbers written to the base 30. Written after the
//! description in PSPP's documentation.
//!
//! Such a file can only be read from the front, so marks are kept.

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use super::variable::{Format, Labels, Variable, key, trimmed};
use crate::encoding::Text;
use crate::marks::{Marks, Walk};
use crate::records::{RecordSheet, Records};
use crate::source::Source;
use crate::values::name_of;
use crate::{Cancel, Count, Error, Field, Kind, NamedSheet, Result, Row};

const LINE: u8 = 80;
/// Bytes read at a time.
const CHUNK: usize = 64 << 10;
/// Values between marks, which take about a millisecond to pass.
const EVERY: u64 = if cfg!(test) { 100 } else { 1 << 15 };
/// More than SPSS allows for a text or a row.
const MAX_TEXT: usize = 1 << 16;
const MAX_WIDTH: usize = 64 << 20;

/// The characters whose places in the file's own table begin at 64, as far as
/// they are ASCII. A `\0` is one that is not.
pub(super) const CHARACTERS: &[u8] =
    b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz \
.<(+|&[]!$*);^-/|,%_>?`:\0@'=\"\0\0\0\0\0\0~\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0{}\\";

/// Opens an SPSS portable file, which holds one sheet.
pub fn open_por(path: &Path) -> Result<Vec<NamedSheet>> {
    let sheet = RecordSheet::new(Por::open(Source::open(path)?)?);
    Ok(vec![NamedSheet {
        name: name_of(path),
        sheet: Arc::new(sheet),
    }])
}

struct Por {
    source: Source,
    table: Box<[u8; 256]>,
    variables: Vec<Variable>,
    /// Bytes of a row once it is read, and the fewest it can have in the file.
    width: usize,
    marks: Marks<Place>,
}

fn damaged(what: &str) -> Error {
    Error::Damaged(format!("the SPSS portable file is damaged: {what}"))
}

/// A place in the file and how far into its line that is.
#[derive(Debug, Clone, Copy)]
struct Place {
    at: u64,
    column: u8,
}

/// The characters of the file without the ends of lines.
struct Stream<'a> {
    source: &'a Source,
    bytes: Vec<u8>,
    /// Where `bytes` begins, and the next one in it.
    start: u64,
    next: usize,
    column: u8,
}

impl<'a> Stream<'a> {
    fn new(source: &'a Source, place: Place) -> Self {
        Self {
            source,
            bytes: Vec::new(),
            start: place.at,
            next: 0,
            column: place.column,
        }
    }

    fn place(&self) -> Place {
        Place {
            at: self.start + self.next as u64,
            column: self.column,
        }
    }

    fn peek(&mut self) -> Result<Option<u8>> {
        if self.next == self.bytes.len() {
            self.start += self.next as u64;
            self.next = 0;
            self.bytes.resize(CHUNK, 0);
            let size = self.source.read_at(self.start, &mut self.bytes)?;
            self.bytes.truncate(size);
        }
        Ok(self.bytes.get(self.next).copied())
    }

    /// Passes the end of a line, if that is what comes next.
    fn end_of_line(&mut self) -> Result<()> {
        if self.peek()? == Some(b'\r') {
            self.next += 1;
        }
        if self.peek()? == Some(b'\n') {
            self.next += 1;
        }
        Ok(())
    }

    /// The next character, or none at the end of the file.
    fn byte(&mut self) -> Result<Option<u8>> {
        if self.column == LINE {
            self.end_of_line()?;
            self.column = 0;
        }
        let Some(byte) = self.peek()? else {
            return Ok(None);
        };
        self.column += 1;
        // Spaces at the end of a line may have been lost.
        if matches!(byte, b'\r' | b'\n') {
            return Ok(Some(b' '));
        }
        self.next += 1;
        Ok(Some(byte))
    }
}

/// Reads numbers and texts.
struct Reader<'a> {
    stream: Stream<'a>,
    table: &'a [u8; 256],
}

impl Reader<'_> {
    fn byte(&mut self) -> Result<u8> {
        let byte = self.stream.byte()?;
        let byte = byte.ok_or_else(|| damaged("it ends too early"))?;
        Ok(self.table[usize::from(byte)])
    }

    /// A number whose first character is `first`; none for a missing one.
    fn number_from(&mut self, mut first: u8) -> Result<Option<f64>> {
        // Some programs put spaces before a number.
        while first == b' ' {
            first = self.byte()?;
        }
        if first == b'*' {
            self.byte()?;
            return Ok(None);
        }
        let wrong = || damaged("a number is written wrongly");
        let digit = |byte: u8| match byte {
            b'0'..=b'9' => Some(u32::from(byte - b'0')),
            b'A'..=b'T' => Some(u32::from(byte - b'A') + 10),
            _ => None,
        };
        let negative = first == b'-';
        let mut byte = if negative { self.byte()? } else { first };
        // Exact as long as it fits, which is more than a 64-bit float holds.
        let (mut mantissa, mut power) = (0_u128, 0_i32);
        let (mut fraction, mut any) = (false, false);
        loop {
            if let Some(digit) = digit(byte) {
                any = true;
                if mantissa < 1 << 120 {
                    mantissa = mantissa * 30 + u128::from(digit);
                    power -= i32::from(fraction);
                } else {
                    power = power.saturating_add(i32::from(!fraction));
                }
            } else if byte == b'.' && !fraction {
                fraction = true;
            } else {
                break;
            }
            byte = self.byte()?;
        }
        if !any {
            return Err(wrong());
        }
        if let b'+' | b'-' = byte {
            let sign = if byte == b'-' { -1 } else { 1 };
            let mut exponent = 0_i32;
            byte = self.byte()?;
            while let Some(digit) = digit(byte) {
                exponent = (exponent * 30 + digit as i32).min(10_000);
                byte = self.byte()?;
            }
            power = power.saturating_add(sign * exponent);
        }
        if byte != b'/' {
            return Err(wrong());
        }
        let size = mantissa as f64;
        // Dividing by a whole power is exact where multiplying by its
        // inverse is not.
        let value = if (-300..0).contains(&power) {
            // Two steps, as 30^300 is too large for a float.
            let half = power / 2;
            size / 30_f64.powi(-half) / 30_f64.powi(half - power)
        } else {
            size * 30_f64.powi(power)
        };
        Ok(Some(if negative { -value } else { value }))
    }

    fn number(&mut self) -> Result<Option<f64>> {
        let first = self.byte()?;
        self.number_from(first)
    }

    /// A whole number that is no more than `most`.
    fn count(&mut self, most: usize) -> Result<usize> {
        match self.number()? {
            Some(value) if (0.0..=most as f64).contains(&value) => Ok(value as usize),
            _ => Err(damaged("a count is out of bounds")),
        }
    }

    /// A text whose length begins with `first`, into `text`.
    fn text_from(&mut self, first: u8, text: &mut Vec<u8>) -> Result<()> {
        text.clear();
        let size = self
            .number_from(first)?
            .filter(|size| (0.0..=MAX_TEXT as f64).contains(size))
            .ok_or_else(|| damaged("a text is too long"))?;
        for _ in 0..size as usize {
            text.push(self.byte()?);
        }
        Ok(())
    }

    fn text(&mut self) -> Result<Vec<u8>> {
        let mut text = Vec::new();
        let first = self.byte()?;
        self.text_from(first, &mut text)?;
        Ok(text)
    }
}

/// Which ASCII character each byte of the file stands for. Others stay as
/// they are.
fn table_of(places: &[u8]) -> Box<[u8; 256]> {
    let mut table = Box::new([0; 256]);
    for (at, byte) in table.iter_mut().enumerate() {
        *byte = at as u8;
    }
    let (zero, space) = (places[64], places[126]);
    for (at, &character) in CHARACTERS.iter().enumerate() {
        let stored = places[64 + at];
        // The places of characters that are not used hold a 0 or a space.
        let unused = character == 0
            || (stored == zero && character != b'0')
            || (stored == space && character != b' ');
        if !unused {
            table[usize::from(stored)] = character;
        }
    }
    table
}

impl Por {
    fn open(source: Source) -> Result<Self> {
        let first = Place { at: 0, column: 0 };
        let mut stream = Stream::new(&source, first);
        let mut head = Vec::with_capacity(464);
        while head.len() < 464 {
            match stream.byte()? {
                Some(byte) => head.push(byte),
                None => return Err(Error::Damaged("this is not an SPSS portable file".into())),
            }
        }
        let table = table_of(&head[200..456]);
        let mark: Vec<u8> = head[456..]
            .iter()
            .map(|&byte| table[usize::from(byte)])
            .collect();
        if mark != b"SPSSPORT" {
            return Err(Error::Damaged("this is not an SPSS portable file".into()));
        }
        let mut reader = Reader {
            stream,
            table: &table,
        };
        let variables = dictionary(&mut reader)?;
        let mut width = 0_usize;
        let mut laid = Vec::with_capacity(variables.len());
        for mut variable in variables {
            variable.at = width;
            width += room(variable.width);
            if width > MAX_WIDTH {
                return Err(damaged("a row is too large"));
            }
            laid.push(variable);
        }
        let place = reader.stream.place();
        let gap = EVERY / laid.len() as u64 + 1;
        let len = source.len().saturating_sub(place.at);
        Ok(Self {
            marks: Marks::new(place, gap, len),
            source,
            table,
            variables: laid,
            width,
        })
    }

    fn walk(&self, place: Place) -> Walker<'_> {
        Walker {
            por: self,
            reader: Reader {
                stream: Stream::new(&self.source, place),
                table: &self.table,
            },
            text: Vec::new(),
            ended_well: false,
        }
    }
}

/// Bytes a value takes in a row: as in a `.sav` file, where 255 bytes of a
/// long text are followed by one that is not used.
fn room(width: usize) -> usize {
    match width {
        0 => 8,
        width => width + width / 255,
    }
}

fn dictionary(r: &mut Reader<'_>) -> Result<Vec<Variable>> {
    let text = Text::UNKNOWN;
    // The version, and when the file was written.
    r.byte()?;
    r.text()?;
    r.text()?;
    let mut variables: Vec<Variable> = Vec::new();
    let mut names: HashMap<String, usize> = HashMap::new();
    loop {
        let record = r.byte()?;
        match record {
            b'1'..=b'3' | b'6' => {
                r.text()?;
            }
            b'4' | b'5' => {
                r.number()?;
            }
            b'7' => {
                let width = r.count(MAX_TEXT)?;
                let name = text.decode(trimmed(&r.text()?));
                let mut format = [0; 6];
                for part in &mut format {
                    *part = r.count(255)? as u8;
                }
                names.insert(name.clone(), variables.len());
                variables.push(Variable {
                    short: name.clone(),
                    name,
                    width,
                    format: Format {
                        kind: kind_of(format[0]),
                        width: format[1],
                        decimals: format[2],
                    },
                    ..Variable::default()
                });
            }
            b'8' | b'9' | b'A' | b'B' | b'C' => {
                let variable = variables
                    .last_mut()
                    .ok_or_else(|| damaged("it describes a variable before naming it"))?;
                of_variable(r, record, variable)?;
            }
            b'D' => labels(r, &mut variables, &names)?,
            b'E' => {
                for _ in 0..r.count(1 << 24)? {
                    r.text()?;
                }
            }
            b'F' if variables.is_empty() => return Err(damaged("it has no variables")),
            b'F' => return Ok(variables),
            _ => return Err(damaged("a record in it is of no known kind")),
        }
    }
}

/// SPSS 25, at least, adds 82 to the numbers of its formats for dates.
fn kind_of(format: u8) -> u8 {
    match format {
        102..=123 => format - 82,
        _ => format,
    }
}

/// The label or the missing values of the variable named last.
fn of_variable(r: &mut Reader<'_>, record: u8, variable: &mut Variable) -> Result<()> {
    if record == b'C' {
        variable.label = Text::UNKNOWN.decode(trimmed(&r.text()?));
        return Ok(());
    }
    let missing = &mut variable.missing;
    if variable.width > 0 {
        let value = trimmed(&r.text()?).to_vec();
        // Only a single text can be a missing one, not a range of them.
        if record == b'8' {
            missing.texts.push(value);
        } else if record == b'B' {
            r.text()?;
        }
        return Ok(());
    }
    let value = r.number()?;
    match (record, value) {
        (b'8', Some(value)) => missing.numbers.push(value),
        (b'9', Some(high)) => missing.range = Some((-f64::INFINITY, high)),
        (b'A', Some(low)) => missing.range = Some((low, f64::INFINITY)),
        (b'B', low) => {
            if let (Some(low), Some(high)) = (low, r.number()?) {
                missing.range = Some((low, high));
            }
        }
        _ => {}
    }
    Ok(())
}

fn labels(
    r: &mut Reader<'_>,
    variables: &mut [Variable],
    names: &HashMap<String, usize>,
) -> Result<()> {
    let text = Text::UNKNOWN;
    let mut whose = Vec::new();
    for _ in 0..r.count(1 << 20)? {
        let name = text.decode(trimmed(&r.text()?));
        whose.push(names.get(&name).copied());
    }
    // How a value is written depends on the kind of variable.
    let first = whose.iter().flatten().next();
    let texts = first.is_some_and(|&first| variables[first].width > 0);
    let mut labels = Labels::default();
    for _ in 0..r.count(1 << 24)? {
        if texts {
            let value = trimmed(&r.text()?).to_vec();
            let label = text.decode(trimmed(&r.text()?));
            labels.texts.insert(value, label);
        } else {
            let value = r.number()?;
            let label = text.decode(trimmed(&r.text()?));
            labels
                .numbers
                .extend(value.map(|value| (key(value), label)));
        }
    }
    let labels = Arc::new(labels);
    for at in whose.into_iter().flatten() {
        variables[at].labels = Some(Arc::clone(&labels));
    }
    Ok(())
}

struct Walker<'a> {
    por: &'a Por,
    reader: Reader<'a>,
    text: Vec<u8>,
    ended_well: bool,
}

impl Walker<'_> {
    fn row(&mut self, mut row: Option<&mut [u8]>) -> Result<bool> {
        for (at, variable) in self.por.variables.iter().enumerate() {
            // A file cut short ends with the last whole row.
            let Some(first) = self.reader.stream.byte()? else {
                return Ok(false);
            };
            let first = self.reader.table[usize::from(first)];
            if first == b'Z' && at == 0 {
                self.ended_well = true;
                return Ok(false);
            }
            if variable.width == 0 {
                let value = self.reader.number_from(first)?;
                if let Some(row) = &mut row {
                    let value = value.unwrap_or(f64::NAN).to_le_bytes();
                    row[variable.at..variable.at + 8].copy_from_slice(&value);
                }
                continue;
            }
            self.reader.text_from(first, &mut self.text)?;
            if let Some(row) = &mut row {
                let room = &mut row[variable.at..variable.at + room(variable.width)];
                room.fill(b' ');
                self.text.truncate(variable.width);
                for (to, from) in room.chunks_mut(256).zip(self.text.chunks(255)) {
                    to[..from.len()].copy_from_slice(from);
                }
            }
        }
        Ok(true)
    }

    /// Damage inside a row ends the file there, as the next one cannot be
    /// found.
    fn step(&mut self, row: Option<&mut [u8]>) -> Result<bool> {
        match self.row(row) {
            Err(Error::Damaged(_)) => Ok(false),
            other => other,
        }
    }
}

impl Walk for Walker<'_> {
    type Place = Place;

    fn place(&self) -> Place {
        self.reader.stream.place()
    }

    fn reached(&self) -> u64 {
        self.place().at - self.por.marks.nearest(0).1.at
    }

    fn skip(&mut self) -> Result<bool> {
        self.step(None)
    }

    fn ended_well(&self) -> bool {
        self.ended_well
    }

    fn read(&mut self, row: &mut [u8]) -> Result<bool> {
        self.step(Some(row))
    }
}

impl Records for Por {
    fn source(&self) -> &Source {
        &self.source
    }

    fn fields(&self) -> Vec<Field> {
        self.variables.iter().map(Variable::field).collect()
    }

    fn width(&self) -> usize {
        self.width
    }

    fn count(&self) -> Count {
        // Four characters for a value, until some are known.
        self.marks.count(None, self.variables.len() as u64 * 4)
    }

    fn progress(&self) -> f32 {
        self.marks.progress()
    }

    fn map(&self, cancel: &Cancel, tick: &mut dyn FnMut()) -> Result<()> {
        self.marks
            .map(None, cancel, tick, |place| Ok(self.walk(place)))
    }

    fn shortfall(&self) -> Option<String> {
        let rows = self.marks.total()?;
        (!self.marks.ended_well())
            .then(|| format!("the file is damaged after its first {rows} rows"))
    }

    fn rows(
        &self,
        rows: Range<Row>,
        cancel: &Cancel,
        each: &mut dyn FnMut(Row, &[u8]) -> Result<()>,
    ) -> Result<Row> {
        let walk = |place| Ok(self.walk(place));
        self.marks.rows(rows, self.width, cancel, each, walk)
    }

    fn write(&self, column: usize, row: &[u8], out: &mut String) -> Result<Kind> {
        let variable = &self.variables[column];
        if variable.width > 0 {
            return Ok(variable.text(row, Text::UNKNOWN, out));
        }
        let bytes = row.get(variable.at..).and_then(|rest| rest.first_chunk());
        let value = f64::from_le_bytes(*bytes.unwrap_or(&[0; 8]));
        Ok(variable.number((!value.is_nan()).then_some(value), out))
    }

    fn piece(&self) -> u64 {
        self.marks.gap() * 4
    }
}
