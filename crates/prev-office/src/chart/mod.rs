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
mod model;
mod pie;
mod radar;
mod scale;
mod series;
mod sheet;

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
    let palette = render.palette.clone();
    let prims = match model::parse(&xml, &Deck(&palette)) {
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
    replay(render, &prims, area);
}

/// The deck's theme, as charts ask for it.
struct Deck<'a>(&'a Palette);

impl Theme for Deck<'_> {
    fn color(&self, node: Node<'_>) -> Option<Color> {
        self.0.color(node, None)
    }

    fn named(&self, name: &str) -> Option<Color> {
        self.0.named(name)
    }

    fn typeface(&self, name: &str) -> String {
        self.0.typeface(name).to_string()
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
