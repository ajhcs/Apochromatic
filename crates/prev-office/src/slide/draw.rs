//! Walks a slide, its layout and its master and draws what they hold.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use super::paint::{self, Fill, LineBuilder, StyleRef};
use super::{Fonts, Link, Render, Target};
use crate::color::{Palette, Theme};
use crate::geometry;
use crate::package::{self, Node, Package, attr_ns, child, number};
use crate::pdf::{Canvas, Pdf};
use crate::types::{Affine, Color, EMU, Paint, Path, Point, Rect};
use crate::{chart, table, text};

const MAX_GROUP_DEPTH: u32 = 32;
const MAX_SHAPES: usize = 20_000;
const MAX_TILES: usize = 2_500;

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

    let master_root = master_doc.as_ref().map(|document| document.root_element());
    let layout_root = layout_doc.as_ref().map(|document| document.root_element());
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
    };

    let slide_root = slide_doc.root_element();
    let show = |root: Node<'_>| root.attribute("showMasterSp") != Some("0");
    let slide_shows = show(slide_root);
    let layout_shows = layout_root.is_none_or(show);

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
    if let Some((bg, relations)) = background {
        render.relations = relations;
        draw_background(&scene, &mut render, bg);
    }

    let root = Context {
        frame: Frame::ROOT,
        group_fill: None,
        role: Role::Master,
    };
    if slide_shows && layout_shows {
        if let (Some(tree), Some(relations)) = (tree_of(master_root), master_relations) {
            render.relations = relations;
            draw_children(&scene, &mut render, &root, tree);
        }
    }
    if slide_shows {
        if let (Some(tree), Some(relations)) = (tree_of(layout_root), layout_relations) {
            render.relations = relations;
            let layout = Context {
                role: Role::Layout,
                ..root
            };
            draw_children(&scene, &mut render, &layout, tree);
        }
    }
    if let Some(tree) = tree_of(Some(slide_root)) {
        render.relations = slide_relations;
        let on_slide = Context {
            role: Role::Slide,
            ..root
        };
        draw_children(&scene, &mut render, &on_slide, tree);
    }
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
/// preferred, since it uses only what every reader knows.
fn shapes<'a>(tree: Node<'a>) -> Vec<Node<'a>> {
    let mut found = Vec::new();
    collect_shapes(tree, &mut found, 0);
    found
}

fn collect_shapes<'a>(tree: Node<'a>, found: &mut Vec<Node<'a>>, depth: u32) {
    for node in tree.children().filter(|node| node.is_element()) {
        if node.tag_name().name() == "AlternateContent" {
            if depth < 4 {
                let branch = child(node, "Fallback").or_else(|| child(node, "Choice"));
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
            "sp" | "cxnSp" => draw_shape(scene, render, context, node),
            "pic" => draw_picture(scene, render, context, node),
            "grpSp" => draw_group(scene, render, context, node),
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
    let none = Inherit {
        class: None,
        layout: None,
        master: None,
    };
    if role != Role::Slide {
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
    let Some(xfrm) = properties
        .iter()
        .find_map(|properties| child(*properties, "xfrm").and_then(Xfrm::read))
    else {
        return;
    };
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

    let fill = shape_fill(scene, &palette, &properties, style, context, placed);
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

    render.canvas.save();
    render.canvas.transform(placed.transform());
    let painted = !matches!(fill, Fill::None);
    if let (Some(shadow), true) = (&shadow, painted) {
        let paths: Vec<&Path> = outline
            .parts
            .iter()
            .filter(|part| part.fill.is_some())
            .map(|part| &part.path)
            .collect();
        paint::draw_shadow(render.canvas, &paths, shadow);
    }
    for part in &outline.parts {
        match (&fill, part.fill) {
            (Fill::Paint(paint), Some(shift)) => {
                render
                    .canvas
                    .fill(&part.path, &paint::shade(paint, shift), false);
            }
            (Fill::Blip(blip), Some(_)) => {
                draw_blip(render, *blip, placed.local(), Some(&part.path));
            }
            _ => {}
        }
        if let (Some(line), true) = (&line, part.stroked) {
            let path = trimmed_if_open(&part.path, line);
            render.canvas.stroke(&path, &line.stroke);
            if is_open(&part.path) {
                paint::draw_ends(render.canvas, &part.path, line);
            }
        }
    }
    render.canvas.restore();

    add_link(render, node, placed.bounds());
    draw_text(
        scene,
        render,
        &inherited,
        node,
        style,
        &placed,
        outline.text,
        text_rect_override(node, &xfrm),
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

/// A diagram's text box, which `dsp:txXfrm` places apart from the shape.
fn text_rect_override(node: Node<'_>, shape: &Xfrm) -> Option<Rect> {
    let xfrm = Xfrm::read(child(node, "txXfrm")?)?;
    Some(Rect {
        x: xfrm.x - shape.x,
        y: xfrm.y - shape.y,
        width: xfrm.w,
        height: xfrm.h,
    })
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
    let own = properties
        .iter()
        .find_map(|node| paint::fill_element(*node));
    let fill = match own {
        Some(element) => paint::resolve_fill(palette, element, None, w, h),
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
    for properties in properties.iter().rev() {
        if let Some(line) = child(*properties, "ln") {
            builder.apply(line, None, area);
        }
    }
    builder.build()
}

#[allow(clippy::too_many_arguments)]
fn draw_text<'a>(
    scene: &Scene<'a>,
    render: &mut Render<'_>,
    inherited: &Inherit<'_, 'a>,
    node: Node<'a>,
    style: Option<Node<'a>>,
    placed: &Placed,
    area: Rect,
    area_override: Option<Rect>,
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
    let palette = render.palette.clone();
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
    let style_name = match inherited.class {
        Some("title") => "titleStyle",
        Some("body") => "bodyStyle",
        _ => "otherStyle",
    };
    lists.extend(
        scene
            .text_styles
            .and_then(|styles| child(styles, style_name)),
    );
    lists.extend(body_of(inherited.master, "lstStyle"));
    lists.extend(body_of(inherited.layout, "lstStyle"));
    let font = style.and_then(|style| child(style, "fontRef"));
    let body = text::Body {
        node: text_body,
        properties,
        lists,
        color: font.and_then(|font| palette.color(font, None)),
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
    render.canvas.transform(placed.text_transform());
    text::draw(render, &body, area_override.unwrap_or(area));
    render.canvas.restore();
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
    let Some(xfrm) = properties
        .iter()
        .find_map(|properties| child(*properties, "xfrm").and_then(Xfrm::read))
    else {
        return;
    };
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
        paint::draw_shadow(render.canvas, &[&part.path], shadow);
    }
    if let Some(part) = outline.parts.first() {
        draw_blip(render, blip_fill, placed.local(), Some(&part.path));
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
fn draw_blip(render: &mut Render<'_>, fill: Node<'_>, area: Rect, clip: Option<&Path>) {
    let Some(blip) = child(fill, "blip") else {
        return;
    };
    let Some(part) = attr_ns(blip, "embed").and_then(|id| render.relations.part(id)) else {
        return;
    };
    let part = part.to_string();
    let Some(bytes) = render.package.bytes(&part) else {
        return;
    };
    let Some(picture) = render.pdf.picture(&part, &bytes) else {
        return;
    };
    let opacity = child(blip, "alphaModFix")
        .and_then(|node| number(node, "amt"))
        .map_or(1.0, |amount| (amount / 100_000.0).clamp(0.0, 1.0));
    let share = |node: Option<Node<'_>>, name: &str| {
        node.and_then(|node| number(node, name)).unwrap_or(0.0) / 100_000.0
    };
    let canvas = &mut *render.canvas;
    canvas.save();
    if let Some(clip) = clip {
        canvas.clip(clip);
    }
    if let Some(tile) = child(fill, "tile") {
        let scale_x = number(tile, "sx").unwrap_or(100_000.0) / 100_000.0;
        let scale_y = number(tile, "sy").unwrap_or(100_000.0) / 100_000.0;
        let width = (picture.width as f32 * 0.75 * scale_x).max(1.0);
        let height = (picture.height as f32 * 0.75 * scale_y).max(1.0);
        let offset_x = number(tile, "tx").unwrap_or(0.0) / EMU;
        let offset_y = number(tile, "ty").unwrap_or(0.0) / EMU;
        let start_x = area.x + offset_x.rem_euclid(width) - width;
        let start_y = area.y + offset_y.rem_euclid(height) - height;
        let mut count = 0;
        let mut y = start_y;
        'rows: while y < area.y + area.height {
            let mut x = start_x;
            while x < area.x + area.width {
                count += 1;
                if count > MAX_TILES {
                    break 'rows;
                }
                canvas.picture(
                    picture,
                    Rect {
                        x,
                        y,
                        width,
                        height,
                    },
                    opacity,
                );
                x += width;
            }
            y += height;
        }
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
        canvas.picture(picture, full, opacity);
    }
    canvas.restore();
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
    let fill = if let Some(properties) = child(bg, "bgPr") {
        paint::fill_element(properties).map_or(Fill::None, |element| {
            paint::resolve_fill(&palette, element, None, width, height)
        })
    } else if let Some(reference) = child(bg, "bgRef") {
        match StyleRef::of(&palette, reference)
            .and_then(|reference| Some((reference.fill(&scene.theme)?, reference.color)))
        {
            Some((element, color)) => paint::resolve_fill(&palette, element, color, width, height),
            None => Fill::None,
        }
    } else {
        Fill::None
    };
    match fill {
        Fill::Paint(paint) => render.canvas.fill(&Path::rect(area), &paint, false),
        Fill::Blip(blip) => draw_blip(render, blip, area, None),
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
        table::draw(render, table, placed.local());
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
    }
}

/// A diagram is drawn from the shapes saved beside its data.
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
    let Some(part) = part else {
        return;
    };
    let Some(text) = render.package.text(&part) else {
        return;
    };
    let Some(document) = package::parse(&text) else {
        return;
    };
    let Some(tree) = document
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "spTree")
    else {
        return;
    };
    let origin = Affine::translate(xfrm.x, xfrm.y).then(context.frame.affine);
    let inner = Context {
        frame: Frame {
            affine: origin,
            ..context.frame
        },
        group_fill: None,
        role: Role::Slide,
    };
    let saved = std::mem::replace(&mut render.relations, render.package.relations(&part));
    draw_children(scene, render, &inner, tree);
    render.relations = saved;
}
