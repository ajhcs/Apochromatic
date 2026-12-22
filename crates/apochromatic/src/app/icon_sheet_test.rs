//! An opt-in sheet of every icon, drawn off screen by the renderers the app
//! uses. Set APOCHROMATIC_PREVIEWS to a folder and run
//! cargo test --bin Apochromatic icon_sheet -- --ignored
use apochromatic::ui::{self, Icon};
use iced::advanced::renderer::{Headless, Style};
use iced::futures::executor::block_on;
use iced::mouse::Cursor;
use iced::widget::{column, container, row, text};
use iced::{Center, Color, Element, Fill, Size, Theme};
use iced_runtime::{UserInterface, user_interface::Cache};

const COLUMNS: usize = 8;
const CELL: Size = Size::new(150., 58.);

fn sheet<'a>(ground: Color, ink: Color) -> Element<'a, ()> {
    let rows = Icon::ALL.chunks(COLUMNS).map(|icons| {
        row(icons.iter().map(|&icon| {
            let sizes = [16., 20., 28.].map(|side| ui::icon::symbol(icon, side));
            let name = text(format!("{icon:?}")).size(10).font(ui::font::TEXT);
            container(
                column![row(sizes).spacing(14).height(32).align_y(Center), name]
                    .spacing(4)
                    .align_x(Center),
            )
            .center_x(CELL.width)
            .height(CELL.height)
            .into()
        }))
        .into()
    });
    container(column(rows))
        .padding(10)
        .width(Fill)
        .height(Fill)
        .style(move |_| container::Style {
            background: Some(ground.into()),
            text_color: Some(ink),
            ..Default::default()
        })
        .into()
}

#[test]
#[ignore = "requires a WGPU adapter and an explicit preview destination"]
fn icon_sheet() {
    let out = std::env::var_os("APOCHROMATIC_PREVIEWS").expect("Set APOCHROMATIC_PREVIEWS");
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    {
        let mut fonts = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for bytes in ui::font::files() {
            fonts.load_font(bytes);
        }
    }
    let size = Size::new(
        20. + CELL.width * COLUMNS as f32,
        20. + CELL.height * Icon::ALL.len().div_ceil(COLUMNS) as f32,
    );
    let grey = |level| Color::from_rgb8(level, level, level);
    for backend in ["wgpu", "tiny-skia"] {
        let renderer = iced::Renderer::new(ui::font::TEXT, 14.into(), Some(backend));
        let mut renderer = block_on(renderer).expect("the renderer is unavailable");
        for (mode, ground, ink) in [("light", 0xff, 0x0d), ("dark", 0x21, 0xf3)] {
            for scale in [1_u8, 2] {
                let (ground, ink) = (grey(ground), grey(ink));
                let view = sheet(ground, ink);
                let mut interface =
                    UserInterface::build(view, size, Cache::default(), &mut renderer);
                let style = Style { text_color: ink };
                interface.draw(&mut renderer, &Theme::Light, &style, Cursor::Unavailable);
                let factor = f32::from(scale);
                let pixels = Size::new((size.width * factor) as u32, (size.height * factor) as u32);
                let rgba = renderer.screenshot(pixels, factor, ground);
                image::save_buffer(
                    out.join(format!("icons-{backend}-{mode}-{scale}x.png")),
                    &rgba,
                    pixels.width,
                    pixels.height,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
    }
}
