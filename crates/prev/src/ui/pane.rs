//! Common surfaces and controls for Settings and docked inspectors.
use iced::widget::rule;
use iced::{Center, Element};

use super::{self as ui, Icon, Type, component, style};
use crate::row;

pub fn separator<'a, Message: 'a>() -> Element<'a, Message> {
    rule::horizontal(1).style(style::divider).into()
}

pub fn heading<'a, Message: Clone + 'a>(title: String, on_close: Message) -> Element<'a, Message> {
    let close = component::tip(
        ui::icon_button(Icon::Close).on_press(on_close),
        crate::fl!("common-close"),
    );
    row![
        ui::aligned(
            ui::styled(title, Type::TitleMedium)
                .size(18)
                .font(Type::TitleMedium.font(true))
        ),
        close,
    ]
    .align_y(Center)
    .spacing(10)
    .into()
}
