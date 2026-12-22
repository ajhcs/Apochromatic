//! Bars are solid, and what is on them stays readable in every state, over
//! any document. Measured on the pixels both renderers draw.
use apochromatic::ui::{Icon, Scheme, component, scheme};
use iced::advanced::renderer::{Headless, Style};
use iced::futures::executor::block_on;
use iced::mouse::{self, Cursor};
use iced::widget::{Space, container, row, stack};
use iced::{Color, Event, Fill, Point, Size, window};
use iced_runtime::{UserInterface, user_interface::Cache};

const SIZE: Size = Size::new(480.0, 96.0);

/// What the pointer does to the first button.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pointer {
    Away,
    Over,
    Down,
}

/// The color of the bar, and behind the icons of a plain and a selected
/// button at its start, over a page of one color.
fn drawn(
    renderer: &mut iced::Renderer,
    dark: bool,
    page: Color,
    pointer: Pointer,
    first_selected: bool,
) -> (Color, Color) {
    let theme = scheme::theme("bar".into(), scheme::DEFAULT_SEED, dark);
    let under = container(Space::new().width(Fill).height(Fill))
        .style(move |_| container::Style::default().background(page));
    let bar = component::toolbar(row![
        component::toggle_tool(Icon::Crop, "", first_selected, ()),
        Space::new().width(Fill).height(Fill)
    ]);
    let view: iced::Element<'_, ()> = stack![under, bar].into();
    let mut interface = UserInterface::build(view, SIZE, Cache::default(), renderer);
    let inset = if component::floating_bars_enabled() {
        // The bar's own hairline.
        1.0
    } else {
        0.0
    };
    let left = component::BAR_PADDING + inset;
    // Inside the button, clear of its rounded corners and its icon.
    let spot = Point::new(left + 3.0, component::TOOLBAR_HEIGHT / 2.0);
    let cursor = if pointer == Pointer::Away {
        Cursor::Unavailable
    } else {
        Cursor::Available(spot)
    };
    let mut events = vec![Event::Window(window::Event::RedrawRequested(
        iced::time::Instant::now(),
    ))];
    if pointer != Pointer::Away {
        events.insert(
            0,
            Event::Mouse(mouse::Event::CursorMoved { position: spot }),
        );
    }
    if pointer == Pointer::Down {
        events.insert(
            1,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        );
    }
    let _ = interface.update(
        &events,
        cursor,
        renderer,
        &mut iced::advanced::clipboard::Null,
        &mut Vec::new(),
    );
    let style = Style {
        text_color: Color::BLACK,
    };
    interface.draw(renderer, &theme, &style, cursor);
    let pixels = Size::new(SIZE.width as u32, SIZE.height as u32);
    let rgba = renderer.screenshot(pixels, 1.0, page);
    let at = |x: f32, y: f32| {
        let at = (y as u32 * pixels.width + x as u32) as usize * 4;
        Color::from_rgb8(rgba[at], rgba[at + 1], rgba[at + 2])
    };
    (at(SIZE.width / 2.0, 30.0), at(spot.x, spot.y))
}

fn contrast(a: Color, b: Color) -> f32 {
    let luminance = |color: Color| {
        let [red, green, blue, _] = color.into_linear();
        0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
    };
    let (a, b) = (luminance(a), luminance(b));
    a.max(b) / a.min(b)
}

fn check(renderer: &mut iced::Renderer) {
    let pages = [
        Color::BLACK,
        Color::from_rgb8(128, 128, 128),
        Color::WHITE,
        Color::from_rgb8(255, 0, 0),
        Color::from_rgb8(0, 0, 255),
        Color::from_rgb8(255, 255, 0),
    ];
    for floating in [false, true] {
        component::set_floating_bars(floating);
        for dark in [false, true] {
            let inks = Scheme::new(scheme::DEFAULT_SEED, dark);
            for selected in [false, true] {
                for pointer in [Pointer::Away, Pointer::Over, Pointer::Down] {
                    let mut fills = Vec::new();
                    for page in pages {
                        let (bar, button) = drawn(renderer, dark, page, pointer, selected);
                        let case = format!(
                            "{} {page:?} {bar:?} {button:?} dark {dark} floating {floating} \
                             selected {selected} {pointer:?}",
                            renderer.name()
                        );
                        assert_eq!(bar.into_rgba8(), inks.surface.into_rgba8(), "{case}");
                        assert!(contrast(bar, inks.on_surface_variant) >= 4.5, "{case}");
                        assert!(contrast(button, inks.on_surface) >= 4.5, "{case}");
                        assert_eq!(
                            button == bar,
                            !selected && pointer == Pointer::Away,
                            "{case}"
                        );
                        fills.push(button.into_rgba8());
                    }
                    fills.dedup();
                    assert_eq!(fills.len(), 1, "the page shows through the bar");
                }
            }
        }
    }
    component::set_floating_bars(false);
}

#[test]
fn icons_on_a_bar_read_over_any_page() {
    let mut checked = 0;
    // Machines without a GPU still check the software renderer.
    for backend in ["tiny-skia", "wgpu"] {
        let renderer = iced::Renderer::new(apochromatic::ui::font::TEXT, 14.into(), Some(backend));
        if let Some(mut renderer) = block_on(renderer) {
            check(&mut renderer);
            checked += 1;
        }
    }
    assert!(checked > 0);
}
