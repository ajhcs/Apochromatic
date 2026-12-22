//! Turns the events of `document.xml` (or a header, a note, a text box) into
//! paragraphs and tables, one block at a time. Tracked changes are read as
//! accepted, comments are skipped and `mc:AlternateContent` takes the choice
//! this reader understands.

use std::sync::Arc;

use super::model::*;
use super::numbering::Numbering;
use super::props::*;
use super::styles::{Flat, Format, Part, Styles};
use super::theme::Theme;
use super::xml::{Event, Reader, Tag};
use crate::package::{Related, Relations};
use crate::types::Color;

const MAX_DEPTH: u8 = 8;
const MAX_ROWS: u32 = 1_000_000;
/// Word itself stops at 63.
pub const MAX_COLUMNS: usize = 512;
const MAX_TEXT: usize = 8 << 20;
/// Points in an EMU.
const EMU: f32 = 12700.0;

pub struct Env<'a> {
    pub styles: &'a Styles,
    pub numbering: &'a Numbering,
    pub theme: &'a Theme,
    pub rels: &'a Relations,
    pub cell: Option<&'a Format>,
    pub depth: u8,
}

impl Env<'_> {
    fn nested<'b>(&'b self, cell: Option<&'b Format>) -> Env<'b> {
        Env {
            styles: self.styles,
            numbering: self.numbering,
            theme: self.theme,
            rels: self.rels,
            cell,
            depth: self.depth + 1,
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
                "p" => return Some(TopItem::Block(Block::Para(parse_para(reader, env)))),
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
                "sdt" | "sdtContent" | "customXml" | "AlternateContent" | "Choice" | "ins"
                | "moveTo" | "smartTag" | "body" | "document" | "hdr" | "ftr" => {}
                _ => reader.skip(),
            },
            // `<w:p/>` is a paragraph with nothing in it.
            Event::Empty(tag) if tag.local() == "p" => {
                let mut nothing = Reader::new("</w:p>");
                return Some(TopItem::Block(Block::Para(parse_para(&mut nothing, env))));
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
        shade: rpr.shade,
        vert: rpr.vert.unwrap_or(0),
        spacing: rpr.spacing.unwrap_or(0.0),
        position: rpr.position.unwrap_or(0.0),
        scale: rpr.scale.unwrap_or(1.0),
        rtl: rpr.rtl.unwrap_or(false),
        force_cs: rpr.force_cs.unwrap_or(false),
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
        shade: ppr.shade,
        borders: ppr.borders,
        outline: ppr.outline,
        bidi: ppr.bidi.unwrap_or(false),
        snap: ppr.snap.unwrap_or(true),
        num: ppr.num.filter(|(id, _)| *id > 0),
    }
}

struct Field {
    instr: String,
    in_result: bool,
    dynamic: Option<FieldKind>,
    link: Option<(u32, Link)>,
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
    bookmarks: Vec<(u32, Name)>,
    fields: Vec<Field>,
    last_style: u32,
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
            .last()
            .is_none_or(|f| f.in_result && f.dynamic.is_none())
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

/// Reads a paragraph whose `w:p` start was just read.
pub fn parse_para(reader: &mut Reader<'_>, env: &Env<'_>) -> Para {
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
    let props = make_props(&merged);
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
        bookmarks: Vec::new(),
        fields: Vec::new(),
        last_style: 0,
    };
    let mut mark_rpr = merged.mark.clone();
    mark_rpr.style = None;
    let mark = builder.style_for(&mark_rpr);
    paragraph_content(reader, &mut builder);
    let Builder {
        text,
        spans,
        styles,
        objects,
        floats,
        links,
        bookmarks,
        ..
    } = builder;
    Para {
        props: Arc::new(props),
        text,
        spans,
        styles,
        objects,
        floats,
        links,
        bookmarks,
        section: section.map(Box::new),
        mark,
    }
}

fn paragraph_content(reader: &mut Reader<'_>, b: &mut Builder<'_, '_>) {
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "r" => run(reader, b),
                "hyperlink" => {
                    let link = if let Some(id) = tag.attr("r:id") {
                        match b.env.rels.get(&id) {
                            Some(Related::External(target)) => Some(Link::External(target.clone())),
                            _ => None,
                        }
                    } else {
                        tag.attr("anchor").map(|a| Link::Bookmark(a.into_owned()))
                    };
                    let at = b.text.len() as u32;
                    paragraph_content(reader, b);
                    if let Some(link) = link {
                        let end = b.text.len() as u32;
                        if end > at {
                            b.links.push((at, end, link));
                        }
                    }
                }
                "fldSimple" => {
                    let instr = tag
                        .attr("instr")
                        .map(|v| v.into_owned())
                        .unwrap_or_default();
                    if let Some(kind) = field_kind(&instr) {
                        b.fields.push(Field {
                            instr: String::new(),
                            in_result: true,
                            dynamic: Some(kind),
                            link: None,
                        });
                        paragraph_content(reader, b);
                        b.fields.pop();
                        let style = b.last_style;
                        b.object(Inline::Field(kind), style);
                    } else {
                        let link = hyperlink_of(&instr);
                        let at = b.text.len() as u32;
                        paragraph_content(reader, b);
                        if let Some(link) = link {
                            let end = b.text.len() as u32;
                            if end > at {
                                b.links.push((at, end, link));
                            }
                        }
                    }
                }
                "ins" | "moveTo" | "smartTag" | "sdt" | "sdtContent" | "customXml" | "bdo"
                | "dir" | "AlternateContent" | "Choice" => paragraph_content(reader, b),
                "del" | "moveFrom" | "pPr" | "sdtPr" | "Fallback" | "commentRangeStart"
                | "proofErr" | "rPrChange" => reader.skip(),
                _ => reader.skip(),
            },
            Event::Empty(tag) => {
                if tag.local() == "bookmarkStart"
                    && let Some(name) = tag.attr("name").filter(|n| *n != "_GoBack")
                {
                    b.bookmarks
                        .push((b.text.len() as u32, Arc::from(name.as_ref())));
                }
            }
            Event::End(_) | Event::Eof => return,
            Event::Text(_) => {}
        }
    }
}

fn run_style(b: &mut Builder<'_, '_>, direct: &RPr, cache: &mut Option<u32>) -> u32 {
    let at = *cache.get_or_insert_with(|| b.style_for(direct));
    b.last_style = at;
    at
}

fn run(reader: &mut Reader<'_>, b: &mut Builder<'_, '_>) {
    let mut direct = RPr::default();
    let mut style = None::<u32>;
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "rPr" => {
                    direct = parse_rpr(reader, b.env.theme);
                }
                "t" => {
                    let at = run_style(b, &direct, &mut style);
                    let keep_space = tag.attr("space").is_some_and(|v| v == "preserve");
                    let mut text = String::new();
                    loop {
                        match reader.next() {
                            Event::Text(raw) => text.push_str(&super::xml::unescape(raw)),
                            Event::End(_) | Event::Eof => break,
                            _ => {}
                        }
                    }
                    if keep_space {
                        b.push(&text, at);
                    } else {
                        // Without `xml:space="preserve"` Word ignores the
                        // spaces at either end.
                        b.push(
                            text.trim_matches(|c| c == ' ' || c == '\n' || c == '\r'),
                            at,
                        );
                    }
                }
                "instrText" => {
                    let mut text = String::new();
                    loop {
                        match reader.next() {
                            Event::Text(raw) => text.push_str(&super::xml::unescape(raw)),
                            Event::End(_) | Event::Eof => break,
                            _ => {}
                        }
                    }
                    if let Some(field) = b.fields.last_mut()
                        && !field.in_result
                    {
                        field.instr.push_str(&text);
                    }
                }
                "drawing" => {
                    let at = run_style(b, &direct, &mut style);
                    let drawing = parse_drawing(reader, b.env);
                    place_drawing(b, drawing, at);
                }
                "pict" | "object" => {
                    let at = run_style(b, &direct, &mut style);
                    for drawing in parse_pict(reader, b.env) {
                        place_drawing(b, Some(drawing), at);
                    }
                }
                "AlternateContent" | "Choice" => {}
                "Fallback" | "delText" | "delInstrText" => reader.skip(),
                _ => reader.skip(),
            },
            Event::Empty(tag) => {
                let at = run_style(b, &direct, &mut style);
                match tag.local() {
                    "tab" | "ptab" => b.push("\t", at),
                    "br" => match tag.attr("type").as_deref() {
                        Some("page") => b.push("\u{000C}", at),
                        Some("column") => b.push("\u{000E}", at),
                        _ => b.push("\n", at),
                    },
                    "cr" => b.push("\n", at),
                    "noBreakHyphen" => b.push("\u{2011}", at),
                    "softHyphen" => {}
                    "sym" => {
                        let code = tag
                            .attr("char")
                            .and_then(|v| u32::from_str_radix(v.trim(), 16).ok());
                        if let (Some(code), Some(font)) = (code, tag.attr("font")) {
                            let mut symbol = direct.clone();
                            symbol.fonts = [
                                Some(Arc::from(font.as_ref())),
                                Some(Arc::from(font.as_ref())),
                                Some(Arc::from(font.as_ref())),
                                Some(Arc::from(font.as_ref())),
                            ];
                            let own = b.style_for(&symbol);
                            if let Some(c) = char::from_u32(code) {
                                b.push(&c.to_string(), own);
                            }
                        }
                    }
                    "footnoteReference" | "endnoteReference" => {
                        if let Some(id) = tag.int("id") {
                            let note = NoteRef {
                                id,
                                end: tag.local() == "endnoteReference",
                                custom: tag.attr("customMarkFollows").is_some()
                                    && tag.on("customMarkFollows"),
                            };
                            b.object(Inline::Note(note), at);
                        }
                    }
                    "footnoteRef" | "endnoteRef" => {
                        b.object(Inline::NoteMark, at);
                    }
                    "fldChar" => field_char(b, &tag, at),
                    _ => {}
                }
            }
            Event::End(name) if name.ends_with(":r") || name == "r" => return,
            Event::End(_) => {}
            Event::Eof => return,
            Event::Text(_) => {}
        }
    }
}

fn field_char(b: &mut Builder<'_, '_>, tag: &Tag<'_>, style: u32) {
    match tag.attr("fldCharType").as_deref() {
        Some("begin") => b.fields.push(Field {
            instr: String::new(),
            in_result: false,
            dynamic: None,
            link: None,
        }),
        Some("separate") => {
            let at = b.text.len() as u32;
            let mut kind = None;
            if let Some(field) = b.fields.last_mut() {
                field.in_result = true;
                field.dynamic = field_kind(&field.instr);
                kind = field.dynamic;
                if let Some(link) = hyperlink_of(&field.instr) {
                    field.link = Some((at, link));
                }
            }
            if let Some(kind) = kind {
                // The stored result is replaced by what the page needs.
                let inner = b.fields.pop();
                b.object(Inline::Field(kind), style);
                if let Some(inner) = inner {
                    b.fields.push(inner);
                }
            }
        }
        Some("end") => {
            if let Some(field) = b.fields.pop()
                && let Some((start, link)) = field.link
            {
                let end = b.text.len() as u32;
                if end > start {
                    b.links.push((start, end, link));
                }
            }
        }
        _ => {}
    }
}

fn place_drawing(b: &mut Builder<'_, '_>, drawing: Option<Drawing>, style: u32) {
    let Some(drawing) = drawing else { return };
    if !b.shows() {
        return;
    }
    let drawing = Arc::new(drawing);
    if drawing.anchor.is_some() {
        b.floats.push(Float { drawing });
    } else {
        b.object(Inline::Drawing(drawing), style);
    }
}

// ---------------------------------------------------------------- drawings

fn emu(tag: &Tag<'_>, key: &str) -> f32 {
    tag.num(key).map_or(0.0, |v| v / EMU)
}

fn drawing_color(reader: &mut Reader<'_>, env: &Env<'_>, end: &str) -> Option<Color> {
    let mut found = None;
    loop {
        match reader.next() {
            Event::Start(tag) | Event::Empty(tag) => match tag.local() {
                "srgbClr" => found = tag.attr("val").and_then(|v| parse_hex(&v)),
                "schemeClr" => {
                    found = tag.attr("val").and_then(|v| env.theme.color(&v));
                }
                "sysClr" => found = tag.attr("lastClr").and_then(|v| parse_hex(&v)),
                "prstClr" => {
                    found = match tag.attr("val").as_deref() {
                        Some("white") => Some(Color::WHITE),
                        _ => Some(Color::BLACK),
                    }
                }
                _ => {}
            },
            Event::End(name) if name.ends_with(end) => return found,
            Event::Eof => return found,
            _ => {}
        }
    }
}

struct ShapeProps {
    xfrm: Option<([f32; 4], f32, [bool; 2])>,
    preset: String,
    fill: Option<Color>,
    line: Option<(f32, Color)>,
    child_space: Option<[f32; 4]>,
}

fn parse_spr(reader: &mut Reader<'_>, env: &Env<'_>) -> ShapeProps {
    let mut props = ShapeProps {
        xfrm: None,
        preset: "rect".into(),
        fill: None,
        line: None,
        child_space: None,
    };
    let mut depth = 1;
    let mut in_line = false;
    let mut line_width = 0.75;
    let mut off = [0.0f32; 2];
    let mut ext = [0.0f32; 2];
    let mut rot = 0.0;
    let mut flips = [false; 2];
    let mut ch_off = [0.0f32; 2];
    let mut ch_ext = [0.0f32; 2];
    let mut has_child = false;
    loop {
        match reader.next() {
            Event::Start(tag) => {
                depth += 1;
                match tag.local() {
                    "xfrm" => {
                        rot = tag.num("rot").unwrap_or(0.0) / 60_000.0;
                        flips = [
                            tag.attr("flipH").is_some_and(|v| v == "1" || v == "true"),
                            tag.attr("flipV").is_some_and(|v| v == "1" || v == "true"),
                        ];
                    }
                    "ln" => {
                        in_line = true;
                        line_width = tag.num("w").map_or(0.75, |v| v / EMU);
                        props.line = None;
                    }
                    "solidFill" => {
                        let color = drawing_color(reader, env, "solidFill");
                        depth -= 1;
                        if in_line {
                            props.line = color.map(|c| (line_width, c));
                        } else {
                            props.fill = color;
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(tag) => match tag.local() {
                "off" => off = [emu(&tag, "x"), emu(&tag, "y")],
                "ext" => ext = [emu(&tag, "cx"), emu(&tag, "cy")],
                "chOff" => {
                    ch_off = [emu(&tag, "x"), emu(&tag, "y")];
                    has_child = true;
                }
                "chExt" => ch_ext = [emu(&tag, "cx"), emu(&tag, "cy")],
                "prstGeom" => {
                    props.preset = tag.attr("prst").map(|v| v.into_owned()).unwrap_or_default()
                }
                "noFill" => {
                    if in_line {
                        props.line = None;
                    } else {
                        props.fill = None;
                    }
                }
                _ => {}
            },
            Event::End(name) => {
                if name.ends_with("ln") {
                    in_line = false;
                }
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Event::Eof => break,
            Event::Text(_) => {}
        }
    }
    props.xfrm = Some(([off[0], off[1], ext[0], ext[1]], rot, flips));
    if has_child {
        props.child_space = Some([ch_off[0], ch_off[1], ch_ext[0], ch_ext[1]]);
    }
    props
}

fn parse_text_box(reader: &mut Reader<'_>, env: &Env<'_>) -> Vec<Block> {
    blocks(reader, &env.nested(env.cell))
}

fn child_of(content: Content, props: &ShapeProps) -> Child {
    let (rect, rot, _) = props.xfrm.unwrap_or(([0.0; 4], 0.0, [false; 2]));
    Child { rect, rot, content }
}

fn parse_wsp(reader: &mut Reader<'_>, env: &Env<'_>) -> Child {
    let mut props = ShapeProps {
        xfrm: None,
        preset: "rect".into(),
        fill: None,
        line: None,
        child_space: None,
    };
    let mut text = None;
    let mut insets = [7.2, 3.6, 7.2, 3.6];
    let mut anchor = 0u8;
    let mut depth = 1;
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "spPr" => props = parse_spr(reader, env),
                "txbxContent" => {
                    let blocks = parse_text_box(reader, env);
                    text = Some(blocks);
                }
                "bodyPr" => {
                    depth += 1;
                    read_body_pr(&tag, &mut insets, &mut anchor);
                }
                _ => depth += 1,
            },
            Event::Empty(tag) => {
                if tag.local() == "bodyPr" {
                    read_body_pr(&tag, &mut insets, &mut anchor);
                }
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Event::Eof => break,
            Event::Text(_) => {}
        }
    }
    let content = Content::Shape {
        preset: props.preset.clone(),
        fill: props.fill,
        line: props.line,
        text: text.map(|blocks| TextBox {
            blocks,
            insets,
            vertical_anchor: anchor,
        }),
    };
    child_of(content, &props)
}

fn read_body_pr(tag: &Tag<'_>, insets: &mut [f32; 4], anchor: &mut u8) {
    for (slot, key) in insets.iter_mut().zip(["lIns", "tIns", "rIns", "bIns"]) {
        if let Some(v) = tag.num(key) {
            *slot = v / EMU;
        }
    }
    *anchor = match tag.attr("anchor").as_deref() {
        Some("ctr") => 1,
        Some("b") => 2,
        _ => 0,
    };
}

fn parse_pic(reader: &mut Reader<'_>, env: &Env<'_>) -> Child {
    let mut part = None;
    let mut crop = [0.0f32; 4];
    let mut props = None;
    loop {
        match reader.next() {
            Event::Start(tag) | Event::Empty(tag) => match tag.local() {
                "blip" => {
                    let id = tag.attr("r:embed").or_else(|| tag.attr("r:link"));
                    if let Some(Related::Part(name)) = id.and_then(|id| env.rels.get(&id)) {
                        part = Some(Arc::from(name.as_str()));
                    }
                }
                "srcRect" => {
                    for (slot, key) in crop.iter_mut().zip(["l", "t", "r", "b"]) {
                        *slot = tag.num(key).unwrap_or(0.0) / 100_000.0;
                    }
                }
                "spPr" => props = Some(parse_spr(reader, env)),
                _ => {}
            },
            Event::End(name) if name.ends_with("pic") => break,
            Event::Eof => break,
            _ => {}
        }
    }
    let props = props.unwrap_or(ShapeProps {
        xfrm: None,
        preset: "rect".into(),
        fill: None,
        line: None,
        child_space: None,
    });
    child_of(Content::Picture { part, crop }, &props)
}

fn parse_group(reader: &mut Reader<'_>, env: &Env<'_>) -> (Content, Option<[f32; 4]>) {
    let mut kids = Vec::new();
    let mut space = None;
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "grpSpPr" => {
                    let props = parse_spr(reader, env);
                    space = props.child_space;
                }
                "wsp" => kids.push(parse_wsp(reader, env)),
                "pic" => kids.push(parse_pic(reader, env)),
                "grpSp" | "wgp" => {
                    let (content, _) = parse_group(reader, env);
                    kids.push(Child {
                        rect: [0.0; 4],
                        rot: 0.0,
                        content,
                    });
                }
                "AlternateContent" | "Choice" => {}
                _ => reader.skip(),
            },
            Event::End(name) if name.ends_with("wgp") || name.ends_with("grpSp") => break,
            Event::Eof => break,
            _ => {}
        }
    }
    (Content::Group(kids), space)
}

fn position(reader: &mut Reader<'_>, tag: &Tag<'_>, end: &str) -> (Relative, Place) {
    let relative = match tag.attr("relativeFrom").as_deref() {
        Some("page") => Relative::Page,
        Some("margin") => Relative::Margin,
        Some("column") => Relative::Column,
        Some("paragraph") => Relative::Paragraph,
        Some("line") => Relative::Line,
        Some("character") => Relative::Character,
        Some("leftMargin") => Relative::LeftMargin,
        Some("rightMargin") => Relative::RightMargin,
        Some("insideMargin") => Relative::InsideMargin,
        Some("outsideMargin") => Relative::OutsideMargin,
        Some("topMargin") => Relative::TopMargin,
        Some("bottomMargin") => Relative::BottomMargin,
        _ => Relative::Page,
    };
    let mut place = Place::Offset(0.0);
    loop {
        match reader.next() {
            Event::Start(inner) => {
                let mut text = String::new();
                loop {
                    match reader.next() {
                        Event::Text(raw) => text.push_str(raw),
                        Event::End(_) | Event::Eof => break,
                        _ => {}
                    }
                }
                let text = text.trim();
                match inner.local() {
                    "posOffset" => {
                        place = Place::Offset(text.parse::<f32>().unwrap_or(0.0) / EMU);
                    }
                    "align" => {
                        place = match text {
                            "left" | "top" => {
                                if text == "top" {
                                    Place::Top
                                } else {
                                    Place::Start
                                }
                            }
                            "center" => Place::Center,
                            "right" | "bottom" => {
                                if text == "bottom" {
                                    Place::Bottom
                                } else {
                                    Place::End
                                }
                            }
                            "inside" => Place::Inside,
                            "outside" => Place::Outside,
                            _ => Place::Offset(0.0),
                        };
                    }
                    _ => {}
                }
            }
            Event::End(name) if name.ends_with(end) => return (relative, place),
            Event::Eof => return (relative, place),
            _ => {}
        }
    }
}

/// Reads a `w:drawing` whose start was just read.
pub fn parse_drawing(reader: &mut Reader<'_>, env: &Env<'_>) -> Option<Drawing> {
    let mut width = 0.0;
    let mut height = 0.0;
    let mut anchor = None::<Anchor>;
    let mut content = Content::Nothing;
    let mut rot = 0.0;
    let mut flip = [false; 2];
    let mut space = [0.0f32; 4];
    let mut depth = 1;
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "inline" => {}
                "anchor" => {
                    let distance = ["distT", "distL", "distB", "distR"].map(|key| emu(&tag, key));
                    anchor = Some(Anchor {
                        h: (Relative::Page, Place::Offset(0.0)),
                        v: (Relative::Page, Place::Offset(0.0)),
                        wrap: Wrap::None,
                        behind: tag
                            .attr("behindDoc")
                            .is_some_and(|v| v == "1" || v == "true"),
                        distance,
                    });
                }
                "positionH" => {
                    let place = position(reader, &tag, "positionH");
                    if let Some(a) = anchor.as_mut() {
                        a.h = place;
                    }
                }
                "positionV" => {
                    let place = position(reader, &tag, "positionV");
                    if let Some(a) = anchor.as_mut() {
                        a.v = place;
                    }
                }
                "wrapSquare" | "wrapTight" | "wrapThrough" => {
                    if let Some(a) = anchor.as_mut() {
                        a.wrap = Wrap::Square;
                    }
                    depth += 1;
                }
                "wrapTopAndBottom" => {
                    if let Some(a) = anchor.as_mut() {
                        a.wrap = Wrap::TopBottom;
                    }
                    depth += 1;
                }
                "pic" => {
                    let child = parse_pic(reader, env);
                    rot = child.rot;
                    content = child.content;
                }
                "wsp" => {
                    let child = parse_wsp(reader, env);
                    rot = child.rot;
                    content = child.content;
                }
                "wgp" => {
                    let (group, child_space) = parse_group(reader, env);
                    content = group;
                    if let Some(s) = child_space {
                        space = s;
                    }
                }
                "chart" | "relIds" | "simplePos" => reader.skip(),
                _ => depth += 1,
            },
            Event::Empty(tag) => match tag.local() {
                "extent" => {
                    width = emu(&tag, "cx");
                    height = emu(&tag, "cy");
                }
                "wrapSquare" | "wrapTight" | "wrapThrough" => {
                    if let Some(a) = anchor.as_mut() {
                        a.wrap = Wrap::Square;
                    }
                }
                "wrapTopAndBottom" => {
                    if let Some(a) = anchor.as_mut() {
                        a.wrap = Wrap::TopBottom;
                    }
                }
                "xfrm" => {
                    flip = [
                        tag.attr("flipH").is_some_and(|v| v == "1"),
                        tag.attr("flipV").is_some_and(|v| v == "1"),
                    ];
                }
                _ => {}
            },
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Event::Eof => break,
            Event::Text(_) => {}
        }
    }
    (width > 0.0 && height > 0.0).then_some(Drawing {
        width,
        height,
        rot,
        flip,
        content,
        anchor,
        space,
    })
}

// -------------------------------------------------------------------- VML

fn css_length(value: &str) -> Option<f32> {
    let value = value.trim();
    let split = value
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(value.len());
    let number: f32 = value[..split].parse().ok()?;
    let unit = &value[split..];
    Some(match unit {
        "pt" | "" => number,
        "in" => number * 72.0,
        "cm" => number * 72.0 / 2.54,
        "mm" => number * 72.0 / 25.4,
        "px" => number * 0.75,
        _ => number,
    })
}

fn vml_shape(reader: &mut Reader<'_>, env: &Env<'_>, tag: &Tag<'_>, out: &mut Vec<Drawing>) {
    let style = tag
        .attr("style")
        .map(|v| v.into_owned())
        .unwrap_or_default();
    let get = |key: &str| -> Option<String> {
        style.split(';').find_map(|pair| {
            let (name, value) = pair.split_once(':')?;
            (name.trim() == key).then(|| value.trim().to_string())
        })
    };
    let width = get("width").and_then(|v| css_length(&v)).unwrap_or(0.0);
    let height = get("height").and_then(|v| css_length(&v)).unwrap_or(0.0);
    let absolute = get("position").as_deref() == Some("absolute");
    let left = get("margin-left")
        .and_then(|v| css_length(&v))
        .unwrap_or(0.0);
    let top = get("margin-top")
        .and_then(|v| css_length(&v))
        .unwrap_or(0.0);
    let h_rel = match get("mso-position-horizontal-relative").as_deref() {
        Some("page") => Relative::Page,
        Some("text") | Some("column") => Relative::Column,
        _ => Relative::Margin,
    };
    let v_rel = match get("mso-position-vertical-relative").as_deref() {
        Some("page") => Relative::Page,
        Some("margin") => Relative::Margin,
        Some("line") => Relative::Line,
        _ => Relative::Paragraph,
    };
    let h_place = match get("mso-position-horizontal").as_deref() {
        Some("center") => Place::Center,
        Some("right") => Place::End,
        Some("left") => Place::Start,
        _ => Place::Offset(left),
    };
    let v_place = match get("mso-position-vertical").as_deref() {
        Some("center") => Place::Center,
        Some("bottom") => Place::Bottom,
        Some("top") => Place::Top,
        _ => Place::Offset(top),
    };
    let wrap = Wrap::Square;
    let behind = get("z-index").is_some_and(|z| z.starts_with('-'));
    let fill = tag
        .attr("fillcolor")
        .and_then(|v| parse_hex(v.trim().trim_start_matches('#')));
    let stroke = tag
        .attr("strokecolor")
        .and_then(|v| parse_hex(v.trim().trim_start_matches('#')))
        .map(|c| {
            (
                tag.attr("strokeweight")
                    .and_then(|v| css_length(&v))
                    .unwrap_or(0.75),
                c,
            )
        });
    let mut content = Content::Nothing;
    let mut text = None;
    loop {
        match reader.next() {
            Event::Start(inner) | Event::Empty(inner) => match inner.local() {
                "imagedata" => {
                    let id = inner.attr("r:id").or_else(|| inner.attr("relid"));
                    if let Some(Related::Part(name)) = id.and_then(|id| env.rels.get(&id)) {
                        content = Content::Picture {
                            part: Some(Arc::from(name.as_str())),
                            crop: [0.0; 4],
                        };
                    }
                }
                "txbxContent" => text = Some(parse_text_box(reader, env)),
                "stroke" => {}
                _ => {}
            },
            Event::End(name) if name.ends_with(tag.local()) => break,
            Event::Eof => break,
            _ => {}
        }
    }
    if matches!(content, Content::Nothing) {
        if fill.is_none() && stroke.is_none() && text.is_none() {
            return;
        }
        content = Content::Shape {
            preset: match tag.local() {
                "oval" => "ellipse".into(),
                "roundrect" => "roundRect".into(),
                _ => "rect".into(),
            },
            fill,
            line: stroke,
            text: text.map(|blocks| TextBox {
                blocks,
                insets: [7.2, 3.6, 7.2, 3.6],
                vertical_anchor: 0,
            }),
        };
    }
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    out.push(Drawing {
        width,
        height,
        rot: 0.0,
        flip: [false; 2],
        content,
        anchor: absolute.then_some(Anchor {
            h: (h_rel, h_place),
            v: (v_rel, v_place),
            wrap,
            behind,
            distance: [0.0, 9.0, 0.0, 9.0],
        }),
        space: [0.0; 4],
    });
}

/// Reads a `w:pict` or `w:object` whose start was just read.
pub fn parse_pict(reader: &mut Reader<'_>, env: &Env<'_>) -> Vec<Drawing> {
    let mut out = Vec::new();
    let mut depth = 1;
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "shape" | "rect" | "roundrect" | "oval" | "line" | "image" => {
                    vml_shape(reader, env, &tag, &mut out)
                }
                "group" | "AlternateContent" | "Choice" => depth += 1,
                "Fallback" => reader.skip(),
                _ => depth += 1,
            },
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Event::Eof => break,
            // An empty shape with no picture draws nothing.
            Event::Empty(_) | Event::Text(_) => {}
        }
    }
    out
}

// ------------------------------------------------------------------ tables

/// Which parts of a table style a cell takes, and what it adds up to.
pub struct CellPlace {
    pub row: u32,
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
    let is_first_row = first_row && place.row == 0;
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
                "tr" => {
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
    loop {
        match reader.next() {
            Event::Start(tag) => match tag.local() {
                "trPr" => {
                    pr = parse_trpr(reader);
                    column += pr.grid_before as usize;
                }
                "tc" => {
                    if column >= MAX_COLUMNS {
                        reader.skip();
                        continue;
                    }
                    let cell =
                        parse_cell(reader, env, head, column, columns, index, band, last_row);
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
    row: u32,
    band: u32,
    last_row: bool,
) -> Cell {
    let mut pr = TcPr::default();
    // The cell's properties come first; the style it takes needs them.
    let before = reader.position();
    match reader.next() {
        Event::Start(tag) if tag.local() == "tcPr" => pr = parse_tcpr(reader, env.theme),
        _ => *reader = Reader::from(reader.text(), before),
    }
    let left = MAX_COLUMNS.saturating_sub(column).max(1);
    let span = (pr.span.unwrap_or(1) as usize).clamp(1, left);
    let place = CellPlace {
        row,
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
    let first_is_header = head.pr.look.unwrap_or(0x04A0) & 0x20 != 0;
    let mut index = 0u32;
    while let Some(row) = parse_row(reader, env, &head, index, band) {
        let counts = !(first_is_header && index == 0);
        if counts {
            band += 1;
        }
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

    pub fn env_parts() -> (Styles, Numbering, Theme, Relations) {
        (
            Styles::default(),
            Numbering::default(),
            Theme::default(),
            Relations::default(),
        )
    }

    fn parse(xml: &str) -> Vec<Block> {
        let (styles, numbering, theme, rels) = env_parts();
        let env = Env {
            styles: &styles,
            numbering: &numbering,
            theme: &theme,
            rels: &rels,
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
            r#"<w:body><w:p><w:r><w:t> a </w:t></w:r><w:r><w:t xml:space="preserve"> b </w:t></w:r></w:p></w:body>"#,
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
    fn page_fields_become_placeholders_and_other_fields_keep_their_result() {
        let blocks = parse(
            r#"<w:body><w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>7</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> REF x </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>kept</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:body>"#,
        );
        let p = only_para(&blocks);
        assert_eq!(p.text, "Page \u{FFFC}kept");
        assert!(matches!(p.objects[0], Inline::Field(FieldKind::Page)));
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
