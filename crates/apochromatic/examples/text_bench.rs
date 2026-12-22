//! Times a text window: the file read and parsed, the first screen, scrolling and typing.
//! Usage: cargo run --release -p apochromatic --example text_bench -- <file> [--png <folder>] [--contents] [--at <pixels>]... [--link <#name>]...

use std::path::PathBuf;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use apochromatic::filetype::{self, FileKind};
use apochromatic::markdown::{Editing, Kind, MarkdownWindow, Message};
use apochromatic::ui::{self, source_editor};
use iced::advanced::clipboard;
use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::{Operation, operation::Outcome};
use iced::futures::{Stream, executor::block_on};
use iced::mouse::{self, Cursor, ScrollDelta};
use iced::widget::text_editor::{Action, Edit};
use iced::{Event, Point, Size, Task, window};
use iced_runtime::{Action as RuntimeAction, UserInterface, user_interface::Cache};

const SIZE: Size = Size::new(1000.0, 1000.0);

type Actions = Pin<Box<dyn Stream<Item = RuntimeAction<Message>>>>;

struct Bench {
    running: Vec<Actions>,
    /// How many times the file, or its start, arrived.
    arrived: usize,
    window: MarkdownWindow,
    cache: Option<Cache>,
    renderer: iced::Renderer,
    theme: iced::Theme,
}

impl Bench {
    /// Runs one frame with `events` before it, and what they ask for after it.
    fn frame(&mut self, mut events: Vec<Event>) -> f64 {
        let start = Instant::now();
        events.push(Event::Window(
            window::Event::RedrawRequested(Instant::now()),
        ));
        let mut messages = Vec::new();
        let mut interface = UserInterface::build(
            self.window.view(&self.theme),
            SIZE,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let cursor = Cursor::Available(Point::new(500.0, 500.0));
        let _ = interface.update(
            &events,
            cursor,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut messages,
        );
        interface.draw(
            &mut self.renderer,
            &self.theme,
            &Style {
                text_color: ui::Scheme::of(&self.theme).on_surface,
            },
            cursor,
        );
        self.cache = Some(interface.into_cache());
        for message in messages {
            let task = self.window.update(message);
            self.settle(task);
        }
        start.elapsed().as_secs_f64() * 1000.0
    }

    fn settle(&mut self, task: Task<Message>) {
        if let Some(stream) = iced_runtime::task::into_stream(task) {
            self.running.push(Box::pin(stream));
        }
    }

    /// Takes in what the tasks send for `time`, or until `done`.
    fn pump(&mut self, time: Duration, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while start.elapsed() < time && !done(self) {
            let mut sent = Vec::new();
            self.running.retain_mut(|stream| {
                loop {
                    let mut context = Context::from_waker(Waker::noop());
                    match stream.as_mut().poll_next(&mut context) {
                        Poll::Ready(Some(action)) => sent.push(action),
                        Poll::Ready(None) => return false,
                        Poll::Pending => return true,
                    }
                }
            });
            if sent.is_empty() {
                std::thread::sleep(Duration::from_micros(200));
            }
            for action in sent {
                match action {
                    RuntimeAction::Output(message) => {
                        self.arrived += usize::from(matches!(message, Message::Loaded(_)));
                        if let Message::Loaded(Err(error)) = &message {
                            println!("{error}");
                        }
                        let task = self.window.update(message);
                        self.settle(task);
                    }
                    RuntimeAction::Widget(operation) => self.operate(operation),
                    _ => {}
                }
            }
        }
    }

    fn operate(&mut self, operation: Box<dyn Operation>) {
        let mut interface = UserInterface::build(
            self.window.view(&self.theme),
            SIZE,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let mut next = Some(operation);
        while let Some(mut operation) = next.take() {
            interface.operate(&self.renderer, operation.as_mut());
            if let Outcome::Chain(chained) = operation.finish() {
                next = Some(chained);
            }
        }
        self.cache = Some(interface.into_cache());
    }

    fn picture(&mut self, path: PathBuf) {
        let mut interface = UserInterface::build(
            self.window.view(&self.theme),
            SIZE,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let scheme = ui::Scheme::of(&self.theme);
        interface.draw(
            &mut self.renderer,
            &self.theme,
            &Style {
                text_color: scheme.on_surface,
            },
            Cursor::Unavailable,
        );
        let pixels = self
            .renderer
            .screenshot(Size::new(1000, 1000), 1.0, scheme.surface);
        self.cache = Some(interface.into_cache());
        image::save_buffer(path, &pixels, 1000, 1000, image::ColorType::Rgba8).expect("picture");
    }
}

fn median(mut times: Vec<f64>) -> (f64, f64) {
    times.sort_by(f64::total_cmp);
    (times[times.len() / 2], times[times.len() - 1])
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let path = PathBuf::from(arguments.next().expect("a file"));
    let mut folder = None;
    let mut places = Vec::new();
    let mut links = Vec::new();
    let mut contents = false;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--png" => folder = arguments.next().map(PathBuf::from),
            "--link" => links.extend(arguments.next()),
            "--contents" => contents = true,
            "--at" => places.extend(arguments.next().and_then(|at| at.parse::<f32>().ok())),
            _ => {}
        }
    }
    for bytes in ui::font::files() {
        iced::advanced::graphics::text::font_system()
            .write()
            .unwrap()
            .load_font(bytes);
    }
    let mut renderer = block_on(iced::Renderer::new(
        ui::font::TEXT,
        ui::font::DEFAULT_SIZE.into(),
        Some("tiny-skia"),
    ))
    .expect("renderer");
    let theme = ui::scheme::theme(
        "bench".to_owned(),
        iced::Color::from_rgb8(60, 100, 200),
        false,
    );
    // The font system and the toolbar's symbols are warm by the time a file opens.
    {
        let (window, _) = MarkdownWindow::open("empty.txt".into(), Kind::Text, Editing::default());
        let _ = UserInterface::build(window.view(&theme), SIZE, Cache::default(), &mut renderer);
    }
    let kind = match filetype::detect_path(&path).expect("read") {
        Some(FileKind::Markdown) => Kind::Markdown,
        Some(FileKind::Rst) => Kind::Rst,
        Some(FileKind::Asciidoc) => Kind::Asciidoc,
        Some(FileKind::Tex) => Kind::Tex,
        _ => Kind::Text,
    };
    let bytes = std::fs::metadata(&path).unwrap().len() as f64;
    let before = peak();

    let start = Instant::now();
    let (window, task) = MarkdownWindow::open(path.clone(), kind, Editing::default());
    let mut bench = Bench {
        running: Vec::new(),
        arrived: 0,
        window,
        cache: None,
        renderer,
        theme,
    };
    bench.settle(task);
    bench.pump(Duration::from_secs(120), |bench| bench.arrived > 0);
    let loaded = start.elapsed().as_secs_f64() * 1000.0;
    bench.frame(Vec::new());
    let first = start.elapsed().as_secs_f64() * 1000.0;
    // A long document's start comes first, and then all of it.
    let long = bytes >= 256.0 * 1024.0;
    let parts = if long { 2 } else { 1 };
    bench.pump(Duration::from_secs(120), |bench| bench.arrived >= parts);
    let complete = start.elapsed().as_secs_f64() * 1000.0;
    let whole = bench.frame(Vec::new());
    let after_first = peak();
    let idle = median((0..20).map(|_| bench.frame(Vec::new())).collect());
    let wheel = |y: f32| {
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Pixels { x: 0.0, y },
        })
    };
    if let Some(folder) = &folder {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if contents {
            let _ = bench.window.update(Message::ToggleContents);
        }
        for _ in 0..5 {
            bench.pump(Duration::from_millis(100), |_| false);
            bench.frame(Vec::new());
        }
        bench.picture(folder.join(format!("{name} 0.png")));
        let mut at = 0.0;
        for place in places {
            bench.frame(vec![wheel(at - place)]);
            at = place;
            for _ in 0..5 {
                bench.pump(Duration::from_millis(30), |_| false);
                bench.frame(Vec::new());
            }
            bench.picture(folder.join(format!("{name} {place}.png")));
        }
        for link in links {
            let task = bench.window.update(Message::LinkClicked(link.clone()));
            bench.settle(task);
            for _ in 0..5 {
                bench.pump(Duration::from_millis(50), |_| false);
                bench.frame(Vec::new());
            }
            let link: String = link.chars().filter(|c| c.is_alphanumeric()).collect();
            bench.picture(folder.join(format!("{name} {link}.png")));
        }
        bench.frame(vec![wheel(1.0e7)]);
    }
    let scroll = median((0..200).map(|_| bench.frame(vec![wheel(-200.0)])).collect());
    let far = bench.frame(vec![wheel(-1.0e7)]);
    let end = bench.frame(Vec::new());
    if kind != Kind::Text && kind != Kind::Tex {
        let _ = bench.window.update(Message::ToggleSource);
        bench.frame(Vec::new());
    }
    let typing = median(
        (0..20)
            .map(|_| {
                let start = Instant::now();
                let task = bench
                    .window
                    .update(Message::Source(source_editor::Message::Action(
                        Action::Edit(Edit::Insert('x')),
                    )));
                bench.frame(Vec::new());
                let took = start.elapsed().as_secs_f64() * 1000.0;
                bench.settle(task);
                took
            })
            .collect(),
    );
    println!(
        "{}: loaded {loaded:.1} first {first:.1} whole {complete:.1}+{whole:.1} idle {:.1}/{:.1} scroll {:.1}/{:.1} to end {far:.1}+{end:.1} typing {:.1}/{:.1} ms; memory after first {:.0} MB ({:.1}x), at end {:.0} MB",
        path.file_name().unwrap().to_string_lossy(),
        idle.0,
        idle.1,
        scroll.0,
        scroll.1,
        typing.0,
        typing.1,
        (after_first - before) / 1e6,
        (after_first - before) / bytes,
        (peak() - before) / 1e6,
    );
}

/// The most memory the process has held, in bytes.
fn peak() -> f64 {
    let id = std::process::id();
    let output = if cfg!(windows) {
        std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {id}).PeakWorkingSet64"),
            ])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        std::fs::read_to_string("/proc/self/status").map(|status| {
            let line = status.lines().find(|line| line.starts_with("VmHWM"));
            let digits = line.unwrap_or_default().chars();
            digits.filter(char::is_ascii_digit).collect::<String>() + "000"
        })
    };
    output
        .ok()
        .and_then(|bytes| bytes.parse().ok())
        .unwrap_or_default()
}
