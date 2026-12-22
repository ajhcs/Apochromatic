//! The words a layout node shows: how much room they need at a size, and the
//! text body a drawing states them in.

use super::model::Model;
use super::solve::Measure;
use super::tree::PNode;
use crate::package::{Node, child, flag};
use crate::text::WrapPiece;

/// The size pieces are measured at; widths scale from it.
const REFERENCE: f32 = 40.0;
/// A line's height, in shares of the type size.
const PITCH: f32 = 1.2;
/// Bullet text is this share of the first level's size unless told.
pub const SECOND: f32 = 0.78;

struct Paragraph<'a> {
    source: Node<'a>,
    level: u32,
    bullet: bool,
    /// The author fixed its size, which the pieces then carry.
    custom: bool,
    /// Pieces by line break.
    pieces: Vec<Vec<WrapPiece>>,
    line: f32,
    after: f32,
}

pub struct TextBody<'a> {
    paragraphs: Vec<Paragraph<'a>>,
    /// The type size is the author's throughout, so layout leaves it alone.
    pub fixed: Option<f32>,
    /// The words run up the page (`vert="vert270"`) or down it.
    pub vertical: bool,
    align: &'static str,
    pub anchor: &'static str,
    properties: Option<Node<'a>>,
}

fn paragraphs_of(text: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    text.children()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
}

pub fn has_words(paragraph: Node<'_>) -> bool {
    paragraph.descendants().any(|n| {
        n.is_element() && n.tag_name().name() == "t" && n.text().is_some_and(|t| !t.is_empty())
    })
}

fn stated_size(paragraph: Node<'_>) -> Option<f32> {
    let sizes = paragraph
        .children()
        .filter(|n| matches!(n.tag_name().name(), "r" | "fld"))
        .filter_map(|run| child(run, "rPr")?.attribute("sz")?.parse::<f32>().ok());
    sizes.reduce(f32::min).map(|sz| sz / 100.0)
}

/// A share a paragraph states in `lnSpc`, `spcAft` and the like.
fn stated_share(paragraph: Node<'_>, name: &str) -> Option<f32> {
    let share = child(child(child(paragraph, "pPr")?, name)?, "spcPct")?;
    let text = share.attribute("val")?;
    match text.strip_suffix('%') {
        Some(percent) => percent.parse::<f32>().ok().map(|v| v / 100.0),
        None => text.parse::<f32>().ok().map(|v| v / 100_000.0),
    }
}

fn anchor_name(name: &str) -> &'static str {
    match name {
        "t" => "t",
        "b" => "b",
        _ => "ctr",
    }
}

fn align_name(name: &str) -> &'static str {
    match name {
        "l" => "l",
        "r" => "r",
        _ => "ctr",
    }
}

/// How far bullet text is set in for each level: steps of 4.5 points.
fn hang(size: f32) -> f32 {
    let steps = match size {
        s if s < 12.0 => 1.0,
        s if s < 16.0 => 2.0,
        s if s < 20.0 => 3.0,
        s if s < 26.0 => 4.0,
        _ => 5.0,
    };
    steps * 4.5
}

impl<'a> TextBody<'a> {
    pub fn read(
        model: &Model<'a>,
        node: &PNode<'_>,
        bullets: bool,
        source: &str,
        measure: &dyn Measure,
    ) -> Option<Self> {
        let base = node.shows.iter().map(|p| model.depth(*p)).min()?;
        let first_bullet: u32 = node
            .param("stBulletLvl")
            .and_then(|v| v.parse().ok())
            .unwrap_or(2);
        let number = |name: &str| node.param(name).and_then(|v| v.parse::<f32>().ok());
        let mut paragraphs = Vec::new();
        let mut properties = None;
        for point in &node.shows {
            let Some(text) = model.points[*point].text else {
                continue;
            };
            let level = model.depth(*point).saturating_sub(base);
            properties = properties.or(child(text, "bodyPr"));
            let bullet = bullets && first_bullet > 0 && level + 1 >= first_bullet;
            let level = level + u32::from(bullet && first_bullet == 1);
            for paragraph in paragraphs_of(text).filter(|p| has_words(*p)) {
                let line = number(if level == 0 { "lnSpPar" } else { "lnSpCh" });
                let after = number(if level == 0 {
                    "lnSpAfParP"
                } else {
                    "lnSpAfChP"
                });
                paragraphs.push(Paragraph {
                    source: paragraph,
                    level,
                    bullet,
                    custom: model.points[*point].custom_size && stated_size(paragraph).is_some(),
                    pieces: Vec::new(),
                    line: stated_share(paragraph, "lnSpc")
                        .or(line.map(|v| v / 100.0))
                        .unwrap_or(0.9),
                    after: stated_share(paragraph, "spcAft")
                        .or(after.map(|v| v / 100.0))
                        .unwrap_or(if level == 0 { 0.35 } else { 0.15 }),
                });
            }
        }
        if paragraphs.is_empty() {
            return None;
        }
        let mut xml = String::from("<a:txBody><a:bodyPr/><a:lstStyle/>");
        for paragraph in &paragraphs {
            xml.push_str("<a:p>");
            push_runs(&mut xml, paragraph, source);
            xml.push_str("</a:p>");
        }
        xml.push_str("</a:txBody>");
        let mut measured = measure.pieces(&xml, REFERENCE).into_iter();
        for paragraph in &mut paragraphs {
            paragraph.pieces = measured.next().unwrap_or_default();
        }
        let nested = paragraphs.iter().any(|p| p.level > 0);
        let fixed = paragraphs
            .iter()
            .all(|p| p.custom)
            .then(|| {
                let sizes = paragraphs.iter().filter_map(|p| stated_size(p.source));
                sizes.reduce(f32::min).map(f32::round)
            })
            .flatten();
        let bulleted = paragraphs.first().is_some_and(|p| p.bullet);
        let (align, anchor) = if bulleted && !nested {
            (
                node.param("shpTxLTRAlignCh").unwrap_or("l"),
                node.param("txAnchorVert").unwrap_or("mid"),
            )
        } else if nested {
            (
                node.param("shpTxLTRAlignCh").unwrap_or("l"),
                node.param("txAnchorVertCh").unwrap_or("t"),
            )
        } else {
            (
                node.param("parTxLTRAlign").unwrap_or("ctr"),
                node.param("txAnchorVert").unwrap_or("mid"),
            )
        };
        let stated = properties.and_then(|p| p.attribute("anchor"));
        let vertical = properties
            .and_then(|p| p.attribute("vert"))
            .is_some_and(|v| matches!(v, "vert" | "vert270" | "eaVert"));
        Some(Self {
            paragraphs,
            fixed,
            vertical,
            align: align_name(align),
            anchor: anchor_name(stated.unwrap_or(anchor)),
            properties,
        })
    }

    /// An inset the author stated for one side, in points.
    fn stated_inset(&self, name: &str) -> Option<f32> {
        let value = self.properties?.attribute(name)?.parse::<f32>().ok()?;
        value.is_finite().then_some(value / 12_700.0)
    }

    /// The insets drawn: the layout's, unless the author stated any.
    pub fn insets(&self, layout: [f32; 4]) -> [f32; 4] {
        let names = ["lIns", "tIns", "rIns", "bIns"];
        let mut out = layout;
        for (slot, name) in out.iter_mut().zip(names) {
            *slot = self.stated_inset(name).unwrap_or(*slot);
        }
        out
    }

    fn size_of(paragraph: &Paragraph<'_>, first: f32, second: f32) -> f32 {
        match stated_size(paragraph.source).filter(|_| paragraph.custom) {
            Some(size) => size,
            None if paragraph.level > 0 => second,
            None => first,
        }
    }

    /// The height of the text in `width` points at these sizes, and whether
    /// every word fits on a line.
    pub fn needs(&self, first: f32, second: f32, width: f32) -> (f32, bool) {
        let mut height = 0.0;
        let mut whole = true;
        let mut space = 0.0;
        for paragraph in &self.paragraphs {
            let size = Self::size_of(paragraph, first, second);
            let factor = if paragraph.custom {
                1.0
            } else {
                size / REFERENCE
            };
            let inside = if paragraph.bullet {
                width - hang(size) * paragraph.level as f32
            } else {
                width
            };
            height += space;
            let mut tallest = 0.0f32;
            for part in &paragraph.pieces {
                let (lines, fits) = wrap(part, factor, inside);
                whole &= fits;
                let line = part.iter().map(|p| p.size * factor).fold(0.0, f32::max);
                let line = if line > 0.0 { line } else { size };
                tallest = tallest.max(line);
                height += lines as f32 * line * PITCH * paragraph.line;
            }
            space = tallest * PITCH * paragraph.after;
        }
        (height, whole)
    }

    /// A complete `dsp:txBody` at these sizes, with insets in points.
    pub fn xml(&self, source: &str, first: f32, second: f32, insets: [f32; 4]) -> String {
        let [l, t, r, b] = insets.map(|v| (v * 12_700.0).round() as i64);
        let vert = self
            .properties
            .and_then(|p| p.attribute("vert"))
            .filter(|v| v.chars().all(char::is_alphanumeric))
            .unwrap_or("horz");
        let center = self
            .properties
            .is_some_and(|p| flag(p, "anchorCtr") == Some(true));
        let mut out = format!(
            r#"<dsp:txBody><a:bodyPr spcFirstLastPara="0" vert="{vert}" wrap="square" lIns="{l}" tIns="{t}" rIns="{r}" bIns="{b}" numCol="1" spcCol="1270" anchor="{}" anchorCtr="{}"><a:noAutofit/></a:bodyPr><a:lstStyle/>"#,
            self.anchor,
            i32::from(center),
        );
        for paragraph in &self.paragraphs {
            let size = Self::size_of(paragraph, first, second);
            self.write(&mut out, paragraph, source, size);
        }
        out.push_str("</dsp:txBody>");
        out
    }

    fn write(&self, out: &mut String, paragraph: &Paragraph<'_>, source: &str, size: f32) {
        let own = child(paragraph.source, "pPr");
        let rtl = own.and_then(|p| flag(p, "rtl")) == Some(true);
        let align =
            own.and_then(|p| p.attribute("algn"))
                .unwrap_or_else(|| match (self.align, rtl) {
                    ("l", true) => "r",
                    ("r", true) => "l",
                    (align, _) => align,
                });
        let (margin, indent) = if paragraph.bullet {
            let step = (hang(size) * 12_700.0) as i64;
            (step * i64::from(paragraph.level), -step)
        } else {
            (0, 0)
        };
        out.push_str(&format!(
            r#"<a:p><a:pPr marL="{margin}" lvl="{}" indent="{indent}" algn="{align}"{}><a:lnSpc><a:spcPct val="{}"/></a:lnSpc><a:spcBef><a:spcPct val="0"/></a:spcBef><a:spcAft><a:spcPct val="{}"/></a:spcAft>"#,
            paragraph.level.min(8),
            if rtl { r#" rtl="1""# } else { "" },
            (paragraph.line * 100_000.0).round() as i64,
            (paragraph.after * 100_000.0).round() as i64,
        ));
        let bullets: Vec<&str> = own
            .into_iter()
            .flat_map(|p| p.children())
            .filter(|n| n.is_element() && n.tag_name().name().starts_with("bu"))
            .filter_map(|n| source.get(n.range()))
            .collect();
        if !bullets.is_empty() {
            out.extend(bullets);
        } else if paragraph.bullet {
            out.push_str(r#"<a:buFont typeface="Arial"/><a:buChar char="&#8226;"/>"#);
        } else {
            out.push_str("<a:buNone/>");
        }
        let sz = (size * 100.0).round() as i64;
        out.push_str(&format!(r#"<a:defRPr sz="{sz}"/></a:pPr>"#));
        let from = out.len();
        push_runs(out, paragraph, source);
        if !paragraph.custom {
            // The size goes on the runs, where nothing can override it.
            let sized = with_size(&out[from..], sz);
            out.truncate(from);
            out.push_str(&sized);
        }
        out.push_str("</a:p>");
    }
}

/// Greedy lines of the pieces at `factor` times their size, and whether no
/// word had to be broken.
fn wrap(pieces: &[WrapPiece], factor: f32, width: f32) -> (usize, bool) {
    let (mut lines, mut whole) = (1, true);
    let (mut x, mut word) = (0.0f32, 0.0f32);
    for piece in pieces {
        let step = piece.width * factor;
        if piece.hang {
            x += step;
            word = 0.0;
            continue;
        }
        if x + step > width + 0.01 && x > 0.0 {
            if word < x {
                // The whole word moves to the next line.
                lines += 1;
                x = word;
            }
            if x + step > width + 0.01 && x > 0.0 {
                lines += 1;
                x = 0.0;
                word = 0.0;
                whole = false;
            }
        }
        whole &= step <= width + 0.01;
        x += step;
        word = if piece.allow_break { 0.0 } else { word + step };
    }
    (lines, whole)
}

fn push_runs(out: &mut String, paragraph: &Paragraph<'_>, source: &str) {
    for run in paragraph.source.children().filter(|n| n.is_element()) {
        if matches!(run.tag_name().name(), "r" | "br" | "fld")
            && let Some(slice) = source.get(run.range())
        {
            if paragraph.custom {
                out.push_str(slice);
            } else {
                out.push_str(&without_size(slice));
            }
        }
    }
}

/// The run's markup without the sizes it states.
fn without_size(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(" sz=\"") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 5..];
        match after.find('"') {
            Some(end) => rest = &after[end + 1..],
            None => {
                rest = &rest[at..];
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Markup of runs without sizes, with `sz` on every run.
fn with_size(text: &str, sz: i64) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut rest = text;
    while let Some(at) = rest.find("<a:r>") {
        let (before, after) = rest.split_at(at + 5);
        out.push_str(&before.replace("<a:rPr", &format!(r#"<a:rPr sz="{sz}""#)));
        if !after.trim_start().starts_with("<a:rPr") {
            out.push_str(&format!(r#"<a:rPr sz="{sz}"/>"#));
        }
        rest = after;
    }
    out.push_str(&rest.replace("<a:rPr", &format!(r#"<a:rPr sz="{sz}""#)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(text: &str) -> Vec<WrapPiece> {
        text.chars()
            .map(|c| WrapPiece {
                width: 10.0,
                size: 20.0,
                hang: c == ' ',
                allow_break: c == ' ' || c == '-',
            })
            .collect()
    }

    #[test]
    fn words_wrap_whole_and_long_ones_are_reported() {
        assert_eq!(wrap(&pieces("aaa bbb"), 1.0, 70.0), (1, true));
        assert_eq!(wrap(&pieces("aaa bbb"), 1.0, 60.0), (2, true));
        assert_eq!(wrap(&pieces("aa-bbb"), 1.0, 40.0), (2, true));
        assert_eq!(wrap(&pieces("abcdefg"), 1.0, 30.0), (3, false));
        assert_eq!(wrap(&pieces("abcdefg"), 0.4, 30.0), (1, true));
    }

    #[test]
    fn sizes_replace_what_runs_state() {
        let run = r#"<a:r><a:rPr lang="en" sz="900"/><a:t>x</a:t></a:r><a:r><a:t>y</a:t></a:r>"#;
        let sized = with_size(&without_size(run), 1200);
        assert_eq!(sized.matches(r#"sz="1200""#).count(), 2);
        assert!(!sized.contains("900"));
    }
}
