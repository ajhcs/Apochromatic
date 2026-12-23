//! Walks a slide, its layout and its master and draws what they hold.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use super::paint::{self, Fill, LineBuilder, StyleRef};
use super::recolor::{recolored, smoothed};
use super::shadow;
use super::tile::{self, Tiling};
use super::{Fonts, Link, Render, Target};
use crate::color::{Palette, Theme};
use crate::document::{math, word_art};
use crate::effects::Effects;
use crate::geometry;
use crate::package::{self, Node, Package, Relations, attr_ns, child, children, number};
use crate::pdf::{Canvas, Pdf};
use crate::types::{Affine, Color, EMU, GradientKind, Paint, Path, Point, Rect};
use crate::{chart, table, text};

const MAX_GROUP_DEPTH: u32 = 32;
const MAX_SHAPES: usize = 20_000;

pub struct Job<'d> {
    pub package: &'d Package,
    pub fonts: &'d Fonts,
    pub main: &'d str,
    pub part: &'d str,
    pub number: usize,
    pub slides: &'d HashMap<String, usize>,
    pub size: (f32, f32),
    pub pdf: &'d mut Pdf,
    pub canvas: &'d mut Canvas,
    pub links: &'d mut Vec<Link>,
}

/// Draws one slide onto the canvas. A slide that cannot be read stays blank.
pub fn slide(job: Job<'_>) {
    let Job {
        package,
        fonts,
        main,
        part,
        number,
        slides,
        size,
        pdf,
        canvas,
        links,
    } = job;
    let slide_relations = package.relations(part);
    let layout_part = slide_relations.of_kind("slideLayout").map(str::to_string);
    let layout_relations = layout_part.as_deref().map(|part| package.relations(part));
    let master_part = layout_relations
        .as_ref()
        .and_then(|relations| relations.of_kind("slideMaster"))
        .map(str::to_string);
    let master_relations = master_part.as_deref().map(|part| package.relations(part));
    let theme_part = master_relations
        .as_ref()
        .and_then(|relations| relations.of_kind("theme"))
        .map(str::to_string);

    let slide_text = package.text(part);
    let layout_text = layout_part.as_deref().and_then(|part| package.text(part));
    let master_text = master_part.as_deref().and_then(|part| package.text(part));
    let theme_text = theme_part.as_deref().and_then(|part| package.text(part));
    let main_text = package.text(main);
    let slide_doc = slide_text.as_deref().and_then(package::parse);
    let layout_doc = layout_text.as_deref().and_then(package::parse);
    let master_doc = master_text.as_deref().and_then(package::parse);
    let theme_doc = theme_text.as_deref().and_then(package::parse);
    let main_doc = main_text.as_deref().and_then(package::parse);

    let mut palette = theme_doc
        .as_ref()
        .map(|document| Palette::from_theme(document.root_element()))
        .unwrap_or_default();
    palette = palette.with_map(
        master_doc
            .as_ref()
            .and_then(|document| child(document.root_element(), "clrMap")),
    );
    for document in [&layout_doc, &slide_doc].into_iter().flatten() {
        let map = child(document.root_element(), "clrMapOvr")
            .and_then(|node| child(node, "overrideClrMapping"));
        palette = palette.with_map(map);
    }

    canvas.fill(
        &Path::rect(Rect {
            x: 0.0,
            y: 0.0,
            width: size.0,
            height: size.1,
        }),
        &Paint::Solid(Color::WHITE),
        false,
    );
    let Some(slide_doc) = slide_doc else {
        return;
    };

    let slide_root = slide_doc.root_element();
    let master_root = master_doc.as_ref().map(|document| document.root_element());
    let layout_root = layout_doc.as_ref().map(|document| document.root_element());
    // The background comes from the nearest of the three that states one.
    let background = [
        (Some(slide_root), Some(slide_relations.clone())),
        (layout_root, layout_relations.clone()),
        (master_root, master_relations.clone()),
    ]
    .into_iter()
    .find_map(|(root, relations)| {
        let bg = child(child(root?, "cSld")?, "bg")?;
        Some((bg, relations?))
    });
    let scene = Scene {
        theme: theme_doc
            .as_ref()
            .map(|document| Theme::from_root(document.root_element()))
            .unwrap_or_default(),
        default_text: main_doc
            .as_ref()
            .and_then(|document| child(document.root_element(), "defaultTextStyle")),
        text_styles: master_root.and_then(|root| child(root, "txStyles")),
        layout_ph: tree_of(layout_root).map(placeholders).unwrap_or_default(),
        master_ph: tree_of(master_root).map(placeholders).unwrap_or_default(),
        budget: Cell::new(MAX_SHAPES),
        size,
        background: background.clone(),
        labels: RefCell::new(None),
        shadows: RefCell::new(HashMap::new()),
        theme_relations: theme_part.as_deref().map(|part| package.relations(part)),
    };

    let mut render = Render {
        package,
        fonts,
        palette: Arc::new(palette),
        pdf,
        canvas,
        relations: slide_relations.clone(),
        number,
        links,
        slides,
        inherited: [layout_relations.clone(), master_relations.clone()]
            .into_iter()
            .flatten()
            .collect(),
    };

    let show = |root: Node<'_>| root.attribute("showMasterSp") != Some("0");
    let slide_shows = show(slide_root);
    let layout_shows = layout_root.is_none_or(show);

    if let Some((bg, relations)) = background {
        render.relations = relations;
        draw_background(&scene, &mut render, bg);
    }

    let root = Context {
        frame: Frame::ROOT,
        group_fill: None,
        role: Role::Master,
    };
    if slide_shows
        && layout_shows
        && let (Some(tree), Some(relations)) = (tree_of(master_root), master_relations)
    {
        render.relations = relations;
        draw_children(&scene, &mut render, &root, tree);
    }
    if slide_shows && let (Some(tree), Some(relations)) = (tree_of(layout_root), layout_relations) {
        render.relations = relations;
        let layout = Context {
            role: Role::Layout,
            ..root
        };
        draw_children(&scene, &mut render, &layout, tree);
    }
    if let Some(tree) = tree_of(Some(slide_root)) {
        render.relations = slide_relations;
        let on_slide = Context {
            role: Role::Slide,
            ..root
        };
        draw_children(&scene, &mut render, &on_slide, tree);
        // ActiveX controls follow the shapes, each as its saved picture.
        let controls = child(slide_root, "cSld").and_then(|content| child(content, "controls"));
        for control in controls.into_iter().flat_map(shapes).take(MAX_SHAPES) {
            match child(control, "pic") {
                Some(picture) => draw_picture(&scene, &mut render, &on_slide, picture),
                None => draw_vml_control(&mut render, control),
            }
        }
    }
}

/// What drawing a picture, shape, chart or diagram of a Word document needs.
pub struct DrawingJob<'d> {
    pub package: &'d Package,
    pub fonts: &'d Fonts,
    pub palette: &'d Palette,
    /// The text of the theme part.
    pub theme: Option<&'d str>,
    pub relations: Arc<Relations>,
    pub pdf: &'d mut Pdf,
    pub canvas: &'d mut Canvas,
}

/// Draws what the first `a:graphicData` in `root` holds into `area`. The text
/// in shapes is left to the document: see [`text_places`].
pub fn drawing(job: DrawingJob<'_>, root: Node<'_>, area: Rect) {
    let Some(content) = graphic(root) else {
        return;
    };
    let theme = job.theme.and_then(package::parse);
    let scene = Scene {
        theme: theme
            .as_ref()
            .map(|document| Theme::from_root(document.root_element()))
            .unwrap_or_default(),
        default_text: None,
        text_styles: None,
        layout_ph: Vec::new(),
        master_ph: Vec::new(),
        budget: Cell::new(MAX_SHAPES),
        size: (area.width, area.height),
        background: None,
        labels: RefCell::new(None),
        shadows: RefCell::new(HashMap::new()),
        theme_relations: None,
    };
    let mut render = Render {
        package: job.package,
        fonts: job.fonts,
        palette: Arc::new(job.palette.clone()),
        pdf: job.pdf,
        canvas: job.canvas,
        relations: job.relations,
        number: 0,
        links: &mut Vec::new(),
        slides: &HashMap::new(),
        inherited: Vec::new(),
    };
    let context = Context {
        frame: Frame::fitting(content, area),
        group_fill: None,
        role: Role::Slide,
    };
    match content.tag_name().name() {
        "wsp" => draw_shape(&scene, &mut render, &context, content),
        "pic" if own_place(content).is_some() => {
            draw_picture(&scene, &mut render, &context, content);
        }
        "pic" => {
            if let Some(fill) = child(content, "blipFill") {
                draw_blip(&mut render, fill, area, None, None);
            }
        }
        "wgp" | "wpc" | "lockedCanvas" => {
            let fill = child(content, "bg").and_then(paint::fill_element);
            let (width, height) = (area.width, area.height);
            let fill =
                fill.map(|fill| paint::resolve_fill(&render.palette, fill, None, width, height));
            if let Some(Fill::Paint(paint)) = fill {
                let whole = Rect {
                    x: 0.0,
                    y: 0.0,
                    ..area
                };
                render.canvas.save();
                render.canvas.transform(Affine::translate(area.x, area.y));
                render.canvas.fill(&Path::rect(whole), &paint, false);
                render.canvas.restore();
            }
            draw_children(&scene, &mut render, &context, content);
        }
        "chart" => {
            let part = attr_ns(content, "id").and_then(|id| render.relations.part(id));
            if let Some(part) = part.map(str::to_string) {
                render.canvas.save();
                render.canvas.transform(Affine::translate(area.x, area.y));
                let local = Rect {
                    x: 0.0,
                    y: 0.0,
                    ..area
                };
                chart::draw(&mut render, &part, local);
                render.canvas.restore();
            }
        }
        "relIds" => draw_diagram(&scene, &mut render, &context, content, &Xfrm::filling(area)),
        _ => {}
    }
    if matches!(content.tag_name().name(), "wsp" | "wgp" | "wpc") {
        draw_bent_words(&mut render, root, area);
    }
}

/// Draws the words in the shapes of a Word drawing that are bent along a
/// shape. All other text there is laid out by the document.
fn draw_bent_words(render: &mut Render<'_>, root: Node<'_>, area: Rect) {
    for place in text_places(root, area) {
        let Some(properties) = word_art::bent(place.shape) else {
            continue;
        };
        let Some(xml) = word_art::text_body(place.shape) else {
            continue;
        };
        let Some(document) = package::parse(&xml) else {
            continue;
        };
        let body = text::Body {
            node: document.root_element(),
            properties: vec![properties],
            lists: Vec::new(),
            color: None,
            typeface: Some("+mn-lt".to_string()),
            bold: None,
            italic: None,
            size: 11.0,
            insets: None,
            anchor: None,
        };
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: place.width,
            height: place.height,
        };
        render.canvas.save();
        render.canvas.transform(place.to_page);
        text::draw(render, &body, area);
        render.canvas.restore();
    }
}

/// The picture, shape, group, chart or diagram of a Word drawing.
fn graphic<'a>(root: Node<'a>) -> Option<Node<'a>> {
    root.descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "graphicData")?
        .first_element_child()
}

fn own_place(node: Node<'_>) -> Option<Xfrm> {
    let properties = child(node, "spPr").or_else(|| child(node, "grpSpPr"))?;
    child(properties, "xfrm").and_then(Xfrm::read)
}

/// The place for text in a shape of a Word drawing.
pub struct TextPlace<'a> {
    pub shape: Node<'a>,
    pub width: f32,
    pub height: f32,
    /// From the place's own top left to the page.
    pub to_page: Affine,
}

/// Where the shapes of a Word drawing in `area` have room for text.
pub fn text_places<'a>(root: Node<'a>, area: Rect) -> Vec<TextPlace<'a>> {
    let mut found = Vec::new();
    if let Some(content) = graphic(root) {
        let frame = Frame::fitting(content, area);
        if content.tag_name().name() == "wsp" {
            found.extend(text_place(content, &frame));
        } else {
            places_in(content, &frame, &mut found);
        }
    }
    found
}

fn places_in<'a>(tree: Node<'a>, frame: &Frame, found: &mut Vec<TextPlace<'a>>) {
    for node in shapes(tree) {
        if found.len() >= MAX_SHAPES {
            return;
        }
        match node.tag_name().name() {
            "wsp" => found.extend(text_place(node, frame)),
            "grpSp" | "wgp" if frame.depth < MAX_GROUP_DEPTH => {
                if let Some(place) = own_place(node) {
                    places_in(node, &frame.inside(&place), found);
                }
            }
            _ => {}
        }
    }
}

fn text_place<'a>(shape: Node<'a>, frame: &Frame) -> Option<TextPlace<'a>> {
    let placed = frame.place(&own_place(shape)?);
    let text = geometry::outline(child(shape, "spPr"), placed.width, placed.height).text;
    Some(TextPlace {
        shape,
        width: text.width,
        height: text.height,
        to_page: Affine::translate(text.x, text.y).then(placed.text_transform()),
    })
}

fn tree_of<'a>(root: Option<Node<'a>>) -> Option<Node<'a>> {
    child(child(root?, "cSld")?, "spTree")
}

/// What the layout and master offer the slide.
struct Scene<'a> {
    theme: Theme<'a>,
    default_text: Option<Node<'a>>,
    text_styles: Option<Node<'a>>,
    layout_ph: Vec<Placeholder<'a>>,
    master_ph: Vec<Placeholder<'a>>,
    budget: Cell<usize>,
    size: (f32, f32),
    /// The slide's own background and the relations it is read through, for
    /// shapes that ask to be filled with it.
    background: Option<(Node<'a>, Arc<Relations>)>,
    /// While a diagram is drawn: the text color its data gives each shape.
    labels: RefCell<Option<HashMap<String, Color>>>,
    shadows: RefCell<shadow::Made>,
    /// The relationships of the theme part.
    theme_relations: Option<Arc<Relations>>,
}

struct Placeholder<'a> {
    class: &'static str,
    kind: &'a str,
    index: Option<&'a str>,
    node: Node<'a>,
}

/// Placeholders of different types that share their styling.
fn class_of(kind: &str) -> &'static str {
    match kind {
        "title" | "ctrTitle" => "title",
        "dt" => "dt",
        "ftr" => "ftr",
        "sldNum" => "sldNum",
        "hdr" => "hdr",
        _ => "body",
    }
}

fn properties_of<'a>(shape: Node<'a>) -> Option<Node<'a>> {
    shape
        .children()
        .find(|node| node.is_element() && node.tag_name().name().starts_with("nv"))
}

fn placeholder_of<'a>(shape: Node<'a>) -> Option<Node<'a>> {
    child(child(properties_of(shape)?, "nvPr")?, "ph")
}

fn placeholders<'a>(tree: Node<'a>) -> Vec<Placeholder<'a>> {
    shapes(tree)
        .into_iter()
        .filter_map(|node| {
            let ph = placeholder_of(node)?;
            let kind = ph.attribute("type").unwrap_or("obj");
            Some(Placeholder {
                class: class_of(kind),
                kind,
                index: ph.attribute("idx"),
                node,
            })
        })
        .collect()
}

/// The shapes in a tree, with alternative content settled: the fallback is
/// preferred, since it uses only what every reader knows. For equations it
/// is a picture of them, so those are taken as written.
fn shapes<'a>(tree: Node<'a>) -> Vec<Node<'a>> {
    let mut found = Vec::new();
    collect_shapes(tree, &mut found, 0);
    found
}

fn collect_shapes<'a>(tree: Node<'a>, found: &mut Vec<Node<'a>>, depth: u32) {
    for node in tree.children().filter(|node| node.is_element()) {
        if node.tag_name().name() == "AlternateContent" {
            if depth < 4 {
                let branch = children(node, "Choice")
                    .find(|choice| math::is_in(*choice))
                    .or_else(|| child(node, "Fallback"))
                    .or_else(|| child(node, "Choice"));
                if let Some(branch) = branch {
                    collect_shapes(branch, found, depth + 1);
                }
            }
        } else {
            found.push(node);
        }
    }
}

fn find_placeholder<'s, 'a>(
    list: &'s [Placeholder<'a>],
    class: &str,
    kind: &str,
    index: Option<&str>,
) -> Option<&'s Placeholder<'a>> {
    if let Some(index) = index {
        let same_index = |placeholder: &&Placeholder<'a>| placeholder.index == Some(index);
        if let Some(found) = list
            .iter()
            .filter(same_index)
            .find(|placeholder| placeholder.class == class)
        {
            return Some(found);
        }
        if index != "0"
            && let Some(found) = list.iter().find(same_index)
        {
            return Some(found);
        }
    }
    list.iter()
        .find(|placeholder| placeholder.kind == kind)
        .or_else(|| list.iter().find(|placeholder| placeholder.class == class))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Master,
    Layout,
    Slide,
}

#[derive(Clone, Copy)]
struct Context<'a> {
    frame: Frame,
    group_fill: Option<Node<'a>>,
    role: Role,
}

/// How child coordinates map to the slide inside nested groups.
#[derive(Clone, Copy)]
struct Frame {
    affine: Affine,
    scale_x: f32,
    scale_y: f32,
    rotation: f32,
    flip_h: bool,
    flip_v: bool,
    depth: u32,
}

impl Frame {
    const ROOT: Self = Self {
        affine: Affine::IDENTITY,
        scale_x: 1.0,
        scale_y: 1.0,
        rotation: 0.0,
        flip_h: false,
        flip_v: false,
        depth: 0,
    };

    /// The frame in which `content`, a Word drawing, fills `area`: a drawing
    /// says where it goes and how large it is apart from its shapes.
    fn fitting(content: Node<'_>, area: Rect) -> Self {
        let whole = Xfrm::filling(area);
        let own = own_place(content);
        let place = match content.tag_name().name() {
            // A group turns with everything in it.
            "wgp" | "lockedCanvas" => own.map(|own| Xfrm {
                x: whole.x,
                y: whole.y,
                w: whole.w,
                h: whole.h,
                ..own
            }),
            "wsp" | "pic" => own.map(|own| Xfrm {
                child_x: own.x,
                child_y: own.y,
                child_w: own.w,
                child_h: own.h,
                ..whole
            }),
            "relIds" => return Self::ROOT,
            _ => None,
        };
        Self::ROOT.inside(&place.unwrap_or(whole))
    }

    fn mirrored(&self) -> bool {
        self.flip_h != self.flip_v
    }

    /// The frame inside a group.
    fn inside(&self, group: &Xfrm) -> Self {
        let ratio = |outer: f32, inner: f32| {
            if inner.abs() > 1e-3 && outer.is_finite() {
                outer / inner
            } else {
                1.0
            }
        };
        let (sx, sy) = (ratio(group.w, group.child_w), ratio(group.h, group.child_h));
        let flip = |on: bool| if on { -1.0 } else { 1.0 };
        let local = Affine::translate(
            -(group.child_x + group.child_w / 2.0),
            -(group.child_y + group.child_h / 2.0),
        )
        .then(Affine::scale(
            sx * flip(group.flip_h),
            sy * flip(group.flip_v),
        ))
        .then(Affine::rotate(group.rotation))
        .then(Affine::translate(
            group.x + group.w / 2.0,
            group.y + group.h / 2.0,
        ));
        Self {
            affine: local.then(self.affine),
            scale_x: self.scale_x * sx.abs(),
            scale_y: self.scale_y * sy.abs(),
            rotation: self.rotation + self.signed(group.rotation),
            flip_h: self.flip_h != group.flip_h,
            flip_v: self.flip_v != group.flip_v,
            depth: self.depth + 1,
        }
    }

    fn signed(&self, rotation: f32) -> f32 {
        if self.mirrored() { -rotation } else { rotation }
    }

    /// A box given in this frame's coordinates, on the slide.
    fn place(&self, xfrm: &Xfrm) -> Placed {
        let center = self.affine.apply(Point {
            x: xfrm.x + xfrm.w / 2.0,
            y: xfrm.y + xfrm.h / 2.0,
        });
        Placed {
            x: center.x,
            y: center.y,
            width: xfrm.w * self.scale_x,
            height: xfrm.h * self.scale_y,
            rotation: self.rotation + self.signed(xfrm.rotation),
            flip_h: xfrm.flip_h != self.flip_h,
            flip_v: xfrm.flip_v != self.flip_v,
        }
    }
}

/// A box on the slide: its center, size and turn.
#[derive(Clone, Copy)]
struct Placed {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    rotation: f32,
    flip_h: bool,
    flip_v: bool,
}

impl Placed {
    /// From the box's own top left to the slide, mirrored as it is.
    fn transform(&self) -> Affine {
        let flip = |on: bool| if on { -1.0 } else { 1.0 };
        Affine::translate(-self.width / 2.0, -self.height / 2.0)
            .then(Affine::scale(flip(self.flip_h), flip(self.flip_v)))
            .then(Affine::rotate(self.rotation))
            .then(Affine::translate(self.x, self.y))
    }

    /// The same without the mirroring; upside down text is turned instead.
    fn text_transform(&self) -> Affine {
        let mut transform = Affine::translate(-self.width / 2.0, -self.height / 2.0);
        if self.flip_v {
            transform = transform.then(Affine::rotate(180.0));
        }
        transform
            .then(Affine::rotate(self.rotation))
            .then(Affine::translate(self.x, self.y))
    }

    fn local(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: self.width,
            height: self.height,
        }
    }

    fn bounds(&self) -> Rect {
        let transform = self.transform();
        let corners = [
            (0.0, 0.0),
            (self.width, 0.0),
            (self.width, self.height),
            (0.0, self.height),
        ]
        .map(|(x, y)| transform.apply(Point { x, y }));
        let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for corner in corners {
            left = left.min(corner.x);
            right = right.max(corner.x);
            top = top.min(corner.y);
            bottom = bottom.max(corner.y);
        }
        Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        }
    }
}

/// An `a:xfrm`: where a shape is, in points, and its group's child space.
#[derive(Clone, Copy, Default)]
struct Xfrm {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rotation: f32,
    flip_h: bool,
    flip_v: bool,
    child_x: f32,
    child_y: f32,
    child_w: f32,
    child_h: f32,
}

impl Xfrm {
    /// A group that fills `area` with children in its own coordinates.
    fn filling(area: Rect) -> Self {
        Self {
            x: area.x,
            y: area.y,
            w: area.width,
            h: area.height,
            child_w: area.width,
            child_h: area.height,
            ..Self::default()
        }
    }

    fn read(node: Node<'_>) -> Option<Self> {
        let off = child(node, "off")?;
        let ext = child(node, "ext")?;
        let finite = |value: Option<f32>| value.filter(|v| v.is_finite()).unwrap_or(0.0);
        let (x, y) = (
            finite(number(off, "x")) / EMU,
            finite(number(off, "y")) / EMU,
        );
        let (w, h) = (
            finite(number(ext, "cx")).max(0.0) / EMU,
            finite(number(ext, "cy")).max(0.0) / EMU,
        );
        let mut xfrm = Self {
            x,
            y,
            w,
            h,
            rotation: finite(number(node, "rot")) / 60_000.0,
            flip_h: package::flag(node, "flipH").unwrap_or(false),
            flip_v: package::flag(node, "flipV").unwrap_or(false),
            child_x: x,
            child_y: y,
            child_w: w,
            child_h: h,
        };
        if let (Some(origin), Some(size)) = (child(node, "chOff"), child(node, "chExt")) {
            xfrm.child_x = finite(number(origin, "x")) / EMU;
            xfrm.child_y = finite(number(origin, "y")) / EMU;
            xfrm.child_w = finite(number(size, "cx")) / EMU;
            xfrm.child_h = finite(number(size, "cy")) / EMU;
        }
        Some(xfrm)
    }
}

fn draw_children<'a>(
    scene: &Scene<'a>,
    render: &mut Render<'_>,
    context: &Context<'a>,
    tree: Node<'a>,
) {
    for node in shapes(tree) {
        if scene.budget.get() == 0 {
            return;
        }
        scene.budget.set(scene.budget.get() - 1);
        if hidden(node) {
            continue;
        }
        match node.tag_name().name() {
            "sp" | "cxnSp" | "wsp" => draw_shape(scene, render, context, node),
            "pic" => draw_picture(scene, render, context, node),
            "grpSp" | "wgp" => draw_group(scene, render, context, node),
            "graphicFrame" => draw_frame(scene, render, context, node),
            _ => {}
        }
    }
}

fn hidden(node: Node<'_>) -> bool {
    properties_of(node)
        .and_then(|properties| child(properties, "cNvPr"))
        .is_some_and(|node| package::flag(node, "hidden") == Some(true))
}

fn draw_group<'a>(
    scene: &Scene<'a>,
    render: &mut Render<'_>,
    context: &Context<'a>,
    node: Node<'a>,
) {
    if context.frame.depth >= MAX_GROUP_DEPTH {
        return;
    }
    let Some(properties) = child(node, "grpSpPr") else {
        return;
    };
    let Some(xfrm) = child(properties, "xfrm").and_then(Xfrm::read) else {
        return;
    };
    let group_fill = match paint::fill_element(properties) {
        Some(fill) if fill.tag_name().name() == "grpFill" => context.group_fill,
        Some(fill) => Some(fill),
        None => context.group_fill,
    };
    let inner = Context {
        frame: context.frame.inside(&xfrm),
        group_fill,
        role: context.role,
    };
    let placed = context.frame.place(&xfrm);
    add_link(render, node, placed.bounds());
    draw_children(scene, render, &inner, node);
}

/// A shape's placeholder and the layout and master shapes it inherits from.
struct Inherit<'s, 'a> {
    class: Option<&'static str>,
    layout: Option<&'s Placeholder<'a>>,
    master: Option<&'s Placeholder<'a>>,
}

fn inherit<'s, 'a>(scene: &'s Scene<'a>, role: Role, node: Node<'a>) -> Inherit<'s, 'a> {
    let mut none = Inherit {
        class: None,
        layout: None,
        master: None,
    };
    if role != Role::Slide {
        // Text on the master and layouts themselves is what `otherStyle`
        // is for.
        none.class = Some("other");
        return none;
    }
    let Some(ph) = placeholder_of(node) else {
        return none;
    };
    let kind = ph.attribute("type").unwrap_or("obj");
    let class = class_of(kind);
    let layout = find_placeholder(&scene.layout_ph, class, kind, ph.attribute("idx"));
    let master_kind = layout.map_or(kind, |found| found.kind);
    let master = scene
        .master_ph
        .iter()
        .find(|found| found.kind == master_kind)
        .or_else(|| scene.master_ph.iter().find(|found| found.class == class));
    Inherit {
        class: Some(class),
        layout,
        master,
    }
}

impl<'s, 'a> Inherit<'s, 'a> {
    /// The shape and what it inherits from, most specific first.
    fn chain(&self, node: Node<'a>) -> Vec<Node<'a>> {
        let mut chain = vec![node];
        chain.extend(self.layout.map(|found| found.node));
        chain.extend(self.master.map(|found| found.node));
        chain
    }
}

fn draw_shape<'a>(
    scene: &Scene<'a>,
    render: &mut Render<'_>,
    context: &Context<'a>,
    node: Node<'a>,
) {
    let inherited = inherit(scene, context.role, node);
    if context.role != Role::Slide && placeholder_of(node).is_some() {
        return;
    }
    let chain = inherited.chain(node);
    let properties: Vec<Node<'a>> = chain
        .iter()
        .filter_map(|node| child(*node, "spPr"))
        .collect();
    let Some(mut xfrm) = properties
        .iter()
        .find_map(|properties| child(*properties, "xfrm").and_then(Xfrm::read))
    else {
        return;
    };
    xfrm.rotation += camera_turn(&properties);
    let placed = context.frame.place(&xfrm);
    if !(placed.width.is_finite() && placed.height.is_finite()) {
        return;
    }
    let palette = render.palette.clone();
    let style = chain.iter().find_map(|node| child(*node, "style"));
    let geometry_node = properties
        .iter()
        .copied()
        .find(|node| child(*node, "prstGeom").is_some() || child(*node, "custGeom").is_some());
    let outline = geometry::outline(geometry_node, placed.width, placed.height);

    let use_background =
        matches!(node.attribute("useBgFill"), Some("1" | "true")) && scene.background.is_some();
    let fill = if use_background {
        Fill::None
    } else {
        shape_fill(scene, &palette, &properties, style, context, placed)
    };
    let line = shape_line(scene, &palette, &properties, style, placed);
    let effects = properties
        .iter()
        .find_map(|properties| child(*properties, "effectLst"))
        .or_else(|| {
            let reference = style.and_then(|style| child(style, "effectRef"))?;
            let reference = StyleRef::of(&palette, reference)?;
            scene.theme.effect(reference.index)
        });
    let shadow = effects.and_then(|effects| paint::shadow(&palette, effects, None));
    let bevel = properties
        .iter()
        .find_map(|properties| child(*properties, "sp3d"))
        .or_else(|| {
            let reference = style.and_then(|style| child(style, "effectRef"))?;
            scene.theme.solid(StyleRef::of(&palette, reference)?.index)
        })
        .and_then(bevel_width);

    render.canvas.save();
    render.canvas.transform(placed.transform());
    let painted = use_background || !matches!(fill, Fill::None);
    if let Some(shadow) = &shadow {
        // A shape with a fill casts that; one with only a line, the line.
        let (parts, width): (Vec<&Path>, Option<f32>) = match (&line, painted) {
            (_, true) => (
                outline
                    .parts
                    .iter()
                    .filter(|part| part.fill.is_some())
                    .map(|part| &part.path)
                    .collect(),
                None,
            ),
            (Some(line), false) => (
                outline
                    .parts
                    .iter()
                    .filter(|part| part.stroked)
                    .map(|part| &part.path)
                    .collect(),
                Some(line.stroke.width),
            ),
            (None, false) => (Vec::new(), None),
        };
        let mut made = scene.shadows.borrow_mut();
        shadow::draw(render.canvas, render.pdf, &mut made, &parts, width, shadow);
    }
    if let Some((halo, reach)) = effects.and_then(|effects| paint::glow(&palette, effects)) {
        let parts: Vec<&Path> = outline
            .parts
            .iter()
            .filter(|part| {
                if painted {
                    part.fill.is_some()
                } else {
                    part.stroked
                }
            })
            .map(|part| &part.path)
            .collect();
        let width = reach + line.as_ref().map_or(0.0, |line| line.stroke.width);
        let mut made = scene.shadows.borrow_mut();
        shadow::draw(
            render.canvas,
            render.pdf,
            &mut made,
            &parts,
            Some(width),
            &halo,
        );
    }
    // A solid shape with soft edges is one blurred picture.
    let feathered = match (&fill, effects.and_then(|effects| paint::soft_edge(effects))) {
        (Fill::Paint(Paint::Solid(color)), Some(radius)) => {
            let parts: Vec<&Path> = outline
                .parts
                .iter()
                .filter(|part| part.fill.is_some())
                .map(|part| &part.path)
                .collect();
            let mut made = scene.shadows.borrow_mut();
            let (canvas, pdf) = (&mut *render.canvas, &mut *render.pdf);
            shadow::fill_softly(canvas, pdf, &mut made, &parts, *color, radius);
            true
        }
        // Any other fill fades through a mask.
        (Fill::Paint(_) | Fill::Blip(_), Some(radius)) => {
            soften(scene, render, &outline, radius);
            false
        }
        _ => false,
    };
    for part in &outline.parts {
        if use_background && part.fill.is_some() {
            draw_background_in(scene, render, &part.path, placed.transform());
        }
        match (&fill, part.fill) {
            _ if feathered => {}
            (Fill::Paint(paint), Some(shift)) => {
                render
                    .canvas
                    .fill(&part.path, &paint::shade(paint, shift), false);
            }
            (Fill::Blip(blip), Some(_)) => {
                draw_blip(render, *blip, placed.local(), Some(&part.path), None);
            }
            _ => {}
        }
        if let (Some(width), Some(_), true, false) = (bevel, part.fill, painted, feathered) {
            draw_bevel(render.canvas, &part.path, placed.local(), width);
        }
        if let (Some(line), true, false) = (&line, part.stroked, feathered) {
            let path = trimmed_if_open(&part.path, line);
            render.canvas.stroke(&path, &line.stroke);
            if is_open(&part.path) {
                paint::draw_ends(render.canvas, &part.path, line);
            }
        }
    }
    render.canvas.restore();

    add_link(render, node, placed.bounds());
    let color = diagram_text_color(scene.labels.borrow().as_ref(), &palette, node, style, &fill);
    draw_text(
        scene,
        render,
        &inherited,
        node,
        color,
        style,
        &placed,
        outline.text,
        text_box(node, &xfrm, &placed),
    );
}

fn is_open(path: &Path) -> bool {
    !path
        .0
        .iter()
        .any(|segment| matches!(segment, crate::types::Segment::Close))
}

fn trimmed_if_open(path: &Path, line: &paint::Line) -> Path {
    if is_open(path) && (line.head.is_some() || line.tail.is_some()) {
        paint::trimmed(path, line)
    } else {
        path.clone()
    }
}

/// A diagram shape's own text box, as `dsp:txXfrm` states it: placed in the
/// diagram's space, not the shape's, and turned by `turn` on top of the
/// shape's own turn. The two add: a shape set upside down carries a half
/// turn back in its text box, so the words stand upright.
struct TextBox {
    /// The box's middle from the shape's middle, on the slide.
    dx: f32,
    dy: f32,
    width: f32,
    height: f32,
    turn: f32,
}

fn text_box(node: Node<'_>, shape: &Xfrm, placed: &Placed) -> Option<TextBox> {
    let xfrm = Xfrm::read(child(node, "txXfrm")?)?;
    let scale = if shape.w > 0.0 {
        placed.width / shape.w
    } else {
        1.0
    };
    let (dx, dy) = (
        (xfrm.x + xfrm.w / 2.0) - (shape.x + shape.w / 2.0),
        (xfrm.y + xfrm.h / 2.0) - (shape.y + shape.h / 2.0),
    );
    let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
    Some(TextBox {
        dx: finite(dx * scale),
        dy: finite(dy * scale),
        width: xfrm.w * scale,
        height: xfrm.h * scale,
        turn: finite(xfrm.rotation),
    })
}

impl TextBox {
    /// Where its text goes: the area, and the way from it to the slide.
    fn frame(&self, placed: &Placed) -> (Rect, Affine) {
        let flipped = if placed.flip_v { 180.0 } else { 0.0 };
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: self.width,
            height: self.height,
        };
        let to_slide = Affine::translate(-self.width / 2.0, -self.height / 2.0)
            .then(Affine::rotate(placed.rotation + self.turn + flipped))
            .then(Affine::translate(placed.x + self.dx, placed.y + self.dy));
        (area, to_slide)
    }
}

/// A gradient that does not turn with its shape (`rotWithShape` off) is
/// laid out again against the slide, which is the shape's own frame turned
/// back by the shape's rotation.
fn unspun<'a>(fill: Fill<'a>, element: Node<'_>, placed: Placed) -> Fill<'a> {
    let fixed = matches!(element.attribute("rotWithShape"), Some("0" | "false"));
    let Fill::Paint(Paint::Gradient(mut gradient)) = fill else {
        return fill;
    };
    if !fixed || placed.rotation.abs() < 0.01 {
        return Fill::Paint(Paint::Gradient(gradient));
    }
    let turn = Affine::rotate(-placed.rotation);
    let (half_w, half_h) = (placed.width / 2.0, placed.height / 2.0);
    gradient.kind = match gradient.kind {
        GradientKind::Linear { from, to } => {
            // The ramp keeps its slide direction and spans the box in it.
            let step = turn.apply(Point {
                x: to.x - from.x,
                y: to.y - from.y,
            });
            let origin = turn.apply(Point { x: 0.0, y: 0.0 });
            let (dx, dy) = (step.x - origin.x, step.y - origin.y);
            let length = dx.hypot(dy).max(f32::EPSILON);
            let (dx, dy) = (dx / length, dy / length);
            let reach = (half_w * dx).abs() + (half_h * dy).abs();
            GradientKind::Linear {
                from: Point {
                    x: half_w - dx * reach,
                    y: half_h - dy * reach,
                },
                to: Point {
                    x: half_w + dx * reach,
                    y: half_h + dy * reach,
                },
            }
        }
        GradientKind::Radial { center, radius } => GradientKind::Radial {
            center: Affine::translate(-half_w, -half_h)
                .then(turn)
                .then(Affine::translate(half_w, half_h))
                .apply(center),
            radius,
        },
    };
    Fill::Paint(Paint::Gradient(gradient))
}

fn shape_fill<'a>(
    scene: &Scene<'a>,
    palette: &Palette,
    properties: &[Node<'a>],
    style: Option<Node<'a>>,
    context: &Context<'a>,
    placed: Placed,
) -> Fill<'a> {
    let (w, h) = (placed.width, placed.height);
    // A slide shape's own style is nearer than "no fill" taken from the
    // layout or master's placeholder: it is what makes a white-text title on
    // an accent color show its color.
    let styled = style
        .and_then(|style| child(style, "fillRef"))
        .and_then(|node| StyleRef::of(palette, node))
        .is_some_and(|reference| reference.index > 0);
    let own = properties
        .iter()
        .enumerate()
        .find_map(|(at, node)| Some((at, paint::fill_element(*node)?)))
        .filter(|(at, element)| !(*at > 0 && styled && element.tag_name().name() == "noFill"))
        .map(|(_, element)| element)
        // A gradient with no stops says nothing; the style's fill is meant.
        .filter(|element| {
            element.tag_name().name() != "gradFill"
                || child(*element, "gsLst").is_some_and(|list| child(list, "gs").is_some())
        });
    let fill = match own {
        Some(element) => unspun(
            paint::resolve_fill(palette, element, None, w, h),
            element,
            placed,
        ),
        None => {
            let reference = style
                .and_then(|style| child(style, "fillRef"))
                .and_then(|node| StyleRef::of(palette, node));
            match reference
                .and_then(|reference| Some((reference.fill(&scene.theme)?, reference.color)))
            {
                Some((element, color)) => paint::resolve_fill(palette, element, color, w, h),
                None => Fill::None,
            }
        }
    };
    match fill {
        Fill::Group => match context.group_fill {
            Some(element) => match paint::resolve_fill(palette, element, None, w, h) {
                Fill::Group => Fill::None,
                other => other,
            },
            None => Fill::None,
        },
        other => other,
    }
}

fn shape_line<'a>(
    scene: &Scene<'a>,
    palette: &Palette,
    properties: &[Node<'a>],
    style: Option<Node<'a>>,
    placed: Placed,
) -> Option<paint::Line> {
    let area = (placed.width, placed.height);
    let mut builder = LineBuilder::new(palette);
    if let Some(reference) = style
        .and_then(|style| child(style, "lnRef"))
        .and_then(|node| StyleRef::of(palette, node))
        && let Some(line) = scene.theme.line(reference.index)
    {
        builder.apply(line, reference.color, area);
    }
    let styled = style
        .and_then(|style| child(style, "lnRef"))
        .and_then(|node| StyleRef::of(palette, node))
        .is_some_and(|reference| reference.index > 0);
    for (at, properties) in properties.iter().enumerate().rev() {
        if let Some(line) = child(*properties, "ln") {
            // As for fills, an inherited "no line" does not beat the
            // shape's own style.
            if at > 0 && styled && child(line, "noFill").is_some() {
                continue;
            }
            builder.apply(line, None, area);
        }
    }
    builder.build()
}

/// The default text color of a shape: its style's font color, except in a
/// diagram where the colors part decides, or where the font color would be
/// the fill's own and the text would vanish; then it is the dark one.
fn diagram_text_color(
    labels: Option<&HashMap<String, Color>>,
    palette: &Palette,
    node: Node<'_>,
    style: Option<Node<'_>>,
    fill: &Fill<'_>,
) -> Option<Color> {
    let font = style
        .and_then(|style| child(style, "fontRef"))
        .and_then(|font| palette.color(font, None));
    let Some(labels) = labels else {
        return font;
    };
    if let Some(found) = node.attribute("modelId").and_then(|id| labels.get(id)) {
        return Some(*found);
    }
    match (font, fill) {
        (Some(font), Fill::Paint(Paint::Solid(solid))) if same_color(font, *solid) => {
            palette.named("dk1").or(Some(Color::BLACK))
        }
        _ => font,
    }
}

fn same_color(a: Color, b: Color) -> bool {
    (a.red - b.red).abs() < 0.004
        && (a.green - b.green).abs() < 0.004
        && (a.blue - b.blue).abs() < 0.004
}

#[allow(clippy::too_many_arguments)]
fn draw_text<'a>(
    scene: &Scene<'a>,
    render: &mut Render<'_>,
    inherited: &Inherit<'_, 'a>,
    node: Node<'a>,
    color: Option<Color>,
    style: Option<Node<'a>>,
    placed: &Placed,
    area: Rect,
    own_box: Option<TextBox>,
) {
    let Some(text_body) = child(node, "txBody") else {
        return;
    };
    if !text_body
        .descendants()
        .any(|node| node.is_element() && node.tag_name().name() == "t")
    {
        return;
    }
    let body_of = |placeholder: Option<&Placeholder<'a>>, name: &str| {
        placeholder
            .and_then(|found| child(found.node, "txBody"))
            .and_then(|body| child(body, name))
    };
    let mut properties: Vec<Node<'a>> = Vec::new();
    properties.extend(body_of(inherited.master, "bodyPr"));
    properties.extend(body_of(inherited.layout, "bodyPr"));
    let mut lists: Vec<Node<'a>> = Vec::new();
    lists.extend(scene.default_text);
    // On a slide, a shape that is not a placeholder takes the presentation's
    // default text style and nothing from the master's text styles, which
    // are for placeholders (and for text on the master itself). The theme's
    // `objectDefaults` are copied into a shape when it is made, so a file
    // that wants them has them in the shape already.
    let style_name = match inherited.class {
        Some("title") => Some("titleStyle"),
        Some("body") => Some("bodyStyle"),
        Some(_) => Some("otherStyle"),
        None => None,
    };
    lists.extend(
        style_name.and_then(|name| scene.text_styles.and_then(|styles| child(styles, name))),
    );
    lists.extend(body_of(inherited.master, "lstStyle"));
    lists.extend(body_of(inherited.layout, "lstStyle"));
    let font = style.and_then(|style| child(style, "fontRef"));
    let body = text::Body {
        node: text_body,
        properties,
        lists,
        color,
        typeface: font.and_then(|font| match font.attribute("idx") {
            Some("minor") => Some("+mn-lt".to_string()),
            Some("major") => Some("+mj-lt".to_string()),
            _ => None,
        }),
        bold: None,
        italic: None,
        size: 18.0,
        insets: None,
        anchor: None,
    };
    render.canvas.save();
    let area = match own_box {
        Some(found) => {
            let (area, to_slide) = found.frame(placed);
            render.canvas.transform(to_slide);
            area
        }
        None => {
            render.canvas.transform(placed.text_transform());
            area
        }
    };
    text::draw(render, &body, area);
    render.canvas.restore();
}

/// Fades what is drawn until the canvas is restored toward the edges of the
/// shape.
fn soften(scene: &Scene<'_>, render: &mut Render<'_>, outline: &geometry::Outline, radius: f32) {
    let parts: Vec<&Path> = outline
        .parts
        .iter()
        .filter(|part| part.fill.is_some())
        .map(|part| &part.path)
        .collect();
    let mut made = scene.shadows.borrow_mut();
    shadow::soften(render.canvas, render.pdf, &mut made, &parts, radius);
}

/// How far the rounded edge of a solid reaches into its front, in points.
/// Six is what a bevel has that states no size.
fn bevel_width(solid: Node<'_>) -> Option<f32> {
    let bevel = child(solid, "bevelT")?;
    let size = |name| number(bevel, name).map_or(6.0, |size| size / EMU);
    let width = size("w").min(size("h") * 2.0);
    (width.is_finite() && width > 0.1).then_some(width)
}

/// A rounded edge as it looks with light from the upper left: bright on that
/// side, dark on the other, fading inwards.
fn draw_bevel(canvas: &mut Canvas, path: &Path, area: Rect, width: f32) {
    const STEPS: [f32; 3] = [1.0, 0.6, 0.25];
    let width = width.min(area.width.min(area.height) / 4.0);
    // Much more than the shape, to be all that is outside its moved copy.
    let around = Path::rect(Rect {
        x: area.x - area.width - 100.0,
        y: area.y - area.height - 100.0,
        width: area.width * 3.0 + 200.0,
        height: area.height * 3.0 + 200.0,
    });
    canvas.save();
    canvas.clip(path);
    for (color, side) in [(Color::WHITE, 1.0), (Color::BLACK, -1.0)] {
        let paint = Paint::Solid(Color {
            alpha: if side > 0.0 { 0.16 } else { 0.11 },
            ..color
        });
        for step in STEPS {
            let by = width * step * side * std::f32::consts::FRAC_1_SQRT_2;
            let mut rim = around.clone();
            rim.0.extend(path.moved(by, by).0);
            canvas.fill(&rim, &paint, true);
        }
    }
    canvas.restore();
}

/// A camera that only spins the picture plane (`rev` with no latitude or
/// longitude) turns the shape about its centre. Real 3-D views are not drawn.
fn camera_turn(properties: &[Node<'_>]) -> f32 {
    let rotation = properties
        .iter()
        .find_map(|properties| child(*properties, "scene3d"))
        .and_then(|scene| child(scene, "camera"))
        .and_then(|camera| child(camera, "rot"));
    let Some(rotation) = rotation else {
        return 0.0;
    };
    let flat = |name: &str| number(rotation, name).is_none_or(|value| value == 0.0);
    if !(flat("lat") && flat("lon")) {
        return 0.0;
    }
    number(rotation, "rev")
        .filter(|value| value.is_finite())
        .map_or(0.0, |value| value / 60_000.0)
}

fn draw_picture<'a>(
    scene: &Scene<'a>,
    render: &mut Render<'_>,
    context: &Context<'a>,
    node: Node<'a>,
) {
    let inherited = inherit(scene, context.role, node);
    let chain = inherited.chain(node);
    let properties: Vec<Node<'a>> = chain
        .iter()
        .filter_map(|node| child(*node, "spPr"))
        .collect();
    let Some(mut xfrm) = properties
        .iter()
        .find_map(|properties| child(*properties, "xfrm").and_then(Xfrm::read))
    else {
        return;
    };
    xfrm.rotation += camera_turn(&properties);
    let placed = context.frame.place(&xfrm);
    let palette = render.palette.clone();
    let geometry_node = properties
        .iter()
        .copied()
        .find(|node| child(*node, "prstGeom").is_some() || child(*node, "custGeom").is_some());
    let outline = geometry::outline(geometry_node, placed.width, placed.height);
    let line = shape_line(scene, &palette, &properties, None, placed);
    let effects = properties
        .iter()
        .find_map(|properties| child(*properties, "effectLst"));
    let shadow = effects.and_then(|effects| paint::shadow(&palette, effects, None));
    let Some(blip_fill) = child(node, "blipFill") else {
        return;
    };

    render.canvas.save();
    render.canvas.transform(placed.transform());
    if let (Some(shadow), Some(part)) = (&shadow, outline.parts.first()) {
        let mut made = scene.shadows.borrow_mut();
        shadow::draw(
            render.canvas,
            render.pdf,
            &mut made,
            &[&part.path],
            None,
            shadow,
        );
    }
    if let Some(radius) = effects.and_then(paint::soft_edge) {
        soften(scene, render, &outline, radius);
    }
    if let Some(part) = outline.parts.first() {
        // The shape's own fill lies behind the picture and shows through its
        // transparent parts.
        let behind = properties
            .first()
            .and_then(|properties| paint::fill_element(*properties))
            .map(|element| {
                paint::resolve_fill(&palette, element, None, placed.width, placed.height)
            });
        if let Some(Fill::Paint(paint)) = behind {
            render.canvas.fill(&part.path, &paint, false);
        }
        draw_blip(render, blip_fill, placed.local(), Some(&part.path), None);
    }
    if let Some(line) = &line {
        for part in outline.parts.iter().filter(|part| part.stroked) {
            render.canvas.stroke(&part.path, &line.stroke);
        }
    }
    render.canvas.restore();
    add_link(render, node, placed.bounds());
}

/// Draws a picture fill into `area` (the box's own coordinates), cropped,
/// stretched or tiled as the fill says, and cut to `clip`.
/// The parts a `a:blip` names: its own picture, then the SVG in its
/// extension list.
fn blip_parts(render: &Render<'_>, blip: Node<'_>) -> Vec<String> {
    let embedded = attr_ns(blip, "embed");
    let vector = blip
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "svgBlip")
        .and_then(|node| attr_ns(node, "embed"));
    [embedded, vector]
        .into_iter()
        .flatten()
        .filter_map(|id| render.relations.part(id))
        .map(str::to_string)
        .collect()
}

/// Paints `area` with a fill given as its own XML document, for letters.
pub fn paint_area(render: &mut Render<'_>, fill: &str, area: Rect) {
    let Some(document) = package::parse(fill) else {
        return;
    };
    let Some(element) = paint::fill_element(document.root_element()) else {
        return;
    };
    let palette = Arc::clone(&render.palette);
    let own = Rect {
        x: 0.0,
        y: 0.0,
        ..area
    };
    render.canvas.save();
    render.canvas.transform(Affine::translate(area.x, area.y));
    match paint::resolve_fill(&palette, element, None, area.width, area.height) {
        Fill::Paint(paint) => render.canvas.fill(&Path::rect(own), &paint, false),
        Fill::Blip(blip) => draw_blip(render, blip, own, None, None),
        _ => {}
    }
    render.canvas.restore();
}

fn draw_blip(
    render: &mut Render<'_>,
    fill: Node<'_>,
    area: Rect,
    clip: Option<&Path>,
    placeholder: Option<Color>,
) {
    let Some(blip) = child(fill, "blip") else {
        return;
    };
    // The ordinary picture first; a vector one that PowerPoint adds beside
    // it, or alone, when that cannot be drawn.
    let mut found = None;
    let effects = Effects::from_blip(blip, &|node| render.palette.color(node, placeholder));
    for part in blip_parts(render, blip) {
        let Some(bytes) = render.package.bytes(&part) else {
            continue;
        };
        let tiled = child(fill, "tile").is_some();
        if let Some(picture) = recolored(render, &effects, &part, &bytes, tiled) {
            found = Some((picture, part, bytes));
            break;
        }
    }
    let Some((picture, part, bytes)) = found else {
        return;
    };
    let opacity = child(blip, "alphaModFix")
        .and_then(|node| number(node, "amt"))
        .map_or(1.0, |amount| (amount / 100_000.0).clamp(0.0, 1.0));
    let share = |node: Option<Node<'_>>, name: &str| {
        node.and_then(|node| number(node, name)).unwrap_or(0.0) / 100_000.0
    };
    render.canvas.save();
    if let Some(clip) = clip {
        render.canvas.clip(clip);
    }
    if let Some(tile) = child(fill, "tile") {
        let source = (part.as_str(), &bytes[..], &effects);
        tile::draw(render, Tiling::read(tile), picture, source, area, opacity);
    } else {
        let inset = child(fill, "stretch").and_then(|stretch| child(stretch, "fillRect"));
        let dest = Rect {
            x: area.x + area.width * share(inset, "l"),
            y: area.y + area.height * share(inset, "t"),
            width: area.width * (1.0 - share(inset, "l") - share(inset, "r")),
            height: area.height * (1.0 - share(inset, "t") - share(inset, "b")),
        };
        let crop = child(fill, "srcRect");
        let (left, top) = (share(crop, "l"), share(crop, "t"));
        let kept_x = (1.0 - left - share(crop, "r")).max(0.001);
        let kept_y = (1.0 - top - share(crop, "b")).max(0.001);
        let full = Rect {
            x: dest.x - left * dest.width / kept_x,
            y: dest.y - top * dest.height / kept_y,
            width: dest.width / kept_x,
            height: dest.height / kept_y,
        };
        let size = (full.width.abs(), full.height.abs());
        let picture = smoothed(render, picture, &effects, &part, &bytes, size);
        render.canvas.picture(picture, full, opacity);
    }
    render.canvas.restore();
}

/// The slide's background inside a shape: the fill is laid out on the slide,
/// so pictures and gradients line up with what is behind the shape.
fn draw_background_in(scene: &Scene<'_>, render: &mut Render<'_>, shape: &Path, to_slide: Affine) {
    let Some((bg, relations)) = &scene.background else {
        return;
    };
    let Some(back) = invert(to_slide) else {
        return;
    };
    render.canvas.save();
    render.canvas.clip(shape);
    render.canvas.transform(back);
    let saved = std::mem::replace(&mut render.relations, relations.clone());
    draw_background(scene, render, *bg);
    render.relations = saved;
    render.canvas.restore();
}

fn invert(transform: Affine) -> Option<Affine> {
    let [a, b, c, d, e, f] = transform.0;
    let determinant = a * d - b * c;
    if !determinant.is_finite() || determinant.abs() < 1e-9 {
        return None;
    }
    let (ia, ib, ic, id) = (
        d / determinant,
        -b / determinant,
        -c / determinant,
        a / determinant,
    );
    Some(Affine([
        ia,
        ib,
        ic,
        id,
        -(e * ia + f * ic),
        -(e * ib + f * id),
    ]))
}

fn draw_background<'a>(scene: &Scene<'a>, render: &mut Render<'_>, bg: Node<'a>) {
    let palette = render.palette.clone();
    let (width, height) = scene.size;
    let area = Rect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    let mut themed = false;
    let mut colored = None;
    let fill = if let Some(properties) = child(bg, "bgPr") {
        paint::fill_element(properties).map_or(Fill::None, |element| {
            paint::resolve_fill(&palette, element, None, width, height)
        })
    } else if let Some(reference) = child(bg, "bgRef") {
        themed = true;
        match StyleRef::of(&palette, reference)
            .and_then(|reference| Some((reference.fill(&scene.theme)?, reference.color)))
        {
            Some((element, color)) => {
                colored = color;
                paint::resolve_fill(&palette, element, color, width, height)
            }
            None => Fill::None,
        }
    } else {
        Fill::None
    };
    match fill {
        Fill::Paint(paint) => render.canvas.fill(&Path::rect(area), &paint, false),
        Fill::Blip(blip) => {
            // A picture in the theme's background styles is named by the
            // theme part's own relationships.
            let saved = themed
                .then(|| scene.theme_relations.clone())
                .flatten()
                .map(|relations| std::mem::replace(&mut render.relations, relations));
            draw_blip(render, blip, area, None, colored);
            if let Some(saved) = saved {
                render.relations = saved;
            }
        }
        _ => {}
    }
}

/// Records where a shape with a hyperlink is, and where the link goes.
fn add_link(render: &mut Render<'_>, node: Node<'_>, area: Rect) {
    let Some(click) = properties_of(node)
        .and_then(|properties| child(properties, "cNvPr"))
        .and_then(|node| child(node, "hlinkClick"))
    else {
        return;
    };
    if let Some(target) = link_target(render, click) {
        render.links.push(Link { area, target });
    }
}

fn link_target(render: &Render<'_>, click: Node<'_>) -> Option<Target> {
    let action = click.attribute("action").unwrap_or_default();
    if let Some(jump) = action.strip_prefix("ppaction://hlinkshowjump?jump=") {
        let count = render.slides.len();
        let here = render.number.saturating_sub(1);
        return match jump {
            "nextslide" => (here + 1 < count).then_some(Target::Slide(here + 1)),
            "previousslide" => here.checked_sub(1).map(Target::Slide),
            "firstslide" => Some(Target::Slide(0)),
            "lastslide" => count.checked_sub(1).map(Target::Slide),
            _ => None,
        };
    }
    let id = attr_ns(click, "id").filter(|id| !id.is_empty())?;
    match render.relations.get(id)? {
        crate::package::Related::External(address) => Some(Target::Address(address.clone())),
        crate::package::Related::Part(part) => render
            .slides
            .get(&part.to_lowercase())
            .map(|&index| Target::Slide(index)),
    }
}

fn draw_frame<'a>(
    scene: &Scene<'a>,
    render: &mut Render<'_>,
    context: &Context<'a>,
    node: Node<'a>,
) {
    let Some(xfrm) = child(node, "xfrm").and_then(Xfrm::read) else {
        return;
    };
    let placed = context.frame.place(&xfrm);
    add_link(render, node, placed.bounds());
    let Some(data) = node
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "graphicData")
    else {
        return;
    };
    let find = |name: &str| {
        data.descendants()
            .find(|node| node.is_element() && node.tag_name().name() == name)
    };
    if let Some(table) = find("tbl") {
        render.canvas.save();
        render.canvas.transform(placed.transform());
        table::draw(
            render,
            table,
            placed.local(),
            scene.default_text,
            &scene.theme,
        );
        render.canvas.restore();
    } else if let Some(chart_node) = find("chart") {
        let Some(part) = attr_ns(chart_node, "id").and_then(|id| render.relations.part(id)) else {
            return;
        };
        let part = part.to_string();
        render.canvas.save();
        render.canvas.transform(placed.transform());
        chart::draw(render, &part, placed.local());
        render.canvas.restore();
    } else if let Some(ids) = find("relIds") {
        draw_diagram(scene, render, context, ids, &xfrm);
    } else if let Some(picture) = find("pic") {
        draw_picture(scene, render, context, picture);
    } else if let Some(old) = find("legacyDrawing") {
        if let Some(spid) = old.attribute("spid") {
            super::legacy::draw(render, spid, placed.bounds());
        }
    } else if let Some(object) = find("oleObj") {
        // An old-style object keeps its preview in the slide's VML.
        let Some((part, _)) = object
            .attribute("spid")
            .and_then(|spid| vml_picture(render, spid))
        else {
            return;
        };
        let Some(bytes) = render.package.bytes(&part) else {
            return;
        };
        let Some(picture) = render.pdf.picture(&part, &bytes) else {
            return;
        };
        render.canvas.save();
        render.canvas.transform(placed.transform());
        render.canvas.picture(picture, placed.local(), 1.0);
        render.canvas.restore();
    }
}

/// A control as PowerPoint 2007 saved it: only the slide's legacy drawing
/// says where it is and what it looked like.
fn draw_vml_control(render: &mut Render<'_>, control: Node<'_>) {
    let found = control.attribute("spid").and_then(|spid| {
        let spid = if spid.starts_with('_') {
            spid.to_string()
        } else {
            format!("_x0000_s{spid}")
        };
        let (part, area) = vml_picture(render, &spid)?;
        let bytes = render.package.bytes(&part)?;
        Some((render.pdf.picture(&part, &bytes)?, area?))
    });
    if let Some((picture, area)) = found {
        render.canvas.picture(picture, area, 1.0);
    }
}

/// The picture part that the VML shape `spid` shows, found through the
/// slide's legacy drawing, and where on the slide it is if that is stated.
/// The VML is searched as text, since it is often not well formed XML.
fn vml_picture(render: &Render<'_>, spid: &str) -> Option<(String, Option<Rect>)> {
    let drawing = render
        .relations
        .of_kind("vmlDrawing")
        .or_else(|| render.relations.of_kind("legacyDrawing"))?
        .to_string();
    let text = render.package.text(&drawing)?;
    let shape = vml_shape(&text, spid)?;
    let relation = vml_relation(shape)?;
    let relations = render.package.relations(&drawing);
    Some((relations.part(&relation)?.to_string(), vml_area(shape)))
}

/// The text of the VML shape whose `id` or `o:spid` is `spid`.
fn vml_shape<'t>(text: &'t str, spid: &str) -> Option<&'t str> {
    let start = ["id=\"", "id='"]
        .iter()
        .find_map(|quote| text.find(&format!("{quote}{spid}{}", &quote[3..])))?;
    let rest = &text[start..];
    // The shape ends at the next shape or the end of the drawing.
    let end = rest[1..].find("<v:shape ").map_or(rest.len(), |at| at + 1);
    Some(&rest[..end])
}

/// The box in the `style` of a VML shape, whose lengths are in points.
fn vml_area(shape: &str) -> Option<Rect> {
    let at = shape.find("style=")? + "style=".len();
    let quote = shape[at..].chars().next()?;
    let style = shape[at + quote.len_utf8()..].split(quote).next()?;
    let length = |name: &str| {
        style.split(';').find_map(|entry| {
            let (key, value) = entry.split_once(':')?;
            if key.trim() != name {
                return None;
            }
            let value = value.trim();
            let (number, unit) = match value.strip_suffix("pt") {
                Some(number) => (number, 1.0),
                None => (value.strip_suffix("in")?, 72.0),
            };
            let points = number.trim().parse::<f32>().ok()? * unit;
            points.is_finite().then_some(points)
        })
    };
    Some(Rect {
        x: length("left")?,
        y: length("top")?,
        width: length("width")?,
        height: length("height")?,
    })
}

/// The `o:relid` of a VML shape.
fn vml_relation(shape: &str) -> Option<String> {
    let at = shape.find("relid=")? + "relid=".len();
    let quote = shape[at..]
        .chars()
        .next()
        .filter(|c| *c == '"' || *c == '\'')?;
    let tail = &shape[at + 1..];
    Some(tail[..tail.find(quote)?].to_string())
}

/// A diagram is drawn from the shapes saved beside its data; when there are
/// none, from its layout definition.
fn draw_diagram<'a>(
    scene: &Scene<'a>,
    render: &mut Render<'_>,
    context: &Context<'a>,
    ids: Node<'_>,
    xfrm: &Xfrm,
) {
    let from_data = attr_ns(ids, "dm")
        .and_then(|id| render.relations.part(id))
        .and_then(|part| render.package.text(part))
        .and_then(|text| {
            let document = package::parse(&text)?;
            let extension = document
                .descendants()
                .find(|node| node.is_element() && node.tag_name().name() == "dataModelExt")?;
            let id = extension.attribute("relId")?;
            render.relations.part(id).map(str::to_string)
        });
    let part = from_data.or_else(|| {
        render
            .relations
            .of_kind("diagramDrawing")
            .map(str::to_string)
    });
    let saved_text = part.as_deref().and_then(|part| render.package.text(part));
    let saved = saved_text.as_deref().and_then(package::parse);
    let saved_tree = saved.as_ref().and_then(|document| {
        let tree = document
            .descendants()
            .find(|node| node.is_element() && node.tag_name().name() == "spTree")?;
        tree.children()
            .any(|node| node.is_element() && node.tag_name().name() == "sp")
            .then_some(tree)
    });
    let origin = Affine::translate(xfrm.x, xfrm.y).then(context.frame.affine);
    let inner = Context {
        frame: Frame {
            affine: origin,
            ..context.frame
        },
        group_fill: None,
        role: Role::Slide,
    };
    if let (Some(tree), Some(part)) = (saved_tree, part.as_deref()) {
        #[cfg(test)]
        crate::smartart::compare::record(saved_text.as_deref().unwrap_or_default(), || {
            let made = laid_out_diagram(render, ids, xfrm)?.0;
            let part = render.relations.part(attr_ns(ids, "lo")?)?;
            let layout = render.package.text(part)?;
            let document = package::parse(&layout)?;
            let id = document.root_element().attribute("uniqueId")?;
            Some(format!("{made}<!--layout {}-->", id.rsplit('/').next()?))
        });
        draw_diagram_background(scene, render, &inner, ids, xfrm);
        let labels = diagram_text_colors(render, ids);
        let before = std::mem::replace(&mut render.relations, render.package.relations(part));
        let outer = scene.labels.replace(Some(labels));
        draw_children(scene, render, &inner, tree);
        scene.labels.replace(outer);
        render.relations = before;
        return;
    }
    let Some((generated, data_part)) = laid_out_diagram(render, ids, xfrm) else {
        return;
    };
    let Some(document) = package::parse(&generated) else {
        return;
    };
    let Some(tree) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "spTree")
    else {
        return;
    };
    let before = std::mem::replace(&mut render.relations, render.package.relations(&data_part));
    let outer = scene.labels.replace(Some(HashMap::new()));
    draw_children(scene, render, &inner, tree);
    scene.labels.replace(outer);
    render.relations = before;
}

/// The fill a diagram has as a whole, which its saved drawing leaves out.
fn draw_diagram_background(
    scene: &Scene<'_>,
    render: &mut Render<'_>,
    inner: &Context<'_>,
    ids: Node<'_>,
    xfrm: &Xfrm,
) {
    let part = attr_ns(ids, "dm").and_then(|id| render.relations.part(id));
    let Some(part) = part.map(str::to_string) else {
        return;
    };
    let data = render.package.text(&part);
    let made = data.and_then(|data| crate::smartart::background(&data, xfrm.w, xfrm.h));
    let Some(document) = made.as_deref().and_then(package::parse) else {
        return;
    };
    let mut nodes = document.descendants();
    let Some(tree) = nodes.find(|n| n.tag_name().name() == "spTree") else {
        return;
    };
    let before = std::mem::replace(&mut render.relations, render.package.relations(&part));
    draw_children(scene, render, inner, tree);
    render.relations = before;
}

/// Sets text out for the layout code of the diagram, with the real fonts.
struct DiagramText<'r, 'd> {
    render: &'r Render<'d>,
}

impl crate::smartart::Measure for DiagramText<'_, '_> {
    fn pieces(&self, xml: &str, size: f32) -> Vec<Vec<Vec<text::WrapPiece>>> {
        let declared = xml.replacen(
            "<a:txBody>",
            r#"<a:txBody xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
            1,
        );
        let Some(document) = package::parse(&declared) else {
            return Vec::new();
        };
        let body = text::Body {
            node: document.root_element(),
            properties: Vec::new(),
            lists: Vec::new(),
            color: None,
            typeface: Some("+mn-lt".to_string()),
            bold: None,
            italic: None,
            size,
            insets: None,
            anchor: None,
        };
        text::pieces(self.render, &body)
    }
}

/// The drawing for a diagram laid out from its definition, and the part its
/// links resolve against.
fn laid_out_diagram(render: &Render<'_>, ids: Node<'_>, xfrm: &Xfrm) -> Option<(String, String)> {
    let part_of = |name: &str| {
        render
            .relations
            .part(attr_ns(ids, name)?)
            .map(str::to_string)
    };
    let data_part = part_of("dm")?;
    let load = |name: &str| part_of(name).and_then(|part| render.package.text(&part));
    let data = render.package.text(&data_part)?;
    let layout = load("lo")?;
    let (colors, quick) = (load("cs"), load("qs"));
    let palette = render.palette.clone();
    let resolve = move |node: Node<'_>| palette.color(node, None);
    let measure = DiagramText { render };
    let input = crate::smartart::Input {
        data: &data,
        layout: &layout,
        colors: colors.as_deref(),
        quick: quick.as_deref(),
        width: xfrm.w,
        height: xfrm.h,
        resolve: &resolve,
        measure: &measure,
    };
    Some((crate::smartart::drawing(&input)?, data_part))
}

/// The text color of each diagram shape, by the shape's model id. The
/// drawing part states a font color from the style that is often the fill's
/// own color; the one that was meant is the style label's `txFillClrLst` in
/// the colors part, reached through the data model's point for the shape.
fn diagram_text_colors(render: &Render<'_>, ids: Node<'_>) -> HashMap<String, Color> {
    let load = |name: &str| {
        let part = render.relations.part(attr_ns(ids, name)?)?;
        render.package.text(part)
    };
    let (Some(data), Some(colors)) = (load("dm"), load("cs")) else {
        return HashMap::new();
    };
    let (Some(data), Some(colors)) = (package::parse(&data), package::parse(&colors)) else {
        return HashMap::new();
    };
    label_colors(&render.palette, &data, &colors)
}

fn label_colors(
    palette: &Palette,
    data: &roxmltree::Document<'_>,
    colors: &roxmltree::Document<'_>,
) -> HashMap<String, Color> {
    let named = |document: &'_ roxmltree::Document<'_>, name: &str| {
        document
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().name() == name)
            .count()
    };
    if named(data, "pt") > MAX_SHAPES || named(colors, "styleLbl") > 1000 {
        return HashMap::new();
    }
    let by_label: HashMap<&str, Color> = colors
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "styleLbl")
        .filter_map(|label| {
            let list = child(label, "txFillClrLst")?;
            Some((label.attribute("name")?, palette.color(list, None)?))
        })
        .collect();
    data.descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "pt")
        .filter_map(|point| {
            let label = child(point, "prSet")?.attribute("presStyleLbl")?;
            Some((
                point.attribute("modelId")?.to_string(),
                *by_label.get(label)?,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vml_shape_gives_its_picture_relation() {
        let vml = "<xml><v:shape id=\"_x0000_s1\" type=\"#t\"><v:imagedata o:relid=\"rId9\"/></v:shape>\n<v:shape id='_x0000_s12' style='a'>\n <v:imagedata o:relid='rId2' o:title=''/></v:shape></xml>";
        let relation = |spid| vml_relation(vml_shape(vml, spid)?);
        assert_eq!(relation("_x0000_s1").as_deref(), Some("rId9"));
        assert_eq!(relation("_x0000_s12").as_deref(), Some("rId2"));
        assert_eq!(relation("_x0000_s2"), None);
    }

    #[test]
    fn a_vml_control_is_found_by_its_other_id_and_placed() {
        let vml = "<v:shape id=\"Flash1\" o:spid=\"_x0000_s53\"\n style='position:absolute;left:9pt;top:1in;width:20.5pt;\nheight:6pt'><v:imagedata o:relid=\"rId1\"/></v:shape>";
        let shape = vml_shape(vml, "_x0000_s53").unwrap();
        let area = vml_area(shape).unwrap();
        assert_eq!(
            (area.x, area.y, area.width, area.height),
            (9.0, 72.0, 20.5, 6.0)
        );
        assert_eq!(vml_area("<v:shape style='left:9em;top:1pt'>"), None);
    }

    fn parsed(xml: &str) -> roxmltree::Document<'_> {
        roxmltree::Document::parse(xml).unwrap()
    }

    #[test]
    fn inverting_undoes_a_transform() {
        let transform = Affine::scale(2.0, 3.0)
            .then(Affine::rotate(30.0))
            .then(Affine::translate(5.0, -7.0));
        let back = invert(transform).unwrap();
        let point = back.apply(transform.apply(Point { x: 4.0, y: 9.0 }));
        assert!((point.x - 4.0).abs() < 1e-3 && (point.y - 9.0).abs() < 1e-3);
        assert!(invert(Affine::scale(0.0, 1.0)).is_none());
    }

    #[test]
    fn a_text_box_turn_adds_to_the_shapes() {
        // A shape turned half way round, whose text box turns back.
        let xml = r#"<s xmlns:a="a"><a:xfrm rot="10800000"><a:off x="0" y="0"/><a:ext cx="254000" cy="254000"/></a:xfrm><txXfrm rot="-10800000"><a:off x="0" y="0"/><a:ext cx="254000" cy="127000"/></txXfrm></s>"#;
        let document = parsed(xml);
        let shape = Xfrm::read(child(document.root_element(), "xfrm").unwrap()).unwrap();
        let placed = Frame::ROOT.place(&shape);
        let text = text_box(document.root_element(), &shape, &placed).unwrap();
        // The box sits in the top half of the diagram's space, whatever the
        // shape's turn does to its own parts.
        assert!((text.dy + 5.0).abs() < 1e-3 && text.dx.abs() < 1e-3);
        let (area, to_slide) = text.frame(&placed);
        assert_eq!((area.width, area.height), (20.0, 10.0));
        let middle = to_slide.apply(Point { x: 10.0, y: 5.0 });
        assert!((middle.x - 10.0).abs() < 1e-3 && (middle.y - 5.0).abs() < 1e-3);
        // The right-hand end of a line of text still points right.
        let along = to_slide.apply(Point { x: 11.0, y: 5.0 });
        assert!((along.x - middle.x - 1.0).abs() < 1e-3 && (along.y - middle.y).abs() < 1e-3);
    }

    const DATA: &str = r#"<d xmlns:dgm="d"><dgm:pt modelId="A"><dgm:prSet presStyleLbl="node1"/></dgm:pt><dgm:pt modelId="B"><dgm:prSet presStyleLbl="other"/></dgm:pt></d>"#;
    const COLORS: &str = r#"<c xmlns:dgm="d" xmlns:a="a"><dgm:styleLbl name="node1"><dgm:txFillClrLst meth="repeat"><a:srgbClr val="102030"/></dgm:txFillClrLst></dgm:styleLbl></c>"#;

    #[test]
    fn diagram_text_takes_the_colors_part_style_label() {
        let (data, colors) = (parsed(DATA), parsed(COLORS));
        let found = label_colors(&Palette::default(), &data, &colors);
        let color = found["A"];
        assert!(
            (color.red - 16.0 / 255.0).abs() < 0.01 && (color.blue - 48.0 / 255.0).abs() < 0.01
        );
        assert!(!found.contains_key("B"));
    }

    #[test]
    fn text_matching_its_fill_falls_back_to_the_dark_color() {
        let xml = r#"<s xmlns:a="a" modelId="Z"><style><a:fontRef idx="minor"><a:srgbClr val="FFFFFF"/></a:fontRef></style></s>"#;
        let document = parsed(xml);
        let node = document.root_element();
        let style = child(node, "style");
        let white = Paint::Solid(Color::WHITE);
        let none = HashMap::new();
        let palette = Palette::default();
        let dark =
            diagram_text_color(Some(&none), &palette, node, style, &Fill::Paint(white)).unwrap();
        assert!(dark.red < 0.5);
        // Outside a diagram the style's own color stands.
        let kept = diagram_text_color(
            None,
            &palette,
            node,
            style,
            &Fill::Paint(Paint::Solid(Color::WHITE)),
        )
        .unwrap();
        assert!(kept.red > 0.99);
    }
}
