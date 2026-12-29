// Release builds on Windows open no console window; see attach_console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;

use std::path::PathBuf;
use std::sync::Mutex;

#[cfg(any(unix, windows))]
use apochromatic::instance::{self, Role};
use apochromatic::{omarchy, ui};
use iced::futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};

/// Events from background threads, delivered through a subscription.
#[derive(Debug, Clone)]
pub(crate) enum External {
    OpenPaths(Vec<PathBuf>),
    /// A menu bar item was chosen.
    #[cfg(target_os = "macos")]
    Menu(apochromatic::shortcuts::Action),
    OmarchyThemeChanged,
    Drag(apochromatic::dnd::DragEvent),
    /// From the icon in the notification area, or Windows ending the app.
    #[cfg(windows)]
    Tray(apochromatic::tray::Event),
    /// All that closed documents leave behind is freed, as far as it can be.
    #[cfg(windows)]
    Rested,
}

static EXTERNAL_EVENTS: Mutex<Option<UnboundedReceiver<External>>> = Mutex::new(None);

fn main() -> iced::Result {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if apochromatic::rest::heap::enabled() {
        // Keep large previews individually releasable. Left to itself, glibc
        // raises this threshold after the first large pictures. A 510 × 510
        // RGBA page tile still fits in the heap for reuse while paging.
        #[allow(unsafe_code)]
        // SAFETY: integer arguments only, once at startup before any workers.
        // A rejected hint leaves glibc's normal allocation policy in place.
        unsafe {
            libc::mallopt(libc::M_MMAP_THRESHOLD, 1024 * 1024);
        }
    }
    apochromatic::startup::listen();
    apochromatic::startup::mark("main started");
    #[cfg(windows)]
    if let Some(folder) = apochromatic_store::paths::hidden_run()
        && !(folder.is_absolute() && folder.is_dir())
    {
        eprintln!(
            "Apochromatic: {} must name a folder",
            apochromatic_store::paths::HIDDEN
        );
        std::process::exit(2);
    }
    #[cfg(windows)]
    attach_console();
    // The input language Windows keeps for this thread, where iced runs.
    #[cfg(windows)]
    apochromatic::input::remember_interface_thread();
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut options_done = false;
    #[cfg(windows)]
    let mut follows = None;
    #[cfg(not(windows))]
    let in_tray = false;
    for argument in std::env::args_os().skip(1) {
        if !options_done {
            match argument.to_str() {
                Some("-h" | "--help") => {
                    println!("{}", apochromatic::fl!("usage-help"));
                    return Ok(());
                }
                Some("-V" | "--version") => {
                    let build = if apochromatic_store::paths::PRODUCTION {
                        concat!(" (", env!("APOCHROMATIC_COMMIT"), ")")
                    } else {
                        concat!(
                            " (dev build, ",
                            env!("APOCHROMATIC_COMMIT"),
                            ", ",
                            env!("APOCHROMATIC_BUILT"),
                            " UTC)"
                        )
                    };
                    println!("Apochromatic {}{build}", env!("CARGO_PKG_VERSION"));
                    return Ok(());
                }
                // In place of the process that started this one.
                #[cfg(windows)]
                Some(option) if let Some(process) = apochromatic::successor::asked(option) => {
                    follows = Some(process);
                    continue;
                }
                Some("--") => {
                    options_done = true;
                    continue;
                }
                Some(option) if option.starts_with('-') && option.len() > 1 => {
                    eprintln!(
                        "Apochromatic: unknown option {option}\n\n{}\n",
                        apochromatic::fl!("usage-help")
                    );
                    std::process::exit(2);
                }
                _ => {}
            }
        }
        paths.push(PathBuf::from(argument));
    }
    apochromatic::font_index::keep();
    let (sender, receiver) = mpsc::unbounded();

    #[cfg(unix)]
    if let Some(socket) =
        apochromatic_store::paths::runtime_dir().map(|dir| dir.join(instance::SOCKET_NAME))
    {
        match instance::claim_or_forward(&socket, &paths) {
            Ok(Role::Forwarded) => return Ok(()),
            Ok(Role::Primary(listener)) => {
                let files = sender.clone();
                listener.spawn(move |paths| send(&files, External::OpenPaths(paths)));
            }
            Err(error) => eprintln!("Apochromatic: running without single instance: {error}"),
        }
    }

    #[cfg(windows)]
    let in_tray = follows.is_some();
    #[cfg(windows)]
    let role = if let Some(process) = follows {
        apochromatic::successor::wait_for(process);
        match instance::claim(&instance::pipe_name()) {
            Ok(Some(listener)) => Ok(Role::Primary(listener)),
            // Another launch was sooner, and is the app now. Without the
            // pipe a second app would open for the next file.
            Ok(None) | Err(_) => return Ok(()),
        }
    } else {
        instance::claim_or_forward(&instance::pipe_name(), &paths)
    };
    #[cfg(windows)]
    match role {
        Ok(Role::Forwarded) => return Ok(()),
        Ok(Role::Primary(listener)) => {
            let files = sender.clone();
            listener.spawn(move |paths| {
                !apochromatic::successor::leaving()
                    && files.unbounded_send(External::OpenPaths(paths)).is_ok()
            });
        }
        Err(error) => eprintln!("Apochromatic: running without single instance: {error}"),
    }

    #[cfg(windows)]
    {
        let tray = sender.clone();
        apochromatic::tray::set_handler(move |event| send(&tray, External::Tray(event)));
        let rest = sender.clone();
        apochromatic::rest::set_handler(move || send(&rest, External::Rested));
    }

    // Files Finder and the Dock hand the app, which macOS sends to the
    // running Apochromatic instead of starting another.
    #[cfg(target_os = "macos")]
    {
        let files = sender.clone();
        winit::platform::open_files::set_handler(move |paths| {
            send(&files, External::OpenPaths(paths))
        });
        let menu = sender.clone();
        apochromatic::menu_macos::set_handler(move |action| send(&menu, External::Menu(action)));
    }

    // Aside, as a file may be on a drive that takes long to answer. One that
    // is opened meanwhile is seen to first.
    #[cfg(any(windows, target_os = "linux"))]
    std::thread::spawn(|| apochromatic_store::journal::recover(None));

    apochromatic::startup::mark("instance claimed");
    apochromatic::startup::load_fonts(!paths.is_empty());
    let omarchy_dir = omarchy::current_theme_dir();
    if let Some(dir) = omarchy_dir.clone() {
        let sender = sender.clone();
        omarchy::watch(dir, move || send(&sender, External::OmarchyThemeChanged));
    }
    {
        let sender = sender.clone();
        apochromatic::dnd::set_accepted_mimes(apochromatic::drag::accepted_types());
        apochromatic::dnd::set_drag_handler(move |event| send(&sender, External::Drag(event)));
    }
    *EXTERNAL_EVENTS.lock().unwrap() = Some(receiver);

    iced::daemon(
        move || app::Apochromatic::boot(paths.clone(), in_tray, omarchy_dir.clone()),
        app::Apochromatic::update,
        app::Apochromatic::view,
    )
    .settings(iced::Settings {
        fonts: ui::font::files()
            .chain([std::borrow::Cow::Borrowed(
                apochromatic::pdf::signature::FONT_FILE,
            )])
            .chain([std::borrow::Cow::Borrowed(
                include_bytes!("../assets/DMSerifDisplay-Regular.ttf").as_slice(),
            )])
            .chain([std::borrow::Cow::Borrowed(
                include_bytes!("../assets/fonts/PatrickHand-Regular.ttf").as_slice(),
            )])
            .collect(),
        default_font: ui::font::TEXT,
        default_text_size: ui::font::DEFAULT_SIZE.into(),
        antialiasing: true,
        ..iced::Settings::default()
    })
    .title(app::Apochromatic::title)
    .theme(app::Apochromatic::theme)
    .subscription(app::Apochromatic::subscription)
    .executor::<apochromatic::startup::Executor>()
    .run()
}

/// Writes `--help` and `--version` output to the terminal Apochromatic was started
/// from: an app without a console window has nowhere else to print.
#[cfg(windows)]
#[allow(unsafe_code)]
fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: takes no pointers; fails harmlessly when there is no parent
    // console or one is already attached.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn send(sender: &UnboundedSender<External>, event: External) {
    let _ = sender.unbounded_send(event);
}

/// Hands the receiver to the subscription once.
fn external_events() -> impl iced::futures::Stream<Item = External> {
    let receiver = EXTERNAL_EVENTS.lock().unwrap().take();
    iced::futures::StreamExt::flatten(iced::futures::stream::iter(receiver))
}
