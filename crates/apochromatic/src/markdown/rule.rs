//! A horizontal rule or a picture in the document, which a click or a drag across selects whole.

use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse;
use iced::advanced::renderer;
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell};
use iced::keyboard::{self, key};
use iced::{Color, Element, Event, Length, Rectangle, Size, Theme};

use super::leaf::{Edit, Leave};

/// What a key asks of the rule, in its editing session.
type OnEdit<'a, Message> = Box<dyn Fn(Edit) -> Message + 'a>;

pub struct Rule<'a, Message> {
    line: Element<'a, Message>,
    /// How far above and below the line presses reach and the selection shows.
    reach: f32,
    /// The selection takes it in, and shows in this color.
    selected: Option<Color>,
    /// The selection shows over it rather than under, as a picture would hide it.
    over: bool,
    /// It is all the selection, in this editing session, and takes the keys.
    editing: Option<(u64, OnEdit<'a, Message>)>,
    on_pick: Option<Box<dyn Fn() -> Message + 'a>>,
    /// A drag from a paragraph reached it.
    on_sweep: Option<Box<dyn Fn() -> Message + 'a>>,
}

impl<'a, Message> Rule<'a, Message> {
    pub fn new(line: impl Into<Element<'a, Message>>, reach: f32) -> Self {
        Self {
            line: line.into(),
            reach,
            selected: None,
            over: false,
            editing: None,
            on_pick: None,
            on_sweep: None,
        }
    }

    pub fn selected(mut self, color: Color) -> Self {
        self.selected = Some(color);
        self
    }

    pub fn over(mut self) -> Self {
        self.over = true;
        self
    }

    pub fn editing(mut self, session: u64, on_edit: impl Fn(Edit) -> Message + 'a) -> Self {
        self.editing = Some((session, Box::new(on_edit)));
        self
    }

    pub fn on_pick(mut self, on_pick: impl Fn() -> Message + 'a) -> Self {
        self.on_pick = Some(Box::new(on_pick));
        self
    }

    pub fn sweeping(mut self, on_sweep: impl Fn() -> Message + 'a) -> Self {
        self.on_sweep = Some(Box::new(on_sweep));
        self
    }

    fn area(&self, layout: Layout<'_>) -> Rectangle {
        let bounds = layout.bounds();
        Rectangle {
            y: bounds.y - self.reach,
            height: bounds.height + 2.0 * self.reach,
            ..bounds
        }
    }
}

#[derive(Default)]
struct State {
    /// The left button is down, wherever it went down.
    held: bool,
    /// The drag over it was told of, until it leaves.
    swept: bool,
    session: u64,
    /// The session in which another widget took the keys.
    blurred: Option<u64>,
}

impl<Message> Widget<Message, Theme, iced::Renderer> for Rule<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.line)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.line));
    }

    fn size(&self) -> Size<Length> {
        self.line.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let line = self
            .line
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::Node::with_children(line.size(), vec![line])
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let area = self.area(layout);
        let state = tree.state.downcast_mut::<State>();
        if let Some((session, _)) = &self.editing
            && state.session != *session
        {
            state.session = *session;
            state.blurred = None;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                state.held = true;
                if !cursor.is_over(area) {
                    if self.editing.is_some() {
                        state.blurred = Some(state.session);
                    }
                    return;
                }
                state.blurred = None;
                if let Some(on_pick) = &self.on_pick {
                    shell.publish(on_pick());
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.held = false;
                state.swept = false;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let over = cursor.is_over(area);
                if let Some(on_sweep) = &self.on_sweep
                    && state.held
                    && over
                    && !state.swept
                {
                    shell.publish(on_sweep());
                }
                state.swept = over && state.held;
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                modifiers,
                text,
                ..
            }) => {
                let Some((session, on_edit)) = &self.editing else {
                    return;
                };
                if state.blurred == Some(*session) {
                    return;
                }
                let edit = if modifiers.command() {
                    match key.to_latin(*physical_key) {
                        Some(letter @ ('c' | 'x')) => Some(Edit::Copy { cut: letter == 'x' }),
                        _ => None,
                    }
                } else {
                    match modified_key.as_ref() {
                        keyboard::Key::Named(key::Named::Backspace | key::Named::Delete) => {
                            Some(Edit::Delete(0..0))
                        }
                        keyboard::Key::Named(key::Named::Escape) => Some(Edit::Exit),
                        keyboard::Key::Named(key::Named::ArrowUp | key::Named::ArrowLeft) => {
                            Some(Edit::Leave(Leave::Back))
                        }
                        keyboard::Key::Named(key::Named::ArrowDown | key::Named::ArrowRight) => {
                            Some(Edit::Leave(Leave::Forward))
                        }
                        _ => text
                            .as_deref()
                            .map(|text| {
                                text.chars()
                                    .filter(|character| !character.is_control())
                                    .collect::<String>()
                            })
                            .filter(|typed| !typed.is_empty())
                            .map(Edit::Insert),
                    }
                };
                if let Some(edit) = edit {
                    shell.publish(on_edit(edit));
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let selection = |renderer: &mut iced::Renderer| {
            if let Some(color) = self.selected {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: self.area(layout),
                        border: iced::border::rounded(4),
                        ..renderer::Quad::default()
                    },
                    color,
                );
            }
        };
        if !self.over {
            selection(renderer);
        }
        if let Some(line) = layout.children().next() {
            self.line.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                line,
                cursor,
                viewport,
            );
        }
        if self.over {
            renderer.with_layer(self.area(layout), |renderer| selection(renderer));
        }
    }
}

impl<'a, Message: 'a> From<Rule<'a, Message>> for Element<'a, Message> {
    fn from(rule: Rule<'a, Message>) -> Self {
        Element::new(rule)
    }
}
