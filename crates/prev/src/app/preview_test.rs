//! Opt-in GPU captures of real app views. Set APOCHROMATIC_PREVIEWS to a
//! destination folder and run cargo test --bin Apochromatic gpu_previews -- --ignored.
use super::*;
use iced::advanced::renderer::Headless;
use iced::futures::{StreamExt, executor::block_on};
use iced::mouse::Cursor;
use iced_runtime::{Action as RuntimeAction, UserInterface, user_interface::Cache};
use std::{env, fs, process::Command};

#[test]
#[ignore = "requires a WGPU adapter and an explicit preview destination"]
fn gpu_previews() {
    let out =
        PathBuf::from(env::var_os("APOCHROMATIC_PREVIEWS").expect("Set APOCHROMATIC_PREVIEWS"));
    // Isolate all settings, bookmarks, sample edits and caches in a temporary
    // profile. Changing the current process environment would race other tests.
    if env::var_os("APOCHROMATIC_PREVIEW_CHILD").is_none() {
        let profile = tempfile::tempdir().unwrap();
        let mut child = Command::new(env::current_exe().unwrap());
        for key in [
            "APPDATA",
            "LOCALAPPDATA",
            "USERPROFILE",
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
        ] {
            child.env(key, profile.path());
        }
        let result = child
            .env("APOCHROMATIC_PREVIEW_CHILD", "1")
            .args([
                "--ignored",
                "--exact",
                "app::preview_test::gpu_previews",
                "--nocapture",
            ])
            .status()
            .unwrap();
        assert!(result.success());
        assert!(out.join("pdf-light.png").is_file());
        return;
    }
    fs::create_dir_all(&out).unwrap();
    {
        let mut fonts = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap();
        for bytes in ui::font::files() {
            fonts.load_font(bytes);
        }
        let extra: [&[u8]; 3] = [
            prev::pdf::signature::FONT_FILE,
            include_bytes!("../../assets/DMSerifDisplay-Regular.ttf"),
            include_bytes!("../../assets/fonts/PatrickHand-Regular.ttf"),
        ];
        for bytes in extra {
            fonts.load_font(std::borrow::Cow::Borrowed(bytes));
        }
    }
    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        ui::font::DEFAULT_SIZE.into(),
        Some("wgpu"),
    ))
    .expect("WGPU adapter unavailable");
    assert_eq!(renderer.name(), "wgpu");
    // Dropping the bootstrap tasks keeps window creation and OS probes inert.
    let (mut app, _) = Prev::boot(Vec::new(), None);
    prev::i18n::set_language(Some("en"));
    ui::motion::set_reduced(true);
    let id = *app.windows.keys().next().unwrap();
    app.settings_tab = settings_view::SettingsTab::Appearance;
    let normal = Size::new(1120., 800.);
    let start = app.windows[&id].size;
    for (mode, file, size, settings) in [
        (Appearance::Light, "welcome-light", start, false),
        (Appearance::Dark, "welcome-dark", start, false),
        (
            Appearance::Light,
            "appearance-compact",
            Size::new(570., 480.),
            true,
        ),
        (Appearance::Light, "appearance-light", normal, true),
        (Appearance::Dark, "appearance-dark", normal, true),
    ] {
        let window = app.windows.get_mut(&id).unwrap();
        window.size = size;
        window.settings_open = settings;
        app.settings.appearance = mode;
        app.refresh_theme();
        capture(&mut renderer, &app, id, Cursor::Unavailable, 1., &out, file);
    }

    let path = welcome::practice_file().unwrap();
    let (mut pdf, opened) = PdfWindow::open(path.clone());
    pdf.prepare_practice();
    settle(&mut pdf, opened);
    assert!(pdf.document().is_some(), "the practice PDF could not open");
    let markup = pdf.update(pdf_window::Message::ToggleMarkupBar);
    settle(&mut pdf, markup);
    let window = app.windows.get_mut(&id).unwrap();
    window.settings_open = false;
    window.content = Content::Document(Document {
        path,
        kind: Ok(Some(FileKind::Pdf)),
        pdf: Some(Box::new(pdf)),
        images: None,
        markdown: None,
        sheet: None,
    });
    // Exercise the same open, resize, and close paths used by a reader.
    use ui::resize::Drag;
    let idle = Cursor::Unavailable;
    let over_close = Cursor::Available(iced::Point::new(normal.width - 28., 30.));
    for (mode, file, scale, cursor, resize) in [
        (Appearance::Light, "pdf-light", 1., idle, None),
        (Appearance::Light, "inspector-light", 1., idle, Some(0.)),
        (
            Appearance::Light,
            "inspector-compact",
            1.,
            over_close,
            Some(40.),
        ),
        (Appearance::Dark, "inspector-dark", 1., idle, Some(-40.)),
        (
            Appearance::Dark,
            "pdf-dark-hover-2x",
            2.,
            Cursor::Available(iced::Point::new(28., 28.)),
            None,
        ),
    ] {
        app.settings.appearance = mode;
        app.refresh_theme();
        let pdf = app.pdf_mut(id).unwrap();
        if pdf.inspector_shown() != resize.is_some() {
            let task = pdf.update(pdf_window::Message::ToggleInspector);
            settle(pdf, task);
            assert_eq!(pdf.inspector_shown(), resize.is_some());
        }
        if let Some(offset) = resize.filter(|offset| *offset != 0.) {
            for drag in [Drag::Started, Drag::Moved(offset), Drag::Ended] {
                let task = pdf.update(pdf_window::Message::InspectorResized(drag));
                settle(pdf, task);
            }
        }
        let task = pdf.set_device_scale(scale);
        settle(pdf, task);
        // Let the real viewport report its geometry and request its page tiles.
        let messages = frame(&mut renderer, &app, id, cursor, |_, _| {});
        let pdf = app.pdf_mut(id).unwrap();
        for message in messages {
            if let Message::Pdf(_, action) = message {
                let task = pdf.update(action);
                settle(pdf, task);
            }
        }
        capture(&mut renderer, &app, id, cursor, scale, &out, file);
    }

    use pdf_window::Message::{Edit, Menu, Viewer};
    use prev::pdf::{
        markup::Tool,
        viewer::{PdfMessage, editing::EditMessage},
    };
    let pdf = app.pdf_mut(id).unwrap();
    let action = pdf.update(Menu(Some(pdf_window::Menu::Notation)));
    settle(pdf, action);
    capture(
        &mut renderer,
        &app,
        id,
        Cursor::Unavailable,
        1.,
        &out,
        "mark-menu",
    );

    // A note is made only on this test's temporary copy of the practice PDF.
    let pdf = app.pdf_mut(id).unwrap();
    for action in [
        Menu(None),
        Edit(EditMessage::SetTool(Tool::Note)),
        Viewer(PdfMessage::Press {
            x: 530.,
            y: 344.,
            clicks: 1,
        }),
        Viewer(PdfMessage::Release { x: 530., y: 344. }),
        Edit(EditMessage::TextAction(
            iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(
                std::sync::Arc::new("Bring the telescope!\nLook for Saturn’s rings.".into()),
            )),
        )),
    ] {
        let task = pdf.update(action);
        settle(pdf, task);
    }
    app.settings.appearance = Appearance::Light;
    app.refresh_theme();
    capture(
        &mut renderer,
        &app,
        id,
        Cursor::Unavailable,
        1.,
        &out,
        "note",
    );

    // Write both comparisons before checking the optics so failures are inspectable.
    component::set_floating_bars(false);
    let results = [
        (Appearance::Light, "lens-light"),
        (Appearance::Dark, "lens-dark"),
    ]
    .map(|(appearance, name)| {
        app.settings.appearance = appearance;
        app.refresh_theme();
        let (changed, neighbor) = lens_probe(&mut renderer, &app.theme, &out, name);
        (name, changed, neighbor)
    });
    for (name, changed, neighbor) in results {
        assert!(
            changed > 0,
            "{name}: peripheral defocus did not respond to the glyph"
        );
        assert_eq!(
            neighbor, 0,
            "{name}: edge blur leaked into the adjacent lens"
        );
    }
}

/// Compare the same selected toolbar twice, changing only the central icon.
fn lens_probe(
    renderer: &mut iced::Renderer,
    theme: &Theme,
    out: &Path,
    name: &str,
) -> (usize, usize) {
    use component::{BAR_PADDING, TOOL_WIDTH, TOOLBAR_GAP, TOOLBAR_HEIGHT};
    const SCALE: f32 = 4.;
    let stride = TOOL_WIDTH + TOOLBAR_GAP;
    let size = Size::new(2. * BAR_PADDING + 7. * stride - TOOLBAR_GAP, TOOLBAR_HEIGHT);
    let pixels = Size::new((size.width * SCALE) as u32, (size.height * SCALE) as u32);
    let scheme = ui::Scheme::of(theme);
    let mut render = |middle, cursor, oversized: bool| {
        let icons = [
            Icon::FolderOpen,
            Icon::EditDocument,
            Icon::ArrowSelector,
            middle,
            Icon::Settings,
            Icon::InkHighlighter,
            Icon::Undo,
        ];
        let buttons = icons.into_iter().map(|glyph| {
            if oversized && glyph == middle {
                // Reach into the rim deliberately to test that the glass
                // still samples actual content at its outer edge.
                ui::button::custom(ui::button::Kind::Standard, ui::icon::symbol(glyph, 32.))
                    .unpadded()
                    .width(TOOL_WIDTH)
                    .selected(true)
                    .on_press(())
                    .into()
            } else {
                component::toggle_tool(glyph, "", true, ())
            }
        });
        let bar = component::toolbar(
            iced::widget::row(buttons)
                .spacing(TOOLBAR_GAP)
                .align_y(iced::Center),
        );
        let mut interface = UserInterface::build(bar, size, Cache::default(), renderer);
        let _ = interface.update(
            &[Event::Window(window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ))],
            cursor,
            renderer,
            &mut iced::advanced::clipboard::Null,
            &mut Vec::new(),
        );
        interface.draw(
            renderer,
            theme,
            &iced::advanced::renderer::Style {
                text_color: scheme.on_surface,
            },
            cursor,
        );
        renderer.screenshot(pixels, SCALE, scheme.surface)
    };
    let crop = render(Icon::Crop, Cursor::Unavailable, false);
    let oversized = render(Icon::Crop, Cursor::Unavailable, true);
    let play = render(Icon::PlayArrow, Cursor::Unavailable, false);
    let center_x = BAR_PADDING + TOOL_WIDTH / 2. + 3. * stride;
    let tilt = render(
        Icon::Crop,
        Cursor::Available(iced::Point::new(center_x - 10., size.height / 2. + 7.)),
        false,
    );
    let mut center_changes = 0;
    let mut optical_changes = 0;
    for (i, (a, b)) in crop
        .as_chunks::<4>()
        .0
        .iter()
        .zip(tilt.as_chunks::<4>().0.iter())
        .enumerate()
    {
        if a == b {
            continue;
        }
        let x = (i % pixels.width as usize) as f32 + 0.5;
        let y = (i / pixels.width as usize) as f32 + 0.5;
        let radius = (x / SCALE - center_x).hypot(y / SCALE - size.height / 2.);
        if radius < 11.5 {
            center_changes += 1;
        }
        if (12.0..16.0).contains(&radius) {
            optical_changes += 1;
        }
    }
    println!(
        "{name}: pointer tilt changed {optical_changes} peripheral pixels, {center_changes} center pixels"
    );
    assert_eq!(center_changes, 0, "pointer motion shifted the center");
    assert!(optical_changes > 0, "peripheral focus was fixed");

    // Match the selected lens inset and lift in focus.rs and focus.wgsl.
    // Sample the curved outer zone, clear of the printed glyph.
    let rim_changes = |source: &[u8], slot: f32| {
        let cx = BAR_PADDING + TOOL_WIDTH / 2. + slot * stride;
        let cy = size.height / 2. - 0.8;
        let radius = TOOL_WIDTH / 2. - 0.5 - 2.65;
        let mut changed = 0;
        let width = pixels.width as usize;
        for (i, (a, b)) in source
            .as_chunks::<4>()
            .0
            .iter()
            .zip(play.as_chunks::<4>().0.iter())
            .enumerate()
        {
            let x = (i % width) as f32 + 0.5;
            let y = (i / width) as f32 + 0.5;
            let depth = radius - (x / SCALE - cx).hypot(y / SCALE - cy);
            if (0.0..=4.0).contains(&depth) && a[..3] != b[..3] {
                changed += 1;
            }
        }
        changed
    };
    let bleed = rim_changes(&crop, 3.);
    let changed = rim_changes(&oversized, 3.);
    let neighbor = rim_changes(&oversized, 4.);
    println!("{name}: {bleed} normal glyph rim pixels, {changed} oversized, {neighbor} adjacent");
    assert_eq!(bleed, 0, "normal icon ink spread into the rim");
    image::save_buffer(
        out.join(format!("{name}.png")),
        &[crop, play].concat(),
        pixels.width,
        pixels.height * 2,
        image::ColorType::Rgba8,
    )
    .unwrap();
    (changed, neighbor)
}

fn settle(pdf: &mut PdfWindow, task: Task<pdf_window::Message>) {
    let mut tasks = vec![task];
    while let Some(task) = tasks.pop() {
        if let Some(mut stream) = iced_runtime::task::into_stream(task) {
            while let Some(action) = block_on(stream.next()) {
                if let RuntimeAction::Output(message) = action {
                    tasks.push(pdf.update(message));
                }
            }
        }
    }
}

fn frame(
    renderer: &mut iced::Renderer,
    app: &Prev,
    id: window::Id,
    cursor: Cursor,
    draw: impl FnOnce(&mut UserInterface<'_, Message, iced::Theme, iced::Renderer>, &mut iced::Renderer),
) -> Vec<Message> {
    let mut interface = UserInterface::build(
        app.view(id),
        app.windows[&id].size,
        Cache::default(),
        renderer,
    );
    let mut messages = Vec::new();
    let _ = interface.update(
        &[Event::Window(window::Event::RedrawRequested(
            iced::time::Instant::now(),
        ))],
        cursor,
        renderer,
        &mut iced::advanced::clipboard::Null,
        &mut messages,
    );
    draw(&mut interface, renderer);
    messages
}

fn capture(
    renderer: &mut iced::Renderer,
    app: &Prev,
    id: window::Id,
    cursor: Cursor,
    scale: f32,
    out: &Path,
    name: &str,
) {
    let size = app.windows[&id].size;
    let pixels = Size::new((size.width * scale) as u32, (size.height * scale) as u32);
    let scheme = ui::Scheme::of(&app.theme);
    frame(renderer, app, id, cursor, |interface, renderer| {
        interface.draw(
            renderer,
            &app.theme,
            &iced::advanced::renderer::Style {
                text_color: scheme.on_surface,
            },
            cursor,
        );
        let bytes = renderer.screenshot(pixels, scale, scheme.surface);
        image::save_buffer(
            out.join(format!("{name}.png")),
            &bytes,
            pixels.width,
            pixels.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    });
}
