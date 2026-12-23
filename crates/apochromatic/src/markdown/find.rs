//! Finding text in a Markdown document: marking matches in the spans each
//! paragraph, heading and code line is drawn from, and scrolling to the
//! current match.

use std::any::Any;
use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::text::Highlight;
use iced::advanced::widget::operation::{Operation, Outcome, Scrollable};
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::mouse::{self, Cursor};
use iced::widget::Id;
use iced::widget::markdown::Uri;
use iced::widget::scrollable::AbsoluteOffset;
use iced::widget::text::Span;
use iced::{Color, Element, Event, Length, Rectangle, Size, Theme, Vector, border};

use super::lazy::Eye;
use super::page::{Item, Leaf, each_leaf};

pub type Spans = Vec<Span<'static, Uri>>;

/// The matches of a search, counted through all of the document, of which
/// only a part is ever drawn.
#[derive(Debug, Default)]
pub struct Found {
    /// The leaves with matches, and how many there are before each.
    leaves: Vec<(u32, usize)>,
    pub count: usize,
}

impl Found {
    pub fn new(items: &[Item], query: &str) -> Self {
        let mut found = Self::default();
        let query = query.trim();
        if query.is_empty() {
            return found;
        }
        each_leaf(items, false, &mut |leaf, _| {
            if let Leaf::Text(text) = leaf {
                let count = find_all(&text.shown(), query).len();
                if count > 0 {
                    found.leaves.push((text.index, found.count));
                    found.count += count;
                }
            }
        });
        found
    }

    /// The leaf that has match `number`.
    pub fn leaf(&self, number: usize) -> Option<usize> {
        let after = self.leaves.partition_point(|(_, before)| *before <= number);
        let (leaf, _) = self.leaves.get(after.checked_sub(1)?)?;
        (number < self.count).then_some(*leaf as usize)
    }

    /// How many matches there are before those of `leaf`.
    fn before(&self, leaf: u32) -> usize {
        self.leaves
            .binary_search_by_key(&leaf, |(leaf, _)| *leaf)
            .map_or(0, |at| self.leaves[at].1)
    }
}

/// The search as the document is drawn: what to find, and which match is
/// the current one.
pub struct Finder<'a> {
    query: &'a str,
    current: Option<usize>,
    found: &'a Found,
    match_color: Color,
    current_color: Color,
}

impl<'a> Finder<'a> {
    pub fn new(
        query: &'a str,
        current: Option<usize>,
        found: &'a Found,
        match_color: Color,
        current_color: Color,
    ) -> Self {
        Self {
            query: query.trim(),
            current,
            found,
            match_color,
            current_color,
        }
    }

    /// `spans` of a leaf with the matches highlighted, and whether the current match
    /// is among them.
    pub fn mark(&self, leaf: u32, spans: Spans) -> (Spans, bool) {
        if self.query.is_empty() {
            return (spans, false);
        }
        let text: String = spans.iter().map(|span| span.text.as_ref()).collect();
        let found = find_all(&text, self.query);
        if found.is_empty() {
            return (spans, false);
        }
        let first = self.found.before(leaf);
        let current = self
            .current
            .filter(|current| (first..first + found.len()).contains(current))
            .map(|current| current - first);

        let mut marked = Vec::with_capacity(spans.len() + found.len() * 2);
        let mut start = 0;
        for span in &spans {
            let end = start + span.text.len();
            // Cut the span where matches start and end inside it.
            let mut cuts = vec![start, end];
            for range in &found {
                for cut in [range.start, range.end] {
                    if cut > start && cut < end {
                        cuts.push(cut);
                    }
                }
            }
            cuts.sort_unstable();
            cuts.dedup();
            for piece in cuts.windows(2) {
                let (from, to) = (piece[0], piece[1]);
                let mut part = span.clone();
                part.text = Cow::Owned(text[from..to].to_owned());
                if let Some(index) = found
                    .iter()
                    .position(|range| range.start <= from && to <= range.end)
                {
                    let color = if Some(index) == current {
                        self.current_color
                    } else {
                        self.match_color
                    };
                    part.highlight = Some(Highlight {
                        background: color.into(),
                        border: border::rounded(2),
                    });
                }
                marked.push(part);
            }
            start = end;
        }
        (marked, current.is_some())
    }
}

/// Where `needle` occurs in `haystack`, ignoring case, without overlaps.
pub fn find_all(haystack: &str, needle: &str) -> Vec<Range<usize>> {
    if needle.is_empty() {
        return Vec::new();
    }
    if haystack.is_ascii() && needle.is_ascii() {
        return find_ascii(haystack.as_bytes(), needle.as_bytes());
    }
    let lower = haystack.to_lowercase();
    let needle_lower = needle.to_lowercase();
    // Lowercasing keeps byte offsets only when no character changes length;
    // otherwise match the case as typed.
    let (haystack, needle) = if lower.len() == haystack.len() {
        (lower.as_str(), needle_lower.as_str())
    } else {
        (haystack, needle)
    };
    haystack
        .match_indices(needle)
        .map(|(start, found)| start..start + found.len())
        .collect()
}

/// As above for plain letters, without making a copy of the text to search.
fn find_ascii(haystack: &[u8], needle: &[u8]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let first = needle[0].to_ascii_lowercase();
    let mut at = 0;
    while at + needle.len() <= haystack.len() {
        let end = at + needle.len();
        if haystack[at].to_ascii_lowercase() == first
            && haystack[at..end].eq_ignore_ascii_case(needle)
        {
            found.push(at..end);
            at = end;
        } else {
            at += 1;
        }
    }
    found
}

/// Something added to an element without changing how it looks.
struct Wrapped<'a, Message> {
    content: Element<'a, Message>,
    role: Role,
}

enum Role {
    /// What `Reveal` goes to.
    Goal,
    /// Scrolls the scrollable of this name inside it along with what a
    /// layout moved.
    Held(Rc<Eye>, Id),
}

/// Tells the current match, or the heading a link goes to, from other
/// widgets reporting to operations.
struct Goal;

pub fn goal<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Wrapped {
        content: content.into(),
        role: Role::Goal,
    })
}

/// `content`, whose scrollable `id` holds a lazy column seen through `eye`.
pub fn held<'a, Message: 'a>(
    eye: Rc<Eye>,
    id: Id,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Wrapped {
        content: content.into(),
        role: Role::Held(eye, id),
    })
}

struct ScrollBy<'a>(&'a Id, f32);

impl Operation for ScrollBy<'_> {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id == Some(self.0) {
            let offset = AbsoluteOffset { x: 0.0, y: self.1 };
            state.scroll_by(offset, bounds, content_bounds);
        }
    }
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Wrapped<'a, Message> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let content = self.content.as_widget_mut();
        let node = content.layout(&mut tree.children[0], renderer, limits);
        if let Role::Held(eye, id) = &self.role {
            let shift = eye.take_shift();
            if shift.abs() > 0.01 {
                content.operate(
                    &mut tree.children[0],
                    Layout::new(&node),
                    renderer,
                    &mut ScrollBy(id, shift),
                );
            }
        }
        node
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if matches!(self.role, Role::Goal) {
            operation.custom(None, layout.bounds(), &mut Goal);
        }
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

/// Finds how far to scroll the scrollable `id` so the current match sits a
/// third of the way down, when it is not already in view, or so a heading
/// is at the top.
pub struct Reveal {
    id: Id,
    covered: f32,
    at_top: bool,
    scroll: Option<(Rectangle, Rectangle, Vector)>,
    target: Option<Rectangle>,
}

impl Reveal {
    pub fn new(id: Id, covered: f32) -> Self {
        Self {
            id,
            covered,
            at_top: false,
            scroll: None,
            target: None,
        }
    }

    pub fn at_top(mut self) -> Self {
        self.at_top = true;
        self
    }
}

impl Operation<Option<f32>> for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Option<f32>>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.id) {
            self.scroll = Some((bounds, content_bounds, translation));
        }
    }

    fn custom(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Any) {
        if state.is::<Goal>() && self.target.is_none() {
            self.target = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<Option<f32>> {
        let (Some((bounds, content, translation)), Some(target)) = (self.scroll, self.target)
        else {
            return Outcome::Some(None);
        };
        // The match's place in the content, and the part now in view.
        let top = target.y - content.y;
        if self.at_top {
            let room = (content.height - bounds.height).max(0.0);
            let y = (top - self.covered - 16.0).clamp(0.0, room);
            return Outcome::Some(((y - translation.y).abs() > 1.0).then_some(y));
        }
        let shown = translation.y + self.covered..translation.y + bounds.height;
        if top >= shown.start && top + target.height <= shown.end {
            return Outcome::Some(None);
        }
        let anchor = self.covered + (bounds.height - self.covered).max(0.0) / 3.0;
        Outcome::Some(Some((top - anchor).max(0.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::commonmark;
    use super::super::page::{Page, slug};
    use super::*;

    #[test]
    fn search_reveals_a_match_behind_the_toolbar() {
        let mut reveal = Reveal::new(Id::unique(), 56.0);
        let bounds = Rectangle {
            height: 356.0,
            ..Rectangle::default()
        };
        reveal.scroll = Some((bounds, bounds, Vector::new(0.0, 200.0)));
        let mut target = Rectangle {
            y: 244.0,
            height: 18.0,
            ..Rectangle::default()
        };
        reveal.target = Some(target);
        assert!(matches!(reveal.finish(), Outcome::Some(Some(y)) if y == 88.0));
        target.y = 256.0;
        reveal.target = Some(target);
        assert!(matches!(reveal.finish(), Outcome::Some(None)));
    }

    #[test]
    fn finds_every_match_ignoring_case() {
        assert_eq!(find_all("Rust and rust", "RUST"), vec![0..4, 9..13]);
        assert_eq!(find_all("aaaa", "aa"), vec![0..2, 2..4]);
        assert!(find_all("text", "").is_empty());
    }

    #[test]
    fn marks_matches_across_spans() {
        let found = Found::default();
        let finder = Finder::new("ld te", None, &found, Color::BLACK, Color::WHITE);
        let spans: Spans = vec![Span::new("bold"), Span::new(" text")];
        let (marked, current) = finder.mark(0, spans);
        let texts: Vec<&str> = marked.iter().map(|span| span.text.as_ref()).collect();
        assert_eq!(texts, ["bo", "ld", " te", "xt"]);
        assert!(marked[1].highlight.is_some() && marked[2].highlight.is_some());
        assert!(marked[0].highlight.is_none() && marked[3].highlight.is_none());
        assert!(!current);
    }

    #[test]
    fn numbers_matches_through_all_the_document() {
        let page = Page::new(commonmark::parse("a a\n\nb\n\n- A\n"), slug);
        let found = Found::new(&page.items, "a");
        assert_eq!(found.count, 3);
        let leaves: Vec<_> = (0..4).map(|number| found.leaf(number)).collect();
        assert_eq!(leaves, [Some(0), Some(0), Some(2), None]);
        let finder = Finder::new("a", Some(2), &found, Color::BLACK, Color::WHITE);
        assert!(!finder.mark(0, vec![Span::new("a a")]).1);
        assert!(finder.mark(2, vec![Span::new("A")]).1);
    }
}
