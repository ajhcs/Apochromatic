//! Cuts a chapter into pieces for MuPDF. MuPDF lays out a file of HTML as
//! a whole, so a long one is handed over a few pages at a time, each piece
//! a well formed page with what it needs from the file around it.

use std::collections::HashSet;
use std::rc::Rc;

use super::tokens::{Token, Tokens, attributes, decode, escape, find_no_case, tidy, write_text};

/// Deeper elements are read, but only their text is kept.
const MAX_DEPTH: usize = 120;
/// Elements remembered at all; a file with more open is not a text.
const MAX_OPEN: usize = 4000;
/// Marks remember what is open around them, so not inside a deep nest.
const MARK_DEPTH: usize = 48;
const MAX_IDS: usize = 4000;
/// How far the end of a script is looked for.
const MAX_SCRIPT: usize = 8 << 20;
const MAX_STYLE: usize = 2 << 20;

/// What an address in a book leads to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Place {
    pub part: usize,
    /// An element's id; none is the start of the part.
    pub id: Option<Rc<str>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    Place(Place),
    Address(String),
}

/// What the text needs from the file it is in.
pub(super) trait Surroundings {
    /// The name a picture is given to MuPDF under, or `None` when it is not
    /// there or cannot be shown.
    fn picture(&mut self, address: &str) -> Option<String>;
    fn target(&mut self, address: &str) -> Option<Target>;
    /// The number of the font a sign needs that the text's font is without.
    fn sign_font(&mut self, _sign: char) -> Option<usize> {
        None
    }
    /// Whether the file is a MOBI of the old kind, with its own attributes.
    fn mobi(&self) -> bool {
        false
    }
    fn right_to_left(&self) -> bool {
        false
    }
    /// Whether a style sheet begins a page with the element.
    fn page_before(&self, _name: &str, _list: &[(String, String)]) -> bool {
        false
    }
}

/// An element that is open where a piece begins.
#[derive(Debug)]
struct Open {
    name: String,
    /// Its tag, up to the `>`, where a later piece begins inside it.
    again: String,
    end: String,
    id: Option<String>,
}

/// Where a piece begins.
#[derive(Debug, Clone, Default)]
pub(super) struct Cursor {
    pub offset: usize,
    open: Vec<Rc<Open>>,
    /// The element before, which style sheets may ask for.
    previous: Option<Rc<Open>>,
    /// The first element's distance from the top of the page, when the
    /// piece begins on a page that another piece began.
    pub down: Option<f32>,
}

impl Cursor {
    pub(super) fn at(offset: usize) -> Self {
        Self {
            offset,
            ..Self::default()
        }
    }

    pub(super) fn lowered(self, down: Option<f32>) -> Self {
        Self { down, ..self }
    }
}

/// An element where the next piece could begin.
#[derive(Debug)]
pub(super) struct Mark {
    pub id: String,
    pub cursor: Cursor,
}

#[derive(Debug, Default)]
pub(super) struct Piece {
    pub body: String,
    pub marks: Vec<Mark>,
    pub targets: Vec<Target>,
    /// Ids in the file, and the id each has in the piece.
    pub ids: Vec<(String, String)>,
    /// Where the text goes on, or `None` at the end of the part.
    pub rest: Option<Cursor>,
}

/// How much text goes into a piece.
#[derive(Debug, Clone, Copy)]
pub(super) struct Limit {
    /// The piece ends with the first good place after this many bytes.
    pub bytes: usize,
    /// End at the next tag, whatever it is in.
    pub anywhere: bool,
}

/// The start of a part: its style, and where its text begins.
#[derive(Debug, Default, Clone)]
pub(super) struct Head {
    pub sheets: Vec<Sheet>,
    /// The attributes of `html` and `body`, as written into each piece.
    pub html: String,
    pub body: String,
    pub title: String,
    pub offset: usize,
    /// Whether it says which way it reads.
    pub directed: bool,
    pub right_to_left: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Sheet {
    Text(String),
    Address(String),
}

pub(super) fn value_of<'a>(list: &'a [(String, String)], wanted: &[&str]) -> Option<&'a str> {
    wanted.iter().find_map(|wanted| {
        list.iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value.as_str())
    })
}

/// The start of `text`, so that something left open is not looked for to
/// the end of the file again and again.
fn within(text: &str, most: usize) -> &str {
    let mut end = most.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Reads the style and the title of a part, which every piece needs.
pub(super) fn head(text: &str) -> Head {
    let mut head = Head::default();
    let mut tokens = Tokens::new(text, 0);
    for _ in 0..20_000 {
        let before = tokens.at;
        let Some(token) = tokens.next() else {
            break;
        };
        match token {
            Token::Start {
                name,
                attributes: list,
                closed,
            } => match name.to_ascii_lowercase().as_str() {
                name @ ("html" | "body") => {
                    let list = attributes(list);
                    if let Some(direction) = value_of(&list, &["dir"]) {
                        head.directed = true;
                        head.right_to_left = direction.trim().eq_ignore_ascii_case("rtl");
                    }
                    let (written, _) = plain_attributes(name, &list, false, "");
                    head.offset = tokens.at;
                    if name == "body" {
                        head.body = written;
                        break;
                    }
                    head.html = written;
                }
                name @ ("title" | "style" | "script") if !closed => {
                    let rest = within(&text[tokens.at..], 1 << 20);
                    let Some(end) = find_no_case(rest, &format!("</{name}")) else {
                        continue;
                    };
                    tokens.at += end;
                    if name == "title" && head.title.is_empty() {
                        head.title = tidy(&decode(&rest[..end]));
                    }
                }
                "head" | "meta" | "link" | "base" | "title" | "script" | "style" | "guide"
                | "reference" | "noscript" | "metadata" => {}
                _ => {
                    // The text begins without a body.
                    head.offset = before;
                    break;
                }
            },
            Token::Text(text) if !text.trim().is_empty() => {
                head.offset = before;
                break;
            }
            _ => {}
        }
    }
    head.sheets = sheets(text);
    head
}

/// The style sheets of a page in their order, wherever they are.
fn sheets(text: &str) -> Vec<Sheet> {
    let mut found = Vec::new();
    let mut at = 0;
    let mut size = 0;
    while let Some(next) = text[at..].find('<') {
        at += next;
        let rest = &text[at..];
        let is = |name: &str| {
            rest.as_bytes()
                .get(1..1 + name.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(name.as_bytes()))
        };
        if !is("style") && !is("link") {
            at += 1;
            continue;
        }
        let mut tokens = Tokens::new(rest, 0);
        let Some(Token::Start {
            name,
            attributes: list,
            ..
        }) = tokens.next()
        else {
            break;
        };
        at += tokens.at;
        if name.eq_ignore_ascii_case("style") {
            let inner = &text[at..];
            let Some(end) = find_no_case(inner, "</style") else {
                break;
            };
            size += end;
            if size > MAX_STYLE {
                break;
            }
            found.push(Sheet::Text(strip_comment(&inner[..end]).to_owned()));
            at += end;
        } else if name.eq_ignore_ascii_case("link") {
            let list = attributes(list);
            let value = |name| value_of(&list, &[name]).unwrap_or("");
            let rel = value("rel").to_ascii_lowercase();
            if rel.split_whitespace().any(|word| word == "stylesheet")
                && !rel.contains("alternate")
                && value("media") != "print"
                && found.len() < 64
            {
                found.push(Sheet::Address(value("href").to_owned()));
            }
        }
    }
    found
}

fn strip_comment(text: &str) -> &str {
    let text = text.trim();
    let text = text
        .strip_prefix("<!--")
        .and_then(|text| text.strip_suffix("-->"))
        .unwrap_or(text);
    text.strip_prefix("<![CDATA[")
        .and_then(|text| text.strip_suffix("]]>"))
        .unwrap_or(text)
}

/// A length of old HTML as CSS: a bare number counts pixels.
fn length(text: &str) -> Option<String> {
    let text = text.trim();
    let plain = !text.is_empty()
        && text.len() < 16
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'%' | b'-' | b'+'));
    if !plain {
        return None;
    }
    match text.parse::<f32>() {
        Ok(number) => number.is_finite().then(|| format!("{number}px")),
        Err(_) => Some(text.to_owned()),
    }
}

fn font_size(text: &str) -> Option<&'static str> {
    let text = text.trim();
    let number: i32 = text.trim_start_matches('+').parse().ok()?;
    let step = if text.starts_with(['+', '-']) {
        number.saturating_add(3)
    } else {
        number
    };
    Some(match step.clamp(1, 7) {
        1 => "0.7em",
        2 => "0.85em",
        3 => "1em",
        4 => "1.15em",
        5 => "1.5em",
        6 => "2em",
        _ => "2.6em",
    })
}

fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text.len() < 40
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'#' | b'-'))
}

/// Arrows, operators, shapes, letters of formulas and emoji.
fn is_sign(c: char) -> bool {
    matches!(c, '\u{20a0}'..='\u{2bff}' | '\u{1d400}'..='\u{1d7ff}' | '\u{1f000}'..='\u{1faff}')
}

#[derive(Default)]
struct Style(String);

impl Style {
    fn rule(&mut self, property: &str, value: &str) {
        self.0.push_str(property);
        self.0.push(':');
        self.0.push_str(value);
        self.0.push(';');
    }
}

fn keep(name: &str, value: &str, out: &mut String) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape(value, out);
    out.push('"');
}

/// Attributes as MuPDF should see them: those it knows, and the looks old
/// HTML gave to elements as style. `extra` is style that comes last. Also
/// returns the id.
fn plain_attributes(
    name: &str,
    list: &[(String, String)],
    mobi: bool,
    extra: &str,
) -> (String, Option<String>) {
    let mut out = String::new();
    let mut style = Style::default();
    let mut own = "";
    let mut id = None;
    let picture = matches!(name, "img" | "image");
    let sized = picture || matches!(name, "table" | "td" | "th" | "hr");
    for (attribute, value) in list {
        let value = value.trim();
        match attribute.as_str() {
            "class" | "colspan" | "rowspan" | "span" | "lang" | "dir" | "type" => {
                keep(attribute, value, &mut out);
            }
            "xml:lang" if value_of(list, &["lang"]).is_none() => keep("lang", value, &mut out),
            "id" if !value.is_empty() => id = Some(value.to_owned()),
            "name" if name == "a" && id.is_none() && !value.is_empty() => {
                id = Some(value.to_owned());
            }
            "style" => own = value,
            "hidden" => style.rule("display", "none"),
            "align" => match (name, value.to_ascii_lowercase().as_str()) {
                ("table", "center" | "middle") => {
                    style.rule("margin-left", "auto");
                    style.rule("margin-right", "auto");
                }
                ("table" | "img" | "image", _) => {}
                (_, "center" | "middle") => style.rule("text-align", "center"),
                (_, side @ ("left" | "right" | "justify")) => style.rule("text-align", side),
                _ => {}
            },
            "valign" if is_word(value) => style.rule("vertical-align", value),
            "bgcolor" if is_word(value) => style.rule("background-color", value),
            "color" if name == "font" && is_word(value) => style.rule("color", value),
            "size" if name == "font" => {
                if let Some(size) = font_size(value) {
                    style.rule("font-size", size);
                }
            }
            "face" if name == "font" && value.len() < 200 && !value.contains([';', '}', '{']) => {
                style.rule("font-family", value);
            }
            "border" if name == "table" && !matches!(value, "0" | "") => {
                keep("border", "1", &mut out);
            }
            "width" | "height" if sized => {
                if let Some(value) = length(value) {
                    style.rule(attribute, &value);
                }
            }
            // MOBI indents and spaces paragraphs with these.
            "width" if mobi => {
                if let Some(width) = length(value) {
                    style.rule("text-indent", &width);
                    if let Some(hanging) = width.strip_prefix('-') {
                        style.rule("margin-left", hanging);
                    }
                }
            }
            "height" if mobi && name != "tr" => {
                if let Some(height) = length(value) {
                    style.rule("margin-top", &height);
                }
            }
            _ => {}
        }
    }
    let mut style = style.0;
    style.push_str(own);
    if !extra.is_empty() {
        if !own.is_empty() {
            style.push(';');
        }
        style.push_str(extra);
    }
    if !style.is_empty() {
        keep("style", &style, &mut out);
    }
    (out, id)
}

/// Elements around paragraphs, inside which a piece may begin.
fn holds_blocks(name: &str) -> bool {
    matches!(
        name,
        "div"
            | "section"
            | "article"
            | "main"
            | "header"
            | "footer"
            | "aside"
            | "nav"
            | "center"
            | "blockquote"
            | "ul"
            | "form"
            | "fieldset"
            | "details"
            | "noscript"
            | "font"
            | "span"
            | "b"
            | "i"
            | "em"
            | "strong"
            | "big"
            | "small"
    )
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "article"
            | "main"
            | "header"
            | "footer"
            | "aside"
            | "nav"
            | "center"
            | "blockquote"
            | "ul"
            | "ol"
            | "dl"
            | "table"
            | "pre"
            | "hr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "figure"
            | "address"
            | "form"
            | "fieldset"
            | "details"
            | "hgroup"
            | "menu"
    )
}

fn is_page_break(name: &str) -> bool {
    matches!(name, "mbp:pagebreak" | "pagebreak")
}

fn is_void(name: &str) -> bool {
    is_page_break(name)
        || matches!(
            name,
            "br" | "hr" | "img" | "image" | "col" | "wbr" | "none" | "mspace" | "mprescripts"
        )
}

/// Not text for a reader. Scripts are never run, so what a page has for
/// readers without them is shown.
fn is_dropped(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "template"
            | "iframe"
            | "head"
            | "title"
            | "select"
            | "datalist"
            | "guide"
            | "annotation"
            | "annotation-xml"
            | "xmp"
            | "noframes"
            | "noembed"
            | "svg"
            | "metadata"
    )
}

/// Has nothing to show, and nothing inside.
fn is_silent(name: &str) -> bool {
    matches!(
        name,
        "html"
            | "body"
            | "meta"
            | "link"
            | "base"
            | "basefont"
            | "bgsound"
            | "input"
            | "param"
            | "source"
            | "track"
            | "area"
            | "embed"
            | "frame"
            | "frameset"
            | "reference"
    )
}

/// Marks a place other text leads to, put in by readers of formats that
/// lead to a byte.
pub(super) const AT: &str = "apo-at";

/// What an element is written as, with what goes around it. The elements
/// of formulas become text with raised and lowered parts.
fn written_as<'n>(
    name: &'n str,
    parent: Option<&Frame>,
    list: &[(String, String)],
) -> (&'n str, String, String) {
    let mut before = String::new();
    let mut after = String::new();
    let child = parent.map_or(0, |parent| parent.children);
    let (raised, lowered) = (("<sup>", "</sup>"), ("<sub>", "</sub>"));
    let wrap = match (parent.map_or("", |parent| parent.open.name.as_str()), child) {
        ("msup" | "mover", 1) | ("msubsup" | "munderover", 2) => Some(raised),
        ("msub" | "munder" | "msubsup" | "munderover", 1) => Some(lowered),
        ("mfrac", child) => {
            if child == 1 {
                before.push('/');
            }
            matches!(name, "mrow" | "mfrac").then_some(("(", ")"))
        }
        ("mroot", 1) => Some((")<sup>1/(", ")</sup>")),
        _ => None,
    };
    if let Some((start, end)) = wrap {
        before.push_str(start);
        after.push_str(end);
    }
    let is = |wanted: &str, value: &str| value_of(list, &[wanted]) == Some(value);
    let tag = match name {
        "mi" if !is("mathvariant", "normal") => "i",
        "mroot" => {
            before.push('(');
            "span"
        }
        "msqrt" => {
            before.push_str("√(");
            after.insert(0, ')');
            "span"
        }
        "math" if is("display", "block") => "div",
        "math" | "mi" | "mn" | "mo" | "mtext" | "mrow" | "mstyle" | "msup" | "msub" | "msubsup"
        | "mfrac" | "mover" | "munder" | "munderover" | "semantics" | "mpadded" | "mphantom"
        | "menclose" | "mspace" | "merror" => "span",
        "mtable" => "table",
        "mtr" | "mlabeledtr" => "tr",
        "mtd" => "td",
        "image" => "img",
        "label" | "button" | "output" | "time" | "data" | "bdi" | "object" | "video" | "audio"
        | "canvas" | "map" | "ruby" => "span",
        _ if is_page_break(name) => "div",
        _ => name,
    };
    (tag, before, after)
}

struct Frame {
    open: Rc<Open>,
    children: usize,
    previous: Option<Rc<Open>>,
    /// Not written, being too deep.
    ghost: bool,
}

impl Frame {
    fn name(&self) -> &str {
        &self.open.name
    }
}

struct Writer<'s, S: Surroundings> {
    out: String,
    stack: Vec<Frame>,
    root_children: usize,
    root_previous: Option<Rc<Open>>,
    around: &'s mut S,
    piece: Piece,
    taken: HashSet<String>,
    /// Ids waiting for the next element, and where the first was.
    waiting: Vec<String>,
    waiting_since: Option<usize>,
    /// Whether a page ended since then, which the next element comes after.
    page_ended: bool,
    /// Whether the next element goes on on another piece's page.
    lower_next: bool,
    /// Entries of a dictionary follow each other instead of having a page
    /// each.
    run_on: bool,
}

const REOPENED: &str = "margin-top:0;padding-top:0;border-top-width:0;page-break-before:auto";
const LOWERED: &str = "margin-top:0;page-break-before:auto";

impl<S: Surroundings> Writer<'_, S> {
    /// Whether a piece may begin with an element here.
    fn may_begin(&self, name: &str) -> bool {
        let list_item = name == "li" && self.stack.last().is_some_and(|f| f.name() == "ul");
        (is_block(name) || list_item || is_page_break(name))
            && self.stack.len() <= MARK_DEPTH
            && self
                .stack
                .iter()
                .all(|frame| holds_blocks(frame.name()) && !frame.ghost)
    }

    fn cursor(&self, offset: usize) -> Cursor {
        let open = self.stack.iter().filter(|frame| !frame.ghost);
        Cursor {
            offset,
            open: open.map(|frame| Rc::clone(&frame.open)).collect(),
            previous: self
                .stack
                .last()
                .map_or(&self.root_previous, |frame| &frame.previous)
                .clone(),
            down: None,
        }
    }

    fn unique_id(&mut self, wanted: Option<&str>) -> String {
        if let Some(wanted) = wanted
            && self.taken.insert(wanted.to_owned())
        {
            return wanted.to_owned();
        }
        let id = format!("apo-{}", self.taken.len());
        self.taken.insert(id.clone());
        id
    }

    fn pop(&mut self) {
        if let Some(frame) = self.stack.pop()
            && !frame.ghost
        {
            self.out.push_str(&frame.open.end);
        }
    }

    /// Closes what an element that starts now ends without saying so.
    fn make_room(&mut self, name: &str) {
        if is_page_break(name) && self.around.mobi() {
            // What a page of an old book leaves open ends with the page.
            while !self.stack.is_empty() {
                self.pop();
            }
        }
        let (closes, stops): (&[&str], &[&str]) = match name {
            "li" => (&["li"], &["ul", "ol", "menu", "table"]),
            "dt" | "dd" => (&["dt", "dd"], &["dl", "table"]),
            "tr" => (&["tr", "td", "th"], &["table"]),
            "td" | "th" => (&["td", "th"], &["table"]),
            "tbody" | "thead" | "tfoot" => {
                (&["tbody", "thead", "tfoot", "tr", "td", "th"], &["table"])
            }
            _ if is_block(name) => (
                &["p"],
                &["table", "td", "th", "li", "dd", "blockquote", "div"],
            ),
            _ => return,
        };
        let inner = self
            .stack
            .iter()
            .rposition(|frame| stops.contains(&frame.name()))
            .map_or(0, |at| at + 1);
        // The outermost one it closes takes those inside with it.
        if let Some(at) = self.stack[inner..]
            .iter()
            .position(|frame| closes.contains(&frame.name()))
        {
            while self.stack.len() > inner + at {
                self.pop();
            }
        }
    }

    fn end(&mut self, name: &str) {
        // A cell keeps what is wrong inside it to itself.
        let inner = match name {
            "table" | "tr" | "tbody" | "thead" | "tfoot" => 0,
            _ => self
                .stack
                .iter()
                .rposition(|frame| matches!(frame.name(), "td" | "th"))
                .unwrap_or(0),
        };
        if let Some(at) = self.stack[inner..]
            .iter()
            .rposition(|frame| frame.name() == name)
        {
            while self.stack.len() > inner + at {
                self.pop();
            }
        }
    }

    fn text(&mut self, text: &str) {
        // Space between the parts of a formula is only for the writer.
        let formula = self.stack.iter().any(|frame| frame.name() == "math");
        let text = if formula { text.trim() } else { text };
        if self.waiting.is_empty() || text.trim().is_empty() {
            self.words(text);
            return;
        }
        let id = self.unique_id(None);
        self.name_waiting(&id);
        self.out.push_str("<span");
        keep("id", &id, &mut self.out);
        self.out.push('>');
        self.words(text);
        self.out.push_str("</span>");
    }

    /// Writes text, with signs its font is without in one that has them.
    /// MuPDF looks for another font by script, and signs are of none.
    fn words(&mut self, text: &str) {
        let start = self.out.len();
        write_text(text, &mut self.out);
        if self.out[start..].is_ascii() || !self.out[start..].contains(is_sign) {
            return;
        }
        let written = self.out.split_off(start);
        let mut font = None;
        for c in written.chars() {
            let wanted = is_sign(c).then(|| self.around.sign_font(c)).flatten();
            if wanted != font {
                if let Some(font) = font {
                    self.out.push_str(&format!("</apo-f{font}>"));
                }
                if let Some(font) = wanted {
                    self.out.push_str(&format!("<apo-f{font}>"));
                }
                font = wanted;
            }
            self.out.push(c);
        }
        if let Some(font) = font {
            self.out.push_str(&format!("</apo-f{font}>"));
        }
    }

    fn name_waiting(&mut self, id: &str) {
        for alias in std::mem::take(&mut self.waiting) {
            self.piece.ids.push((alias, id.to_owned()));
        }
        self.waiting_since = None;
        self.page_ended = false;
    }

    fn start(&mut self, name: &str, list: &[(String, String)], closed: bool, offset: usize) {
        self.make_room(name);
        let empty = closed || is_void(name);
        if self.stack.len() >= MAX_DEPTH {
            if !empty && self.stack.len() < MAX_OPEN {
                self.stack.push(Frame {
                    open: Rc::new(Open {
                        name: name.to_owned(),
                        again: String::new(),
                        end: String::new(),
                        id: None,
                    }),
                    children: 0,
                    previous: None,
                    ghost: true,
                });
            }
            return;
        }
        let lowered = std::mem::take(&mut self.lower_next);
        let markable = self.may_begin(name);
        let page_break = is_page_break(name);
        let since = self
            .waiting_since
            .filter(|_| !self.page_ended)
            .unwrap_or(offset);

        let own_look = match (page_break, self.run_on) {
            (true, true) => "border-top:1px solid #bbb;margin:0.6em 0;",
            (true, false) => "page-break-after:always;",
            _ => "",
        };
        let extra = format!("{own_look}{}", if lowered { LOWERED } else { "" });
        let mobi = self.around.mobi();
        let (mut written, own_id) = plain_attributes(name, list, mobi, &extra);
        let (tag, before, after) = written_as(name, self.stack.last(), list);

        if name == "a"
            && let Some(address) = value_of(list, &["href", "xlink:href", "l:href", "filepos"])
            && let Some(target) = self.around.target(address)
        {
            written.push_str(&format!(" href=\"apo://{}\"", self.piece.targets.len()));
            self.piece.targets.push(target);
        }
        if tag == "img" {
            let address = value_of(
                list,
                &[
                    "src",
                    "xlink:href",
                    "l:href",
                    "href",
                    "recindex",
                    "hirecindex",
                    "lowrecindex",
                    "data-src",
                ],
            );
            match address.and_then(|address| self.around.picture(address)) {
                Some(picture) => keep("src", &picture, &mut written),
                None => {
                    // Its description stands in for a missing picture.
                    let words = tidy(value_of(list, &["alt", "title"]).unwrap_or(""));
                    if !words.is_empty() {
                        self.out.push_str("<i>[");
                        escape(&words, &mut self.out);
                        self.out.push_str("]</i>");
                    }
                    self.count_child(None);
                    return;
                }
            }
        }

        if markable && !lowered && self.around.page_before(name, list) {
            self.out
                .push_str("<apo-gap style=\"display:block;page-break-after:always\"></apo-gap>");
        }
        self.out.push_str(&before);
        self.out.push('<');
        self.out.push_str(tag);
        self.out.push_str(&written);
        if (own_id.is_some() || !self.waiting.is_empty() || markable || lowered)
            && self.piece.ids.len() < MAX_IDS
        {
            let id = self.unique_id(own_id.as_deref());
            if let Some(own) = &own_id {
                self.piece.ids.push((own.clone(), id.clone()));
            }
            // What leads here leads to the page after the break.
            if page_break {
                self.page_ended = true;
            } else {
                self.name_waiting(&id);
            }
            keep("id", &id, &mut self.out);
            if markable {
                let cursor = self.cursor(since);
                self.piece.marks.push(Mark { id, cursor });
            }
        }
        let (again, _) = plain_attributes(name, list, mobi, REOPENED);
        let open = Rc::new(Open {
            name: name.to_owned(),
            again: format!("<{tag}{again}"),
            end: format!("</{tag}>{after}"),
            id: own_id,
        });
        self.count_child(Some(&open));
        if matches!(tag, "br" | "hr" | "img" | "col" | "wbr") {
            self.out.push_str("/>");
            self.out.push_str(&after);
            return;
        }
        self.out.push('>');
        if empty {
            self.out.push_str(&open.end);
            return;
        }
        // MuPDF puts the marks of a list on the left whichever way the text
        // reads, so there they are part of the text.
        if name == "li" && self.around.right_to_left() {
            match self.stack.last() {
                Some(list) if list.name() == "ol" => {
                    self.out.push_str(&format!("{}. ", list.children));
                }
                _ => self.out.push_str("• "),
            }
        }
        self.stack.push(Frame {
            open,
            children: 0,
            previous: None,
            ghost: false,
        });
    }

    fn count_child(&mut self, open: Option<&Rc<Open>>) {
        let (children, previous) = match self.stack.last_mut() {
            Some(frame) => (&mut frame.children, &mut frame.previous),
            None => (&mut self.root_children, &mut self.root_previous),
        };
        *children += 1;
        if let Some(open) = open {
            *previous = Some(Rc::clone(open));
        }
    }

    /// Opens again what was open where the piece begins.
    fn resume(&mut self, cursor: &Cursor) {
        for open in &cursor.open {
            self.out.push_str(&open.again);
            if let Some(id) = &open.id
                && self.taken.insert(id.clone())
            {
                keep("id", id, &mut self.out);
            }
            self.out.push('>');
            self.stack.push(Frame {
                open: Rc::clone(open),
                children: 1,
                previous: None,
                ghost: false,
            });
        }
        if let Some(down) = cursor.down {
            self.out.push_str(&format!(
                "<apo-gap style=\"display:block;margin:0;padding:{:.3}pt 0 0 0\"></apo-gap>",
                down.clamp(0.0, 5000.0)
            ));
        }
        // Style sheets may treat a paragraph by the one before it.
        if let Some(previous) = &cursor.previous
            && !is_void(&previous.name)
        {
            let hidden = previous.again.replace(REOPENED, "display:none");
            self.out.push_str(&hidden);
            self.out.push('>');
            self.out.push_str(&previous.end);
        }
    }
}

/// Reads past an element that is not shown, up to its end.
struct Skip {
    name: String,
    depth: usize,
}

/// Writes the piece of `text` that begins at `cursor`.
pub(super) fn write<S: Surroundings>(
    text: &str,
    cursor: &Cursor,
    limit: Limit,
    run_on: bool,
    around: &mut S,
) -> Piece {
    let mut writer = Writer {
        out: String::new(),
        stack: Vec::new(),
        root_children: 0,
        root_previous: None,
        around,
        piece: Piece::default(),
        taken: HashSet::new(),
        waiting: Vec::new(),
        waiting_since: None,
        page_ended: false,
        lower_next: cursor.down.is_some(),
        run_on,
    };
    writer.resume(cursor);
    let mut tokens = Tokens::new(text, cursor.offset);
    let stop_at = cursor.offset.saturating_add(limit.bytes);
    let mut skip: Option<Skip> = None;
    // Elements found to have no end, so it is looked for once.
    let mut endless: Vec<String> = Vec::new();
    loop {
        let before = tokens.at;
        let Some(token) = tokens.next() else {
            break;
        };
        if let Some(skipped) = &mut skip {
            match token {
                Token::Start {
                    name,
                    closed: false,
                    ..
                } if name.eq_ignore_ascii_case(&skipped.name) => skipped.depth += 1,
                Token::End(name) if name.eq_ignore_ascii_case(&skipped.name) => {
                    if skipped.depth == 0 {
                        skip = None;
                    } else {
                        skipped.depth -= 1;
                    }
                }
                // Covers are often a picture inside a drawing.
                Token::Start {
                    name,
                    attributes: list,
                    ..
                } if skipped.name == "svg" && name.eq_ignore_ascii_case("image") => {
                    let mut list = attributes(list);
                    list.retain(|(name, _)| name.ends_with("href"));
                    writer.start("img", &list, true, before);
                }
                _ => {}
            }
            continue;
        }
        let (name, raw, closed) = match token {
            Token::Nothing => continue,
            Token::Text(content) => {
                if limit.anywhere && content.len() > limit.bytes {
                    // One run of text longer than a piece may be.
                    let start = within(content, limit.bytes.max(4));
                    let end = start
                        .rfind(char::is_whitespace)
                        .filter(|at| *at > 0)
                        .unwrap_or(start.len());
                    writer.text(&content[..end]);
                    writer.piece.rest = Some(writer.cursor(before + end));
                    break;
                }
                writer.text(content);
                continue;
            }
            Token::End(name) => {
                writer.end(&name.to_ascii_lowercase());
                continue;
            }
            Token::Start {
                name,
                attributes,
                closed,
            } => (name.to_ascii_lowercase(), attributes, closed),
        };
        let name = name.as_str();
        if before >= stop_at && before > cursor.offset {
            // What it closes is closed first, as it would be.
            writer.make_room(name);
            if limit.anywhere || writer.may_begin(name) {
                let since = writer.waiting_since.filter(|since| *since > cursor.offset);
                writer.piece.rest = Some(writer.cursor(since.unwrap_or(before)));
                break;
            }
        }
        if is_silent(name) {
            continue;
        }
        if name == AT {
            if let Some((_, id)) = attributes(raw).into_iter().next()
                && writer.waiting.len() < 64
            {
                writer.waiting_since.get_or_insert(before);
                writer.waiting.push(id);
            }
            continue;
        }
        if is_dropped(name) {
            if closed || endless.iter().any(|other| other == name) {
                continue;
            }
            let rest = within(&text[tokens.at..], MAX_SCRIPT);
            match find_no_case(rest, &format!("</{name}")) {
                // Without an end it is only the tag that goes.
                None => endless.push(name.to_owned()),
                Some(end) => {
                    // What a script holds is not markup.
                    if matches!(name, "script" | "style" | "xmp") {
                        tokens.at += end;
                    }
                    skip = Some(Skip {
                        name: name.to_owned(),
                        depth: 0,
                    });
                }
            }
            continue;
        }
        let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':');
        if name.bytes().all(plain) {
            let list = attributes(raw);
            // A cell without a table is a paragraph.
            let loose = matches!(name, "td" | "th" | "tr")
                && !writer
                    .stack
                    .iter()
                    .any(|frame| matches!(frame.name(), "table" | "mtable"));
            writer.start(if loose { "div" } else { name }, &list, closed, before);
        }
    }
    while !writer.stack.is_empty() {
        writer.pop();
    }
    let mut piece = writer.piece;
    piece.body = writer.out;
    piece
}

/// Whether page breaks are so many and so close together that each entry
/// of a dictionary would have a page of its own.
pub(super) fn runs_on(text: &str) -> bool {
    let breaks = text.matches("pagebreak").count();
    breaks > 1000 && text.len() / breaks < 1200
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bare;

    impl Surroundings for Bare {
        fn picture(&mut self, address: &str) -> Option<String> {
            (address == "there.png").then(|| "r0.png".into())
        }
        fn target(&mut self, address: &str) -> Option<Target> {
            Some(Target::Address(address.to_owned()))
        }
    }

    const ALL: Limit = Limit {
        bytes: usize::MAX,
        anywhere: false,
    };

    fn body(text: &str) -> String {
        let piece = write(text, &Cursor::default(), ALL, false, &mut Bare);
        assert!(piece.rest.is_none());
        // Marks need ids, which only get in the way here.
        let mut out = piece.body;
        while let Some(at) = out.find(" id=\"apo-") {
            let end = out[at + 5..].find('"').unwrap() + at + 6;
            out.replace_range(at..end, "");
        }
        out
    }

    #[test]
    fn loose_markup_comes_out_well_formed() {
        assert_eq!(
            body("<p>a<p>b & c<br>d</br>"),
            "<p>a</p><p>b &amp; c<br/>d</p>"
        );
        assert_eq!(
            body("<ul><li>a<li>b</ul><b><i>c</b>d"),
            "<ul><li>a</li><li>b</li></ul><b><i>c</i></b>d"
        );
        assert_eq!(
            body("<table><tr><td>1<td>2<tr><td>3</table>"),
            "<table><tr><td>1</td><td>2</td></tr><tr><td>3</td></tr></table>"
        );
        assert_eq!(
            body("1 < 2 &nosuchname; &#8212;"),
            "1 &lt; 2 &nosuchname; —"
        );
    }

    #[test]
    fn scripts_go_and_descriptions_stay() {
        assert_eq!(
            body("<script>if (a<b) '</p>'</script><p>x<img src=gone.png alt='A cat'></p>"),
            "<p>x<i>[A cat]</i></p>"
        );
        assert_eq!(
            body("<noscript>Read this</noscript><style>p{}</style>"),
            "<noscript>Read this</noscript>"
        );
        assert_eq!(
            body("<svg viewBox='0 0 1 1'><image xlink:href='there.png'/></svg>"),
            "<img src=\"r0.png\"/>"
        );
        // An element that never ends does not take the text with it.
        assert_eq!(body("<script>a<p>b</p>"), "a<p>b</p>");
    }

    #[test]
    fn formulas_read_as_text() {
        assert_eq!(
            body("<math><msup><mi>x</mi><mn>2</mn></msup></math>"),
            "<span><span><i>x</i><sup><span>2</span></sup></span></span>"
        );
    }

    #[test]
    fn a_piece_goes_on_where_the_last_ended() {
        let text = "<div class=c><p>one</p><p class=x>two</p><p>three</p></div>";
        let limit = Limit {
            bytes: 20,
            anywhere: false,
        };
        let first = write(text, &Cursor::default(), limit, false, &mut Bare);
        assert!(first.body.contains("one") && !first.body.contains("two"));
        assert!(first.body.ends_with("</div>"));
        let rest = first.rest.expect("there is more");
        let second = write(text, &rest, ALL, false, &mut Bare);
        assert!(second.body.starts_with("<div class=\"c\" style="));
        assert!(second.body.contains("two") && second.body.contains("three"));
        assert!(!second.body.contains(">one"));
    }

    #[test]
    fn places_other_text_leads_to_get_ids() {
        let text = "<apo-at n=\"5\"/><p id=q>one</p><apo-at n=\"9\"/>two";
        let piece = write(text, &Cursor::default(), ALL, false, &mut Bare);
        assert_eq!(piece.ids[0], ("q".into(), "q".into()));
        assert_eq!(piece.ids[1], ("5".into(), "q".into()));
        assert_eq!(piece.ids[2].0, "9");
        assert_eq!(piece.marks[0].cursor.offset, 0);
    }

    #[test]
    fn the_head_says_how_a_page_looks() {
        let head = head(
            "<!DOCTYPE html><html lang=he dir=rtl><head><title> A &amp; B </title>\
             <link rel=stylesheet href=a.css><style>p{x:y}</style></head><body class=c>text",
        );
        assert_eq!(head.title, "A & B");
        assert!(head.directed);
        assert_eq!(head.body, " class=\"c\"");
        assert_eq!(
            head.sheets,
            [Sheet::Address("a.css".into()), Sheet::Text("p{x:y}".into())]
        );
    }

    #[test]
    fn any_input_is_cut_into_all_its_pieces() {
        let seed = "<div a='1'><p>x &amp; y<table><tr><td>z</table>\
                    <![CDATA[q]]><!-- c --><ol><li>é<script>s</script>";
        let mut state = 7u32;
        for round in 0..400 {
            let mut bytes = seed.repeat(3).into_bytes();
            for _ in 0..6 {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let at = (state >> 8) as usize % bytes.len();
                bytes[at] = b"<>/&'\"=! x"[(state >> 4) as usize % 10];
            }
            bytes.truncate(bytes.len() - round % 60);
            let text = String::from_utf8_lossy(&bytes);
            head(&text);
            let limit = Limit {
                bytes: 16,
                anywhere: round % 2 == 0,
            };
            let mut cursor = Cursor::default();
            loop {
                let piece = write(&text, &cursor, limit, false, &mut Bare);
                let Some(rest) = piece.rest else { break };
                assert!(rest.offset > cursor.offset);
                cursor = rest;
            }
        }
    }

    #[test]
    fn deep_nesting_is_flattened() {
        let text = format!("{}deep", "<div><b>".repeat(20_000));
        let piece = write(&text, &Cursor::default(), ALL, false, &mut Bare);
        assert!(piece.body.contains("deep"));
        assert!(piece.body.matches("<div").count() <= MAX_DEPTH);
    }
}
