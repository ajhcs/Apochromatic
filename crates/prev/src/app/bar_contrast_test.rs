//! Bars keep their icons readable over any document, and look the same as
//! ever over an ordinary one.
use iced::advanced::renderer::{Headless, Style};
use iced::futures::executor::block_on;
use iced::mouse::Cursor;
use iced::widget::{Space, container, stack};
use iced::{Color, Fill, Size};
use iced_runtime::{UserInterface, user_interface::Cache};
use prev::ui::{Scheme, blend, component, scheme};

const SIZE: Size = Size::new(480.0, 96.0);

/// The color in the middle of an empty bar over a page of one color.
fn bar_over(renderer: &mut iced::Renderer, dark: bool, page: Color) -> Color {
    let theme = scheme::theme("bar".into(), scheme::DEFAULT_SEED, dark);
    let under = container(Space::new().width(Fill).height(Fill))
        .style(move |_| container::Style::default().background(page));
    let bar = component::toolbar(Space::new().width(Fill).height(Fill));
    let view: iced::Element<'_, ()> = stack![under, bar].into();
    let mut interface = UserInterface::build(view, SIZE, Cache::default(), renderer);
    let style = Style {
        text_color: Color::BLACK,
    };
    interface.draw(renderer, &theme, &style, Cursor::Unavailable);
    let pixels = Size::new(SIZE.width as u32, SIZE.height as u32);
    let rgba = renderer.screenshot(pixels, 1.0, page);
    let at = (30 * pixels.width + pixels.width / 2) as usize * 4;
    Color::from_rgb8(rgba[at], rgba[at + 1], rgba[at + 2])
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
    let glass = renderer.name() == "wgpu";
    let gray = |value| Color::from_rgb8(value, value, value);
    let pages = [
        gray(0),
        gray(40),
        gray(90),
        gray(128),
        gray(170),
        gray(210),
        gray(255),
        Color::from_rgb8(255, 0, 0),
        Color::from_rgb8(0, 255, 0),
        Color::from_rgb8(0, 0, 255),
        Color::from_rgb8(255, 255, 0),
        Color::from_rgb8(20, 40, 90),
    ];
    for floating in [false, true] {
        component::set_floating_bars(floating);
        for transparency in [0.0, 25.0, 90.0] {
            component::set_floating_transparency(transparency);
            for dark in [false, true] {
                let inks = Scheme::new(scheme::DEFAULT_SEED, dark);
                for page in pages {
                    let bar = bar_over(renderer, dark, page);
                    let case = format!(
                        "{} {page:?} {bar:?} dark {dark} floating {floating} {transparency}",
                        renderer.name()
                    );
                    for ink in [inks.on_surface, inks.on_surface_variant] {
                        assert!(contrast(bar, ink) >= 4.5, "{} {case}", contrast(bar, ink));
                    }
                    let disabled = blend(bar, inks.on_surface, 0.38);
                    assert!(
                        contrast(bar, disabled) >= 1.9,
                        "{} {case}",
                        contrast(bar, disabled)
                    );
                }
                // Paper in the light theme and a dark page in the dark one
                // show through as they always have.
                for page in if dark { [0, 40] } else { [225, 255] } {
                    let page = gray(page);
                    let opacity = match (floating, dark) {
                        (true, _) => 0.14 + 0.45 * (1.0 - transparency / 100.0),
                        (false, true) => 0.47 + 0.34 * (0.25 - transparency / 100.0),
                        (false, false) => 0.32 + 0.34 * (0.25 - transparency / 100.0),
                    };
                    let plain = blend(page, inks.chrome, opacity);
                    let bar = bar_over(renderer, dark, page);
                    let off = (bar.r - plain.r).abs().max((bar.g - plain.g).abs());
                    assert!(!glass || off < 1.6 / 255.0, "{page:?} {bar:?} {plain:?}");
                }
            }
        }
    }
    component::set_floating_bars(false);
    component::set_floating_transparency(0.0);
}

#[test]
fn icons_on_a_bar_read_over_any_page() {
    let mut checked = 0;
    // Machines without a GPU still check the software renderer.
    for backend in ["tiny-skia", "wgpu"] {
        let renderer = iced::Renderer::new(prev::ui::font::TEXT, 14.into(), Some(backend));
        if let Some(mut renderer) = block_on(renderer) {
            check(&mut renderer);
            checked += 1;
        }
    }
    assert!(checked > 0);
}

/// The two bars as a window places them, without the slide.
fn placed<'a>(top: iced::Element<'a, ()>, second: iced::Element<'a, ()>) -> iced::Element<'a, ()> {
    let floating = component::floating_bars_enabled();
    iced::widget::column![top, second]
        .spacing(if floating {
            component::FLOATING_GAP
        } else {
            0.0
        })
        .padding(if floating {
            component::FLOATING_MARGIN
        } else {
            0.0
        })
        .into()
}

/// A toolbar over a markup bar with enabled and disabled tools, a label and
/// a selected tool; or the bars alone, to measure what is behind the icons.
fn bars<'a>(empty: bool) -> iced::Element<'a, ()> {
    use component::{toggle_tool, tool};
    use prev::ui::{Icon, Type, styled};
    if empty {
        let blank = || Space::new().width(Fill).height(Fill);
        return placed(
            component::toolbar(blank()),
            component::secondary_toolbar(blank(), component::SECONDARY_HEIGHT),
        );
    }
    let row = || {
        iced::widget::row![
            tool(Icon::FolderOpen, "", Some(())),
            tool(Icon::RotateRight, "", Some(())),
            toggle_tool(Icon::Crop, "", true, ()),
            styled("100%", Type::BodyLarge),
            tool(Icon::Undo, "", None),
            tool(Icon::Redo, "", None),
            Space::new().width(120),
            tool(Icon::Settings, "", Some(())),
            styled("Markup", Type::LabelLarge),
            Space::new().width(Fill),
            tool(Icon::Undo, "", None),
            tool(Icon::Settings, "", Some(())),
        ]
        .spacing(8)
        .align_y(iced::Center)
    };
    placed(
        component::toolbar(row()),
        component::secondary_toolbar(row(), component::SECONDARY_HEIGHT),
    )
}

/// Set BAR_PAGES to a folder of PNG files, 1880 by 480 pixels: each is drawn
/// under the bars at two pixels per point, into the folder BAR_CAPTURES.
#[test]
#[ignore = "requires a WGPU adapter, BAR_PAGES and BAR_CAPTURES"]
fn bar_captures() {
    use iced::advanced::image::Renderer as _;
    let folder = |name| std::path::PathBuf::from(std::env::var_os(name).unwrap());
    let (pages, out) = (folder("BAR_PAGES"), folder("BAR_CAPTURES"));
    {
        let mut fonts = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for bytes in prev::ui::font::files() {
            fonts.load_font(bytes);
        }
    }
    let renderer = iced::Renderer::new(prev::ui::font::TEXT, 14.into(), Some("wgpu"));
    let mut renderer = block_on(renderer).unwrap();
    component::set_floating_transparency(25.0);
    for page in std::fs::read_dir(pages).unwrap() {
        let page = page.unwrap().path();
        let name = page.file_stem().unwrap().to_string_lossy().into_owned();
        let handle = iced::widget::image::Handle::from_path(&page);
        let _uploaded = renderer.load_image(&handle).unwrap();
        for (floating, dark, empty) in (0..8).map(|n| (n & 4 != 0, n & 2 != 0, n & 1 != 0)) {
            component::set_floating_bars(floating);
            let under = iced::widget::image(handle.clone()).width(Fill).height(Fill);
            let view: iced::Element<'_, ()> = stack![under, bars(empty)].into();
            let size = Size::new(940.0, 240.0);
            let mut interface = UserInterface::build(view, size, Cache::default(), &mut renderer);
            let theme = scheme::theme("bar".into(), scheme::DEFAULT_SEED, dark);
            let style = Style {
                text_color: Scheme::of(&theme).on_surface,
            };
            interface.draw(&mut renderer, &theme, &style, Cursor::Unavailable);
            let rgba = renderer.screenshot(Size::new(1880, 480), 2.0, Color::BLACK);
            let file = format!(
                "{name}-{}-{}{}.png",
                if floating { "floating" } else { "docked" },
                if dark { "dark" } else { "light" },
                if empty { "-empty" } else { "" }
            );
            let picture = prev_image::encode::encode_rgba(
                1880,
                480,
                &rgba,
                prev_image::encode::SaveFormat::Png,
            );
            std::fs::write(out.join(file), picture.unwrap()).unwrap();
        }
    }
    component::set_floating_bars(false);
}
