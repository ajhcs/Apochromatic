//! Blocks laid out into a column of any height, for table cells, headers,
//! footers, notes and text boxes: no page to break, so everything is
//! measured and positioned from the top left of the box.

use std::sync::Arc;

use super::marks::{Item, Mark, shift_all};
use super::model::*;
use super::numbering::{Counters, Label};
use super::props::{Border, Name};
use super::shared::Shared;
use super::text::{Dynamic, Line, NoteRef, ParaGeom, Shaped};
use crate::types::{Color, Rect};

/// Strings the fields of one page need.
#[derive(Clone, Default)]
pub struct Texts {
    pub page: String,
    pub pages: String,
    pub section: String,
    pub section_pages: String,
}

/// What a laid out box carries with it.
#[derive(Default)]
pub struct Frag {
    pub items: Vec<Item>,
    pub height: f32,
    /// The space after the last paragraph, which counts when something
    /// follows.
    pub tail: f32,
    /// Heights at which the box may be cut, between lines and rows.
    pub cuts: Vec<f32>,
    pub notes: Vec<NoteRef>,
}

pub struct Ctx<'a> {
    pub shared: &'a Shared,
    pub emit: bool,
    pub texts: Texts,
    pub counters: Counters,
    pub note_base: u32,
    pub note_format: &'a str,
    pub note_number: Option<u32>,
    pub grid: Option<f32>,
    pub default_tab: f32,
    pub depth: u8,
}

impl Ctx<'_> {
    pub fn dynamic(&self, extra_notes: u32) -> Dynamic<'_> {
        Dynamic {
            page: &self.texts.page,
            pages: &self.texts.pages,
            section: &self.texts.section,
            section_pages: &self.texts.section_pages,
            note_base: self.note_base + extra_notes,
            note_format: self.note_format,
            note_number: self.note_number,
        }
    }

    pub fn geom(&self, width: f32) -> ParaGeom {
        ParaGeom {
            width,
            default_tab: self.default_tab,
            grid: self.grid,
        }
    }
}

/// The paragraph before, for the space between.
#[derive(Clone)]
pub struct Previous {
    pub after: f32,
    pub after_auto: bool,
    pub contextual: bool,
    pub style: Option<Name>,
}

impl Previous {
    pub fn of(props: &ParaProps) -> Self {
        Self {
            after: props.after,
            after_auto: props.after_auto,
            contextual: props.contextual,
            style: props.style.clone(),
        }
    }
}

/// Space before a paragraph, given the one above it. Word keeps the larger of
/// the space after and the space before; contextual spacing drops the part
/// between paragraphs of one style (f-office's quirks.rs: `gap_parts`).
pub fn gap(previous: Option<&Previous>, props: &ParaProps) -> f32 {
    let before = if props.before_auto {
        14.0
    } else {
        props.before
    };
    let Some(previous) = previous else {
        return before;
    };
    let after = if previous.after_auto {
        14.0
    } else {
        previous.after
    };
    let same = previous.style == props.style;
    let drop_after = previous.contextual && same;
    let drop_before = props.contextual && same;
    match (drop_after, drop_before) {
        (true, true) => 0.0,
        (true, false) => (before - after).max(0.0),
        (false, true) => after,
        (false, false) => after.max(before),
    }
}

pub fn border_color(border: &Border) -> Color {
    border.color.unwrap_or(Color::BLACK)
}

/// A rule for a border: a rectangle, or a dashed line.
pub fn border_marks(
    border: &Border,
    from: (f32, f32),
    to: (f32, f32),
    top: f32,
    bottom: f32,
    out: &mut Vec<Item>,
) {
    if !border.visible() {
        return;
    }
    let color = border_color(border);
    let horizontal = (from.1 - to.1).abs() < 0.01;
    let mut one = |offset: f32, width: f32| {
        let (a, b) = if horizontal {
            ((from.0, from.1 + offset), (to.0, to.1 + offset))
        } else {
            ((from.0 + offset, from.1), (to.0 + offset, to.1))
        };
        out.push(Item {
            top,
            bottom,
            mark: if border.style == 3 || border.style == 4 {
                Mark::Line {
                    from: a,
                    to: b,
                    width,
                    color,
                    dash: if border.style == 3 { 1 } else { 2 },
                }
            } else {
                let rect = if horizontal {
                    Rect {
                        x: a.0,
                        y: a.1 - width / 2.0,
                        width: b.0 - a.0,
                        height: width,
                    }
                } else {
                    Rect {
                        x: a.0 - width / 2.0,
                        y: a.1,
                        width,
                        height: b.1 - a.1,
                    }
                };
                Mark::Rect { rect, color }
            },
        });
    };
    if border.style == 2 {
        let line = (border.width / 3.0).max(0.4);
        one(-line, line);
        one(line, line);
    } else {
        one(0.0, border.width);
    }
}

impl super::flow::Engine<'_> {
    pub fn label_for(&self, para: &Para, counters: &mut Counters) -> Option<Label> {
        let (id, level) = para.props.num?;
        counters.next(&self.sh.numbering, id, level)
    }

    /// Lays out `blocks` one under another in `width`.
    pub fn frag(&self, blocks: &[Block], width: f32, ctx: &mut Ctx<'_>) -> Frag {
        let mut out = Frag::default();
        let mut y = 0.0f32;
        let mut previous: Option<Previous> = None;
        for block in blocks {
            match block {
                Block::Para(para) => {
                    let props = &para.props;
                    let space = gap(previous.as_ref(), props);
                    let before_y = y;
                    y += space;
                    if para.props.page_break_before && false {
                        continue;
                    }
                    self.frag_para(para, width, ctx, &mut out, &mut y);
                    let _ = before_y;
                    previous = Some(Previous::of(props));
                }
                Block::Table(table) => {
                    if let Some(prev) = &previous {
                        y += if prev.after_auto { 14.0 } else { prev.after };
                    }
                    self.frag_table(table, width, ctx, &mut out, &mut y);
                    previous = None;
                }
            }
            if out.items.len() > 2_000_000 {
                break;
            }
        }
        if let Some(prev) = &previous {
            // The last paragraph's space after counts in a box that grows.
            let _ = prev;
        }
        out.tail = previous
            .as_ref()
            .map_or(0.0, |p| if p.after_auto { 14.0 } else { p.after });
        out.height = y;
        out
    }

    fn frag_para(&self, para: &Para, width: f32, ctx: &mut Ctx<'_>, out: &mut Frag, y: &mut f32) {
        let label = self.label_for(para, &mut ctx.counters);
        let notes_before = out.notes.len() as u32;
        let dynamic = ctx.dynamic(notes_before);
        let geom = ctx.geom(width);
        let mut shaped = Shaped::new(ctx.shared, para, 0, label.as_ref(), &dynamic, &geom);
        *y += super::flow::border_pad(&para.props, 0);
        let top = *y;
        let (mut first_y, mut last_y) = (None::<f32>, top);
        // Floating objects in a box are drawn where they are anchored,
        // without moving the text.
        for float in &para.floats {
            if let Some(anchor) = float.drawing.anchor {
                let _ = (anchor, &float.drawing);
            }
        }
        while let Some(line) = shaped.next_line(0.0, width, ctx.emit) {
            let line_top = *y;
            first_y.get_or_insert(line_top);
            self.push_line(line, 0.0, line_top, out, &mut last_y);
            *y += last_y - line_top;
            out.cuts.push(*y);
            if out.items.len() > 2_000_000 {
                break;
            }
        }
        if ctx.emit {
            self.paragraph_decor(para, 0.0, width, top, *y, out);
        }
        *y += super::flow::border_pad(&para.props, 2);
        for float in &para.floats {
            self.draw_float(float, 0.0, top, width, ctx, out);
        }
    }

    /// Adds a line's marks at (`x`, `top`) and notes its notes; `bottom` is
    /// set to the line's bottom.
    pub fn push_line(&self, line: Line, x: f32, top: f32, out: &mut Frag, bottom: &mut f32) {
        let mut marks = line.marks;
        shift_all(&mut marks, x, top);
        for item in &mut marks {
            item.top = top;
            item.bottom = top + line.height;
        }
        out.items.extend(marks);
        out.notes.extend(line.notes);
        *bottom = top + line.height;
    }

    /// Shading and borders of a paragraph from `top` to `bottom`.
    pub fn paragraph_decor(
        &self,
        para: &Para,
        x: f32,
        width: f32,
        top: f32,
        bottom: f32,
        out: &mut Frag,
    ) {
        let props = &para.props;
        let has_border = props.borders[..4].iter().flatten().any(Border::visible);
        if props.shade.is_none() && !has_border {
            return;
        }
        let left = x + props.ind_start.min(props.ind_start + props.first);
        let right = x + width - props.ind_end;
        let pad = |side: usize| props.borders[side].map_or(0.0, |b| b.space + b.width);
        let (t, b) = (top - pad(0), bottom + pad(2));
        let (l, r) = (left - pad(1), right + pad(3));
        let mut decor = Vec::new();
        if let Some(color) = props.shade {
            decor.push(Item {
                top: t,
                bottom: b,
                mark: Mark::Rect {
                    rect: Rect {
                        x: l,
                        y: t,
                        width: (r - l).max(0.0),
                        height: (b - t).max(0.0),
                    },
                    color,
                },
            });
        }
        let sides = [
            (0, (l, t), (r, t)),
            (2, (l, b), (r, b)),
            (1, (l, t), (l, b)),
            (3, (r, t), (r, b)),
        ];
        for (side, from, to) in sides {
            if let Some(border) = props.borders[side] {
                border_marks(&border, from, to, t, b, &mut decor);
            }
        }
        // Shading and rules go under the text of the paragraph.
        let split = out
            .items
            .iter()
            .position(|item| item.top >= top - 0.01 && item.bottom <= bottom + 0.01)
            .unwrap_or(out.items.len());
        out.items.splice(split..split, decor);
    }

    /// Draws an anchored object into a box, anchored to the paragraph at
    /// `top`.
    pub fn draw_float(
        &self,
        float: &Float,
        x: f32,
        top: f32,
        width: f32,
        ctx: &mut Ctx<'_>,
        out: &mut Frag,
    ) {
        let drawing = &float.drawing;
        let Some(anchor) = drawing.anchor else { return };
        if anchor.wrap != Wrap::None && false {
            return;
        }
        let rect = Rect {
            x: x + match anchor.h.1 {
                Place::Offset(o) => o,
                Place::Center => (width - drawing.width) / 2.0,
                Place::End => width - drawing.width,
                _ => 0.0,
            },
            y: top
                + match anchor.v.1 {
                    Place::Offset(o) => o,
                    _ => 0.0,
                },
            width: drawing.width,
            height: drawing.height,
        };
        self.draw_drawing(drawing, rect, ctx, &mut out.items);
    }

    /// The marks of a drawing in `rect`, with the text of its text box.
    pub fn draw_drawing(
        &self,
        drawing: &Arc<Drawing>,
        rect: Rect,
        ctx: &mut Ctx<'_>,
        out: &mut Vec<Item>,
    ) {
        if !ctx.emit {
            return;
        }
        super::text::draw_content(drawing, rect, out);
        self.draw_text_boxes(&drawing.content, rect, ctx, out);
    }

    fn draw_text_boxes(
        &self,
        content: &Content,
        rect: Rect,
        ctx: &mut Ctx<'_>,
        out: &mut Vec<Item>,
    ) {
        match content {
            Content::Shape {
                text: Some(text), ..
            } if ctx.depth < 4 => {
                let [left, top, right, bottom] = text.insets;
                let inner = (rect.width - left - right).max(1.0);
                let mut sub = Ctx {
                    shared: ctx.shared,
                    emit: true,
                    texts: ctx.texts.clone(),
                    counters: ctx.counters.clone(),
                    note_base: ctx.note_base,
                    note_format: ctx.note_format,
                    note_number: None,
                    grid: None,
                    default_tab: ctx.default_tab,
                    depth: ctx.depth + 1,
                };
                let frag = self.frag(&text.blocks, inner, &mut sub);
                let room = (rect.height - top - bottom).max(0.0);
                let shift = match text.vertical_anchor {
                    1 => ((room - frag.height) / 2.0).max(0.0),
                    2 => (room - frag.height).max(0.0),
                    _ => 0.0,
                };
                let mut items = frag.items;
                shift_all(&mut items, rect.x + left, rect.y + top + shift);
                out.extend(items);
            }
            Content::Group(children) => {
                for child in children {
                    let _ = child;
                }
            }
            _ => {}
        }
    }
}
