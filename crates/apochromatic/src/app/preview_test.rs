//! Opt-in GPU captures of real app views. Set APOCHROMATIC_PREVIEWS to a
//! destination folder and run cargo test --bin Apochromatic gpu_previews -- --ignored.
//! `sample_previews` takes the README's pictures the same way, of the files in
//! the folder APOCHROMATIC_SAMPLES, which scripts/make-samples.py makes.
//! With APOCHROMATIC_PREVIEW_RENDERER set to tiny-skia they are drawn without the
//! graphics card, as a document is on Windows until drawing it there proves slow.
use super::*;
use apochromatic::pdf::{
    layout::ViewMode,
    markup::Tool,
    viewer::{
        PdfMessage, Zoom,
        editing::{EditMessage, StyleChange},
    },
};
use iced::advanced::renderer::Headless;
use iced::advanced::widget::{Operation, operation::Outcome};
use iced::futures::stream::BoxStream;
use iced::futures::{StreamExt, executor::block_on};
use iced::mouse::Cursor;
use iced_runtime::{
    Action as RuntimeAction, UserInterface,
    user_interface::{self, Cache},
};
use std::collections::HashMap;
use std::task::Poll;
use std::{env, fs, process::Command};

#[test]
#[ignore = "requires a WGPU adapter and an explicit preview destination"]
fn gpu_previews() {
    let Some(mut shots) = Shots::begin("gpu_previews") else {
        return;
    };
    let samples = tempfile::tempdir().unwrap();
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
        Edit(EditMessage::SetTool(Tool::Comment)),
        Viewer(PdfMessage::Press {
            x: 530.,
            y: 344.,
            clicks: 1,
        }),
        Viewer(PdfMessage::Release { x: 530., y: 344. }),
        Edit(EditMessage::ChooseDestination(Some(
            apochromatic::pdf::viewer::editing::Destination::Pdf,
        ))),
        Edit(EditMessage::TextAction(
            iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(
                std::sync::Arc::new("Bring the telescope!\nLook for Saturn’s rings.".into()),
            )),
        )),
    ] {
        tell(&mut shots, action);
    }
    shots.both(pdf, "note", None);

    // An ordinary mark leaves the editor closed and joins the comment when copied.
    tell(&mut shots, Edit(EditMessage::Deselect));
    for action in [
        Edit(EditMessage::SetTool(Tool::Notation(
            apochromatic::pdf::notation::Notation::Circle,
        ))),
        Viewer(PdfMessage::Press {
            x: 560.,
            y: 250.,
            clicks: 1,
        }),
        Viewer(PdfMessage::Drag { x: 640., y: 275. }),
        Viewer(PdfMessage::Release { x: 640., y: 275. }),
    ] {
        tell(&mut shots, action);
    }
    shots.both(pdf, "mark", None);
    tell(&mut shots, pdf_window::Message::CopyMarks);
    shots.both(pdf, "marks-copied", None);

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

/// Pictures of every file in a folder, each in the state that shows best what
/// the app does with its kind: large ones, and small ones to put side by side.
#[test]
#[ignore = "requires a WGPU adapter, sample files and an explicit preview destination"]
fn sample_previews() {
    let Some(mut shots) = Shots::begin("sample_previews") else {
        return;
    };
    let samples = env::var_os("APOCHROMATIC_SAMPLES").expect("Set APOCHROMATIC_SAMPLES");
    let mut files: Vec<PathBuf> = fs::read_dir(samples)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();

    let start = *shots.app.windows.keys().next().unwrap();
    shots.tell(Message::ScaleFactor(start, SCALE));
    shots.both(start, "start", None);

    let pdf = shots.open(welcome::practice_file().unwrap());
    shots.resize(pdf, Size::new(1120., 800.));
    shots.tell(Message::Pdf(pdf, pdf_window::Message::ToggleMarkupBar));
    shots.tell(Message::Pdf(
        pdf,
        pdf_window::Message::Viewer(PdfMessage::Zoom(Zoom::FitPage)),
    ));
    shots.both(pdf, "apochromatic", None);

    for file in files {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let kind = file.extension().unwrap().to_string_lossy().into_owned();
        let id = shots.open(file);
        for (suffix, size, scale) in [
            ("", Size::new(1120., 740.), SCALE),
            (" small", Size::new(800., 530.), 1.39),
        ] {
            shots.scale = scale;
            shots.tell(Message::ScaleFactor(id, scale));
            shots.resize(id, size);
            let zoom = |zoom| Message::Pdf(id, pdf_window::Message::Viewer(PdfMessage::Zoom(zoom)));
            match kind.as_str() {
                "pptx" | "epub" => {
                    let sidebar = if kind == "pptx" {
                        pdf_window::Sidebar::Thumbnails
                    } else {
                        pdf_window::Sidebar::Contents
                    };
                    shots.tell(Message::Pdf(
                        id,
                        pdf_window::Message::ShowSidebar(Some(sidebar)),
                    ));
                    if kind == "epub" {
                        shots.tell(Message::Pdf(
                            id,
                            pdf_window::Message::Viewer(PdfMessage::SetMode(ViewMode::TwoPages)),
                        ));
                    }
                    shots.look(id, Cursor::Unavailable);
                    shots.tell(zoom(Zoom::FitPage));
                }
                "docx" => {
                    let small = scale != SCALE;
                    shots.tell(Message::Pdf(
                        id,
                        pdf_window::Message::ShowSidebar(
                            (!small).then_some(pdf_window::Sidebar::Contents),
                        ),
                    ));
                    shots.look(id, Cursor::Unavailable);
                    shots.tell(zoom(Zoom::FitWidth));
                }
                "xlsx" => shots.tell(Message::Sheet(id, sheet::Message::GoToChanged("B8".into()))),
                _ => {}
            }
            if kind == "xlsx" {
                shots.tell(Message::Sheet(id, sheet::Message::GoToSubmitted));
            }
            shots.both(id, &format!("{name}{suffix}"), None);
        }
        shots.scale = SCALE;
    }
}

/// The website's pictures of the files that scripts/make-guide-samples.py
/// makes, at the size the pages give for them.
#[test]
#[ignore = "requires a WGPU adapter, sample files and an explicit preview destination"]
fn guide_previews() {
    use pdf_window::Message::{
        Edit, Export, Menu, PageAction, ShowSidebar, ToggleInspector, ToggleMarkupBar, Viewer,
    };
    use pdf_window::Sidebar;

    let Some(mut shots) = Shots::begin("guide_previews") else {
        return;
    };
    shots.scale = 1.25;
    let size = Size::new(1088., 636.8);
    // In a home folder of their own, as the inspector shows where a file is.
    let samples =
        PathBuf::from(env::var_os("APOCHROMATIC_SAMPLES").expect("Set APOCHROMATIC_SAMPLES"));
    let home = PathBuf::from(env::var_os("USERPROFILE").or(env::var_os("HOME")).unwrap());
    for folder in ["Documents", "Pictures"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    fs::create_dir_all(shots.out.join("languages")).unwrap();
    for entry in fs::read_dir(samples).unwrap() {
        let path = entry.unwrap().path();
        let photo = path.extension().is_some_and(|kind| kind == "jpg");
        let folder = home.join(if photo { "Pictures" } else { "Documents" });
        fs::copy(&path, folder.join(path.file_name().unwrap())).unwrap();
    }
    let document = |name: &str| home.join("Documents").join(name);
    let go = |page| Viewer(PdfMessage::GoTo { page, point: None });

    let report = shots.open(document("Annual Report 2026.pdf"));
    shots.resize(report, size);
    shots.pdf(
        report,
        [
            ShowSidebar(Some(Sidebar::Contents)),
            Viewer(PdfMessage::Zoom(Zoom::FitWidth)),
            go(0),
            ToggleInspector,
        ],
    );
    shots.pdf(report, [Viewer(PdfMessage::Zoom(Zoom::FitWidth))]);
    shots.rescale(report, 1.);
    shots.one(report, "inspector");
    shots.rescale(report, 1.25);
    shots.pdf(report, [ToggleInspector]);
    shots.pdf(report, [Viewer(PdfMessage::Zoom(Zoom::FitWidth)), go(0)]);

    shots.app.windows.get_mut(&report).unwrap().settings_open = true;
    shots.one(report, "settings");
    shots.app.settings_tab = settings_view::SettingsTab::General;
    let total = apochromatic::filetype::default_extensions().count();
    shots.tell(Message::DefaultAppStatus(Some(default_app::Status {
        set: total,
        total,
    })));
    shots.one(report, "default-app");
    shots.app.windows.get_mut(&report).unwrap().settings_open = false;

    shots.pdf(
        report,
        [ShowSidebar(Some(Sidebar::Thumbnails)), ToggleMarkupBar],
    );
    component::set_floating_bars(true);
    shots.tell(Message::Pointer(report, true));
    shots.pdf(report, [Viewer(PdfMessage::Zoom(Zoom::FitWidth)), go(0)]);
    shots.one(report, "floating-toolbar");
    component::set_floating_bars(false);
    shots.pdf(report, [ToggleMarkupBar]);
    shots.pdf(
        report,
        [
            Viewer(PdfMessage::SetMode(ViewMode::Continuous)),
            Viewer(PdfMessage::Zoom(Zoom::FitWidth)),
            go(6),
        ],
    );
    shots.pdf(report, [PageAction(pdf_window::PageAction::Export)]);
    shots.pdf(
        report,
        [
            Export(pdf_window::ExportMessage::Reduce(true)),
            Export(pdf_window::ExportMessage::Flatten(true)),
        ],
    );
    shots.one(report, "export");
    shots.pdf(
        report,
        [
            Export(pdf_window::ExportMessage::Cancel),
            go(2),
            Viewer(PdfMessage::SearchChanged("water".into())),
        ],
    );
    shots.pdf(report, [Viewer(PdfMessage::NextMatch)]);
    shots.one(report, "search");

    let share = shots.open(document("Report to share.pdf"));
    shots.resize(share, size);
    shots.pdf(
        share,
        [ToggleMarkupBar, ShowSidebar(Some(Sidebar::Thumbnails))],
    );
    shots.pdf(share, [Viewer(PdfMessage::Zoom(Zoom::FitWidth)), go(11)]);
    shots.one(share, "redaction");
    shots.pdf(share, [pdf_window::Message::ConfirmRedactions(true)]);
    shots.pdf(share, [pdf_window::Message::ApplyRedactions]);
    shots.one(share, "redaction-applied");

    let marked = shots.open(document("Marked application.pdf"));
    shots.resize(marked, size);
    shots.pdf(marked, [ToggleMarkupBar, ShowSidebar(Some(Sidebar::Notes))]);
    shots.pdf(marked, [Viewer(PdfMessage::Zoom(Zoom::FitWidth))]);
    let down = |dy| Viewer(PdfMessage::ScrollBy { dx: 0., dy });
    shots.pdf(marked, [down(330.)]);
    shots.one(marked, "markup");

    let form = shots.open(document("Garden plot application.pdf"));
    shots.resize(form, size);
    let stroke = |points: &[(f32, f32)]| pdf_window::Message::SignatureStroke(points.to_vec());
    // The initials J and E, as somebody might write them.
    let curve = |from: f32, to: f32, x: f32, y: f32, wide: f32, high: f32| -> Vec<(f32, f32)> {
        (0..=30)
            .map(|step| {
                let turn = (from + (to - from) * step as f32 / 30.) * std::f32::consts::PI;
                (x + wide * turn.cos(), y - high * turn.sin())
            })
            .collect()
    };
    let line = |from: (f32, f32), to: (f32, f32)| {
        (0..=12).map(move |step| {
            let part = step as f32 / 12.;
            (
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            )
        })
    };
    let bar: Vec<_> = line((148., 40.), (214., 34.)).collect();
    let mut j: Vec<_> = line((186., 36.), (182., 108.)).collect();
    j.extend(curve(0., -1.15, 156., 110., 26., 24.));
    let mut e = curve(0.2, 1.45, 266., 58., 26., 22.);
    e.extend(curve(0.6, 1.8, 264., 108., 34., 28.));
    shots.pdf(
        form,
        [
            ToggleMarkupBar,
            ShowSidebar(Some(Sidebar::Thumbnails)),
            pdf_window::Message::NewSignature,
            stroke(&bar),
            stroke(&j),
            stroke(&e),
            pdf_window::Message::SignatureDescription("Initials".into()),
            pdf_window::Message::SaveSignature,
        ],
    );
    shots.pdf(
        form,
        [
            pdf_window::Message::NewSignature,
            pdf_window::Message::SignatureTab(pdf_window::SignatureTab::Type),
            pdf_window::Message::SignatureText("Jordan Example".into()),
            pdf_window::Message::SignatureDescription("Full name".into()),
            pdf_window::Message::SaveSignature,
        ],
    );
    shots.pdf(form, [Viewer(PdfMessage::Zoom(Zoom::FitWidth))]);
    shots.pdf(form, [down(330.), Menu(Some(pdf_window::Menu::Signatures))]);
    shots.one(form, "signatures");

    let photo = shots.open(home.join("Pictures").join("moonrise.jpg"));
    shots.resize(photo, size);
    let image = |message| Message::Image(photo, message);
    shots.tell(image(image_window::Message::TogglePanel(
        image_window::Panel::AdjustColor,
    )));
    let adjust = apochromatic_image::edit::ColorAdjust {
        contrast: 0.18,
        saturation: 1.4,
        temperature: 0.3,
        ..Default::default()
    };
    shots.tell(image(image_window::Message::Edit(
        image_window::Edit::Color(adjust),
    )));
    shots.one(photo, "image-editing");
    let copy = home.join("Pictures").join("Hills.jpg");
    fs::copy(home.join("Pictures").join("moonrise.jpg"), &copy).unwrap();
    let photo = shots.open(copy);
    shots.resize(photo, size);
    let image = |message| Message::Image(photo, message);
    shots.tell(image(image_window::Message::ToggleMarkup));
    shots.look(photo, Cursor::Unavailable);
    // The photo becomes a page to mark up in the background, and what is
    // drawn before that is lost.
    shots.settle_for(Task::none(), 3000);
    shots.look(photo, Cursor::Unavailable);
    let draw =
        |shots: &mut Shots, message| shots.tell(image(image_window::Message::Markup(0, message)));
    let red = apochromatic_pdf::annotation::Rgb::from_rgb8(226, 50, 60);
    for (shape, from, to) in [
        (
            apochromatic::pdf::markup::Shape::Oval,
            (652., 97.),
            (768., 213.),
        ),
        (
            apochromatic::pdf::markup::Shape::Arrow,
            (506., 278.),
            (636., 204.),
        ),
    ] {
        for message in [
            Edit(EditMessage::SetTool(Tool::Shape(shape))),
            Edit(EditMessage::Style(StyleChange::Color(Some(red)))),
            Edit(EditMessage::Style(StyleChange::LineWidth(6.))),
            Viewer(PdfMessage::Press {
                x: from.0,
                y: from.1,
                clicks: 1,
            }),
            Viewer(PdfMessage::Drag { x: to.0, y: to.1 }),
            Viewer(PdfMessage::Release { x: to.0, y: to.1 }),
            Edit(EditMessage::Deselect),
        ] {
            draw(&mut shots, message);
        }
    }
    for message in [
        Edit(EditMessage::SetTool(Tool::TextBox)),
        Viewer(PdfMessage::Press {
            x: 270.,
            y: 330.,
            clicks: 1,
        }),
        Viewer(PdfMessage::Release { x: 270., y: 330. }),
        Edit(EditMessage::TextAction(
            iced::widget::text_editor::Action::Edit(iced::widget::text_editor::Edit::Paste(
                std::sync::Arc::new("Moonrise".into()),
            )),
        )),
        Edit(EditMessage::Style(StyleChange::TextColor(
            apochromatic_pdf::annotation::Rgb::WHITE,
        ))),
        Edit(EditMessage::Style(StyleChange::FontSize(96.))),
        Edit(EditMessage::CommitText),
        Edit(EditMessage::Deselect),
    ] {
        draw(&mut shots, message);
    }
    shots.look(photo, Cursor::Unavailable);
    shots.one(photo, "image-markup");

    let plan = shots.open(document("Spring planting plan.md"));
    shots.resize(plan, size);
    let note = |message| Message::Markdown(plan, message);
    // Across "three weekends in April".
    shots.drag(
        plan,
        iced::Point::new(646., 140.),
        iced::Point::new(810., 140.),
    );
    shots.look(plan, Cursor::Unavailable);
    shots.one(plan, "markdown-editing");
    shots.tell(note(markdown::Message::PressOutside));
    shots.tell(note(markdown::Message::ToggleSource));
    shots.look(plan, Cursor::Unavailable);
    shots.rescale(plan, 1.);
    shots.one(plan, "markdown-source");
    shots.rescale(plan, 1.25);

    shots.tell(Message::VimModeToggled(true));
    let timer = shots.open(document("watering.toml"));
    shots.resize(timer, size);
    // The zone from line 18 to line 23.
    for key in "18GV5j".chars() {
        shots.tell(Message::Markdown(
            timer,
            markdown::Message::Source(ui::source_editor::Message::Vim(
                ui::source_editor::vim::Key::Char(key),
            )),
        ));
    }
    shots.one(timer, "text-vim");

    for (tag, name) in [
        ("ja", "2026年度 年次報告.pdf"),
        ("ru", "Годовой отчёт 2026.pdf"),
        ("ar", "التقرير السنوي 2026.pdf"),
    ] {
        shots.tell(Message::LanguageSelected(tag.into()));
        let report = shots.open(document(name));
        shots.resize(report, size);
        shots.pdf(
            report,
            [
                ShowSidebar(Some(Sidebar::Contents)),
                Viewer(PdfMessage::Zoom(Zoom::FitWidth)),
            ],
        );
        shots.pdf(report, [go(3)]);
        shots.one(report, &format!("languages/{tag}"));
    }
}

/// The app without windows on the screen, and where its pictures go.
struct Shots {
    scale: f32,
    renderer: iced::Renderer,
    app: Apochromatic,
    tasks: Vec<BoxStream<'static, RuntimeAction<Message>>>,
    /// What widgets keep between frames, such as where they are scrolled to,
    /// and what the app asked of them since the last frame.
    states: HashMap<window::Id, Cache>,
    asked: Vec<Box<dyn Operation>>,
    out: PathBuf,
}

impl Shots {
    /// The app as at its first start, or nothing in the process that only
    /// runs `test` again.
    fn begin(test: &str) -> Option<Self> {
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
            let name = format!("app::preview_test::{test}");
            let result = child
                .env("APOCHROMATIC_PREVIEW_CHILD", "1")
                .args(["--ignored", "--exact", &name, "--nocapture"])
                .status()
                .unwrap();
            assert!(result.success());
            return None;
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
                apochromatic::pdf::signature::FONT_FILE,
                include_bytes!("../../assets/DMSerifDisplay-Regular.ttf"),
                include_bytes!("../../assets/fonts/PatrickHand-Regular.ttf"),
            ];
            for bytes in extra {
                fonts.load_font(std::borrow::Cow::Borrowed(bytes));
            }
        }
        let wanted = env::var("APOCHROMATIC_PREVIEW_RENDERER").unwrap_or("wgpu".into());
        let renderer = block_on(iced::Renderer::new(
            ui::font::TEXT,
            ui::font::DEFAULT_SIZE.into(),
            Some(&wanted),
        ))
        .expect("the renderer is unavailable");
        assert_eq!(renderer.name(), wanted);
        // Dropping the bootstrap tasks keeps window creation and OS probes inert.
        let (mut app, _) = Apochromatic::boot(Vec::new(), false, None);
        apochromatic::i18n::set_language(Some("en"));
        ui::motion::set_reduced(true);
        app.settings_tab = settings_view::SettingsTab::Appearance;
        Some(Self {
            scale: SCALE,
            renderer,
            app,
            tasks: Vec::new(),
            states: HashMap::new(),
            asked: Vec::new(),
            out,
        })
    }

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
            let asked = &mut self.asked;
            self.tasks.retain_mut(|stream| {
                loop {
                    match stream.poll_next_unpin(&mut context) {
                        Poll::Ready(Some(RuntimeAction::Output(message))) => {
                            messages.push(message);
                        }
                        Poll::Ready(Some(RuntimeAction::Widget(operation))) => {
                            asked.push(operation);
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
        let path = apochromatic_store::paths::canonical(&path);
        let id = self.app.window_showing(&path).unwrap();
        // Or pages would be drawn at half the pixels of the picture.
        self.tell(Message::ScaleFactor(id, self.scale));
        id
    }

    /// Makes a window's picture as large as before with `scale` pixels to the unit.
    fn rescale(&mut self, id: window::Id, scale: f32) {
        let size = self.app.windows[&id].size * (self.scale / scale);
        self.scale = scale;
        self.tell(Message::ScaleFactor(id, scale));
        self.resize(id, size);
    }

    fn resize(&mut self, id: window::Id, size: Size) {
        self.app.windows.get_mut(&id).unwrap().size = size;
        self.look(id, Cursor::Unavailable);
    }

    /// Lets the views report their sizes and ask for what they show.
    fn look(&mut self, id: window::Id, cursor: Cursor) {
        for _ in 0..6 {
            let (messages, _) = self.frame(id, cursor, |_, _| {});
            if messages.is_empty() && self.asked.is_empty() {
                break;
            }
            for message in messages {
                self.tell(message);
            }
        }
    }

    /// Tells a PDF window several things, and lets its views catch up.
    fn pdf(&mut self, id: window::Id, messages: impl IntoIterator<Item = pdf_window::Message>) {
        for message in messages {
            self.tell(Message::Pdf(id, message));
            self.look(id, Cursor::Unavailable);
        }
    }

    /// Pictures of a window in light and dark.
    fn both(&mut self, id: window::Id, name: &str, pointer: Option<iced::Point>) {
        let cursor = pointer.map_or(Cursor::Unavailable, Cursor::Available);
        for (appearance, suffix) in [(Appearance::Light, "light"), (Appearance::Dark, "dark")] {
            self.take(id, &format!("{name}-{suffix}"), appearance, cursor);
        }
    }

    /// A picture in light only.
    fn one(&mut self, id: window::Id, name: &str) {
        self.take(id, name, Appearance::Light, Cursor::Unavailable);
    }

    fn take(&mut self, id: window::Id, name: &str, appearance: Appearance, cursor: Cursor) {
        self.app.settings.appearance = appearance;
        self.app.refresh_theme();
        self.look(id, cursor);
        let file = self.out.join(format!("{name}.png"));
        self.capture(id, cursor, &file);
    }

    /// Drags the pointer across a window, as with a mouse.
    fn drag(&mut self, id: window::Id, from: iced::Point, to: iced::Point) {
        use iced::mouse::{Button, Event::*};
        self.look(id, Cursor::Available(from));
        for (event, at) in [
            (CursorMoved { position: from }, from),
            (ButtonPressed(Button::Left), from),
            (CursorMoved { position: to }, to),
            (ButtonReleased(Button::Left), to),
        ] {
            let mut messages = Vec::new();
            let mut interface = UserInterface::build(
                self.app.view(id),
                self.app.windows[&id].size,
                self.states.remove(&id).unwrap_or_default(),
                &mut self.renderer,
            );
            let _ = interface.update(
                &[Event::Mouse(event)],
                Cursor::Available(at),
                &mut self.renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            self.states.insert(id, interface.into_cache());
            for message in messages {
                self.tell(message);
            }
            self.look(id, Cursor::Available(at));
        }
    }

    /// Builds a window and has it draw one frame. Returns its messages, and
    /// when it wants the next frame, once the pointer has rested.
    fn frame(
        &mut self,
        id: window::Id,
        cursor: Cursor,
        draw: impl FnOnce(
            &mut UserInterface<'_, Message, iced::Theme, iced::Renderer>,
            &mut iced::Renderer,
        ),
    ) -> (Vec<Message>, window::RedrawRequest) {
        let renderer = &mut self.renderer;
        let mut interface = UserInterface::build(
            self.app.view(id),
            self.app.windows[&id].size,
            self.states.remove(&id).unwrap_or_default(),
            renderer,
        );
        for operation in self.asked.drain(..) {
            let mut next = Some(operation);
            while let Some(mut operation) = next.take() {
                interface.operate(renderer, operation.as_mut());
                if let Outcome::Chain(more) = operation.finish() {
                    next = Some(more);
                }
            }
        }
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
        self.states.insert(id, interface.into_cache());
        (messages, next)
    }

    fn capture(&mut self, id: window::Id, cursor: Cursor, file: &Path) {
        let (size, scale) = (self.app.windows[&id].size, self.scale);
        let pixels = Size::new(
            (size.width * scale).round() as u32,
            (size.height * scale).round() as u32,
        );
        let theme = self.app.theme.clone();
        let scheme = ui::Scheme::of(&theme);
        // Pictures reach the graphics card on another thread, once drawn, and
        // some take their room in the layout only then.
        let mut bytes = Vec::new();
        let mut next = window::RedrawRequest::Wait;
        for _ in 0..4 {
            (_, next) = self.frame(id, cursor, |interface, renderer| {
                interface.draw(
                    renderer,
                    &theme,
                    &iced::advanced::renderer::Style {
                        text_color: scheme.on_surface,
                    },
                    cursor,
                );
                bytes = renderer.screenshot(pixels, scale, scheme.surface);
            });
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        image::save_buffer(
            file,
            &bytes,
            pixels.width,
            pixels.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
        assert_ne!(
            next,
            window::RedrawRequest::NextFrame,
            "{} keeps drawing while nothing happens",
            file.display()
        );
    }
}
