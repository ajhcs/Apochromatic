//! What a program made for Distiller says beside its drawing with the
//! `pdfmark` operator: links, the outline, and the title and author.
//!
//! Written from Adobe's pdfmark reference. stet has the operator too, but
//! drops the marks of common programs: a named place without a page number,
//! and an action given with `/Subtype`.

use std::collections::HashMap;

use apochromatic_office::Properties;
use stet_core::context::Context;
use stet_core::dict::DictKey;
use stet_core::error::PsError;
use stet_core::geometry::Matrix;
use stet_core::object::{PsObject, PsValue};

use crate::engine::{Link, LinkTarget, OutlineItem};
use crate::geometry::{Point, Rect};

const MAX_NOTES: usize = 500_000;
const MAX_DEPTH: usize = 32;

/// Pages count from 0, places are in points from the top left.
pub(super) enum Note {
    Link {
        page: usize,
        bounds: Rect,
        goal: Goal,
    },
    Place {
        name: String,
        page: usize,
        point: Option<Point>,
    },
    /// Followed by as many items one level deeper as `below` says.
    Outline {
        title: String,
        below: usize,
        goal: Option<Goal>,
    },
    Properties(Properties),
}

pub(super) enum Goal {
    Page(usize),
    Named(String),
    Uri(String),
}

/// `pdfmark`: takes everything from the last mark on. `page` is the one
/// being drawn. `here` leads from the program's coordinates to points on it,
/// and `sheet` from those a page starts with: the area of a link is in the
/// first, the place to show in the second.
pub(super) fn pdfmark(
    ctx: &mut Context,
    page: usize,
    here: &Matrix,
    sheet: &Matrix,
) -> Result<Option<Note>, PsError> {
    let stack = ctx.o_stack.as_slice();
    let mark = stack
        .iter()
        .rposition(|object| matches!(object.value, PsValue::Mark))
        .ok_or(PsError::UnmatchedMark)?;
    let mut values = stack[mark + 1..].to_vec();
    let Some(PsObject {
        value: PsValue::Name(kind),
        ..
    }) = values.pop()
    else {
        return Err(PsError::TypeCheck);
    };
    ctx.o_stack.truncate(mark);
    let mark = Mark { ctx, values };
    Ok(match ctx.names.get_bytes(kind) {
        b"ANN" => mark.link(page, here),
        b"DEST" => mark.place(page, sheet),
        b"OUT" => mark.outline(page),
        b"DOCINFO" => Some(Note::Properties(mark.properties())),
        _ => None,
    })
}

struct Mark<'a> {
    ctx: &'a Context,
    values: Vec<PsObject>,
}

impl Mark<'_> {
    fn get(&self, key: &[u8]) -> Option<PsValue> {
        self.values
            .as_chunks::<2>()
            .0
            .iter()
            .find(|pair| self.name(pair[0].value) == Some(key))
            .map(|pair| pair[1].value)
    }

    fn name(&self, value: PsValue) -> Option<&[u8]> {
        match value {
            PsValue::Name(name) => Some(self.ctx.names.get_bytes(name)),
            _ => None,
        }
    }

    fn text(&self, value: PsValue) -> Option<String> {
        match value {
            PsValue::String { entity, start, len } => {
                Some(decode(self.ctx.strings.get(entity, start, len)))
            }
            value => Some(String::from_utf8_lossy(self.name(value)?).into_owned()),
        }
    }

    fn array(&self, value: PsValue) -> Option<Vec<PsObject>> {
        match value {
            PsValue::Array { entity, start, len } => Some(
                (0..len.min(16))
                    .map(|index| self.ctx.arrays.get_element(entity, start + index))
                    .collect(),
            ),
            _ => None,
        }
    }

    fn link(&self, page: usize, place: &Matrix) -> Option<Note> {
        // A mark of an old Distiller names no kind; it is a link then.
        let kind = self.get(b"Subtype").and_then(|value| self.name(value));
        if kind.is_some_and(|kind| kind != b"Link") {
            return None;
        }
        let rect = self.array(self.get(b"Rect")?)?;
        let side = |index: usize| rect.get(index)?.as_f64();
        let (x0, y0, x1, y1) = (side(0)?, side(1)?, side(2)?, side(3)?);
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| point(place, x, y));
        let bounds = Rect::new(
            corners.iter().map(|p| p.x).fold(f32::MAX, f32::min),
            corners.iter().map(|p| p.y).fold(f32::MAX, f32::min),
            corners.iter().map(|p| p.x).fold(f32::MIN, f32::max),
            corners.iter().map(|p| p.y).fold(f32::MIN, f32::max),
        );
        Some(Note::Link {
            page: self.source_page().unwrap_or(page),
            bounds,
            goal: self.goal(page)?,
        })
    }

    /// The page a link is on, where it is not the one being drawn.
    fn source_page(&self) -> Option<usize> {
        match self.get(b"SrcPg")? {
            PsValue::Int(number) => usize::try_from(number).ok()?.checked_sub(1),
            _ => None,
        }
    }

    /// Where a link or an outline item leads.
    fn goal(&self, page: usize) -> Option<Goal> {
        let action = match self.get(b"Action") {
            Some(PsValue::Dict(action)) => Some(action),
            _ => None,
        };
        if let Some(action) = action {
            let entry = |key: &[u8]| {
                let key = DictKey::Name(self.ctx.names.find(key)?);
                Some(self.ctx.dicts.get(action, &key)?.value)
            };
            if let Some(uri) = entry(b"URI").and_then(|uri| self.text(uri)) {
                return Some(Goal::Uri(uri));
            }
            // A file of its own is not opened.
            if entry(b"File").or_else(|| entry(b"F")).is_some() {
                return None;
            }
            if let Some(goal) = entry(b"Dest").or_else(|| entry(b"D")) {
                return self.named(goal, page);
            }
            return self.numbered(entry(b"Page")?, page);
        }
        if let Some(goal) = self.get(b"Dest") {
            return self.named(goal, page);
        }
        self.numbered(self.get(b"Page")?, page)
    }

    fn named(&self, value: PsValue, page: usize) -> Option<Goal> {
        match self.array(value) {
            Some(array) => self.numbered(array.first()?.value, page),
            None => Some(Goal::Named(self.text(value)?)),
        }
    }

    fn numbered(&self, value: PsValue, page: usize) -> Option<Goal> {
        let page = match value {
            PsValue::Int(number) => usize::try_from(number).ok()?.checked_sub(1)?,
            value => match self.name(value)? {
                b"Next" => page + 1,
                b"Prev" => page.checked_sub(1)?,
                _ => return None,
            },
        };
        Some(Goal::Page(page))
    }

    fn place(&self, page: usize, place: &Matrix) -> Option<Note> {
        let name = self.text(self.get(b"Dest")?)?;
        let here = match self.get(b"Page") {
            Some(value) => match self.numbered(value, page)? {
                Goal::Page(page) => page,
                _ => return None,
            },
            None => page,
        };
        let view = self.get(b"View").and_then(|view| self.array(view));
        let top_left = view.and_then(|view| {
            let number = |index: usize| view.get(index)?.as_f64();
            match self.name(view.first()?.value)? {
                b"XYZ" => Some((number(1).unwrap_or(0.0), number(2)?)),
                b"FitH" | b"FitBH" => Some((0.0, number(1)?)),
                b"FitR" => Some((number(1)?, number(4)?)),
                _ => None,
            }
        });
        Some(Note::Place {
            name,
            page: here,
            point: top_left.map(|(x, y)| point(place, x, y)),
        })
    }

    fn outline(&self, page: usize) -> Option<Note> {
        let below = match self.get(b"Count") {
            Some(PsValue::Int(count)) => count.unsigned_abs() as usize,
            _ => 0,
        };
        Some(Note::Outline {
            title: self.text(self.get(b"Title")?)?.trim().to_owned(),
            below,
            goal: self.goal(page),
        })
    }

    fn properties(&self) -> Properties {
        let text = |key: &[u8]| {
            self.get(key)
                .and_then(|value| self.text(value))
                .unwrap_or_default()
        };
        Properties {
            title: text(b"Title"),
            author: text(b"Author"),
            subject: text(b"Subject"),
            keywords: text(b"Keywords"),
            application: text(b"Creator"),
            created: date(&text(b"CreationDate")),
            modified: date(&text(b"ModDate")),
        }
    }
}

fn point(place: &Matrix, x: f64, y: f64) -> Point {
    let (x, y) = place.transform_point(x, y);
    Point::new(x as f32, y as f32)
}

/// Text in UTF-16 with its mark, or else in Latin-1.
fn decode(bytes: &[u8]) -> String {
    match bytes.strip_prefix(&[0xFE, 0xFF]) {
        Some(wide) => {
            let units = wide
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]));
            char::decode_utf16(units)
                .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        None => bytes.iter().map(|byte| char::from(*byte)).collect(),
    }
}

/// `D:19980424191659` as `1998-04-24T19:16:59Z`.
fn date(text: &str) -> String {
    let text = text.strip_prefix("D:").unwrap_or(text);
    match text.get(..14) {
        Some(d) if d.bytes().all(|byte| byte.is_ascii_digit()) => format!(
            "{}-{}-{}T{}:{}:{}Z",
            &d[..4],
            &d[4..6],
            &d[6..8],
            &d[8..10],
            &d[10..12],
            &d[12..]
        ),
        _ => String::new(),
    }
}

#[derive(Default)]
pub(super) struct Notes {
    links: HashMap<usize, Vec<(Rect, Goal)>>,
    places: HashMap<String, (usize, Option<Point>)>,
    outline: Vec<(String, usize, Option<Goal>)>,
    pub(super) properties: Option<Properties>,
    count: usize,
}

impl Notes {
    pub(super) fn add(&mut self, note: Note) {
        self.count += 1;
        if self.count > MAX_NOTES {
            return;
        }
        match note {
            Note::Link { page, bounds, goal } => {
                self.links.entry(page).or_default().push((bounds, goal));
            }
            Note::Place { name, page, point } => {
                self.places.insert(name, (page, point));
            }
            Note::Outline { title, below, goal } => self.outline.push((title, below, goal)),
            Note::Properties(properties) => self.properties = Some(properties),
        }
    }

    /// The links of a page that lead somewhere among the first `pages`.
    pub(super) fn links(&self, page: usize, pages: usize) -> Vec<Link> {
        let links = self.links.get(&page).map(Vec::as_slice).unwrap_or_default();
        links
            .iter()
            .filter_map(|(bounds, goal)| {
                Some(Link {
                    bounds: *bounds,
                    target: self.target(goal, pages)?,
                })
            })
            .collect()
    }

    fn target(&self, goal: &Goal, pages: usize) -> Option<LinkTarget> {
        let (index, point) = match goal {
            Goal::Uri(uri) => return Some(LinkTarget::Uri(uri.clone())),
            Goal::Page(page) => (*page, None),
            Goal::Named(name) => *self.places.get(name)?,
        };
        (index < pages).then_some(LinkTarget::Page { index, point })
    }

    pub(super) fn outline(&self, pages: usize) -> Vec<OutlineItem> {
        self.items(&mut self.outline.iter(), usize::MAX, pages, 0)
    }

    fn items(
        &self,
        rest: &mut std::slice::Iter<(String, usize, Option<Goal>)>,
        count: usize,
        pages: usize,
        depth: usize,
    ) -> Vec<OutlineItem> {
        let mut items = Vec::new();
        while items.len() < count
            && let Some((title, below, goal)) = rest.next()
        {
            let children = if *below > 0 && depth < MAX_DEPTH {
                self.items(rest, *below, pages, depth + 1)
            } else {
                Vec::new()
            };
            items.push(OutlineItem {
                title: title.clone(),
                target: goal.as_ref().and_then(|goal| self.target(goal, pages)),
                children,
            });
        }
        items
    }
}
