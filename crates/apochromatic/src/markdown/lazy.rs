//! A column that makes and lays out only the children near the part of the document in view, so a long document costs
//! no more than a short one.
//!
//! The heights of the others are estimated. When a better height is learned for something above the view, what is in
//! view must not move, so each column says how far it moved in [`Eye::shift`] and [`super::find::held`] scrolls along by as much.
//! Columns inside columns work out which part of them is in view from what the one around them tells them.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::mouse::{self, Cursor};
use iced::{Element, Event, Length, Pixels, Point, Rectangle, Size, Theme, Vector, window};

/// How far above and below the view children are made, so most scrolling needs no new layout.
const MARGIN: f32 = 600.0;
/// The height a view is taken to have before it was drawn.
const FIRST_VIEW: f32 = 1200.0;

/// What the columns of a document know about the part of it in view.
#[derive(Debug, Default)]
pub struct Eye {
    /// The top and bottom of the view, from the top of the column being laid out.
    window: Cell<(f32, f32)>,
    /// How far what is at the top of the view moved in the last layout.
    shift: Cell<f32>,
    /// The paper or picture being drawn takes in all of the document.
    whole: Cell<bool>,
}

impl Eye {
    /// For a document drawn from its first line to its last.
    pub fn whole() -> Rc<Self> {
        let eye = Self::default();
        eye.whole.set(true);
        Rc::new(eye)
    }

    pub fn sees_all(&self) -> bool {
        self.whole.get()
    }

    /// How far to scroll after a layout to keep in view what was.
    pub fn take_shift(&self) -> f32 {
        self.shift.take()
    }
}

/// Makes a child, given its number and the width it has.
type Make<'a, Message> = Box<dyn Fn(usize, f32) -> Element<'a, Message> + 'a>;
/// Guesses a child's height, given its number and the width it has.
type Guess<'a> = Box<dyn Fn(usize, f32) -> f32 + 'a>;

pub struct Column<'a, Message> {
    eye: Rc<Eye>,
    /// Holds all the others, and so follows the scrolling.
    outermost: bool,
    count: usize,
    spacing: f32,
    make: Make<'a, Message>,
    guess: Guess<'a>,
    /// Children always made, such as the one being edited, which takes the keys even out of view.
    kept: Vec<usize>,
    /// The text size, a change of which makes the heights known no use.
    size: f32,
    /// As wide as its widest child, and at least this wide, rather than as wide as it can be.
    shrink: Option<f32>,
    children: Vec<(usize, Element<'a, Message>)>,
    made_for: f32,
}

impl<'a, Message> Column<'a, Message> {
    pub fn new(
        eye: Rc<Eye>,
        count: usize,
        guess: impl Fn(usize, f32) -> f32 + 'a,
        make: impl Fn(usize, f32) -> Element<'a, Message> + 'a,
    ) -> Self {
        Self {
            eye,
            outermost: false,
            count,
            spacing: 0.0,
            make: Box::new(make),
            guess: Box::new(guess),
            kept: Vec::new(),
            size: 0.0,
            shrink: None,
            children: Vec::new(),
            made_for: 0.0,
        }
    }

    pub fn outermost(mut self) -> Self {
        self.outermost = true;
        self
    }

    pub fn spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing;
        self
    }

    pub fn keep(mut self, kept: Vec<usize>) -> Self {
        self.kept = kept;
        self
    }

    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.size = size.into().0;
        self
    }

    pub fn shrink(mut self, least: f32) -> Self {
        self.shrink = Some(least);
        self
    }
}

#[derive(Default)]
struct State {
    /// Every child's height, and whether it was measured or guessed.
    heights: Vec<(f32, bool)>,
    /// The width and text size the heights are for.
    laid: (f32, f32),
    /// The view in the outermost column, from its top.
    window: (f32, f32),
    /// The part of it the children were made for.
    made: (f32, f32),
    height: f32,
    trees: Vec<(usize, Tree)>,
}

/// The first of `heights` that ends below `top`, and where it starts.
fn first_below(heights: &[(f32, bool)], spacing: f32, top: f32) -> (usize, f32) {
    let mut y = 0.0;
    for (index, (height, _)) in heights.iter().enumerate() {
        if y + height > top || index + 1 == heights.len() {
            return (index, y);
        }
        y += height + spacing;
    }
    (0, 0.0)
}

impl<'a, Message: 'a> Widget<Message, Theme, iced::Renderer> for Column<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            window: (0.0, FIRST_VIEW),
            ..State::default()
        })
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            match self.shrink {
                Some(_) => Length::Shrink,
                None => Length::Fill,
            },
            Length::Shrink,
        )
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let state = tree.state.downcast_mut::<State>();
        let width = limits.max().width;
        let (top, bottom) = if self.eye.sees_all() {
            (0.0, f32::INFINITY)
        } else if self.outermost {
            state.window
        } else {
            self.eye.window.get()
        };
        if self.made_for != width {
            self.children.clear();
            self.made_for = width;
        }

        // What was at the top of the view stays there, so it is found by the heights as they last were.
        let before = std::mem::take(&mut state.heights);
        let same_width = state.laid == (width, self.size);
        state.laid = (width, self.size);
        let mut heights: Vec<(f32, bool)> = if same_width && before.len() == self.count {
            before.clone()
        } else {
            (0..self.count)
                .map(|index| match before.get(index) {
                    Some(&(height, true)) if same_width => (height, true),
                    _ => ((self.guess)(index, width).max(0.0), false),
                })
                .collect()
        };
        let seen = if before.is_empty() { &heights } else { &before };
        let (first, first_top) = first_below(seen, self.spacing, top);
        let first = first.min(self.count.saturating_sub(1));

        let mut old: HashMap<usize, Tree> = state.trees.drain(..).collect();
        let mut elements: HashMap<usize, Element<'a, Message>> = self.children.drain(..).collect();
        let mut made: Vec<(usize, Element<'a, Message>, Tree, layout::Node)> = Vec::new();
        let child_limits = layout::Limits::new(Size::ZERO, Size::new(width, f32::INFINITY));
        let eye = Rc::clone(&self.eye);
        let mut lay = |index: usize, at: f32| {
            let old = old.remove(&index);
            let (mut element, mut tree) = match elements.remove(&index) {
                Some(element) => {
                    let tree = old.unwrap_or_else(|| Tree::new(&element));
                    (element, tree)
                }
                None => {
                    let element = (self.make)(index, width);
                    let tree = match old {
                        Some(mut tree) => {
                            tree.diff(&element);
                            tree
                        }
                        None => Tree::new(&element),
                    };
                    (element, tree)
                }
            };
            eye.window.set((top - at, bottom - at));
            eye.shift.set(0.0);
            let node = element
                .as_widget_mut()
                .layout(&mut tree, renderer, &child_limits);
            let height = node.size().height;
            made.push((index, element, tree, node));
            (height, eye.shift.replace(0.0))
        };

        let mut inner = 0.0;
        if self.count > 0 {
            let mut y = first_top;
            let mut index = first;
            while index < self.count && y < bottom + MARGIN {
                let (height, shift) = lay(index, y);
                if index == first && y < top {
                    inner = shift;
                }
                heights[index] = (height, true);
                y += height + self.spacing;
                index += 1;
            }
            let end = index;
            let mut y = first_top;
            let mut index = first;
            while index > 0 && y > top - MARGIN {
                index -= 1;
                let (height, _) = lay(index, y - self.spacing - heights[index].0);
                heights[index] = (height, true);
                y -= height + self.spacing;
            }
            let near = index..end;
            self.kept.sort_unstable();
            self.kept.dedup();
            for &index in &self.kept {
                if index < self.count && !near.contains(&index) {
                    let above = heights[..index].iter().map(|(height, _)| height);
                    let y = above.sum::<f32>() + self.spacing * index as f32;
                    heights[index] = (lay(index, y).0, true);
                }
            }
        }
        made.sort_unstable_by_key(|(index, ..)| *index);

        let mut offsets = made.iter().map(|(index, ..)| *index).peekable();
        let mut places = Vec::with_capacity(made.len());
        let mut y = 0.0;
        let mut now = 0.0;
        for (index, (height, _)) in heights.iter().enumerate() {
            if index == first {
                now = y;
            }
            if offsets.next_if_eq(&index).is_some() {
                places.push(y);
            }
            y += height + self.spacing;
        }
        let height = (y - self.spacing).max(0.0);
        let shift = now - first_top + inner;
        eye.shift.set(shift);
        if self.outermost {
            state.window = (top + shift, bottom + shift);
            state.made = (state.window.0 - MARGIN, state.window.1 + MARGIN);
        }
        state.height = height;
        state.heights = heights;

        let mut widest: f32 = self.shrink.unwrap_or(width);
        let mut nodes = Vec::with_capacity(made.len());
        for ((index, element, tree, node), y) in made.into_iter().zip(places) {
            widest = widest.max(node.size().width);
            nodes.push(node.move_to(Point::new(0.0, y)));
            self.children.push((index, element));
            state.trees.push((index, tree));
        }
        layout::Node::with_children(Size::new(widest, height), nodes)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        let state = tree.state.downcast_mut::<State>();
        operation.traverse(&mut |operation| {
            for (((_, child), (_, tree)), layout) in self
                .children
                .iter_mut()
                .zip(&mut state.trees)
                .zip(layout.children())
            {
                child
                    .as_widget_mut()
                    .operate(tree, layout, renderer, operation);
            }
        });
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
        let state = tree.state.downcast_mut::<State>();
        if self.outermost
            && matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            && !self.eye.sees_all()
        {
            let top = viewport.y - layout.bounds().y;
            state.window = (top, top + viewport.height);
            if state.window.0.max(0.0) < state.made.0.max(0.0)
                || state.window.1.min(state.height) > state.made.1
            {
                shell.invalidate_layout();
            }
        }
        for (((_, child), (_, tree)), layout) in self
            .children
            .iter_mut()
            .zip(&mut state.trees)
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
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
        let state = tree.state.downcast_ref::<State>();
        for (((_, child), (_, tree)), layout) in self
            .children
            .iter()
            .zip(&state.trees)
            .zip(layout.children())
            .filter(|(_, layout)| layout.bounds().intersects(viewport))
        {
            child
                .as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        self.children
            .iter()
            .zip(&state.trees)
            .zip(layout.children())
            .map(|(((_, child), (_, tree)), layout)| {
                child
                    .as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        let state = tree.state.downcast_mut::<State>();
        let overlays: Vec<_> = self
            .children
            .iter_mut()
            .zip(&mut state.trees)
            .zip(layout.children())
            .filter_map(|(((_, child), (_, tree)), layout)| {
                child
                    .as_widget_mut()
                    .overlay(tree, layout, renderer, viewport, translation)
            })
            .collect();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

impl<'a, Message: 'a> From<Column<'a, Message>> for Element<'a, Message> {
    fn from(column: Column<'a, Message>) -> Self {
        Element::new(column)
    }
}
