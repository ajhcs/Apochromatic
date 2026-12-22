//! Pictures, shapes, charts and diagrams that stand in the text or float
//! beside it. Only where a drawing goes is read here; the shapes themselves
//! are drawn by the code that draws slides, from the same XML, and the text
//! in them is laid out like any other text of the document.

use std::sync::Arc;

use super::body::{Env, blocks};
use super::chain;
use super::model::{Anchor, Block, Link, Place, Relative, Wrap};
use super::shared::PartText;
use super::vml;
use super::word_art;
use super::xml::{Event, Reader};
use crate::package::{self, Node, Related, attr_ns, child, flag, number};
use crate::slide::draw;
use crate::types::{Affine, Color, EMU, Rect};

#[derive(Debug, Clone)]
pub enum Content {
    /// DrawingML, read again from its part when it is drawn.
    Shapes,
    Vml(Vec<vml::Shape>),
}

#[derive(Debug, Clone)]
pub struct Drawing {
    pub width: f32,
    pub height: f32,
    /// The width and the height as a share of the page or a part of it, where
    /// they are given so.
    pub share: [Option<(Relative, f32)>; 2],
    /// As wide as the line it stands on, as a rule across the page is.
    pub whole_line: bool,
    pub content: Content,
    pub anchor: Option<Anchor>,
    pub link: Option<Link>,
    pub part: Arc<PartText>,
    /// The element in the part's text.
    pub start: usize,
    pub end: usize,
}

/// A box of text inside a drawing.
pub struct TextBox {
    pub blocks: Vec<Block>,
    pub width: f32,
    pub height: f32,
    /// From the box's own top left to the page.
    pub to_page: Affine,
    /// Left, top, right and bottom.
    pub insets: [f32; 4],
    /// 0 for the top, 1 for the middle and 2 for the bottom.
    pub anchor: u8,
    /// Quarter turns of the text, clockwise.
    pub turns: i8,
    /// The shape is as tall as its text, so nothing of that is cut off.
    pub fits: bool,
    /// For text that runs through several shapes: the room in those before.
    pub chain: Option<Vec<f32>>,
}

/// Reads the `w:drawing` between `start` and `end` of a part.
pub fn read(part: &Arc<PartText>, start: usize, end: usize) -> Option<Drawing> {
    let (xml, _) = part.element(start, end);
    let document = package::parse(&xml)?;
    let drawing = document.root_element().first_element_child()?;
    let place = drawing
        .children()
        .find(|node| matches!(node.tag_name().name(), "inline" | "anchor"))?;
    let properties = child(place, "docPr");
    if properties.is_some_and(|node| flag(node, "hidden") == Some(true)) {
        return None;
    }
    let extent = child(place, "extent")?;
    let size = |name: &str| number(extent, name).filter(|v| v.is_finite() && *v >= 0.0);
    let (width, height) = (size("cx")? / EMU, size("cy")? / EMU);
    let link = properties
        .and_then(|node| child(node, "hlinkClick"))
        .and_then(|node| match part.rels.get(attr_ns(node, "id")?)? {
            Related::External(address) => Some(Link::External(address.clone())),
            Related::Part(_) => None,
        });
    let share = |axis: &str, percent: &str| {
        let node = child(place, axis)?;
        let share = child(node, percent)?.text()?.trim().parse::<f32>().ok()? / 100_000.0;
        let of = Relative::named(node.attribute("relativeFrom")?);
        (share > 0.0 && share <= 20.0).then_some((of, share))
    };
    Some(Drawing {
        width,
        height,
        share: [
            share("sizeRelH", "pctWidth"),
            share("sizeRelV", "pctHeight"),
        ],
        whole_line: false,
        content: Content::Shapes,
        anchor: (place.tag_name().name() == "anchor").then(|| anchor(place)),
        link,
        part: part.clone(),
        start,
        end,
    })
}

fn anchor(node: Node<'_>) -> Anchor {
    let distance = ["distT", "distL", "distB", "distR"]
        .map(|key| number(node, key).filter(|v| v.is_finite()).unwrap_or(0.0) / EMU);
    let wrap = node
        .children()
        .find_map(|child| match child.tag_name().name() {
            "wrapSquare" | "wrapTight" | "wrapThrough" => match child.attribute("wrapText") {
                Some("left" | "right" | "largest") => Some(Wrap::OneSide),
                _ => Some(Wrap::Square),
            },
            "wrapTopAndBottom" => Some(Wrap::TopBottom),
            _ => None,
        })
        .unwrap_or(Wrap::None);
    let mut found = Anchor {
        h: axis(child(node, "positionH")),
        v: axis(child(node, "positionV")),
        wrap,
        // What text goes around is not behind it.
        level: node
            .attribute("relativeHeight")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0),
        behind: wrap == Wrap::None && flag(node, "behindDoc").unwrap_or(false),
        distance,
    };
    if flag(node, "simplePos") == Some(true)
        && let Some(at) = child(node, "simplePos")
    {
        let place = |key| Place::Offset(number(at, key).unwrap_or(0.0) / EMU);
        found.h = (Relative::Page, place("x"));
        found.v = (Relative::Page, place("y"));
    }
    found
}

/// Where the drawing is along one axis.
fn axis(node: Option<Node<'_>>) -> (Relative, Place) {
    let Some(node) = node else {
        return (Relative::Page, Place::Offset(0.0));
    };
    let relative = Relative::named(node.attribute("relativeFrom").unwrap_or("page"));
    // A place given as a share of the page has a plain one as its fallback.
    let stated = node
        .descendants()
        .find(|node| matches!(node.tag_name().name(), "posOffset" | "align"));
    let text = stated.and_then(|node| node.text()).unwrap_or("").trim();
    let place = Place::named(text).unwrap_or_else(|| {
        let offset = text.parse::<f32>().ok().filter(|v| v.is_finite());
        Place::Offset(offset.unwrap_or(0.0) / EMU)
    });
    (relative, place)
}

impl Drawing {
    /// The boxes of text in the drawing when it is drawn in `area`.
    pub fn text_boxes(&self, env: &Env<'_>, area: Rect) -> Vec<TextBox> {
        let source = &self.part.text[self.start..self.end];
        if !source.contains("txbxContent") && !source.contains("linkedTxbx") {
            return Vec::new();
        }
        let env = Env {
            styles: env.styles,
            numbering: env.numbering,
            theme: env.theme,
            part: &self.part,
            cell: None,
            depth: env.depth + 1,
        };
        if let Content::Vml(shapes) = &self.content {
            return shapes
                .iter()
                .filter_map(|shape| vml_box(shape, &env, area, (self.width, self.height)))
                .collect();
        }
        let (xml, offset) = self.part.element(self.start, self.end);
        let Some(document) = package::parse(&xml) else {
            return Vec::new();
        };
        draw::text_places(document.root_element(), area)
            .into_iter()
            .filter(|found| word_art::bent(found.shape).is_none())
            .filter_map(|found| {
                let text = &self.part.text;
                let (mut blocks, chain) = match child(found.shape, "linkedTxbx") {
                    Some(link) => {
                        let (at, rooms) = chain::start(text, link)?;
                        (text_at(&env, at), Some(rooms))
                    }
                    None => {
                        let holder = child(found.shape, "txbx")?;
                        let content = child(holder, "txbxContent")?;
                        let chained = holder
                            .attribute("id")
                            .is_some_and(|id| chain::follows(text, id));
                        let at = content.range().start - offset + self.start;
                        (text_at(&env, at), chained.then(Vec::new))
                    }
                };
                let color = child(found.shape, "style")
                    .and_then(|style| child(style, "fontRef"))
                    .and_then(|font| env.theme.color(font, None));
                if let Some(color) = color {
                    settle_color(&mut blocks, color);
                }
                let body = child(found.shape, "bodyPr");
                let inset = |key: &str, default: f32| {
                    body.and_then(|body| number(body, key))
                        .filter(|v| v.is_finite())
                        .map_or(default, |v| v / EMU)
                };
                Some(TextBox {
                    blocks,
                    width: found.width,
                    height: found.height,
                    to_page: found.to_page,
                    insets: [
                        inset("lIns", 7.2),
                        inset("tIns", 3.6),
                        inset("rIns", 7.2),
                        inset("bIns", 3.6),
                    ],
                    anchor: match body.and_then(|body| body.attribute("anchor")) {
                        Some("ctr") => 1,
                        Some("b") => 2,
                        _ => 0,
                    },
                    fits: body.is_some_and(|body| child(body, "spAutoFit").is_some()),
                    chain,
                    turns: match body.and_then(|body| body.attribute("vert")) {
                        Some("vert" | "eaVert") => 1,
                        Some("vert270") => -1,
                        _ => 0,
                    },
                })
            })
            .collect()
    }
}

/// The blocks of the `w:txbxContent` at `at` in the part.
fn text_at(env: &Env<'_>, at: usize) -> Vec<Block> {
    let mut reader = Reader::from(&env.part.text, at);
    match reader.next() {
        Event::Start(_) => blocks(&mut reader, env),
        _ => Vec::new(),
    }
}

/// The text of `shape` in a drawing that is `size` large, drawn in `area`.
fn vml_box(shape: &vml::Shape, env: &Env<'_>, area: Rect, size: (f32, f32)) -> Option<TextBox> {
    let text = shape.text.as_ref()?;
    let rect = shape.rect_in(size, area);
    Some(TextBox {
        blocks: text_at(env, text.at),
        width: rect.width,
        height: rect.height,
        to_page: Affine::translate(-rect.width / 2.0, -rect.height / 2.0)
            .then(Affine::rotate(shape.rotation))
            .then(Affine::translate(
                rect.x + rect.width / 2.0,
                rect.y + rect.height / 2.0,
            )),
        insets: text.insets,
        anchor: text.anchor,
        turns: text.turns,
        fits: text.fits,
        chain: None,
    })
}

/// Gives text with no colour of its own the one its shape says.
fn settle_color(blocks: &mut [Block], color: Color) {
    for block in blocks {
        match block {
            Block::Para(para) => {
                for style in &mut para.styles {
                    if style.color.is_none() {
                        Arc::make_mut(style).color = Some(color);
                    }
                }
            }
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    settle_color(&mut cell.blocks, color);
                }
            }
        }
    }
}
