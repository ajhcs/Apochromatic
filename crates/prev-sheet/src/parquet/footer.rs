//! The end of the file, which says what the columns are and where their
//! pieces lie.

use super::thrift::{BINARY, Fault, LIST, Reader, STRUCT, TRUE};
use crate::source::Source;
use crate::{Error, Result, Row};

/// More than this is not read. A file of 10,000 columns and 100 row groups
/// has a footer of about 100 MB.
const MAX_FOOTER: u32 = 512 << 20;
/// How deep columns may lie in each other.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Physical {
    Bool,
    Int32,
    Int64,
    Int96,
    Float,
    Double,
    Bytes,
    Fixed,
}

/// Parts of a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unit {
    Milli,
    Micro,
    Nano,
}

/// What the stored values stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Meaning {
    /// Whatever the physical type says.
    Plain,
    Text,
    Unsigned,
    Decimal {
        precision: u32,
        scale: u32,
    },
    Date,
    Time {
        unit: Unit,
        utc: bool,
    },
    Stamp {
        unit: Unit,
        utc: bool,
    },
    Interval,
    Uuid,
    Half,
    Binary,
}

#[derive(Debug, Clone)]
pub(super) struct Leaf {
    pub physical: Physical,
    /// Bytes of a value, 0 for those that state their length.
    pub width: usize,
    pub meaning: Meaning,
    pub max_def: u16,
    pub max_rep: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Record,
    List,
    Map,
}

#[derive(Debug, Clone)]
pub(super) enum Shape {
    Leaf(usize),
    Group(Role, Vec<Node>),
}

/// A column, or a part of one. `def` and `rep` are the levels at which it is
/// there and at which it repeats.
#[derive(Debug, Clone)]
pub(super) struct Node {
    pub name: String,
    pub optional: bool,
    pub repeated: bool,
    pub def: u16,
    pub rep: u16,
    pub shape: Shape,
}

impl Node {
    /// The columns of values under this one, first and past the last.
    pub fn leaves(&self) -> (usize, usize) {
        match &self.shape {
            Shape::Leaf(at) => (*at, at + 1),
            Shape::Group(_, nodes) => (
                nodes.first().map_or(0, |node| node.leaves().0),
                nodes.last().map_or(0, |node| node.leaves().1),
            ),
        }
    }
}

/// The values of one column in one row group.
#[derive(Debug, Clone)]
pub(super) struct Chunk {
    pub codec: u8,
    pub values: u64,
    pub start: u64,
    /// Where the writer put a list of the pages, and its size.
    pub index: Option<(u64, u32)>,
    pub problem: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub(super) struct Group {
    pub first: Row,
    pub rows: u64,
    pub chunks: Vec<Chunk>,
}

#[derive(Debug)]
pub(super) struct Footer {
    pub nodes: Vec<Node>,
    pub leaves: Vec<Leaf>,
    pub groups: Vec<Group>,
    pub rows: Row,
}

fn damaged(what: &str) -> Error {
    Error::Damaged(format!("the Parquet file is damaged: {what}"))
}

pub(super) fn read(source: &Source) -> Result<Footer> {
    let len = source.len();
    if len < 12 {
        return Err(damaged("it is too short"));
    }
    let mut tail = [0; 8];
    source.read_at(len - 8, &mut tail)?;
    let size = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    match &tail[4..] {
        b"PAR1" => {}
        b"PARE" => {
            return Err(Error::Unsupported(
                "encrypted Parquet files are not read".into(),
            ));
        }
        _ => return Err(damaged("its end is missing")),
    }
    if size > MAX_FOOTER || u64::from(size) > len - 12 {
        return Err(damaged("its list of columns has an impossible size"));
    }
    let mut bytes = vec![0; size as usize];
    source.read_at(len - 8 - u64::from(size), &mut bytes)?;
    let raw = parse(&bytes).map_err(|_| damaged("its list of columns cannot be read"))?;
    build(raw)
}

#[derive(Default)]
struct Element {
    physical: Option<u64>,
    width: u64,
    repetition: u64,
    name: String,
    children: usize,
    converted: Option<u64>,
    scale: u32,
    precision: u32,
    logical: Option<Logical>,
}

#[derive(Clone, Copy)]
enum Logical {
    List,
    Map,
    Value(Meaning),
}

#[derive(Default)]
struct Raw {
    schema: Vec<Element>,
    groups: Vec<(u64, Vec<Chunk>)>,
}

type Parsed<T> = std::result::Result<T, Fault>;

fn parse(bytes: &[u8]) -> Parsed<Raw> {
    let mut r = Reader::new(bytes);
    let mut raw = Raw::default();
    let mut last = 0;
    while let Some((id, kind)) = r.field(&mut last)? {
        match id {
            2 => {
                for _ in 0..r.structs(kind)? {
                    raw.schema.push(element(&mut r)?);
                }
            }
            4 => {
                for _ in 0..r.structs(kind)? {
                    raw.groups.push(group(&mut r)?);
                }
            }
            _ => r.skip(kind)?,
        }
    }
    Ok(raw)
}

fn small(r: &mut Reader<'_>) -> Parsed<u32> {
    u32::try_from(r.size()?).map_err(|_| Fault::Bad)
}

fn element(r: &mut Reader<'_>) -> Parsed<Element> {
    let mut e = Element::default();
    let mut last = 0;
    while let Some((id, kind)) = r.field(&mut last)? {
        match (id, kind) {
            (1, 5) => e.physical = Some(r.size()?),
            (2, 5) => e.width = r.size()?,
            (3, 5) => e.repetition = r.size()?,
            (4, BINARY) => e.name = r.text()?,
            (5, 5) => e.children = small(r)? as usize,
            (6, 5) => e.converted = Some(r.size()?),
            (7, 5) => e.scale = small(r)?,
            (8, 5) => e.precision = small(r)?,
            (10, STRUCT) => e.logical = logical(r)?,
            _ => r.skip(kind)?,
        }
    }
    Ok(e)
}

/// The union that names a type; `None` for one that is not known.
fn logical(r: &mut Reader<'_>) -> Parsed<Option<Logical>> {
    let mut found = None;
    let mut last = 0;
    while let Some((id, kind)) = r.field(&mut last)? {
        let value = |meaning| Some(Logical::Value(meaning));
        if let (5 | 7 | 8 | 10, STRUCT) = (id, kind) {
            found = value(numeric(r, id)?);
            continue;
        }
        r.skip(kind)?;
        found = match id {
            1 | 4 | 12 => value(Meaning::Text),
            2 => Some(Logical::Map),
            3 => Some(Logical::List),
            6 => value(Meaning::Date),
            13 | 17 | 18 => value(Meaning::Binary),
            14 => value(Meaning::Uuid),
            15 => value(Meaning::Half),
            _ => None,
        };
    }
    Ok(found)
}

/// The types that have details: decimals, times, timestamps, integers.
fn numeric(r: &mut Reader<'_>, which: i16) -> Parsed<Meaning> {
    let mut numbers = [0; 2];
    let mut truth = false;
    let mut unit = Unit::Milli;
    let mut last = 0;
    while let Some((id, kind)) = r.field(&mut last)? {
        match (id, kind) {
            (1 | 2, 1 | 2) => truth = kind == TRUE,
            (1, 5) => numbers[0] = small(r)?,
            (2, 5) => numbers[1] = small(r)?,
            (2, STRUCT) => {
                let mut last = 0;
                while let Some((id, kind)) = r.field(&mut last)? {
                    unit = match id {
                        1 => Unit::Milli,
                        2 => Unit::Micro,
                        _ => Unit::Nano,
                    };
                    r.skip(kind)?;
                }
            }
            _ => r.skip(kind)?,
        }
    }
    Ok(match which {
        5 => Meaning::Decimal {
            scale: numbers[0],
            precision: numbers[1],
        },
        7 => Meaning::Time { unit, utc: truth },
        8 => Meaning::Stamp { unit, utc: truth },
        _ if truth => Meaning::Plain,
        _ => Meaning::Unsigned,
    })
}

fn group(r: &mut Reader<'_>) -> Parsed<(u64, Vec<Chunk>)> {
    let mut rows = 0;
    let mut chunks = Vec::new();
    let mut last = 0;
    while let Some((id, kind)) = r.field(&mut last)? {
        match (id, kind) {
            (1, LIST) => {
                for _ in 0..r.structs(kind)? {
                    chunks.push(chunk(r)?);
                }
            }
            (3, 6) => rows = r.size()?,
            _ => r.skip(kind)?,
        }
    }
    Ok((rows, chunks))
}

fn chunk(r: &mut Reader<'_>) -> Parsed<Chunk> {
    let mut chunk = Chunk {
        codec: 0,
        values: 0,
        start: 0,
        index: None,
        problem: Some("the place of the column in the file is missing"),
    };
    let (mut index_at, mut index_len) = (0, 0);
    let mut hidden = None;
    let mut last = 0;
    while let Some((id, kind)) = r.field(&mut last)? {
        match (id, kind) {
            (1, BINARY) => {
                if !r.binary()?.is_empty() {
                    hidden = Some("the column is kept in another file");
                }
            }
            (3, STRUCT) => {
                place(r, &mut chunk)?;
                chunk.problem = None;
            }
            (4, 6) => index_at = r.size()?,
            (5, 5) => index_len = small(r)?,
            (8, STRUCT) => {
                r.skip(kind)?;
                hidden = Some("the column is encrypted");
            }
            _ => r.skip(kind)?,
        }
    }
    if index_at > 0 && index_len > 0 {
        chunk.index = Some((index_at, index_len));
    }
    chunk.problem = hidden.or(chunk.problem);
    Ok(chunk)
}

fn place(r: &mut Reader<'_>, chunk: &mut Chunk) -> Parsed<()> {
    let (mut data, mut dictionary) = (0, 0);
    let mut last = 0;
    while let Some((id, kind)) = r.field(&mut last)? {
        match (id, kind) {
            (4, 5) => chunk.codec = u8::try_from(r.size()?).unwrap_or(u8::MAX),
            (5, 6) => chunk.values = r.size()?,
            (9, 6) => data = r.size()?,
            // Some writers put 0 or -1 here for none.
            (11, 6) => dictionary = u64::try_from(r.int()?).unwrap_or(0),
            _ => r.skip(kind)?,
        }
    }
    chunk.start = if dictionary > 0 {
        dictionary.min(data)
    } else {
        data
    };
    Ok(())
}

fn build(raw: Raw) -> Result<Footer> {
    let mut leaves = Vec::new();
    let mut elements = raw.schema.into_iter();
    let root = elements
        .next()
        .ok_or_else(|| damaged("it names no columns"))?;
    let nodes = children(&mut elements, root.children, (0, 0), 0, &mut leaves)?;
    let mut first: Row = 0;
    let mut groups = Vec::with_capacity(raw.groups.len());
    for (rows, chunks) in raw.groups {
        if chunks.len() != leaves.len() {
            return Err(damaged("a row group lacks some columns"));
        }
        groups.push(Group {
            first,
            rows,
            chunks,
        });
        first = first
            .checked_add(rows)
            .filter(|&rows| rows < 1 << 48)
            .ok_or_else(|| damaged("it states an impossible number of rows"))?;
    }
    Ok(Footer {
        nodes,
        leaves,
        groups,
        rows: first,
    })
}

type Elements = std::vec::IntoIter<Element>;

fn children(
    elements: &mut Elements,
    count: usize,
    levels: (u16, u16),
    depth: usize,
    leaves: &mut Vec<Leaf>,
) -> Result<Vec<Node>> {
    if depth > MAX_DEPTH {
        return Err(damaged("its columns lie too deep in each other"));
    }
    let missing = || damaged("some of its columns are not described");
    if count > elements.len() {
        return Err(missing());
    }
    let mut nodes = Vec::with_capacity(count);
    for _ in 0..count {
        let element = elements.next().ok_or_else(missing)?;
        nodes.push(node(elements, element, levels, depth, leaves)?);
    }
    Ok(nodes)
}

fn node(
    elements: &mut Elements,
    element: Element,
    (def, rep): (u16, u16),
    depth: usize,
    leaves: &mut Vec<Leaf>,
) -> Result<Node> {
    let (optional, repeated) = (element.repetition == 1, element.repetition == 2);
    let def = def + u16::from(optional || repeated);
    let rep = rep + u16::from(repeated);
    let shape = if let (Some(physical), 0) = (element.physical, element.children) {
        leaves.push(leaf(&element, physical, def, rep)?);
        Shape::Leaf(leaves.len() - 1)
    } else {
        let role = match (element.logical, element.converted) {
            (Some(Logical::List), _) | (_, Some(3)) => Role::List,
            (Some(Logical::Map), _) | (_, Some(1 | 2)) => Role::Map,
            _ => Role::Record,
        };
        let nodes = children(elements, element.children, (def, rep), depth + 1, leaves)?;
        if nodes.is_empty() {
            return Err(damaged("a group of columns is empty"));
        }
        // Lists and maps are a group around one that repeats.
        let role = if nodes.len() == 1 && nodes[0].repeated {
            role
        } else {
            Role::Record
        };
        Shape::Group(role, nodes)
    };
    Ok(Node {
        name: element.name,
        optional,
        repeated,
        def,
        rep,
        shape,
    })
}

fn leaf(element: &Element, physical: u64, max_def: u16, max_rep: u16) -> Result<Leaf> {
    let (physical, width) = match physical {
        0 => (Physical::Bool, 1),
        1 => (Physical::Int32, 4),
        2 => (Physical::Int64, 8),
        3 => (Physical::Int96, 12),
        4 => (Physical::Float, 4),
        5 => (Physical::Double, 8),
        6 => (Physical::Bytes, 0),
        7 => (
            Physical::Fixed,
            usize::try_from(element.width)
                .ok()
                .filter(|width| (1..1 << 30).contains(width))
                .ok_or_else(|| damaged("a column has values of no size"))?,
        ),
        _ => return Err(damaged("a column is of an unknown type")),
    };
    let named = match element.logical {
        Some(Logical::Value(meaning)) => Some(meaning),
        _ => element
            .converted
            .and_then(|converted| old_meaning(element, converted)),
    };
    // A meaning that does not go with the stored type is passed over.
    let fits = |meaning: &Meaning| {
        let bytes = matches!(physical, Physical::Bytes | Physical::Fixed);
        let whole = matches!(physical, Physical::Int32 | Physical::Int64);
        match meaning {
            Meaning::Plain => true,
            Meaning::Text | Meaning::Binary => bytes,
            Meaning::Unsigned | Meaning::Date | Meaning::Time { .. } | Meaning::Stamp { .. } => {
                whole
            }
            Meaning::Decimal { .. } => bytes || whole,
            Meaning::Interval => width == 12 && physical == Physical::Fixed,
            Meaning::Uuid => width == 16 && physical == Physical::Fixed,
            Meaning::Half => width == 2 && physical == Physical::Fixed,
        }
    };
    Ok(Leaf {
        physical,
        width,
        meaning: named.filter(fits).unwrap_or(Meaning::Plain),
        max_def,
        max_rep,
    })
}

/// What files from before the logical types say. Their times are all UTC.
fn old_meaning(element: &Element, converted: u64) -> Option<Meaning> {
    let time = |unit| Meaning::Time { unit, utc: true };
    let stamp = |unit| Meaning::Stamp { unit, utc: true };
    Some(match converted {
        0 | 4 | 19 => Meaning::Text,
        5 => Meaning::Decimal {
            precision: element.precision,
            scale: element.scale,
        },
        6 => Meaning::Date,
        7 => time(Unit::Milli),
        8 => time(Unit::Micro),
        9 => stamp(Unit::Milli),
        10 => stamp(Unit::Micro),
        11..=14 => Meaning::Unsigned,
        20 => Meaning::Binary,
        21 => Meaning::Interval,
        _ => return None,
    })
}

impl Leaf {
    /// The type in a few words, for the head of the column.
    pub fn describe(&self) -> String {
        let zone = |utc: bool| if utc { ", UTC" } else { "" };
        match (self.meaning, self.physical) {
            (Meaning::Text, _) => "text".into(),
            (Meaning::Unsigned, _) => format!("unsigned {}-bit integer", self.width * 8),
            (Meaning::Decimal { precision, scale }, _) => format!("decimal({precision}, {scale})"),
            (Meaning::Date, _) => "date".into(),
            (Meaning::Time { utc, .. }, _) => format!("time{}", zone(utc)),
            (Meaning::Stamp { utc, .. }, _) => format!("timestamp{}", zone(utc)),
            (Meaning::Interval, _) => "interval".into(),
            (Meaning::Uuid, _) => "UUID".into(),
            (Meaning::Half, _) => "16-bit float".into(),
            (_, Physical::Bool) => "true or false".into(),
            (_, Physical::Int32 | Physical::Int64) => format!("{}-bit integer", self.width * 8),
            (_, Physical::Int96) => "timestamp".into(),
            (_, Physical::Float | Physical::Double) => format!("{}-bit float", self.width * 8),
            (_, Physical::Bytes | Physical::Fixed) => "binary".into(),
        }
    }
}
