//! Flat buttons. A state is a plain fill that is there the moment it
//! applies, so a window with nothing going on has nothing to draw.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay};
use iced::keyboard::{self, key};
use iced::mouse::{self, Cursor};
use iced::{
    Background, Border, Color, Element, Event, Length, Padding, Rectangle, Theme, Vector, touch,
    window,
};

use super::font::Type;
use super::icon::Icon;
use super::style::{DISABLED, state_fill};
use super::{Scheme, faded, shape};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The main action: ink with paper colored text.
    Filled,
    /// A second action, told from text around it by a hairline.
    Outlined,
    /// Nothing but its content until pointed at or selected.
    Plain,
    /// A list row, with its content at the start.
    Row,
    /// A tab, in quiet text until selected.
    Tab,
}

/// The size of the icon in a button.
pub const ICON: f32 = 20.0;
/// The height of every button but the large ones.
pub const HEIGHT: f32 = 32.0;
/// The height and corners of the start screen's buttons.
const LARGE_HEIGHT: f32 = 36.0;
const LARGE_RADIUS: f32 = 10.0;
/// Between a button's icon and its label.
const GAP: f32 = 7.0;
/// Beside a label, and beside an icon in front of one, which has some
/// clear space of its own.
const LABEL_PADDING: f32 = 10.0;
const ICON_PADDING: f32 = 8.0;
/// What a large button has more of beside its label.
const LARGE_PADDING: f32 = 3.0;

/// Side padding of tab labels, kept small so fixed tabs fit narrow panels.
const TAB_PADDING: f32 = 4.0;

enum Content<'a, Message> {
    Icon(Icon),
    Label {
        icon: Option<Icon>,
        label: String,
        shortcut: Option<String>,
    },
    Custom(Element<'a, Message>),
}

pub struct Button<'a, Message> {
    content: Content<'a, Message>,
    kind: Kind,
    large: bool,
    unpadded: bool,
    selected: bool,
    width: Length,
    height: Option<f32>,
    on_press: Option<Message>,
}

/// A button with a text label.
pub fn button<'a, Message: Clone + 'a>(
    kind: Kind,
    label: impl Into<String>,
) -> Button<'a, Message> {
    Button::new(
        Content::Label {
            icon: None,
            label: label.into(),
            shortcut: None,
        },
        kind,
    )
}

/// A button with a leading icon and a label.
pub fn with_icon<'a, Message: Clone + 'a>(
    kind: Kind,
    icon: Icon,
    label: impl Into<String>,
) -> Button<'a, Message> {
    Button::new(
        Content::Label {
            icon: Some(icon),
            label: label.into(),
            shortcut: None,
        },
        kind,
    )
}

/// An icon button.
pub fn icon_button<'a, Message: Clone + 'a>(icon: Icon) -> Button<'a, Message> {
    Button::new(Content::Icon(icon), Kind::Plain)
}

/// A button around any content, such as a list row.
pub fn custom<'a, Message: Clone + 'a>(
    kind: Kind,
    content: impl Into<Element<'a, Message>>,
) -> Button<'a, Message> {
    Button::new(Content::Custom(content.into()), kind)
}

impl<'a, Message: Clone + 'a> Button<'a, Message> {
    fn new(content: Content<'a, Message>, kind: Kind) -> Self {
        let unpadded = matches!(content, Content::Icon(_));
        Self {
            content,
            kind,
            large: false,
            unpadded,
            selected: false,
            width: Length::Shrink,
            height: None,
            on_press: None,
        }
    }

    fn build(self) -> Built<'a, Message> {
        let symbol = |glyph| super::symbol::tool(glyph, ICON);
        let text = |label: String, style: Type| {
            super::font::styled(label, style).wrapping(iced::widget::text::Wrapping::None)
        };
        let more = if self.large { LARGE_PADDING } else { 0.0 };
        let (mut start, mut end) = (LABEL_PADDING + more, LABEL_PADDING + more);
        let content = match self.content {
            Content::Icon(glyph) => symbol(glyph),
            Content::Label {
                icon,
                label,
                shortcut,
            } => {
                if icon.is_some() {
                    start = ICON_PADDING + more;
                }
                let mut parts: Vec<Element<'a, Message>> = Vec::new();
                parts.extend(icon.map(symbol));
                parts.push(text(label, Type::LabelLarge).into());
                parts.extend(shortcut.map(|keys| {
                    // Quieter than the label, in whatever color that has.
                    let filled = self.kind == Kind::Filled;
                    Element::from(text(keys, Type::BodySmall).style(move |theme: &Theme| {
                        let scheme = Scheme::of(theme);
                        iced::widget::text::Style {
                            color: Some(if filled {
                                faded(scheme.inverse_on_surface, 0.65)
                            } else {
                                scheme.on_surface_variant
                            }),
                        }
                    }))
                }));
                super::dir::row(parts)
                    .spacing(GAP)
                    .align_y(iced::Center)
                    .into()
            }
            Content::Custom(element) => element,
        };
        if self.kind == Kind::Tab {
            (start, end) = (TAB_PADDING, TAB_PADDING);
        }
        if self.unpadded {
            (start, end) = (0.0, 0.0);
        }
        Built {
            content,
            look: Look {
                kind: self.kind,
                radius: if self.large {
                    LARGE_RADIUS
                } else {
                    shape::SMALL
                },
                padding: super::dir::padding(0.0, end, 0.0, start),
                square: self.unpadded,
                selected: self.selected,
                width: self.width,
                height: self
                    .height
                    .unwrap_or(if self.large { LARGE_HEIGHT } else { HEIGHT }),
            },
            on_press: self.on_press,
        }
    }

    /// The size of the start screen's buttons.
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }

    /// Names the keys that do the same, after the label.
    pub fn shortcut(mut self, keys: Option<String>) -> Self {
        if let Content::Label { shortcut, .. } = &mut self.content {
            *shortcut = keys;
        }
        self
    }

    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// Shows this as the one chosen, or as switched on.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    /// Lays custom content out as an icon's, centred without padding, so
    /// a narrow button such as a color swatch keeps its content whole.
    pub fn unpadded(mut self) -> Self {
        self.unpadded = true;
        self
    }

    /// Overrides the usual height.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }
}

/// How a button looks, apart from its content.
#[derive(Clone, Copy)]
struct Look {
    kind: Kind,
    radius: f32,
    padding: Padding,
    /// At least as wide as it is high.
    square: bool,
    selected: bool,
    width: Length,
    height: f32,
}

/// The widget a [`Button`] turns into.
struct Built<'a, Message> {
    content: Element<'a, Message>,
    look: Look,
    on_press: Option<Message>,
}

impl<Message> Built<'_, Message> {
    fn enabled(&self) -> bool {
        self.on_press.is_some()
    }
}

/// The colors of a button's ground, content and edge.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Colors {
    fill: Color,
    content: Color,
    edge: Option<Color>,
}

fn colors(scheme: &Scheme, kind: Kind, selected: bool, status: Status) -> Colors {
    let edge = (kind == Kind::Outlined).then_some(scheme.outline_variant);
    let plain = |fill, content| Colors {
        fill,
        content,
        edge,
    };
    let (hovered, pressed) = match status {
        Status::Disabled => {
            let ink = |strength| faded(scheme.on_surface, strength);
            return match kind {
                Kind::Filled => plain(scheme.selected, ink(DISABLED)),
                _ if selected => plain(scheme.selected, ink(DISABLED)),
                _ => plain(Color::TRANSPARENT, ink(DISABLED)),
            };
        }
        Status::Resting => (false, false),
        Status::Hovered => (true, false),
        Status::Pressed => (true, true),
    };
    let fill = state_fill(scheme, selected, hovered, pressed);
    match kind {
        // Ink cannot take a fill of ink: paper is mixed in instead.
        Kind::Filled => {
            let paper = if pressed {
                0.24
            } else if hovered {
                0.14
            } else {
                0.0
            };
            plain(
                super::blend(scheme.on_surface, scheme.inverse_on_surface, paper),
                scheme.inverse_on_surface,
            )
        }
        Kind::Tab if !(selected || hovered) => plain(fill, scheme.on_surface_variant),
        Kind::Tab | Kind::Outlined | Kind::Plain | Kind::Row => plain(fill, scheme.on_surface),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Disabled,
    Resting,
    Hovered,
    Pressed,
}

#[derive(Default)]
struct State {
    pressed: bool,
    focused: bool,
    /// Focus came from the keyboard, so the focus ring shows.
    focus_visible: bool,
    /// What the button was last drawn as, and whether with its focus ring.
    drawn: Option<(Status, bool)>,
}

impl State {
    fn status(&self, enabled: bool, over: bool) -> Status {
        match (enabled, self.pressed, over) {
            (false, ..) => Status::Disabled,
            (true, true, _) => Status::Pressed,
            (true, false, true) => Status::Hovered,
            (true, false, false) => Status::Resting,
        }
    }
}

impl Focusable for State {
    fn is_focused(&self) -> bool {
        self.focused
    }

    fn focus(&mut self) {
        self.focused = true;
        self.focus_visible = true;
    }

    fn unfocus(&mut self) {
        self.focused = false;
        self.focus_visible = false;
        self.pressed = false;
    }
}

impl<'a, Message: Clone + 'a> Widget<Message, Theme, iced::Renderer> for Built<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> iced::Size<Length> {
        iced::Size::new(self.look.width, Length::Fixed(self.look.height))
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let height = self.look.height;
        let padding = self.look.padding;
        // Reserve explicit widths before laying out icons and text. Otherwise
        // a long label may paint into a neighbour at narrow breakpoints.
        let content_limits = limits
            .width(self.look.width)
            .height(height)
            .shrink(padding)
            .loose();
        let content =
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, &content_limits);
        let content_size = content.size();
        let natural = if self.look.square {
            height
        } else {
            content_size.width + padding.x()
        };
        let size = limits.resolve(
            self.look.width,
            Length::Fixed(height),
            iced::Size::new(natural, height),
        );
        let room = size.width - padding.x() - content_size.width;
        let x = padding.left
            + if self.look.kind == Kind::Row {
                0.0
            } else {
                (room / 2.0).max(0.0)
            };
        let offset = Vector::new(
            super::motion::snap(x),
            super::motion::snap(((size.height - content_size.height) / 2.0).max(0.0)),
        );
        layout::Node::with_children(size, vec![content.translate(offset)])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        if self.enabled() {
            let state = tree.state.downcast_mut::<State>();
            operation.focusable(None, layout.bounds(), state);
        }
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout.children().next().unwrap(),
                renderer,
                operation,
            );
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
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().unwrap(),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let bounds = layout.bounds();
        let enabled = self.enabled();
        let state = tree.state.downcast_mut::<State>();
        if !enabled || matches!(event, Event::Window(window::Event::Unfocused)) {
            state.pressed = false;
        }
        if !shell.is_event_captured() {
            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                | Event::Touch(touch::Event::FingerPressed { .. }) => {
                    if enabled && cursor.is_over(bounds) {
                        state.pressed = true;
                        state.focus_visible = false;
                        shell.capture_event();
                    }
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                | Event::Touch(touch::Event::FingerLifted { .. }) => {
                    if state.pressed {
                        state.pressed = false;
                        if cursor.is_over(bounds)
                            && let Some(message) = &self.on_press
                        {
                            shell.publish(message.clone());
                        }
                        shell.capture_event();
                    }
                }
                Event::Touch(touch::Event::FingerLost { .. }) => state.pressed = false,
                Event::Keyboard(keyboard::Event::KeyPressed {
                    key: keyboard::Key::Named(key::Named::Enter | key::Named::Space),
                    ..
                }) if state.focused => {
                    if let Some(message) = &self.on_press {
                        state.pressed = true;
                        shell.publish(message.clone());
                        shell.capture_event();
                    }
                }
                Event::Keyboard(keyboard::Event::KeyReleased {
                    key: keyboard::Key::Named(key::Named::Enter | key::Named::Space),
                    ..
                }) if state.focused && state.pressed => {
                    state.pressed = false;
                    shell.capture_event();
                }
                _ => {}
            }
        }

        // Ask for a frame only when the button looks different from the one
        // on screen, so a pointer resting on it costs nothing.
        let look = (
            state.status(enabled, cursor.is_over(bounds)),
            state.focused && state.focus_visible,
        );
        if let Event::Window(window::Event::RedrawRequested(_)) = event {
            state.drawn = Some(look);
        } else if state.drawn.is_some_and(|drawn| drawn != look) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;
        let state = tree.state.downcast_ref::<State>();
        let scheme = Scheme::of(theme);
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let status = state.status(self.enabled(), cursor.is_over(bounds));
        let colors = colors(&scheme, self.look.kind, self.look.selected, status);
        let ringed = self.enabled() && state.focused && state.focus_visible;
        let (edge, width) = if ringed {
            (scheme.primary, FOCUS_RING)
        } else {
            (colors.edge.unwrap_or(Color::TRANSPARENT), 1.0)
        };
        if ringed || colors.edge.is_some() || colors.fill.a > 0.0 {
            renderer.fill_quad(
                Quad {
                    bounds,
                    border: Border {
                        color: edge,
                        width: if edge.a > 0.0 { width } else { 0.0 },
                        radius: self.look.radius.into(),
                    },
                    snap: true,
                    ..Quad::default()
                },
                Background::Color(colors.fill),
            );
        }
        // Content too wide for the button, such as a long label in a
        // narrow sidebar, is cut off at the button's edge.
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            &renderer::Style {
                text_color: colors.content,
            },
            layout.children().next().unwrap(),
            cursor,
            &clip,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.enabled() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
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
            layout.children().next().unwrap(),
            renderer,
            viewport,
            translation,
        )
    }
}

/// Inset so keyboard navigation never draws over an adjacent hit target.
const FOCUS_RING: f32 = 2.0;

impl<'a, Message: Clone + 'a> From<Button<'a, Message>> for Element<'a, Message> {
    fn from(button: Button<'a, Message>) -> Self {
        Element::new(button.build())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let relative = |c: Color| {
            let [r, g, b, _] = c.into_linear();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (relative(a), relative(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn every_button_reads_in_every_state() {
        for dark in [false, true] {
            let scheme = Scheme::new(crate::scheme::DEFAULT_SEED, dark);
            for ground in [scheme.surface, scheme.menu, scheme.side] {
                for kind in [
                    Kind::Filled,
                    Kind::Outlined,
                    Kind::Plain,
                    Kind::Row,
                    Kind::Tab,
                ] {
                    for selected in [false, true] {
                        for status in [Status::Resting, Status::Hovered, Status::Pressed] {
                            let look = colors(&scheme, kind, selected, status);
                            let under = crate::blend(ground, faded(look.fill, 1.0), look.fill.a);
                            let found = contrast(look.content, under);
                            assert!(
                                found >= 4.5,
                                "{kind:?} {status:?} selected {selected} dark {dark}: {found}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A pointer that comes to rest on a button gets one frame to show it,
    /// and then the window is left alone.
    #[test]
    fn a_pointer_resting_on_a_button_asks_for_one_frame() {
        use iced::advanced::clipboard;
        use iced::advanced::renderer::Headless;
        use iced_test::futures::futures::executor::block_on;
        use iced_test::runtime::user_interface::{Cache, State, UserInterface};

        let settings = iced::Settings::default();
        let mut renderer = block_on(<iced::Renderer as Headless>::new(
            settings.default_font,
            settings.default_text_size,
            Some("tiny-skia"),
        ))
        .expect("software renderer");
        let size = iced::Size::new(200.0, 60.0);
        let widgets: [Element<'_, ()>; 3] = [
            icon_button(Icon::Info).on_press(()).into(),
            with_icon(Kind::Filled, Icon::Info, "Open")
                .on_press(())
                .into(),
            crate::component::toggle_tool(Icon::Info, "Info", true, ()),
        ];
        for widget in widgets {
            let mut interface = UserInterface::build(widget, size, Cache::new(), &mut renderer);
            let mut messages = Vec::new();
            let mut send = |event: Event| {
                let (state, _) = interface.update(
                    &[event],
                    Cursor::Available(iced::Point::new(12.0, 12.0)),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
                match state {
                    State::Updated { redraw_request, .. } => redraw_request,
                    State::Outdated => panic!("the layout must hold"),
                }
            };
            let frame = || Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
            let moved = || {
                Event::Mouse(mouse::Event::CursorMoved {
                    position: iced::Point::new(12.0, 12.0),
                })
            };
            send(frame());
            send(moved());
            send(frame());
            // The tooltip may wait for its moment; no frame may ask for the
            // next one right away.
            assert_ne!(send(frame()), window::RedrawRequest::NextFrame);
            assert_ne!(send(moved()), window::RedrawRequest::NextFrame);
            assert_ne!(send(frame()), window::RedrawRequest::NextFrame);
        }
    }
}
