//! Shared, responsive action bar for document windows. The viewport controls
//! stay at the start and edit actions at the end, even as groups move to More.

use std::cell::Cell;

use iced::widget::{container, space, text, text_input};
use iced::{Center, Element, Fill};

use super::button::{self, Kind, Size};
use super::component::{self, TOOL_WIDTH, TOOLBAR_GAP};
use super::{Icon, Type, font, style};

/// Groups move to More in this order. Keep navigation and editing available
/// before secondary controls, independently of where they sit on the bar.
#[derive(Clone, Copy)]
pub(crate) enum Priority {
    Details,
    Display,
    Flip,
    Rotate,
    Options,
    Inspect,
    History,
    Adjust,
    Select,
    Fit,
    Find,
    Export,
    Zoom,
    Page,
    Edit,
    Open,
}

const SEARCH_WIDTH: f32 = 204.0;
const SEARCH_MAX: f32 = 350.0;
const GROUP_GAP: f32 = 4.0;
const ZOOM_LABEL: f32 = 54.0;

fn group_width(count: usize) -> f32 {
    TOOL_WIDTH * count as f32 + GROUP_GAP * count.saturating_sub(1) as f32
}

struct Slot<'a, Message> {
    content: Option<Element<'a, Message>>,
    width: f32,
    priority: Priority,
}

struct Search<'a, Message: Clone> {
    index: usize,
    input: text_input::TextInput<'a, Message>,
    status: String,
    navigate: Option<(Message, Message)>,
    in_more: &'a Cell<bool>,
}

impl<'a, Message: Clone + 'a> Search<'a, Message> {
    fn view(self, width: f32) -> Element<'a, Message> {
        // Leave the entire field available to type until there are results.
        let mut end = Vec::new();
        if !self.status.is_empty() {
            end.push(
                super::styled(self.status, Type::LabelMedium)
                    .style(style::on_surface_variant)
                    .wrapping(text::Wrapping::None)
                    .into(),
            );
        }
        if let Some((previous, next)) = self.navigate {
            for (icon, message) in [
                (Icon::KeyboardArrowUp, previous),
                (Icon::KeyboardArrowDown, next),
            ] {
                end.push(
                    super::icon_button(icon)
                        .size(Size::ExtraSmall)
                        .on_press(message)
                        .into(),
                );
            }
        }
        component::search_bar(self.input, end, width)
    }
}

pub(crate) struct Toolbar<'a, Message: Clone> {
    width: f32,
    slots: Vec<Slot<'a, Message>>,
    actions_start: usize,
    search: Option<Search<'a, Message>>,
    window_buttons: Option<Element<'a, Message>>,
}

impl<'a, Message: Clone + 'a> Toolbar<'a, Message> {
    pub fn new(width: f32, fullscreen: bool, toggle: Message, close: Message) -> Self {
        let window_buttons = super::window_buttons(fullscreen, toggle, close);
        let reserved = window_buttons
            .as_ref()
            .map_or(0.0, |_| super::WINDOW_BUTTONS_WIDTH + TOOLBAR_GAP);
        Self {
            width: width - reserved,
            slots: Vec::new(),
            actions_start: 0,
            search: None,
            window_buttons,
        }
    }

    pub(crate) fn secondary(width: f32) -> Self {
        Self {
            width,
            slots: Vec::new(),
            actions_start: 0,
            search: None,
            window_buttons: None,
        }
    }

    pub fn push(&mut self, content: Element<'a, Message>, width: f32, priority: Priority) {
        self.slots.push(Slot {
            content: Some(content),
            width,
            priority,
        });
    }

    pub fn group(
        &mut self,
        items: impl IntoIterator<Item = Element<'a, Message>>,
        priority: Priority,
    ) {
        let buttons: Vec<_> = items.into_iter().collect();
        let width = group_width(buttons.len());
        self.push(component::glass_group(buttons), width, priority);
    }

    pub fn tool(&mut self, content: Element<'a, Message>, priority: Priority) {
        self.push(component::glass_tool(content), TOOL_WIDTH, priority);
    }

    /// Start the actions aligned with the trailing edge.
    pub fn actions(&mut self) {
        self.actions_start = self.slots.len();
    }

    /// The percentage is a reset button. Its fixed width prevents the zoom
    /// controls moving under the pointer as the number changes.
    pub fn zoom(
        &mut self,
        out: (String, Option<Message>),
        percent: String,
        reset: (String, Message),
        zoom_in: (String, Option<Message>),
    ) {
        let reset = component::tip(
            button::custom(
                Kind::Standard,
                super::styled(percent, Type::LabelLarge)
                    .align_x(Center)
                    .wrapping(text::Wrapping::None),
            )
            .unpadded()
            .width(ZOOM_LABEL)
            .on_press(reset.1),
            reset.0,
        );
        self.push(
            component::glass_group([
                component::tool(Icon::ZoomOut, out.0, out.1),
                reset,
                component::tool(Icon::ZoomIn, zoom_in.0, zoom_in.1),
            ]),
            group_width(2) + ZOOM_LABEL + GROUP_GAP,
            Priority::Zoom,
        );
    }

    /// Markup has its own undo and redo. Reserve the same width either way
    /// so opening markup leaves its toggle exactly under the pointer.
    pub fn history(
        &mut self,
        markup: bool,
        undo: (String, Option<Message>),
        redo: (String, Option<Message>),
    ) {
        self.slots.push(Slot {
            content: (!markup).then(|| {
                component::glass_group([
                    component::tool(Icon::Undo, undo.0, undo.1),
                    component::tool(Icon::Redo, redo.0, redo.1),
                ])
            }),
            width: group_width(2),
            priority: Priority::History,
        });
    }

    pub fn edit(&mut self, label: String, active: bool, toggle: Option<Message>) {
        // Label, horizontal padding, leading icon and gap. In narrow windows
        // and for long translations, retain the icon and a full tooltip.
        let width = font::measure(&label, Type::LabelLarge).ceil() + 32.0 + 20.0 + 8.0;
        if width <= self.width * 0.17 {
            self.push(
                component::glass_tool(
                    button::with_icon(Kind::Tonal, Icon::EditDocument, label)
                        .selected(active)
                        .on_press_maybe(toggle),
                ),
                width,
                Priority::Edit,
            );
        } else {
            self.tool(
                component::tip(
                    super::icon_button(Icon::EditDocument)
                        .kind(Kind::Tonal)
                        .selected(active)
                        .on_press_maybe(toggle),
                    label,
                ),
                Priority::Edit,
            );
        }
    }

    pub fn options(&mut self, floating: Message, settings: (String, Message)) {
        self.group(
            [
                component::floating_bars_toggle(floating),
                component::tool(Icon::Settings, settings.0, Some(settings.1)),
            ],
            Priority::Options,
        );
    }

    pub fn search(
        &mut self,
        input: text_input::TextInput<'a, Message>,
        status: String,
        navigate: Option<(Message, Message)>,
        in_more: &'a Cell<bool>,
    ) {
        // Defer measuring the field until the remaining space is known.
        self.search = Some(Search {
            index: self.slots.len(),
            input,
            status,
            navigate,
            in_more,
        });
        self.push(space().into(), SEARCH_WIDTH, Priority::Find);
    }

    pub fn finish(mut self, open: bool, toggle: Message, close: Message) -> Element<'a, Message> {
        let widths: Vec<_> = self
            .slots
            .iter()
            .map(|slot| (slot.width, Some(slot.priority as u8)))
            .collect();
        let shown = component::fitting_slots(self.width, &widths);
        if let Some(search) = self.search {
            let index = search.index;
            search.in_more.set(!shown[index]);
            let width = if shown[index] {
                let used: f32 = widths
                    .iter()
                    .zip(&shown)
                    .filter(|(_, shown)| **shown)
                    .map(|((width, _), _)| width + TOOLBAR_GAP)
                    .sum();
                let more = if shown.contains(&false) {
                    TOOL_WIDTH + TOOLBAR_GAP
                } else {
                    0.0
                };
                (SEARCH_WIDTH + self.width - used - more).clamp(SEARCH_WIDTH, SEARCH_MAX)
            } else {
                // The menu has its own horizontal padding.
                (self.width - 32.0).clamp(SEARCH_WIDTH, 288.0)
            };
            self.slots[index].content = Some(search.view(width));
        }
        let mut bar = crate::line![].spacing(TOOLBAR_GAP).align_y(Center);
        let mut hidden = Vec::new();
        for (index, (slot, visible)) in self.slots.into_iter().zip(shown).enumerate() {
            if index == self.actions_start {
                bar = bar.push(space::horizontal());
            }
            let Some(content) = slot.content else {
                continue;
            };
            if visible {
                bar = bar.push(content);
            } else {
                hidden.push(content);
            }
        }
        if !hidden.is_empty() {
            bar = bar.push(component::overflow(hidden, open, toggle, close));
        }
        if let Some(buttons) = self.window_buttons {
            bar = bar.push(buttons);
        }
        container(bar).height(Fill).align_y(Center).into()
    }
}
