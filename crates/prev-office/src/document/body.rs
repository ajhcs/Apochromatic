//! Turns the events of `document.xml` (or a header, a note, a text box) into
//! paragraphs and tables, one block at a time. Tracked changes are read as
//! accepted, comments are skipped and `mc:AlternateContent` takes the choice
//! this reader understands.

use std::sync::Arc;

use super::drawing::{self, Drawing};
use super::model::*;
use super::numbering::Numbering;
use super::props::*;
use super::shared::PartText;
use super::styles::{Flat, Format, Part, Styles};
use super::xml::{Event, Reader, Tag, unescape};
use super::{math, vml};
use crate::color::Palette;
use crate::package::{self, Related};
use crate::types::Color;

const MAX_DEPTH: u8 = 8;
const MAX_ROWS: u32 = 1_000_000;
/// Word itself stops at 63.
pub const MAX_COLUMNS: usize = 512;
const MAX_TEXT: usize = 8 << 20;
/// Links, controls and changes inside each other in one paragraph.
const MAX_NESTED: u32 = 64;

pub struct Env<'a> {
    pub styles: &'a Styles,
    pub numbering: &'a Numbering,
    pub theme: &'a Palette,
    /// The part being read.
    pub part: &'a Arc<PartText>,
    pub cell: Option<&'a Format>,
    pub depth: u8,
}

impl Env<'_> {
    fn nested<'b>(&'b self, cell: Option<&'b Format>) -> Env<'b> {
        Env {
            styles: self.styles,
            numbering: self.numbering,
            theme: self.theme,
            part: self.part,
            cell,
            depth: self.depth + 1,
        }
    }

    /// The same for another part: a header, or the notes.
    pub fn of_part<'b>(&'b self, part: &'b Arc<PartText>) -> Env<'b> {
        Env {
            part,
            cell: None,
            depth: 0,
            ..*self
        }
    }
}

/// What the body's top level holds: a block, or a table of which only the
/// head is read, so its rows can be taken one at a time.
pub enum TopItem {
    Block(Block),
    Table(Box<TableHead>),
}

/// The next block of the body or of a container, or `None` at its end.
pub fn next_block(reader: &mut Reader<'_>, env: &Env<'_>) -> Option<Block> {
    match next_item(reader, env, false)? {
        TopItem::Block(block) => Some(block),
        TopItem::Table(_) => None,
    }
}

/// Like [`next_block`] for the body, which reads only the head of a table.
pub fn next_top(reader: &mut Reader<'_>, env: &Env<'_>) -> Option<TopItem> {
    next_item(reader, env, true)
}

fn next_item(reader: &mut Reader<'_>, env: &Env<'_>, top: bool) -> Option<TopItem> {
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "p" => return Some(TopItem::Block(Block::Para(whole_para(reader, env)))),
                "tbl" => {
                    if env.depth >= MAX_DEPTH {
                        reader.skip();
                        continue;
                    }
                    if top {
                        return Some(TopItem::Table(Box::new(parse_table_head(reader, env))));
                    }
                    return Some(TopItem::Block(Block::Table(Box::new(parse_table(
                        reader, env,
                    )))));
                }
                "AlternateContent" => {
                    enter_alternate(reader);
                }
                "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" | "smartTag" | "body"
                | "document" | "hdr" | "ftr" => {}
                _ => reader.skip(),
            },
            // `<w:p/>` is a paragraph with nothing in it.
            Event::Empty(tag) if tag.local() == "p" => {
                let mut nothing = Reader::new("</w:p>");
                return Some(TopItem::Block(Block::Para(parse_para(&mut nothing, env).0)));
            }
            Event::Empty(_) | Event::Text(_) => {}
            // The end of a transparent wrapper reads like the end of the
            // container; the caller ends at its own named end tag.
            Event::End(name) => {
                let local = name.rsplit(':').next().unwrap_or(name);
                if !matches!(
                    local,
                    "sdt"
                        | "sdtContent"
                        | "customXml"
                        | "AlternateContent"
                        | "Choice"
                        | "Fallback"
                        | "ins"
                        | "moveTo"
                        | "smartTag"
                ) {
                    return None;
                }
            }
            Event::Eof => return None,
        }
    }
}

/// Moves into the branch of an `mc:AlternateContent` to read: the first
/// choice that needs nothing unknown here, or else the fallback. False when
/// there is none, and the reader is then past all of it.
fn enter_alternate(reader: &mut Reader<'_>) -> bool {
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "Choice" if tag.attr("Requires").is_none_or(|names| known(&names)) => return true,
                "Fallback" => return true,
                _ => reader.skip(),
            },
            Event::End(_) | Event::Eof => return false,
            _ => {}
        }
    }
}

/// Whether everything a choice requires can be read here. What Word adds to
/// text and shapes is; ink, 3D models and the newer charts come with a
/// picture as their fallback.
fn known(names: &str) -> bool {
    names.split_whitespace().all(|name| {
        matches!(
            name,
            "wps" | "wpg" | "wpc" | "wp14" | "wne" | "a14" | "c14" | "v" | "o"
        ) || name.starts_with("w14")
            || name.starts_with("w15")
            || name.starts_with("w16")
    })
}

/// Reads a paragraph, and those that follow it as long as the mark between
/// them is deleted by a tracked change: they are one once it is accepted.
fn whole_para(reader: &mut Reader<'_>, env: &Env<'_>) -> Para {
    let (mut para, mut joins) = parse_para(reader, env);
    while joins && para.section.is_none() && para.text.len() < MAX_TEXT {
        let before = reader.position();
        let Some(next) = para_after(reader, env) else {
            *reader = Reader::from(reader.text(), before);
            break;
        };
        joins = next.1;
        para = joined(para, next.0);
    }
    para
}

/// The paragraph that comes directly after the one just read.
fn para_after(reader: &mut Reader<'_>, env: &Env<'_>) -> Option<(Para, bool)> {
    loop {
        match reader.next() {
            Event::Start(tag) if tag.local() == "p" => return Some(parse_para(reader, env)),
            Event::Empty(tag) if tag.local() == "p" => {
                return Some(parse_para(&mut Reader::new("</w:p>"), env));
            }
            Event::Empty(_) | Event::Text(_) => {}
            _ => return None,
        }
    }
}

/// `first` with `last` after it, which keeps its own properties.
fn joined(mut first: Para, mut last: Para) -> Para {
    let text = first.text.len() as u32;
    let styles = first.styles.len() as u32;
    for span in &mut last.spans {
        span.start += text;
        span.end += text;
        span.style += styles;
    }
    for (start, end, _) in &mut last.links {
        *start += text;
        *end += text;
    }
    for guide in &mut last.guides {
        guide.start += text;
        guide.end += text;
    }
    for (at, _) in &mut last.bookmarks {
        *at += text;
    }
    first.text.push_str(&last.text);
    first.spans.append(&mut last.spans);
    first.styles.append(&mut last.styles);
    first.objects.append(&mut last.objects);
    first.floats.append(&mut last.floats);
    first.links.append(&mut last.links);
    first.bookmarks.append(&mut last.bookmarks);
    Para {
        guides: first.guides.into_iter().chain(last.guides).collect(),
        props: last.props,
        section: last.section,
        mark: last.mark + styles,
        ..first
    }
}

/// All the blocks up to the end of the container whose start was just read.
pub fn blocks(reader: &mut Reader<'_>, env: &Env<'_>) -> Vec<Block> {
    let mut out = Vec::new();
    while let Some(block) = next_block(reader, env) {
        out.push(block);
        if out.len() > 100_000 {
            break;
        }
    }
    out
}

fn make_style(rpr: &RPr) -> RunStyle {
    let default = || -> Name { Arc::from("Times New Roman") };
    let latin = rpr.fonts[0].clone().or_else(|| rpr.fonts[1].clone());
    let high = rpr.fonts[1].clone().or_else(|| rpr.fonts[0].clone());
    let fonts = [
        latin.clone().unwrap_or_else(default),
        high.unwrap_or_else(default),
        rpr.fonts[2]
            .clone()
            .or_else(|| latin.clone())
            .unwrap_or_else(default),
        rpr.fonts[3]
            .clone()
            .or_else(|| latin.clone())
            .unwrap_or_else(default),
    ];
    let size = rpr.size.unwrap_or(10.0);
    let color = |value: Option<Tinted>| match value {
        Some(Tinted::Rgb(color)) => Some(color),
        _ => None,
    };
    RunStyle {
        fonts,
        size,
        size_cs: rpr.size_cs.unwrap_or(size),
        bold: rpr.bold.unwrap_or(false),
        bold_cs: rpr.bold_cs.unwrap_or_else(|| rpr.bold.unwrap_or(false)),
        italic: rpr.italic.unwrap_or(false),
        italic_cs: rpr.italic_cs.unwrap_or_else(|| rpr.italic.unwrap_or(false)),
        caps: rpr.caps.unwrap_or(false),
        small_caps: rpr.small_caps.unwrap_or(false),
        strike: rpr.strike.unwrap_or(false),
        dstrike: rpr.dstrike.unwrap_or(false),
        hidden: rpr.vanish.unwrap_or(false),
        underline: rpr.underline.unwrap_or(Underline::None),
        underline_color: color(rpr.underline_color),
        color: color(rpr.color),
        highlight: rpr.highlight,
        shade: seen(rpr.shade),
        vert: rpr.vert.unwrap_or(0),
        spacing: rpr.spacing.unwrap_or(0.0),
        position: rpr.position.unwrap_or(0.0),
        scale: rpr.scale.unwrap_or(1.0),
        rtl: rpr.rtl.unwrap_or(false),
        force_cs: rpr.force_cs.unwrap_or(false),
        emphasis: rpr.emphasis.unwrap_or(Emphasis::None),
    }
}

fn make_props(ppr: &PPr) -> ParaProps {
    let hanging = ppr.hanging.unwrap_or(0.0);
    let first = ppr.first_line.unwrap_or(0.0);
    ParaProps {
        style: ppr.style.clone(),
        align: ppr.align.unwrap_or(Align::Start),
        ind_start: ppr.ind_start.unwrap_or(0.0),
        ind_end: ppr.ind_end.unwrap_or(0.0),
        first: first - hanging,
        before: ppr.before.unwrap_or(0.0),
        after: ppr.after.unwrap_or(0.0),
        before_auto: ppr.before_auto.unwrap_or(false),
        after_auto: ppr.after_auto.unwrap_or(false),
        line: ppr.line.unwrap_or(1.0),
        rule: ppr.line_rule.unwrap_or(LineRule::Auto),
        contextual: ppr.contextual.unwrap_or(false),
        keep_next: ppr.keep_next.unwrap_or(false),
        keep_lines: ppr.keep_lines.unwrap_or(false),
        page_break_before: ppr.page_break_before.unwrap_or(false),
        widow: ppr.widow.unwrap_or(true),
        tabs: ppr.tabs.clone(),
        shade: seen(ppr.shade),
        borders: ppr.borders,
        outline: ppr.outline,
        bidi: ppr.bidi.unwrap_or(false),
        snap: ppr.snap.unwrap_or(true),
        num: ppr.num.filter(|(id, _)| *id > 0),
        frame: ppr.frame,
        hang: ppr.hang.unwrap_or(true),
        line_numbers: !ppr.no_line_numbers.unwrap_or(false),
    }
}

#[derive(Default)]
struct Field {
    instr: String,
    in_result: bool,
    dynamic: Option<FieldKind>,
    link: Option<(u32, Link)>,
    /// For a check box in an old form.
    checked: bool,
    /// The entry picked in a list of an old form.
    choice: Option<String>,
}

struct Builder<'a, 'e> {
    env: &'e Env<'a>,
    base: Arc<Flat>,
    text: String,
    spans: Vec<Span>,
    styles: Vec<Arc<RunStyle>>,
    keys: Vec<(RPr, u32)>,
    objects: Vec<Inline>,
    floats: Vec<Float>,
    links: Vec<(u32, u32, Link)>,
    guides: Vec<Guide>,
    bookmarks: Vec<(u32, Name)>,
    fields: Vec<Field>,
    last_style: u32,
    depth: u32,
    /// The paragraph holds equations that stand by themselves.
    display: bool,
    /// The paragraph is a line of a table of contents, where Word shows links
    /// as plain text (f-office quirks.rs, `TocLinkStyle`).
    contents: bool,
    /// Word began a page with what follows when it last saved the file.
    page_began: bool,
}

impl Builder<'_, '_> {
    fn style_for(&mut self, direct: &RPr) -> u32 {
        if let Some((_, at)) = self.keys.iter().find(|(key, _)| key == direct) {
            return *at;
        }
        let mut rpr = self.base.rpr.clone();
        if let Some(style) = direct
            .style
            .as_ref()
            .filter(|id| !(self.contents && self.env.styles.is_link(id)))
            .and_then(|id| self.env.styles.character(id))
        {
            rpr.toggle_over(&style);
        }
        rpr.over(direct);
        let made = make_style(&rpr);
        let at = match self.styles.iter().position(|s| **s == made) {
            Some(same) => same,
            None => {
                self.styles.push(Arc::new(made));
                self.styles.len() - 1
            }
        } as u32;
        self.keys.push((direct.clone(), at));
        at
    }

    /// Whether text is shown now: not inside a field's instructions.
    fn shows(&self) -> bool {
        self.fields
            .iter()
            .all(|field| field.in_result && field.dynamic.is_none())
    }

    fn link(&mut self, start: u32, link: Option<Link>) {
        let end = self.text.len() as u32;
        if let Some(link) = link.filter(|_| end > start) {
            self.links.push((start, end, link));
        }
    }

    fn push(&mut self, text: &str, style: u32) {
        if text.is_empty() || !self.shows() || self.text.len() > MAX_TEXT {
            return;
        }
        let start = self.text.len() as u32;
        self.text.push_str(text);
        let end = self.text.len() as u32;
        match self.spans.last_mut() {
            Some(last) if last.style == style && last.end == start => last.end = end,
            _ => self.spans.push(Span { start, end, style }),
        }
    }

    fn object(&mut self, inline: Inline, style: u32) {
        if !self.shows() {
            return;
        }
        self.objects.push(inline);
        self.push(&OBJECT.to_string(), style);
    }
}

fn field_kind(instr: &str) -> Option<FieldKind> {
    let word = instr.split_whitespace().next()?.to_ascii_uppercase();
    match word.as_str() {
        "PAGE" => Some(FieldKind::Page),
        "NUMPAGES" => Some(FieldKind::NumPages),
        "SECTIONPAGES" => Some(FieldKind::SectionPages),
        "SECTION" => Some(FieldKind::Section),
        _ => None,
    }
}

fn hyperlink_of(instr: &str) -> Option<Link> {
    let mut words = instr.split_whitespace();
    if !words.next()?.eq_ignore_ascii_case("HYPERLINK") {
        return None;
    }
    let rest = instr.trim_start()[9..].trim();
    let quoted = |text: &str| -> Option<String> {
        let open = text.find('"')?;
        let close = text[open + 1..].find('"')?;
        Some(text[open + 1..open + 1 + close].to_string())
    };
    if let Some(at) = rest.find("\\l") {
        return quoted(&rest[at..]).map(Link::Bookmark);
    }
    quoted(rest).map(Link::External)
}

/// Reads a paragraph whose `w:p` start was just read, and says whether its
/// mark is deleted.
fn parse_para(reader: &mut Reader<'_>, env: &Env<'_>) -> (Para, bool) {
    let mut direct = PPr::default();
    let mut section = None;
    // The properties come first; read them before the style is needed.
    loop {
        let before = reader.position();
        match reader.next() {
            Event::Start(tag) if tag.local() == "pPr" => {
                let (ppr, sect) = parse_ppr(reader, env.theme);
                direct = ppr;
                section = sect;
                break;
            }
            Event::Text(_) => {}
            _ => {
                *reader = Reader::from(reader.text(), before);
                break;
            }
        }
    }
    let base = match env.cell {
        Some(cell) => Arc::new(env.styles.paragraph_in(direct.style.as_ref(), cell)),
        None => env.styles.paragraph(direct.style.as_ref()),
    };
    let mut merged = base.ppr.clone();
    let own_num = direct.num.or(merged.num);
    if let Some((id, level)) = own_num.filter(|(id, _)| *id > 0)
        && let Some(level) = env.numbering.level(id, level)
    {
        merged.over(&level.ppr);
    }
    merged.over(&direct);
    let mut props = make_props(&merged);
    let mut builder = Builder {
        env,
        base,
        text: String::new(),
        spans: Vec::new(),
        styles: Vec::new(),
        keys: Vec::new(),
        objects: Vec::new(),
        floats: Vec::new(),
        links: Vec::new(),
        guides: Vec::new(),
        bookmarks: Vec::new(),
        fields: Vec::new(),
        last_style: 0,
        depth: 0,
        display: false,
        page_began: false,
        contents: direct
            .style
            .as_ref()
            .is_some_and(|id| env.styles.is_contents(id)),
    };
    let mut mark_rpr = merged.mark.clone();
    mark_rpr.style = None;
    let mark = builder.style_for(&mark_rpr);
    paragraph_content(reader, &mut builder);
    let alone = |c: char| c == OBJECT || c == BREAK || c.is_whitespace();
    if builder.display && builder.text.chars().all(alone) {
        props.align = Align::Center;
    }
    let Builder {
        text,
        spans,
        styles,
        objects,
        floats,
        links,
        guides,
        bookmarks,
        ..
    } = builder;
    let shade = props.shade;
    let mut para = Para {
        props: Arc::new(props),
        text,
        spans,
        styles,
        objects,
        floats,
        links,
        guides: guides.into_boxed_slice(),
        bookmarks,
        section: section.map(Box::new),
        mark,
    };
    lighten(&mut para, |style| style.shade.or(shade));
    (para, direct.mark.deleted)
}

/// Whether text without a colour of its own is white on this one (f-office's
/// params.rs, `AUTO_TEXT_DARK_LUMA`).
fn dark(color: &Color) -> bool {
    0.299 * color.red + 0.587 * color.green + 0.114 * color.blue < 59.75 / 255.0
}

/// Makes text without a colour of its own white where what is behind it, by
/// its style, is dark.
fn lighten(para: &mut Para, behind: impl Fn(&RunStyle) -> Option<Color>) {
    for style in &mut para.styles {
        if style.color.is_none() && behind(style).is_some_and(|color| dark(&color)) {
            Arc::make_mut(style).color = Some(Color::WHITE);
        }
    }
}

fn lighten_blocks(blocks: &mut [Block], shade: Color) {
    for block in blocks {
        match block {
            Block::Para(para) => {
                let own = para.props.shade;
                lighten(para, |style| style.shade.or(own).or(Some(shade)));
            }
            Block::Table(table) => {
                for cell in table.rows.iter_mut().flat_map(|row| &mut row.cells) {
                    if cell.pr.shade.is_none() {
                        lighten_blocks(&mut cell.blocks, shade);
                    }
                }
            }
        }
    }
}

fn paragraph_content(reader: &mut Reader<'_>, b: &mut Builder<'_, '_>) {
    if b.depth >= MAX_NESTED {
        reader.skip();
        return;
    }
    b.depth += 1;
    loop {
        let before = reader.position();
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "r" => run(reader, b),
                "hyperlink" => {
                    let link = match tag.attr("r:id") {
                        Some(id) => match b.env.part.rels.get(&id) {
                            Some(Related::External(target)) => Some(Link::External(target.clone())),
                            _ => None,
                        },
                        None => tag.attr("anchor").map(|a| Link::Bookmark(a.into_owned())),
                    };
                    let start = b.text.len() as u32;
                    paragraph_content(reader, b);
                    b.link(start, link);
                }
                "fldSimple" => simple_field(reader, b, &tag),
                "AlternateContent" => {
                    if enter_alternate(reader) {
                        paragraph_content(reader, b);
                        reader.skip();
                    }
                }
                "ins" | "moveTo" | "smartTag" | "sdt" | "sdtContent" | "customXml" | "bdo"
                | "dir" => paragraph_content(reader, b),
                "oMath" | "oMathPara" => {
                    reader.skip();
                    equations(b, before, reader.position());
                }
                _ => {
                    bookmark(b, &tag);
                    reader.skip();
                }
            },
            Event::Empty(tag) => bookmark(b, &tag),
            Event::End(_) | Event::Eof => break,
            Event::Text(_) => {}
        }
    }
    b.depth -= 1;
}

fn bookmark(b: &mut Builder<'_, '_>, tag: &Tag<'_>) {
    if tag.local() == "bookmarkStart"
        && let Some(name) = tag.attr("name").filter(|name| *name != "_GoBack")
    {
        let at = b.text.len() as u32;
        b.bookmarks.push((at, Arc::from(name.as_ref())));
    }
}

fn simple_field(reader: &mut Reader<'_>, b: &mut Builder<'_, '_>, tag: &Tag<'_>) {
    let instr = tag.attr("instr").unwrap_or_default();
    let kind = field_kind(&instr);
    let start = b.text.len() as u32;
    b.fields.push(Field {
        in_result: true,
        dynamic: kind,
        ..Field::default()
    });
    paragraph_content(reader, b);
    b.fields.pop();
    match kind {
        Some(kind) => b.object(Inline::Field(kind), b.last_style),
        None => b.link(start, hyperlink_of(&instr)),
    }
}

/// Reads the equations between two places of the part. Each is cut where a
/// line may end.
fn equations(b: &mut Builder<'_, '_>, start: usize, end: usize) {
    let (xml, _) = b.env.part.element(start, end);
    let Some(document) = package::parse(&xml) else {
        return;
    };
    let Some(root) = document.root_element().first_element_child() else {
        return;
    };
    let display = root.tag_name().name() == "oMathPara";
    b.display |= display;
    let style = equation_style(b, &xml);
    for (n, equation) in math::read(root).into_iter().enumerate() {
        if n > 0 {
            b.push("\n", style);
        }
        let mut pieces = math::pieces(equation).into_iter().peekable();
        while let Some(node) = pieces.next() {
            let math = Inline::Math {
                node: Arc::new(node),
                display,
                more: pieces.peek().is_some(),
            };
            b.object(math, style);
        }
    }
}

/// The formatting of an equation: that of its first run.
fn equation_style(b: &mut Builder<'_, '_>, xml: &str) -> u32 {
    let mut direct = RPr::default();
    if let Some(at) = xml.find("<w:rPr>") {
        let mut reader = Reader::from(xml, at);
        if matches!(reader.next(), Event::Start(_)) {
            direct = parse_rpr(&mut reader, b.env.theme);
        }
    }
    b.style_for(&direct)
}

fn run_style(b: &mut Builder<'_, '_>, direct: &RPr, cache: &mut Option<u32>) -> u32 {
    let at = *cache.get_or_insert_with(|| b.style_for(direct));
    b.last_style = at;
    at
}

/// The text of the element whose start was just read.
fn text_of(reader: &mut Reader<'_>) -> String {
    let mut text = String::new();
    loop {
        match reader.next() {
            Event::Text(raw) => text.push_str(&unescape(raw)),
            Event::Start(_) => reader.skip(),
            Event::Empty(_) => {}
            Event::End(_) | Event::Eof => return text,
        }
    }
}

fn run(reader: &mut Reader<'_>, b: &mut Builder<'_, '_>) {
    if b.depth >= MAX_NESTED {
        reader.skip();
        return;
    }
    b.depth += 1;
    let mut direct = RPr::default();
    let mut style = None::<u32>;
    loop {
        let before = reader.position();
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "rPr" => {
                    direct = parse_rpr(reader, b.env.theme);
                    style = None;
                }
                "t" => {
                    let at = run_style(b, &direct, &mut style);
                    // Line ends in the file are spaces.
                    let text = text_of(reader)
                        .replace("\r\n", " ")
                        .replace(['\n', '\r'], " ");
                    // Without `xml:space="preserve"` Word ignores the blanks
                    // at either end.
                    if tag.attr("space").is_some_and(|value| value == "preserve") {
                        b.push(&text, at);
                    } else {
                        b.push(text.trim_matches([' ', '\t']), at);
                    }
                }
                "instrText" => {
                    let text = text_of(reader);
                    if let Some(field) = b.fields.last_mut()
                        && !field.in_result
                    {
                        field.instr.push_str(&text);
                    }
                }
                "drawing" => {
                    let at = run_style(b, &direct, &mut style);
                    reader.skip();
                    if let Some(found) = drawing::read(b.env.part, before, reader.position()) {
                        place_drawing(b, found, at);
                    }
                }
                "pict" | "object" => {
                    let at = run_style(b, &direct, &mut style);
                    reader.skip();
                    for found in vml::read(b.env.part, before, reader.position()) {
                        place_drawing(b, found, at);
                    }
                }
                "AlternateContent" => {
                    enter_alternate(reader);
                }
                "ruby" => ruby(reader, b),
                "r" => run(reader, b),
                "fldChar" => {
                    let at = run_style(b, &direct, &mut style);
                    field_char(b, &tag, at);
                    let mut form = form(reader);
                    if let Some(field) = b.fields.last_mut() {
                        field.checked |= form.checked;
                        if form.picked < form.entries.len() {
                            field.choice = Some(form.entries.swap_remove(form.picked));
                        }
                    }
                }
                _ => {
                    let at = run_style(b, &direct, &mut style);
                    single(b, &tag, &direct, at);
                    reader.skip();
                }
            },
            Event::Empty(tag) => {
                let at = run_style(b, &direct, &mut style);
                single(b, &tag, &direct, at);
            }
            Event::End(name) if name.ends_with(":r") || name == "r" => break,
            Event::End(_) | Event::Text(_) => {}
            Event::Eof => break,
        }
    }
    b.depth -= 1;
}

/// Words with their reading above them, whose `w:ruby` was just read.
fn ruby(reader: &mut Reader<'_>, b: &mut Builder<'_, '_>) {
    let mut align = GuideAlign::Center;
    let (mut size, mut raise) = (None, None);
    let mut reading = String::new();
    let mut direct = RPr::default();
    loop {
        match reader.next() {
            Event::Start(tag) | Event::Empty(tag) if tag.local() == "rubyAlign" => {
                align = match tag.attr("val").as_deref() {
                    Some("left") => GuideAlign::Left,
                    Some("right") => GuideAlign::Right,
                    Some("distributeSpace") => GuideAlign::Spaced,
                    Some("distributeLetter") => GuideAlign::Letters,
                    _ => GuideAlign::Center,
                };
            }
            Event::Start(tag) | Event::Empty(tag) if tag.local() == "hps" => {
                size = tag.num("val").map(|v| v / 2.0).filter(|v| *v > 0.0);
            }
            Event::Start(tag) | Event::Empty(tag) if tag.local() == "hpsRaise" => {
                raise = tag.num("val").map(|v| v / 2.0).filter(|v| v.abs() < 1000.0);
            }
            Event::Start(tag) => match tag.local() {
                "rubyPr" | "rt" | "r" => {}
                "rPr" => direct = parse_rpr(reader, b.env.theme),
                "t" => reading.push_str(&text_of(reader)),
                "rubyBase" => {
                    let start = b.text.len() as u32;
                    ruby_base(reader, b);
                    let end = b.text.len() as u32;
                    if end > start && !reading.trim().is_empty() {
                        guide(b, (start, end), &reading, &direct, (align, size, raise));
                    }
                }
                _ => reader.skip(),
            },
            Event::End(name) if name.ends_with("ruby") => return,
            Event::Eof => return,
            _ => {}
        }
    }
}

fn ruby_base(reader: &mut Reader<'_>, b: &mut Builder<'_, '_>) {
    loop {
        match reader.next() {
            Event::Start(tag) if tag.local() == "r" => run(reader, b),
            Event::Start(_) => reader.skip(),
            Event::End(_) | Event::Eof => return,
            _ => {}
        }
    }
}

fn guide(
    b: &mut Builder<'_, '_>,
    (start, end): (u32, u32),
    reading: &str,
    direct: &RPr,
    (align, size, raise): (GuideAlign, Option<f32>, Option<f32>),
) {
    let made = b.style_for(direct) as usize;
    let Some(mut style) = b.styles.get(made).map(|style| (**style).clone()) else {
        return;
    };
    let words = b.spans.last().and_then(|s| b.styles.get(s.style as usize));
    let words = words.map_or(style.size, |style| style.size);
    style.size = size.unwrap_or(style.size);
    b.guides.push(Guide {
        start,
        end,
        text: reading.trim().chars().take(200).collect(),
        style: Arc::new(style),
        align,
        raise: raise.unwrap_or(words * 0.9),
    });
}

/// What a run holds besides text: tabs, breaks, marks of notes and the like.
fn single(b: &mut Builder<'_, '_>, tag: &Tag<'_>, direct: &RPr, style: u32) {
    match tag.local() {
        "tab" => b.push("\t", style),
        "ptab" => {
            let tab = Inline::Tab {
                kind: match tag.attr("alignment").as_deref() {
                    Some("center") => TabKind::Center,
                    Some("right") => TabKind::Right,
                    _ => TabKind::Left,
                },
                leader: tag
                    .attr("leader")
                    .map_or(Leader::None, |name| Leader::named(&name)),
            };
            b.object(tab, style);
        }
        "br" => match tag.attr("type").as_deref() {
            Some("page") => b.push("\u{000C}", style),
            Some("column") => b.push("\u{000E}", style),
            _ => b.push("\n", style),
        },
        "lastRenderedPageBreak" => b.page_began = true,
        "cr" => b.push("\n", style),
        "noBreakHyphen" => b.push("\u{2011}", style),
        "pgNum" => b.object(Inline::Field(FieldKind::Page), style),
        "sym" => {
            let code = tag
                .attr("char")
                .and_then(|value| u32::from_str_radix(value.trim(), 16).ok())
                .and_then(char::from_u32);
            if let (Some(character), Some(font)) = (code, tag.attr("font")) {
                let font: Name = Arc::from(font.as_ref());
                let mut symbol = direct.clone();
                symbol.fonts = [0; 4].map(|_| Some(font.clone()));
                let own = b.style_for(&symbol);
                b.push(&character.to_string(), own);
            }
        }
        "footnoteReference" | "endnoteReference" => {
            if let Some(id) = tag.int("id") {
                let note = NoteRef {
                    id,
                    end: tag.local() == "endnoteReference",
                    custom: tag.attr("customMarkFollows").is_some() && tag.on("customMarkFollows"),
                };
                b.object(Inline::Note(note), style);
            }
        }
        "footnoteRef" | "endnoteRef" => b.object(Inline::NoteMark, style),
        "fldChar" => field_char(b, tag, style),
        _ => {}
    }
}

/// One word over another as `EQ \o(\s\up 9(reading),words)` writes it, which
/// is how Word has kept readings since before `w:ruby`. With `\ac` the first
/// is a circle around the words, of which only the words are shown.
struct OldReading<'a> {
    reading: Option<(&'a str, f32)>,
    words: &'a str,
    size: Option<f32>,
    align: GuideAlign,
}

impl<'a> OldReading<'a> {
    fn of(instr: &'a str) -> Option<Self> {
        let rest = instr.trim();
        let rest = rest.get(2..).filter(|_| {
            let name = rest.get(..2);
            name.is_some_and(|name| name.eq_ignore_ascii_case("eq"))
        })?;
        let (switches, inside) = rest.split_once('(')?;
        let (first, words) = inside.trim_end().strip_suffix(')')?.rsplit_once(',')?;
        if !switches.contains("\\o") || words.is_empty() || words.contains(['\\', '(', ')']) {
            return None;
        }
        let number = |name: &str| {
            let digits = switches.split_once(name)?.1;
            let end = digits.find(|c: char| !c.is_ascii_digit());
            digits.get(..end.unwrap_or(digits.len()))?.parse().ok()
        };
        let raised = first.trim().strip_prefix("\\s\\up");
        let reading = raised.and_then(|raised| {
            let (height, reading) = raised.strip_suffix(')')?.split_once('(')?;
            let height: f32 = height.trim().parse().ok()?;
            (height.abs() < 500.0).then_some((reading, height))
        });
        if reading.is_none() && !switches.contains("\\ac") {
            return None;
        }
        Some(OldReading {
            reading,
            words,
            size: number("hps").map(|size: f32| size / 2.0),
            align: match number("jc") {
                Some(1.0) => GuideAlign::Letters,
                Some(2.0) => GuideAlign::Spaced,
                Some(3.0) => GuideAlign::Left,
                Some(4.0) => GuideAlign::Right,
                _ => GuideAlign::Center,
            },
        })
    }

    fn put(&self, b: &mut Builder<'_, '_>, style: u32) {
        let start = b.text.len() as u32;
        b.push(self.words, style);
        let end = b.text.len() as u32;
        let Some((reading, raise)) = self.reading.filter(|_| end > start) else {
            return;
        };
        let Some(made) = b.styles.get(style as usize) else {
            return;
        };
        let mut made = (**made).clone();
        made.size = self.size.filter(|s| *s > 0.0).unwrap_or(made.size / 2.0);
        b.guides.push(Guide {
            start,
            end,
            text: reading.trim().chars().take(200).collect(),
            style: Arc::new(made),
            align: self.align,
            raise,
        });
    }
}

fn field_char(b: &mut Builder<'_, '_>, tag: &Tag<'_>, style: u32) {
    match tag.attr("fldCharType").as_deref() {
        Some("begin") if b.fields.len() < 1_000 => b.fields.push(Field::default()),
        Some("separate") => {
            let start = b.text.len() as u32;
            let Some(field) = b.fields.last_mut() else {
                return;
            };
            field.in_result = true;
            let kind = field_kind(&field.instr);
            field.link = hyperlink_of(&field.instr).map(|link| (start, link));
            if let Some(kind) = kind {
                // The stored result is replaced by what the page needs.
                b.object(Inline::Field(kind), style);
                if let Some(field) = b.fields.last_mut() {
                    field.dynamic = Some(kind);
                }
            }
        }
        Some("end") => {
            let Some(field) = b.fields.pop() else { return };
            if field.instr.trim_start().starts_with("FORMCHECKBOX") {
                b.push(
                    if field.checked {
                        "\u{2612}"
                    } else {
                        "\u{2610}"
                    },
                    style,
                );
            } else if let (Some(choice), false) = (&field.choice, field.in_result) {
                b.push(choice, style);
            } else if let (false, Some(old)) = (field.in_result, OldReading::of(&field.instr)) {
                old.put(b, style);
            } else if let (false, Some(kind)) = (field.in_result, field_kind(&field.instr)) {
                b.object(Inline::Field(kind), style);
            }
            if let Some((start, link)) = field.link {
                b.link(start, Some(link));
            }
        }
        _ => {}
    }
}

/// What the field of an old form holds: whether its box is checked, and the
/// entries of its list with the one that was picked.
#[derive(Default)]
struct Form {
    checked: bool,
    entries: Vec<String>,
    picked: usize,
}

/// Reads the form in a `w:fldChar`, if there is one.
fn form(reader: &mut Reader<'_>) -> Form {
    let mut form = Form::default();
    let mut depth = 1;
    loop {
        let event = reader.next();
        if let Event::Start(tag) | Event::Empty(tag) = &event {
            match tag.local() {
                "default" | "checked" => {
                    form.checked = tag.on("val");
                    form.picked = picked(tag).unwrap_or(form.picked);
                }
                "result" => form.picked = picked(tag).unwrap_or(form.picked),
                "listEntry" if form.entries.len() < 1_000 => {
                    let entry = tag.attr("val").unwrap_or_default();
                    form.entries.push(entry.into_owned());
                }
                _ => {}
            }
        }
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    return form;
                }
            }
            Event::Eof => return form,
            _ => {}
        }
    }
}

fn picked(tag: &Tag<'_>) -> Option<usize> {
    tag.int("val").and_then(|n| usize::try_from(n).ok())
}

fn place_drawing(b: &mut Builder<'_, '_>, drawing: Drawing, style: u32) {
    if !b.shows() {
        return;
    }
    let drawing = Arc::new(drawing);
    if drawing.anchor.is_some() {
        // A break that ends the text keeps what is anchored after it on its
        // own page, unless Word went on to the next one there.
        if b.page_began && b.text.ends_with('\u{000C}') {
            b.push("\u{200B}", style);
        }
        let at = b.text.len() as u32;
        b.floats.push(Float { drawing, at });
    } else {
        b.object(Inline::Drawing(drawing), style);
    }
}

/// Which parts of a table style a cell takes, and what it adds up to.
pub struct CellPlace {
    pub row: u32,
    /// One of the header rows at the top, which all look like the first row.
    pub heads: bool,
    pub band_row: u32,
    pub last_row: bool,
    pub column: usize,
    pub last_column: bool,
}

pub fn cell_format(head: &TableHead, place: &CellPlace) -> Format {
    let mut format = Format::default();
    let Some(style) = &head.style else {
        return format;
    };
    format.over(&style.whole);
    let look = head.pr.look.unwrap_or(0x04A0);
    let first_row = look & 0x20 != 0;
    let last_row = look & 0x40 != 0;
    let first_col = look & 0x80 != 0;
    let last_col = look & 0x100 != 0;
    let no_h = look & 0x200 != 0;
    let no_v = look & 0x400 != 0;
    let row_band = style_band(head.pr.row_band);
    let col_band = style_band(head.pr.col_band);
    let is_first_row = first_row && place.heads;
    // The cells a part formats form a block: its outer lines go around the
    // block, and its lines between rows and columns inside it (f-office
    // quirks.rs, `StyleRegionBorders`). `inner` says which sides of this cell,
    // top, left, bottom and right, have another cell of the block beyond them.
    let mut apply = |part: Part, inner: [bool; 4]| {
        let Some(found) = style.part(part) else {
            return;
        };
        let before = format.tc.borders;
        format.over(found);
        for (side, inside) in inner.into_iter().enumerate() {
            if inside {
                let between = if side % 2 == 0 { 4 } else { 5 };
                format.tc.borders[side] = found.tc.borders[between].or(before[side]);
            }
        }
    };
    let (above, below) = (place.row > 0, !place.last_row);
    let (left, right) = (place.column > 0, !place.last_column);
    let column = [above, false, below, false];
    let row = [false, left, false, right];
    let corner = [false; 4];
    if !no_v && !(first_col && place.column == 0) && !(last_col && place.last_column) {
        let index = place.column.saturating_sub(usize::from(first_col)) as u32 / col_band;
        let part = if index.is_multiple_of(2) {
            Part::Band1Vert
        } else {
            Part::Band2Vert
        };
        apply(part, column);
    }
    if !no_h && !is_first_row && !(last_row && place.last_row) {
        let index = place.band_row / row_band;
        let part = if index.is_multiple_of(2) {
            Part::Band1Horz
        } else {
            Part::Band2Horz
        };
        let first_of_band = place.band_row.is_multiple_of(row_band);
        let last_of_band = (place.band_row + 1).is_multiple_of(row_band) || place.last_row;
        apply(part, [!first_of_band, left, !last_of_band, right]);
    }
    if first_col && place.column == 0 {
        apply(Part::FirstCol, column);
    }
    if last_col && place.last_column {
        apply(Part::LastCol, column);
    }
    if is_first_row {
        apply(Part::FirstRow, row);
    }
    if last_row && place.last_row {
        apply(Part::LastRow, row);
    }
    if is_first_row && first_col && place.column == 0 {
        apply(Part::NorthWest, corner);
    }
    if is_first_row && last_col && place.last_column {
        apply(Part::NorthEast, corner);
    }
    if last_row && place.last_row && first_col && place.column == 0 {
        apply(Part::SouthWest, corner);
    }
    if last_row && place.last_row && last_col && place.last_column {
        apply(Part::SouthEast, corner);
    }
    format
}

fn style_band(value: Option<u32>) -> u32 {
    value.unwrap_or(1).clamp(1, 100)
}

/// Reads what a table says before its first row.
pub fn parse_table_head(reader: &mut Reader<'_>, env: &Env<'_>) -> TableHead {
    let mut pr = TblPr::default();
    let mut grid = Vec::new();
    loop {
        let before = reader.position();
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "tblPr" => pr = parse_tblpr(reader, env.theme),
                "tblGrid" => loop {
                    match reader.next() {
                        Event::Empty(col) | Event::Start(col) if col.local() == "gridCol" => {
                            grid.push(twips(&col, "w").unwrap_or(0.0).max(0.0));
                        }
                        Event::End(name) if name.ends_with("tblGrid") => break,
                        Event::Eof => break,
                        _ => {}
                    }
                    if grid.len() >= MAX_COLUMNS {
                        break;
                    }
                },
                "tr" | "sdt" | "customXml" | "ins" | "moveTo" => {
                    *reader = Reader::from(reader.text(), before);
                    break;
                }
                _ => reader.skip(),
            },
            Event::End(_) | Event::Eof => break,
            _ => {}
        }
    }
    let style = env.styles.table(pr.style.as_ref());
    let mut merged = TblPr::default();
    if let Some(style) = &style {
        merged.over(&style.whole.tbl);
    }
    merged.over(&pr);
    let margins = [
        merged.margins[0].unwrap_or(0.0),
        merged.margins[1].unwrap_or(5.4),
        merged.margins[2].unwrap_or(0.0),
        merged.margins[3].unwrap_or(5.4),
    ];
    TableHead {
        grid,
        borders: merged.borders,
        margins,
        style,
        pr,
    }
}

/// Reads the next row of a table, or `None` at the table's end. `index` is
/// the row's place in the table; `band` the rows before it that count for
/// banding.
pub fn parse_row(
    reader: &mut Reader<'_>,
    env: &Env<'_>,
    head: &TableHead,
    index: u32,
    band: u32,
) -> Option<Row> {
    loop {
        match reader.next() {
            Event::Start(tag) if tag.local() == "tr" => {
                let needs_last = head.style.as_ref().is_some_and(|s| !s.parts.is_empty());
                let last = if needs_last {
                    let mut probe = Reader::from(reader.text(), reader.position());
                    probe.skip();
                    !next_is_row(&mut probe)
                } else {
                    false
                };
                let row = row_body(reader, env, head, index, band, last);
                if row.pr.deleted {
                    continue;
                }
                return Some(row);
            }
            // Rows may stand in a content control or a tracked change.
            Event::Start(tag)
                if matches!(
                    tag.local(),
                    "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo"
                ) => {}
            Event::End(name) if !name.ends_with("tbl") => {}
            Event::Start(_) => reader.skip(),
            Event::End(_) | Event::Eof => return None,
            _ => {}
        }
    }
}

/// Whether a row follows before the table ends.
pub fn next_is_row(reader: &mut Reader<'_>) -> bool {
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "tr" => return true,
                "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" => {}
                "sdtPr" | "sdtEndPr" | "customXmlPr" => reader.skip(),
                _ => return false,
            },
            Event::End(name) => {
                if name.ends_with("tbl") {
                    return false;
                }
            }
            Event::Empty(_) | Event::Text(_) => {}
            Event::Eof => return false,
        }
    }
}

fn row_body(
    reader: &mut Reader<'_>,
    env: &Env<'_>,
    head: &TableHead,
    index: u32,
    band: u32,
    last_row: bool,
) -> Row {
    let mut pr = TrPr::default();
    let mut cells = Vec::new();
    let mut column = 0usize;
    let columns = head.grid.len();
    let first_row = head.pr.look.unwrap_or(0x04A0) & 0x20 != 0;
    let mut heads = index == 0;
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "trPr" => {
                    pr = parse_trpr(reader);
                    // Word marks all the header rows a table starts with as
                    // its first row (`cnfStyle`); no band counts them.
                    heads |= first_row && pr.header && band == 0;
                    column += pr.grid_before as usize;
                }
                "tc" => {
                    if column >= MAX_COLUMNS {
                        reader.skip();
                        continue;
                    }
                    let cell = parse_cell(
                        reader,
                        env,
                        head,
                        column,
                        columns,
                        (index, heads),
                        band,
                        last_row,
                    );
                    column += cell.span;
                    cells.push(cell);
                }
                "sdt" | "sdtContent" | "customXml" => {}
                _ => reader.skip(),
            },
            Event::End(name) if name.ends_with("tr") && !name.ends_with("trPr") => break,
            Event::Eof => break,
            _ => {}
        }
    }
    Row {
        pr,
        cells,
        index,
        heads: heads && first_row,
        last: last_row,
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_cell(
    reader: &mut Reader<'_>,
    env: &Env<'_>,
    head: &TableHead,
    column: usize,
    columns: usize,
    (row, heads): (u32, bool),
    band: u32,
    last_row: bool,
) -> Cell {
    let mut pr = TcPr::default();
    // The cell's properties come first; the style it takes needs them.
    loop {
        let before = reader.position();
        match reader.next() {
            // The space of a file that is written with indents.
            Event::Text(_) => continue,
            Event::Start(tag) if tag.local() == "tcPr" => pr = parse_tcpr(reader, env.theme),
            _ => *reader = Reader::from(reader.text(), before),
        }
        break;
    }
    let left = MAX_COLUMNS.saturating_sub(column).max(1);
    let span = (pr.span.unwrap_or(1) as usize).clamp(1, left);
    let place = CellPlace {
        row,
        heads,
        band_row: band,
        last_row,
        column,
        last_column: column + span >= columns,
    };
    let format = cell_format(head, &place);
    let mut merged = format.tc.clone();
    merged.over(&pr);
    merged.width = pr.width;
    merged.span = pr.span;
    merged.vmerge = pr.vmerge;
    merged.no_wrap = pr.no_wrap;
    merged.turn = pr.turn;
    let inner = env.nested(Some(&format));
    let content = if pr.vmerge == Some(VMerge::Continue) {
        reader.skip();
        Vec::new()
    } else {
        blocks(reader, &inner)
    };
    let mut content = content;
    // What makes its table float is repeated at its paragraphs.
    for block in &mut content {
        if let Block::Para(para) = block
            && para.props.frame.is_some()
        {
            Arc::make_mut(&mut para.props).frame = None;
        }
    }
    merged.shade = seen(merged.shade.or(head.pr.shade));
    if let Some(shade) = merged.shade.filter(dark) {
        lighten_blocks(&mut content, shade);
    }
    Cell {
        pr: merged,
        column,
        span,
        blocks: content,
    }
}

/// Reads a whole table whose start was just read, for tables inside cells
/// and text boxes.
pub fn parse_table(reader: &mut Reader<'_>, env: &Env<'_>) -> Table {
    let head = parse_table_head(reader, env);
    let mut rows = Vec::new();
    let mut band = 0;
    let mut index = 0u32;
    while let Some(row) = parse_row(reader, env, &head, index, band) {
        band += u32::from(!row.heads);
        index += 1;
        rows.push(row);
        if index > MAX_ROWS || rows.len() > 20_000 {
            break;
        }
    }
    Table { head, rows }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(xml: &str) -> Vec<Block> {
        let part = Arc::new(PartText::new(xml.into(), Default::default()));
        let env = Env {
            styles: &Styles::default(),
            numbering: &Numbering::default(),
            theme: &Palette::default(),
            part: &part,
            cell: None,
            depth: 0,
        };
        let mut reader = Reader::new(xml);
        blocks(&mut reader, &env)
    }

    fn only_para(blocks: &[Block]) -> &Para {
        match &blocks[0] {
            Block::Para(p) => p,
            _ => panic!("not a paragraph"),
        }
    }

    #[test]
    fn runs_join_into_text_with_their_styles() {
        let blocks = parse(
            r#"<w:body><w:p><w:r><w:t xml:space="preserve">Hello </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>world</w:t></w:r></w:p></w:body>"#,
        );
        let p = only_para(&blocks);
        assert_eq!(p.text, "Hello world");
        assert_eq!(p.spans.len(), 2);
        assert!(p.styles[p.spans[1].style as usize].bold);
        assert!(!p.styles[p.spans[0].style as usize].bold);
    }

    #[test]
    fn spaces_at_the_ends_of_text_count_only_when_preserved() {
        let blocks = parse(
            "<w:body><w:p><w:r><w:t>\t a\n</w:t></w:r><w:r><w:t xml:space=\"preserve\">\nb </w:t></w:r></w:p></w:body>",
        );
        assert_eq!(only_para(&blocks).text, "a b ");
    }

    #[test]
    fn tracked_changes_read_as_accepted_and_comments_are_left_out() {
        let blocks = parse(
            r#"<w:body><w:p><w:ins><w:r><w:t xml:space="preserve">new </w:t></w:r></w:ins><w:del><w:r><w:delText>old </w:delText></w:r></w:del><w:r><w:t>text</w:t></w:r><w:commentRangeStart w:id="1"/></w:p></w:body>"#,
        );
        assert_eq!(only_para(&blocks).text, "new text");
    }

    #[test]
    fn paragraphs_whose_mark_is_deleted_join_the_next() {
        let blocks = parse(
            r#"<w:body><w:p><w:pPr><w:jc w:val="center"/><w:rPr><w:del w:id="1"/></w:rPr></w:pPr><w:r><w:t>one</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>two</w:t></w:r></w:p><w:p/></w:body>"#,
        );
        assert_eq!(blocks.len(), 2);
        let para = only_para(&blocks);
        assert_eq!(para.text, "onetwo");
        assert_eq!(para.props.align, Align::End);
        assert!(para.styles[para.spans[1].style as usize].bold);
    }

    #[test]
    fn a_cell_keeps_its_look_when_the_file_is_written_with_indents() {
        let blocks = parse(
            r#"<w:body><w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr>
              <w:tc>
                <w:tcPr><w:tcW w:w="1000" w:type="dxa"/><w:shd w:val="clear" w:fill="FF0000"/></w:tcPr>
                <w:p/></w:tc></w:tr></w:tbl></w:body>"#,
        );
        let Block::Table(table) = &blocks[0] else {
            panic!("no table");
        };
        assert!(table.rows[0].cells[0].pr.shade.is_some());
    }

    #[test]
    fn frames_in_cells_and_shading_taken_away_leave_no_trace() {
        let blocks = parse(
            r#"<w:body><w:tbl><w:tblPr><w:shd w:val="clear" w:fill="FF0000"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:shd w:val="clear" w:color="auto" w:fill="auto"/></w:tcPr><w:p><w:pPr><w:framePr w:wrap="around" w:hAnchor="page" w:y="10"/></w:pPr></w:p></w:tc></w:tr></w:tbl></w:body>"#,
        );
        let Block::Table(table) = &blocks[0] else {
            panic!("no table");
        };
        let cell = &table.rows[0].cells[0];
        assert_eq!(cell.pr.shade, None);
        assert!(matches!(&cell.blocks[0], Block::Para(para) if para.props.frame.is_none()));
    }

    #[test]
    fn text_without_a_colour_is_white_on_a_dark_fill() {
        let blocks = parse(
            r#"<w:body><w:p><w:pPr><w:shd w:val="clear" w:fill="101010"/></w:pPr><w:r><w:t>a</w:t></w:r><w:r><w:rPr><w:shd w:val="clear" w:fill="FFFFFF"/></w:rPr><w:t>b</w:t></w:r><w:r><w:rPr><w:color w:val="FF0000"/></w:rPr><w:t>c</w:t></w:r></w:p></w:body>"#,
        );
        let para = only_para(&blocks);
        let colors: Vec<_> = para
            .spans
            .iter()
            .map(|span| para.styles[span.style as usize].color)
            .collect();
        let red = Color::rgb(1.0, 0.0, 0.0);
        assert_eq!(colors, [Some(Color::WHITE), None, Some(red)]);
    }

    #[test]
    fn a_drawing_after_a_page_break_belongs_to_the_next_page() {
        let mut para = Para {
            text: "ab\u{000C}cd".into(),
            ..only_para(&parse("<w:body><w:p/></w:body>")).clone()
        };
        let drawing = |at| Float {
            drawing: Arc::new(Drawing {
                width: 1.0,
                height: 1.0,
                share: [None; 2],
                whole_line: false,
                content: drawing::Content::Shapes,
                anchor: None,
                link: None,
                part: Arc::new(PartText::new(Arc::from(""), Arc::default())),
                start: 0,
                end: 0,
            }),
            at,
        };
        para.floats = vec![drawing(1), drawing(3)];
        assert!(para.starts_at(0) && para.starts_at(3) && !para.starts_at(1));
        assert_eq!(para.floats_from(0).count(), 1);
        assert_eq!(para.floats_from(3).count(), 1);
    }

    #[test]
    fn old_forms_show_the_choice_in_a_list() {
        let blocks = parse(
            r#"<w:body><w:p><w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:ddList><w:result w:val="1"/><w:listEntry w:val="No"/><w:listEntry w:val="Yes"/></w:ddList></w:ffData></w:fldChar></w:r><w:r><w:instrText> FORMDROPDOWN </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:body>"#,
        );
        assert_eq!(only_para(&blocks).text, "Yes");
    }

    #[test]
    fn check_boxes_of_old_forms_show_their_state() {
        let field = |state: &str| {
            format!(
                r#"<w:r><w:fldChar w:fldCharType="begin"><w:ffData><w:checkBox>{state}</w:checkBox></w:ffData></w:fldChar></w:r><w:r><w:instrText> FORMCHECKBOX </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
            )
        };
        let (on, off) = (
            field(r#"<w:default w:val="1"/>"#),
            field(r#"<w:default w:val="0"/>"#),
        );
        let blocks = parse(&format!("<w:body><w:p>{on}{off}</w:p></w:body>"));
        assert_eq!(only_para(&blocks).text, "\u{2612}\u{2610}");
    }

    #[test]
    fn a_choice_with_something_unknown_gives_way_to_the_fallback() {
        let blocks = parse(
            r#"<w:body><w:p><mc:AlternateContent><mc:Choice Requires="wpi"><w:r><w:t>ink</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>picture</w:t></w:r></mc:Fallback></mc:AlternateContent><w:r><w:t>!</w:t></w:r></w:p></w:body>"#,
        );
        assert_eq!(only_para(&blocks).text, "picture!");
    }

    #[test]
    fn content_nested_too_deep_is_left_out() {
        let deep = "<w:ins>".repeat(5_000) + "<w:r><w:t>x</w:t></w:r>" + &"</w:ins>".repeat(5_000);
        let blocks = parse(&format!(
            "<w:body><w:p>{deep}</w:p><w:p><w:r><w:t>after</w:t></w:r></w:p></w:body>"
        ));
        assert_eq!(blocks.len(), 2);
    }

    #[test]
    fn page_fields_become_placeholders_and_other_fields_keep_their_result() {
        let blocks = parse(
            r#"<w:body><w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>7</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> REF x </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>kept</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:body>"#,
        );
        let p = only_para(&blocks);
        assert_eq!(p.text, "Page \u{FFFC}kept");
        assert!(matches!(p.objects[0], Inline::Field(FieldKind::Page)));
    }

    #[test]
    fn words_keep_the_reading_above_them_apart_from_their_text() {
        let blocks = parse(
            r#"<w:p><w:r><w:t>a</w:t></w:r><w:r><w:ruby><w:rubyPr><w:rubyAlign w:val="distributeSpace"/><w:hps w:val="10"/><w:hpsRaise w:val="18"/></w:rubyPr><w:rt><w:r><w:t>read</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>bc</w:t></w:r></w:rubyBase></w:ruby></w:r><w:r><w:rPr><w:em w:val="dot"/></w:rPr><w:t>d</w:t></w:r></w:p>"#,
        );
        let p = only_para(&blocks);
        assert_eq!(p.text, "abcd");
        let guide = &p.guides[0];
        assert_eq!(
            (guide.start, guide.end, guide.text.as_str()),
            (1, 3, "read")
        );
        assert_eq!((guide.style.size, guide.raise), (5.0, 9.0));
        assert_eq!(guide.align, GuideAlign::Spaced);
        let last = p.spans.last().unwrap();
        assert_eq!(p.styles[last.style as usize].emphasis, Emphasis::Dot);

        let old = |instr: &str| {
            parse(&format!(
                r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>{instr}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
            ))
        };
        let blocks = old(r"EQ \* jc2 \* hps10 \o(\s\up 9(read),bc)");
        let p = only_para(&blocks);
        let guide = &p.guides[0];
        assert_eq!((p.text.as_str(), guide.text.as_str()), ("bc", "read"));
        assert_eq!((guide.style.size, guide.raise), (5.0, 9.0));
        assert_eq!(guide.align, GuideAlign::Spaced);
        assert_eq!(only_para(&old(r"eq \o\ac(O,b)")).text, "b");
        for bad in ["EQ", "EQ \\o(", "EQ \\o(\\s\\up (,", "eq \\f(1,2)", "é"] {
            assert_eq!(only_para(&old(bad)).text, "");
        }
    }

    #[test]
    fn all_header_rows_at_the_top_look_like_the_first() {
        let row =
            |header: &str| format!("<w:tr><w:trPr>{header}</w:trPr><w:tc><w:p/></w:tc></w:tr>");
        let heads = |look: &str, headers: [&str; 4]| {
            let rows: String = headers.into_iter().map(row).collect();
            let xml = format!(
                r#"<w:tbl><w:tblPr><w:tblLook w:val="{look}"/></w:tblPr><w:tblGrid><w:gridCol w:w="100"/></w:tblGrid>{rows}</w:tbl>"#
            );
            let blocks = parse(&xml);
            let Some(Block::Table(table)) = blocks.first() else {
                panic!("no table");
            };
            table.rows.iter().map(|row| row.heads).collect::<Vec<_>>()
        };
        let header = "<w:tblHeader/>";
        let rows = [header, header, "", header];
        assert_eq!(heads("0020", rows), [true, true, false, false]);
        assert_eq!(heads("0000", rows), [false; 4]);
    }

    #[test]
    fn hyperlinks_and_bookmarks_are_recorded_by_offset() {
        let blocks = parse(
            r##"<w:body><w:p><w:bookmarkStart w:id="0" w:name="top"/><w:r><w:t>a</w:t></w:r><w:hyperlink w:anchor="top"><w:r><w:t>jump</w:t></w:r></w:hyperlink></w:p></w:body>"##,
        );
        let p = only_para(&blocks);
        assert_eq!(p.bookmarks[0].0, 0);
        assert_eq!((p.links[0].0, p.links[0].1), (1, 5));
        assert!(matches!(&p.links[0].2, Link::Bookmark(name) if name == "top"));
    }

    #[test]
    fn a_table_reads_rows_cells_spans_and_vertical_merges() {
        let blocks = parse(
            r#"<w:body><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>
<w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>wide</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:tcPr><w:vMerge w:val="restart"/></w:tcPr><w:p/></w:tc><w:tc><w:p><w:r><w:t>b</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body>"#,
        );
        let Block::Table(table) = &blocks[0] else {
            panic!("table")
        };
        assert_eq!(table.head.grid, vec![100.0, 100.0]);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0].cells[0].span, 2);
        assert_eq!(table.rows[1].cells[1].column, 1);
    }

    #[test]
    fn content_controls_and_alternate_content_are_read_through() {
        let blocks = parse(
            r#"<w:body><w:sdt><w:sdtPr><w:alias w:val="x"/></w:sdtPr><w:sdtContent><w:p><w:r><w:t>inside</w:t></w:r></w:p></w:sdtContent></w:sdt><w:p><w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:t>choice</w:t></mc:Choice><mc:Fallback><w:t>fallback</w:t></mc:Fallback></mc:AlternateContent></w:r></w:p></w:body>"#,
        );
        assert_eq!(blocks.len(), 2);
        assert_eq!(only_para(&blocks).text, "inside");
        let Block::Para(second) = &blocks[1] else {
            panic!()
        };
        assert_eq!(second.text, "choice");
    }
}
