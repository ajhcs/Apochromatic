//! Blocks laid out into a column of any height, for table cells, headers,
//! footers, notes and text boxes: no page to break, so everything is
//! measured and positioned from the top left of the box.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use super::drawing::{Drawing, TextBox};
use super::floats::{Excl, beside};
use super::marks::{Item, Mark, shift_all};
use super::model::*;
use super::numbering::{Counters, Label};
use super::props::{Border, Name};
use super::shared::Shared;
use super::text::{Dynamic, ParaGeom, Shaped};
use crate::types::{Affine, Color, Rect};

/// Strings the fields of one page need.
#[derive(Clone, Default)]
pub struct Texts {
    pub page: String,
    pub pages: String,
    pub section: String,
    pub section_pages: String,
    /// Set when anything on the page shows how many pages there are.
    pub asked: Rc<Cell<bool>>,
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
    /// What text goes around.
    floats: Vec<Excl>,
}

pub struct Ctx<'a> {
    pub shared: &'a Shared,
    pub emit: bool,
    pub texts: Texts,
    pub counters: Counters,
    pub note_base: [u32; 2],
    pub note_format: [Name; 2],
    pub note_mark: String,
    pub grid: Option<f32>,
    pub default_tab: f32,
    pub depth: u8,
    /// Where on the page the box is, for the box of a header or footer:
    /// what floats there may be placed from the page.
    pub origin: Option<(f32, f32)>,
}

impl Ctx<'_> {
    /// What the page tells a paragraph, after `before` notes in the same box.
    pub fn dynamic(&self, before: &[NoteRef]) -> Dynamic<'_> {
        let mut base = self.note_base;
        for note in before.iter().filter(|note| !note.custom) {
            base[usize::from(note.end)] += 1;
        }
        Dynamic {
            page: &self.texts.page,
            pages: &self.texts.pages,
            section: &self.texts.section,
            section_pages: &self.texts.section_pages,
            asked: &self.texts.asked,
            note_base: base,
            note_format: [&self.note_format[0], &self.note_format[1]],
            note_mark: &self.note_mark,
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

    /// The space below it, before something that is not a paragraph.
    pub fn space(&self) -> f32 {
        if self.after_auto { 14.0 } else { self.after }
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
    let after = previous.space();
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
                Block::Para(para) if para.props.frame.is_some() => {
                    self.frag_frame(para, width, y, ctx, &mut out);
                }
                Block::Para(para) => {
                    y += gap(previous.as_ref(), &para.props);
                    self.frag_para(para, width, ctx, &mut out, &mut y);
                    previous = Some(Previous::of(&para.props));
                }
                Block::Table(table) => {
                    y += previous.as_ref().map_or(0.0, Previous::space);
                    self.frag_table(table, width, ctx, &mut out, &mut y);
                    previous = None;
                }
            }
            if out.items.len() > 2_000_000 {
                break;
            }
        }
        // The last paragraph's space after counts in a box that grows.
        out.tail = previous.as_ref().map_or(0.0, Previous::space);
        // A box grows around what floats in it, but a header does not.
        if ctx.origin.is_none() {
            let low = |float: &Excl| float.rect.y + float.rect.height;
            y = out.floats.iter().map(low).fold(y, f32::max);
        }
        out.height = y;
        out
    }

    fn frag_para(&self, para: &Para, width: f32, ctx: &mut Ctx<'_>, out: &mut Frag, y: &mut f32) {
        let label = self.label_for(para, &mut ctx.counters);
        let dynamic = ctx.dynamic(&out.notes);
        let geom = ctx.geom(width);
        let mut shaped = Shaped::new(ctx.shared, para, 0, label.as_ref(), &dynamic, &geom);
        *y += super::flow::border_pad(&para.props, 0);
        let top = *y;
        for float in &para.floats {
            self.frag_float(&float.drawing, top, width, ctx, out);
        }
        let first_item = out.items.len();
        let mut reach = 12.0;
        while let Some((line, at)) =
            beside(&out.floats, &mut shaped, (0.0, width), *y, reach, ctx.emit)
        {
            reach = line.fit;
            let mut marks = line.marks;
            shift_all(&mut marks, 0.0, at);
            *y = at + line.height;
            for item in &mut marks {
                item.top = at;
                item.bottom = *y;
            }
            self.fill_drawings(&mut marks, ctx);
            out.items.extend(marks);
            out.notes.extend(line.notes);
            out.cuts.push(*y);
            if out.items.len() > 2_000_000 {
                break;
            }
        }
        if ctx.emit {
            // Shading and rules go under the text of the paragraph.
            let decor = decor(&para.props, 0.0, width, top, *y);
            out.items.splice(first_item..first_item, decor);
        }
        *y += super::flow::border_pad(&para.props, 2);
    }

    /// Puts an anchored drawing into a box, by the paragraph at `top` or, in
    /// a header, by the page.
    fn frag_float(
        &self,
        drawing: &Arc<Drawing>,
        top: f32,
        width: f32,
        ctx: &mut Ctx<'_>,
        out: &mut Frag,
    ) {
        let Some(anchor) = &drawing.anchor else {
            return;
        };
        let size = (drawing.width, drawing.height);
        let rect = match ctx.origin {
            Some((x, y)) => {
                let column = (x, x + width);
                let on_page = self.anchored(anchor.h, anchor.v, size, column, y + top);
                Rect {
                    x: on_page.x - x,
                    y: on_page.y - y,
                    ..on_page
                }
            }
            None => in_box(anchor.h.1, anchor.v.1, size, top, width),
        };
        if let Some(excl) = Excl::around(rect, anchor.wrap, anchor.distance) {
            out.floats.push(excl);
        }
        if !ctx.emit {
            return;
        }
        let mut items = vec![Item {
            top: rect.y,
            bottom: rect.y + rect.height,
            mark: Mark::Drawing {
                drawing: drawing.clone(),
                rect,
                text: Vec::new(),
            },
        }];
        self.fill_drawings(&mut items, ctx);
        if anchor.behind {
            out.items.splice(0..0, items);
        } else {
            out.items.extend(items);
        }
    }

    /// Puts a paragraph with a frame beside the others: page numbers in older
    /// headers stand in one.
    fn frag_frame(&self, para: &Para, width: f32, y: f32, ctx: &mut Ctx<'_>, out: &mut Frag) {
        let Some(frame) = para.props.frame else {
            return;
        };
        let made = self.frame_box(std::slice::from_ref(para), &frame, width, ctx);
        let rect = in_box(frame.h.1, frame.v.1, made.size, y, width);
        out.notes.extend(made.frag.notes);
        let mut items = made.frag.items;
        shift_all(&mut items, rect.x, rect.y);
        out.items.extend(items);
    }

    /// Lays out the text of the shapes among `items`.
    pub fn fill_drawings(&self, items: &mut [Item], ctx: &Ctx<'_>) {
        if !ctx.emit || ctx.depth >= 4 {
            return;
        }
        for item in items {
            if let Mark::Drawing {
                drawing,
                rect,
                text,
            } = &mut item.mark
            {
                for place in drawing.text_boxes(&self.env, *rect) {
                    text.push(self.text_box(place, ctx));
                }
            }
        }
    }

    fn text_box(&self, place: TextBox, ctx: &Ctx<'_>) -> Item {
        let [left, top, right, bottom] = place.insets;
        let across = place.width - left - right;
        let down = place.height - top - bottom;
        let (length, room) = if place.turns == 0 {
            (across, down)
        } else {
            (down, across)
        };
        let mut inner = Ctx {
            shared: ctx.shared,
            emit: true,
            texts: ctx.texts.clone(),
            counters: ctx.counters.clone(),
            note_base: ctx.note_base,
            note_format: ctx.note_format.clone(),
            note_mark: String::new(),
            grid: None,
            default_tab: ctx.default_tab,
            depth: ctx.depth + 1,
            origin: None,
        };
        let frag = self.frag(&place.blocks, length.max(1.0), &mut inner);
        let shift = match place.anchor {
            1 => ((room - frag.height) / 2.0).max(0.0),
            2 => (room - frag.height).max(0.0),
            _ => 0.0,
        };
        let to_box = match place.turns {
            0 => Affine::translate(left, top + shift),
            1 => Affine::rotate(90.0).then(Affine::translate(place.width - right - shift, top)),
            _ => Affine::rotate(-90.0).then(Affine::translate(left + shift, top + down)),
        };
        Item {
            top: 0.0,
            bottom: 0.0,
            mark: Mark::Placed {
                items: frag.items,
                to: to_box.then(place.to_page),
            },
        }
    }
}

/// Where something goes in a box `width` wide, by the paragraph at `top`.
fn in_box(h: Place, v: Place, (wide, tall): (f32, f32), top: f32, width: f32) -> Rect {
    Rect {
        x: match h {
            Place::Offset(offset) => offset,
            Place::Center => (width - wide) / 2.0,
            Place::End | Place::Outside => width - wide,
            _ => 0.0,
        },
        y: match v {
            Place::Offset(offset) => top + offset,
            _ => top,
        },
        width: wide,
        height: tall,
    }
}

/// Shading and borders of a paragraph from `top` to `bottom`, in a column
/// `width` wide at `x`.
pub fn decor(props: &ParaProps, x: f32, width: f32, top: f32, bottom: f32) -> Vec<Item> {
    let has_border = props.borders[..4].iter().flatten().any(Border::visible);
    if props.shade.is_none() && !has_border {
        return Vec::new();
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
    decor
}
