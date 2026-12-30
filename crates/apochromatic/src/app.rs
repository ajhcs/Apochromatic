//! The iced application: one window per document, plus start and settings
//! windows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use apochromatic::default_app;
use apochromatic::dnd::DragEvent;
use apochromatic::filetype::{self, FileKind};
use apochromatic::image::window::{self as image_window, ImageWindow, Source};
use apochromatic::markdown::{self, MarkdownWindow};
use apochromatic::pdf::window::{self as pdf_window, Effect, PdfWindow};
use apochromatic::sheet::{self, SheetWindow};
use apochromatic::shortcuts::{self, Action};
use apochromatic::ui::{Icon, component, style};
use apochromatic::{dialog, omarchy, portal, ui};
use apochromatic_store::settings::{self, Appearance, SYSTEM_LANGUAGE, Settings};
use iced::keyboard::{self, Key, Modifiers};
use iced::widget::{container, space, stack, text};
use iced::window::{self, settings::PlatformSpecific};
use iced::{Color, Element, Event, Fill, Size, Subscription, Task, Theme, event};
use raw_window_handle::RawWindowHandle;

use crate::External;

#[cfg(test)]
mod bar_contrast_test;
mod first_save;
#[cfg(test)]
mod icon_sheet_test;
#[cfg(test)]
mod preview_test;
mod settings_view;
mod welcome;

/// The app id desktops match windows and launchers by: the name
/// of the desktop entry. Inside the Flatpak it is the Flatpak's own, which
/// takes three parts and names the desktop entry the Flatpak exports.
#[cfg(target_os = "linux")]
fn app_id() -> String {
    match std::env::var("FLATPAK_ID") {
        Ok(id) if !id.is_empty() => id,
        _ if apochromatic_store::paths::PRODUCTION => "io.github.ajhcs.Apochromatic".to_owned(),
        _ => "io.github.ajhcs.Apochromatic.Devel".to_owned(),
    }
}

/// How long a notice shows before it goes away by itself.
const NOTICE_TIME: std::time::Duration = std::time::Duration::from_secs(10);

/// The notices on screen, each time one appears with a number of its own.
#[derive(Default)]
struct NoticesSeen {
    windows: BTreeMap<window::Id, Vec<(String, u64)>>,
    last: u64,
}

impl NoticesSeen {
    /// Takes in what shows `now` and returns what was not there before.
    fn update(&mut self, now: BTreeMap<window::Id, Vec<String>>) -> Vec<(window::Id, String, u64)> {
        let before = std::mem::take(&mut self.windows);
        let mut new = Vec::new();
        for (id, notices) in now {
            let seen = before.get(&id).map_or(&[][..], Vec::as_slice);
            let mut numbered = Vec::new();
            for notice in notices {
                let number = match seen.iter().find(|(text, _)| *text == notice) {
                    Some((_, number)) => *number,
                    None => {
                        self.last += 1;
                        new.push((id, notice.clone(), self.last));
                        self.last
                    }
                };
                numbered.push((notice, number));
            }
            self.windows.insert(id, numbered);
        }
        new
    }

    fn shows(&self, id: window::Id, notice: &str, number: u64) -> bool {
        let shown = self.windows.get(&id);
        shown.is_some_and(|all| all.iter().any(|(text, n)| text == notice && *n == number))
    }
}

pub struct Apochromatic {
    /// The window that started the drag under way, told how it ends.
    drag_origin: Option<window::Id>,
    /// Whether Ctrl (Control on macOS) is held, which puts drops in the
    /// window's sidebar: among a document's pages, or with an image
    /// window's images.
    control: bool,
    windows: BTreeMap<window::Id, Window>,
    settings: Settings,
    settings_path: Option<PathBuf>,
    first_save: first_save::FirstSave,
    settings_error: Option<String>,
    omarchy_dir: Option<PathBuf>,
    omarchy: Option<omarchy::Palette>,
    /// The desktop's, Windows' or macOS's accent color, when it has one.
    system_accent: Option<Color>,
    system_mode: iced::theme::Mode,
    theme: Theme,
    /// Documents still being written after their windows closed.
    pending_saves: usize,
    /// The app ends once those are written, windows open or not.
    quitting: bool,
    /// Whether a document was open, which leaves memory behind.
    #[cfg(windows)]
    used: bool,
    /// Whether the system allows animations (its reduced motion setting).
    system_animations: bool,
    /// Whether the keyboard layout in use types right to left, if the
    /// system says.
    keyboard_rtl: Option<bool>,
    /// The window that last had the focus, which menu bar items act on.
    focused: Option<window::Id>,
    /// The Settings tab shown, kept for the next time Settings opens.
    settings_tab: settings_view::SettingsTab,
    /// The fixed width fonts installed, listed as Settings opens.
    editor_fonts: Vec<String>,
    /// The fonts installed that draw text, listed as Settings opens.
    document_fonts: Vec<String>,
    /// The notices each window showed after the last update, so new ones
    /// get their timer.
    notices_seen: NoticesSeen,
    /// Storage paths as typed in the settings dialog, before applying.
    storage_drafts: [String; 3],
    /// Why a typed or chosen path was refused, per storage row.
    storage_errors: [Option<String>; 3],
    /// How the last attempt to make Apochromatic the system's default app went.
    /// Not a setting: only the system's own setting changes.
    default_app: Option<Result<default_app::Outcome, default_app::Failure>>,
    /// How many of the file types Apochromatic opens now, as last read.
    default_app_status: Option<default_app::Status>,
}

/// The files and folders Apochromatic keeps, whose places the settings choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Storage {
    Signatures,
    Versions,
    Bookmarks,
}

impl Storage {
    const ALL: [Storage; 3] = [Storage::Signatures, Storage::Versions, Storage::Bookmarks];

    fn index(self) -> usize {
        self as usize
    }

    fn label(self) -> String {
        match self {
            Storage::Signatures => apochromatic::fl!("settings-storage-signatures"),
            Storage::Versions => apochromatic::fl!("settings-storage-versions"),
            Storage::Bookmarks => apochromatic::fl!("settings-storage-bookmarks"),
        }
    }

    /// The title of the dialog that chooses where to keep it.
    fn choose_title(self) -> String {
        match self {
            Storage::Signatures => apochromatic::fl!("dialog-choose-signatures"),
            Storage::Versions => apochromatic::fl!("dialog-choose-versions"),
            Storage::Bookmarks => apochromatic::fl!("dialog-choose-bookmarks"),
        }
    }

    fn path(self, settings: &Settings) -> &std::path::Path {
        match self {
            Storage::Signatures => &settings.signatures,
            Storage::Versions => &settings.versions,
            Storage::Bookmarks => &settings.bookmarks,
        }
    }
}

/// Whether Apochromatic can keep `storage` at `path`: a full path to an existing
/// folder it can write in (for bookmarks, a file in one).
fn check_storage(storage: Storage, path: &std::path::Path) -> Result<(), String> {
    let shown = shown_path(path);
    if !path.is_absolute() {
        return Err(apochromatic::fl!("settings-full-path"));
    }
    let folder = match storage {
        Storage::Bookmarks => {
            if path.is_dir() {
                return Err(apochromatic::fl!("settings-path-is-folder", path = shown));
            }
            path.parent().unwrap_or(path)
        }
        _ => path,
    };
    if !folder.exists() {
        return Err(apochromatic::fl!(
            "settings-folder-missing",
            path = shown_path(folder)
        ));
    }
    if !folder.is_dir() {
        return Err(apochromatic::fl!(
            "settings-path-is-file",
            path = shown_path(folder)
        ));
    }
    // Writing a file is the only sure test of permission.
    let probe = folder.join(format!(".apochromatic-write-test-{}", std::process::id()));
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(error) => Err(apochromatic::fl!(
            "settings-cannot-write",
            path = shown_path(folder),
            error = error.to_string()
        )),
    }
}

/// The app icon for window systems that take it from the window (X11);
/// Wayland compositors use the desktop entry's.
fn window_icon() -> Option<window::Icon> {
    let png =
        include_bytes!("../../../data/icons/hicolor/64x64/apps/io.github.ajhcs.Apochromatic.png");
    let image = image::load_from_memory(png).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    window::icon::from_rgba(image.into_raw(), width, height).ok()
}

/// A path as the settings dialog shows it, with `~` for the home folder.
fn shown_path(path: &std::path::Path) -> String {
    apochromatic_store::paths::abbreviate_home(path)
        .to_string_lossy()
        .into_owned()
}

struct Window {
    content: Content,
    fullscreen: bool,
    notice: Option<String>,
    /// The `wl_surface`, window or content view pointer, used to match
    /// drag events to windows.
    surface: Option<usize>,
    drag_hover: bool,
    /// The settings dialog, shown over this window.
    settings_open: bool,
    /// The window's size, for telling when the pointer leaves it.
    size: Size,
    /// The height of the system title bar over the window's content, which
    /// Apochromatic leaves room for in its chrome color: on macOS, where the bar is
    /// transparent; zero elsewhere and in full screen.
    title_bar: f32,
}

impl Window {
    fn is_document(&self) -> bool {
        matches!(self.content, Content::Document(_))
    }

    /// Notes whether the window is full screen, for its toolbar's button.
    fn show_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen = fullscreen;
        if let Content::Document(document) = &mut self.content {
            if let Some(pdf) = document.pdf.as_mut() {
                pdf.set_fullscreen(fullscreen);
            }
            if let Some(images) = document.images.as_mut() {
                images.set_fullscreen(fullscreen);
            }
            if let Some(markdown) = document.markdown.as_mut() {
                markdown.set_fullscreen(fullscreen);
            }
            if let Some(sheet) = document.sheet.as_mut() {
                sheet.set_fullscreen(fullscreen);
            }
        }
    }
}

enum Content {
    Start,
    Document(Document),
}

/// How long a new window waits before it takes drops.
#[cfg(windows)]
const DROPS_AFTER: std::time::Duration = std::time::Duration::from_millis(300);

impl Content {
    /// Whether the window scrolls or zooms something. The start window and
    /// one that says a file cannot be opened do not.
    fn can_use_gpu(&self) -> bool {
        match self {
            Content::Start => false,
            Content::Document(document) => {
                document.pdf.is_some()
                    || document.images.is_some()
                    || document.markdown.is_some()
                    || document.sheet.is_some()
            }
        }
    }
}

struct Document {
    path: PathBuf,
    kind: Result<Option<FileKind>, String>,
    pdf: Option<Box<PdfWindow>>,
    images: Option<Box<ImageWindow>>,
    markdown: Option<Box<MarkdownWindow>>,
    sheet: Option<Box<SheetWindow>>,
}

#[derive(Debug, Clone)]
pub enum Message {
    External(External),
    WindowOpened(window::Id),
    SurfaceKnown(window::Id, Option<usize>),
    /// Time for a new window to take what is dropped on it.
    #[cfg(windows)]
    TakeDrops(window::Id),
    /// The user double-clicked Apochromatic's strip under a transparent title bar.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    TitleBarDoubleClicked(window::Id),
    WindowClosed(window::Id),
    /// The window manager or a shortcut asked to close a window.
    CloseRequested(window::Id),
    Resized(window::Id, Size),
    /// Whether a window is full screen, asked after it resizes: the window
    /// manager can change it with its own keys.
    ModeKnown(window::Id, window::Mode),
    /// The size of the monitor a new window opened on, if known. Only
    /// asked for off Linux.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    MonitorSize(window::Id, Option<Size>),
    /// The pointer moved, reported while a drag may leave its window.
    PointerMoved(window::Id, iced::Point),
    /// A file dropped through the windowing system rather than Apochromatic's own
    /// drag and drop: on Windows and X11.
    FileDropped(window::Id, PathBuf),
    /// A notice has shown for NOTICE_TIME, the one with this number.
    NoticeExpired(window::Id, String, u64),
    /// A drop was read: where it landed, what it brought, and whether Ctrl
    /// sent it to the sidebar.
    DropDecoded(
        window::Id,
        f32,
        f32,
        apochromatic::drag::Action,
        apochromatic::drag::Dropped,
        bool,
    ),
    ScaleFactor(window::Id, f32),
    Frame(std::time::Instant),
    Pdf(window::Id, pdf_window::Message),
    Image(window::Id, image_window::Message),
    Markdown(window::Id, markdown::Message),
    Sheet(window::Id, sheet::Message),
    SystemTheme(iced::theme::Mode),
    Key(window::Id, Key, Modifiers),
    /// Escape was taken by a widget, such as a search field letting go.
    EscapeTaken(window::Id),
    Modifiers(window::Id, Modifiers),
    MouseReleased(window::Id),
    /// The pointer entered (`true`) or left a window.
    Pointer(window::Id, bool),
    CloseSettings(window::Id),
    CornerRadius(f32),
    AnimationsToggled(bool),
    SliderReleased,
    StorageDraft(Storage, String),
    StorageApply(Storage),
    MakeDefaultApp,
    DefaultAppDone(Result<default_app::Outcome, default_app::Failure>),
    DefaultAppStatus(Option<default_app::Status>),
    StorageChoose(Storage),
    StorageChosen(Storage, Result<Option<PathBuf>, String>),
    AutoHideToolbarToggled(bool),
    Perform(window::Id, Action),
    Practice(window::Id),
    DialogFinished(window::Id, Result<Vec<PathBuf>, String>),
    AppearanceSelected(Appearance),
    /// A language tag, or `system`.
    LanguageSelected(String),
    /// The input language's tag, or `system`.
    InputLanguageSelected(String),
    /// The raw text font's family, or empty for the system's.
    EditorFontSelected(String),
    /// The Markdown font's family, or empty for Apochromatic's own.
    DocumentFontSelected(String),
    VimModeToggled(bool),
    /// The files taken last have had time to open.
    #[cfg(windows)]
    GiveWay,
    /// Only Windows has the switch.
    KeepInTrayToggled(bool),
    OpenReleases,
    /// The keyboard layout changed direction.
    KeyboardDirection(Option<bool>),
    SystemAccentToggled(bool),
    SettingsTab(settings_view::SettingsTab),
    /// A task finished with nothing to do.
    Nothing,
    /// A color picked for the scheme, as "#RRGGBB".
    AccentPicked(String),
    DismissNotice(window::Id),
    AnimationsEnabled(Option<bool>),
    SystemAccent(Option<(u8, u8, u8)>),
    FinalSaveDone,
    /// Window `id` got the keyboard focus.
    WindowFocused(window::Id),
    /// Files chosen in an Open dialog shown with no window open.
    #[cfg(target_os = "macos")]
    OpenChosen(Result<Vec<PathBuf>, String>),
}

impl Apochromatic {
    /// Opens the files, or the start window without any; `in_tray` opens
    /// neither.
    pub fn boot(
        paths: Vec<PathBuf>,
        in_tray: bool,
        omarchy_dir: Option<PathBuf>,
    ) -> (Self, Task<Message>) {
        apochromatic::startup::mark("event loop made");
        let settings_path = settings::default_path();
        let legacy = settings::legacy_path();
        let loaded = settings_path
            .as_deref()
            .map(|path| first_save::FirstSave::load(path, legacy.as_deref()));
        let (settings, first_save, settings_error) = match loaded {
            Some(Ok((settings, first))) => (settings, first, None),
            Some(Err(error)) => (
                Settings::default(),
                Default::default(),
                Some(apochromatic::i18n::Describe::describe(&error)),
            ),
            None => (Settings::default(), Default::default(), None),
        };
        // Shortcuts the settings change, before the menu bar shows them.
        let key_problems = shortcuts::configure(&settings.keys);
        for problem in &key_problems {
            eprintln!("Apochromatic: {problem}");
        }
        let settings_error =
            settings_error.or_else(|| (!key_problems.is_empty()).then(|| key_problems.join("\n")));
        // Signatures, versions and bookmarks live where the settings say.
        apochromatic_store::paths::set_locations(settings.locations());
        apochromatic::i18n::set_language(settings.chosen_language());
        apochromatic::startup::load_fonts_of_language();
        let mut prev = Self {
            drag_origin: None,
            control: false,
            windows: BTreeMap::new(),
            settings,
            settings_path,
            first_save,
            settings_error,
            omarchy_dir,
            system_accent: None,
            omarchy: None,
            system_mode: iced::theme::Mode::None,
            theme: Theme::Light,
            pending_saves: 0,
            quitting: false,
            #[cfg(windows)]
            used: false,
            storage_drafts: Default::default(),
            storage_errors: Default::default(),
            default_app: None,
            default_app_status: None,
            system_animations: true,
            keyboard_rtl: None,
            focused: None,
            settings_tab: settings_view::SettingsTab::default(),
            editor_fonts: Vec::new(),
            document_fonts: Vec::new(),
            notices_seen: NoticesSeen::default(),
        };
        ui::component::set_floating_bars(prev.settings.auto_hide_toolbar);
        ui::shape::set_surface(prev.settings.corner_radius);
        prev.apply_motion();
        prev.apply_input_direction();
        #[cfg(target_os = "macos")]
        apochromatic::menu_macos::install();
        #[cfg(windows)]
        apochromatic::tray::install();
        prev.reload_omarchy();
        apochromatic::startup::mark("settings read");
        let task = if in_tray {
            prev.settle()
        } else {
            prev.open_paths(paths)
        };
        apochromatic::startup::mark("windows asked for");
        let motion = Task::perform(portal::animations_enabled(), Message::AnimationsEnabled);
        (
            prev,
            Task::batch([
                task,
                #[cfg(not(target_os = "linux"))]
                iced::system::theme().map(Message::SystemTheme),
                motion,
                read_system_accent(),
            ]),
        )
    }

    fn reload_omarchy(&mut self) {
        self.omarchy = self.omarchy_dir.as_deref().and_then(omarchy::load);
        self.refresh_theme();
    }

    /// Rebuilds the M3 scheme after a setting, the system mode or the
    /// Omarchy theme changed.
    fn refresh_theme(&mut self) {
        let (seed, dark) = theme_choice(
            &self.settings,
            self.omarchy.as_ref(),
            self.system_accent,
            self.system_mode == iced::theme::Mode::Dark,
        );
        let name = match (&self.omarchy, self.settings.system_accent) {
            (Some(palette), true) => format!("Apochromatic ({})", palette.name),
            _ => "Apochromatic".to_owned(),
        };
        self.theme = ui::scheme::theme(name, seed, dark);
    }

    /// Opens a window per path; an empty list opens a start window.
    fn open_paths(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        if paths.is_empty() {
            return self.open_window(Content::Start);
        }
        let start_windows: Vec<window::Id> = self
            .windows
            .iter()
            .filter(|(_, window)| matches!(window.content, Content::Start))
            .map(|(id, _)| *id)
            .collect();
        let mut tasks = Vec::new();
        let mut images = Vec::new();
        for path in paths {
            // A save that was cut off may have left it under another name.
            #[cfg(any(windows, target_os = "linux"))]
            if matches!(path.try_exists(), Ok(false)) {
                apochromatic_store::journal::recover(Some(&path));
            }
            let path = apochromatic_store::paths::canonical(&path);
            if let Some(id) = self.window_showing(&path) {
                tasks.push(bring_forward(id));
                continue;
            }
            match filetype::detect_path(&path) {
                Ok(Some(FileKind::Image(format))) => images.push((path, Source::Raster(format))),
                Ok(Some(FileKind::Svg)) => images.push((path, Source::Svg)),
                Ok(Some(FileKind::Mermaid)) => images.push((path, Source::Mermaid)),
                Ok(Some(FileKind::Comic)) => {
                    tasks.push(self.open_images(vec![(path, Source::Comic)]))
                }
                _ => tasks.push(self.open_document(path)),
            }
        }
        // Images opened together share one window, as in Preview.
        if !images.is_empty() {
            tasks.push(self.open_images(images));
        }
        tasks.extend(start_windows.into_iter().map(window::close));
        Task::batch(tasks)
    }

    fn open_images(&mut self, files: Vec<(PathBuf, Source)>) -> Task<Message> {
        let path = files[0].0.clone();
        let (images, loading) = ImageWindow::open(files);
        let (id, opened) = self.open_window_with_id(Content::Document(Document {
            path,
            kind: Ok(None),
            pdf: None,
            images: Some(Box::new(images)),
            markdown: None,
            sheet: None,
        }));
        Task::batch([
            opened,
            loading.map(move |message| Message::Image(id, message)),
        ])
    }

    fn sheet_mut(&mut self, id: window::Id) -> Option<&mut SheetWindow> {
        match &mut self.windows.get_mut(&id)?.content {
            Content::Document(document) => document.sheet.as_deref_mut(),
            _ => None,
        }
    }

    fn markdown_mut(&mut self, id: window::Id) -> Option<&mut MarkdownWindow> {
        match &mut self.windows.get_mut(&id)?.content {
            Content::Document(document) => document.markdown.as_deref_mut(),
            _ => None,
        }
    }

    fn images_mut(&mut self, id: window::Id) -> Option<&mut ImageWindow> {
        match &mut self.windows.get_mut(&id)?.content {
            Content::Document(document) => document.images.as_deref_mut(),
            _ => None,
        }
    }

    fn with_images(
        &mut self,
        id: window::Id,
        run: impl FnOnce(&mut ImageWindow) -> Task<image_window::Message>,
    ) -> Task<Message> {
        match self.images_mut(id) {
            Some(images) => {
                let task = run(images).map(move |message| Message::Image(id, message));
                let started = images.take_drag_started();
                let closing = images.take_closing();
                if started {
                    self.drag_origin = Some(id);
                }
                if closing {
                    Task::batch([task, window::close(id)])
                } else {
                    task
                }
            }
            None => Task::none(),
        }
    }

    fn open_document(&mut self, path: PathBuf) -> Task<Message> {
        let path = apochromatic_store::paths::canonical(&path);
        if let Some(id) = self.window_showing(&path) {
            return window::gain_focus(id);
        }
        let kind = filetype::detect_path(&path).map_err(|error| error.to_string());
        if matches!(kind, Ok(Some(FileKind::Pdf | FileKind::Pages(_)))) {
            let (mut pdf, opening) = PdfWindow::open(path.clone());
            if matches!(kind, Ok(Some(FileKind::Pages(filetype::Pages::Html)))) {
                pdf.offer_source();
            }
            let (id, opened) = self.open_window_with_id(Content::Document(Document {
                path,
                kind,
                pdf: Some(Box::new(pdf)),
                images: None,
                markdown: None,
                sheet: None,
            }));
            return Task::batch([
                opened,
                opening.map(move |message| Message::Pdf(id, message)),
            ]);
        }
        if let Ok(Some(FileKind::Sheet(sheets))) = kind {
            let (sheet, opening) = SheetWindow::open(path.clone(), sheets);
            let (id, opened) = self.open_window_with_id(Content::Document(Document {
                path,
                kind,
                pdf: None,
                images: None,
                markdown: None,
                sheet: Some(Box::new(sheet)),
            }));
            return Task::batch([
                opened,
                opening.map(move |message| Message::Sheet(id, message)),
            ]);
        }
        let text = match kind {
            Ok(Some(FileKind::Markdown)) => Some(markdown::Kind::Markdown),
            Ok(Some(FileKind::Rst)) => Some(markdown::Kind::Rst),
            Ok(Some(FileKind::Asciidoc)) => Some(markdown::Kind::Asciidoc),
            Ok(Some(FileKind::Tex)) => Some(markdown::Kind::Tex),
            Ok(Some(FileKind::Text)) => Some(markdown::Kind::Text),
            _ => None,
        };
        if let Some(text) = text {
            let (document, loading) = MarkdownWindow::open(path.clone(), text, self.editing());
            let (id, opened) = self.open_window_with_id(Content::Document(Document {
                path,
                kind,
                pdf: None,
                images: None,
                markdown: Some(Box::new(document)),
                sheet: None,
            }));
            return Task::batch([
                opened,
                loading.map(move |message| Message::Markdown(id, message)),
            ]);
        }
        self.open_window(Content::Document(Document {
            path,
            kind,
            pdf: None,
            images: None,
            markdown: None,
            sheet: None,
        }))
    }

    /// Replaces a grid with the text editor on the same file, in its window.
    fn show_as_text(&mut self, id: window::Id, path: PathBuf) -> Task<Message> {
        let editing = self.editing();
        let (document, loading) = MarkdownWindow::open(path.clone(), markdown::Kind::Text, editing);
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        window.content = Content::Document(Document {
            path,
            kind: Ok(Some(FileKind::Text)),
            pdf: None,
            images: None,
            markdown: Some(Box::new(document)),
            sheet: None,
        });
        let fullscreen = window.fullscreen;
        window.show_fullscreen(fullscreen);
        loading.map(move |message| Message::Markdown(id, message))
    }

    /// Turns a window between the pages of a web page and their source.
    /// `none_shown` says that the page has nothing to show.
    fn show_source(&mut self, id: window::Id, source: bool, none_shown: bool) -> Task<Message> {
        let editing = self.editing();
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        let Content::Document(document) = &mut window.content else {
            return Task::none();
        };
        let path = document.path.clone();
        let opening = if source {
            let (mut text, loading) = MarkdownWindow::open(path, markdown::Kind::Text, editing);
            text.offer_pages(none_shown);
            document.pdf = None;
            document.markdown = Some(Box::new(text));
            loading.map(move |message| Message::Markdown(id, message))
        } else {
            let (mut pdf, opening) = PdfWindow::open(path);
            pdf.offer_source();
            document.markdown = None;
            document.pdf = Some(Box::new(pdf));
            opening.map(move |message| Message::Pdf(id, message))
        };
        let fullscreen = window.fullscreen;
        window.show_fullscreen(fullscreen);
        Task::batch([
            opening,
            window::scale_factor(id).map(move |scale| Message::ScaleFactor(id, scale)),
        ])
    }

    fn pdf_mut(&mut self, id: window::Id) -> Option<&mut PdfWindow> {
        match &mut self.windows.get_mut(&id)?.content {
            Content::Document(document) => document.pdf.as_deref_mut(),
            _ => None,
        }
    }

    /// Runs a PDF window update and applies the window changes it asks for.
    fn with_pdf(
        &mut self,
        id: window::Id,
        run: impl FnOnce(&mut PdfWindow) -> Task<pdf_window::Message>,
    ) -> Task<Message> {
        let Some(pdf) = self.pdf_mut(id) else {
            return Task::none();
        };
        let task = run(pdf).map(move |message| Message::Pdf(id, message));
        let closing = pdf.resume_close();
        let started = pdf.take_drag_started();
        let effects = pdf.take_effects();
        if started {
            self.drag_origin = Some(id);
        }
        let effect_tasks: Vec<Task<Message>> = effects
            .into_iter()
            .map(|effect| match effect {
                Effect::EnterFullscreen => self.set_fullscreen(id, Some(true)),
                Effect::LeaveFullscreen => self.set_fullscreen(id, Some(false)),
                Effect::Quit => quit(),
                Effect::Open(paths) => self.open_paths_if_any(paths),
                Effect::ToSidebar(_) => Task::none(),
                Effect::PagesMoved(source, pages) => self
                    .pdf_mut(source)
                    .map(|pdf| {
                        pdf.remove_moved_pages(pages)
                            .map(move |msg| Message::Pdf(source, msg))
                    })
                    .unwrap_or_else(Task::none),
                Effect::ShowSource => self.show_source(id, true, false),
                Effect::NoPages => self.show_source(id, true, true),
            })
            .collect();
        let finish = match closing {
            Some(true) => self.ask_to_quit(),
            Some(false) => self.update(Message::CloseRequested(id)),
            None => Task::none(),
        };
        Task::batch([task, finish].into_iter().chain(effect_tasks))
    }

    fn window_showing(&self, path: &Path) -> Option<window::Id> {
        self.windows
            .iter()
            .find_map(|(id, window)| match &window.content {
                Content::Document(document)
                    if document.path == path
                        || document
                            .images
                            .as_ref()
                            .is_some_and(|images| images.paths().any(|shown| shown == path)) =>
                {
                    Some(*id)
                }
                _ => None,
            })
    }

    fn open_window(&mut self, content: Content) -> Task<Message> {
        self.open_window_with_id(content).1
    }

    fn open_window_with_id(&mut self, content: Content) -> (window::Id, Task<Message>) {
        let size = match content {
            Content::Start => Size::new(1024.0, 592.0),
            Content::Document(_) => Size::new(1060.0, 760.0),
        };
        if matches!(content, Content::Document(_)) {
            apochromatic::rest::end();
        }
        let (id, opened) = window::open(window::Settings {
            size,
            min_size: matches!(content, Content::Start).then_some(Size::new(420., 410.)),
            platform_specific: platform_settings(),
            // Windows with markup that would be lost ask first.
            exit_on_close_request: false,
            icon: window_icon(),
            ..window::Settings::default()
        });
        self.windows.insert(
            id,
            Window {
                content,
                fullscreen: false,
                notice: None,
                surface: None,
                drag_hover: false,
                settings_open: false,
                size,
                title_bar: 0.0,
            },
        );
        // Out of the notification area, where no window of the app had the
        // focus to pass on.
        #[cfg(windows)]
        if apochromatic::tray::show(false) {
            let opened = opened
                .then(|id| Task::batch([Task::done(Message::WindowOpened(id)), bring_forward(id)]));
            return (id, opened);
        }
        (id, opened.map(Message::WindowOpened))
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if matches!(message, Message::WindowOpened(_)) {
            apochromatic::startup::mark("window opened");
        }
        let task = self.update_inner(message);
        Task::batch([task, self.time_notices()])
    }

    /// Ends the app, unless a window has markup that would be lost: that one
    /// asks first.
    fn ask_to_quit(&mut self) -> Task<Message> {
        let ids: Vec<window::Id> = self.windows.keys().copied().collect();
        for &id in &ids {
            if let Some(task) = self.pdf_mut(id).and_then(|pdf| pdf.before_close(true)) {
                return Task::batch([
                    window::gain_focus(id),
                    task.map(move |message| Message::Pdf(id, message)),
                ]);
            }
        }
        let asking: Vec<window::Id> = ids
            .into_iter()
            .filter(|id| {
                self.images_mut(*id)
                    .is_some_and(|images| !images.request_close())
            })
            .collect();
        match asking.first() {
            Some(first) => window::gain_focus(*first),
            None => self.quit_now(),
        }
    }

    /// Writes the edits not saved yet and lets Apochromatic go.
    fn quit_now(&mut self) -> Task<Message> {
        let mut saves = Vec::new();
        for window in self.windows.values_mut() {
            let Content::Document(document) = &mut window.content else {
                continue;
            };
            if let Some(text) = &mut document.markdown {
                text.flush_now();
            }
            if let Some(save) = document.pdf.as_mut().and_then(|pdf| pdf.flush()) {
                saves.push(save.map(|_| Message::FinalSaveDone));
            }
        }
        self.pending_saves += saves.len();
        self.quitting = true;
        saves.push(self.settle());
        Task::batch(saves)
    }

    /// Every window's notices, as they show now.
    fn notices(&self) -> BTreeMap<window::Id, Vec<String>> {
        self.windows
            .iter()
            .map(|(id, window)| {
                let mut notices: Vec<String> = window.notice.iter().cloned().collect();
                if let Content::Document(document) = &window.content {
                    notices.extend(
                        document
                            .pdf
                            .as_ref()
                            .and_then(|pdf| pdf.notice())
                            .map(str::to_owned),
                    );
                    notices.extend(
                        document
                            .sheet
                            .as_ref()
                            .and_then(|sheet| sheet.notice())
                            .map(str::to_owned),
                    );
                    notices.extend(
                        document
                            .markdown
                            .as_ref()
                            .and_then(|markdown| markdown.notice())
                            .map(str::to_owned),
                    );
                    if let Some(images) = &document.images {
                        notices.extend(images.notices().into_iter().map(str::to_owned));
                    }
                }
                (*id, notices)
            })
            .collect()
    }

    /// Notices that have just appeared go away after NOTICE_TIME, unless
    /// they have been replaced or dismissed by then.
    fn time_notices(&mut self) -> Task<Message> {
        let new = self.notices_seen.update(self.notices());
        Task::batch(new.into_iter().map(|(id, notice, number)| {
            Task::perform(
                apochromatic::image::editor::spawn(|| std::thread::sleep(NOTICE_TIME)),
                move |_| Message::NoticeExpired(id, notice.clone(), number),
            )
        }))
    }

    /// Clears `notice` from window `id`, wherever it still shows.
    fn expire_notice(&mut self, id: window::Id, notice: &str) {
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        if window.notice.as_deref() == Some(notice) {
            window.notice = None;
        }
        if let Content::Document(document) = &mut window.content {
            if let Some(pdf) = document.pdf.as_mut() {
                pdf.dismiss_notice(notice);
            }
            if let Some(markdown) = document.markdown.as_mut() {
                markdown.dismiss_notice(notice);
            }
            if let Some(sheet) = document.sheet.as_mut() {
                sheet.dismiss_notice(notice);
            }
            if let Some(images) = document.images.as_mut() {
                images.dismiss_notice(notice);
            }
        }
    }

    fn update_inner(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::NoticeExpired(id, notice, number) => {
                // The same words may be there again, for something later.
                if self.notices_seen.shows(id, &notice, number) {
                    self.expire_notice(id, &notice);
                }
                Task::none()
            }
            Message::External(External::OpenPaths(paths)) => self.open_paths(paths),
            #[cfg(target_os = "macos")]
            Message::External(External::Menu(action)) => {
                let target = self
                    .focused
                    .filter(|id| self.windows.contains_key(id))
                    .or_else(|| self.windows.keys().next().copied());
                match (target, action) {
                    (Some(id), action) => self.shortcut(id, action),
                    (None, Action::Quit) => quit(),
                    (None, Action::Open) => {
                        Task::perform(dialog::open_files(), Message::OpenChosen)
                    }
                    (None, _) => Task::none(),
                }
            }
            Message::WindowFocused(id) => {
                self.focused = Some(id);
                // Back from the system's own dialogs or settings, where the
                // default app may have changed.
                if self
                    .windows
                    .get(&id)
                    .is_some_and(|window| window.settings_open)
                {
                    refresh_default_app_status()
                } else {
                    Task::none()
                }
            }
            #[cfg(target_os = "macos")]
            Message::OpenChosen(result) => match result {
                Ok(paths) => self.open_paths_if_any(paths),
                Err(_) => Task::none(),
            },
            Message::External(External::OmarchyThemeChanged) => {
                self.reload_omarchy();
                Task::none()
            }
            Message::External(External::Drag(event)) => self.handle_drag(event),
            #[cfg(windows)]
            Message::External(External::Tray(event)) => self.tray_event(event),
            #[cfg(windows)]
            Message::External(External::Rested) => {
                if !self.may_start_anew() {
                    return Task::none();
                }
                apochromatic::successor::set_leaving(true);
                Task::perform(
                    apochromatic::image::editor::spawn(|| {
                        std::thread::sleep(apochromatic::successor::LAST_FILES)
                    }),
                    |_| Message::GiveWay,
                )
            }
            #[cfg(windows)]
            Message::GiveWay => self.give_way(),
            Message::WindowOpened(id) => {
                match self.windows.get(&id).map(|window| &window.content) {
                    Some(Content::Document(_)) => apochromatic::font_index::warm(),
                    _ => apochromatic::font_index::renew(),
                }
                // The answer to the question below comes after the frames
                // that wait already, and pages are not made before it.
                let likely = iced::advanced::graphics::latest_scale()
                    .map(|scale| self.update(Message::ScaleFactor(id, scale)));
                Task::batch([
                    likely.unwrap_or_else(Task::none),
                    window::scale_factor(id).map(move |scale| Message::ScaleFactor(id, scale)),
                    window::run(id, wayland_surface)
                        .map(move |surface| Message::SurfaceKnown(id, surface)),
                    fit_to_monitor(id),
                ])
            }
            Message::MonitorSize(id, Some(monitor)) => {
                // Room for the taskbar and window borders.
                let room = Size::new(monitor.width * 0.9, monitor.height * 0.85);
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                if window.size.width <= room.width && window.size.height <= room.height {
                    return Task::none();
                }
                let size = Size::new(
                    window.size.width.min(room.width),
                    window.size.height.min(room.height),
                );
                let at = iced::Point::new(
                    (monitor.width - size.width) / 2.0,
                    (monitor.height - size.height) / 2.0,
                );
                Task::batch([window::resize(id, size), window::move_to(id, at)])
            }
            Message::MonitorSize(_, None) => Task::none(),
            Message::ScaleFactor(id, scale) => {
                ui::motion::set_scale_factor(scale);
                Task::batch([
                    self.with_pdf(id, |pdf| pdf.set_device_scale(scale)),
                    self.with_images(id, |images| images.set_device_scale(scale)),
                ])
            }
            Message::Pdf(_, pdf_window::Message::ToggleFloatingBars)
            | Message::Image(_, image_window::Message::ToggleFloatingBars)
            | Message::Markdown(_, markdown::Message::ToggleFloatingBars)
            | Message::Sheet(_, sheet::Message::ToggleFloatingBars) => {
                let enabled = !self.settings.auto_hide_toolbar;
                self.update(Message::AutoHideToolbarToggled(enabled))
            }
            Message::Pdf(id, pdf_window::Message::OpenSettings)
            | Message::Image(id, image_window::Message::OpenSettings)
            | Message::Markdown(id, markdown::Message::OpenSettings)
            | Message::Sheet(id, sheet::Message::OpenSettings) => {
                self.perform(id, Action::Settings)
            }
            Message::Pdf(id, pdf_window::Message::Open)
            | Message::Image(id, image_window::Message::Open)
            | Message::Sheet(id, sheet::Message::Open)
            | Message::Markdown(id, markdown::Message::Open) => self.perform(id, Action::Open),
            Message::Pdf(id, pdf_window::Message::ToggleFullscreen)
            | Message::Image(id, image_window::Message::ToggleFullscreen)
            | Message::Markdown(id, markdown::Message::ToggleFullscreen)
            | Message::Sheet(id, sheet::Message::ToggleFullscreen) => self.set_fullscreen(id, None),
            Message::Pdf(id, pdf_window::Message::CloseWindow)
            | Message::Image(id, image_window::Message::CloseWindow)
            | Message::Markdown(id, markdown::Message::CloseWindow)
            | Message::Sheet(id, sheet::Message::CloseWindow) => {
                self.update(Message::CloseRequested(id))
            }
            Message::Nothing => Task::none(),
            Message::Pdf(id, message) => self.with_pdf(id, |pdf| pdf.update(message)),
            Message::Image(id, message) => self.with_images(id, |images| images.update(message)),
            Message::Markdown(id, message) => {
                let Some(document) = self.markdown_mut(id) else {
                    return Task::none();
                };
                let task = document
                    .update(message)
                    .map(move |message| Message::Markdown(id, message));
                let mut paths = Vec::new();
                let mut close = Task::none();
                let mut show_pages = false;
                for effect in document.take_effects() {
                    match effect {
                        markdown::Effect::OpenPath(path) => paths.push(path),
                        markdown::Effect::Close => close = window::close(id),
                        markdown::Effect::ShowPages => show_pages = true,
                        markdown::Effect::SourceShare(share) => {
                            self.settings.source_share = (share * 1000.0).round() / 1000.0;
                            self.save_settings();
                        }
                    }
                }
                let pages = if show_pages {
                    self.show_source(id, false, false)
                } else {
                    Task::none()
                };
                Task::batch([task, self.open_paths_if_any(paths), close, pages])
            }
            Message::Sheet(id, message) => {
                let Some(document) = self.sheet_mut(id) else {
                    return Task::none();
                };
                let task = document
                    .update(message)
                    .map(move |message| Message::Sheet(id, message));
                let effects = document.take_effects();
                let mut follow = Vec::new();
                for effect in effects {
                    match effect {
                        sheet::Effect::OpenAsText(path) => follow.push(self.show_as_text(id, path)),
                    }
                }
                Task::batch([task, Task::batch(follow)])
            }
            Message::SystemTheme(mode) => {
                // Keep a concrete choice if iced's initial query returns
                // late. On Linux the portal itself can clear the preference.
                #[cfg(not(target_os = "linux"))]
                if mode == iced::theme::Mode::None && self.system_mode != iced::theme::Mode::None {
                    return Task::none();
                }
                self.system_mode = mode;
                self.refresh_theme();
                // A change of accent often comes with one of mode.
                read_system_accent()
            }
            Message::SystemAccent(accent) => {
                self.system_accent =
                    accent.map(|(red, green, blue)| Color::from_rgb8(red, green, blue));
                self.refresh_theme();
                Task::none()
            }
            Message::Frame(now) => {
                let ids: Vec<window::Id> = self.windows.keys().copied().collect();
                Task::batch(
                    ids.into_iter()
                        .map(|id| self.with_pdf(id, |pdf| pdf.bench_frame(now))),
                )
            }
            Message::SurfaceKnown(id, surface) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.surface = surface;
                    #[cfg(target_os = "macos")]
                    {
                        window.title_bar =
                            apochromatic::title_bar_macos::height(surface.unwrap_or(0));
                    }
                }
                // Drops on Windows go to a target registered on each window;
                // on macOS each window registers the types it takes.
                #[cfg(target_os = "macos")]
                if let Some(handle) = surface {
                    apochromatic::dnd::register(handle);
                }
                // The first time this takes Windows 25 ms, which the
                // document on its way to the screen would wait for.
                #[cfg(windows)]
                return Task::perform(
                    apochromatic::image::editor::spawn(|| std::thread::sleep(DROPS_AFTER)),
                    move |_| Message::TakeDrops(id),
                );
                #[cfg(not(windows))]
                Task::none()
            }
            #[cfg(windows)]
            Message::TakeDrops(id) => {
                if let Some(handle) = self.windows.get(&id).and_then(|window| window.surface) {
                    apochromatic::dnd::register(handle);
                }
                Task::none()
            }
            Message::WindowClosed(id) => {
                let closed = self.windows.remove(&id);
                if closed.as_ref().is_some_and(Window::is_document) {
                    if self.windows.values().any(Window::is_document) {
                        #[cfg(all(target_os = "linux", target_env = "gnu"))]
                        apochromatic::rest::heap::trim_later();
                    } else {
                        apochromatic::rest::begin();
                        #[cfg(windows)]
                        {
                            self.used = true;
                        }
                    }
                }
                let flush = closed.and_then(|window| match window.content {
                    Content::Document(Document {
                        pdf: Some(mut pdf), ..
                    }) => pdf.flush().map(|task| task.map(|_| ())),
                    Content::Document(Document {
                        markdown: Some(mut document),
                        ..
                    }) => document.flush().map(|task| task.map(|_| ())),
                    _ => None,
                });
                if let Some(flush) = flush {
                    // Finish writing edits before the last window's exit.
                    self.pending_saves += 1;
                    return flush.map(|_| Message::FinalSaveDone);
                }
                self.settle()
            }
            Message::TitleBarDoubleClicked(id) => {
                #[cfg(target_os = "macos")]
                if let Some(view) = self.windows.get(&id).and_then(|window| window.surface) {
                    apochromatic::title_bar_macos::double_clicked(view);
                }
                #[cfg(not(target_os = "macos"))]
                let _ = id;
                Task::none()
            }
            Message::Resized(id, size) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.size = size;
                    // Entering or leaving full screen resizes the window,
                    // and the bar leaves or comes back.
                    #[cfg(target_os = "macos")]
                    {
                        window.title_bar =
                            apochromatic::title_bar_macos::height(window.surface.unwrap_or(0));
                    }
                }
                window::mode(id).map(move |mode| Message::ModeKnown(id, mode))
            }
            Message::ModeKnown(id, mode) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.show_fullscreen(mode == window::Mode::Fullscreen);
                }
                Task::none()
            }
            Message::PointerMoved(id, point) => {
                if let Some(images) = self.images_mut(id) {
                    images.pointer_at(point);
                }
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                let size = window.size;
                let outside =
                    point.x < 0.0 || point.y < 0.0 || point.x > size.width || point.y > size.height;
                if !outside {
                    return Task::none();
                }
                self.with_pdf(id, |pdf| pdf.drag_pages_out())
            }
            Message::FileDropped(id, path) => {
                // No drop position comes with it; take the window's middle.
                let Some(window) = self.windows.get(&id) else {
                    return Task::none();
                };
                let (x, y) = (window.size.width / 2.0, window.size.height / 2.0);
                let dropped = apochromatic::drag::Dropped::Files(vec![path]);
                self.drop_in(
                    id,
                    x,
                    y,
                    apochromatic::drag::Action::Copy,
                    dropped,
                    self.control,
                )
            }
            Message::DropDecoded(id, x, y, action, dropped, to_panel) => {
                self.drop_in(id, x, y, action, dropped, to_panel)
            }
            Message::CloseRequested(id) => {
                if let Some(task) = self.pdf_mut(id).and_then(|pdf| pdf.before_close(false)) {
                    return task.map(move |message| Message::Pdf(id, message));
                }
                if self
                    .images_mut(id)
                    .is_some_and(|images| !images.request_close())
                {
                    return Task::none();
                }
                window::close(id)
            }
            Message::FinalSaveDone => {
                self.pending_saves = self.pending_saves.saturating_sub(1);
                self.settle()
            }
            Message::Key(_, Key::Named(keyboard::key::Named::Tab), modifiers)
                if !modifiers.command() && !modifiers.alt() =>
            {
                if modifiers.shift() {
                    iced::widget::operation::focus_previous()
                } else {
                    iced::widget::operation::focus_next()
                }
            }
            Message::EscapeTaken(id) => self
                .markdown_mut(id)
                .map(|markdown| {
                    markdown
                        .escape_taken()
                        .map(move |message| Message::Markdown(id, message))
                })
                .unwrap_or_else(Task::none),
            Message::Key(id, key, modifiers) => match shortcuts::lookup(&key, modifiers) {
                Some(action) => self.shortcut(id, action),
                None => {
                    let handled = self.pdf_mut(id).and_then(|pdf| pdf.key(&key, modifiers));
                    if let Some(task) = handled {
                        let task = task.map(move |message| Message::Pdf(id, message));
                        return Task::batch([task, self.with_pdf(id, |_| Task::none())]);
                    }
                    let handled = self
                        .sheet_mut(id)
                        .and_then(|sheet| sheet.key(&key, modifiers));
                    if let Some(task) = handled {
                        return task.map(move |message| Message::Sheet(id, message));
                    }
                    self.images_mut(id)
                        .and_then(|images| images.key(&key, modifiers))
                        .map(|task| task.map(move |message| Message::Image(id, message)))
                        .unwrap_or_else(Task::none)
                }
            },
            Message::Modifiers(id, modifiers) => {
                // Shift, or Command on macOS, moves dropped pages instead of
                // copying them; Ctrl puts drops in the sidebar.
                self.control = modifiers.control();
                apochromatic::dnd::set_prefer_move(
                    modifiers.shift() || (cfg!(target_os = "macos") && modifiers.logo()),
                );
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_modifiers(modifiers);
                }
                if let Some(images) = self.images_mut(id) {
                    images.set_modifiers(modifiers);
                }
                Task::none()
            }
            Message::StorageDraft(storage, text) => {
                self.storage_drafts[storage.index()] = text;
                self.storage_errors[storage.index()] = None;
                Task::none()
            }
            Message::MakeDefaultApp => {
                self.default_app = None;
                Task::perform(default_app::make_default(), Message::DefaultAppDone)
            }
            Message::DefaultAppDone(result) => {
                self.default_app = Some(result);
                refresh_default_app_status()
            }
            Message::DefaultAppStatus(status) => {
                self.default_app_status = status;
                Task::none()
            }
            Message::StorageApply(storage) => {
                let typed = PathBuf::from(self.storage_drafts[storage.index()].trim());
                self.set_storage(storage, typed);
                Task::none()
            }
            Message::StorageChoose(storage) => {
                let path = storage.path(&self.settings);
                let current = match storage {
                    Storage::Bookmarks => path.parent().map(std::path::Path::to_path_buf),
                    _ => Some(path.to_path_buf()),
                }
                .filter(|folder| folder.is_dir());
                Task::perform(
                    dialog::choose_folder(storage.choose_title(), current),
                    move |result| Message::StorageChosen(storage, result),
                )
            }
            Message::StorageChosen(storage, Ok(Some(folder))) => {
                let path = match storage {
                    // A folder for the bookmarks file keeps its name.
                    Storage::Bookmarks => folder.join(
                        self.settings
                            .bookmarks
                            .file_name()
                            .unwrap_or(std::ffi::OsStr::new("bookmarks.toml")),
                    ),
                    _ => folder,
                };
                self.set_storage(storage, path);
                Task::none()
            }
            Message::StorageChosen(_, Ok(None)) => Task::none(),
            Message::StorageChosen(_, Err(error)) => {
                self.settings_error =
                    Some(apochromatic::fl!("app-file-dialog-failed", error = error));
                Task::none()
            }
            Message::AnimationsToggled(enabled) => {
                self.settings.animations = enabled;
                self.apply_motion();
                self.save_settings();
                Task::none()
            }
            Message::CornerRadius(radius) => {
                self.settings.corner_radius = radius;
                ui::shape::set_surface(radius);
                Task::none()
            }
            // Sliders save when let go, not on every step.
            Message::SliderReleased => {
                self.save_settings();
                Task::none()
            }
            Message::CloseSettings(id) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.settings_open = false;
                }
                Task::none()
            }
            Message::Pointer(id, inside) => {
                if let Some(pdf) = self.pdf_mut(id) {
                    pdf.set_pointer_inside(inside);
                }
                if let Some(images) = self.images_mut(id) {
                    images.set_pointer_inside(inside);
                }
                if let Some(document) = self.markdown_mut(id) {
                    document.set_pointer_inside(inside);
                }
                if let Some(document) = self.sheet_mut(id) {
                    document.set_pointer_inside(inside);
                }
                Task::none()
            }
            Message::AutoHideToolbarToggled(enabled) => {
                self.settings.auto_hide_toolbar = enabled;
                ui::component::set_floating_bars(enabled);
                self.save_settings();
                Task::none()
            }
            Message::MouseReleased(id) => match self.pdf_mut(id) {
                Some(pdf) if pdf.wants_release() => self.with_pdf(id, |pdf| {
                    pdf.update(pdf_window::Message::ThumbnailsReleased)
                }),
                _ => Task::none(),
            },
            Message::Perform(id, action) => self.perform(id, action),
            Message::Practice(id) => match welcome::practice_file() {
                Ok(path) => {
                    let path = apochromatic_store::paths::canonical(&path);
                    let opened = self.open_paths(vec![path.clone()]);
                    let Some(target) = self.window_showing(&path) else {
                        return opened;
                    };
                    let markup = self.with_pdf(target, |pdf| {
                        pdf.prepare_practice();
                        if pdf.markup_bar_shown() {
                            Task::none()
                        } else {
                            pdf.update(pdf_window::Message::ToggleMarkupBar)
                        }
                    });
                    Task::batch([opened, markup])
                }
                Err(error) => {
                    if let Some(window) = self.windows.get_mut(&id) {
                        window.notice = Some(apochromatic::fl!(
                            "app-cannot-read",
                            error = error.to_string()
                        ));
                    }
                    Task::none()
                }
            },
            Message::DialogFinished(id, result) => match result {
                Ok(paths) => self.open_paths_if_any(paths),
                Err(error) => {
                    if let Some(window) = self.windows.get_mut(&id) {
                        window.notice =
                            Some(apochromatic::fl!("app-file-dialog-failed", error = error));
                    }
                    Task::none()
                }
            },
            Message::AppearanceSelected(appearance) => {
                self.settings.appearance = appearance;
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::LanguageSelected(tag) => {
                self.settings.language = tag;
                apochromatic::i18n::set_language(self.settings.chosen_language());
                #[cfg(target_os = "macos")]
                apochromatic::menu_macos::install();
                // Without a keyboard layout, fields follow the interface.
                self.apply_input_direction();
                self.save_settings();
                Task::none()
            }
            Message::InputLanguageSelected(tag) => {
                self.settings.input_language = tag;
                self.apply_input_direction();
                self.save_settings();
                Task::none()
            }
            Message::EditorFontSelected(family) => {
                self.settings.editor_font = (!family.is_empty()).then_some(family);
                self.apply_editing();
                self.save_settings();
                Task::none()
            }
            Message::DocumentFontSelected(family) => {
                self.settings.document_font = (!family.is_empty()).then_some(family);
                self.apply_editing();
                self.save_settings();
                Task::none()
            }
            Message::KeepInTrayToggled(on) => {
                self.settings.keep_in_tray = on;
                self.save_settings();
                self.settle()
            }
            Message::OpenReleases => Task::perform(
                portal::open_uri("https://github.com/ajhcs/Apochromatic/releases".to_owned()),
                |_| Message::Nothing,
            ),
            Message::VimModeToggled(on) => {
                self.settings.vim_mode = on;
                self.apply_editing();
                self.save_settings();
                Task::none()
            }
            Message::KeyboardDirection(right_to_left) => {
                self.keyboard_rtl = right_to_left;
                self.apply_input_direction();
                Task::none()
            }
            Message::AnimationsEnabled(enabled) => {
                self.system_animations = enabled != Some(false);
                self.apply_motion();
                Task::none()
            }
            Message::DismissNotice(id) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.notice = None;
                }
                Task::none()
            }
            Message::AccentPicked(hex) => {
                // Picking a swatch is one action, even when the system
                // accent previously took precedence over a custom choice.
                self.settings.system_accent = false;
                self.settings.accent_color = Some(hex);
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::SystemAccentToggled(enabled) => {
                self.settings.system_accent = enabled;
                self.save_settings();
                self.refresh_theme();
                Task::none()
            }
            Message::SettingsTab(tab) => {
                self.settings_tab = tab;
                Task::none()
            }
        }
    }

    /// After a window closed or a save ended: ends the app, or leaves it in
    /// the notification area, once nothing keeps it.
    fn settle(&mut self) -> Task<Message> {
        let next = Next::after(
            !self.windows.is_empty(),
            self.pending_saves > 0,
            self.quitting,
            cfg!(windows) && self.settings.keep_in_tray,
        );
        if next == Next::Wait {
            return Task::none();
        }
        apochromatic::drag::clean_up();
        #[cfg(windows)]
        if next == Next::Tray {
            apochromatic::tray::show(true);
            if self.used {
                apochromatic::rest::begin();
            }
            return Task::none();
        }
        quit()
    }

    /// Whether nothing but the icon in the notification area is left of the
    /// app, after documents were open.
    #[cfg(windows)]
    fn may_start_anew(&self) -> bool {
        self.used && self.windows.is_empty() && self.pending_saves == 0 && !self.quitting
    }

    /// Gives way to a fresh process, which takes less memory; see
    /// `successor`.
    #[cfg(windows)]
    fn give_way(&self) -> Task<Message> {
        use apochromatic::successor;
        if self.may_start_anew() {
            match successor::start() {
                Ok(()) => return quit(),
                Err(error) => log::warn!("cannot start anew: {error}"),
            }
        }
        successor::set_leaving(false);
        Task::none()
    }

    #[cfg(windows)]
    fn tray_event(&mut self, event: apochromatic::tray::Event) -> Task<Message> {
        use apochromatic::tray::Event;
        match event {
            // A double click or Enter can send it twice.
            Event::Open => match self.windows.keys().next() {
                Some(id) => bring_forward(*id),
                None => self.open_window(Content::Start),
            },
            Event::Quit => self.ask_to_quit(),
            Event::End => self.quit_now(),
            Event::NoTaskbar if self.windows.is_empty() => self.quit_now(),
            Event::NoTaskbar => Task::none(),
        }
    }

    fn handle_drag(&mut self, event: DragEvent) -> Task<Message> {
        // The window that started a drag learns how it ended.
        if let DragEvent::SourceEnded { action } = event {
            let Some(id) = self.drag_origin.take() else {
                return Task::none();
            };
            return self.with_pdf(id, |pdf| pdf.drag_ended(action));
        }
        let surface = match event {
            DragEvent::Entered { surface, .. }
            | DragEvent::Moved { surface, .. }
            | DragEvent::Left { surface }
            | DragEvent::Dropped { surface, .. } => surface,
            DragEvent::SourceEnded { .. } => return Task::none(),
        };
        // Claim the pages before SourceEnded, even if the destination
        // closed while the desktop was delivering the drop. A reorder
        // stays entirely within the source window.
        let outgoing = self.drag_origin.and_then(|source| {
            let DragEvent::Dropped { mime, .. } = &event else {
                return None;
            };
            if mime == apochromatic::paste::PAGES_TYPE
                && self.windows.get(&source)?.surface == Some(surface)
            {
                return None;
            }
            self.pdf_mut(source)?
                .take_pages()
                .map(|pages| (source, pages))
        });
        let Some((&id, window)) = self
            .windows
            .iter_mut()
            .find(|(_, window)| window.surface == Some(surface))
        else {
            return Task::none();
        };
        let pdf = match &mut window.content {
            Content::Document(Document { pdf: Some(pdf), .. }) => Some(pdf),
            _ => None,
        };
        match event {
            DragEvent::Entered { accepted, x, y, .. } => {
                window.drag_hover = accepted;
                if let Some(pdf) = pdf {
                    pdf.drag_over(accepted.then_some((x as f32, y as f32)));
                }
            }
            DragEvent::Left { .. } => {
                window.drag_hover = false;
                if let Some(pdf) = pdf {
                    pdf.drag_over(None);
                }
            }
            DragEvent::Moved { x, y, .. } => {
                if let Some(pdf) = pdf
                    && window.drag_hover
                {
                    pdf.drag_over(Some((x as f32, y as f32)));
                }
            }
            DragEvent::Dropped {
                x,
                y,
                mime,
                data,
                action,
                ..
            } => {
                window.drag_hover = false;
                let (x, y) = (x as f32, y as f32);
                let to_panel = self.control || apochromatic::dnd::control_held();
                // Pictures joining an image window's images need files.
                let as_file = match &window.content {
                    Content::Document(Document {
                        images: Some(images),
                        ..
                    }) => images.takes_files(x, to_panel),
                    _ => false,
                };
                // Page bytes need no background decoding. Route the drop
                // now, before the desktop can finish a same-window drag.
                if mime == apochromatic::paste::PAGES_TYPE {
                    let pages = apochromatic::drag::decode(&mime, data);
                    if action == apochromatic::drag::Action::Move
                        && let Some((source, outgoing)) = outgoing
                        && self.pdf_mut(id).is_some()
                    {
                        return self.with_pdf(id, |pdf| {
                            pdf.accept_move(x, y, pages, to_panel, source, outgoing)
                        });
                    }
                    return self.drop_in(id, x, y, action, pages, to_panel);
                }
                return Task::perform(
                    apochromatic::image::editor::spawn(move || {
                        if as_file {
                            apochromatic::drag::decode_as_file(&mime, data)
                        } else {
                            apochromatic::drag::decode(&mime, data)
                        }
                    }),
                    move |dropped| {
                        Message::DropDecoded(
                            id,
                            x,
                            y,
                            action,
                            dropped.unwrap_or(apochromatic::drag::Dropped::Nothing),
                            to_panel,
                        )
                    },
                );
            }
            DragEvent::SourceEnded { .. } => {}
        }
        Task::none()
    }

    /// Hands a drop to the window it landed on, opening files it leaves.
    fn drop_in(
        &mut self,
        id: window::Id,
        x: f32,
        y: f32,
        action: apochromatic::drag::Action,
        dropped: apochromatic::drag::Dropped,
        to_panel: bool,
    ) -> Task<Message> {
        let from_here = self.drag_origin == Some(id);
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        let (task, files) = match &mut window.content {
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                let (task, files) = pdf.drop_in(x, y, dropped, action, to_panel);
                (task.map(move |message| Message::Pdf(id, message)), files)
            }
            // An image dragged out of the sidebar and let go over it again.
            Content::Document(Document {
                images: Some(_), ..
            }) if from_here && matches!(dropped, apochromatic::drag::Dropped::Files(_)) => {
                (Task::none(), Vec::new())
            }
            Content::Document(Document {
                images: Some(images),
                ..
            }) => {
                let (task, files) = images.drop_in(x, y, dropped, action, to_panel);
                (task.map(move |message| Message::Image(id, message)), files)
            }
            _ => match dropped {
                apochromatic::drag::Dropped::Files(files) => (Task::none(), files),
                _ => (Task::none(), Vec::new()),
            },
        };
        // Updates that start drags or change windows run as usual.
        let after = self.with_pdf(id, |_| Task::none());
        Task::batch([task, after, self.open_paths_if_any(files)])
    }

    fn open_paths_if_any(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        if paths.is_empty() {
            Task::none()
        } else {
            self.open_paths(paths)
        }
    }

    /// Runs `action` in window `id`, from its shortcut or a menu item: the
    /// window's document takes it first, then the app.
    fn shortcut(&mut self, id: window::Id, action: Action) -> Task<Message> {
        if action == Action::Escape
            && self
                .windows
                .get(&id)
                .is_some_and(|window| window.settings_open)
        {
            return self.update(Message::CloseSettings(id));
        }
        if let Some(task) = self.pdf_mut(id).and_then(|pdf| pdf.shortcut(action)) {
            let task = task.map(move |message| Message::Pdf(id, message));
            return Task::batch([task, self.with_pdf(id, |_| Task::none())]);
        }
        if let Some(task) = self
            .markdown_mut(id)
            .and_then(|document| document.shortcut(action))
        {
            return task.map(move |message| Message::Markdown(id, message));
        }
        if let Some(task) = self
            .sheet_mut(id)
            .and_then(|document| document.shortcut(action))
        {
            return task.map(move |message| Message::Sheet(id, message));
        }
        match self
            .images_mut(id)
            .and_then(|images| images.shortcut(action))
        {
            Some(task) => task.map(move |message| Message::Image(id, message)),
            None => self.perform(id, action),
        }
    }

    fn perform(&mut self, id: window::Id, action: Action) -> Task<Message> {
        match action {
            Action::Open => Task::perform(dialog::open_files(), move |result| {
                Message::DialogFinished(id, result)
            }),
            Action::CloseWindow => self.update(Message::CloseRequested(id)),
            Action::Quit => self.ask_to_quit(),
            Action::Settings => {
                if let Err(error) = self.first_save.finish() {
                    self.settings_error = Some(apochromatic::i18n::Describe::describe(
                        &settings::LoadError::Io(error),
                    ));
                }
                self.reset_storage_drafts();
                self.editor_fonts = ui::source_editor::fonts::families();
                self.document_fonts = ui::source_editor::fonts::all_families();
                if let Some(window) = self.windows.get_mut(&id) {
                    window.settings_open = true;
                }
                refresh_default_app_status()
            }
            Action::ToggleFullscreen => self.set_fullscreen(id, None),
            Action::Escape => self.set_fullscreen(id, Some(false)),
            _ => Task::none(),
        }
    }

    fn set_fullscreen(&mut self, id: window::Id, fullscreen: Option<bool>) -> Task<Message> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Task::none();
        };
        let fullscreen = fullscreen.unwrap_or(!window.fullscreen);
        if fullscreen == window.fullscreen {
            return Task::none();
        }
        window.show_fullscreen(fullscreen);
        window::set_mode(
            id,
            if fullscreen {
                window::Mode::Fullscreen
            } else {
                window::Mode::Windowed
            },
        )
    }

    fn save_settings(&mut self) {
        // The newer save takes precedence, including any error it reports.
        let _ = self.first_save.finish();
        self.settings_error =
            match &self.settings_path {
                Some(path) => self.settings.save_to(path).err().map(|error| {
                    apochromatic::fl!("settings-save-failed", error = error.to_string())
                }),
                None => Some(apochromatic::fl!("settings-no-location")),
            };
    }

    pub fn title(&self, id: window::Id) -> String {
        let title = self.base_title(id);
        if apochromatic_store::paths::PRODUCTION {
            title
        } else {
            apochromatic::fl!("app-title-dev", title = title)
        }
    }

    fn base_title(&self, id: window::Id) -> String {
        match self.windows.get(&id).map(|window| &window.content) {
            Some(Content::Document(document)) => {
                let path = document
                    .images
                    .as_ref()
                    .map_or(document.path.as_path(), |images| images.current_path());
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                )
            }
            _ => "Apochromatic".to_owned(),
        }
    }

    pub fn theme(&self, _id: window::Id) -> Option<Theme> {
        Some(self.theme.clone())
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let benchmarking = self.windows.values().any(|window| {
            matches!(&window.content, Content::Document(Document { pdf: Some(pdf), .. }) if pdf.wants_frames())
        });
        let frames = if benchmarking {
            window::frames().map(Message::Frame)
        } else {
            Subscription::none()
        };
        // Looks at the keyboard layout four times a second.
        let keyboard = if self.windows.is_empty() {
            Subscription::none()
        } else {
            Subscription::run(apochromatic::input::keyboard_changes).map(Message::KeyboardDirection)
        };
        Subscription::batch([
            frames,
            #[cfg(target_os = "linux")]
            Subscription::run(portal::color_scheme_changes).map(Message::SystemTheme),
            #[cfg(not(target_os = "linux"))]
            iced::system::theme_changes().map(Message::SystemTheme),
            Subscription::run(portal::accent_changes).map(Message::SystemAccent),
            Subscription::run(crate::external_events).map(Message::External),
            keyboard,
            window::close_events().map(Message::WindowClosed),
            window::close_requests().map(Message::CloseRequested),
            event::listen_with(|event, status, id| match (event, status) {
                (
                    Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }),
                    event::Status::Ignored,
                ) => Some(Message::Key(id, key, modifiers)),
                (
                    Event::Keyboard(keyboard::Event::KeyPressed {
                        key: Key::Named(keyboard::key::Named::Escape),
                        ..
                    }),
                    event::Status::Captured,
                ) => Some(Message::EscapeTaken(id)),
                (Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)), _) => {
                    Some(Message::Modifiers(id, modifiers))
                }
                (
                    Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
                    _,
                ) => Some(Message::MouseReleased(id)),
                (Event::Mouse(iced::mouse::Event::CursorEntered), _) => {
                    Some(Message::Pointer(id, true))
                }
                (Event::Mouse(iced::mouse::Event::CursorLeft), _) => {
                    Some(Message::Pointer(id, false))
                }
                (Event::Window(window::Event::Rescaled(scale)), _) => {
                    Some(Message::ScaleFactor(id, scale))
                }
                (Event::Window(window::Event::Focused), _) => Some(Message::WindowFocused(id)),
                (Event::Window(window::Event::Resized(size)), _) => {
                    Some(Message::Resized(id, size))
                }
                (Event::Window(window::Event::FileDropped(path)), _) => {
                    Some(Message::FileDropped(id, path))
                }
                (Event::Mouse(iced::mouse::Event::CursorMoved { position }), _)
                    if apochromatic::drag::watching_pointer() =>
                {
                    Some(Message::PointerMoved(id, position))
                }
                _ => None,
            }),
        ])
    }

    pub fn view(&self, id: window::Id) -> Element<'_, Message> {
        let Some(window) = self.windows.get(&id) else {
            return text("").into();
        };
        let body = match &window.content {
            Content::Start => welcome::view(id, window.size, ui::Scheme::of(&self.theme).dark),
            Content::Document(Document { pdf: Some(pdf), .. }) => {
                pdf.view().map(move |message| Message::Pdf(id, message))
            }
            Content::Document(Document {
                images: Some(images),
                ..
            }) => images
                .view()
                .map(move |message| Message::Image(id, message)),
            Content::Document(Document {
                markdown: Some(document),
                ..
            }) => document
                .view(&self.theme)
                .map(move |message| Message::Markdown(id, message)),
            Content::Document(Document {
                sheet: Some(document),
                ..
            }) => document
                .view(&self.theme)
                .map(move |message| Message::Sheet(id, message)),
            Content::Document(document) => with_close(id, document_view(document)),
        };
        // Layers over the window are always in the tree, empty when not
        // shown, so opening one keeps the state underneath, such as the
        // scroll position.
        let full = || Element::from(space().width(Fill).height(Fill));
        let notice = match &window.notice {
            Some(notice) => component::snackbar(full(), notice, Message::DismissNotice(id)),
            None => full(),
        };
        let drop = if window.drag_hover {
            drop_highlight()
        } else {
            full()
        };
        let settings = if window.settings_open {
            self.settings_dialog(id)
        } else {
            full()
        };
        // Room for a transparent system title bar, colored as
        // the title strip of any other window.
        let body = if window.title_bar > 0.0 {
            iced::widget::column![
                iced::widget::mouse_area(
                    container(space())
                        .width(Fill)
                        .height(window.title_bar)
                        .style(style::side)
                )
                .on_double_click(Message::TitleBarDoubleClicked(id)),
                body
            ]
            .into()
        } else {
            body
        };
        ui::smooth::smooth(
            stack![body, notice, drop, settings],
            window.content.can_use_gpu(),
        )
    }

    /// Motion is on only when both the settings and the system allow it.
    fn apply_motion(&self) {
        ui::motion::set_reduced(!self.settings.animations || !self.system_animations);
    }

    fn reset_storage_drafts(&mut self) {
        for storage in Storage::ALL {
            self.storage_drafts[storage.index()] = shown_path(storage.path(&self.settings));
            self.storage_errors[storage.index()] = None;
        }
    }

    /// Keeps `storage` at `path` from now on, in the settings file too,
    /// once the place checks out; otherwise says why under its row.
    fn set_storage(&mut self, storage: Storage, path: PathBuf) {
        let path = apochromatic_store::paths::expand_home(&path);
        let path = match storage {
            // A folder given for the bookmarks file gets the file inside it.
            Storage::Bookmarks if path.is_dir() => path.join("bookmarks.toml"),
            _ => path,
        };
        if let Err(problem) = check_storage(storage, &path) {
            self.storage_errors[storage.index()] = Some(problem);
            return;
        }
        match storage {
            Storage::Signatures => self.settings.signatures = path,
            Storage::Versions => self.settings.versions = path,
            Storage::Bookmarks => self.settings.bookmarks = path,
        }
        apochromatic_store::paths::set_locations(self.settings.locations());
        self.save_settings();
        self.storage_errors[storage.index()] = None;
        self.reset_storage_drafts();
    }

    /// The interface's language: the system's, or one Apochromatic has text for,
    /// each named in its own language.
    fn language_field(&self) -> Element<'_, Message> {
        let system = LanguageChoice {
            tag: SYSTEM_LANGUAGE.to_owned(),
            label: apochromatic::fl!(
                "settings-language-system",
                language = apochromatic::i18n::system_language_name()
            ),
        };
        let mut choices = vec![system];
        choices.extend(
            apochromatic::i18n::languages()
                .iter()
                .map(|(tag, name)| LanguageChoice {
                    tag: tag.clone(),
                    label: name.clone(),
                }),
        );
        // A language Apochromatic no longer has shows as following the system.
        let selected = choices
            .iter()
            .find(|choice| choice.tag == self.settings.language)
            .unwrap_or(&choices[0])
            .clone();
        ui::dropdown::pick(choices, Some(selected), |choice: LanguageChoice| {
            Message::LanguageSelected(choice.tag)
        })
        .look(ui::dropdown::Look::Field)
        .width(Fill)
        .into()
    }

    /// The language typed into text fields: the keyboard layout's, or one
    /// of the languages in `INPUT_LANGUAGES`, each named in itself.
    fn input_language_field(&self) -> Element<'_, Message> {
        let mut choices = vec![LanguageChoice {
            tag: SYSTEM_LANGUAGE.to_owned(),
            label: apochromatic::fl!("settings-input-language-system"),
        }];
        choices.extend(INPUT_LANGUAGES.iter().map(|(tag, name)| LanguageChoice {
            tag: (*tag).to_owned(),
            label: (*name).to_owned(),
        }));
        let selected = choices
            .iter()
            .find(|choice| choice.tag == self.settings.input_language)
            .unwrap_or(&choices[0])
            .clone();
        ui::dropdown::pick(choices, Some(selected), |choice: LanguageChoice| {
            Message::InputLanguageSelected(choice.tag)
        })
        .look(ui::dropdown::Look::Field)
        .width(Fill)
        .into()
    }

    /// How text is edited: the font and keys chosen in Settings.
    fn editing(&self) -> markdown::Editing {
        markdown::Editing {
            font: ui::source_editor::fonts::font(self.settings.editor_font.as_deref()),
            document: ui::source_editor::fonts::any_font(
                self.settings.document_font.as_deref(),
                ui::font::TEXT,
            ),
            vim: self.settings.vim_mode,
            share: self.settings.source_share,
        }
    }

    /// Gives every text window the editor settings.
    fn apply_editing(&mut self) {
        let editing = self.editing();
        for window in self.windows.values_mut() {
            if let Content::Document(Document {
                markdown: Some(document),
                ..
            }) = &mut window.content
            {
                document.set_editing(editing.clone());
            }
        }
    }

    /// The raw text font: the system's fixed width font, or one of those installed.
    fn editor_font_field(&self) -> Element<'_, Message> {
        font_field(
            apochromatic::fl!("settings-editor-font-system"),
            &self.editor_fonts,
            self.settings.editor_font.as_deref(),
            Message::EditorFontSelected,
        )
    }

    /// The Markdown font: Apochromatic's own, or any installed.
    fn document_font_field(&self) -> Element<'_, Message> {
        font_field(
            apochromatic::fl!("settings-document-font-default"),
            &self.document_fonts,
            self.settings.document_font.as_deref(),
            Message::DocumentFontSelected,
        )
    }

    /// Sets the side empty text fields start on: the chosen input
    /// language's, else the keyboard layout's, else the interface's.
    fn apply_input_direction(&self) {
        let right_to_left = match self.settings.chosen_input_language() {
            Some(tag) => apochromatic::i18n::is_right_to_left(tag),
            None => self
                .keyboard_rtl
                .unwrap_or_else(apochromatic::i18n::right_to_left),
        };
        ui::dir::set_input_right_to_left(right_to_left);
    }
}

/// A list of font families, with `default` first for no choice.
fn font_field<'a>(
    default: String,
    families: &[String],
    chosen: Option<&str>,
    picked: fn(String) -> Message,
) -> Element<'a, Message> {
    let mut choices = vec![LanguageChoice {
        tag: String::new(),
        label: default,
    }];
    choices.extend(families.iter().map(|family| LanguageChoice {
        tag: family.clone(),
        label: family.clone(),
    }));
    let chosen = chosen.unwrap_or_default();
    let selected = choices
        .iter()
        .find(|choice| choice.tag == chosen)
        .unwrap_or(&choices[0])
        .clone();
    ui::dropdown::pick(choices, Some(selected), move |choice: LanguageChoice| {
        picked(choice.tag)
    })
    .width(Fill)
    .into()
}

/// Reads again how many file types Apochromatic opens.
fn refresh_default_app_status() -> Task<Message> {
    Task::perform(default_app::status(), Message::DefaultAppStatus)
}

/// Languages for the input language setting, named in themselves. The
/// setting only sets the side an empty field starts on, so any language
/// can be offered, not only those Apochromatic has text for.
const INPUT_LANGUAGES: &[(&str, &str)] = &[
    ("ar", "العربية"),
    ("bn", "বাংলা"),
    ("ca", "Català"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("es", "Español"),
    ("fa", "فارسی"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("ms", "Bahasa Melayu"),
    ("nb", "Norsk bokmål"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("ps", "پښتو"),
    ("pt", "Português"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sv", "Svenska"),
    ("sw", "Kiswahili"),
    ("ta", "தமிழ்"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("vi", "Tiếng Việt"),
    ("yi", "ייִדיש"),
    ("zh", "中文"),
];

/// An entry of a Settings list: a language, or the editor's font.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LanguageChoice {
    tag: String,
    label: String,
}

impl std::fmt::Display for LanguageChoice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.label)
    }
}

fn bring_forward(id: window::Id) -> Task<Message> {
    let focus = window::gain_focus(id);
    if cfg!(target_os = "linux") {
        Task::batch([
            focus,
            window::request_user_attention(id, Some(window::UserAttention::Informational)),
        ])
    } else {
        focus
    }
}

/// What the app does when a window has closed or a save has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    /// Go on: a window is open, or a save has to end first.
    Wait,
    /// Go on without a window, with an icon in the notification area.
    Tray,
    End,
}

impl Next {
    fn after(windows: bool, saving: bool, quitting: bool, keep: bool) -> Self {
        match (quitting, saving) {
            (true, false) => Self::End,
            (true, true) => Self::Wait,
            (false, _) if windows => Self::Wait,
            (false, _) if keep => Self::Tray,
            (false, true) => Self::Wait,
            (false, false) => Self::End,
        }
    }
}

/// Ends the app, stopping the clipboard worker first.
fn quit<T>() -> Task<T> {
    #[cfg(windows)]
    apochromatic::tray::show(false);
    apochromatic::dnd::shutdown_clipboard();
    iced::exit()
}

/// The color picked in the settings, or Apochromatic's periwinkle.
fn chosen_accent(settings: &Settings) -> Color {
    settings
        .accent_color
        .as_deref()
        .and_then(hex_to_color)
        .unwrap_or(ui::scheme::DEFAULT_SEED)
}

use ui::appearance::{color_to_hex, hex_to_color};

/// Reads the system's accent color, for the scheme's seed.
fn read_system_accent() -> Task<Message> {
    Task::perform(portal::accent_color(), Message::SystemAccent)
}

/// The seed color and whether the scheme is dark. With the system accent
/// on, the Omarchy theme's accent is the seed, else the system's own, else
/// Apochromatic's; in "Follow system" the Omarchy theme's own mode wins over the
/// system's.
fn theme_choice(
    settings: &Settings,
    omarchy: Option<&omarchy::Palette>,
    system_accent: Option<Color>,
    system_dark: bool,
) -> (Color, bool) {
    ui::appearance::choose(ui::appearance::Inputs {
        appearance: match settings.appearance {
            Appearance::System => ui::appearance::Appearance::System,
            Appearance::Light => ui::appearance::Appearance::Light,
            Appearance::Dark => ui::appearance::Appearance::Dark,
        },
        system_accent: settings.system_accent,
        omarchy,
        system_accent_color: system_accent,
        system_dark,
        chosen_accent: chosen_accent(settings),
    })
}

/// `content` with the close button in its top right corner, for a window
/// without a toolbar to end with it, where the window manager draws no
/// title bar.
fn with_close<'a>(id: window::Id, content: Element<'a, Message>) -> Element<'a, Message> {
    match apochromatic::ui::close_window(Message::CloseRequested(id)) {
        Some(close) => stack![content, container(close).align_right(Fill).padding(8)].into(),
        None => content,
    }
}

fn document_view(document: &Document) -> Element<'_, Message> {
    let status = match &document.kind {
        Ok(Some(kind)) => apochromatic::fl!("app-viewer-missing", kind = kind_name(*kind)),
        Ok(None) => apochromatic::fl!("app-cannot-open"),
        Err(error) => apochromatic::fl!("app-cannot-read", error = error.to_string()),
    };
    let name = document.path.file_name().map_or_else(
        || document.path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    container(component::empty_state(Icon::BrokenImage, name, status))
        .style(style::surface)
        .into()
}

fn drop_highlight<'a>() -> Element<'a, Message> {
    container(space())
        .width(Fill)
        .height(Fill)
        .style(style::drop_target)
        .into()
}

/// Asks for the monitor's size, to shrink a new window that would not fit
/// it. Linux compositors place and size windows themselves.
#[cfg(not(target_os = "linux"))]
fn fit_to_monitor(id: window::Id) -> Task<Message> {
    window::monitor_size(id).map(move |size| Message::MonitorSize(id, size))
}

#[cfg(target_os = "linux")]
fn fit_to_monitor(_id: window::Id) -> Task<Message> {
    Task::none()
}

/// On Linux, the app id desktops match windows and launchers by.
#[cfg(target_os = "linux")]
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific {
        application_id: app_id(),
        ..PlatformSpecific::default()
    }
}

/// On Windows, Apochromatic's own OLE drop target takes drops instead of winit's.
#[cfg(windows)]
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific {
        drag_and_drop: false,
        ..PlatformSpecific::default()
    }
}

/// On macOS, the title bar is transparent over a strip of Apochromatic's own; see `title_bar`.
#[cfg(target_os = "macos")]
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific {
        titlebar_transparent: true,
        fullsize_content_view: true,
        ..PlatformSpecific::default()
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn platform_settings() -> PlatformSpecific {
    PlatformSpecific::default()
}

/// The window's `wl_surface` pointer on Wayland, or its HWND on Windows:
/// what drag events name the window by.
fn wayland_surface(window: &dyn window::Window) -> Option<usize> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Wayland(handle) => Some(handle.surface.as_ptr() as usize),
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as usize),
        RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr() as usize),
        _ => None,
    }
}

fn kind_name(kind: FileKind) -> String {
    match kind {
        FileKind::Pdf => apochromatic::fl!("app-kind-pdf"),
        FileKind::Image(format) => {
            apochromatic::fl!(
                "app-kind-image",
                format = apochromatic::i18n::format_name(format)
            )
        }
        FileKind::Svg => apochromatic::fl!("app-kind-svg"),
        FileKind::Mermaid => "Mermaid".into(),
        FileKind::Comic => "CBZ".into(),
        FileKind::Pages(pages) => pages.naming().name.into(),
        FileKind::Sheet(sheets) => sheets.naming().name.into(),
        FileKind::Markdown => apochromatic::fl!("app-kind-markdown"),
        FileKind::Rst => "reStructuredText".into(),
        FileKind::Asciidoc => "AsciiDoc".into(),
        FileKind::Tex => "TeX".into(),
        FileKind::Text => apochromatic::fl!("app-kind-text"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn omarchy_dark() -> omarchy::Palette {
        let rgb = |red, green, blue| omarchy::Rgb { red, green, blue };
        omarchy::Palette {
            name: "hackerman".into(),
            mode: omarchy::Mode::Dark,
            background: rgb(0, 0, 0),
            foreground: rgb(255, 255, 255),
            accent: rgb(0x82, 0xfb, 0x9c),
            success: rgb(0, 255, 0),
            warning: rgb(255, 255, 0),
            danger: rgb(255, 0, 0),
        }
    }

    fn choice(
        appearance: Appearance,
        system_accent: bool,
        omarchy: Option<&omarchy::Palette>,
        system_dark: bool,
    ) -> (Color, bool) {
        theme_choice(
            &Settings {
                appearance,
                system_accent,
                ..Settings::default()
            },
            omarchy,
            None,
            system_dark,
        )
    }

    #[test]
    fn a_notice_that_comes_back_outlives_the_timer_of_the_first() {
        let id = window::Id::unique();
        let showing =
            |text: &[&str]| BTreeMap::from([(id, text.iter().map(|t| (*t).to_owned()).collect())]);
        let mut seen = NoticesSeen::default();
        let first = seen.update(showing(&["failed"]));
        assert_eq!(first, [(id, "failed".to_owned(), 1)]);
        // Still the same one.
        assert!(seen.update(showing(&["failed"])).is_empty());
        assert!(seen.shows(id, "failed", 1));
        seen.update(showing(&[]));
        assert!(!seen.shows(id, "failed", 1));
        let second = seen.update(showing(&["failed"]));
        assert_eq!(second, [(id, "failed".to_owned(), 2)]);
        assert!(!seen.shows(id, "failed", 1) && seen.shows(id, "failed", 2));
    }

    #[test]
    fn the_last_window_leaves_the_app_in_the_tray_or_ends_it() {
        for saving in [false, true] {
            assert_eq!(Next::after(true, saving, false, true), Next::Wait);
            assert_eq!(Next::after(true, saving, false, false), Next::Wait);
            // The icon does not wait for a save.
            assert_eq!(Next::after(false, saving, false, true), Next::Tray);
        }
        assert_eq!(Next::after(false, false, false, false), Next::End);
        assert_eq!(Next::after(false, true, false, false), Next::Wait);
    }

    #[test]
    fn quitting_ends_the_app_whatever_is_open_once_saves_are_written() {
        for windows in [false, true] {
            for keep in [false, true] {
                assert_eq!(Next::after(windows, false, true, keep), Next::End);
                assert_eq!(Next::after(windows, true, true, keep), Next::Wait);
            }
        }
    }

    #[test]
    fn follows_system_without_omarchy() {
        assert_eq!(
            choice(Appearance::System, true, None, true),
            (ui::scheme::DEFAULT_SEED, true)
        );
        assert_eq!(
            choice(Appearance::Light, true, None, true),
            (ui::scheme::DEFAULT_SEED, false)
        );
    }

    #[test]
    fn omarchy_accent_seeds_the_scheme() {
        let omarchy = omarchy_dark();
        let accent = Color::from_rgb8(0x82, 0xfb, 0x9c);
        assert_eq!(
            choice(Appearance::System, true, Some(&omarchy), false),
            (accent, true),
            "the Omarchy mode wins when following the system"
        );
        assert_eq!(
            choice(Appearance::Light, true, Some(&omarchy), true),
            (accent, false)
        );
    }

    #[test]
    fn system_accent_seeds_the_scheme_without_omarchy() {
        let accent = Color::from_rgb8(0x00, 0x78, 0xd4);
        let with = |on: bool, omarchy: Option<&omarchy::Palette>| {
            theme_choice(
                &Settings {
                    system_accent: on,
                    ..Settings::default()
                },
                omarchy,
                Some(accent),
                false,
            )
            .0
        };
        assert_eq!(with(true, None), accent);
        assert_eq!(with(false, None), ui::scheme::DEFAULT_SEED);
        assert_eq!(
            with(true, Some(&omarchy_dark())),
            Color::from_rgb8(0x82, 0xfb, 0x9c),
            "the Omarchy accent comes first"
        );
    }

    #[test]
    fn picked_color_seeds_the_scheme_without_the_system_accent() {
        let red = Color::from_rgb8(0xe5, 0x39, 0x35);
        let settings = |system_accent: bool| Settings {
            system_accent,
            accent_color: Some("#E53935".into()),
            ..Settings::default()
        };
        let blue = Color::from_rgb8(0x00, 0x78, 0xd4);
        assert_eq!(
            theme_choice(&settings(false), None, Some(blue), false).0,
            red
        );
        assert_eq!(
            theme_choice(&settings(true), None, None, false).0,
            red,
            "no system accent"
        );
        assert_eq!(
            theme_choice(&settings(true), None, Some(blue), false).0,
            blue
        );
        assert_eq!(hex_to_color("#e53935"), Some(red));
        assert_eq!(color_to_hex(red), "#E53935");
        assert_eq!(hex_to_color("nope"), None);
    }

    #[test]
    fn omarchy_accent_can_be_turned_off() {
        let omarchy = omarchy_dark();
        assert_eq!(
            choice(Appearance::System, false, Some(&omarchy), false),
            (ui::scheme::DEFAULT_SEED, false)
        );
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    #[test]
    fn storage_paths_must_exist_and_be_writable() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("signatures");
        assert!(
            check_storage(Storage::Signatures, &folder).is_err(),
            "missing folder"
        );
        std::fs::create_dir(&folder).unwrap();
        assert!(check_storage(Storage::Signatures, &folder).is_ok());
        assert!(check_storage(Storage::Signatures, std::path::Path::new("relative")).is_err());
        let file = dir.path().join("note.txt");
        std::fs::write(&file, b"").unwrap();
        assert!(check_storage(Storage::Versions, &file).is_err(), "a file");
        // Bookmarks are a file in an existing folder, new or not.
        assert!(check_storage(Storage::Bookmarks, &folder.join("bookmarks.toml")).is_ok());
        assert!(
            check_storage(Storage::Bookmarks, &folder).is_err(),
            "a folder"
        );
        assert!(
            check_storage(
                Storage::Bookmarks,
                &dir.path().join("missing/bookmarks.toml")
            )
            .is_err()
        );
        assert!(
            check_storage(
                Storage::Signatures,
                std::path::Path::new("/proc/apochromatic-test")
            )
            .is_err()
        );
        // Nothing is left behind by the write test.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    }
}
