//! Turns the paragraphs of a document into what the text layout takes, and
//! sets them in boxes.

use std::collections::HashMap;
use std::sync::Arc;

use apochromatic_iwork::model::{
    self, Align, Anchor, Caps, CharStyle, Columns, Drawable, Inline, LabelKind, OBJECT, Paragraph,
    Script, Spacing, Story, TabKind, TextBox,
};

use super::draw::{Painter, color};
use crate::fills;
use crate::text::layout::set::{Label, Line, Pitch, Setting, Step, fit_label};
use crate::text::layout::{ADDRESS, ParaIn};
use crate::text::lines::Span;
use crate::text::style::{self, BulletKind, HyperRef, ParaStyle, RunStyle, Underline};
use crate::types::{Paint, Path, Rect};

const MAX_LINES: usize = 20_000;

/// A paragraph ready to be set.
pub struct Ready<'s> {
    pub para: ParaIn,
    pub label: Option<Label>,
    /// The picture that is its label, and where: left, size and how far up.
    pub mark: Option<(&'s str, f32, f32, f32)>,
    pub pitch: Pitch,
    /// The objects that stand in its lines, by their number.
    pub objects: Vec<&'s Arc<Drawable>>,
    pub floating: Vec<(&'s Arc<Drawable>, bool, bool)>,
    /// Where in the text footnotes are referred to, and which.
    pub notes: Vec<(usize, usize)>,
}

/// What a line knows of its paragraph once set.
pub struct Set {
    pub paragraph: usize,
    /// Of the line's room and top.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub line: Line,
    /// The last of its paragraph.
    pub last: bool,
}

/// Fonts by the names files give them, which are often of a single face.
#[derive(Default)]
pub struct Names(HashMap<Arc<str>, (Arc<str>, bool, bool)>);

fn title_case(text: &mut String) {
    let mut starts = true;
    *text = text
        .chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            let first = starts && c.is_alphabetic();
            starts = !c.is_alphanumeric() && c != '\'' && c != '’';
            match (upper.next(), upper.next()) {
                (Some(one), None) if first && one.len_utf8() == c.len_utf8() => one,
                _ => c,
            }
        })
        .collect();
}

fn align(kind: Align, rtl: bool) -> style::Align {
    match kind {
        Align::Natural if rtl => style::Align::Right,
        Align::Natural | Align::Left => style::Align::Left,
        Align::Right => style::Align::Right,
        Align::Center => style::Align::Center,
        Align::Justify => style::Align::Justify,
    }
}

/// Whether a paragraph reads from the right: its first letter decides.
fn from_right(text: &str) -> bool {
    text.chars()
        .find_map(|c| match u32::from(c) {
            0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff => Some(true),
            _ if c.is_alphabetic() => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

impl Painter<'_, '_> {
    /// The family a font name means, and whether the name says bold and
    /// italic.
    fn family(&mut self, name: &Arc<str>) -> (Arc<str>, bool, bool) {
        if let Some(known) = self.names.0.get(name) {
            return known.clone();
        }
        let (_, suffix) = name.split_once('-').unwrap_or((name, ""));
        let suffix = suffix.to_ascii_lowercase();
        let bold = ["bold", "heavy", "black"]
            .iter()
            .any(|word| suffix.contains(word));
        let italic = ["italic", "oblique"]
            .iter()
            .any(|word| suffix.contains(word))
            || suffix.ends_with("it");
        let asked = apochromatic_fonts::Style { bold, italic };
        let found = self.render.fonts.book().find_pdf_name(name, asked);
        let family = match found {
            Some(face) => face.family.as_str().into(),
            None => Arc::clone(name),
        };
        let known: (Arc<str>, bool, bool) = (family, bold, italic);
        self.names.0.insert(Arc::clone(name), known.clone());
        known
    }

    fn run_style(&mut self, from: &CharStyle, scale: f32) -> RunStyle {
        let (family, bold, italic) = self.family(&from.font);
        let mut size = (from.size * scale).clamp(0.5, 4000.0);
        let mut baseline = match from.script {
            Script::Super => 0.33,
            Script::Sub => -0.16,
            Script::None => 0.0,
        };
        if from.script == Script::None && from.shift != 0.0 {
            // The layout makes raised letters smaller; these are not.
            size *= 1.5;
            baseline = from.shift * scale / size;
        }
        let mut ink = color(from.color);
        ink.alpha *= self.alpha;
        RunStyle {
            size,
            bold: from.bold || bold,
            italic: from.italic || italic,
            underline: match from.underline {
                0 => Underline::None,
                1 => Underline::Single,
                _ => Underline::Double,
            },
            strike: from.strike,
            caps: match from.caps {
                Caps::All => style::Caps::All,
                Caps::Small => style::Caps::Small,
                Caps::None | Caps::Title => style::Caps::None,
            },
            baseline,
            fancy: None,
            spacing: (from.tracking * size).clamp(-size, size * 10.0),
            latin: Some((&*family).into()),
            ea: Some((&*family).into()),
            cs: Some((&*family).into()),
            sym: None,
            color: ink,
            visible: true,
            highlight: from.highlight.map(|fill| {
                let mut fill = color(fill);
                fill.alpha *= self.alpha;
                fill
            }),
            link: from.link.as_ref().map(|address| {
                HyperRef {
                    id: String::new(),
                    action: format!("{ADDRESS}{address}"),
                }
                .into()
            }),
            outline: None,
        }
    }

    /// Prepares a paragraph with its letters at `scale` times their size.
    pub fn ready<'s>(&mut self, paragraph: &'s Paragraph, scale: f32) -> Ready<'s> {
        let mut text = String::with_capacity(paragraph.text.len());
        let mut spans = Vec::with_capacity(paragraph.runs.len());
        let mut styles = Vec::with_capacity(paragraph.runs.len() + 1);
        let mut objects = Vec::new();
        let mut placed = Vec::new();
        let mut floating = Vec::new();
        let mut notes = Vec::new();
        let mut inlines = paragraph.inlines.iter();
        let mut from = 0;
        for (end, run) in &paragraph.runs {
            let Some(part) = paragraph.text.get(from..*end) else {
                continue;
            };
            from = *end;
            let start = text.len();
            let mut raised = Vec::new();
            for (index, piece) in part.split(OBJECT).enumerate() {
                if index > 0 {
                    let at = text.len();
                    match inlines.next() {
                        Some(Inline::PageNumber(format)) => {
                            text.push_str(&format.unwrap_or(self.numbering).write(self.number));
                        }
                        Some(Inline::PageCount) => text.push_str(&self.count.to_string()),
                        Some(Inline::Footnote { mark, note }) => {
                            notes.push((at, *note));
                            text.push_str(mark);
                            raised.push((at, text.len()));
                        }
                        Some(Inline::Mark(mark)) => {
                            text.push_str(mark);
                            raised.push((at, text.len()));
                        }
                        Some(Inline::Object(object)) => {
                            let (width, height) = super::draw::extent(object);
                            placed.push((at, width, height));
                            objects.push(object);
                            text.push(OBJECT);
                        }
                        Some(Inline::Floating {
                            object,
                            page_x,
                            page_y,
                        }) => floating.push((object, *page_x, *page_y)),
                        None => {}
                    }
                }
                if run.caps == Caps::Title {
                    let mut piece = piece.to_owned();
                    title_case(&mut piece);
                    text.push_str(&piece);
                } else {
                    text.push_str(piece);
                }
            }
            let style = self.run_style(run, scale);
            let mut at = start;
            for (raise, end) in raised {
                if raise > at {
                    spans.push((at, raise, styles.len()));
                    styles.push(style.clone());
                }
                spans.push((raise, end, styles.len()));
                styles.push(RunStyle {
                    baseline: 0.33,
                    ..style.clone()
                });
                at = end;
            }
            if text.len() > at {
                spans.push((at, text.len(), styles.len()));
                styles.push(style);
            }
        }
        let end_style = styles.len();
        let last = paragraph.runs.last().map_or(&paragraph.lead, |run| &run.1);
        styles.push(self.run_style(last, scale));

        let from = &*paragraph.style;
        let rtl = from.rtl || from_right(&text);
        let look = styles[spans.first().map_or(end_style, |span| span.2)].clone();
        let mut mark = None;
        let label = paragraph.label.as_ref().map(|label| {
            let size = look.size * label.scale;
            let ink = label.color.map(|ink| {
                let mut ink = color(ink);
                ink.alpha *= self.alpha;
                ink
            });
            let shown = match &label.kind {
                LabelKind::Text(text) => text.clone(),
                LabelKind::Picture(name) => {
                    let raise = label.raise * look.size;
                    mark = Some((name.as_str(), from.left + label.at * scale, size, raise));
                    String::new()
                }
            };
            let family = label.font.as_ref().map(|font| self.family(font).0);
            let family = family.map_or(look.latin.clone(), |family| Some((&*family).into()));
            let mut label = Label {
                text: shown,
                style: RunStyle {
                    latin: family,
                    size: size.clamp(0.5, 2000.0),
                    color: ink.unwrap_or(look.color),
                    ..look.clone()
                },
                raise: label.raise * look.size,
                at: from.left + label.at * scale,
                text_at: from.left + label.text_at * scale,
            };
            fit_label(&self.render, &mut label);
            label
        });
        let style = ParaStyle {
            align: align(from.align, rtl),
            rtl,
            mar_l: from.left,
            mar_r: from.right,
            indent: from.first - from.left,
            line: style::Spacing::Percent(1.0),
            before: style::Spacing::Points(0.0),
            after: style::Spacing::Points(0.0),
            tabs: from
                .tabs
                .iter()
                .map(|(at, kind)| {
                    let kind = match kind {
                        TabKind::Left => style::TabKind::Left,
                        TabKind::Center => style::TabKind::Center,
                        TabKind::Right | TabKind::Decimal => style::TabKind::Right,
                    };
                    (*at, kind)
                })
                .collect(),
            default_tab: from.default_tab,
            bullet: BulletKind::None,
            bullet_font: None,
            bullet_size: style::BulletSize::Follow,
            bullet_color: None,
        };
        Ready {
            para: ParaIn {
                text,
                spans,
                styles,
                style,
                level: paragraph.level,
                end_style,
                objects: placed,
                equations: Vec::new(),
                exact: true,
            },
            label,
            mark,
            pitch: match from.spacing {
                Spacing::Lines(times) => Pitch::Lines(times),
                Spacing::AtLeast(points) => Pitch::AtLeast(points * scale),
                Spacing::Exactly(points) => Pitch::Exactly(points * scale),
                Spacing::AtMost(points) => Pitch::AtMost(points * scale),
                Spacing::Between(points) => Pitch::Between(points * scale),
            },
            objects,
            floating,
            notes,
        }
    }

    /// Sets a story in columns of this width, with room for this height, and
    /// says how tall it became.
    pub fn set(
        &mut self,
        story: &Story,
        (width, height): (f32, f32),
        columns: &Columns,
        scale: f32,
    ) -> (Vec<Set>, f32) {
        let count = columns.count.max(1);
        let gap = if count > 1 { columns.gap } else { 0.0 };
        let wide = ((width - gap * (count - 1) as f32) / count as f32).max(1.0);
        let mut lines = Vec::new();
        let (mut column, mut y, mut tallest, mut after) = (0, 0.0f32, 0.0f32, 0.0f32);
        for (index, paragraph) in story.paragraphs.iter().enumerate() {
            let ready = self.ready(paragraph, scale);
            if y > 0.0 {
                y += after.max(paragraph.style.before) * scale;
            }
            let label = ready.label;
            let mut setting = Setting::new(&self.render, &ready.para, label, ready.pitch, wide);
            while lines.len() < MAX_LINES {
                let mut room = |_| {
                    vec![Span {
                        start: 0.0,
                        end: wide,
                    }]
                };
                let Step::Line(line) = setting.next(&self.render, &mut room) else {
                    break;
                };
                if column + 1 < count && y > 0.0 && y + line.height > height + 0.5 {
                    tallest = tallest.max(y);
                    column += 1;
                    y = 0.0;
                }
                let tall = line.height;
                lines.push(Set {
                    paragraph: index,
                    x: column as f32 * (wide + gap),
                    y,
                    width: wide,
                    line,
                    last: setting.is_done(),
                });
                y += tall;
            }
            after = paragraph.style.after;
        }
        (lines, tallest.max(y))
    }

    /// How tall a story is at this width.
    pub fn story_height(&mut self, story: &Story, width: f32) -> f32 {
        self.set(story, (width, f32::INFINITY), &Columns::default(), 1.0)
            .1
    }

    /// Draws the text of a shape in its box, which is `width` by `height`.
    pub fn text_box(&mut self, text: &TextBox, width: f32, height: f32) {
        let [mut left, top, right, bottom] = text.insets;
        let mut wide = (width - left - right).max(1.0);
        let high = (height - top - bottom).max(0.0);
        if text.grows {
            // Other fonts than the author's may need more room for the same
            // lines.
            let paragraphs = text.story.paragraphs.iter();
            let usual: usize = paragraphs.map(|p| 1 + p.text.matches('\n').count()).sum();
            let own = wide;
            for wider in [1.0, 1.1, 1.25, 1.5, 2.0, 3.0, 10.0] {
                wide = own.max(20.0) * wider;
                let (lines, _) = self.set(&text.story, (wide, high), &text.columns, 1.0);
                if lines.len() <= usual {
                    break;
                }
            }
            let align = text.story.paragraphs.first().map(|p| p.style.align);
            left -= match align {
                Some(Align::Center) => (wide - own) / 2.0,
                Some(Align::Right) => wide - own,
                _ => 0.0,
            };
        }
        let room = (wide, high);
        let mut scale = 1.0;
        let (mut lines, mut tall) = self.set(&text.story, room, &text.columns, scale);
        if text.shrink && tall > high + 1.0 && high > 1.0 {
            // The largest size that fits, to about a hundredth.
            let (mut low, mut top) = (0.1f32, 1.0f32);
            for _ in 0..7 {
                let middle = (low + top) / 2.0;
                if self.set(&text.story, room, &text.columns, middle).1 <= high {
                    low = middle;
                } else {
                    top = middle;
                }
            }
            scale = low;
            (lines, tall) = self.set(&text.story, room, &text.columns, scale);
        }
        let shift = match text.anchor {
            Anchor::Top => 0.0,
            Anchor::Middle => (high - tall) / 2.0,
            Anchor::Bottom => high - tall,
        };
        self.lines(&text.story, lines, (left, top + shift), scale);
    }

    /// Draws set lines of a story, `at` being where their room starts.
    pub fn lines(&mut self, story: &Story, lines: Vec<Set>, at: (f32, f32), scale: f32) {
        self.behind(story, &lines, at);
        for set in lines {
            let Some(paragraph) = story.paragraphs.get(set.paragraph) else {
                continue;
            };
            let (x, y) = (at.0 + set.x, at.1 + set.y);
            let line = set.line;
            if line.first || !line.objects.is_empty() {
                let ready = self.ready(paragraph, scale);
                if let (true, Some((name, left, size, raise))) = (line.first, ready.mark) {
                    let area = Rect {
                        x: x + left,
                        y: y + line.baseline - raise - size,
                        width: size,
                        height: size,
                    };
                    self.picture_within(name, area);
                }
                for (number, across) in &line.objects {
                    if let Some(object) = ready.objects.get(*number) {
                        let (_, high) = super::draw::extent(object);
                        self.inline(object, x + across, y + line.baseline - high);
                    }
                }
            }
            self.marks(line.marks, x, y);
        }
    }

    /// The fills and rules of paragraphs, which lie behind the text.
    pub fn behind(&mut self, story: &Story, lines: &[Set], at: (f32, f32)) {
        let (mut fills, mut paints) = (Vec::new(), Vec::new());
        for set in lines {
            let Some(paragraph) = story.paragraphs.get(set.paragraph) else {
                continue;
            };
            let style = &*paragraph.style;
            if let Some(fill) = style.fill {
                let mut fill = color(fill);
                fill.alpha *= self.alpha;
                let left = at.0 + set.x + style.left.max(0.0);
                let area = Rect {
                    x: left,
                    y: at.1 + set.y,
                    width: at.0 + set.x + set.width - style.right.max(0.0) - left,
                    height: set.line.height,
                };
                let paint = Paint::Solid(fill);
                fills.push(fills::Fill::new(area, &paint, 0));
                paints.push(paint);
            }
        }
        for (at, outline) in fills::seamless(&fills) {
            self.render.canvas.fill(&outline, &paints[at], false);
        }
        for (index, set) in lines.iter().enumerate() {
            let Some(paragraph) = story.paragraphs.get(set.paragraph) else {
                continue;
            };
            let style = &*paragraph.style;
            let (left, top) = (at.0 + set.x + style.left.max(0.0), at.1 + set.y);
            let right = at.0 + set.x + set.width - style.right.max(0.0);
            let bottom = top + set.line.height;
            let Some(rule) = &style.rule else {
                continue;
            };
            let next = lines.get(index + 1);
            let ends = set.last || next.is_none_or(|next| next.x != set.x);
            if style.borders & 1 == 1 && set.line.first || style.borders == 4 && set.line.first {
                self.rule(
                    (left, top - style.rule_offset),
                    (right, top - style.rule_offset),
                    rule,
                );
            }
            if matches!(style.borders, 2..=4) && ends {
                let y = bottom + style.rule_offset;
                self.rule((left, y), (right, y), rule);
            }
            if style.borders == 4 {
                self.rule((left, top), (left, bottom), rule);
                self.rule((right, top), (right, bottom), rule);
            }
        }
    }

    pub fn rule(&mut self, from: (f32, f32), to: (f32, f32), stroke: &model::Stroke) {
        use crate::types::{Point, Segment};
        let at = |(x, y): (f32, f32)| Point { x, y };
        let path = Path(vec![Segment::Move(at(from)), Segment::Line(at(to))]);
        let stroke = super::draw::stroke(stroke, self.alpha);
        self.render.canvas.stroke(&path, &stroke);
    }
}
