//! Charts, drawn from the values saved with them.
//!
//! A chart part carries a cache of every value it shows, so the embedded
//! workbook is never opened. The work runs in stages that know nothing of
//! each other's details: `model` reads the XML, `layout` turns the model into
//! a list of simple things to draw (with `cartesian`, `pie` and `radar` for
//! the plot itself), and only `draw` here touches the page.

mod cartesian;
mod format;
mod layout;
pub(crate) mod model;
mod pie;
mod radar;
mod scale;
mod series;
mod sheet;

use std::sync::Arc;

use crate::color::Palette;
use crate::package::Node;
use crate::slide::Render;
use crate::text;
use crate::types::{
    Affine, Cap, Color, Gradient, GradientKind, Join, Paint, Path, Point, Rect, Stroke,
};

use model::{Parsed, Theme};
use sheet::{Measure, Prim};

/// Draws the chart part named `part` in `area`.
pub fn draw(render: &mut Render<'_>, part: &str, area: Rect) {
    if !(area.width > 1.0 && area.height > 1.0 && area.width.is_finite() && area.height.is_finite())
    {
        return;
    }
    let Some(xml) = render.package.text(part) else {
        return;
    };
    let palette = chart_palette(render, part, &xml);
    let prims = match model::parse(&xml, &Deck(&palette, &render.palette)) {
        Some(Parsed::Chart(chart)) => {
            let measure = Fonts { render: &*render };
            layout::layout(&chart, area.width, area.height, &measure)
        }
        Some(Parsed::Other(title)) => {
            placeholder(title, area, &Fonts { render: &*render }, &palette)
        }
        None if xml.contains("chartSpace") => {
            let title = model::quick_title(&xml);
            placeholder(title, area, &Fonts { render: &*render }, &palette)
        }
        None => return,
    };
    if xml.contains("blipFill") {
        backdrop(render, part, &xml, area);
    }
    replay(render, &prims, area);
}

/// Draws a chart that another reader made.
pub fn draw_model(render: &mut Render<'_>, chart: &model::Chart, area: Rect) {
    if !(area.width > 1.0 && area.height > 1.0 && area.width.is_finite() && area.height.is_finite())
    {
        return;
    }
    let measure = Fonts { render: &*render };
    let prims = layout::layout(chart, area.width, area.height, &measure);
    replay(render, &prims, area);
}

/// A picture or texture behind the whole chart, stretched or tiled to the
/// chart's frame.
fn backdrop(render: &mut Render<'_>, part: &str, xml: &str, area: Rect) {
    let Some(document) = crate::package::parse(xml) else {
        return;
    };
    let root = document.root_element();
    let Some(fill) = crate::package::child(root, "spPr")
        .and_then(|properties| crate::package::child(properties, "blipFill"))
    else {
        return;
    };
    let relations = render.package.relations(part);
    let Some(name) = crate::package::child(fill, "blip")
        .and_then(|blip| crate::package::attr_ns(blip, "embed"))
        .and_then(|id| relations.part(id))
    else {
        return;
    };
    let Some(bytes) = render.package.bytes(name) else {
        return;
    };
    let Some(picture) = render.pdf.picture(name, &bytes) else {
        return;
    };
    let canvas = &mut *render.canvas;
    canvas.save();
    canvas.clip(&Path::rect(area));
    if let Some(tile) = crate::package::child(fill, "tile") {
        let scale =
            |name: &str| crate::package::number(tile, name).unwrap_or(100_000.0) / 100_000.0;
        let (across, down) = crate::image::density(&bytes).unwrap_or((96.0, 96.0));
        let width = (picture.width as f32 * 72.0 / across * scale("sx")).max(4.0);
        let height = (picture.height as f32 * 72.0 / down * scale("sy")).max(4.0);
        let columns = (area.width / width).ceil().min(50.0) as usize;
        let rows = (area.height / height).ceil().min(50.0) as usize;
        for row in 0..rows {
            for column in 0..columns {
                let cell = Rect {
                    x: area.x + column as f32 * width,
                    y: area.y + row as f32 * height,
                    width,
                    height,
                };
                canvas.picture(picture, cell, 1.0);
            }
        }
    } else {
        canvas.picture(picture, area, 1.0);
    }
    canvas.restore();
}

/// The colours a chart uses: the slide's, unless the chart brings a theme of
/// its own (`themeOverride`) or its own colour map (`clrMapOvr`).
fn chart_palette(render: &Render<'_>, part: &str, xml: &str) -> Arc<Palette> {
    let relations = render.package.relations(part);
    let theme = relations
        .of_kind("themeOverride")
        .and_then(|name| render.package.text(name));
    let mapped = xml.contains("clrMapOvr");
    if theme.is_none() && !mapped {
        return render.palette.clone();
    }
    let mut palette = (*render.palette).clone();
    if let Some(text) = theme.as_deref().and_then(wrapped_scheme)
        && let Some(document) = crate::package::parse(&text)
    {
        palette = Palette::from_theme(document.root_element());
    }
    if mapped && let Some(document) = crate::package::parse(xml) {
        let map = crate::package::child(document.root_element(), "clrMapOvr");
        palette = palette.with_map(map);
    }
    Arc::new(palette)
}

/// An override theme holds its colour scheme straight under the root; put
/// it where a whole theme keeps it, so one reader serves both.
fn wrapped_scheme(text: &str) -> Option<String> {
    let from = text.find("<a:clrScheme")?;
    let end = text[from..].find("</a:clrScheme>")? + "</a:clrScheme>".len();
    Some(format!(
        r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements>{}</a:themeElements></a:theme>"#,
        &text[from..from + end]
    ))
}

/// The deck's theme, as charts ask for it.
/// Colours from the chart's palette, typefaces from the slide's.
struct Deck<'a>(&'a Palette, &'a Palette);

impl Theme for Deck<'_> {
    fn color(&self, node: Node<'_>) -> Option<Color> {
        self.0.color(node, None)
    }

    fn named(&self, name: &str) -> Option<Color> {
        self.0.named(name)
    }

    fn typeface(&self, name: &str) -> String {
        self.1.typeface(name).to_string()
    }
}

struct Fonts<'a, 'd> {
    render: &'a Render<'d>,
}

impl Measure for Fonts<'_, '_> {
    fn width(&self, text: &str, face: &str, size: f32, bold: bool) -> f32 {
        text::label_width(self.render, text, face, size, bold)
    }
}

/// A chart type not drawn here: a light frame with its title.
fn placeholder(
    title: Option<String>,
    area: Rect,
    fonts: &Fonts<'_, '_>,
    palette: &Palette,
) -> Vec<Prim> {
    let grey = Color::rgb(0.75, 0.75, 0.75);
    let face = palette.typeface("+mn-lt").to_string();
    let (width, height) = (area.width, area.height);
    let frame = Rect {
        x: 0.5,
        y: 0.5,
        width: width - 1.0,
        height: height - 1.0,
    };
    let mut prims = vec![Prim::Stroke {
        path: Path::rect(frame),
        color: grey,
        width: 1.0,
        dash: Vec::new(),
        round: false,
    }];
    if let Some(title) = title {
        let size = 14.0f32.min(height / 4.0);
        let shown = fit(&title, width - 16.0, &face, size, fonts);
        prims.push(Prim::Text(sheet::Label {
            text: shown,
            face,
            size,
            bold: false,
            color: Color::rgb(0.35, 0.35, 0.35),
            x: width / 2.0,
            y: 8.0 + size,
            anchor: 0.5,
            rotate: 0.0,
        }));
    }
    prims
}

fn fit(text: &str, limit: f32, face: &str, size: f32, fonts: &Fonts<'_, '_>) -> String {
    let mut shown: String = text.chars().take(120).collect();
    while shown.chars().count() > 1 && fonts.width(&shown, face, size, false) > limit {
        shown.pop();
    }
    shown
}

/// Draws a finished layout, moved to `area` and kept inside it.
fn replay(render: &mut Render<'_>, prims: &[Prim], area: Rect) {
    render.canvas.save();
    render.canvas.transform(Affine::translate(area.x, area.y));
    render.canvas.clip(&Path::rect(Rect {
        x: 0.0,
        y: 0.0,
        width: area.width,
        height: area.height,
    }));
    let mut open = 0usize;
    for prim in prims {
        match prim {
            Prim::Fill { path, color } => render.canvas.fill(path, &Paint::Solid(*color), false),
            Prim::Stroke {
                path,
                color,
                width,
                dash,
                round,
            } => {
                let stroke = Stroke {
                    width: *width,
                    paint: Paint::Solid(*color),
                    cap: if *round { Cap::Round } else { Cap::Butt },
                    join: if *round { Join::Round } else { Join::Miter },
                    dash: dash.clone(),
                };
                render.canvas.stroke(path, &stroke);
            }
            Prim::Shaded { path, rect, color } => {
                let (mid, bottom, top) = (rect.x + rect.width / 2.0, rect.y + rect.height, rect.y);
                let gradient = Gradient {
                    stops: sheet::shade_stops(*color),
                    kind: GradientKind::Linear {
                        from: Point { x: mid, y: bottom },
                        to: Point { x: mid, y: top },
                    },
                };
                render.canvas.fill(path, &Paint::Gradient(gradient), false);
            }
            Prim::Text(label) => replay_text(render, label),
            Prim::Clip(rect) => {
                render.canvas.save();
                render.canvas.clip(&Path::rect(*rect));
                open += 1;
            }
            Prim::Restore => {
                if open > 0 {
                    render.canvas.restore();
                    open -= 1;
                }
            }
        }
    }
    for _ in 0..open {
        render.canvas.restore();
    }
    render.canvas.restore();
}

fn replay_text(render: &mut Render<'_>, label: &sheet::Label) {
    if label.rotate == 0.0 {
        text::label(
            render,
            &label.text,
            &label.face,
            label.size,
            label.bold,
            label.color,
            label.x,
            label.y,
            label.anchor,
        );
        return;
    }
    render.canvas.save();
    render
        .canvas
        .transform(Affine::rotate(label.rotate).then(Affine::translate(label.x, label.y)));
    text::label(
        render,
        &label.text,
        &label.face,
        label.size,
        label.bold,
        label.color,
        0.0,
        0.0,
        label.anchor,
    );
    render.canvas.restore();
}
