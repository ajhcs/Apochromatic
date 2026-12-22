//! Blocks laid out into a column of any height, for table cells, headers,
//! footers, notes and text boxes: no page to break, so everything is
//! measured and positioned from the top left of the box.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use super::chain;
use super::drawing::{Drawing, TextBox};
use super::floats::{Beside, Excl};
use super::marks::{Item, Mark, shift_all};
use super::model::*;
use super::numbering::{Counters, Label};
use super::props::{Border, Frame, Name};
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
    /// The drawings before the text, with their levels.
    front: Vec<(i64, Item)>,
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

impl Frag {
    /// Takes in something laid out on its own, at `rect`.
    fn stand(&mut self, made: Frag, rect: Rect) {
        self.notes.extend(made.notes);
        self.cuts.extend(made.cuts.iter().map(|cut| rect.y + cut));
        let mut items = made.items;
        shift_all(&mut items, rect.x, rect.y);
        self.items.extend(items);
    }
}

/// The paragraph before, for the space between and the box around both.
#[derive(Clone)]
pub struct Previous {
    pub props: Arc<ParaProps>,
    /// Where its text ends, as long as its box may still go on.
    pub open: Option<f32>,
    /// The rule that ends its box, drawn once the box does not go on.
    pub closing: Vec<Item>,
}

impl Previous {
    /// The space below it, before something that is not a paragraph.
    pub fn space(&self) -> f32 {
        if self.props.after_auto {
            AUTO_SPACE
        } else {
            self.props.after
        }
    }

    /// Where its text ends, when a paragraph like `props` stands in the same
    /// box: Word draws one around neighbours with the same borders and
    /// indents, and fills the space between shaded ones.
    pub fn joins(&self, props: &ParaProps) -> Option<f32> {
        let own = &*self.props;
        let edges = |props: &ParaProps| (props.ind_start + props.first.min(0.0), props.ind_end);
        let filled = own.shade.is_some() && props.shade.is_some();
        let same = own.borders == props.borders && edges(own) == edges(props);
        self.open.filter(|_| same && (filled || has_border(props)))
    }
}

/// The space Word leaves where a page of the web would, in points.
const AUTO_SPACE: f32 = 14.0;

/// Space before a paragraph, given the one above it. Word keeps the larger of
/// the space after and the space before; contextual spacing drops the part
/// between paragraphs of one style (f-office's quirks.rs: `gap_parts`).
pub fn gap(previous: Option<&Previous>, props: &ParaProps) -> f32 {
    let before = if props.before_auto {
        AUTO_SPACE
    } else {
        props.before
    };
    let Some(previous) = previous else {
        return before;
    };
    let after = previous.space();
    let own = &*previous.props;
    // The items of one list stand together, as on a page of the web.
    let list = |props: &ParaProps| props.num.map(|(id, _)| id);
    let listed = list(props).is_some() && list(props) == list(own);
    let same = own.style == props.style;
    let drop_after = own.contextual && same || own.after_auto && listed;
    let drop_before = props.contextual && same || props.before_auto && listed;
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
        let mut framed: Vec<Para> = Vec::new();
        for (n, block) in blocks.iter().enumerate() {
            match block {
                Block::Para(para) if para.props.frame.is_some() => {
                    framed.push(para.clone());
                    let goes_on = matches!(blocks.get(n + 1),
                        Some(Block::Para(next)) if next.props.frame == para.props.frame);
                    if !goes_on {
                        self.frag_frame(&framed, width, y, ctx, &mut out);
                        framed.clear();
                    }
                }
                Block::Para(para) => {
                    // The space a page of the web has between is not left at
                    // the edge of a box.
                    if n > 0 || !para.props.before_auto {
                        y += gap(previous.as_ref(), &para.props);
                    }
                    let joined = previous.as_ref().and_then(|p| p.joins(&para.props));
                    if let (Some(before), None) = (&mut previous, joined) {
                        out.items.append(&mut before.closing);
                    }
                    if joined.is_some() {
                        y -= super::flow::border_pad(&para.props, 2);
                    }
                    previous = Some(self.frag_para(para, width, joined, ctx, &mut out, &mut y));
                }
                Block::Table(table) => {
                    if let Some(mut before) = previous.take() {
                        y += before.space();
                        out.items.append(&mut before.closing);
                    }
                    match table.head.pr.floating {
                        Some(frame) => self.float_table(table, &frame, width, y, ctx, &mut out),
                        None => {
                            self.frag_table(table, width, ctx, &mut out, &mut y);
                        }
                    }
                }
            }
            if out.items.len() > 2_000_000 {
                break;
            }
        }
        // The last paragraph's space after counts in a box that grows.
        if let Some(mut last) = previous {
            out.items.append(&mut last.closing);
            if !last.props.after_auto {
                out.tail = last.space();
            }
        }
        out.front.sort_by_key(|(level, _)| *level);
        let front = std::mem::take(&mut out.front);
        out.items.extend(front.into_iter().map(|(_, item)| item));
        // A box grows around what floats in it, but a header does not.
        if ctx.origin.is_none() {
            let low = |float: &Excl| float.rect.y + float.rect.height;
            y = out.floats.iter().map(low).fold(y, f32::max);
        }
        out.height = y;
        out
    }

    fn frag_para(
        &self,
        para: &Para,
        width: f32,
        joined: Option<f32>,
        ctx: &mut Ctx<'_>,
        out: &mut Frag,
        y: &mut f32,
    ) -> Previous {
        let label = self.label_for(para, &mut ctx.counters);
        let dynamic = ctx.dynamic(&out.notes);
        let geom = ctx.geom(width);
        let mut shaped = Shaped::new(ctx.shared, para, 0, label.as_ref(), &dynamic, &geom);
        *y += super::flow::pad_above(&para.props, joined.is_some());
        let top = *y;
        for float in &para.floats {
            self.frag_float(&float.drawing, top, width, ctx, out);
        }
        let first_item = out.items.len();
        let mut beside = Beside::default();
        while let Some((line, at, low)) =
            beside.next(&out.floats, &mut shaped, (0.0, width), *y, ctx.emit)
        {
            let mut marks = line.marks;
            shift_all(&mut marks, 0.0, at);
            *y = low;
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
        let open = Some(*y);
        let mut closing = Vec::new();
        if ctx.emit {
            // Shading and rules go under the text of the paragraph.
            let (decor, last) = decor(&para.props, 0.0, width, (top, *y), joined);
            out.items.splice(first_item..first_item, decor);
            closing = last;
        }
        *y += super::flow::border_pad(&para.props, 2);
        Previous {
            props: para.props.clone(),
            open,
            closing,
        }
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
        let size = self.drawing_size(drawing);
        let rect = self.place_in(ctx, (anchor.h, anchor.v), size, top, width);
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
            out.front
                .extend(items.into_iter().map(|item| (anchor.level, item)));
        }
    }

    /// Puts paragraphs with one frame beside the others: page numbers in older
    /// headers stand in one.
    fn frag_frame(&self, paras: &[Para], width: f32, y: f32, ctx: &mut Ctx<'_>, out: &mut Frag) {
        let Some(frame) = paras.first().and_then(|para| para.props.frame) else {
            return;
        };
        let made = self.frame_box(paras, &frame, width, ctx);
        let rect = self.place_in(ctx, (frame.h, frame.v), made.size, y, width);
        out.stand(made.frag, rect);
    }

    /// Puts a floating table beside the text.
    fn float_table(
        &self,
        table: &Table,
        frame: &Frame,
        width: f32,
        y: f32,
        ctx: &mut Ctx<'_>,
        out: &mut Frag,
    ) {
        let (mut made, mut height) = (Frag::default(), 0.0);
        let (left, wide) = self.frag_table(table, width, ctx, &mut made, &mut height);
        let mut rect = self.place_in(ctx, (frame.h, frame.v), (wide, height), y, width);
        if ctx.origin.is_none() {
            // It does not leave the cell it is in.
            rect.y = rect.y.max(0.0);
        }
        let within = Rect {
            x: rect.x - left,
            ..rect
        };
        out.stand(made, within);
        out.floats
            .extend(Excl::around(rect, Wrap::Square, frame.distance));
    }

    /// Where something goes that is `size` large: from the page for what is
    /// in a header, and from the box for the rest.
    fn place_in(
        &self,
        ctx: &Ctx<'_>,
        (h, v): ((Relative, Place), (Relative, Place)),
        size: (f32, f32),
        top: f32,
        width: f32,
    ) -> Rect {
        let Some((x, y)) = ctx.origin else {
            // The edges of the page are those of the box.
            let beside = matches!(v.0, Relative::Paragraph | Relative::Line);
            return in_box(h.1, v.1, size, if beside { top } else { 0.0 }, width);
        };
        let on_page = self.anchored(h, v, size, (x, x + width), y + top);
        Rect {
            x: on_page.x - x,
            y: on_page.y - y,
            ..on_page
        }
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
        let start = place
            .chain
            .as_deref()
            .map(|rooms| chain::reached(&frag.cuts, rooms));
        let (from, until) = match start {
            Some(from) if frag.height <= from + room => (from, from + room),
            Some(from) => (from, chain::reached(&frag.cuts, &[from + room])),
            None => (0.0, room),
        };
        // Text that does not fit is cut off at the edge of the room for it.
        let tall = !place.fits && frag.height > room + 1.0 && room > 1.0;
        let wide = frag.items.iter().any(|item| match &item.mark {
            Mark::Drawing { rect, .. } => rect.x + rect.width > length + 1.0,
            _ => false,
        });
        let (before, after) = if place.turns == 0 {
            (left, right)
        } else {
            (top, bottom)
        };
        let until = if start.is_some() || tall {
            until
        } else {
            until.max(frag.height)
        };
        let cut = (start.is_some() || tall || wide).then_some(Rect {
            x: -before,
            y: from,
            width: length + before + after,
            height: until - from,
        });
        let shift = match place.anchor {
            _ if start.is_some() => -from,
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
                cut,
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

fn has_border(props: &ParaProps) -> bool {
    props.borders[..4].iter().flatten().any(Border::visible)
}

/// Shading and borders of a paragraph from `top` to `bottom`, in a column
/// `width` wide at `x`, and the rule that closes its box. In the box of the
/// paragraph above it goes on from where the text of that one ends.
pub fn decor(
    props: &ParaProps,
    x: f32,
    width: f32,
    (top, bottom): (f32, f32),
    joined: Option<f32>,
) -> (Vec<Item>, Vec<Item>) {
    let (mut decor, mut closing) = (Vec::new(), Vec::new());
    if props.shade.is_none() && !has_border(props) {
        return (decor, closing);
    }
    let left = x + props.ind_start.min(props.ind_start + props.first);
    let right = x + width - props.ind_end;
    let pad = |side: usize| props.borders[side].map_or(0.0, |b| b.space + b.width);
    let (t, b) = (joined.unwrap_or(top - pad(0)), bottom + pad(2));
    let (l, r) = (left - pad(1), right + pad(3));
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
    let above = if joined.is_some() {
        (4, top - pad(4))
    } else {
        (0, t)
    };
    let sides = [
        (above.0, (l, above.1), (r, above.1)),
        (1, (l, t), (l, b)),
        (3, (r, t), (r, b)),
    ];
    for (side, from, to) in sides {
        if let Some(border) = props.borders[side] {
            border_marks(&border, from, to, t, b, &mut decor);
        }
    }
    if let Some(border) = props.borders[2] {
        border_marks(&border, (l, b), (r, b), t, b, &mut closing);
    }
    (decor, closing)
}
