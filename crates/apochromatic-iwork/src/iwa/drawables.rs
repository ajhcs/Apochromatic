//! Things placed on a page (the `TSD` messages).

use std::sync::Arc;

use super::{Reader, look};
use crate::model::{
    Content, Drawable, End, Fill, Frame, Picture, Shadow, Shape, Stroke, Wrap, WrapKind,
};
use crate::objects::Object;
use crate::shapes;
use crate::wire::Msg;

const MAX_DEPTH: usize = 24;
const MAX_CHILDREN: usize = 50_000;

pub fn frame(geometry: Msg<'_>) -> Frame {
    let at = look::point(geometry.msg(1));
    let size = look::point(geometry.msg(2));
    let flags = geometry.int(3).unwrap_or(0);
    Frame {
        x: at.x,
        y: at.y,
        width: size.x.max(0.0),
        height: size.y.max(0.0),
        // Written counterclockwise.
        angle: -geometry.float(4).unwrap_or(0.0),
        flip_x: flags & 4 != 0,
        flip_y: flags & 8 != 0,
    }
}

/// What a graphic style asks for.
#[derive(Debug, Clone)]
pub struct Graphic {
    pub fill: Fill,
    pub stroke: Option<Stroke>,
    pub opacity: f32,
    pub shadow: Option<Shadow>,
    pub head: Option<End>,
    pub tail: Option<End>,
}

impl Default for Graphic {
    fn default() -> Self {
        Self {
            fill: Fill::None,
            stroke: None,
            opacity: 1.0,
            shadow: None,
            head: None,
            tail: None,
        }
    }
}

fn wrap(msg: Msg<'_>) -> Option<Wrap> {
    let kind = match msg.int(1)? {
        1 | 2 | 4 => WrapKind::Around,
        3 => WrapKind::Above,
        _ => return None,
    };
    Some(Wrap {
        kind,
        margin: msg.float(4).unwrap_or(0.0).clamp(0.0, 1000.0),
    })
}

impl Reader {
    /// The styles of a shape: `TSWP.ShapeStyle` wraps a `TSD.ShapeStyle`.
    fn shape_styles(&self, id: Option<u64>) -> Vec<Object> {
        let mut chain = Vec::new();
        let mut next = id;
        while let Some(object) = next.and_then(|id| self.objects.get(id)) {
            let to: &[u32] = if object.kind == 2025 { &[1, 1] } else { &[1] };
            next = object.msg().at(to).id(3);
            chain.push(object);
            if chain.len() >= 64 {
                break;
            }
        }
        chain.reverse();
        chain
    }

    pub fn graphic(&self, id: Option<u64>) -> Graphic {
        let mut made = Graphic::default();
        for object in self.shape_styles(id) {
            let msg = object.msg();
            let props = if object.kind == 2025 {
                msg.at(&[1, 11])
            } else {
                msg.msg(11)
            };
            if let Some(fill) = props.get(1) {
                made.fill = self.fill(fill);
            }
            if let Some(stroke) = props.get(2) {
                made.stroke = look::stroke(stroke);
            }
            made.opacity = props.float(3).unwrap_or(made.opacity).clamp(0.0, 1.0);
            if let Some(shadow) = props.get(4) {
                made.shadow = look::shadow(shadow);
            }
            if let Some(end) = props.get(6) {
                made.head = look::line_end(end);
            }
            if let Some(end) = props.get(7) {
                made.tail = look::line_end(end);
            }
        }
        made
    }

    /// The same for pictures and movies.
    fn media(&self, id: Option<u64>) -> Graphic {
        let mut made = Graphic::default();
        for object in self.chain(id, &[1]) {
            let props = object.msg().msg(11);
            if let Some(stroke) = props.get(1) {
                made.stroke = look::stroke(stroke);
            }
            made.opacity = props.float(2).unwrap_or(made.opacity).clamp(0.0, 1.0);
            if let Some(shadow) = props.get(3) {
                made.shadow = look::shadow(shadow);
            }
        }
        made
    }

    /// Whether an object attached to text stands in it like a letter: its
    /// wrap type is 0.
    pub fn is_in_line(&self, id: Option<u64>) -> bool {
        let Some(object) = id.and_then(|id| self.objects.get(id)) else {
            return true;
        };
        let msg = object.msg();
        let common = match object.kind {
            7 => msg.at(&[1, 1, 1]),
            2011 | 3009 => msg.at(&[1, 1]),
            _ => msg.msg(1),
        };
        common.msg(3).int(1).unwrap_or(0) == 0
    }

    pub fn drawable(&self, id: Option<u64>, depth: usize) -> Option<Drawable> {
        if depth > MAX_DEPTH {
            return None;
        }
        let object = self.objects.get(id?)?;
        let msg = object.msg();
        // Placeholders and lines between objects are shapes with a little
        // more, and shapes with text wrap plain ones.
        let (common, content, look) = match object.kind {
            7 => self.shape(msg.msg(1), depth),
            2011 => self.shape(msg, depth),
            3004 => self.plain_shape(msg, None),
            3009 => self.plain_shape(msg.msg(1), None),
            3005 => self.picture(msg),
            3007 => {
                let look = self.media(msg.id(19).or_else(|| msg.id(10)));
                let name = msg
                    .id(15)
                    .or_else(|| msg.id(16))
                    .and_then(|id| self.objects.data_name(id));
                let picture = Picture {
                    name,
                    mask: None,
                    stroke: look.stroke.clone(),
                };
                (msg.msg(1), Content::Picture(picture), look)
            }
            3008 => {
                let children = msg
                    .ids(2)
                    .take(MAX_CHILDREN)
                    .filter_map(|id| self.drawable(Some(id), depth + 1))
                    .collect();
                (msg.msg(1), Content::Group(children), Graphic::default())
            }
            6000 => {
                let table = self.table(msg)?;
                let content = Content::Table(Arc::new(table));
                (msg.msg(1), content, Graphic::default())
            }
            5021 | 5000 => {
                let content = self
                    .chart(msg)
                    .map_or(Content::Nothing, |chart| Content::Chart(Box::new(chart)));
                (msg.msg(1), content, Graphic::default())
            }
            _ => return None,
        };
        Some(Drawable {
            frame: frame(common.msg(1)),
            content,
            opacity: look.opacity,
            shadow: look.shadow,
            link: common.text(4).filter(|url| !url.is_empty()).map(Arc::from),
            wrap: common.get(3).and_then(wrap),
        })
    }

    /// `TSWP.ShapeInfoArchive`.
    fn shape<'m>(&self, msg: Msg<'m>, depth: usize) -> (Msg<'m>, Content, Graphic) {
        let shape = msg.msg(1);
        let story = self.story(msg.id(4).or_else(|| msg.id(2)), depth + 1);
        // Without the first flag the width is only what the text once took.
        let flags = shape.at(&[1, 1]).int(3);
        let text = (!story.is_blank()).then(|| crate::model::TextBox {
            grows: flags.is_some_and(|flags| flags & 1 == 0),
            ..self.text_box(shape.id(2), story)
        });
        self.plain_shape(shape, text)
    }

    /// `TSD.ShapeArchive`.
    fn plain_shape<'m>(
        &self,
        msg: Msg<'m>,
        text: Option<crate::model::TextBox>,
    ) -> (Msg<'m>, Content, Graphic) {
        let look = self.graphic(msg.id(2));
        let size = frame(msg.at(&[1, 1]));
        let path = look::path_source(msg.msg(3), size.width, size.height);
        let shape = Shape {
            path,
            fill: look.fill.clone(),
            stroke: look.stroke.clone(),
            head: look.head,
            tail: look.tail,
            text,
        };
        (msg.msg(1), Content::Shape(Box::new(shape)), look)
    }

    fn picture<'m>(&self, msg: Msg<'m>) -> (Msg<'m>, Content, Graphic) {
        let look = self.media(msg.id(3));
        let mask = self.objects.of(msg.id(5), &[3006]).map(|mask| {
            let mask = mask.msg();
            let frame = frame(mask.at(&[1, 1]));
            let path = look::path_source(mask.msg(2), frame.width, frame.height);
            (frame, path)
        });
        // What a photo was cut out to, along its own edge.
        let cut = || {
            let path = look::path(msg.get(19)?);
            let size = look::point(msg.get(9)?);
            let own = frame(msg.at(&[1, 1]));
            let path = shapes::scale(path, (size.x, size.y), own.width, own.height);
            let frame = Frame {
                width: own.width,
                height: own.height,
                ..Frame::default()
            };
            (!path.is_empty()).then_some((frame, path))
        };
        let picture = Picture {
            name: [11, 13, 12, 2]
                .into_iter()
                .filter_map(|field| msg.id(field))
                .find_map(|id| self.objects.data_name(id)),
            mask: mask.or_else(cut),
            stroke: look.stroke.clone(),
        };
        (msg.msg(1), Content::Picture(picture), look)
    }
}
