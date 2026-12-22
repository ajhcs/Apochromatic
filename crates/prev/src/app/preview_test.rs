//! Opt-in GPU captures of real app views. Set APOCHROMATIC_PREVIEWS to a
//! destination folder and run cargo test --bin Apochromatic gpu_previews -- --ignored.
use super::*;
use iced::advanced::renderer::Headless;
use iced::futures::stream::BoxStream;
use iced::futures::{StreamExt, executor::block_on};
use iced::mouse::Cursor;
use iced_runtime::{
    Action as RuntimeAction, UserInterface,
    user_interface::{self, Cache},
};
use std::task::Poll;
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
        assert!(out.join("markdown-narrow-dark.png").is_file());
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
    let renderer = block_on(iced::Renderer::new(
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
    app.settings_tab = settings_view::SettingsTab::Appearance;
    let samples = tempfile::tempdir().unwrap();
    let mut shots = Shots {
        renderer,
        app,
        tasks: Vec::new(),
        out: out.clone(),
    };

    let start = *shots.app.windows.keys().next().unwrap();
    shots.tell(Message::ScaleFactor(start, SCALE));
    let normal = Size::new(1120., 800.);
    let narrow = Size::new(480., 640.);
    shots.both(start, "start", None);
    let keep = shots.app.windows[&start].size;
    shots.resize(start, narrow);
    shots.both(start, "start-narrow", None);
    shots.resize(start, normal);
    shots.app.windows.get_mut(&start).unwrap().settings_open = true;
    shots.both(start, "settings", None);
    shots.app.settings_tab = settings_view::SettingsTab::General;
    shots.both(start, "settings-general", None);
    shots.app.settings_tab = settings_view::SettingsTab::Appearance;
    shots.resize(start, narrow);
    shots.both(start, "settings-narrow", None);
    shots.app.windows.get_mut(&start).unwrap().settings_open = false;
    shots.resize(start, keep);

    use pdf_window::Message::{Edit, Menu, Overflow, ShowSidebar, ToggleInspector, Viewer};
    use prev::pdf::{
        markup::Tool,
        viewer::{PdfMessage, editing::EditMessage},
    };
    let pdf = shots.open(welcome::practice_file().unwrap());
    let tell = |shots: &mut Shots, message| shots.tell(Message::Pdf(pdf, message));
    shots.resize(pdf, normal);
    assert!(
        shots.app.pdf_mut(pdf).unwrap().document().is_some(),
        "the practice PDF could not open"
    );
    let over_tool = Some(iced::Point::new(60., 22.));
    shots.both(pdf, "pdf-plain", over_tool);
    tell(&mut shots, pdf_window::Message::ToggleMarkupBar);
    shots.both(pdf, "pdf", None);
    tell(&mut shots, Menu(Some(pdf_window::Menu::Notation)));
    shots.both(pdf, "menu", None);
    tell(&mut shots, Menu(Some(pdf_window::Menu::Shapes)));
    shots.both(pdf, "menu-shapes", None);
    tell(&mut shots, Menu(None));
    tell(&mut shots, Overflow(Some(pdf_window::Bar::Main)));
    shots.both(pdf, "more", None);
    tell(&mut shots, Overflow(None));
    tell(
        &mut shots,
        ShowSidebar(Some(pdf_window::Sidebar::Thumbnails)),
    );
    tell(&mut shots, ToggleInspector);
    shots.both(pdf, "panels", None);
    tell(&mut shots, ToggleInspector);
    tell(&mut shots, ShowSidebar(None));
    shots.resize(pdf, narrow);
    shots.both(pdf, "pdf-narrow", None);
    tell(&mut shots, Overflow(Some(pdf_window::Bar::Main)));
    shots.both(pdf, "more-narrow", None);
    tell(&mut shots, Overflow(None));
    shots.resize(pdf, normal);
    component::set_floating_bars(true);
    shots.tell(Message::Pointer(pdf, true));
    shots.both(pdf, "floating", None);
    component::set_floating_bars(false);

    // A note is made only on this test's temporary copy of the practice PDF.
    for action in [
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
        tell(&mut shots, action);
    }
    shots.both(pdf, "note", None);

    let table = samples.path().join("Planets.csv");
    let mut rows = String::from("Planet,Moons,Day (h),Distance (AU),Seen on\n");
    for index in 0..60 {
        let (name, moons, day, distance) = [
            ("Mercury", 0, 4222.6, 0.39),
            ("Venus", 0, 2802.0, 0.72),
            ("Mars", 2, 24.7, 1.52),
            ("Jupiter", 95, 9.9, 5.2),
            ("Saturn", 146, 10.7, 9.54),
        ][index % 5];
        rows += &format!(
            "{name},{moons},{day},{distance},2026-06-{:02}\n",
            index % 30 + 1
        );
    }
    fs::write(&table, rows).unwrap();
    let sheet = shots.open(table);
    shots.resize(sheet, normal);
    shots.both(sheet, "sheet", None);
    shots.resize(sheet, narrow);
    shots.both(sheet, "sheet-narrow", None);

    let photo = samples.path().join("Dusk.png");
    image::RgbImage::from_fn(1800, 1200, |x, y| {
        let height = y as f32 / 1200.;
        let hill = 0.72 + 0.08 * (x as f32 / 260.).sin() + 0.04 * (x as f32 / 90.).cos();
        if height > hill {
            image::Rgb([18, 22, 38])
        } else {
            image::Rgb([
                (40. + 200. * height) as u8,
                (50. + 90. * height) as u8,
                (120. - 20. * height) as u8,
            ])
        }
    })
    .save(&photo)
    .unwrap();
    let photo = shots.open(photo);
    shots.resize(photo, normal);
    shots.both(photo, "photo", None);
    shots.tell(Message::Image(photo, image_window::Message::ToggleMarkup));
    shots.both(photo, "photo-markup", None);
    shots.tell(Message::Image(photo, image_window::Message::ToggleMarkup));
    shots.resize(photo, narrow);
    shots.both(photo, "photo-narrow", None);

    let notes = samples.path().join("Observing.md");
    fs::write(
        &notes,
        "# Observing list\n\nA clear night in **June**, with a [chart](https://example.org) at hand.\n\n\
         - [x] Pack the red torch\n- [ ] Align the mount\n\n> Give your eyes twenty minutes.\n\n\
         | Object | Magnitude |\n|---|---:|\n| Saturn | 0.6 |\n| M13 | 5.8 |\n\n\
         ## Exposure\n\n```rust\nlet seconds = 30 * frames;\n```\n",
    )
    .unwrap();
    let notes = shots.open(notes);
    shots.resize(notes, normal);
    shots.both(notes, "markdown", None);
    shots.resize(notes, narrow);
    shots.both(notes, "markdown-narrow", None);
}

/// Twice the size, as on a sharp screen, so that hairlines can be judged.
const SCALE: f32 = 2.;

/// The app without windows on the screen, and where its pictures go.
struct Shots {
    renderer: iced::Renderer,
    app: Prev,
    tasks: Vec<BoxStream<'static, RuntimeAction<Message>>>,
    out: PathBuf,
}

impl Shots {
    /// Handles `message` and everything that follows from it.
    fn tell(&mut self, message: Message) {
        let task = self.app.update(message);
        self.settle(task);
    }

    /// Some tasks watch a file or serve a window for as long as it is open,
    /// so this waits until all of them have been quiet for a while.
    fn settle(&mut self, task: Task<Message>) {
        self.settle_for(task, 400);
    }

    fn settle_for(&mut self, task: Task<Message>, quiet: u64) {
        let quiet = std::time::Duration::from_millis(quiet);
        self.tasks.extend(iced_runtime::task::into_stream(task));
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let mut heard = iced::time::Instant::now();
        while !self.tasks.is_empty() && heard.elapsed() < quiet {
            let mut messages = Vec::new();
            self.tasks.retain_mut(|stream| {
                loop {
                    match stream.poll_next_unpin(&mut context) {
                        Poll::Ready(Some(RuntimeAction::Output(message))) => {
                            messages.push(message);
                        }
                        // What asks something of a window gets no answer.
                        Poll::Ready(Some(_)) => {}
                        Poll::Ready(None) => return false,
                        Poll::Pending => return true,
                    }
                }
            });
            if messages.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(4));
            } else {
                heard = iced::time::Instant::now();
            }
            for message in messages {
                let task = self.app.update(message);
                self.tasks.extend(iced_runtime::task::into_stream(task));
            }
        }
    }

    fn open(&mut self, path: PathBuf) -> window::Id {
        let task = self.app.open_paths(vec![path.clone()]);
        // A busy computer can take a while to read a file.
        self.settle_for(task, 3000);
        let path = prev_store::paths::canonical(&path);
        let id = self.app.window_showing(&path).unwrap();
        // Or pages would be drawn at half the pixels of the picture.
        self.tell(Message::ScaleFactor(id, SCALE));
        id
    }

    fn resize(&mut self, id: window::Id, size: Size) {
        self.app.windows.get_mut(&id).unwrap().size = size;
        self.look(id, Cursor::Unavailable);
    }

    /// Lets the views report their sizes and ask for what they show.
    fn look(&mut self, id: window::Id, cursor: Cursor) {
        for _ in 0..3 {
            let (messages, _) = frame(&mut self.renderer, &self.app, id, cursor, |_, _| {});
            if messages.is_empty() {
                break;
            }
            for message in messages {
                self.tell(message);
            }
        }
    }

    /// Pictures of a window in light and dark.
    fn both(&mut self, id: window::Id, name: &str, pointer: Option<iced::Point>) {
        let cursor = pointer.map_or(Cursor::Unavailable, Cursor::Available);
        for (appearance, suffix) in [(Appearance::Light, "light"), (Appearance::Dark, "dark")] {
            self.app.settings.appearance = appearance;
            self.app.refresh_theme();
            self.look(id, cursor);
            let file = self.out.join(format!("{name}-{suffix}.png"));
            capture(&mut self.renderer, &self.app, id, cursor, &file);
        }
    }
}

/// Builds a window and has it draw one frame. Returns its messages, and
/// when it wants the next frame, once the pointer has rested.
fn frame(
    renderer: &mut iced::Renderer,
    app: &Prev,
    id: window::Id,
    cursor: Cursor,
    draw: impl FnOnce(&mut UserInterface<'_, Message, iced::Theme, iced::Renderer>, &mut iced::Renderer),
) -> (Vec<Message>, window::RedrawRequest) {
    let mut interface = UserInterface::build(
        app.view(id),
        app.windows[&id].size,
        Cache::default(),
        renderer,
    );
    let mut messages = Vec::new();
    let mut next = window::RedrawRequest::Wait;
    // The second frame changes nothing, so nothing may ask for a third.
    for _ in 0..2 {
        let (state, _) = interface.update(
            &[Event::Window(window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ))],
            cursor,
            renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        next = match state {
            user_interface::State::Updated { redraw_request, .. } => redraw_request,
            user_interface::State::Outdated => window::RedrawRequest::Wait,
        };
    }
    draw(&mut interface, renderer);
    (messages, next)
}

fn capture(renderer: &mut iced::Renderer, app: &Prev, id: window::Id, cursor: Cursor, file: &Path) {
    let size = app.windows[&id].size;
    let pixels = Size::new((size.width * SCALE) as u32, (size.height * SCALE) as u32);
    let scheme = ui::Scheme::of(&app.theme);
    let (_, next) = frame(renderer, app, id, cursor, |interface, renderer| {
        let mut shoot = || {
            interface.draw(
                renderer,
                &app.theme,
                &iced::advanced::renderer::Style {
                    text_color: scheme.on_surface,
                },
                cursor,
            );
            renderer.screenshot(pixels, SCALE, scheme.surface)
        };
        // Pictures reach the graphics card on another thread, once drawn.
        shoot();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let bytes = shoot();
        image::save_buffer(
            file,
            &bytes,
            pixels.width,
            pixels.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    });
    assert_ne!(
        next,
        window::RedrawRequest::NextFrame,
        "{} keeps drawing while nothing happens",
        file.display()
    );
}
