//! The card that shows one cell in full: its text with the line breaks it
//! has, and for Excel the stored value and the formula. It lies over the
//! grid's lower edge and follows the active cell while it is open.

use iced::widget::{column, container, opaque, space, text_editor};
use iced::{Center, Element, Fill, Padding, Shrink};
use prev_sheet::{Column, Detail, Row};

use super::text;
use crate::ui::button::{Kind, Size};
use crate::ui::enter::{From, enter};
use crate::ui::{self, Icon, Type, component, style};

/// Characters laid out in the card. More would hold the window up; they are
/// copied all the same.
const SHOWN: usize = 100_000;
const WIDTH: f32 = 720.0;
const LINE: f32 = 22.0;
const MARGIN: f32 = 12.0;
const PADDING: f32 = 16.0;
const HEADER: f32 = 40.0;
const EXTRA: f32 = 46.0;

/// Which of the card's texts something happened in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Text,
    Value,
    Formula,
}

pub struct Card {
    pub place: (Row, Column),
    whole: String,
    text: text_editor::Content,
    value: Option<text_editor::Content>,
    formula: Option<text_editor::Content>,
    clipped: bool,
    ready: bool,
}

/// What the grid's window tells the card's drawing.
pub struct Naming {
    pub name: String,
    /// Where the cell is, if the name does not say so.
    pub reference: Option<String>,
    pub kind: String,
}

impl Card {
    /// A card for `place`, with what the grid has of it until all is read.
    pub fn new(place: (Row, Column), known: &str) -> Self {
        let mut card = Self {
            place,
            whole: String::new(),
            text: text_editor::Content::new(),
            value: None,
            formula: None,
            clipped: false,
            ready: false,
        };
        card.set_text(known.to_owned());
        card
    }

    fn set_text(&mut self, whole: String) {
        if self.whole == whole {
            return;
        }
        let shown = match whole.char_indices().nth(SHOWN) {
            Some((end, _)) => {
                self.clipped = true;
                whole.get(..end).unwrap_or_default()
            }
            None => {
                self.clipped = false;
                &whole
            }
        };
        self.text = text_editor::Content::with_text(shown);
        self.whole = whole;
    }

    pub fn fill(&mut self, detail: Detail) {
        self.set_text(detail.text);
        let content = |text: String| text_editor::Content::with_text(&text);
        self.value = detail.raw.map(content);
        self.formula = detail.formula.map(content);
        self.ready = true;
    }

    /// Selecting in the card's texts; they are not for editing.
    pub fn perform(&mut self, part: Part, action: text_editor::Action) {
        if action.is_edit() {
            return;
        }
        let content = match part {
            Part::Text => Some(&mut self.text),
            Part::Value => self.value.as_mut(),
            Part::Formula => self.formula.as_mut(),
        };
        if let Some(content) = content {
            content.perform(action);
        }
    }

    pub fn whole(&self) -> &str {
        &self.whole
    }

    fn text_height(&self, size: iced::Size) -> f32 {
        if self.whole.is_empty() && self.formula.is_some() {
            return 0.0;
        }
        let most = (size.height * 0.4).max(LINE * 2.0);
        let room = (size.width - 2.0 * MARGIN).min(WIDTH) - 2.0 * PADDING - 8.0;
        let lines = text::lines(
            self.whole.get(..4096).unwrap_or(&self.whole),
            room,
            Type::BodyLarge.size().0,
            false,
            (most / LINE).ceil() as usize + 1,
        );
        (lines.len() as f32 * LINE + 4.0).min(most)
    }

    /// How much of the grid's lower edge the card covers.
    pub fn height(&self, size: iced::Size) -> f32 {
        let extras = [self.value.is_some(), self.formula.is_some(), self.clipped]
            .into_iter()
            .filter(|shown| *shown)
            .count() as f32;
        HEADER + self.text_height(size) + extras * EXTRA + PADDING + 2.0 * MARGIN
    }

    pub fn view<'a, Message: Clone + 'a>(
        &'a self,
        size: iced::Size,
        naming: Naming,
        on_action: impl Fn(Part, text_editor::Action) -> Message + Clone + 'a,
        on_copy: Message,
        on_close: Message,
    ) -> Element<'a, Message> {
        let _reading = ui::dir::reading();
        let editor = |part: Part, content: &'a text_editor::Content, kind: Type| {
            let on_action = on_action.clone();
            text_editor(content)
                .on_action(move |action| on_action(part, action))
                .key_binding(|press| keys(press, content))
                .size(kind.size())
                .font(kind.font(false))
                .line_height(iced::widget::text::LineHeight::Absolute(LINE.into()))
                .padding(0)
                .height(Shrink)
                .style(plain)
        };
        let quiet = |words: String, kind: Type| {
            ui::styled(words, kind)
                .style(style::on_surface_variant)
                .wrapping(iced::widget::text::Wrapping::None)
        };
        let mut title = crate::row![
            container(
                ui::styled(naming.name, Type::TitleSmall)
                    .wrapping(iced::widget::text::Wrapping::None)
            )
            .max_width(320)
            .clip(true)
        ]
        .push(naming.reference.map(|text| quiet(text, Type::BodySmall)))
        .spacing(10)
        .align_y(Center)
        .width(Fill);
        if !naming.kind.is_empty() {
            title = title.push(quiet(naming.kind, Type::BodySmall));
        }
        let button = |glyph, message, label| {
            component::tip_above(
                ui::icon_button(glyph)
                    .kind(Kind::Text)
                    .size(Size::ExtraSmall)
                    .on_press(message),
                label,
            )
        };
        let header = crate::row![
            container(title).clip(true).width(Fill),
            button(Icon::ContentCopy, on_copy, crate::fl!("menu-copy")),
            button(Icon::Close, on_close, crate::fl!("common-close")),
        ]
        .spacing(4)
        .height(HEADER)
        .align_y(Center);

        // A formula whose result the file does not hold is not an empty cell.
        let empty = self.whole.is_empty() && self.ready && self.formula.is_none();
        let text: Element<'a, Message> = if empty {
            quiet(crate::fl!("sheet-cell-empty"), Type::BodyLarge).into()
        } else {
            component::scroll(
                container(editor(Part::Text, &self.text, Type::BodyLarge))
                    .padding(Padding::default().right(12)),
            )
            .into()
        };
        let mut body = column![
            header,
            container(text).height(self.text_height(size)).width(Fill)
        ];
        if self.clipped {
            body = body.push(
                container(quiet(
                    crate::fl!("sheet-cell-clipped", count = text::grouped(SHOWN as u64)),
                    Type::BodySmall,
                ))
                .height(EXTRA)
                .align_y(Center),
            );
        }
        for (part, content, label) in [
            (
                Part::Value,
                self.value.as_ref(),
                crate::fl!("sheet-cell-value"),
            ),
            (
                Part::Formula,
                self.formula.as_ref(),
                crate::fl!("sheet-cell-formula"),
            ),
        ] {
            let Some(content) = content else { continue };
            body = body.push(
                container(column![
                    quiet(label, Type::LabelSmall),
                    // A long formula scrolls in its line.
                    component::scroll(editor(part, content, Type::BodyMedium)).height(LINE + 4.0),
                ])
                .height(EXTRA)
                .align_y(iced::Bottom)
                .width(Fill),
            );
        }
        let card = container(body)
            .padding(Padding {
                top: 0.0,
                right: 8.0,
                bottom: PADDING,
                left: PADDING,
            })
            .max_width(WIDTH)
            .width(Fill)
            .style(solid);
        // The whole width takes the motion, only the card takes the pointer.
        let placed = container(opaque(card))
            .padding(MARGIN)
            .center_x(Fill)
            .height(Shrink);
        column![
            space().height(Fill),
            Element::from(enter(placed, From::Offset(0.0, 1.0)))
        ]
        .into()
    }
}

/// The keys that select and copy work in the card; the arrows, Escape and
/// the rest are the grid's, as is copying when nothing is selected.
fn keys<Message>(
    press: text_editor::KeyPress,
    content: &text_editor::Content,
) -> Option<text_editor::Binding<Message>> {
    use text_editor::Binding;
    match Binding::from_key_press(press)? {
        Binding::Copy => content.selection().map(|_| Binding::Copy),
        binding @ (Binding::Select(_) | Binding::SelectAll) => Some(binding),
        _ => None,
    }
}

/// The dialogs' surface without the glass, since cells under a text make both
/// hard to read.
fn solid(theme: &iced::Theme) -> container::Style {
    let mut look = style::dialog(theme);
    look.background = Some(ui::Scheme::of(theme).surface_container_high.into());
    look
}

fn plain(theme: &iced::Theme, _status: text_editor::Status) -> text_editor::Style {
    let scheme = ui::Scheme::of(theme);
    text_editor::Style {
        background: iced::Color::TRANSPARENT.into(),
        border: iced::Border::default(),
        placeholder: scheme.outline,
        value: scheme.on_surface,
        selection: ui::faded(scheme.primary, 0.4),
    }
}
