//! Text and its styles (the `TSWP` messages).

use std::sync::Arc;

use super::{Reader, look};
use crate::lists::{Around, Counters, Numbering};
use crate::model::{
    Align, Anchor, Break, Caps, CharStyle, Columns, Drawable, Frame, Inline, Label, LabelKind,
    OBJECT, ParaStyle, Paragraph, Script, Spacing, Story, TabKind, TextBox,
};
use crate::wire::Msg;

const MAX_CHARACTERS: usize = 64 << 20;
const MAX_PARAGRAPHS: usize = 4 << 20;

/// What `TSWP.CharacterStylePropertiesArchive` says, over `style`.
fn apply_character(style: &mut CharStyle, props: Msg<'_>) {
    if let Some(size) = props.float(3).filter(|size| *size > 0.0) {
        style.size = size.clamp(0.5, 2000.0);
    }
    if let Some(font) = props.text(5).filter(|font| !font.is_empty()) {
        style.font = font.into();
    }
    style.bold = props.flag(1).unwrap_or(style.bold);
    style.italic = props.flag(2).unwrap_or(style.italic);
    if let Some(color) = props.get(7).filter(|c| !c.is_empty()) {
        style.color = look::color(color);
    }
    if let Some(script) = props.int(10) {
        style.script = match script {
            1 => Script::Super,
            2 => Script::Sub,
            _ => Script::None,
        };
    }
    if let Some(lines) = props.int(11) {
        style.underline = lines.min(2) as u8;
    }
    if let Some(lines) = props.int(12) {
        style.strike = lines > 0;
    }
    if let Some(caps) = props.int(13) {
        style.caps = match caps {
            1 => Caps::All,
            2 => Caps::Small,
            3 => Caps::Title,
            _ => Caps::None,
        };
    }
    style.shift = props.float(14).unwrap_or(style.shift);
    style.tracking = props.float(27).unwrap_or(style.tracking);
    if let Some(color) = props.get(26) {
        style.highlight = look::some_color(color);
    }
    // Newer files give letters a fill, which may be more than a color.
    if let Some(fill) = props.get(46) {
        let ramp = || fill.msg(2).all(2).next().and_then(|stop| stop.get(1));
        if let Some(color) = fill.get(1).or_else(ramp).filter(|c| !c.is_empty()) {
            style.color = look::color(color);
        }
    }
}

/// What `TSWP.ParagraphStylePropertiesArchive` says, over `style`.
fn apply_paragraph(style: &mut ParaStyle, props: Msg<'_>) {
    if let Some(align) = props.int(1) {
        style.align = match align {
            0 => Align::Left,
            1 => Align::Right,
            2 => Align::Center,
            3 => Align::Justify,
            _ => Align::Natural,
        };
    }
    let number = |field: u32, old: f32| props.float(field).unwrap_or(old).clamp(-1e5, 1e5);
    style.default_tab = number(4, style.default_tab);
    style.first = number(7, style.first);
    style.left = number(11, style.left);
    style.right = number(19, style.right);
    style.after = number(20, style.after);
    style.before = number(21, style.before);
    if let Some(fill) = props.get(6) {
        style.fill = look::some_color(fill);
    }
    style.keep_lines = props.flag(9).unwrap_or(style.keep_lines);
    style.keep_next = props.flag(10).unwrap_or(style.keep_next);
    style.page_break = props.flag(14).unwrap_or(style.page_break);
    style.widows = props.flag(26).unwrap_or(style.widows);
    if let Some(spacing) = props.get(13) {
        let amount = spacing.float(2).unwrap_or(1.0).clamp(0.0, 10_000.0);
        style.spacing = match spacing.int(1) {
            Some(1) => Spacing::AtLeast(amount),
            Some(2) => Spacing::Exactly(amount),
            Some(3) => Spacing::AtMost(amount),
            Some(4) => Spacing::Between(amount),
            _ => Spacing::Lines(amount),
        };
    }
    if let Some(borders) = props.int(15) {
        style.borders = borders.min(4) as u8;
    }
    if let Some(offset) = props.get(17) {
        style.rule_offset = look::point(offset).y.clamp(-1e4, 1e4);
    }
    if let Some(stroke) = props.get(32) {
        style.rule = look::stroke(stroke);
    }
    if let Some(level) = props.int(41) {
        style.outline = level.min(9) as u8;
    }
    if let Some(tabs) = props.get(25) {
        style.tabs = tabs
            .all(1)
            .take(100)
            .filter_map(|tab| {
                let kind = match tab.int(2) {
                    Some(1) => TabKind::Center,
                    Some(2) => TabKind::Right,
                    Some(3) => TabKind::Decimal,
                    _ => TabKind::Left,
                };
                Some((tab.float(1)?, kind))
            })
            .collect();
    }
}

/// Rows of `TSWP.ObjectAttributeTable`, asked about in order of the text.
struct Runs {
    rows: Vec<(u32, Option<u64>)>,
    next: usize,
    now: Option<u64>,
}

impl Runs {
    fn read(storage: Msg<'_>, field: u32) -> Self {
        let mut rows: Vec<(u32, Option<u64>)> = storage
            .msg(field)
            .all(1)
            .map(|row| (row.small(1).unwrap_or(0), row.id(2)))
            .collect();
        rows.sort_by_key(|row| row.0);
        Self {
            rows,
            next: 0,
            now: None,
        }
    }

    /// The same, where a row that names nothing means what the last one did.
    fn read_on(storage: Msg<'_>, field: u32) -> Self {
        let mut runs = Self::read(storage, field);
        let mut last = None;
        for row in &mut runs.rows {
            row.1 = row.1.or(last);
            last = row.1;
        }
        runs
    }

    /// What holds at `at`, and whether a row starts there.
    fn at(&mut self, at: u32) -> (Option<u64>, bool) {
        let mut starts = false;
        while let Some(&(from, id)) = self.rows.get(self.next)
            && from <= at
        {
            self.now = id;
            starts = from == at;
            self.next += 1;
        }
        (self.now, starts)
    }

    /// Where the next row starts.
    fn end(&self) -> u32 {
        self.rows.get(self.next).map_or(u32::MAX, |row| row.0)
    }
}

/// The numbers beside paragraphs: `(from, first, second)`.
fn numbers(storage: Msg<'_>, field: u32) -> Vec<(u32, u32, u32)> {
    let mut rows: Vec<(u32, u32, u32)> = storage
        .msg(field)
        .all(1)
        .map(|row| {
            (
                row.small(1).unwrap_or(0),
                row.small(2).unwrap_or(0),
                row.small(3).unwrap_or(0),
            )
        })
        .collect();
    rows.sort_by_key(|row| row.0);
    rows
}

fn number_at(rows: &[(u32, u32, u32)], at: u32) -> Option<&(u32, u32, u32)> {
    rows.partition_point(|row| row.0 <= at)
        .checked_sub(1)
        .and_then(|index| rows.get(index))
}

/// A list style's labels, for nine levels.
#[derive(Debug, Default)]
pub struct ListStyle {
    kinds: Vec<u64>,
    text_indents: Vec<f32>,
    label_indents: Vec<f32>,
    /// Scale and offset, and whether the scale is of the text's size.
    geometries: Vec<(f32, f32, bool)>,
    numbers: Vec<u64>,
    tiered: Vec<u64>,
    strings: Vec<String>,
    pictures: Vec<Option<u64>>,
    color: Option<crate::model::Color>,
}

pub fn numbering(kind: u64) -> (Numbering, Around) {
    let numbering = match kind / 3 {
        0 => Numbering::Decimal,
        1 => Numbering::RomanUpper,
        2 => Numbering::RomanLower,
        3 => Numbering::LetterUpper,
        4 => Numbering::LetterLower,
        _ => Numbering::Decimal,
    };
    let around = match kind % 3 {
        0 => Around::Period,
        1 => Around::Both,
        _ => Around::Right,
    };
    (numbering, around)
}

impl Reader {
    /// The styles `id` builds on and itself, the most general first. `to`
    /// leads from an object to its `TSS.StyleArchive`.
    pub fn chain(&self, id: Option<u64>, to: &[u32]) -> Vec<crate::objects::Object> {
        let mut chain = Vec::new();
        let mut next = id;
        while let Some(object) = next.and_then(|id| self.objects.get(id)) {
            next = object.msg().at(to).id(3);
            chain.push(object);
            if chain.len() >= 64 {
                break;
            }
        }
        chain.reverse();
        chain
    }

    /// A paragraph style and the letters it asks for.
    pub fn paragraph_style(&self, id: Option<u64>) -> (Arc<ParaStyle>, Arc<CharStyle>) {
        let Some(key) = id else {
            return Default::default();
        };
        if let Some(known) = self.caches().paragraphs.get(&key) {
            return known.clone();
        }
        let mut paragraph = ParaStyle::default();
        let mut character = CharStyle::default();
        for object in self.chain(id, &[1]) {
            apply_character(&mut character, object.msg().msg(11));
            apply_paragraph(&mut paragraph, object.msg().msg(12));
        }
        let made = (Arc::new(paragraph), Arc::new(character));
        self.caches().paragraphs.insert(key, made.clone());
        made
    }

    /// The letters of a character style in a paragraph of style `base`.
    fn character_style(
        &self,
        id: Option<u64>,
        base: (Option<u64>, &Arc<CharStyle>),
        link: Option<&Arc<str>>,
    ) -> Arc<CharStyle> {
        let mut style = Arc::clone(base.1);
        if id.is_some() {
            let key = (base.0, id);
            let known = self.caches().characters.get(&key).cloned();
            style = known.unwrap_or_else(|| {
                let mut made = (**base.1).clone();
                for object in self.chain(id, &[1]) {
                    apply_character(&mut made, object.msg().msg(11));
                }
                let made = Arc::new(made);
                self.caches().characters.insert(key, Arc::clone(&made));
                made
            });
        }
        if let Some(link) = link {
            Arc::make_mut(&mut style).link = Some(Arc::clone(link));
        }
        style
    }

    fn list_style(&self, id: Option<u64>) -> Arc<ListStyle> {
        let Some(key) = id else {
            return Arc::default();
        };
        if let Some(known) = self.caches().lists.get(&key) {
            return Arc::clone(known);
        }
        let mut style = ListStyle::default();
        for object in self.chain(id, &[1]) {
            let msg = object.msg();
            let set = |field: u32, slot: &mut Vec<u64>| {
                let found = msg.ints(field);
                if !found.is_empty() {
                    *slot = found;
                }
            };
            set(11, &mut style.kinds);
            set(15, &mut style.numbers);
            set(25, &mut style.tiered);
            for (field, slot) in [
                (12, &mut style.text_indents),
                (13, &mut style.label_indents),
            ] {
                let found = msg.floats(field);
                if !found.is_empty() {
                    *slot = found;
                }
            }
            if msg.get(14).is_some() {
                style.geometries = msg
                    .all(14)
                    .map(|g| {
                        (
                            g.float(1).unwrap_or(1.0),
                            g.float(2).unwrap_or(0.0),
                            g.flag(3).unwrap_or(true),
                        )
                    })
                    .collect();
            }
            if msg.get(16).is_some() {
                style.strings = msg.texts(16).map(str::to_owned).collect();
            }
            if msg.get(17).is_some() {
                style.pictures = msg
                    .all(17)
                    .map(|picture| picture.id(3).or_else(|| picture.id(1)))
                    .collect();
            }
            if let Some(color) = msg.get(21) {
                style.color = look::some_color(color);
            }
        }
        let style = Arc::new(style);
        self.caches().lists.insert(key, Arc::clone(&style));
        style
    }

    fn label(
        &self,
        list: &ListStyle,
        level: usize,
        size: f32,
        start: Option<u32>,
        counters: &mut Counters,
    ) -> Option<Label> {
        let kind = match list.kinds.get(level) {
            Some(1) => {
                counters.skip(level);
                let picture = list.pictures.get(level).copied().flatten();
                match picture.and_then(|id| self.objects.data_name(id)) {
                    Some(name) => LabelKind::Picture(name),
                    None => LabelKind::Text("•".into()),
                }
            }
            Some(2) => {
                counters.skip(level);
                LabelKind::Text(list.strings.get(level)?.clone())
            }
            Some(3) => {
                counters.next(level, start);
                let (digits, around) = numbering(list.numbers.get(level).copied().unwrap_or(0));
                let tiered = list.tiered.get(level).is_some_and(|flag| *flag != 0);
                LabelKind::Text(counters.label(level, digits, around, tiered))
            }
            _ => {
                counters.clear();
                return None;
            }
        };
        let (scale, offset, with_text) = list
            .geometries
            .get(level)
            .copied()
            .unwrap_or((1.0, 0.0, true));
        let at = list.label_indents.get(level).copied().unwrap_or(0.0);
        let hang = list.text_indents.get(level).copied().unwrap_or(0.0);
        let hang = if with_text { hang * size } else { hang };
        Some(Label {
            kind,
            scale: scale.clamp(0.01, 100.0),
            raise: (offset / size.max(1.0)).clamp(-10.0, 10.0),
            at: at.clamp(-1e4, 1e4),
            text_at: (at + hang).clamp(-1e4, 1e4),
            color: list.color,
            font: None,
        })
    }

    /// The text of a `TSWP.StorageArchive`.
    pub fn story(&self, id: Option<u64>, depth: usize) -> Story {
        let Some(object) = self.objects.of(id, &[2001, 2005]).filter(|_| depth < 12) else {
            return Story::default();
        };
        let storage = object.msg();
        let mut text = String::new();
        for part in storage.texts(3) {
            if text.len() + part.len() > MAX_CHARACTERS {
                break;
            }
            text.push_str(part);
        }
        let mut flow = Flow {
            reader: self,
            depth,
            paragraph_styles: Runs::read_on(storage, 5),
            levels: numbers(storage, 6),
            lists: Runs::read_on(storage, 7),
            characters: Runs::read(storage, 8),
            attachments: Runs::read(storage, 9),
            fields: Runs::read(storage, 10),
            starts: numbers(storage, 14),
            notes: Runs::read(storage, 16),
            sections: Runs::read(storage, 17),
            counters: Counters::default(),
            story: Story::default(),
            section: None,
        };
        flow.run(&text);
        flow.story
    }

    /// The object an attachment shows.
    fn attachment(&self, id: u64, depth: usize, note: usize) -> Option<Inline> {
        let object = self.objects.get(id)?;
        let msg = object.msg();
        match object.kind {
            2043 => Some(match msg.int(2) {
                Some(1) => Inline::PageCount,
                _ => Inline::PageNumber(None),
            }),
            2003 => {
                let drawable = self.drawable(msg.id(1), depth + 1)?;
                if self.is_in_line(msg.id(1)) {
                    return Some(Inline::Object(Arc::new(drawable)));
                }
                let place = |field: u32, usual: f32| {
                    msg.float(field)
                        .filter(|at| at.is_finite())
                        .unwrap_or(usual)
                };
                let moved = Drawable {
                    frame: Frame {
                        x: place(3, 0.0),
                        y: place(5, 0.0),
                        ..drawable.frame
                    },
                    ..drawable
                };
                Some(Inline::Floating {
                    object: Arc::new(moved),
                    page_x: msg.int(2) == Some(1),
                    page_y: msg.int(4) == Some(1),
                })
            }
            2008 => Some(Inline::Footnote {
                mark: (note + 1).to_string(),
                note,
            }),
            _ => None,
        }
    }

    /// The text box of a shape: `style` is its `TSWP.ShapeStyleArchive`.
    pub fn text_box(&self, style: Option<u64>, story: Story) -> TextBox {
        let mut made = TextBox {
            story,
            ..TextBox::default()
        };
        for object in self.chain(style, &[1, 1]) {
            if object.kind != 2025 {
                continue;
            }
            let props = object.msg().msg(11);
            made.shrink = props.flag(1).unwrap_or(made.shrink);
            if let Some(anchor) = props.int(2) {
                made.anchor = anchor_of(anchor);
            }
            if let Some(columns) = props.get(4) {
                made.columns = columns_of(columns);
            }
            if let Some(padding) = props.get(6) {
                made.insets = padding_of(padding);
            }
        }
        made
    }
}

pub fn anchor_of(kind: u64) -> Anchor {
    match kind {
        1 => Anchor::Middle,
        2 => Anchor::Bottom,
        _ => Anchor::Top,
    }
}

pub fn padding_of(msg: Msg<'_>) -> [f32; 4] {
    [1, 2, 3, 4].map(|side| msg.float(side).unwrap_or(0.0).clamp(0.0, 1e4))
}

pub fn columns_of(msg: Msg<'_>) -> Columns {
    if let Some(equal) = msg.get(1) {
        return Columns {
            count: equal.small(1).unwrap_or(1).clamp(1, 20),
            gap: equal.float(2).unwrap_or(36.0).clamp(0.0, 1e4),
        };
    }
    let others = msg.msg(2);
    let count = others.all(2).count().min(19) as u32 + 1;
    let gap = others.all(2).next().and_then(|c| c.float(1));
    Columns {
        count,
        gap: gap.unwrap_or(36.0).clamp(0.0, 1e4),
    }
}

/// A story being read.
struct Flow<'r> {
    reader: &'r Reader,
    depth: usize,
    paragraph_styles: Runs,
    levels: Vec<(u32, u32, u32)>,
    lists: Runs,
    characters: Runs,
    attachments: Runs,
    fields: Runs,
    starts: Vec<(u32, u32, u32)>,
    notes: Runs,
    sections: Runs,
    counters: Counters,
    story: Story,
    section: Option<usize>,
}

impl Flow<'_> {
    fn run(&mut self, text: &str) {
        let mut at = 0u32;
        let mut before = Break::None;
        for piece in text.split_inclusive(['\n', '\u{2029}', '\u{4}', '\u{5}', '\u{e}', '\u{c}']) {
            if self.story.paragraphs.len() >= MAX_PARAGRAPHS {
                return;
            }
            let length = piece.encode_utf16().count() as u32;
            let last = piece.chars().next_back().unwrap_or('\n');
            let ends = matches!(last, '\n' | '\u{2029}');
            let body =
                piece.trim_end_matches(['\n', '\u{2029}', '\u{4}', '\u{5}', '\u{e}', '\u{c}']);
            if !body.is_empty() || ends {
                self.paragraph(body, at, before);
                before = Break::None;
            }
            match last {
                '\u{5}' | '\u{c}' => before = Break::Page,
                '\u{e}' => before = Break::Column,
                _ => {}
            }
            at = at.saturating_add(length);
        }
        // Text that ends with a new line has one more, empty, paragraph.
        if text.is_empty() || text.ends_with(['\n', '\u{2029}']) {
            self.paragraph("", at, before);
        }
    }

    fn paragraph(&mut self, body: &str, from: u32, mut before: Break) {
        let reader = self.reader;
        let (style_id, _) = self.paragraph_styles.at(from);
        let (style, lead) = reader.paragraph_style(style_id);
        if self.sections.at(from).0.is_some() {
            let number = self.sections.next - 1;
            if self.section != Some(number) {
                self.section = Some(number);
                before = Break::Section(number);
            }
        }
        let level = number_at(&self.levels, from).map_or(0, |row| row.1.min(8) as usize);
        let start = number_at(&self.starts, from)
            .filter(|row| row.0 == from && row.1 > 0)
            .map(|row| row.1);

        let mut paragraph = Paragraph {
            text: String::with_capacity(body.len()),
            runs: Vec::new(),
            inlines: Vec::new(),
            style,
            lead: Arc::clone(&lead),
            level,
            label: None,
            before,
        };
        let mut at = from;
        let mut link: Option<Arc<str>> = None;
        let mut until = 0u32;
        let mut now: Option<Arc<CharStyle>> = None;
        let base = (style_id, &lead);
        for character in body.chars() {
            if at >= until || now.is_none() {
                let (field, _) = self.fields.at(at);
                link = field.and_then(|id| reader.link(id));
                let (run, _) = self.characters.at(at);
                let next = reader.character_style(run, base, link.as_ref());
                until = self.fields.end().min(self.characters.end());
                if let Some(old) = now.replace(Arc::clone(&next))
                    && old != next
                    && !paragraph.text.is_empty()
                {
                    paragraph.runs.push((paragraph.text.len(), old));
                }
            }
            match character {
                OBJECT => {
                    let (object, here) = self.attachments.at(at);
                    let (note, noted) = self.notes.at(at);
                    let id = object.filter(|_| here).or(note.filter(|_| noted));
                    let count = self.story.footnotes.len();
                    if let Some(inline) = id.and_then(|id| reader.attachment(id, self.depth, count))
                    {
                        if matches!(inline, Inline::Footnote { .. }) {
                            let story = id.map(|id| self.note(id)).unwrap_or_default();
                            self.story.footnotes.push(story);
                        }
                        paragraph.text.push(OBJECT);
                        paragraph.inlines.push(inline);
                    }
                }
                '\u{2028}' => paragraph.text.push('\n'),
                '\t' => paragraph.text.push('\t'),
                c if c.is_control() => {}
                c => paragraph.text.push(c),
            }
            at = at.saturating_add(character.len_utf16() as u32);
        }
        let _ = link;
        if let Some(style) = now {
            paragraph.runs.push((paragraph.text.len(), style));
        }
        let list = reader.list_style(self.lists.at(from).0);
        let size = paragraph
            .runs
            .first()
            .map_or(paragraph.lead.size, |run| run.1.size);
        paragraph.label = reader.label(&list, level, size, start, &mut self.counters);
        self.story.paragraphs.push(paragraph);
    }

    /// The text of the footnote a reference leads to, its mark first.
    fn note(&self, reference: u64) -> Story {
        let Some(object) = self.reader.objects.get(reference) else {
            return Story::default();
        };
        let msg = object.msg();
        let storage = [2, 1, 3]
            .into_iter()
            .filter_map(|field| msg.id(field))
            .find(|id| self.reader.objects.of(Some(*id), &[2001]).is_some());
        let mut story = self.reader.story(storage, self.depth + 1);
        let mark = (self.story.footnotes.len() + 1).to_string();
        if let Some(first) = story.paragraphs.first_mut()
            && !first.text.starts_with(OBJECT)
        {
            first.text.insert_str(0, &format!("{OBJECT} "));
            for run in &mut first.runs {
                run.0 += OBJECT.len_utf8() + 1;
            }
            first.inlines.insert(0, Inline::Mark(mark));
        }
        story
    }
}

impl Reader {
    /// Where a smart field leads, if it is a link.
    fn link(&self, id: u64) -> Option<Arc<str>> {
        let object = self.objects.get(id)?;
        if object.kind != 2032 {
            return None;
        }
        object
            .msg()
            .text(2)
            .filter(|address| !address.is_empty())
            .map(Arc::from)
    }
}
