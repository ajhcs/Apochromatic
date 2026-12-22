//! Tables on slides: column and row sizes, merged cells, and table styles.

use std::collections::HashMap;

use crate::color::{Palette, Theme, tinted};
use crate::fills;
use crate::package::{self, Node, child, children, flag, number};
use crate::slide::Render;
use crate::slide::paint::{self, Fill, LineBuilder, StyleRef};
use crate::text::{self, Anchor};
use crate::types::{Affine, Cap, Color, EMU, Join, Paint, Path, Point, Rect, Segment, Stroke};

const MAX_GRID: usize = 4_096;
const MEDIUM_STYLE_2: [(&str, &str); 7] = [
    ("{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}", "dk1"),
    ("{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}", "accent1"),
    ("{21E4AEA4-8DFA-4A89-87EB-49C32662AFE0}", "accent2"),
    ("{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}", "accent3"),
    ("{00A15C55-8517-42AA-B614-E9B94910E393}", "accent4"),
    ("{7DF18680-E054-41AD-8BC1-D1AEF772440D}", "accent5"),
    ("{93296810-A885-4BE3-A3E7-6D5BEEA58F35}", "accent6"),
];
const MEDIUM_STYLE_1: [(&str, &str); 7] = [
    ("{793D81CF-94F2-401A-BA57-92F5A7B2D0C5}", "dk1"),
    ("{B301B821-A1FF-4177-AEE7-76D212191A09}", "accent1"),
    ("{9DCAF9ED-07DC-4A11-8D7F-57B35C25682E}", "accent2"),
    ("{1FECB4D8-DB02-4DC6-A0A2-4F2EBAE1DC90}", "accent3"),
    ("{1E171933-4619-4E11-9A3F-F7608DF75F80}", "accent4"),
    ("{FABFCF23-3B69-468F-B69F-88F6DE6A72F2}", "accent5"),
    ("{10A1B5D5-9B99-4C35-A422-299274C87663}", "accent6"),
];
const LIGHT_STYLE_1: [(&str, &str); 7] = [
    ("{9D7B26C5-4107-4FEC-AEDC-1716B250A1EF}", "tx1"),
    ("{3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5}", "accent1"),
    ("{0E3FDE45-AF77-4B5C-9715-49D594BDF05E}", "accent2"),
    ("{C083E6E3-FA7D-4D7B-A595-EF9225AFEA82}", "accent3"),
    ("{D27102A9-8310-4765-A935-A1911B00CA55}", "accent4"),
    ("{5FD0F851-EC5A-4D38-B0AD-8093EC10F338}", "accent5"),
    ("{68D230F3-CF80-4859-8CE7-A43EE81993B5}", "accent6"),
];
/// The most a turned cell makes its row grow, in points.
const LONGEST_TURNED_LINE: f32 = 150.0;
const TABLE_GRID: &str = "{5940675A-B579-460E-94D1-54222C63F5DA}";

/// What a border is: not stated, none, or a line.
#[derive(Debug, Clone, Default)]
enum Edge {
    #[default]
    Unset,
    None,
    Line(Stroke),
}

/// Left, right, top, bottom, inside horizontal and inside vertical.
type Borders = [Edge; 6];

#[derive(Debug, Clone, Default)]
struct Part {
    fill: Option<Paint>,
    text: Option<Color>,
    bold: Option<bool>,
    italic: Option<bool>,
    borders: Borders,
}

type StyleDef = HashMap<&'static str, Part>;

const PARTS: [&str; 13] = [
    "wholeTbl", "band1H", "band2H", "band1V", "band2V", "lastCol", "firstCol", "lastRow", "seCell",
    "swCell", "firstRow", "neCell", "nwCell",
];

/// Draws the `a:tbl` in `area`. Rows grow to fit their text. `defaults` is the
/// presentation's default text style, which cell text takes after the
/// table style.
pub fn draw<'a>(
    render: &mut Render<'_>,
    table: Node<'a>,
    area: Rect,
    defaults: Option<Node<'a>>,
    theme: &Theme<'_>,
) {
    let palette = render.palette.clone();
    let widths = column_widths(table);
    let rows: Vec<Node<'_>> = child(table, "tbl")
        .unwrap_or(table)
        .children()
        .filter(|node| node.is_element() && node.tag_name().name() == "tr")
        .take(MAX_GRID)
        .collect();
    if widths.is_empty() || rows.is_empty() {
        return;
    }
    let grid = cells(&rows, widths.len());
    let properties = child(table, "tblPr");
    let on = |name: &str| {
        properties
            .and_then(|node| flag(node, name))
            .unwrap_or(false)
    };
    let flags = Flags {
        first_row: on("firstRow"),
        last_row: on("lastRow"),
        first_col: on("firstCol"),
        last_col: on("lastCol"),
        band_row: on("bandRow"),
        band_col: on("bandCol"),
    };
    let style_id = properties
        .and_then(|node| child(node, "tableStyleId"))
        .and_then(|node| node.text())
        .map(str::trim);
    let style = style_id
        .map(|id| load_style(render, &palette, id))
        .unwrap_or_default();

    let mut xs = vec![area.x];
    for width in &widths {
        xs.push(xs.last().copied().unwrap_or(area.x) + width);
    }
    let mut heights: Vec<f32> = rows
        .iter()
        .map(|row| number(*row, "h").unwrap_or(0.0) / EMU)
        .collect();
    let resolved: Vec<Vec<Resolved<'_>>> = grid
        .iter()
        .enumerate()
        .map(|(r, row)| {
            row.iter()
                .enumerate()
                .map(|(c, cell)| match cell {
                    Cell::Origin {
                        node,
                        rows: rs,
                        cols: cs,
                    } => Resolved::Origin(Box::new(resolve(
                        &palette, &style, &flags, &grid, *node, r, c, *rs, *cs,
                    ))),
                    Cell::Covered => Resolved::Covered,
                })
                .collect()
        })
        .collect();

    // Rows are at least as tall as their text; a cell over several rows
    // adds what is missing to its last row.
    let mut tall: Vec<(usize, usize, f32)> = Vec::new();
    let mut turned: Vec<(usize, usize, text::Body<'_>)> = Vec::new();
    for (r, row) in grid.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let (
                Cell::Origin {
                    node,
                    rows: rs,
                    cols: cs,
                },
                Resolved::Origin(style),
            ) = (cell, &resolved[r][c])
            else {
                continue;
            };
            let Some(text_body_node) = child(*node, "txBody") else {
                continue;
            };
            let width: f32 = widths[c..(c + cs).min(widths.len())].iter().sum();
            let body = text_body(text_body_node, style, defaults);
            let vertical = child(*node, "tcPr")
                .and_then(|properties| properties.attribute("vert"))
                .is_some_and(|vert| turn_of(vert) != 0.0);
            if vertical {
                turned.push((r, *rs, body));
            } else {
                tall.push((r, *rs, text::height(render, &body, width)));
            }
        }
    }
    tall.sort_by_key(|(_, rows, _)| *rows);
    let mut grow = |r: usize, rs: usize, needed: &dyn Fn(f32) -> f32| {
        let last = (r + rs).min(heights.len()).saturating_sub(1);
        let have: f32 = heights[r..=last].iter().sum();
        let needed = needed(have);
        if needed.is_finite() && needed > have {
            heights[last] += needed - have;
        }
    };
    for (r, rs, needed) in tall {
        grow(r, rs, &|_| needed);
    }
    // Turned text wraps at the height the other cells leave it, whether its
    // lines then fit beside each other or not: a frame PowerPoint saved is as
    // tall as its level text alone needs. Only a word makes room for itself.
    for (r, rs, body) in &turned {
        grow(*r, *rs, &|have| room_for_words(render, body, have));
    }
    let mut ys = vec![area.y];
    for height in &heights {
        ys.push(ys.last().copied().unwrap_or(area.y) + height);
    }

    // The table's own fill lies under the cells, and shows through any that
    // have none.
    let own = properties
        .and_then(paint::fill_element)
        .map(|element| paint::resolve_fill(&palette, element, None, area.width, area.height));
    let background = match own {
        Some(Fill::Paint(paint)) => Some(paint),
        Some(_) => None,
        None => style_id.and_then(|id| style_background(render, &palette, theme, id, area)),
    };
    if let Some(paint) = background {
        let width = xs.last().copied().unwrap_or(area.x) - area.x;
        let height = ys.last().copied().unwrap_or(area.y) - area.y;
        let whole = Rect {
            x: area.x,
            y: area.y,
            width,
            height,
        };
        render.canvas.fill(&Path::rect(whole), &paint, false);
    }
    // Fills, then the lines between cells, then text on top of both.
    let (mut fills, mut paints) = (Vec::new(), Vec::new());
    for (r, row) in grid.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let (
                Cell::Origin {
                    rows: rs, cols: cs, ..
                },
                Resolved::Origin(style),
            ) = (cell, &resolved[r][c])
            else {
                continue;
            };
            if let Some(paint) = &style.fill {
                let rect = span(&xs, &ys, r, c, *rs, *cs);
                fills.push(fills::Fill::new(rect, paint, 0));
                paints.push(paint);
            }
        }
    }
    for (at, outline) in fills::seamless(&fills) {
        render.canvas.fill(&outline, paints[at], false);
    }
    let mut edges: HashMap<(bool, usize, usize), (u8, Edge)> = HashMap::new();
    for (r, row) in grid.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let (
                Cell::Origin {
                    rows: rs, cols: cs, ..
                },
                Resolved::Origin(style),
            ) = (cell, &resolved[r][c])
            else {
                continue;
            };
            let (rs, cs) = ((*rs).min(heights.len() - r), (*cs).min(widths.len() - c));
            for k in c..c + cs {
                put(&mut edges, (true, r, k), &style.edges[2]);
                put(&mut edges, (true, r + rs, k), &style.edges[3]);
            }
            for k in r..r + rs {
                put(&mut edges, (false, c, k), &style.edges[0]);
                put(&mut edges, (false, c + cs, k), &style.edges[1]);
            }
        }
    }
    let mut keys: Vec<_> = edges.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        let Some((_, Edge::Line(stroke))) = edges.get(&key) else {
            continue;
        };
        let (horizontal, line, at) = key;
        let path = if horizontal {
            segment(xs[at], ys[line], xs[at + 1], ys[line])
        } else {
            segment(xs[line], ys[at], xs[line], ys[at + 1])
        };
        render.canvas.stroke(&path, stroke);
    }
    for (r, row) in grid.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let (
                Cell::Origin {
                    node,
                    rows: rs,
                    cols: cs,
                },
                Resolved::Origin(style),
            ) = (cell, &resolved[r][c])
            else {
                continue;
            };
            let rect = span(&xs, &ys, r, c, *rs, *cs);
            for (diagonal, name) in [(0, "lnTlToBr"), (1, "lnBlToTr")] {
                let Some(line) = child(*node, "tcPr").and_then(|props| child(props, name)) else {
                    continue;
                };
                let mut builder = LineBuilder::new(&palette);
                builder.apply(line, None, (rect.width, rect.height));
                if let Some(line) = builder.build() {
                    let (a, b) = if diagonal == 0 {
                        (
                            (rect.x, rect.y),
                            (rect.x + rect.width, rect.y + rect.height),
                        )
                    } else {
                        (
                            (rect.x, rect.y + rect.height),
                            (rect.x + rect.width, rect.y),
                        )
                    };
                    render
                        .canvas
                        .stroke(&segment(a.0, a.1, b.0, b.1), &line.stroke);
                }
            }
            if let Some(text_body_node) = child(*node, "txBody") {
                let body = text_body(text_body_node, style, defaults);
                let turn = child(*node, "tcPr")
                    .and_then(|properties| properties.attribute("vert"))
                    .map_or(0.0, turn_of);
                if turn == 0.0 {
                    text::draw(render, &body, rect);
                } else {
                    // Turned text is laid out as if upright in a box with the
                    // cell's sides swapped, then the box is turned about the
                    // cell's middle.
                    let (x, y) = (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
                    let upright = Rect {
                        x: x - rect.height / 2.0,
                        y: y - rect.width / 2.0,
                        width: rect.height,
                        height: rect.width,
                    };
                    render.canvas.save();
                    render.canvas.transform(
                        Affine::translate(-x, -y)
                            .then(Affine::rotate(turn))
                            .then(Affine::translate(x, y)),
                    );
                    text::draw(render, &body, upright);
                    render.canvas.restore();
                }
            }
        }
    }
}

/// How far a cell's `vert` turns its text, in degrees clockwise. Stacked
/// upright letters (`wordArtVert`) are drawn as plain turned text.
fn turn_of(vert: &str) -> f32 {
    match vert {
        "vert" | "wordArtVert" | "eaVert" => 90.0,
        "vert270" => -90.0,
        _ => 0.0,
    }
}

fn put(
    edges: &mut HashMap<(bool, usize, usize), (u8, Edge)>,
    key: (bool, usize, usize),
    edge: &(u8, Edge),
) {
    if matches!(edge.1, Edge::Unset) {
        return;
    }
    match edges.get(&key) {
        Some((rank, existing)) if *rank > edge.0 => {
            let _ = existing;
        }
        Some((rank, Edge::Line(old))) if *rank == edge.0 && edge.0 == 1 => {
            // Two style borders meet: the wider one shows.
            if let Edge::Line(new) = &edge.1
                && new.width <= old.width
            {
                return;
            }
            edges.insert(key, edge.clone());
        }
        _ => {
            edges.insert(key, edge.clone());
        }
    }
}

fn segment(x1: f32, y1: f32, x2: f32, y2: f32) -> Path {
    Path(vec![
        Segment::Move(Point { x: x1, y: y1 }),
        Segment::Line(Point { x: x2, y: y2 }),
    ])
}

fn span(xs: &[f32], ys: &[f32], r: usize, c: usize, rows: usize, cols: usize) -> Rect {
    let last_c = (c + cols).min(xs.len() - 1);
    let last_r = (r + rows).min(ys.len() - 1);
    Rect {
        x: xs[c],
        y: ys[r],
        width: xs[last_c] - xs[c],
        height: ys[last_r] - ys[r],
    }
}

/// The grid columns as the file states them. The frame's size is not used:
/// some writers store a placeholder size there whatever the table is.
fn column_widths(table: Node<'_>) -> Vec<f32> {
    let Some(grid) = child(table, "tbl")
        .and_then(|tbl| child(tbl, "tblGrid"))
        .or_else(|| child(table, "tblGrid"))
    else {
        return Vec::new();
    };
    children(grid, "gridCol")
        .take(MAX_GRID)
        .map(|col| {
            let width = number(col, "w").unwrap_or(0.0) / EMU;
            if width.is_finite() {
                width.max(0.0)
            } else {
                0.0
            }
        })
        .collect()
}

enum Cell<'a> {
    Origin {
        node: Node<'a>,
        rows: usize,
        cols: usize,
    },
    Covered,
}

/// The grid of cells with those merged into another marked as covered.
fn cells<'a>(rows: &[Node<'a>], columns: usize) -> Vec<Vec<Cell<'a>>> {
    let mut grid: Vec<Vec<Cell<'a>>> = rows
        .iter()
        .map(|row| {
            let mut line: Vec<Cell<'a>> = children(*row, "tc")
                .take(columns)
                .map(|node| {
                    let covered =
                        flag(node, "hMerge") == Some(true) || flag(node, "vMerge") == Some(true);
                    if covered {
                        Cell::Covered
                    } else {
                        Cell::Origin {
                            node,
                            rows: number(node, "rowSpan").map_or(1, |v| v.max(1.0) as usize),
                            cols: number(node, "gridSpan").map_or(1, |v| v.max(1.0) as usize),
                        }
                    }
                })
                .collect();
            while line.len() < columns {
                line.push(Cell::Covered);
            }
            line
        })
        .collect();
    // A span cannot reach past the table.
    let (row_count, column_count) = (grid.len(), columns);
    for (r, row) in grid.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            if let Cell::Origin { rows, cols, .. } = cell {
                *rows = (*rows).min(row_count - r);
                *cols = (*cols).min(column_count - c);
            }
        }
    }
    grid
}

struct Flags {
    first_row: bool,
    last_row: bool,
    first_col: bool,
    last_col: bool,
    band_row: bool,
    band_col: bool,
}

enum Resolved<'a> {
    Origin(Box<CellStyle<'a>>),
    Covered,
}

/// What a cell looks like once its table style and its own settings meet.
struct CellStyle<'a> {
    fill: Option<Paint>,
    text: Option<Color>,
    bold: Option<bool>,
    italic: Option<bool>,
    margins: [f32; 4],
    anchor: Anchor,
    /// Left, right, top and bottom, with how they rank: 2 for the cell's
    /// own, 1 for the style's.
    edges: [(u8, Edge); 4],
    _node: std::marker::PhantomData<&'a ()>,
}

#[allow(clippy::too_many_arguments)]
fn resolve<'a>(
    palette: &Palette,
    style: &StyleDef,
    flags: &Flags,
    grid: &[Vec<Cell<'_>>],
    node: Node<'a>,
    r: usize,
    c: usize,
    rows: usize,
    cols: usize,
) -> CellStyle<'a> {
    let row_count = grid.len();
    let column_count = grid.first().map_or(0, Vec::len);
    let (last_r, last_c) = (r + rows - 1, c + cols - 1);
    let in_first_row = flags.first_row && r == 0;
    let in_last_row = flags.last_row && last_r + 1 == row_count;
    let in_first_col = flags.first_col && c == 0;
    let in_last_col = flags.last_col && last_c + 1 == column_count;

    let mut names: Vec<&str> = vec!["wholeTbl"];
    if flags.band_row && !in_first_row && !in_last_row {
        let first_data = usize::from(flags.first_row);
        names.push(if (r.saturating_sub(first_data)) % 2 == 0 {
            "band1H"
        } else {
            "band2H"
        });
    }
    if flags.band_col && !in_first_col && !in_last_col {
        let first_data = usize::from(flags.first_col);
        names.push(if (c.saturating_sub(first_data)) % 2 == 0 {
            "band1V"
        } else {
            "band2V"
        });
    }
    if in_last_col {
        names.push("lastCol");
    }
    if in_first_col {
        names.push("firstCol");
    }
    if in_last_row {
        names.push("lastRow");
    }
    if in_first_row {
        names.push("firstRow");
    }
    match (in_first_row, in_last_row, in_first_col, in_last_col) {
        (true, _, true, _) => names.push("nwCell"),
        (true, _, _, true) => names.push("neCell"),
        (_, true, true, _) => names.push("swCell"),
        (_, true, _, true) => names.push("seCell"),
        _ => {}
    }

    let mut resolved = Part::default();
    // Style borders by side: the outside ones at the table's edge, the
    // inside ones elsewhere.
    let mut sides: [Edge; 4] = Default::default();
    for name in names {
        let Some(part) = style.get(name) else {
            continue;
        };
        if part.fill.is_some() {
            resolved.fill = part.fill.clone();
        }
        resolved.text = part.text.or(resolved.text);
        resolved.bold = part.bold.or(resolved.bold);
        resolved.italic = part.italic.or(resolved.italic);
        let at_edge = [
            c == 0,
            last_c + 1 == column_count,
            r == 0,
            last_r + 1 == row_count,
        ];
        let (outer, inner) = ([0, 1, 2, 3], [5, 5, 4, 4]);
        for side in 0..4 {
            let slot = if at_edge[side] {
                outer[side]
            } else {
                inner[side]
            };
            if !matches!(part.borders[slot], Edge::Unset) {
                sides[side] = part.borders[slot].clone();
            }
        }
    }

    let properties = child(node, "tcPr");
    let margin = |name: &str, default: f32| {
        properties
            .and_then(|props| number(props, name))
            .map_or(default, |value| value / EMU)
    };
    let own_fill =
        properties.and_then(paint::fill_element).map(|element| {
            match paint::resolve_fill(palette, element, None, 0.0, 0.0) {
                Fill::Paint(paint) => Some(paint),
                _ => None,
            }
        });
    let anchor = match properties.and_then(|props| props.attribute("anchor")) {
        Some("ctr") => Anchor::Middle,
        Some("b") => Anchor::Bottom,
        _ => Anchor::Top,
    };
    let mut edges: [(u8, Edge); 4] = sides.map(|edge| (1, edge));
    for (slot, name) in ["lnL", "lnR", "lnT", "lnB"].iter().enumerate() {
        let Some(line) = properties.and_then(|props| child(props, name)) else {
            continue;
        };
        let mut builder = LineBuilder::new(palette);
        builder.apply(line, None, (0.0, 0.0));
        edges[slot] = (
            2,
            match builder.build() {
                Some(line) => Edge::Line(line.stroke),
                None => Edge::None,
            },
        );
    }
    CellStyle {
        fill: own_fill.unwrap_or(resolved.fill),
        text: resolved.text,
        bold: resolved.bold,
        italic: resolved.italic,
        margins: [
            margin("marL", 7.2),
            margin("marT", 3.6),
            margin("marR", 7.2),
            margin("marB", 3.6),
        ],
        anchor,
        edges,
        _node: std::marker::PhantomData,
    }
}

fn text_body<'a>(
    node: Node<'a>,
    style: &CellStyle<'_>,
    defaults: Option<Node<'a>>,
) -> text::Body<'a> {
    text::Body {
        node,
        properties: Vec::new(),
        lists: defaults.into_iter().collect(),
        color: style.text,
        typeface: Some("+mn-lt".to_string()),
        bold: style.bold,
        italic: style.italic,
        size: 18.0,
        insets: Some(style.margins),
        anchor: Some(style.anchor),
    }
}

/// The style the file defines under this id, else one built in.
fn load_style(render: &Render<'_>, palette: &Palette, id: &str) -> StyleDef {
    if let Some(text) = render.package.text("ppt/tableStyles.xml")
        && let Some(document) = package::parse(&text)
        && let Some(style) = children(document.root_element(), "tblStyle").find(|style| {
            style
                .attribute("styleId")
                .is_some_and(|found| found.eq_ignore_ascii_case(id))
        })
    {
        return read_style(palette, style);
    }
    builtin(palette, id)
}

/// The line length, `have` or more, at which turned text has no more lines
/// than words. No more than `LONGEST_TURNED_LINE` is given.
fn room_for_words(render: &Render<'_>, body: &text::Body<'_>, have: f32) -> f32 {
    let (mut lines, mut words) = (0, 0);
    for paragraph in children(body.node, "p") {
        lines += 1 + children(paragraph, "br").count();
        words += paragraph
            .descendants()
            .filter(|node| node.tag_name().name() == "t")
            .filter_map(|node| node.text())
            .map(|text| text.split_whitespace().count())
            .sum::<usize>();
    }
    let [_, top, _, bottom] = body.insets.unwrap_or_default();
    let unbroken = text::height(render, body, 10_000.0);
    let line = (unbroken - top - bottom) / lines.max(1) as f32;
    let most = unbroken + line * words.saturating_sub(lines) as f32 + 0.01;
    let whole = |length: f32| text::height(render, body, length) <= most;
    if have >= LONGEST_TURNED_LINE || words == 0 || whole(have) {
        return have;
    }
    let (mut low, mut high) = (have, LONGEST_TURNED_LINE);
    for _ in 0..10 {
        let middle = (low + high) / 2.0;
        if whole(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

/// The fill a table style puts under the whole table: the theme fill its
/// `tblBg` names, painted over `area`.
fn style_background(
    render: &Render<'_>,
    palette: &Palette,
    theme: &Theme<'_>,
    id: &str,
    area: Rect,
) -> Option<Paint> {
    let text = render.package.text("ppt/tableStyles.xml")?;
    let document = package::parse(&text)?;
    let style = children(document.root_element(), "tblStyle").find(|style| {
        style
            .attribute("styleId")
            .is_some_and(|found| found.eq_ignore_ascii_case(id))
    })?;
    let reference = child(child(style, "tblBg")?, "fillRef")?;
    let reference = StyleRef::of(palette, reference)?;
    let element = reference.fill(theme)?;
    match paint::resolve_fill(palette, element, reference.color, area.width, area.height) {
        Fill::Paint(paint) => Some(paint),
        _ => None,
    }
}

fn read_style(palette: &Palette, style: Node<'_>) -> StyleDef {
    let mut parts = StyleDef::new();
    for name in PARTS {
        if let Some(element) = child(style, name) {
            parts.insert(name, read_part(palette, element));
        }
    }
    parts
}

fn read_part(palette: &Palette, element: Node<'_>) -> Part {
    let mut part = Part::default();
    if let Some(text) = child(element, "tcTxStyle") {
        let state = |name: &str| match text.attribute(name) {
            Some("on") => Some(true),
            Some("off") => Some(false),
            _ => None,
        };
        part.bold = state("b");
        part.italic = state("i");
        part.text = palette.color(text, None);
    }
    let Some(cell) = child(element, "tcStyle") else {
        return part;
    };
    if let Some(fill) = child(cell, "fill") {
        part.fill = paint::fill_element(fill).and_then(|element| {
            match paint::resolve_fill(palette, element, None, 0.0, 0.0) {
                Fill::Paint(paint) => Some(paint),
                _ => None,
            }
        });
    } else if let Some(reference) = child(cell, "fillRef") {
        part.fill = palette.color(reference, None).map(Paint::Solid);
    }
    if let Some(borders) = child(cell, "tcBdr") {
        for (slot, name) in ["left", "right", "top", "bottom", "insideH", "insideV"]
            .iter()
            .enumerate()
        {
            let Some(side) = child(borders, name) else {
                continue;
            };
            part.borders[slot] = if let Some(line) = child(side, "ln") {
                let mut builder = LineBuilder::new(palette);
                builder.apply(line, None, (0.0, 0.0));
                builder
                    .build()
                    .map_or(Edge::None, |line| Edge::Line(line.stroke))
            } else if let Some(reference) = child(side, "lnRef") {
                palette
                    .color(reference, None)
                    .map_or(Edge::None, |color| Edge::Line(solid(color, 1.0)))
            } else {
                Edge::None
            };
        }
    }
    part
}

fn solid(color: Color, width: f32) -> Stroke {
    Stroke {
        width,
        paint: Paint::Solid(color),
        cap: Cap::Butt,
        join: Join::Miter,
        dash: Vec::new(),
    }
}

/// Styles PowerPoint has built in, for files that do not repeat them.
fn builtin(palette: &Palette, id: &str) -> StyleDef {
    let mut parts = StyleDef::new();
    if id.eq_ignore_ascii_case(TABLE_GRID) {
        let line = Edge::Line(solid(palette.named("tx1").unwrap_or(Color::BLACK), 1.0));
        parts.insert(
            "wholeTbl",
            Part {
                borders: std::array::from_fn(|_| line.clone()),
                ..Part::default()
            },
        );
        return parts;
    }
    let find = |list: &[(&'static str, &'static str)]| {
        list.iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(id))
            .map(|(_, accent)| *accent)
    };
    if let Some(accent) = find(&MEDIUM_STYLE_1) {
        return medium_1(palette, accent);
    }
    if let Some(accent) = find(&LIGHT_STYLE_1) {
        return light_1(palette, accent);
    }
    let Some(accent) = find(&MEDIUM_STYLE_2) else {
        return parts;
    };
    let accent = palette.named(accent).unwrap_or(Color::BLACK);
    let light = palette.named("lt1").unwrap_or(Color::WHITE);
    let dark = palette.named("dk1").unwrap_or(Color::BLACK);
    let rule = |width: f32| Edge::Line(solid(light, width));
    parts.insert(
        "wholeTbl",
        Part {
            fill: Some(Paint::Solid(tinted(accent, 0.2))),
            text: Some(dark),
            borders: [
                rule(1.0),
                rule(1.0),
                rule(1.0),
                rule(1.0),
                rule(1.0),
                rule(1.0),
            ],
            ..Part::default()
        },
    );
    for name in ["band1H", "band1V"] {
        parts.insert(
            name,
            Part {
                fill: Some(Paint::Solid(tinted(accent, 0.4))),
                ..Part::default()
            },
        );
    }
    let strong = Part {
        fill: Some(Paint::Solid(accent)),
        text: Some(light),
        bold: Some(true),
        ..Part::default()
    };
    parts.insert("firstCol", strong.clone());
    parts.insert("lastCol", strong.clone());
    parts.insert(
        "lastRow",
        Part {
            borders: [
                Edge::Unset,
                Edge::Unset,
                rule(3.0),
                Edge::Unset,
                Edge::Unset,
                Edge::Unset,
            ],
            ..strong.clone()
        },
    );
    parts.insert(
        "firstRow",
        Part {
            borders: [
                Edge::Unset,
                Edge::Unset,
                Edge::Unset,
                rule(3.0),
                Edge::Unset,
                Edge::Unset,
            ],
            ..strong
        },
    );
    parts
}

/// Medium Style 1: a hairline frame in the accent, a solid header, pale bands.
fn medium_1(palette: &Palette, accent: &str) -> StyleDef {
    let accent = palette.named(accent).unwrap_or(Color::BLACK);
    let light = palette.named("lt1").unwrap_or(Color::WHITE);
    let dark = palette.named("dk1").unwrap_or(Color::BLACK);
    let rule = |width: f32| Edge::Line(solid(accent, width));
    let mut parts = StyleDef::new();
    parts.insert(
        "wholeTbl",
        Part {
            fill: Some(Paint::Solid(light)),
            text: Some(dark),
            borders: [
                rule(1.0),
                rule(1.0),
                rule(1.0),
                rule(1.0),
                rule(1.0),
                Edge::None,
            ],
            ..Part::default()
        },
    );
    for name in ["band1H", "band1V"] {
        parts.insert(
            name,
            Part {
                fill: Some(Paint::Solid(tinted(accent, 0.2))),
                ..Part::default()
            },
        );
    }
    let bold = Part {
        bold: Some(true),
        ..Part::default()
    };
    parts.insert("firstCol", bold.clone());
    parts.insert("lastCol", bold.clone());
    parts.insert(
        "lastRow",
        Part {
            borders: [
                Edge::Unset,
                Edge::Unset,
                rule(2.0),
                Edge::Unset,
                Edge::Unset,
                Edge::Unset,
            ],
            ..bold
        },
    );
    parts.insert(
        "firstRow",
        Part {
            fill: Some(Paint::Solid(accent)),
            text: Some(light),
            bold: Some(true),
            ..Part::default()
        },
    );
    parts
}

/// Light Style 1: no fill, rules above and below, faint bands.
fn light_1(palette: &Palette, accent: &str) -> StyleDef {
    let accent = palette.named(accent).unwrap_or(Color::BLACK);
    let text = palette.named("tx1").unwrap_or(Color::BLACK);
    let rule = Edge::Line(solid(accent, 1.0));
    let mut parts = StyleDef::new();
    parts.insert(
        "wholeTbl",
        Part {
            text: Some(text),
            borders: [
                Edge::None,
                Edge::None,
                rule.clone(),
                rule.clone(),
                Edge::None,
                Edge::None,
            ],
            ..Part::default()
        },
    );
    for name in ["band1H", "band1V"] {
        parts.insert(
            name,
            Part {
                fill: Some(Paint::Solid(Color {
                    alpha: 0.2,
                    ..accent
                })),
                ..Part::default()
            },
        );
    }
    let bold = Part {
        bold: Some(true),
        ..Part::default()
    };
    parts.insert("firstCol", bold.clone());
    parts.insert("lastCol", bold.clone());
    parts.insert(
        "firstRow",
        Part {
            borders: [
                Edge::Unset,
                Edge::Unset,
                Edge::Unset,
                rule.clone(),
                Edge::Unset,
                Edge::Unset,
            ],
            ..bold.clone()
        },
    );
    parts.insert(
        "lastRow",
        Part {
            borders: [
                Edge::Unset,
                Edge::Unset,
                rule,
                Edge::Unset,
                Edge::Unset,
                Edge::Unset,
            ],
            ..bold
        },
    );
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_of(xml: &str) -> usize {
        let document = roxmltree::Document::parse(xml).unwrap();
        let rows: Vec<Node<'_>> = children(document.root_element(), "tr").collect();
        let grid = cells(&rows, 3);
        grid.iter()
            .flatten()
            .filter(|cell| matches!(cell, Cell::Covered))
            .count()
    }

    #[test]
    fn merged_cells_cover_their_neighbours() {
        let xml = r#"<t xmlns:a="a"><tr><tc gridSpan="2"/><tc hMerge="1"/><tc/></tr><tr><tc rowSpan="2"/><tc/><tc/></tr><tr><tc vMerge="1"/><tc/><tc/></tr></t>"#;
        assert_eq!(grid_of(xml), 2);
    }

    #[test]
    fn spans_cannot_leave_the_table() {
        let xml = r#"<t><tr><tc gridSpan="9" rowSpan="9"/></tr></t>"#;
        let document = roxmltree::Document::parse(xml).unwrap();
        let rows: Vec<Node<'_>> = children(document.root_element(), "tr").collect();
        let grid = cells(&rows, 3);
        assert!(matches!(
            grid[0][0],
            Cell::Origin {
                rows: 1,
                cols: 3,
                ..
            }
        ));
    }

    #[test]
    fn vertical_cells_turn_their_text() {
        assert_eq!(turn_of("vert270"), -90.0);
        assert_eq!(turn_of("vert"), 90.0);
        assert_eq!(turn_of("horz"), 0.0);
    }

    #[test]
    fn columns_keep_their_stated_widths() {
        let xml = r#"<t><tblGrid><gridCol w="127000"/><gridCol w="381000"/></tblGrid></t>"#;
        let document = roxmltree::Document::parse(xml).unwrap();
        let widths = column_widths(document.root_element());
        assert!((widths[0] - 10.0).abs() < 1e-3 && (widths[1] - 30.0).abs() < 1e-3);
    }

    #[test]
    fn the_default_style_shades_header_and_bands() {
        let palette = Palette::default();
        let style = builtin(&palette, "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}");
        assert_eq!(style["firstRow"].bold, Some(true));
        assert!(style["band1H"].fill.is_some() && style["wholeTbl"].fill.is_some());
        assert!(builtin(&palette, "{2D5ABB26-0587-4C30-8999-92F81FD0307C}").is_empty());
        for id in [
            "{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}",
            "{793D81CF-94F2-401A-BA57-92F5A7B2D0C5}",
            "{3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5}",
        ] {
            assert!(builtin(&palette, id).contains_key("firstRow"), "{id}");
        }
    }
}
