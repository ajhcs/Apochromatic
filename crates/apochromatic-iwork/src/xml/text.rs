//! Text and its styles.

use std::sync::Arc;

use super::File;
use super::look::{self, Style};
use super::tree::El;
use crate::lists::{Around, Counters, Numbering};
use crate::model::{
    Align, Anchor, Break, Caps, CharStyle, Columns, Inline, Label, LabelKind, OBJECT, ParaStyle,
    Paragraph, Script, Spacing, Story, TabKind, TextBox,
};

const MAX_CHARACTERS: usize = 64 << 20;
const MAX_DEPTH: usize = 40;

/// What `style` says of letters, over `made`.
fn letters(style: &Style<'_>, mut made: CharStyle) -> CharStyle {
    if let Some(size) = style.number("fontSize").filter(|size| *size > 0.0) {
        made.size = size.clamp(0.5, 2000.0);
    }
    let font = style.get("fontName").and_then(|name| name.attr("string"));
    if let Some(font) = font.filter(|font| !font.is_empty()) {
        made.font = font.into();
    }
    made.bold = style.flag("bold").unwrap_or(made.bold);
    made.italic = style.flag("italic").unwrap_or(made.italic);
    if let Some(Some(color)) = style.color("fontColor") {
        made.color = color;
    }
    if let Some(script) = style.number("superscript") {
        made.script = match script as i32 {
            1 => Script::Super,
            2 => Script::Sub,
            _ => Script::None,
        };
    }
    if let Some(lines) = style.number("underline") {
        made.underline = lines.clamp(0.0, 2.0) as u8;
    }
    made.strike = style.flag("strikethru").unwrap_or(made.strike);
    if let Some(caps) = style.number("capitalization") {
        made.caps = match caps as i32 {
            1 => Caps::All,
            2 => Caps::Small,
            3 => Caps::Title,
            _ => Caps::None,
        };
    }
    made.shift = style.number("baselineShift").unwrap_or(made.shift);
    made.tracking = style.number("tracking").unwrap_or(made.tracking);
    if let Some(color) = style.color("textBackground") {
        made.highlight = color;
    }
    made
}

fn paragraph(style: &Style<'_>) -> ParaStyle {
    let mut made = ParaStyle {
        align: Align::Left,
        ..ParaStyle::default()
    };
    if let Some(align) = style.number("alignment") {
        made.align = match align as i32 {
            0 => Align::Left,
            1 => Align::Right,
            2 => Align::Center,
            3 => Align::Justify,
            _ => Align::Natural,
        };
    }
    let number = |name: &str, old: f32| style.number(name).unwrap_or(old).clamp(-1e5, 1e5);
    made.default_tab = number("defaultTabStops", made.default_tab);
    if made.default_tab < 1.0 {
        made.default_tab = 36.0;
    }
    made.first = number("firstLineIndent", 0.0);
    made.left = number("leftIndent", 0.0);
    made.right = number("rightIndent", 0.0);
    made.before = number("spaceBefore", 0.0);
    made.after = number("spaceAfter", 0.0);
    made.rule_offset = number("paragraphRuleOffset", 0.0);
    let flag = |name: &str, old: bool| style.flag(name).unwrap_or(old);
    made.keep_lines = flag("keepLinesTogether", false);
    made.keep_next = flag("keepWithNext", false);
    made.page_break = flag("pageBreakBefore", false);
    made.widows = flag("widowControl", true);
    made.fill = style.color("paragraphFill").flatten();
    made.rule = style.stroke("paragraphStroke").flatten();
    made.borders = number("paragraphBorderType", 0.0).clamp(0.0, 4.0) as u8;
    made.outline = number("outlineLevel", 0.0).clamp(0.0, 9.0) as u8;
    if let Some(spacing) = style.get("lineSpacing").filter(|s| s.name() != "null") {
        let amount = spacing.float("amt").unwrap_or(1.0).clamp(0.0, 10_000.0);
        made.spacing = match spacing.attr("mode") {
            Some("minimum") => Spacing::AtLeast(amount),
            Some("exact" | "exactly") => Spacing::Exactly(amount),
            Some("maximum") => Spacing::AtMost(amount),
            Some("space-between" | "between") => Spacing::Between(amount),
            _ => Spacing::Lines(amount.max(0.01)),
        };
    }
    if let Some(tabs) = style.get("tabs") {
        made.tabs = tabs
            .children()
            .take(100)
            .filter_map(|tab| {
                let kind = match tab.attr("align") {
                    Some("center") => TabKind::Center,
                    Some("right") => TabKind::Right,
                    Some("decimal") => TabKind::Decimal,
                    _ => TabKind::Left,
                };
                Some((tab.float("pos")?, kind))
            })
            .collect();
    }
    made
}

pub fn numbering(name: &str) -> Option<Numbering> {
    Some(match name {
        "decimal" => Numbering::Decimal,
        "upper-roman" => Numbering::RomanUpper,
        "lower-roman" => Numbering::RomanLower,
        "upper-alpha" => Numbering::LetterUpper,
        "lower-alpha" => Numbering::LetterLower,
        _ => return None,
    })
}

pub fn columns(style: &Style<'_>) -> Columns {
    let Some(columns) = style.get("columns") else {
        return Columns::default();
    };
    let count = columns
        .children()
        .filter(|column| column.name() == "column")
        .count();
    let gap = columns.find("column").and_then(|c| c.float("spacing"));
    Columns {
        count: count.clamp(1, 20) as u32,
        // A share of the width; the text is seldom far from this wide.
        gap: gap.map_or(36.0, |gap| {
            if gap <= 1.0 {
                (gap * 480.0).max(0.0)
            } else {
                gap.min(1e4)
            }
        }),
    }
}

/// Which part of a list a paragraph's label is drawn from.
fn label(
    style: &Style<'_>,
    level: usize,
    letters: &CharStyle,
    counters: &mut Counters,
) -> Option<Label> {
    let entry = |name: &str| {
        let list = style.get(name)?;
        list.children().nth(level).map(El::follow)
    };
    let info = entry("listLabelTypes").filter(|info| info.attr("type") != Some("none"));
    let Some(info) = info else {
        counters.clear();
        return None;
    };
    let kind = match info.first().map(El::follow) {
        Some(text) if text.name() == "text-label" => {
            let format = text.attr("format").unwrap_or("");
            match text.attr("type").and_then(numbering) {
                Some(digits) => {
                    let start = text.count("first").filter(|first| *first > 1);
                    counters.next(level, start.filter(|_| counters.is_new(level)));
                    let tiered = format.contains("%P");
                    let number = counters.label(level, digits, Around::Nothing, tiered);
                    let shown = format.replace("%P", "").replace("%L", &number);
                    LabelKind::Text(shown)
                }
                None => {
                    counters.skip(level);
                    LabelKind::Text(format.to_owned())
                }
            }
        }
        Some(other) => {
            counters.skip(level);
            look::picture(other).map_or(LabelKind::Text("•".into()), LabelKind::Picture)
        }
        None => {
            counters.skip(level);
            LabelKind::Text("•".into())
        }
    };
    let geometry = entry("listLabelGeometries");
    let part = |name| geometry.and_then(|g| g.float(name));
    let length = |name: &str| {
        let value = entry(name).and_then(|n| n.float("number"));
        value.unwrap_or(0.0).clamp(-1e4, 1e4)
    };
    let at = length("listLabelIndents");
    let own = style.style(&format!("labelCharacterStyle{}", level + 1));
    let own_font = own
        .as_ref()
        .and_then(|own| own.get("fontName")?.attr("string"));
    Some(Label {
        kind,
        scale: part("scale").unwrap_or(1.0).clamp(0.01, 100.0),
        raise: (part("offset").unwrap_or(0.0) / letters.size.max(1.0)).clamp(-10.0, 10.0),
        at,
        text_at: at + length("listTextIndents"),
        color: own
            .as_ref()
            .and_then(|own| own.color("fontColor"))
            .flatten(),
        font: own_font.map(Arc::from),
    })
}

impl File {
    pub fn paragraph_style(&self, id: Option<El<'_>>) -> (Arc<ParaStyle>, Arc<CharStyle>) {
        let Some(id) = id else {
            return Default::default();
        };
        if let Some(known) = self.styles().get(&id.at) {
            return known.clone();
        }
        let style = Style::of(Some(id));
        let made = (
            Arc::new(paragraph(&style)),
            Arc::new(letters(&style, CharStyle::default())),
        );
        self.styles().insert(id.at, made.clone());
        made
    }

    /// The text of a `text-storage`, or of what holds one.
    pub fn story(&self, holder: El<'_>, depth: usize) -> Story {
        let storage = match holder.name() {
            "text-storage" => holder,
            _ => holder
                .child("text-storage")
                .or_else(|| holder.child("text-storage-ref").map(El::follow))
                .unwrap_or(holder),
        };
        if depth > 8 {
            return Story::default();
        }
        let Some(body) = storage.child("text-body") else {
            return Story::default();
        };
        let sheet = storage
            .child("stylesheet-ref")
            .and_then(|sheet| self.tree.sheet_of(sheet.follow().at))
            .or_else(|| self.tree.sheet_of(holder.at));
        let mut flow = Flow {
            file: self,
            sheet,
            depth,
            notes: storage
                .child("footnotes")
                .and_then(|notes| notes.child("text-storage"))
                .map(|notes| self.notes(notes, depth + 1))
                .unwrap_or_default(),
            story: Story::default(),
            counters: Counters::default(),
            before: Break::None,
            sections: 0,
            length: 0,
        };
        flow.blocks(body, 0);
        let mut story = flow.story;
        story.footnotes = flow.notes;
        story
    }

    /// The footnotes, which are written one after the other as one text.
    fn notes(&self, storage: El<'_>, depth: usize) -> Vec<Story> {
        let mut notes: Vec<Story> = Vec::new();
        for paragraph in self.story(storage, depth).paragraphs {
            let starts = paragraph
                .inlines
                .iter()
                .any(|inline| matches!(inline, Inline::Mark(_)));
            if starts || notes.is_empty() {
                notes.push(Story::default());
            }
            if let Some(note) = notes.last_mut() {
                note.paragraphs.push(paragraph);
            }
        }
        // The text ends with an empty paragraph that is no note's.
        if let Some(last) = notes.last_mut()
            && last.paragraphs.len() > 1
            && last.paragraphs.last().is_some_and(|p| p.text.is_empty())
        {
            last.paragraphs.pop();
        }
        notes
    }

    /// The text box of a shape: `layout` is its layout style.
    pub fn text_box(&self, layout: &Style<'_>, story: Story) -> TextBox {
        let mut made = TextBox {
            story,
            ..TextBox::default()
        };
        made.anchor = anchor(layout);
        made.insets = padding(layout);
        made.shrink = layout.flag("shrinkTextToFit").unwrap_or(false);
        made.columns = columns(layout);
        made
    }
}

pub fn anchor(layout: &Style<'_>) -> Anchor {
    match layout.number("verticalAlignment").unwrap_or(0.0) as i32 {
        1 => Anchor::Middle,
        2 => Anchor::Bottom,
        _ => Anchor::Top,
    }
}

pub fn padding(layout: &Style<'_>) -> [f32; 4] {
    let padding = layout.get("padding");
    ["left", "top", "right", "bottom"].map(|side| {
        let side = padding.and_then(|padding| padding.float(side));
        side.unwrap_or(0.0).clamp(0.0, 1e4)
    })
}

/// How letters look at one place.
#[derive(Clone)]
struct Now {
    style: Arc<CharStyle>,
}

struct Flow<'f> {
    file: &'f File,
    sheet: Option<usize>,
    depth: usize,
    notes: Vec<Story>,
    story: Story,
    counters: Counters,
    before: Break,
    sections: usize,
    length: usize,
}

impl Flow<'_> {
    fn blocks(&mut self, holder: El<'_>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for block in holder.children() {
            match block.name() {
                "p" => self.paragraph(block),
                "section" => {
                    self.before = Break::Section(self.sections);
                    self.sections += 1;
                    self.blocks(block, depth + 1);
                }
                "br" | "insertion-point" => {}
                "pgbr" => self.before = Break::Page,
                _ => self.blocks(block, depth + 1),
            }
        }
    }

    fn paragraph(&mut self, block: El<'_>) {
        let file = self.file;
        let tree = &file.tree;
        let style = block
            .attr("style")
            .and_then(|name| tree.style(name, self.sheet, None));
        let (para, lead) = file.paragraph_style(style);
        let level = block.count("list-level").unwrap_or(0).min(8) as usize;
        let mut made = Paragraph {
            text: String::new(),
            runs: Vec::new(),
            inlines: Vec::new(),
            style: para,
            lead: Arc::clone(&lead),
            level,
            label: None,
            before: std::mem::take(&mut self.before),
        };
        self.inline(block, &Now { style: lead }, &mut made, 0);
        let letters = made.runs.first().map_or(&made.lead, |run| &run.1);
        let list = Style::of(style).style("listStyle").unwrap_or_default();
        made.label = label(&list, level, letters, &mut self.counters);
        self.story.paragraphs.push(made);
    }

    fn write(&mut self, text: &str, now: &Now, into: &mut Paragraph) {
        self.length = self.length.saturating_add(text.len());
        if text.is_empty() || self.length > MAX_CHARACTERS {
            return;
        }
        into.text.push_str(text);
        match into.runs.last_mut() {
            Some(last) if last.1 == now.style => last.0 = into.text.len(),
            _ => into.runs.push((into.text.len(), Arc::clone(&now.style))),
        }
    }

    fn object(&mut self, inline: Inline, now: &Now, into: &mut Paragraph) {
        let before = into.text.len();
        self.write(OBJECT.encode_utf8(&mut [0; 4]), now, into);
        if into.text.len() > before {
            into.inlines.push(inline);
        }
    }

    fn inline(&mut self, holder: El<'_>, now: &Now, into: &mut Paragraph, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for node in holder.nodes() {
            match node.name() {
                "" => {
                    let plain: String = node
                        .text()
                        .chars()
                        .filter_map(|c| match c {
                            '\n' | '\r' => Some(' '),
                            '\u{2028}' => Some('\n'),
                            OBJECT => None,
                            c if c.is_control() => None,
                            c => Some(c),
                        })
                        .collect();
                    self.write(&plain, now, into);
                }
                "span" => {
                    let style = node
                        .attr("style")
                        .and_then(|name| self.file.tree.style(name, self.sheet, None));
                    let mut next = now.clone();
                    if style.is_some() {
                        let made = letters(&Style::of(style), (*now.style).clone());
                        next.style = Arc::new(made);
                    }
                    self.inline(node, &next, into, depth + 1);
                }
                "link" => {
                    let mut next = now.clone();
                    let address = node.attr("href").filter(|address| !address.is_empty());
                    if let Some(address) = address {
                        Arc::make_mut(&mut next.style).link = Some(address.into());
                    }
                    self.inline(node, &next, into, depth + 1);
                }
                "tab" => self.write("\t", now, into),
                "lnbr" => self.write("\n", now, into),
                "pgbr" => self.before = Break::Page,
                "colbr" | "contentbr" => self.before = Break::Column,
                "page-number" => {
                    let format = node.attr("format").and_then(numbering);
                    self.object(Inline::PageNumber(format), now, into);
                }
                "page-count" => self.object(Inline::PageCount, now, into),
                "footnote" => {
                    let note = self.story.footnotes.len();
                    // Counted here; the notes themselves are put in later.
                    self.story.footnotes.push(Story::default());
                    let mark = node.attr("mark").or_else(|| node.attr("autonumber"));
                    let mark = mark.map_or_else(|| (note + 1).to_string(), str::to_owned);
                    self.object(Inline::Footnote { mark, note }, now, into);
                }
                "footnote-mark" => {
                    let mark = node.attr("mark").unwrap_or("").to_owned();
                    self.object(Inline::Mark(mark), now, into);
                }
                "attachment" | "attachment-ref" => {
                    let holder = node.follow();
                    let drawable = holder
                        .children()
                        .find_map(|child| self.file.drawable(child, self.depth + 1));
                    if let Some(drawable) = drawable {
                        self.object(Inline::Object(Arc::new(drawable)), now, into);
                    }
                }
                "date-time" if node.first().is_none() => {
                    let shown = node.attr("value").or_else(|| node.attr("val"));
                    self.write(shown.unwrap_or(""), now, into);
                }
                // What tracked changes took out.
                "deleted" | "deletion" => {}
                _ => self.inline(node, now, into, depth + 1),
            }
        }
    }
}
