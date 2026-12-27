//! The grid: one widget that draws the whole sheet, not one widget per cell.
//!
//! A frame is a few quads (a line for each row and column, a fill for each
//! stated one, the selection) and one piece of text for each cell with
//! something in it. The renderer keeps the shaped text of cells that stay on
//! screen, so a step of scrolling shapes only the cells that came into view.
//! It reads the viewer and changes nothing; what the pointer does goes out
//! as [`Input`] for the window to act on.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use apochromatic_sheet::{Align, Cell, Column, Hit, Kind, Merged, Row, VerticalAlign};
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::text::{Alignment, LineHeight, Shaping, Text, Wrapping};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, text::Renderer as _};
use iced::mouse::{self, Cursor};
use iced::{
    Border, Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Shadow, Size, Theme,
    alignment, keyboard, window,
};

use super::cache::Key;
use super::colors::{self, Palette};
use super::faces::Typeface;
use super::model::{DEFAULT_WIDTH, Frame, HEADER_SIZE, PAD, ROW_HEIGHT, Resolved, Slot, Viewer};
use super::text as measure;
use crate::ui::Scheme;
use crate::ui::motion::{Motion, Spring};

/// Width of the scrollbars' track and of the thumb in it.
const BAR: f32 = 12.0;
const THUMB: f32 = 6.0;
const THUMB_HOVER: f32 = 8.0;
const THUMB_LEAST: f32 = 28.0;
/// How long the pointer rests on a name before more is said of it.
const HOVER: std::time::Duration = std::time::Duration::from_millis(500);
/// How near the edge of a column name a press resizes it.
const EDGE: f32 = 4.0;

/// What the pointer did, for the window to act on. Points are from the top
/// left of the grid in a left to right sheet, whatever the sheet's side.
#[derive(Debug, Clone)]
pub enum Input {
    Resized(Size),
    /// Pixels to scroll by.
    Wheel {
        dx: f32,
        dy: f32,
    },
    Press {
        point: Point,
        shift: bool,
        command: bool,
        clicks: u8,
    },
    /// The pointer moved with the button held.
    Move(Point),
    /// The button is held with the pointer outside the cells, which scroll.
    Tick(Point),
    Release,
    /// A frame is about to be drawn, sent once for each while something
    /// the window holds is moving.
    Frame(Instant),
}

/// Where the search matches are, for marking them.
#[derive(Debug, Default)]
pub struct Hits {
    pub list: Vec<Hit>,
    pub current: Option<usize>,
}

impl Hits {
    pub fn contains(&self, row: Row, column: Column) -> bool {
        !self.list.is_empty() && self.list.binary_search(&Hit { row, column }).is_ok()
    }
}

/// What the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    Cell(Row, Column),
    ColumnName(Column),
    RowNumber(Row),
    Corner,
    /// The right edge of a column's name, to drag.
    ColumnEdge(Column),
    Vertical {
        thumb: bool,
    },
    Horizontal {
        thumb: bool,
    },
    Outside,
}

#[derive(Debug, Clone, Copy)]
pub struct Bar {
    pub track: Rectangle,
    pub thumb: Rectangle,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Bars {
    pub vertical: Option<Bar>,
    pub horizontal: Option<Bar>,
}

/// The scrollbars for a viewer, from its place and the frame on screen.
pub fn bars(viewer: &Viewer, frame: &Frame, size: Size) -> Bars {
    let (frozen_rows, frozen_columns) = viewer.frozen();
    let shown_rows = frame.rows.len().saturating_sub(frame.frozen_rows) as u64;
    let shown_columns = frame.columns.len().saturating_sub(frame.frozen_columns) as u64;
    let more_rows = viewer.last_anchor_row() > frozen_rows;
    let more_columns = viewer.last_anchor_column() > frozen_columns;
    let mut bars = Bars::default();
    if more_rows {
        let track = Rectangle::new(
            Point::new(size.width - BAR, frame.top),
            Size::new(
                BAR,
                (size.height - frame.top - if more_columns { BAR } else { 0.0 }).max(0.0),
            ),
        );
        let share = shown_rows as f64 / viewer.rows().max(1) as f64;
        let length = (f64::from(track.height) * share).max(f64::from(THUMB_LEAST)) as f32;
        let length = length.min(track.height);
        let at = track.y + (track.height - length) * viewer.vertical_fraction() as f32;
        bars.vertical = Some(Bar {
            track,
            thumb: Rectangle::new(Point::new(track.x, at), Size::new(BAR, length)),
        });
    }
    if more_columns {
        let track = Rectangle::new(
            Point::new(frame.left, size.height - BAR),
            Size::new(
                (size.width - frame.left - if more_rows { BAR } else { 0.0 }).max(0.0),
                BAR,
            ),
        );
        let share = shown_columns as f64 / viewer.columns().max(1) as f64;
        let length = (f64::from(track.width) * share).max(f64::from(THUMB_LEAST)) as f32;
        let length = length.min(track.width);
        let at = track.x + (track.width - length) * viewer.horizontal_fraction() as f32;
        bars.horizontal = Some(Bar {
            track,
            thumb: Rectangle::new(Point::new(at, track.y), Size::new(length, BAR)),
        });
    }
    bars
}

/// What is at a point of the grid.
pub fn locate(frame: &Frame, bars: &Bars, point: Point) -> Spot {
    if let Some(bar) = bars.vertical
        && bar.track.contains(point)
    {
        return Spot::Vertical {
            thumb: bar.thumb.contains(point),
        };
    }
    if let Some(bar) = bars.horizontal
        && bar.track.contains(point)
    {
        return Spot::Horizontal {
            thumb: bar.thumb.contains(point),
        };
    }
    if point.x < 0.0 || point.y < 0.0 || point.x >= frame.size.width || point.y >= frame.size.height
    {
        return Spot::Outside;
    }
    if point.y < frame.top {
        if point.x < frame.left {
            return Spot::Corner;
        }
        let near = frame.columns.iter().enumerate().find(|(at, slot)| {
            let visible = *at < frame.frozen_columns || slot.end() > frame.scroll_left;
            visible && (slot.end() - point.x).abs() <= EDGE && slot.size > 0.0
        });
        if let Some((_, slot)) = near {
            return Spot::ColumnEdge(slot.index);
        }
        return frame
            .column_at(point.x)
            .map_or(Spot::Outside, Spot::ColumnName);
    }
    if point.x < frame.left {
        return frame.row_at(point.y).map_or(Spot::Outside, Spot::RowNumber);
    }
    match (frame.row_at(point.y), frame.column_at(point.x)) {
        (Some(row), Some(column)) => Spot::Cell(row, column),
        _ => Spot::Outside,
    }
}

/// Frame timings, for `APOCHROMATIC_GRID_STATS`.
static DRAWS: AtomicU64 = AtomicU64::new(0);
static DRAW_NANOS: AtomicU64 = AtomicU64::new(0);
static WORST_NANOS: AtomicU64 = AtomicU64::new(0);
static TEXTS: AtomicU64 = AtomicU64::new(0);

fn stats_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("APOCHROMATIC_GRID_STATS").is_some())
}

fn note_draw(started: Instant, texts: u64) {
    let nanos = started.elapsed().as_nanos() as u64;
    let draws = DRAWS.fetch_add(1, Ordering::Relaxed) + 1;
    DRAW_NANOS.fetch_add(nanos, Ordering::Relaxed);
    WORST_NANOS.fetch_max(nanos, Ordering::Relaxed);
    TEXTS.fetch_add(texts, Ordering::Relaxed);
    if draws.is_multiple_of(60) {
        let total = DRAW_NANOS.swap(0, Ordering::Relaxed);
        let worst = WORST_NANOS.swap(0, Ordering::Relaxed);
        let texts = TEXTS.swap(0, Ordering::Relaxed);
        eprintln!(
            "grid: draw {:.2} ms mean, {:.2} ms worst, {} cells with text per draw ({} draws)",
            total as f64 / 60.0 / 1.0e6,
            worst as f64 / 1.0e6,
            texts / 60,
            draws
        );
    }
}

struct State {
    size: Size,
    pressed: bool,
    click: Option<iced::advanced::mouse::Click>,
    modifiers: keyboard::Modifiers,
    switched: u64,
    jumped: u64,
    /// The last frame told to the window.
    framed: Option<Instant>,
    /// The column whose name the pointer rests on, since when, and whether
    /// what is known of it is shown.
    hover: Option<(Column, Instant, bool)>,
    /// 0 to 1: the cells coming into view as another sheet is shown.
    fade: Spring,
    /// 1 to 0: the ring around the cell a jump landed on.
    flash: Spring,
}

impl Default for State {
    fn default() -> Self {
        Self {
            size: Size::ZERO,
            pressed: false,
            click: None,
            modifiers: keyboard::Modifiers::default(),
            switched: 0,
            jumped: 0,
            framed: None,
            hover: None,
            fade: Spring::new(1.0, Motion::DEFAULT_EFFECTS).precision(0.004),
            flash: Spring::new(0.0, Motion::DEFAULT_EFFECTS).precision(0.004),
        }
    }
}

pub struct Grid<'a, Message> {
    viewer: &'a Viewer,
    hits: &'a Hits,
    right_to_left: bool,
    /// Counts sheets shown and jumps made, to start their motion.
    switched: u64,
    jumped: (u64, Row, Column),
    /// What the bubble beside the scrollbar says of a row.
    row_label: &'a dyn Fn(Row) -> String,
    dragging_vertical: bool,
    resizing: bool,
    /// The window wants to hear of every frame.
    moving: bool,
    on_input: Box<dyn Fn(Input) -> Message + 'a>,
}

impl<'a, Message> Grid<'a, Message> {
    pub fn new(
        viewer: &'a Viewer,
        hits: &'a Hits,
        on_input: impl Fn(Input) -> Message + 'a,
        row_label: &'a dyn Fn(Row) -> String,
    ) -> Self {
        Self {
            viewer,
            hits,
            right_to_left: false,
            switched: 0,
            jumped: (0, 0, 0),
            row_label,
            dragging_vertical: false,
            resizing: false,
            moving: false,
            on_input: Box::new(on_input),
        }
    }

    pub fn right_to_left(mut self, right_to_left: bool) -> Self {
        self.right_to_left = right_to_left;
        self
    }

    pub fn switched(mut self, switched: u64) -> Self {
        self.switched = switched;
        self
    }

    pub fn jumped(mut self, count: u64, row: Row, column: Column) -> Self {
        self.jumped = (count, row, column);
        self
    }

    pub fn resizing(mut self, resizing: bool) -> Self {
        self.resizing = resizing;
        self
    }

    pub fn moving(mut self, moving: bool) -> Self {
        self.moving = moving;
        self
    }

    pub fn dragging_vertical(mut self, dragging: bool) -> Self {
        self.dragging_vertical = dragging;
        self
    }

    /// A point of the screen as the left to right sheet it is drawn from.
    fn unmirror(&self, bounds: Rectangle, point: Point) -> Point {
        let x = point.x - bounds.x;
        Point::new(
            if self.right_to_left {
                bounds.width - x
            } else {
                x
            },
            point.y - bounds.y,
        )
    }
}

/// Draws in a grid's own coordinates, mirrored for a right to left sheet.
struct Painter<'r> {
    renderer: &'r mut iced::Renderer,
    origin: Point,
    width: f32,
    right_to_left: bool,
    texts: u64,
}

impl Painter<'_> {
    fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> Rectangle {
        let x = if self.right_to_left {
            self.width - x - width
        } else {
            x
        };
        Rectangle::new(
            Point::new(self.origin.x + x, self.origin.y + y),
            Size::new(width.max(0.0), height.max(0.0)),
        )
    }

    fn layer(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        draw: impl FnOnce(&mut Painter<'_>),
    ) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let bounds = self.rect(x, y, width, height);
        let (origin, total, right_to_left) = (self.origin, self.width, self.right_to_left);
        let mut texts = 0;
        self.renderer.with_layer(bounds, |renderer| {
            let mut inner = Painter {
                renderer,
                origin,
                width: total,
                right_to_left,
                texts: 0,
            };
            draw(&mut inner);
            texts = inner.texts;
        });
        self.texts += texts;
    }

    fn fill(&mut self, x: f32, y: f32, width: f32, height: f32, color: Color) {
        if color.a <= 0.0 || width <= 0.0 || height <= 0.0 {
            return;
        }
        let bounds = self.rect(x, y, width, height);
        self.renderer.fill_quad(
            Quad {
                bounds,
                border: Border::default(),
                shadow: Shadow::default(),
                snap: true,
            },
            color,
        );
    }

    fn rounded(&mut self, x: f32, y: f32, width: f32, height: f32, radius: f32, color: Color) {
        let bounds = self.rect(x, y, width, height);
        self.renderer.fill_quad(
            Quad {
                bounds,
                border: Border::default().rounded(radius),
                shadow: Shadow::default(),
                snap: false,
            },
            color,
        );
    }

    fn ring(&mut self, x: f32, y: f32, width: f32, height: f32, thickness: f32, color: Color) {
        if color.a <= 0.0 {
            return;
        }
        let bounds = self.rect(x, y, width, height);
        self.renderer.fill_quad(
            Quad {
                bounds,
                border: Border {
                    color,
                    width: thickness,
                    radius: 0.0.into(),
                },
                shadow: Shadow::default(),
                snap: true,
            },
            Color::TRANSPARENT,
        );
    }

    /// Text in the box at `x, y`, `width` by `height`, kept inside `clip`.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        content: String,
        (x, y, width, height): (f32, f32, f32, f32),
        clip: (f32, f32, f32, f32),
        look: Look,
        color: Color,
    ) {
        if width <= 0.0 || height <= 0.0 || color.a <= 0.0 || content.is_empty() {
            return;
        }
        let bounds = self.rect(x, y, width, height);
        // The renderer takes a point to anchor the text at: the edge it is
        // aligned to.
        let anchor_x = match look.align {
            Alignment::Center => bounds.x + bounds.width / 2.0,
            Alignment::Right => bounds.x + bounds.width,
            _ => bounds.x,
        };
        let anchor_y = match look.vertical {
            alignment::Vertical::Top => bounds.y,
            alignment::Vertical::Center => bounds.y + bounds.height / 2.0,
            alignment::Vertical::Bottom => bounds.y + bounds.height,
        };
        let clip_rect = self.rect(clip.0, clip.1, clip.2, clip.3);
        self.texts += 1;
        // Texts come cut to their place, and the renderers' own cache breaks
        // lines whatever is asked: with room to spare a rounded pixel does
        // not send the last word to a line below. The anchor places the text,
        // not the width.
        self.renderer.fill_text(
            Text {
                content,
                bounds: Size::new(bounds.width + 400.0, bounds.height),
                size: Pixels(look.size),
                line_height: LineHeight::Absolute(Pixels(look.line)),
                font: look.font,
                align_x: look.align,
                align_y: look.vertical,
                shaping: Shaping::Advanced,
                wrapping: Wrapping::None,
            },
            Point::new(anchor_x, anchor_y),
            color,
            clip_rect,
        );
    }
}

impl Painter<'_> {
    /// The text of a cell. A face without a bold of its own is drawn twice,
    /// as the system does.
    fn cell_text(
        &mut self,
        content: String,
        place: (f32, f32, f32, f32),
        clip: (f32, f32, f32, f32),
        look: Look,
        color: Color,
        face: &Typeface,
    ) {
        if face.doubled {
            let mut beside = place;
            beside.0 += (look.size / 28.0).max(0.5);
            self.text(content.clone(), beside, clip, look, color);
        }
        self.text(content, place, clip, look, color);
    }
}

#[derive(Clone, Copy)]
struct Look {
    size: f32,
    line: f32,
    font: Font,
    align: Alignment,
    vertical: alignment::Vertical,
}

/// What is known of a place in a row: its cell, nothing in it, or that its
/// block has not been read.
#[derive(Clone, Copy)]
enum Known<'b> {
    Missing,
    Empty,
    Cell(&'b apochromatic_sheet::Block, &'b Cell),
}

impl Known<'_> {
    fn text(&self) -> &str {
        match self {
            Known::Cell(block, cell) => block.text(cell),
            _ => "",
        }
    }

    fn filled(&self) -> bool {
        !self.text().is_empty()
    }
}

/// The start of the slot of `first` or the next shown, and the end of the
/// slot of `last` or the one before, as the pixels they cover, even when the
/// ends are scrolled out of view.
fn extent<T: Copy + Into<u64>>(
    slots: &[Slot<T>],
    first: u64,
    last: u64,
    size_of: impl Fn(u64) -> f32,
) -> Option<(f32, f32)> {
    let after = slots.partition_point(|slot| slot.index.into() < first);
    let start_slot = slots.get(after)?;
    let before = slots.partition_point(|slot| slot.index.into() <= last);
    let end_slot = slots.get(before.checked_sub(1)?)?;
    let start_index: u64 = start_slot.index.into();
    let end_index: u64 = end_slot.index.into();
    if start_index > last
        || end_index < first
        || start_index.saturating_sub(first) > 4000
        || last.saturating_sub(end_index) > 4000
    {
        return None;
    }
    let start = start_slot.start - (first..start_index).map(&size_of).sum::<f32>();
    let end = end_slot.end() + (end_index + 1..=last).map(&size_of).sum::<f32>();
    Some((start, end))
}

impl<Message> Grid<'_, Message> {
    fn draw_all(
        &self,
        painter: &mut Painter<'_>,
        pal: &Palette,
        fade: f32,
        flash: f32,
        bounds: Rectangle,
    ) {
        let viewer = self.viewer;
        let size = bounds.size();
        let frame = viewer.frame_in(size);
        let z = viewer.scale();

        self.repaint_whole(painter, bounds);

        // The four parts: the frozen corner, frozen rows, frozen columns,
        // and the part that scrolls. Each clips what it draws.
        let rows = |frozen: bool| -> &[Slot<Row>] {
            if frozen {
                &frame.rows[..frame.frozen_rows]
            } else {
                &frame.rows[frame.frozen_rows..]
            }
        };
        let columns = |frozen: bool| -> &[Slot<Column>] {
            if frozen {
                &frame.columns[..frame.frozen_columns]
            } else {
                &frame.columns[frame.frozen_columns..]
            }
        };
        for frozen_rows in [false, true] {
            for frozen_columns in [false, true] {
                let (row_slots, column_slots) = (rows(frozen_rows), columns(frozen_columns));
                if row_slots.is_empty() || column_slots.is_empty() {
                    continue;
                }
                let x0 = if frozen_columns {
                    frame.left
                } else {
                    frame.scroll_left
                };
                let x1 = if frozen_columns {
                    frame.scroll_left
                } else {
                    size.width
                };
                let y0 = if frozen_rows {
                    frame.top
                } else {
                    frame.scroll_top
                };
                let y1 = if frozen_rows {
                    frame.scroll_top
                } else {
                    size.height
                };
                painter.layer(x0, y0, x1 - x0, y1 - y0, |painter| {
                    self.draw_part(
                        painter,
                        pal,
                        row_slots,
                        column_slots,
                        (x0, y0, x1, y1),
                        fade,
                        z,
                    );
                });
            }
        }

        self.draw_headers(painter, pal, &frame, z, size);
        // In a layer of their own: outside one they lie under the cells,
        // whose fills would cover them.
        painter.layer(0.0, 0.0, size.width, size.height, |painter| {
            // The line under what is frozen.
            if frame.frozen_rows > 0 {
                painter.fill(
                    frame.left,
                    frame.scroll_top - 1.0,
                    size.width - frame.left,
                    1.0,
                    pal.line_strong,
                );
            }
            if frame.frozen_columns > 0 {
                painter.fill(
                    frame.scroll_left - 1.0,
                    frame.top,
                    1.0,
                    size.height - frame.top,
                    pal.line_strong,
                );
            }
            self.draw_selection_ring(painter, pal, &frame, flash, size);
        });
        let bars = bars(viewer, &frame, size);
        painter.layer(0.0, 0.0, size.width, size.height, |painter| {
            self.draw_bars(painter, pal, &bars, &frame);
        });
    }

    /// Has the software renderer paint the window in one piece when the grid
    /// has moved. It repaints what differs from the last frame, in regions,
    /// and goes through everything on screen for each: a scrolled grid is
    /// dozens of them. A layer whose bounds changed is one region, and one
    /// centered on the window's corner is the first it looks at, which takes
    /// in the others. The layer is empty and costs the GPU nothing.
    ///
    /// The renderer then looks for what only moved (`scroll.rs` in
    /// iced_tiny_skia), and paints the whole window where it finds little.
    fn repaint_whole(&self, painter: &mut Painter<'_>, bounds: Rectangle) {
        let viewer = self.viewer;
        let anchor = viewer.anchor;
        let mut hasher = DefaultHasher::new();
        (anchor.row, anchor.column, viewer.zoom, self.switched).hash(&mut hasher);
        (anchor.dy.to_bits(), anchor.dx.to_bits()).hash(&mut hasher);
        viewer.cache.version.hash(&mut hasher);
        let nudge = (hasher.finish() % 4096) as f32 / 64.0;
        let (right, bottom) = (
            bounds.x + bounds.width + nudge,
            bounds.y + bounds.height + nudge,
        );
        painter.renderer.with_layer(
            Rectangle::new(
                Point::new(-right, -bottom),
                Size::new(right * 2.0, bottom * 2.0),
            ),
            |_| {},
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_part(
        &self,
        painter: &mut Painter<'_>,
        pal: &Palette,
        row_slots: &[Slot<Row>],
        column_slots: &[Slot<Column>],
        (x0, y0, x1, y1): (f32, f32, f32, f32),
        fade: f32,
        z: f32,
    ) {
        let viewer = self.viewer;
        let (Some(first_row), Some(last_row), Some(first_column), Some(last_column)) = (
            row_slots.first(),
            row_slots.last(),
            column_slots.first(),
            column_slots.last(),
        ) else {
            return;
        };
        let pad = viewer.widths.pad() * z;

        // The software renderer does not cut text at the edge of a layer, so
        // what is frozen covers what slid under it. The rest lies on the
        // page's own surface, as each fill of a whole screen costs it time.
        if viewer.frozen().0 > 0 && !viewer.named() || viewer.frozen().1 > 0 {
            painter.fill(x0, y0, x1 - x0, y1 - y0, pal.surface);
        }

        // Lines first: fills and merged cells that follow cover them. They
        // end where the data does.
        if viewer.layout.grid_lines {
            let line = colors::fade(pal.line, fade.max(0.35));
            let thin = thickness(1.0);
            let width = last_column.end().min(x1) - x0;
            let height = last_row.end().min(y1) - y0;
            for slot in column_slots {
                painter.fill(slot.end() - thin, y0, thin, height, line);
            }
            for slot in row_slots {
                painter.fill(x0, slot.end() - thin, width, thin, line);
            }
        }

        // Text that began in a column scrolled out of view still runs into
        // the empty cells beside it.
        let ghosts = self.ghosts(first_column, x0);
        let all_columns: Vec<Slot<Column>>;
        let ghost_count = ghosts.len();
        let column_slots = if ghosts.is_empty() {
            column_slots
        } else {
            all_columns = ghosts
                .into_iter()
                .chain(column_slots.iter().copied())
                .collect();
            &all_columns
        };

        let merged: Vec<Merged> = viewer
            .merged
            .touching(
                first_row.index..last_row.index + 1,
                first_column.index..last_column.index + 1,
            )
            .copied()
            .collect();
        let covered = |row: Row, column: Column| {
            merged.iter().any(|m| {
                row >= m.row
                    && row < m.row.saturating_add(u64::from(m.rows))
                    && column >= m.column
                    && column < m.column.saturating_add(m.columns)
            })
        };

        let mut borders: Vec<(f32, f32, f32, f32, Color)> = Vec::new();
        let mut known: Vec<Known<'_>> = Vec::with_capacity(column_slots.len());
        for slot in row_slots {
            let row = slot.index;
            known.clear();
            known.resize(column_slots.len(), Known::Empty);
            let mut previous: Option<Key> = None;
            for (at, column) in column_slots.iter().enumerate() {
                let key = Key::of(row, column.index);
                if previous == Some(key) {
                    continue;
                }
                previous = Some(key);
                let Some(block) = viewer.cache.block(key) else {
                    // Every column of the band is missing.
                    for (other_at, other) in column_slots.iter().enumerate().skip(at) {
                        if Key::of(row, other.index) != key {
                            break;
                        }
                        known[other_at] = Known::Missing;
                    }
                    continue;
                };
                for cell in block.row(row) {
                    if let Ok(found) = column_slots.binary_search_by_key(&cell.column, |s| s.index)
                    {
                        known[found] = Known::Cell(block, cell);
                    }
                }
            }

            for (at, column) in column_slots.iter().enumerate() {
                let place = known[at];
                let (x, y, w, h) = (column.start, slot.start, column.size, slot.size);
                let ghost = at < ghost_count;
                let Known::Cell(block, cell) = place else {
                    if ghost {
                        continue;
                    }
                    if matches!(place, Known::Missing) && viewer.rows() > 0 {
                        let share = [0.34, 0.5, 0.62, 0.42, 0.56]
                            [((row * 31 + u64::from(column.index) * 17) % 5) as usize];
                        let bar = (w - pad * 2.0).max(0.0) * share;
                        painter.rounded(
                            x + pad,
                            y + (h - 8.0 * z) / 2.0,
                            bar,
                            8.0 * z,
                            4.0 * z,
                            pal.placeholder,
                        );
                    }
                    if self.hits.contains(row, column.index) {
                        painter.fill(x, y, w, h, colors::fade(pal.hit, fade));
                    }
                    continue;
                };
                if !merged.is_empty() && covered(row, column.index) {
                    continue;
                }
                let resolved = viewer.style(cell.style);
                let style = &resolved.style;
                if ghost && (cell.kind != Kind::Text || style.wrap) {
                    continue;
                }
                let fill = style.fill;
                if let Some(color) = fill.filter(|_| !ghost) {
                    painter.fill(x, y, w, h, colors::fade(colors::from_rgb(color), fade));
                }
                if !ghost {
                    if self.hits.contains(row, column.index) {
                        painter.fill(x, y, w, h, colors::fade(pal.hit, fade));
                    }
                    add_borders(&mut borders, style, (x, y, w, h), (x0, y0), pal, z);
                }
                let text = match (block.text(cell), cell.kind) {
                    // A mark, clearly not empty text.
                    ("", Kind::Missing) => "\u{2013}",
                    (text, _) => text,
                };
                if text.is_empty() {
                    continue;
                }
                // How far the text may reach: into empty cells beside it.
                let alignment = resolve_align(style.align, cell.kind, self.right_to_left);
                let run = if cell.kind == Kind::Text && !style.wrap {
                    reach(
                        &known,
                        column_slots,
                        at,
                        alignment,
                        &merged,
                        row,
                        viewer.columns(),
                    )
                } else {
                    Reach {
                        left: x,
                        right: x + w,
                        open: false,
                    }
                };
                let (reach_left, reach_right) = (run.left, run.right);
                if ghost && reach_right <= x0 {
                    continue;
                }
                let ink = colors::fade(colors::ink(style.color, fill, pal), fade);
                let ink = if cell.kind == Kind::Missing {
                    colors::fade(pal.header_ink, fade * 0.8)
                } else if cell.kind == Kind::Error && style.color.is_none() {
                    colors::fade(pal.error, fade)
                } else {
                    ink
                };
                let text_size = resolved.size * z;
                let line = resolved.line * z;
                let advances = resolved.face.advances();
                let spare = match cell.kind {
                    Kind::Number => viewer.widths.spare() * z,
                    _ => 0.0,
                };
                let clip = (
                    reach_left.max(x0),
                    y.max(y0),
                    (reach_right.min(x1) - reach_left.max(x0)).max(0.0),
                    (y + h).min(y1) - y.max(y0),
                );
                let indent = f32::from(style.indent) * 9.0 * z;
                let left = reach_left
                    + pad
                    + if alignment == Alignment::Left {
                        indent
                    } else {
                        0.0
                    };
                // Past the view's edge a text goes on a little, so that no
                // ellipsis shows where nothing is missing.
                let beyond = if run.open { 80.0 * z } else { 0.0 };
                let inner = ((reach_right - pad) - left).max(1.0) + beyond;
                let (shown, vertical) = if style.wrap {
                    wrapped(text, (inner, h), text_size, line, resolved, z)
                } else {
                    let whole = measure::one_line(text);
                    let shown = measure::fit(&whole, inner + spare, text_size, advances);
                    (
                        shown.unwrap_or_else(|| whole.into_owned()),
                        vertical(style.vertical, h, line, z),
                    )
                };
                if reach_left < x - 0.5 || reach_right > x + w + 0.5 {
                    // Text running into its neighbours hides the lines it
                    // crosses, and only those.
                    let used = advances.width(&shown, text_size);
                    let start = match alignment {
                        Alignment::Right => left + inner - used,
                        Alignment::Center => left + (inner - used) / 2.0,
                        _ => left,
                    };
                    let end = (start + used).min(reach_right - 1.0);
                    let cover = colors::fade(pal.surface, fade);
                    for (slot, known) in column_slots.iter().zip(&known) {
                        let edge = slot.end();
                        let filled = matches!(known, Known::Cell(_, cell)
                            if viewer.style(cell.style).style.fill.is_some());
                        if edge > start && edge < end && !filled {
                            painter.fill(edge - 1.0, y, 1.0, h - 1.0, cover);
                        }
                    }
                }
                let look = Look {
                    size: text_size,
                    line,
                    font: resolved.face.font_for(&shown),
                    align: alignment,
                    vertical,
                };
                if style.underline || style.strike {
                    self.draw_strokes(
                        painter,
                        resolved,
                        &look,
                        &shown,
                        (left, y, inner, h),
                        ink,
                        z,
                    );
                }
                let place = (left, y, inner, h);
                painter.cell_text(shown, place, clip, look, ink, &resolved.face);
            }
        }
        let column_slots = column_slots.get(ghost_count..).unwrap_or_default();

        for m in &merged {
            self.draw_merged(
                painter,
                pal,
                (row_slots, column_slots),
                m,
                (x0, y0, x1, y1),
                fade,
                z,
                &mut borders,
            );
        }

        for (x, y, w, h, color) in borders {
            painter.fill(x, y, w, h, colors::fade(color, fade));
        }

        self.draw_selection(painter, pal, row_slots, column_slots);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_merged(
        &self,
        painter: &mut Painter<'_>,
        pal: &Palette,
        (row_slots, column_slots): (&[Slot<Row>], &[Slot<Column>]),
        merged: &Merged,
        (x0, y0, x1, y1): (f32, f32, f32, f32),
        fade: f32,
        z: f32,
        borders: &mut Vec<(f32, f32, f32, f32, Color)>,
    ) {
        let viewer = self.viewer;
        let last_row = merged
            .row
            .saturating_add(u64::from(merged.rows))
            .saturating_sub(1);
        let last_column = merged
            .column
            .saturating_add(merged.columns)
            .saturating_sub(1);
        let Some((top, bottom)) = extent(row_slots, merged.row, last_row, |row| {
            viewer.row_height(row)
        }) else {
            return;
        };
        let Some((left, right)) = extent(
            column_slots,
            u64::from(merged.column),
            u64::from(last_column),
            |column| viewer.column_width(Column::try_from(column).unwrap_or(Column::MAX)),
        ) else {
            return;
        };
        let (w, h) = (right - left, bottom - top);
        let anchor = viewer.cache.cell(merged.row, merged.column);
        let resolved = anchor.map(|(_, cell)| viewer.style(cell.style));
        let fill = resolved.as_ref().and_then(|resolved| resolved.style.fill);
        // Merged cells always have a fill, which also hides the lines inside.
        painter.fill(
            left,
            top,
            w,
            h,
            colors::fade(
                fill.map_or(pal.surface, colors::from_rgb),
                1.0f32.min(fade.max(0.0) + 0.0).max(fade),
            ),
        );
        if self.hits.contains(merged.row, merged.column) {
            painter.fill(left, top, w, h, colors::fade(pal.hit, fade));
        }
        let (Some((block, cell)), Some(resolved)) = (anchor, resolved) else {
            return;
        };
        let style = &resolved.style;
        add_borders(borders, style, (left, top, w, h), (x0, y0), pal, z);
        let text = block.text(cell);
        if text.is_empty() {
            return;
        }
        let size = resolved.size * z;
        let line = resolved.line * z;
        let alignment = resolve_align(style.align, cell.kind, self.right_to_left);
        let ink = colors::fade(colors::ink(style.color, fill, pal), fade);
        let pad = viewer.widths.pad() * z;
        let inner = (w - pad * 2.0).max(1.0);
        let (shown, vertical) = if style.wrap {
            wrapped(text, (inner, h), size, line, resolved, z)
        } else {
            let whole = measure::one_line(text);
            (
                measure::fit(&whole, inner, size, resolved.face.advances())
                    .unwrap_or_else(|| whole.into_owned()),
                vertical(style.vertical, h, line, z),
            )
        };
        let look = Look {
            size,
            line,
            font: resolved.face.font_for(&shown),
            align: alignment,
            vertical,
        };
        let clip = (
            left.max(x0),
            top.max(y0),
            (right.min(x1) - left.max(x0)).max(0.0),
            (bottom.min(y1) - top.max(y0)).max(0.0),
        );
        if style.underline || style.strike {
            self.draw_strokes(
                painter,
                resolved,
                &look,
                &shown,
                (left + pad, top, inner, h),
                ink,
                z,
            );
        }
        let place = (left + pad, top, inner, h);
        painter.cell_text(shown, place, clip, look, ink, &resolved.face);
    }

    /// Lines under or through each line of a cell's text.
    #[allow(clippy::too_many_arguments)]
    fn draw_strokes(
        &self,
        painter: &mut Painter<'_>,
        resolved: &Resolved,
        look: &Look,
        shown: &str,
        (x, y, width, height): (f32, f32, f32, f32),
        ink: Color,
        z: f32,
    ) {
        let (style, face) = (&resolved.style, &resolved.face);
        let count = shown.split('\n').count().max(1) as f32;
        let block = count * look.line;
        let top = match look.vertical {
            alignment::Vertical::Top => y,
            alignment::Vertical::Center => y + (height - block) / 2.0,
            alignment::Vertical::Bottom => y + height - block,
        };
        for (at, line) in shown.split('\n').enumerate() {
            let used = face.advances().width(line, look.size).min(width);
            let start = match look.align {
                Alignment::Right => x + width - used,
                Alignment::Center => x + (width - used) / 2.0,
                _ => x,
            };
            let baseline = top + (at as f32 + 0.5) * look.line + look.size * face.baseline();
            if style.underline {
                painter.fill(start, baseline + z, used, 1.0, ink);
            }
            if style.strike {
                painter.fill(start, baseline - look.size * 0.3, used, 1.0, ink);
            }
        }
    }

    /// The column whose name is at a point.
    fn name_at(&self, size: Size, point: Point) -> Option<Column> {
        let frame = self.viewer.frame_in(size);
        (point.y >= 0.0 && point.y < frame.top)
            .then(|| frame.column_at(point.x))
            .flatten()
    }

    /// What there is to say of a column that its name does not show: the
    /// whole name where it is cut, the description and the kind.
    fn about(&self, column: Column) -> Option<Vec<String>> {
        let viewer = self.viewer;
        let field = viewer.layout.fields.get(column as usize);
        let name = match field {
            Some(field) => field.name.as_str(),
            None if viewer.named() => viewer.cache.text(0, column)?,
            None => return None,
        };
        let z = viewer.scale();
        let room = viewer.column_width(column) - PAD * z;
        let cut = |text: &str, bold| measure::interface(bold).width(text, HEADER_SIZE * z) > room;
        let mut lines = vec![measure::one_line(name).into_owned()];
        let more = field.is_some_and(|field| !field.label.is_empty() || !field.kind.is_empty());
        if let Some(field) = field {
            for text in [&field.label, &field.kind] {
                if !text.is_empty() {
                    lines.push(measure::one_line(text).into_owned());
                }
            }
        }
        (more || cut(name, true)).then_some(lines)
    }

    /// The tooltip under a column's name.
    fn draw_about(&self, painter: &mut Painter<'_>, pal: &Palette, column: Column, size: Size) {
        const SIZE: f32 = 12.0;
        const LINE: f32 = 18.0;
        let frame = self.viewer.frame_in(size);
        let (Some(slot), Some(lines)) = (frame.column(column), self.about(column)) else {
            return;
        };
        let most = (size.width - 40.0).clamp(80.0, 420.0);
        let widest = lines
            .iter()
            .enumerate()
            .map(|(at, line)| measure::interface(at == 0).width(line, SIZE))
            .fold(0.0, f32::max)
            // The widths are of the cells' font, and labels are set wider.
            .mul_add(1.06, 0.0)
            .min(most);
        let (width, height) = (widest.ceil() + 24.0, lines.len() as f32 * LINE + 10.0);
        let x = slot
            .start
            .max(frame.left)
            .min(size.width - width - 8.0)
            .max(4.0);
        let y = frame.top + 6.0;
        painter.rounded(x, y, width, height, 8.0, pal.bubble);
        for (at, line) in lines.into_iter().enumerate() {
            let line = measure::fit(&line, widest + 1.0, SIZE, measure::interface(at == 0))
                .unwrap_or(line);
            let place = (x + 10.0, y + 5.0 + at as f32 * LINE, widest + 1.0, LINE);
            let look = Look {
                size: SIZE,
                line: LINE,
                font: crate::ui::Type::LabelMedium.font(at == 0),
                align: if self.right_to_left {
                    Alignment::Right
                } else {
                    Alignment::Left
                },
                vertical: alignment::Vertical::Center,
            };
            let ink = colors::fade(pal.bubble_ink, if at == 0 { 1.0 } else { 0.8 });
            painter.text(line, place, place, look, ink);
        }
    }

    /// The columns just left of the ones on screen, whose text may reach
    /// into view.
    fn ghosts(&self, first: &Slot<Column>, x0: f32) -> Vec<Slot<Column>> {
        const MOST: Column = 8;
        let (_, frozen) = self.viewer.frozen();
        if first.index <= frozen || first.start > x0 + 0.5 {
            return Vec::new();
        }
        let mut ghosts = Vec::new();
        let mut start = first.start;
        for index in (first.index.saturating_sub(MOST).max(frozen)..first.index).rev() {
            let size = self.viewer.column_width(index);
            if size > 0.0 {
                start -= size;
                ghosts.push(Slot { index, start, size });
            }
        }
        ghosts.reverse();
        ghosts
    }

    /// The tint over the selected cells, and the border of the one that
    /// takes keys.
    fn draw_selection(
        &self,
        painter: &mut Painter<'_>,
        pal: &Palette,
        row_slots: &[Slot<Row>],
        column_slots: &[Slot<Column>],
    ) {
        let viewer = self.viewer;
        let area = viewer.area();
        let range = |slots: &[Slot<Row>]| -> Option<(f32, f32)> {
            let from = slots.partition_point(|slot| slot.index < area.top);
            let to = slots.partition_point(|slot| slot.index <= area.bottom);
            (from < to).then_some((slots.get(from)?.start, slots.get(to.checked_sub(1)?)?.end()))
        };
        let column_range = |slots: &[Slot<Column>]| -> Option<(f32, f32)> {
            let from = slots.partition_point(|slot| slot.index < area.left);
            let to = slots.partition_point(|slot| slot.index <= area.right);
            (from < to).then_some((slots.get(from)?.start, slots.get(to.checked_sub(1)?)?.end()))
        };
        let (Some((top, bottom)), Some((left, right))) =
            (range(row_slots), column_range(column_slots))
        else {
            return;
        };
        if area.cells() > 1 {
            painter.fill(left, top, right - left, bottom - top, pal.selection);
        }
    }

    /// The border of the active cell, drawn above every part so it is whole
    /// across the lines between them, and the ring a jump leaves.
    fn draw_selection_ring(
        &self,
        painter: &mut Painter<'_>,
        pal: &Palette,
        frame: &Frame,
        flash: f32,
        size: Size,
    ) {
        let viewer = self.viewer;
        let area = viewer.area();
        let z = viewer.scale();
        let (row, column) = viewer.selection.active;
        let merged = viewer.merged.covering(row, column).copied();
        let (last_row, last_column) = match merged {
            Some(m) => (
                m.row + u64::from(m.rows) - 1,
                u64::from(m.column) + u64::from(m.columns) - 1,
            ),
            None => (row, u64::from(column)),
        };
        let in_names = row == 0 && viewer.named();
        let rows = if in_names {
            Some((0.0, frame.top))
        } else {
            extent(&frame.rows, row, last_row, |index| viewer.row_height(index))
        };
        let columns = extent(&frame.columns, u64::from(column), last_column, |index| {
            viewer.column_width(Column::try_from(index).unwrap_or(Column::MAX))
        });
        let (rows, columns) = (
            rows.filter(|_| in_names || frame.row(row).is_some() || merged.is_some()),
            columns.filter(|_| frame.column(column).is_some() || merged.is_some()),
        );
        let clip = |x: f32, y: f32, w: f32, h: f32| -> Option<(f32, f32, f32, f32)> {
            // Cells under the frozen parts or the headers are not drawn on.
            let left = if frame
                .column(column)
                .is_some_and(|slot| frame.column_index_frozen(slot.index))
            {
                frame.left
            } else {
                frame.scroll_left
            };
            let top = if in_names {
                0.0
            } else if frame
                .row(row)
                .is_some_and(|slot| frame.row_index_frozen(slot.index))
            {
                frame.top
            } else {
                frame.scroll_top
            };
            let (x0, y0) = (x.max(left), y.max(top));
            let (x1, y1) = ((x + w).min(size.width), (y + h).min(size.height));
            (x1 > x0 && y1 > y0).then_some((x0, y0, x1 - x0, y1 - y0))
        };
        if let (Some((top, bottom)), Some((left, right))) = (rows, columns)
            && let Some((x, y, w, h)) = clip(left, top, right - left, bottom - top)
        {
            painter.ring(x, y, w, h, 2.0, pal.primary);
            if flash > 0.01 {
                let grow = (1.0 - flash) * 10.0 * z;
                painter.ring(
                    x - grow - 2.0,
                    y - grow - 2.0,
                    w + 2.0 * grow + 4.0,
                    h + 2.0 * grow + 4.0,
                    2.0,
                    colors::fade(pal.primary, flash * 0.6),
                );
            }
        }
        // The edge of a range of several cells.
        if area.cells() > 1 {
            let range_rows = extent(&frame.rows, area.top, area.bottom, |index| {
                viewer.row_height(index)
            });
            let range_columns = extent(
                &frame.columns,
                u64::from(area.left),
                u64::from(area.right),
                |index| viewer.column_width(Column::try_from(index).unwrap_or(Column::MAX)),
            );
            if let (Some((top, bottom)), Some((left, right))) = (range_rows, range_columns) {
                let x = left.max(frame.left);
                let y = top.max(frame.top);
                let w = right.min(size.width) - x;
                let h = bottom.min(size.height) - y;
                if w > 0.0 && h > 0.0 {
                    painter.layer(
                        frame.left,
                        frame.top,
                        size.width - frame.left,
                        size.height - frame.top,
                        |painter| {
                            painter.ring(x, y, w, h, 1.0, colors::fade(pal.primary, 0.75));
                        },
                    );
                }
            }
        }
    }

    fn draw_headers(
        &self,
        painter: &mut Painter<'_>,
        pal: &Palette,
        frame: &Frame,
        z: f32,
        size: Size,
    ) {
        let viewer = self.viewer;
        let area = viewer.area();
        let named = viewer.layout.header;
        let small = HEADER_SIZE * z;
        let line = 16.0 * z;
        let thin = thickness(1.0);
        let font = crate::ui::Type::LabelMedium.font(false);
        let look = |align: Alignment| Look {
            size: small,
            line,
            font,
            align,
            vertical: alignment::Vertical::Center,
        };

        // Where rows or columns are hidden, the line between their neighbours
        // is stronger.
        let hidden = colors::fade(pal.header_ink, 0.6);
        // The numbers stand beside the cells, on whichever side those are.
        let beside = if self.right_to_left {
            Alignment::Left
        } else {
            Alignment::Right
        };

        // Row numbers.
        painter.layer(
            0.0,
            frame.top,
            frame.left,
            size.height - frame.top,
            |painter| {
                painter.fill(
                    0.0,
                    frame.top,
                    frame.left,
                    size.height - frame.top,
                    pal.header,
                );
                for (at, slot) in frame.rows.iter().enumerate() {
                    let selected = (area.top..=area.bottom).contains(&slot.index);
                    let start = if at < frame.frozen_rows {
                        slot.start
                    } else {
                        slot.start.max(frame.scroll_top)
                    };
                    if selected {
                        painter.fill(0.0, start, frame.left, slot.end() - start, pal.selection);
                    }
                    painter.fill(0.0, slot.end() - thin, frame.left, thin, pal.line);
                    let ink = if selected {
                        pal.primary
                    } else {
                        pal.header_ink
                    };
                    painter.text(
                        (slot.index + 1).to_string(),
                        (0.0, slot.start, frame.left - PAD * z, slot.size),
                        (0.0, start, frame.left, slot.end() - start),
                        look(beside),
                        ink,
                    );
                    let next = slot.index + 1;
                    if next < viewer.rows() && viewer.row_height(next) <= 0.0 {
                        painter.fill(0.0, slot.end() - 2.0, frame.left, 2.0, hidden);
                    }
                }
                painter.fill(
                    frame.left - thin,
                    frame.top,
                    thin,
                    size.height - frame.top,
                    pal.line,
                );
            },
        );

        // Column names, the frozen ones and the ones that scroll.
        for frozen in [false, true] {
            let (from, to) = if frozen {
                (0, frame.frozen_columns)
            } else {
                (frame.frozen_columns, frame.columns.len())
            };
            let (x0, x1) = if frozen {
                (frame.left, frame.scroll_left)
            } else {
                (frame.scroll_left, size.width)
            };
            painter.layer(x0, 0.0, x1 - x0, frame.top, |painter| {
                painter.fill(x0, 0.0, x1 - x0, frame.top, pal.header);
                for slot in &frame.columns[from..to] {
                    let selected = (area.left..=area.right).contains(&slot.index);
                    if selected {
                        painter.fill(slot.start, 0.0, slot.size, frame.top, pal.selection);
                    }
                    if named && self.hits.contains(0, slot.index) {
                        painter.fill(slot.start, 0.0, slot.size, frame.top, pal.hit);
                    }
                    painter.fill(slot.end() - thin, 0.0, thin, frame.top, pal.line);
                    let next = slot.index + 1;
                    if next < viewer.columns() && viewer.column_width(next) <= 0.0 {
                        painter.fill(slot.end() - 2.0, 0.0, 2.0, frame.top, hidden);
                    }
                    let field = viewer.layout.fields.get(slot.index as usize);
                    let name = if let Some(field) = field.filter(|field| !field.name.is_empty()) {
                        Some(measure::one_line(&field.name).into_owned())
                    } else if named {
                        viewer
                            .cache
                            .text(0, slot.index)
                            .filter(|text| !text.is_empty())
                            .map(|text| measure::one_line(text).into_owned())
                    } else {
                        None
                    };
                    let (label, strong) = match name {
                        Some(name) => (name, true),
                        None => (measure::column_name(slot.index), false),
                    };
                    let ink = if selected {
                        pal.primary
                    } else {
                        pal.header_ink
                    };
                    let font = if strong {
                        crate::ui::Type::LabelMedium.font(true)
                    } else {
                        font
                    };
                    let mut look = look(Alignment::Center);
                    look.font = font;
                    let wide = slot.size - PAD * z;
                    let left = slot.start + PAD * z * 0.5;
                    let clip = (x0, 0.0, x1 - x0, frame.top);
                    let cut = |label: String, size: f32, bold: bool| {
                        measure::fit(&label, wide, size, measure::interface(bold)).unwrap_or(label)
                    };
                    match field.filter(|field| !field.label.is_empty()) {
                        // A longer description under the name, quieter.
                        Some(field) => {
                            let half = frame.top / 2.0;
                            painter.text(
                                cut(label, look.size, strong),
                                (left, 2.0, wide, half),
                                clip,
                                look,
                                ink,
                            );
                            let mut lower = look;
                            lower.font = crate::ui::Type::LabelMedium.font(false);
                            lower.size = look.size - 1.0;
                            let text = measure::one_line(&field.label).into_owned();
                            painter.text(
                                cut(text, lower.size, false),
                                (left, half, wide, half - 2.0),
                                clip,
                                lower,
                                colors::fade(pal.header_ink, 0.75),
                            );
                        }
                        None => painter.text(
                            cut(label, look.size, strong),
                            (left, 0.0, wide, frame.top),
                            clip,
                            look,
                            ink,
                        ),
                    }
                }
                painter.fill(x0, frame.top - thin, x1 - x0, thin, pal.line);
            });
        }

        // The corner selects everything.
        painter.fill(0.0, 0.0, frame.left, frame.top, pal.header);
        if viewer.selection.extent == super::model::Extent::All {
            painter.fill(0.0, 0.0, frame.left, frame.top, pal.selection);
        }
        painter.fill(0.0, frame.top - thin, frame.left, thin, pal.line);
        painter.fill(frame.left - thin, 0.0, thin, frame.top, pal.line);
    }

    fn draw_bars(&self, painter: &mut Painter<'_>, pal: &Palette, bars: &Bars, frame: &Frame) {
        let thumb = |painter: &mut Painter<'_>, bar: &Bar, vertical: bool, lit: bool| {
            let alpha = if lit { 0.7 } else { 0.35 };
            let side = if lit { THUMB_HOVER } else { THUMB };
            let color = colors::fade(pal.thumb, alpha);
            if vertical {
                painter.rounded(
                    bar.thumb.x + (BAR - side) / 2.0,
                    bar.thumb.y,
                    side,
                    bar.thumb.height,
                    side / 2.0,
                    color,
                );
            } else {
                painter.rounded(
                    bar.thumb.x,
                    bar.thumb.y + (BAR - side) / 2.0,
                    bar.thumb.width,
                    side,
                    side / 2.0,
                    color,
                );
            }
        };
        if let Some(bar) = &bars.vertical {
            thumb(painter, bar, true, self.dragging_vertical);
            if self.dragging_vertical {
                let row = self.viewer.anchor.row;
                let label = (self.row_label)(row);
                let size = HEADER_SIZE * self.viewer.scale() + 2.0;
                let width = measure::interface(false).width(&label, size) + 24.0;
                let height = 28.0;
                let x = bar.track.x - width - 6.0;
                let y = (bar.thumb.y + (bar.thumb.height - height) / 2.0)
                    .clamp(frame.top, (frame.size.height - height).max(frame.top));
                painter.rounded(x, y, width, height, 8.0, pal.bubble);
                painter.text(
                    label,
                    (x, y, width, height),
                    (x, y, width, height),
                    Look {
                        size,
                        line: 16.0,
                        font: crate::ui::Type::LabelMedium.font(false),
                        align: Alignment::Center,
                        vertical: alignment::Vertical::Center,
                    },
                    pal.bubble_ink,
                );
            }
        }
        if let Some(bar) = &bars.horizontal {
            thumb(painter, bar, false, false);
        }
    }
}

fn resolve_align(align: Align, kind: Kind, right_to_left: bool) -> Alignment {
    match align {
        Align::Left => Alignment::Left,
        Align::Center => Alignment::Center,
        Align::Right => Alignment::Right,
        Align::General => match kind {
            Kind::Text if right_to_left => Alignment::Right,
            Kind::Text | Kind::Missing => Alignment::Left,
            Kind::Number => Alignment::Right,
            Kind::Truth | Kind::Error => Alignment::Center,
        },
    }
}

/// Where in the cell the text sits. Text that has the usual bottom
/// alignment in a row of the usual height is centered, as a viewer shows it.
fn vertical(align: VerticalAlign, height: f32, line: f32, z: f32) -> alignment::Vertical {
    match align {
        VerticalAlign::Top if height > line + 12.0 * z => alignment::Vertical::Top,
        VerticalAlign::Bottom if height > line + 12.0 * z => alignment::Vertical::Bottom,
        _ => alignment::Vertical::Center,
    }
}

/// The lines of a wrapped cell that fit its height, whole ones only, and
/// where they sit: as the file says when all of them are there, and from
/// the top when they are not.
fn wrapped(
    text: &str,
    (width, height): (f32, f32),
    size: f32,
    line: f32,
    look: &Resolved,
    z: f32,
) -> (String, alignment::Vertical) {
    let most = ((height + 2.0 * z) / line).floor().max(1.0) as usize;
    let clipped = match text.char_indices().nth(measure::WRAPPED_CHARS) {
        Some((end, _)) => text.get(..end).unwrap_or(text),
        None => text,
    };
    let lines = measure::lines(clipped, width, size, look.face.advances(), most);
    let whole = !lines.last().is_some_and(|last| last.ends_with('\u{2026}'));
    let at = if lines.len() == 1 || whole {
        vertical(look.style.vertical, height, line * lines.len() as f32, z)
    } else {
        alignment::Vertical::Top
    };
    (lines.join("\n"), at)
}

/// Where a cell's text may be drawn.
struct Reach {
    left: f32,
    right: f32,
    /// It runs on past the edge of the screen, so nothing says it ends here.
    open: bool,
}

/// The left and right limits of where a cell's text may be drawn: its own
/// cell, and the empty ones beside it in the directions it spills into.
fn reach(
    known: &[Known<'_>],
    columns: &[Slot<Column>],
    at: usize,
    alignment: Alignment,
    merged: &[Merged],
    row: Row,
    total: Column,
) -> Reach {
    let slot = &columns[at];
    let blocked = |other: usize| {
        known[other].filled()
            || matches!(known[other], Known::Missing)
            || merged.iter().any(|m| {
                row >= m.row
                    && row < m.row.saturating_add(u64::from(m.rows))
                    && columns[other].index >= m.column
                    && columns[other].index < m.column.saturating_add(m.columns)
            })
    };
    let mut right = slot.end();
    let mut open = false;
    if matches!(alignment, Alignment::Left | Alignment::Center) {
        let mut next = at + 1;
        while next < columns.len() && !blocked(next) {
            right = columns[next].end();
            next += 1;
        }
        open = next == columns.len() && columns[next - 1].index + 1 < total;
    }
    let mut left = slot.start;
    if matches!(alignment, Alignment::Right | Alignment::Center) {
        let mut previous = at;
        while previous > 0 && !blocked(previous - 1) {
            previous -= 1;
            left = columns[previous].start;
        }
    }
    if alignment == Alignment::Center {
        // Centered text spills evenly: no more than the shorter side allows.
        let spill = (slot.start - left).min(right - slot.end());
        return Reach {
            left: slot.start - spill,
            right: slot.end() + spill,
            open: false,
        };
    }
    Reach { left, right, open }
}

/// How thick to draw a line: whole pixels of the screen, or lines that are
/// alike would come out a pixel apart.
fn thickness(width: f32) -> f32 {
    let whole = crate::ui::motion::snap(width);
    if whole > 0.0 { whole } else { width }
}

/// The lines around a cell. Every line ends where the next cell begins, so
/// that the two cells beside it, which may both state it, draw it in one
/// place. `origin` is the corner of the pane, where nothing lies before a cell.
fn add_borders(
    borders: &mut Vec<(f32, f32, f32, f32, Color)>,
    style: &apochromatic_sheet::Style,
    (x, y, w, h): (f32, f32, f32, f32),
    origin: (f32, f32),
    pal: &Palette,
    z: f32,
) {
    let edge = |edge: Option<apochromatic_sheet::Edge>| {
        edge.filter(|edge| edge.width > 0.0).map(|edge| {
            (
                thickness((edge.width * z).clamp(1.0, 4.0)),
                edge.color.map_or(pal.ink, |color| {
                    colors::border(color, style.fill.is_some(), pal)
                }),
            )
        })
    };
    let before = |start: f32, origin: f32, width: f32| {
        if (start - origin).abs() < 0.5 {
            start
        } else {
            start - width
        }
    };
    if let Some((width, color)) = edge(style.borders.left) {
        borders.push((before(x, origin.0, width), y, width, h, color));
    }
    if let Some((width, color)) = edge(style.borders.right) {
        borders.push((x + w - width, y, width, h, color));
    }
    if let Some((width, color)) = edge(style.borders.top) {
        borders.push((x, before(y, origin.1, width), w, width, color));
    }
    if let Some((width, color)) = edge(style.borders.bottom) {
        borders.push((x, y + h - width, w, width, color));
    }
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Grid<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();
        if state.size != bounds.size() {
            state.size = bounds.size();
            shell.publish((self.on_input)(Input::Resized(bounds.size())));
        }
        if state.switched != self.switched {
            state.switched = self.switched;
            state.fade.jump_to(0.0);
            state.fade.go_to(1.0);
            shell.request_redraw();
        }
        if state.jumped != self.jumped.0 {
            state.jumped = self.jumped.0;
            state.flash.jump_to(1.0);
            state.flash.go_to(0.0);
            shell.request_redraw();
        }
        match event {
            Event::Window(window::Event::RedrawRequested(now)) => {
                let moving = state.fade.advance(*now) | state.flash.advance(*now);
                if moving {
                    shell.request_redraw();
                }
                if self.moving || super::bench::enabled() {
                    // iced asks again within a frame when a message came.
                    if state.framed != Some(*now) {
                        state.framed = Some(*now);
                        shell.publish((self.on_input)(Input::Frame(*now)));
                    }
                    shell.request_redraw();
                }
                if let Some((_, since, shown)) = &mut state.hover
                    && !*shown
                {
                    if now.saturating_duration_since(*since) >= HOVER {
                        *shown = true;
                        shell.request_redraw();
                    } else {
                        shell.request_redraw_at(*since + HOVER);
                    }
                }
                if state.pressed
                    && let Some(position) = cursor.position()
                {
                    let point = self.unmirror(bounds, position);
                    let inside = point.x >= 0.0
                        && point.y >= 0.0
                        && point.x < bounds.width
                        && point.y < bounds.height;
                    if !inside {
                        shell.publish((self.on_input)(Input::Tick(point)));
                        shell.request_redraw();
                    }
                }
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.modifiers = *modifiers;
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let scale = self.viewer.scale();
                let (mut x, mut y) = match *delta {
                    mouse::ScrollDelta::Lines { x, y } => {
                        (-x * 40.0 * scale, -y * 3.0 * ROW_HEIGHT * scale)
                    }
                    mouse::ScrollDelta::Pixels { x, y } => (-x, -y),
                };
                if state.modifiers.shift() && x == 0.0 {
                    std::mem::swap(&mut x, &mut y);
                }
                if self.right_to_left {
                    x = -x;
                }
                shell.publish((self.on_input)(Input::Wheel { dx: x, dy: y }));
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if cursor.is_over(bounds) =>
            {
                if let Some(position) = cursor.position() {
                    let point = self.unmirror(bounds, position);
                    let click = iced::advanced::mouse::Click::new(
                        position,
                        mouse::Button::Left,
                        state.click,
                    );
                    state.click = Some(click);
                    state.pressed = true;
                    state.hover = None;
                    let clicks = match click.kind() {
                        iced::advanced::mouse::click::Kind::Single => 1,
                        iced::advanced::mouse::click::Kind::Double => 2,
                        iced::advanced::mouse::click::Kind::Triple => 3,
                    };
                    shell.publish((self.on_input)(Input::Press {
                        point,
                        shift: state.modifiers.shift(),
                        command: state.modifiers.command(),
                        clicks,
                    }));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if state.pressed => {
                if let Some(position) = cursor.position() {
                    shell.publish((self.on_input)(Input::Move(
                        self.unmirror(bounds, position),
                    )));
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft) => {
                let over = cursor
                    .position_over(bounds)
                    .and_then(|position| {
                        self.name_at(bounds.size(), self.unmirror(bounds, position))
                    })
                    .filter(|column| self.about(*column).is_some());
                if over != state.hover.map(|(column, ..)| column) {
                    // Moving along the names, the next is told at once.
                    let shown = over.is_some() && state.hover.is_some_and(|(.., shown)| shown);
                    state.hover = over.map(|column| (column, Instant::now(), shown));
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.pressed => {
                state.pressed = false;
                shell.publish((self.on_input)(Input::Release));
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let Some(position) = cursor.position() else {
            return mouse::Interaction::None;
        };
        if self.resizing {
            return mouse::Interaction::ResizingHorizontally;
        }
        if !cursor.is_over(bounds) && !state.pressed {
            return mouse::Interaction::None;
        }
        let point = self.unmirror(bounds, position);
        let frame = self.viewer.frame_in(bounds.size());
        let bars = bars(self.viewer, &frame, bounds.size());
        match locate(&frame, &bars, point) {
            Spot::ColumnEdge(_) => mouse::Interaction::ResizingHorizontally,
            Spot::ColumnName(_) | Spot::RowNumber(_) | Spot::Corner => mouse::Interaction::Pointer,
            _ => mouse::Interaction::Idle,
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: Cursor,
        _viewport: &Rectangle,
    ) {
        let started = Instant::now();
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();
        let pal = Palette::new(&Scheme::of(theme));
        let mut painter = Painter {
            renderer,
            origin: bounds.position(),
            width: bounds.width,
            right_to_left: self.right_to_left,
            texts: 0,
        };
        painter.layer(0.0, 0.0, bounds.width, bounds.height, |painter| {
            self.draw_all(
                painter,
                &pal,
                state.fade.value.clamp(0.0, 1.0),
                state.flash.value.clamp(0.0, 1.0),
                bounds,
            );
        });
        if let Some((column, _, true)) = state.hover {
            painter.layer(0.0, 0.0, bounds.width, bounds.height, |painter| {
                self.draw_about(painter, &pal, column, bounds.size());
            });
        }
        if painter.texts > 0 {
            crate::startup::mark("picture drawn");
        }
        if stats_enabled() {
            note_draw(started, painter.texts);
        }
        let _ = DEFAULT_WIDTH;
    }
}

impl<'a, Message: 'a> From<Grid<'a, Message>> for Element<'a, Message> {
    fn from(grid: Grid<'a, Message>) -> Self {
        Element::new(grid)
    }
}

impl Frame {
    fn column_index_frozen(&self, index: Column) -> bool {
        self.columns
            .iter()
            .take(self.frozen_columns)
            .any(|slot| slot.index == index)
    }

    fn row_index_frozen(&self, index: Row) -> bool {
        self.rows
            .iter()
            .take(self.frozen_rows)
            .any(|slot| slot.index == index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbors_draw_the_line_between_them_in_one_place() {
        let line = Some(apochromatic_sheet::Edge {
            width: 1.5,
            color: None,
        });
        let style = apochromatic_sheet::Style {
            borders: apochromatic_sheet::Borders {
                left: line,
                right: line,
                top: line,
                bottom: line,
            },
            ..apochromatic_sheet::Style::default()
        };
        let pal = Palette::new(&Scheme::new(Color::from_rgb8(0x56, 0x62, 0xe8), false));
        let lines = |x, y| {
            let mut lines = Vec::new();
            let cell = (x, y, 40.0, 20.0);
            add_borders(&mut lines, &style, cell, (10.0, 10.0), &pal, 1.0);
            lines
        };
        // Left, right, top and bottom.
        let (first, beside, below) = (lines(10.0, 10.0), lines(50.0, 10.0), lines(10.0, 30.0));
        assert_eq!(first[1], beside[0]);
        assert_eq!(first[3], below[2]);
        // Nothing lies before the first cell, so its lines stay inside.
        assert_eq!((first[0].0, first[2].1), (10.0, 10.0));
    }
}
