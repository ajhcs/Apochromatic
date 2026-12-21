//! Common surfaces and controls for Settings and docked inspectors.
use iced::widget::{container, rule};
use iced::{Center, Color, Element, Theme};

use super::{self as ui, Icon, Scheme, Type, button, component, glass::controls, style};
use crate::row;

pub fn surface(theme: &Theme) -> container::Style {
    let scheme = Scheme::of(theme);
    let color = if scheme.dark {
        Color::from_rgb8(35, 35, 37)
    } else {
        Color::WHITE
    };
    container::Style {
        background: Some(ui::faded(color, 0.975).into()),
        text_color: Some(scheme.on_surface),
        ..Default::default()
    }
}

pub fn divider(theme: &Theme) -> rule::Style {
    let mut divider = style::divider(theme);
    divider.color = ui::faded(divider.color, 0.46);
    divider
}

pub fn separator<'a, Message: 'a>() -> Element<'a, Message> {
    rule::horizontal(1).style(divider).into()
}

pub fn heading<'a, Message: Clone + 'a>(title: String, on_close: Message) -> Element<'a, Message> {
    let close = component::tip(
        controls(
            ui::icon_button(Icon::Close)
                .size(button::Size::ExtraSmall)
                .on_press(on_close),
        ),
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
