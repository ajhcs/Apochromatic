//! Reads the paragraphs of a text body into styled runs.

use super::Body;
use super::layout::ParaIn;
use super::style::{
    Align, Base, Colors, ParaProps, RunProps, RunStyle, level_props, paragraph_props,
};
use crate::document::math;
use crate::package::{Node, child, children, number};
use crate::slide::{Fonts, Render};
use crate::types::Color;

/// Autofit and layout choices that change how paragraphs read.
pub struct Settings {
    /// The font scale of `a:normAutofit`, 1 for none.
    pub scale: f32,
    /// What it takes off percent line spacing.
    pub reduction: f32,
    /// Text stacked one character to a line is centered.
    pub stacked: bool,
    /// How wide a column is.
    pub width: f32,
}

const MAX_PARAGRAPHS: usize = 4000;
const MAX_TEXT: usize = 1 << 20;

/// Stands in the text where an equation is.
const OBJECT: &str = "\u{fffc}";

/// The text of every `t` below `node`: what alternate content leaves as
/// plain text.
fn plain_text(node: Node<'_>) -> String {
    let fallback = child(node, "Fallback")
        .or_else(|| child(node, "Choice"))
        .unwrap_or(node);
    fallback
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "t")
        .filter_map(|n| n.text())
        .collect()
}

struct Builder<'a> {
    colors: &'a dyn Colors,
    fonts: &'a Fonts,
    scale: f32,
    /// The room for a line.
    width: f32,
    text: String,
    spans: Vec<(usize, usize, usize)>,
    styles: Vec<RunStyle>,
    equations: Vec<(usize, math::Set)>,
    /// Where equations that stand on their own go.
    side: Option<Align>,
    /// Whether there is anything but those.
    words: bool,
}

impl Builder<'_> {
    fn style(&mut self, props: &RunProps) -> usize {
        let style = props.resolve(self.scale, self.colors);
        match self.styles.iter().position(|known| *known == style) {
            Some(index) => index,
            None => {
                self.styles.push(style);
                self.styles.len() - 1
            }
        }
    }

    fn push(&mut self, text: &str, props: &RunProps) {
        if text.is_empty() || self.text.len() > MAX_TEXT {
            return;
        }
        let style = self.style(props);
        let start = self.text.len();
        self.text.extend(text.chars().map(|c| match c {
            '\r' => ' ',
            '\u{b}' => '\n',
            c => c,
        }));
        match self.spans.last_mut() {
            Some(last) if last.2 == style && last.1 == start => last.1 = self.text.len(),
            _ => self.spans.push((start, self.text.len(), style)),
        }
    }

    fn run(&mut self, element: Node<'_>, base: &RunProps) {
        let mut props = base.clone();
        if let Some(rpr) = child(element, "rPr") {
            props.apply(rpr, self.colors);
        }
        self.push(&text_of(element), &props);
    }

    /// The equations of an `a14:m`, each cut where a line may end.
    fn equations(&mut self, element: Node<'_>, base: &RunProps) {
        let Some(root) = element
            .children()
            .find(|node| matches!(node.tag_name().name(), "oMath" | "oMathPara"))
        else {
            return;
        };
        let display = root.tag_name().name() == "oMathPara";
        if display {
            self.side = Some(match math::side(root) {
                Some("left") => Align::Left,
                Some("right") => Align::Right,
                _ => Align::Center,
            });
        } else {
            self.words = true;
        }
        // The size and color are those of its first letters.
        let mut props = base.clone();
        let written = root.descendants().find(|node| {
            let name = node.tag_name();
            name.name() == "rPr"
                && name
                    .namespace()
                    .is_some_and(|space| space.contains("drawingml"))
        });
        if let Some(written) = written {
            props.apply(written, self.colors);
        }
        for (n, whole) in math::read(root).into_iter().enumerate() {
            if n > 0 {
                self.push("\n", &props);
            }
            for piece in math::pieces(whole) {
                let set = self.set(&piece, &props, display);
                if set.width <= self.width {
                    self.equation(set, &props);
                    continue;
                }
                for piece in math::smaller(piece) {
                    let set = self.set(&piece, &props, display);
                    self.equation(set, &props);
                }
            }
        }
    }

    fn set(&mut self, piece: &math::Node, props: &RunProps, display: bool) -> math::Set {
        let index = self.style(props);
        let style = &self.styles[index];
        let alpha = if style.visible {
            style.color.alpha
        } else {
            0.0
        };
        let setter = math::Setter {
            fonts: self.fonts,
            size: style.size,
            color: Color {
                alpha,
                ..style.color
            },
            display,
            level: 0,
        };
        setter.set(piece)
    }

    fn equation(&mut self, set: math::Set, props: &RunProps) {
        let at = self.text.len();
        self.push(OBJECT, props);
        if self.text.len() > at {
            self.equations.push((at, set));
        }
    }

    fn element(&mut self, element: Node<'_>, base: &RunProps, number: usize) {
        let kind = element.tag_name().name();
        self.words |= matches!(kind, "r" | "fld" | "br");
        match kind {
            "r" => self.run(element, base),
            "br" => {
                let mut props = base.clone();
                if let Some(rpr) = child(element, "rPr") {
                    props.apply(rpr, self.colors);
                }
                self.push("\n", &props);
            }
            "fld" => {
                let mut props = base.clone();
                if let Some(rpr) = child(element, "rPr") {
                    props.apply(rpr, self.colors);
                }
                let number_text = element
                    .attribute("type")
                    .is_some_and(|kind| kind.starts_with("slidenum"))
                    .then(|| number.to_string());
                let text = number_text.unwrap_or_else(|| text_of(element));
                self.push(&text, &props);
            }
            "m" => self.equations(element, base),
            "AlternateContent" => {
                let math = children(element, "Choice").find(|choice| math::is_in(*choice));
                match math {
                    Some(choice) => {
                        for inner in choice.children().filter(Node::is_element) {
                            match inner.tag_name().name() {
                                "m" => self.equations(inner, base),
                                "r" => {
                                    self.words = true;
                                    self.run(inner, base);
                                }
                                _ => {}
                            }
                        }
                    }
                    None => {
                        self.words = true;
                        self.push(&plain_text(element), base);
                    }
                }
            }
            _ => {}
        }
    }
}

fn text_of(element: Node<'_>) -> String {
    child(element, "t")
        .map(|t| t.text().unwrap_or_default().to_string())
        .unwrap_or_default()
}

pub fn paragraphs(render: &Render<'_>, body: &Body<'_>, settings: &Settings) -> Vec<ParaIn> {
    let colors: &dyn Colors = render.palette.as_ref();
    let own = child(body.node, "lstStyle");
    let base = Base {
        size: body.size,
        color: body.color,
        typeface: body.typeface.as_deref(),
        bold: body.bold,
        italic: body.italic,
    };
    let mut levels: [Option<(ParaProps, RunProps)>; 9] = Default::default();
    let mut out = Vec::new();
    let mut total = 0;
    for paragraph in children(body.node, "p").take(MAX_PARAGRAPHS) {
        let properties = child(paragraph, "pPr");
        let level = properties
            .and_then(|n| number(n, "lvl"))
            .map_or(0, |value| value.clamp(0.0, 8.0) as usize);
        let (para_props, run_base) = levels[level]
            .get_or_insert_with(|| level_props(&body.lists, own, level, &base, colors))
            .clone();
        let (para_props, run_base) = paragraph_props(para_props, run_base, properties, colors);
        let mut style = para_props.resolve(settings.reduction);
        if settings.stacked {
            style.align = Align::Center;
        }
        let mut builder = Builder {
            colors,
            fonts: render.fonts,
            scale: settings.scale,
            width: settings.width - style.mar_l - style.mar_r,
            text: String::new(),
            spans: Vec::new(),
            styles: Vec::new(),
            equations: Vec::new(),
            side: None,
            words: false,
        };
        for element in paragraph.children().filter(Node::is_element) {
            builder.element(element, &run_base, render.number);
        }
        if let Some(side) = builder.side.filter(|_| !builder.words) {
            style.align = side;
        }
        let mut end = run_base.clone();
        if let Some(properties) = child(paragraph, "endParaRPr") {
            end.apply(properties, colors);
        }
        let end_style = builder.style(&end);
        total += builder.text.len();
        out.push(ParaIn {
            text: builder.text,
            spans: builder.spans,
            styles: builder.styles,
            style,
            level,
            end_style,
            objects: Vec::new(),
            equations: builder.equations,
            exact: false,
        });
        if total > MAX_TEXT {
            break;
        }
    }
    out
}
