//! Shared, responsive action bar for document windows. What opens and finds
//! the way is at the start, the view in the middle and what is done with the
//! document at the end, even as groups move to More.

use std::cell::Cell;

use iced::widget::{column, container, space, text, text_input};
use iced::{Center, Element, Fill};

use super::button::{self, Kind};
use super::component::{self, DIVIDER_WIDTH, GROUP_GAP, TOOL_WIDTH};
use super::{Icon, Type, font, style};

/// Groups move to More in this order. Keep navigation and editing available
/// before secondary controls, independently of where they sit on the bar.
#[derive(Clone, Copy)]
pub(crate) enum Priority {
    Details,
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

const SEARCH_WIDTH: f32 = 210.0;
const SEARCH_MAX: f32 = 260.0;
const ZOOM_LABEL: f32 = 50.0;
/// The least width of the search box in More.
const MENU_FIELD: f32 = 260.0;

fn group_width(count: usize) -> f32 {
    TOOL_WIDTH * count as f32 + GROUP_GAP * count.saturating_sub(1) as f32
}

/// A command: an icon with a tooltip on the bar, and a named row in More.
pub(crate) struct Tool<Message> {
    icon: Icon,
    label: String,
    selected: bool,
    /// Without its tooltip.
    untold: bool,
    message: Option<Message>,
}

impl<Message: Clone> Tool<Message> {
    pub fn new(icon: Icon, label: impl Into<String>, message: Option<Message>) -> Self {
        Self {
            icon,
            label: label.into(),
            selected: false,
            untold: false,
            message,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Leaves the tooltip out, for buttons beside an open menu, which it
    /// would cover.
    pub fn untold(mut self, untold: bool) -> Self {
        self.untold = untold;
        self
    }

    fn on_bar<'a>(self) -> Element<'a, Message>
    where
        Message: 'a,
    {
        let button = super::icon_button(self.icon)
            .selected(self.selected)
            .on_press_maybe(self.message);
        if self.untold {
            button.into()
        } else {
            component::tip(button, self.label)
        }
    }

    /// The width of its row in More: the label, the icon and the space
    /// around both.
    fn row_width(&self) -> f32 {
        font::measure(&self.label, Type::LabelLarge).ceil() + TOOL_WIDTH + 28.0
    }

    fn in_menu<'a>(self) -> Element<'a, Message>
    where
        Message: 'a,
    {
        component::list_row(
            Some(self.icon),
            self.label,
            0.0,
            self.selected,
            self.message,
        )
        .into()
    }
}

/// The command every toolbar starts with.
pub(crate) fn open_file<Message: Clone>(message: Message) -> Tool<Message> {
    Tool::new(Icon::FolderOpen, crate::fl!("action-open"), Some(message))
}

enum Content<'a, Message> {
    Tools(Vec<Tool<Message>>),
    /// A command that shows its name on the bar too.
    Named(Tool<Message>),
    Custom(Element<'a, Message>),
    /// A menu, as a button on the bar and as a row in More.
    Menu(Element<'a, Message>, Element<'a, Message>),
}

struct Slot<'a, Message> {
    content: Content<'a, Message>,
    width: f32,
    priority: Priority,
    /// Told from what is before it by a hairline.
    divided: bool,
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
        if self.status.is_empty() && self.navigate.is_none() {
            return component::search_bar(self.input, None, width);
        }
        let mut room = font::measure(&self.status, Type::LabelMedium).ceil() + 8.0;
        let mut end = crate::row![
            super::styled(self.status, Type::LabelMedium)
                .style(style::on_surface_variant)
                .wrapping(text::Wrapping::None)
        ]
        .align_y(Center);
        if let Some((previous, next)) = self.navigate {
            for (icon, message) in [
                (Icon::KeyboardArrowUp, previous),
                (Icon::KeyboardArrowDown, next),
            ] {
                end = end.push(super::icon_button(icon).width(26).on_press(message));
                room += 26.0;
            }
        }
        let end = container(end).width(room).align_right(room);
        component::search_bar(self.input, Some((end.into(), room)), width)
    }
}

pub(crate) struct Toolbar<'a, Message: Clone> {
    width: f32,
    slots: Vec<Slot<'a, Message>>,
    /// Where the groups in the middle and those at the end begin.
    view_start: Option<usize>,
    actions_start: usize,
    /// Commands kept in More whatever the width.
    menu: Vec<Vec<Tool<Message>>>,
    search: Option<Search<'a, Message>>,
    window_buttons: Option<Element<'a, Message>>,
}

impl<'a, Message: Clone + 'a> Toolbar<'a, Message> {
    pub fn new(width: f32, fullscreen: bool, toggle: Message, close: Message) -> Self {
        let window_buttons = super::window_buttons(fullscreen, toggle, close);
        let reserved = window_buttons
            .as_ref()
            .map_or(0.0, |_| group_width(2) + GROUP_GAP);
        Self {
            window_buttons,
            ..Self::secondary(width - reserved)
        }
    }

    pub(crate) fn secondary(width: f32) -> Self {
        Self {
            width,
            slots: Vec::new(),
            view_start: None,
            actions_start: 0,
            menu: Vec::new(),
            search: None,
            window_buttons: None,
        }
    }

    fn slot(&mut self, content: Content<'a, Message>, width: f32, priority: Priority) {
        self.slots.push(Slot {
            content,
            width,
            priority,
            divided: false,
        });
    }

    pub fn push(&mut self, content: Element<'a, Message>, width: f32, priority: Priority) {
        self.slot(Content::Custom(content), width, priority);
    }

    /// A menu's button for the bar, and its named one for More.
    pub fn menu(
        &mut self,
        on_bar: Element<'a, Message>,
        in_more: Element<'a, Message>,
        priority: Priority,
    ) {
        self.slot(Content::Menu(on_bar, in_more), TOOL_WIDTH, priority);
    }

    pub fn group(&mut self, tools: impl IntoIterator<Item = Tool<Message>>, priority: Priority) {
        let tools: Vec<_> = tools.into_iter().collect();
        let width = group_width(tools.len());
        self.slot(Content::Tools(tools), width, priority);
    }

    pub fn tool(&mut self, tool: Tool<Message>, priority: Priority) {
        self.group([tool], priority);
    }

    /// Sets the last group off from the one before it with a hairline.
    pub fn divided(&mut self) {
        if let Some(slot) = self.slots.last_mut() {
            slot.divided = true;
            slot.width += DIVIDER_WIDTH + GROUP_GAP;
        }
    }

    /// Commands that are only in More.
    pub fn in_more(&mut self, tools: impl IntoIterator<Item = Tool<Message>>) {
        let tools: Vec<_> = tools.into_iter().collect();
        if !tools.is_empty() {
            self.menu.push(tools);
        }
    }

    /// Start the controls of the view, in the middle of the bar.
    pub fn view(&mut self) {
        self.view_start = Some(self.slots.len());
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
                Kind::Plain,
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
            component::group([
                component::tool(Icon::ZoomOut, out.0, out.1),
                reset,
                component::tool(Icon::ZoomIn, zoom_in.0, zoom_in.1),
            ]),
            group_width(2) + ZOOM_LABEL + GROUP_GAP,
            Priority::Zoom,
        );
    }

    /// Undo and redo, once there is something to undo. The markup bar has
    /// its own.
    pub fn history(
        &mut self,
        markup: bool,
        undo: (String, Option<Message>),
        redo: (String, Option<Message>),
    ) {
        if !markup && (undo.1.is_some() || redo.1.is_some()) {
            self.group(
                [
                    Tool::new(Icon::Undo, undo.0, undo.1),
                    Tool::new(Icon::Redo, redo.0, redo.1),
                ],
                Priority::History,
            );
        }
    }

    pub fn edit(&mut self, label: String, active: bool, toggle: Option<Message>) {
        self.edit_tool(Tool::new(Icon::EditDocument, label, toggle).selected(active));
    }

    pub fn edit_tool(&mut self, tool: Tool<Message>) {
        // Label, side padding, icon and gap. In narrow windows and for long
        // translations, retain the icon and a full tooltip.
        let width = font::measure(&tool.label, Type::LabelLarge).ceil() + 18.0 + 27.0 + 1.0;
        if width <= self.width * 0.17 {
            self.slot(Content::Named(tool), width, Priority::Edit);
        } else {
            self.tool(tool, Priority::Edit);
        }
    }

    pub fn options(&mut self, floating: Message, settings: (String, Message)) {
        let (icon, label) = component::floating_bars_command();
        self.in_more([
            Tool::new(icon, label, Some(floating)),
            Tool::new(Icon::Settings, settings.0, Some(settings.1)),
        ]);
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
        // With commands of its own, More is always there.
        let more = TOOL_WIDTH + GROUP_GAP;
        let always = !self.menu.is_empty();
        let room = self.width - if always { more } else { 0.0 };
        let shown = if always {
            fitting_beside_more(room, &widths)
        } else {
            component::fitting_slots(room, &widths)
        };
        if let Some(search) = self.search {
            let index = search.index;
            search.in_more.set(!shown[index]);
            let width = if shown[index] {
                let used: f32 = widths
                    .iter()
                    .zip(&shown)
                    .filter(|(_, shown)| **shown)
                    .map(|((width, _), _)| width + GROUP_GAP)
                    .sum();
                let more = if shown.contains(&false) && !always {
                    more
                } else {
                    0.0
                };
                (SEARCH_WIDTH + room - used - more).clamp(SEARCH_WIDTH, SEARCH_MAX)
            } else {
                // As wide as the menu it is in.
                let commands = self.menu.iter().flatten();
                let moved = self.slots.iter().zip(&shown).filter(|(_, shown)| !**shown);
                let moved = moved.flat_map(|(slot, _)| match &slot.content {
                    Content::Tools(tools) => tools.as_slice(),
                    Content::Named(tool) => std::slice::from_ref(tool),
                    _ => &[],
                });
                commands
                    .chain(moved)
                    .map(Tool::row_width)
                    .fold(MENU_FIELD, f32::max)
            };
            self.slots[index].content = Content::Custom(search.view(width));
            self.slots[index].width = width;
        }
        let mut bar = crate::line![].spacing(GROUP_GAP).align_y(Center);
        let mut hidden = Vec::new();
        let mut menu_width: f32 = 0.0;
        let mut first = true;
        for (index, (slot, visible)) in self.slots.into_iter().zip(shown).enumerate() {
            if index == self.actions_start || Some(index) == self.view_start {
                bar = bar.push(space::horizontal());
                first = true;
            }
            if visible {
                if slot.divided && !first {
                    bar = bar.push(component::toolbar_divider());
                }
                first = false;
                bar = bar.push(match slot.content {
                    Content::Tools(tools) => component::group(tools.into_iter().map(Tool::on_bar)),
                    Content::Named(tool) => button::with_icon(Kind::Plain, tool.icon, tool.label)
                        .selected(tool.selected)
                        .on_press_maybe(tool.message)
                        .into(),
                    Content::Custom(content) | Content::Menu(content, _) => content,
                });
            } else {
                match slot.content {
                    Content::Tools(tools) => hidden.push(command_rows(tools, &mut menu_width)),
                    Content::Named(tool) => {
                        hidden.push(command_rows(vec![tool], &mut menu_width));
                    }
                    Content::Menu(_, row) => hidden.push(row),
                    Content::Custom(content) => {
                        menu_width = menu_width.max(slot.width);
                        hidden.push(content);
                    }
                }
            }
        }
        for tools in self.menu {
            hidden.push(command_rows(tools, &mut menu_width));
        }
        if !hidden.is_empty() {
            bar = bar.push(component::overflow(hidden, menu_width, open, toggle, close));
        }
        if let Some(buttons) = self.window_buttons {
            bar = bar.push(buttons);
        }
        container(bar).height(Fill).align_y(Center).into()
    }
}

/// [`component::fitting_slots`] for a bar whose "More" button is there
/// anyway, and not in `room`.
fn fitting_beside_more(room: f32, slots: &[(f32, Option<u8>)]) -> Vec<bool> {
    let all: f32 = slots.iter().map(|(width, _)| width + GROUP_GAP).sum();
    if all <= room {
        return vec![true; slots.len()];
    }
    component::fitting_slots(room + TOOL_WIDTH + GROUP_GAP, slots)
}

/// Commands as the rows of a menu, which is made wide enough for them.
fn command_rows<'a, Message: Clone + 'a>(
    tools: Vec<Tool<Message>>,
    width: &mut f32,
) -> Element<'a, Message> {
    for tool in &tools {
        *width = width.max(tool.row_width());
    }
    column(tools.into_iter().map(Tool::in_menu)).into()
}
