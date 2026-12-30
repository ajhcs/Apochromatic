//! Bars, panels, dialogs and fields built from iced widgets and this crate's buttons.

use std::time::Duration;

use crate::dir::row;
use crate::{column, row};
use iced::widget::{Space, container, opaque, rule, space, stack, text, text_input, tooltip};
use iced::{Center, Element, Fill, Length, Padding, Theme};

use super::button::{self, Button, Kind};
use super::font::{self, Type};
use super::icon::{self, Icon};
use super::{Scheme, shape, style};

/// Height of the toolbar along the top of a window.
pub const TOOLBAR_HEIGHT: f32 = 44.0;
/// Height of a second toolbar, such as the markup bar.
pub const SECONDARY_HEIGHT: f32 = 40.0;
pub const BAR_PADDING: f32 = 8.0;
/// Between buttons side by side.
pub const GROUP_GAP: f32 = 2.0;
pub const SIDE_SHEET_WIDTH: f32 = 320.0;
/// A resizable side sheet's width: the default, and the narrowest and
/// widest its edge can be dragged to.
pub const SIDE_SHEET_RESIZE: super::resize::Width =
    super::resize::Width::new(SIDE_SHEET_WIDTH, 280.0, 560.0);
const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

/// The docked toolbar along the top of a window, or the floating one
/// when bars float.
pub fn toolbar<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    bar(content, TOOLBAR_HEIGHT)
}

/// A second toolbar under the first, such as the markup bar.
pub fn secondary_toolbar<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
) -> Element<'a, Message> {
    bar(content, height)
}

/// Floating bars' inset from the window edges, and the gap between them.
pub const FLOATING_MARGIN: f32 = 16.0;
pub const FLOATING_GAP: f32 = 8.0;

fn bar<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
) -> Element<'a, Message> {
    let controls = container(content)
        .padding([0.0, BAR_PADDING])
        .width(Fill)
        .align_y(Center);
    if floating_bars_enabled() {
        controls.height(height).style(style::floating_bar).into()
    } else {
        // The hairline is the bar's last row of pixels.
        column![
            controls.height(height - 1.0).style(style::surface),
            rule::horizontal(1).style(style::divider)
        ]
        .into()
    }
}

static FLOATING_BARS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Makes document windows float their toolbars over the content and hide
/// them while the pointer is outside the window.
pub fn set_floating_bars(floating: bool) {
    FLOATING_BARS.store(floating, std::sync::atomic::Ordering::Relaxed);
}

pub fn floating_bars_enabled() -> bool {
    FLOATING_BARS.load(std::sync::atomic::Ordering::Relaxed)
}

/// A window's bars around its content. Docked, the top bar and then the
/// bottom one lie above the content. Floating, they lie over it, inset from
/// the window edges: the top bar at the top and the bottom bar at the
/// bottom, there only while `shown`.
pub fn window_bars<'a, Message: 'a>(
    top: Element<'a, Message>,
    bottom: Option<Element<'a, Message>>,
    content: Element<'a, Message>,
    shown: bool,
) -> Element<'a, Message> {
    // One tree in both modes, the content always the third child of the
    // first layer, so turning floating on or off, or hiding the bars,
    // keeps the content's state, such as the scroll position.
    let space = || -> Element<'a, Message> { iced::widget::space().into() };
    if !floating_bars_enabled() {
        return stack![
            column![top, bottom.unwrap_or_else(space), content]
                .height(Fill)
                .width(Fill),
            column![].width(Fill)
        ]
        .into();
    }
    // Presses on a bar never reach the content under it.
    let place = |bar: Element<'a, Message>| -> Element<'a, Message> {
        container(opaque(bar))
            .padding(FLOATING_MARGIN)
            .width(Fill)
            .into()
    };
    let (top, bottom) = if shown {
        (place(top), bottom.map_or_else(space, place))
    } else {
        (space(), space())
    };
    stack![
        column![space(), space(), content],
        column![top, iced::widget::space::vertical(), bottom]
            .width(Fill)
            .height(Fill)
    ]
    .into()
}

/// The room to leave inside a scrollable document, above and below it, for
/// bars that float over it: its first and last lines can be scrolled clear
/// of them. Docked bars cover nothing.
pub fn bar_insets(has_secondary: bool) -> (f32, f32) {
    if !floating_bars_enabled() {
        return (0.0, 0.0);
    }
    let room = |height| FLOATING_MARGIN + height + FLOATING_GAP;
    (
        room(TOOLBAR_HEIGHT),
        if has_secondary {
            room(SECONDARY_HEIGHT)
        } else {
            0.0
        },
    )
}

/// The icon and the name of the command that turns floating, auto-hiding
/// bars on and off.
pub fn floating_bars_command() -> (Icon, String) {
    if floating_bars_enabled() {
        (Icon::TopPanelOpen, crate::labels::get().keep_toolbar_shown)
    } else {
        (Icon::TopPanelClose, crate::labels::get().auto_hide_toolbar)
    }
}

/// Leaves room above and below `element` for floating bars, for
/// sidebars and panels the bars must not cover. The room takes the
/// sidebar color, so it reads as part of the sidebar while the bars hide.
pub fn between_bars<'a, Message: 'a>(
    element: Element<'a, Message>,
    top: f32,
    bottom: f32,
) -> Element<'a, Message> {
    container(column![
        iced::widget::space().height(top),
        element,
        iced::widget::space().height(bottom)
    ])
    .style(style::side)
    .into()
}

/// Width of an icon button in a toolbar, and of a divider with the space
/// around it.
pub const TOOL_WIDTH: f32 = button::HEIGHT;
pub const DIVIDER_WIDTH: f32 = 9.0;

/// Which toolbar slots fit in `available` pixels. Each slot is its width
/// and, for slots that may move into the overflow menu, its place in the
/// order they go, lowest first. Once anything goes, room is kept for the
/// "More" button.
pub fn fitting_slots(available: f32, slots: &[(f32, Option<u8>)]) -> Vec<bool> {
    let mut shown = vec![true; slots.len()];
    let used = |shown: &[bool]| -> f32 {
        slots
            .iter()
            .zip(shown)
            .filter(|(_, shown)| **shown)
            .map(|((width, _), _)| width + GROUP_GAP)
            .sum()
    };
    let mut order: Vec<(u8, usize)> = slots
        .iter()
        .enumerate()
        .filter_map(|(index, (_, order))| order.map(|order| (order, index)))
        .collect();
    order.sort();
    let mut dropped = false;
    for (_, index) in order {
        let more = if dropped { TOOL_WIDTH + GROUP_GAP } else { 0.0 };
        if used(&shown) + more <= available {
            break;
        }
        shown[index] = false;
        dropped = true;
    }
    shown
}

/// The "More" button at the end of a toolbar, with a menu of the `groups`
/// that are not on it, `width` wide.
pub fn overflow<'a, Message: Clone + 'a>(
    groups: Vec<Element<'a, Message>>,
    width: f32,
    open: bool,
    on_toggle: Message,
    on_close: Message,
) -> Element<'a, Message> {
    let anchor = tip(
        button::icon_button(Icon::MoreVert)
            .selected(open)
            .on_press(on_toggle),
        crate::labels::get().more,
    );
    let content = open.then(|| {
        let mut menu = column![].width(width);
        for (index, group) in groups.into_iter().enumerate() {
            if index > 0 {
                menu =
                    menu.push(container(rule::horizontal(1).style(style::divider)).padding([4, 0]));
            }
            menu = menu.push(group);
        }
        super::popover::surface(menu)
    });
    super::popover::popover(anchor, content, on_close)
        .close_on_choice()
        .into()
}

/// Related buttons side by side, or a few choices with the one chosen
/// selected.
pub fn group<'a, Message: 'a, Item: Into<Element<'a, Message>>>(
    buttons: impl IntoIterator<Item = Item>,
) -> Element<'a, Message> {
    row(buttons.into_iter().map(Into::into))
        .spacing(GROUP_GAP)
        .align_y(Center)
        .into()
}

thread_local! {
    // Only consulted while constructing a tooltip. Each widget keeps a
    // copy, so showing a tooltip never reads another window's bar state.
    static TIP_GAP: std::cell::Cell<f32> = const { std::cell::Cell::new(4.0) };
}

fn primary_tip_gap(floating: bool, has_secondary: bool) -> f32 {
    // Buttons are centred in the primary row. The floating markup row
    // lives at the bottom of the window and needs no extra clearance.
    let below = if has_secondary && !floating {
        SECONDARY_HEIGHT
    } else {
        0.0
    };
    (TOOLBAR_HEIGHT - TOOL_WIDTH) / 2.0 + below + 4.0
}

/// Build one window's primary controls inside its responsive callback.
/// Restore the surrounding scope even if the builder exits early.
pub fn with_toolbar_tips<T>(has_secondary: bool, build: impl FnOnce() -> T) -> T {
    struct Restore(f32);
    impl Drop for Restore {
        fn drop(&mut self) {
            TIP_GAP.set(self.0);
        }
    }
    let gap = primary_tip_gap(floating_bars_enabled(), has_secondary);
    let _restore = Restore(TIP_GAP.replace(gap));
    build()
}

/// A plain tooltip below `content`.
pub fn tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    tooltip(
        content,
        container(font::styled(label, Type::BodySmall))
            .padding([4, 8])
            .style(style::tooltip),
        tooltip::Position::Bottom,
    )
    .gap(TIP_GAP.get())
    .delay(TOOLTIP_DELAY)
    .into()
}

/// A plain tooltip above `content`, for controls over something the
/// tooltip would cover below, such as a bar over a text field.
pub fn tip_above<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    tooltip(
        content,
        container(font::styled(label, Type::BodySmall))
            .padding([4, 8])
            .style(style::tooltip),
        tooltip::Position::Top,
    )
    .gap(4)
    .delay(TOOLTIP_DELAY)
    .into()
}

/// An icon button with a tooltip naming it.
pub fn tool<'a, Message: Clone + 'a>(
    glyph: Icon,
    label: impl text::IntoFragment<'a>,
    message: Option<Message>,
) -> Element<'a, Message> {
    tip(button::icon_button(glyph).on_press_maybe(message), label)
}

/// A toggle icon button with a tooltip.
pub fn toggle_tool<'a, Message: Clone + 'a>(
    glyph: Icon,
    label: impl text::IntoFragment<'a>,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    tip(
        button::icon_button(glyph)
            .selected(selected)
            .on_press(message),
        label,
    )
}

/// A vertical divider between toolbar groups.
pub fn toolbar_divider<'a, Message: 'a>() -> Element<'a, Message> {
    container(rule::vertical(1).style(style::divider))
        .height(18)
        .padding([0, 4])
        .into()
}

pub struct Tab<'a, Message> {
    pub label: &'a str,
    /// Shows the icon instead of the label, which becomes a tooltip.
    pub icon: Option<Icon>,
    pub selected: bool,
    pub on_press: Message,
}

/// Tabs side by side, the selected one on a fill.
pub fn tabs<'a, Message: Clone + 'a>(tabs: Vec<Tab<'a, Message>>) -> Element<'a, Message> {
    let tabs = row(tabs.into_iter().map(|tab| {
        let label: Element<'a, Message> = match tab.icon {
            Some(glyph) => super::symbol::tool(glyph, button::ICON),
            None => font::styled(tab.label, Type::LabelLarge)
                .wrapping(text::Wrapping::None)
                .into(),
        };
        let body = button::custom(Kind::Tab, label)
            .selected(tab.selected)
            .width(Fill)
            .on_press(tab.on_press);
        match tab.icon {
            Some(_) => tip(body, tab.label),
            None => body.into(),
        }
    }));
    container(tabs.spacing(GROUP_GAP))
        .padding(BAR_PADDING)
        .into()
}

/// A side sheet of the given width, such as the whole window's on a phone.
pub fn side_sheet_sized<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    on_close: Message,
    content: impl Into<Element<'a, Message>>,
    width: impl Into<Length>,
) -> Element<'a, Message> {
    sheet(title, on_close, None, content.into(), width.into(), None)
}

/// A docked side sheet of `width` whose left edge drags to resize it,
/// for a sheet on the window's right.
pub fn side_sheet_resizable<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    on_close: Message,
    content: impl Into<Element<'a, Message>>,
    width: f32,
    on_resize: impl Fn(super::resize::Drag) -> Message + 'a,
) -> Element<'a, Message> {
    sheet(
        title,
        on_close,
        None,
        content.into(),
        width.into(),
        Some(Box::new(on_resize)),
    )
}

fn sheet<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    on_close: Message,
    tabs: Option<Element<'a, Message>>,
    content: Element<'a, Message>,
    width: Length,
    on_resize: Option<Box<dyn Fn(super::resize::Drag) -> Message + 'a>>,
) -> Element<'a, Message> {
    let header = row![
        font::styled(title, Type::TitleMedium),
        space::horizontal(),
        tip(
            button::icon_button(Icon::Close).on_press(on_close),
            crate::labels::get().close,
        ),
    ]
    .align_y(Center)
    .padding(super::dir::padding(8.0, 8.0, 4.0, 16.0));
    let sheet = container(
        column![header].push(tabs.map(|tabs| tabs)).push(
            scroll(container(content).padding(Padding {
                top: 4.0,
                right: 16.0,
                bottom: 16.0,
                left: 16.0,
            }))
            .height(Fill),
        ),
    )
    .width(Fill)
    .height(Fill);
    // Its place, and so its edge, is on the right in every language.
    let sheet = container(iced::widget::row![
        rule::vertical(1).style(style::divider),
        sheet
    ])
    .width(width)
    .height(Fill)
    .style(style::surface);
    match on_resize {
        Some(on_resize) => super::resize::on_left_edge(sheet, on_resize),
        None => sheet.into(),
    }
}

/// A heading for a group of controls in a sheet.
pub fn section<'a, Message: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    container(font::styled(label, Type::TitleSmall))
        .padding(Padding {
            top: 12.0,
            bottom: 4.0,
            ..Padding::ZERO
        })
        .into()
}

/// A basic dialog over a scrim, on top of `base`.
pub fn dialog<'a, Message: Clone + 'a>(
    base: impl Into<Element<'a, Message>>,
    glyph: Option<Icon>,
    headline: impl text::IntoFragment<'a>,
    supporting: impl text::IntoFragment<'a>,
    actions: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let mut body = column![].spacing(16).width(Fill);
    if let Some(glyph) = glyph {
        body = body.push(container(super::symbol::tool(glyph, 24.0)).center_x(Fill));
    }
    let headline = font::styled(headline, Type::TitleLarge);
    body = body.push(if glyph.is_some() {
        Element::from(container(headline.center()).center_x(Fill))
    } else {
        headline.into()
    });
    body = body
        .push(font::aligned(
            font::styled(supporting, Type::BodyMedium).style(style::on_surface_variant),
        ))
        .push(
            container(row(actions).spacing(8))
                .align_right(Fill)
                .padding(Padding {
                    top: 8.0,
                    ..Padding::ZERO
                }),
        );
    // As wide as the dialog frame: its text lines up on the reading
    // side, so it fills the width rather than giving the card one.
    let card = container(body).padding(24).width(Fill).style(style::dialog);
    stack![
        base.into(),
        opaque(
            container(container(card).width(Length::Fixed(DIALOG_WIDTH)))
                .center(Fill)
                .style(style::scrim)
        )
    ]
    .into()
}

const DIALOG_WIDTH: f32 = 420.0;

/// A snackbar along the bottom of `base`.
pub fn snackbar<'a, Message: Clone + 'a>(
    base: impl Into<Element<'a, Message>>,
    message: &'a str,
    on_dismiss: Message,
) -> Element<'a, Message> {
    snackbar_above_bar(base, message, on_dismiss, false)
}

/// A snackbar along the bottom of `base`, above the bottom bar when it
/// floats over the content (`bottom_bar`), as the markup bar does.
pub fn snackbar_above_bar<'a, Message: Clone + 'a>(
    base: impl Into<Element<'a, Message>>,
    message: &'a str,
    on_dismiss: Message,
    bottom_bar: bool,
) -> Element<'a, Message> {
    // The bar's room ends a gap above it, the space floating bars keep
    // between them.
    let bottom = bar_insets(bottom_bar).1.max(16.0);
    let bar = container(
        row![
            font::aligned(font::styled(message, Type::BodyMedium)),
            button::icon_button(Icon::Close).on_press(on_dismiss),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding(super::dir::padding(6.0, 8.0, 6.0, 16.0))
    .max_width(600)
    .style(style::snackbar);
    stack![
        base.into(),
        container(bar)
            .align_bottom(Fill)
            .center_x(Fill)
            .padding(iced::Padding {
                top: 16.0,
                right: 16.0,
                bottom,
                left: 16.0,
            })
    ]
    .into()
}

/// The room a [`text_field`] keeps above its box for its label.
pub const FIELD_LABEL_ROOM: f32 = 20.0;

/// A text field with its label above it.
pub fn text_field<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    value: &'a str,
    configure: impl FnOnce(text_input::TextInput<'a, Message>) -> text_input::TextInput<'a, Message>,
) -> Element<'a, Message> {
    let input = configure(text_input("", value))
        .align_x(super::dir::input_align(value))
        .padding(FIELD_PADDING)
        .size(Type::BodyMedium.size())
        .line_height(text::LineHeight::Absolute(FIELD_LINE.into()))
        .font(Type::BodyMedium.font(false))
        .style(style::field);
    column![
        container(font::aligned(
            font::styled(label, Type::BodySmall)
                .style(style::on_surface_variant)
                .wrapping(text::Wrapping::None)
        ))
        .height(FIELD_LABEL_ROOM)
        .clip(true),
        input
    ]
    .into()
}

/// A field's line and the space around it add up to a button's height.
const FIELD_LINE: f32 = 20.0;
pub const FIELD_PADDING: [f32; 2] = [(button::HEIGHT - FIELD_LINE) / 2.0, 9.0];

/// A search field for toolbars, with an icon in front and, after the text,
/// `trailing` content of a known width, such as a match count.
pub fn search_bar<'a, Message: Clone + 'a>(
    input: text_input::TextInput<'a, Message>,
    trailing: Option<(Element<'a, Message>, f32)>,
    width: impl Into<Length>,
) -> Element<'a, Message> {
    const ICON: f32 = 18.0;
    const SIDE: f32 = 9.0;
    // A text input reads in the interface's direction even inside a bar:
    // the icon at its start, the placeholder on the interface's side.
    let _reading = super::dir::reading();
    let (trailing, room) = match trailing {
        Some((content, width)) => (Some(content), width),
        None => (None, SIDE),
    };
    let [above, _] = FIELD_PADDING;
    // The input is the whole box, so its edge can show the focus; the rest
    // lies over the room it leaves at either end.
    let input = input
        .style(style::field)
        .padding(super::dir::padding(above, room, above, SIDE + ICON + 8.0))
        .size(Type::BodyMedium.size())
        .line_height(text::LineHeight::Absolute(FIELD_LINE.into()))
        .font(Type::BodyMedium.font(false))
        .placeholder_align(super::dir::horizontal_start());
    let icon = container(super::symbol::tool(Icon::Search, ICON)).style(|theme: &Theme| {
        iced::widget::container::Style {
            text_color: Some(Scheme::of(theme).on_surface_variant),
            ..Default::default()
        }
    });
    let over = row![icon, space::horizontal()]
        .push(trailing)
        .align_y(Center)
        .height(button::HEIGHT)
        .padding(super::dir::padding(0.0, 0.0, 0.0, SIDE));
    container(stack![input, over]).width(width).into()
}

/// The width of a [`swatch`].
pub const SWATCH_WIDTH: f32 = 32.0;

/// A round color button, as in a color menu: `color`, ringed when
/// selected; without a color, a cross for none.
pub fn swatch<'a, Message: Clone + 'a>(
    color: Option<iced::Color>,
    selected: bool,
    message: Message,
) -> Element<'a, Message> {
    let dot = container(Space::new().width(20).height(20)).style(move |theme: &Theme| {
        let scheme = Scheme::of(theme);
        iced::widget::container::Style {
            background: color.map(iced::Background::Color),
            border: iced::Border {
                color: super::faded(scheme.on_surface, if color.is_some() { 0.14 } else { 0.38 }),
                width: 1.0,
                radius: shape::FULL.into(),
            },
            ..Default::default()
        }
    });
    let content: Element<'a, Message> = match color {
        Some(_) => dot.into(),
        None => stack![dot, container(icon::icon(Icon::Close, 16)).center(20)].into(),
    };
    let ring = container(content).center(26).style(move |theme| {
        let mut rim = iced::widget::container::Style::default();
        if selected {
            rim.border = iced::border::rounded(shape::FULL)
                .width(1.25)
                .color(Scheme::of(theme).on_surface);
        }
        rim
    });
    button::custom(Kind::Plain, ring)
        .unpadded()
        .width(SWATCH_WIDTH)
        .selected(selected)
        .on_press(message)
        .into()
}

/// A row of a list or a menu.
pub fn list_row<'a, Message: Clone + 'a>(
    leading: Option<Icon>,
    label: impl text::IntoFragment<'a>,
    indent: f32,
    selected: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    list_row_badged(leading, label, None, None, indent, selected, on_press)
}

/// A [`list_row`] with `badge`, a small quiet icon right
/// after its label, marking what kind of item it is.
pub(crate) fn list_row_badged<'a, Message: Clone + 'a>(
    leading: Option<Icon>,
    label: impl text::IntoFragment<'a>,
    badge: Option<Icon>,
    preview: Option<Element<'a, Message>>,
    indent: f32,
    selected: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    let label = label.into_fragment();
    let mut children = list_row_children(leading, label, badge, indent);
    children.extend(preview);
    list_row_button(super::dir::row(children), selected, on_press)
}

/// A [`list_row`] for text from a document, such as an outline entry or a
/// bookmark: laid out in the text's own direction, whatever the
/// interface's, so a long title keeps its beginning in view.
pub fn content_list_row<'a, Message: Clone + 'a>(
    leading: Option<Icon>,
    label: impl text::IntoFragment<'a>,
    indent: f32,
    selected: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    list_row_button(
        content_row(leading, label.into_fragment(), indent),
        selected,
        on_press,
    )
}

fn content_row<'a, Message: 'a>(
    leading: Option<Icon>,
    label: text::Fragment<'a>,
    indent: f32,
) -> iced::widget::Row<'a, Message> {
    let right_to_left = super::dir::text_is_rtl(&label);
    let mut children = list_row_children(leading, label, None, indent);
    if right_to_left {
        children.reverse();
    }
    iced::widget::Row::with_children(children)
}

/// A fixed-height contents entry. Keep the ordinary button for every entry,
/// including its keyboard focus, but only shape a title when it is drawn.
pub fn outline_row<'a, Message: Clone + 'a>(
    title: &'a str,
    indent: f32,
    selected: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    button::custom(Kind::Row, Element::new(outline::Label { title, indent }))
        .selected(selected)
        .width(Fill)
        .on_press_maybe(on_press)
}

mod outline {
    use std::cell::RefCell;

    use iced::advanced::layout::{self, Layout};
    use iced::advanced::renderer;
    use iced::advanced::widget::{Operation, Tree, Widget, tree};
    use iced::advanced::{Clipboard, Shell};
    use iced::mouse::Cursor;
    use iced::{Center, Element, Event, Fill, Length, Rectangle, Size, Theme, Vector};

    pub(super) struct Label<'a> {
        pub title: &'a str,
        pub indent: f32,
    }

    // A draw can be the first time this label is visible, even after a
    // scrollbar jump without a layout. Keep the paragraph alive until the
    // renderer consumes it, and reuse it on subsequent frames.
    #[derive(Default)]
    struct State(RefCell<Option<Tree>>);

    impl<Message> Widget<Message, Theme, iced::Renderer> for Label<'_> {
        fn tag(&self) -> tree::Tag {
            tree::Tag::of::<State>()
        }

        fn state(&self) -> tree::State {
            tree::State::new(State::default())
        }

        fn size(&self) -> Size<Length> {
            Size::new(Fill, Fill)
        }

        fn layout(
            &mut self,
            _: &mut Tree,
            _: &iced::Renderer,
            limits: &layout::Limits,
        ) -> layout::Node {
            layout::Node::new(limits.max())
        }

        fn operate(
            &mut self,
            _: &mut Tree,
            layout: Layout<'_>,
            _: &iced::Renderer,
            operation: &mut dyn Operation,
        ) {
            operation.text(None, layout.bounds(), self.title);
        }

        fn update(
            &mut self,
            tree: &mut Tree,
            _: &Event,
            layout: Layout<'_>,
            _: Cursor,
            _: &iced::Renderer,
            _: &mut dyn Clipboard,
            _: &mut Shell<'_, Message>,
            viewport: &Rectangle,
        ) {
            if !layout.bounds().intersects(viewport) {
                tree.state.downcast_mut::<State>().0.get_mut().take();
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
            let bounds = layout.bounds();
            if !bounds.intersects(viewport) {
                return;
            }
            let mut row: Element<'_, ()> = super::content_row(None, self.title.into(), self.indent)
                .spacing(super::ROW_GAP)
                .align_y(Center)
                .width(Fill)
                .into();
            let mut state = tree.state.downcast_ref::<State>().0.borrow_mut();
            let inner = state.get_or_insert_with(Tree::empty);
            inner.diff(&row);
            let limits = layout::Limits::new(Size::ZERO, bounds.size());
            let node = row.as_widget_mut().layout(inner, renderer, &limits);
            // Match the vertical centering inside a regular row button.
            let dy = crate::motion::snap(((bounds.height - node.size().height) / 2.0).max(0.0));
            let origin = Vector::new(bounds.x, bounds.y + dy);
            row.as_widget().draw(
                inner,
                renderer,
                theme,
                style,
                Layout::with_offset(origin, &node),
                cursor,
                viewport,
            );
        }
    }
}

/// A list row's parts in reading order: indent, icon, label, badge, then a
/// space that keeps them at the start.
fn list_row_children<'a, Message: 'a>(
    leading: Option<Icon>,
    label: text::Fragment<'a>,
    badge: Option<Icon>,
    indent: f32,
) -> Vec<Element<'a, Message>> {
    let mut children = Vec::new();
    if indent > 0.0 {
        children.push(Space::new().width(indent).into());
    }
    if let Some(glyph) = leading {
        children.push(super::symbol::tool(glyph, button::ICON));
    }
    // The row's order places the label; iced's right alignment would move
    // it out of view.
    children.push(
        font::styled(label, Type::LabelLarge)
            .wrapping(text::Wrapping::None)
            .into(),
    );
    if let Some(glyph) = badge {
        children.push(
            icon::icon(glyph, BADGE_SIZE)
                .style(style::on_surface_variant)
                .into(),
        );
    }
    children.push(Space::new().width(Fill).into());
    children
}

/// Between the parts of a list row.
pub(crate) const ROW_GAP: f32 = 10.0;

/// The size of a list row's badge.
pub(crate) const BADGE_SIZE: u32 = 18;

fn list_row_button<'a, Message: Clone + 'a>(
    row: iced::widget::Row<'a, Message>,
    selected: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    button::custom(Kind::Row, row.spacing(ROW_GAP).align_y(Center).width(Fill))
        .selected(selected)
        .width(Fill)
        .on_press_maybe(on_press)
}

/// A vertical scrollable with a thin scrollbar.
pub fn scroll<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> iced::widget::Scrollable<'a, Message> {
    iced::widget::scrollable(content)
        .direction(iced::widget::scrollable::Direction::Vertical(
            thin_scrollbar(),
        ))
        .style(style::scrollbar)
}

pub fn thin_scrollbar() -> iced::widget::scrollable::Scrollbar {
    iced::widget::scrollable::Scrollbar::default()
        .width(6)
        .scroller_width(6)
        .margin(2)
}

/// A centred message with an icon, for empty and error states.
pub fn empty_state<'a, Message: 'a>(
    glyph: Icon,
    headline: impl text::IntoFragment<'a>,
    supporting: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    container(
        column![
            super::symbol::tool(glyph, 40.0),
            font::styled(headline, Type::TitleLarge),
            font::styled(supporting, Type::BodyMedium)
                .style(style::on_surface_variant)
                .center(),
        ]
        .spacing(12)
        .align_x(Center)
        .max_width(420),
    )
    .center(Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_tips_clear_only_docked_markup_and_restore_other_windows() {
        assert_eq!(
            primary_tip_gap(false, true) - primary_tip_gap(false, false),
            SECONDARY_HEIGHT
        );
        assert_eq!(primary_tip_gap(true, true), primary_tip_gap(true, false));
        let normal = TIP_GAP.get();
        with_toolbar_tips(true, || {
            let outer = TIP_GAP.get();
            assert_eq!(outer, primary_tip_gap(floating_bars_enabled(), true));
            with_toolbar_tips(false, || {
                assert_eq!(
                    TIP_GAP.get(),
                    primary_tip_gap(floating_bars_enabled(), false)
                );
            });
            assert_eq!(TIP_GAP.get(), outer);
        });
        assert_eq!(TIP_GAP.get(), normal);
    }

    #[test]
    fn slots_go_in_order_and_leave_room_for_more() {
        let slots = [
            (100.0, None),
            (100.0, Some(1)),
            (100.0, Some(0)),
            (100.0, None),
        ];
        assert_eq!(fitting_slots(1000.0, &slots), [true, true, true, true]);
        // 4 x 102 = 408 does not fit in 400; slot 2 goes, and the rest plus
        // "More" (34) take 340.
        assert_eq!(fitting_slots(400.0, &slots), [true, true, false, true]);
        assert_eq!(fitting_slots(300.0, &slots), [true, false, false, true]);
    }

    /// Content that zooms with Ctrl and the wheel, as a document view
    /// does: it takes the wheel only with Ctrl held, and leaves it to the
    /// scrollable otherwise.
    #[derive(Default)]
    struct Zoomable {
        ctrl: std::cell::Cell<bool>,
    }

    impl iced::advanced::Widget<&'static str, Theme, iced::Renderer> for Zoomable {
        fn size(&self) -> iced::Size<Length> {
            iced::Size::new(Length::Fixed(300.0), Length::Fixed(3000.0))
        }

        fn layout(
            &mut self,
            _tree: &mut iced::advanced::widget::Tree,
            _renderer: &iced::Renderer,
            limits: &iced::advanced::layout::Limits,
        ) -> iced::advanced::layout::Node {
            iced::advanced::layout::Node::new(limits.resolve(
                Length::Fixed(300.0),
                Length::Fixed(3000.0),
                iced::Size::new(300.0, 3000.0),
            ))
        }

        fn draw(
            &self,
            _tree: &iced::advanced::widget::Tree,
            _renderer: &mut iced::Renderer,
            _theme: &Theme,
            _style: &iced::advanced::renderer::Style,
            _layout: iced::advanced::Layout<'_>,
            _cursor: iced::mouse::Cursor,
            _viewport: &iced::Rectangle,
        ) {
        }

        fn update(
            &mut self,
            _tree: &mut iced::advanced::widget::Tree,
            event: &iced::Event,
            _layout: iced::advanced::Layout<'_>,
            _cursor: iced::mouse::Cursor,
            _renderer: &iced::Renderer,
            _clipboard: &mut dyn iced::advanced::Clipboard,
            shell: &mut iced::advanced::Shell<'_, &'static str>,
            _viewport: &iced::Rectangle,
        ) {
            match event {
                iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) => {
                    self.ctrl.set(modifiers.command());
                }
                iced::Event::Mouse(iced::mouse::Event::WheelScrolled { .. }) if self.ctrl.get() => {
                    shell.publish("zoom");
                    shell.capture_event();
                }
                _ => {}
            }
        }
    }

    /// A scrollable just scrolled keeps the wheel from its content for a
    /// moment; a modifier pressed in between hands it back, so Ctrl and
    /// the wheel reach a view that zooms with them.
    #[test]
    fn a_modifier_hands_the_wheel_back_to_the_content() {
        use iced::mouse::{self, ScrollDelta};
        use iced::{Event, Size, keyboard};
        let scroll = iced::widget::scrollable(Element::new(Zoomable::default())).height(200);
        let mut simulator = iced_test::Simulator::with_size(
            iced::Settings::default(),
            Size::new(300.0, 200.0),
            scroll,
        );
        simulator.point_at(iced::Point::new(150.0, 100.0));
        let wheel = Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
        });
        // A plain notch scrolls, starting the scrollable's transaction.
        let _ = simulator.simulate([wheel.clone()]);
        // Ctrl pressed, then the wheel: the content zooms.
        let _ = simulator.simulate([
            Event::Keyboard(keyboard::Event::ModifiersChanged(keyboard::Modifiers::CTRL)),
            wheel,
        ]);
        assert_eq!(simulator.into_messages().collect::<Vec<_>>(), ["zoom"]);
    }
}
