//! Code blocks highlighted in colors that suit the window's light or dark theme, on a thread of their own: a block shows
//! plain until its colors come.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::mpsc;

use iced::futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use iced::highlighter::{self, Stream};
use iced::widget::markdown::Uri;
use iced::widget::text::Span;
use iced::{Color, Font};

/// More code than this in one block stays plain.
const LONGEST: usize = 2 * 1024 * 1024;
/// A line longer than this, as in packed scripts, leaves its block plain.
const LONGEST_LINE: usize = 10_000;
/// The colors kept, as bytes of code, before the oldest are let go.
const KEPT: usize = 4 * 1024 * 1024;

/// A piece of a line of one look.
#[derive(Debug, Clone)]
struct Piece {
    range: Range<u32>,
    color: Option<Color>,
    font: Option<Font>,
}

/// The pieces of each line of a block.
#[derive(Debug, Clone, Default)]
pub struct Colors(Vec<Box<[Piece]>>);

struct Job {
    key: u64,
    language: String,
    code: String,
    dark: bool,
}

/// Highlighted code blocks, by theme, language and code.
pub struct Highlights {
    blocks: RefCell<HashMap<u64, Option<Rc<Colors>>>>,
    kept: RefCell<usize>,
    worker: RefCell<Option<mpsc::Sender<Job>>>,
    done: UnboundedSender<(u64, Colors)>,
}

impl Highlights {
    /// The colors that are ready come from the receiver, and go to [`Highlights::ready`].
    pub fn new() -> (Self, UnboundedReceiver<(u64, Colors)>) {
        let (done, ready) = unbounded();
        let highlights = Self {
            blocks: RefCell::default(),
            kept: RefCell::default(),
            worker: RefCell::default(),
            done,
        };
        (highlights, ready)
    }

    pub fn ready(&self, key: u64, colors: Colors) {
        self.blocks.borrow_mut().insert(key, Some(Rc::new(colors)));
    }

    /// The colors of a block, or none while they are worked out. With `wait`, as for a printout, they are worked out now.
    pub fn of<'c>(
        &self,
        language: Option<&str>,
        lines: impl Iterator<Item = &'c str> + Clone,
        dark: bool,
        wait: bool,
    ) -> Option<Rc<Colors>> {
        let mut hasher = DefaultHasher::new();
        (dark, language).hash(&mut hasher);
        let mut length = 0;
        for line in lines.clone() {
            length += line.len() + 1;
            if length > LONGEST || line.len() > LONGEST_LINE {
                return None;
            }
            line.hash(&mut hasher);
        }
        // Text with no language has no colors.
        let language = language?;
        let key = hasher.finish();
        let known = self.blocks.borrow().get(&key).cloned();
        if let Some(known) = known
            && (known.is_some() || !wait)
        {
            return known;
        }
        if wait {
            let colors = Rc::new(highlight(language, lines, dark));
            self.blocks.borrow_mut().insert(key, Some(colors.clone()));
            return Some(colors);
        }
        if *self.kept.borrow() > KEPT {
            self.blocks.borrow_mut().clear();
            self.kept.replace(0);
        }
        *self.kept.borrow_mut() += length;
        self.blocks.borrow_mut().insert(key, None);
        let mut code = String::with_capacity(length);
        for line in lines {
            code.push_str(line);
            code.push('\n');
        }
        let job = Job {
            key,
            language: language.to_owned(),
            code,
            dark,
        };
        let mut worker = self.worker.borrow_mut();
        let sender = worker.get_or_insert_with(|| {
            let (sender, jobs) = mpsc::channel::<Job>();
            let done = self.done.clone();
            let run = move || {
                for job in jobs {
                    let colors = highlight(&job.language, job.code.lines(), job.dark);
                    if done.unbounded_send((job.key, colors)).is_err() {
                        break;
                    }
                }
            };
            // Without a thread the code stays plain.
            let _ = std::thread::Builder::new()
                .name("Apochromatic-highlight".into())
                .spawn(run);
            sender
        });
        let _ = sender.send(job);
        None
    }
}

impl Colors {
    /// Line `number` of the block, which reads `text`, as spans.
    pub fn spans(&self, number: usize, text: &str) -> Option<Vec<Span<'static, Uri>>> {
        let pieces = self.0.get(number)?;
        pieces
            .iter()
            .map(|piece| {
                let text = text.get(piece.range.start as usize..piece.range.end as usize)?;
                let mut span = Span::new(text.to_owned());
                span.color = piece.color;
                span.font = piece.font;
                Some(span)
            })
            .collect()
    }
}

fn highlight<'c>(language: &str, lines: impl Iterator<Item = &'c str>, dark: bool) -> Colors {
    let mut stream = Stream::new(&highlighter::Settings {
        theme: if dark {
            highlighter::Theme::Base16Ocean
        } else {
            highlighter::Theme::InspiredGitHub
        },
        token: language.split(',').next().unwrap_or("txt").to_owned(),
    });
    let lines = lines.map(|line| {
        let pieces = stream
            .highlight_line(line)
            .map(|(range, highlight)| Piece {
                range: range.start as u32..range.end as u32,
                color: highlight.color(),
                font: highlight.font(),
            })
            .collect();
        stream.commit();
        pieces
    });
    Colors(lines.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::futures::StreamExt;

    const CODE: &str = "fn main() {\n    println!(\"hi\");\n}";

    #[test]
    fn keeps_every_character_of_each_line() {
        let (highlights, _ready) = Highlights::new();
        for dark in [false, true] {
            let colors = highlights
                .of(Some("rust"), CODE.lines(), dark, true)
                .unwrap();
            for (number, line) in CODE.lines().enumerate() {
                let spans = colors.spans(number, line).unwrap();
                let text: String = spans.iter().map(|span| span.text.as_ref()).collect();
                assert_eq!(text, line);
            }
        }
    }

    #[test]
    fn colors_come_later_and_differ_between_themes() {
        let (highlights, mut ready) = Highlights::new();
        let mut color = |dark| {
            let of = || highlights.of(Some("rust"), CODE.lines(), dark, false);
            assert!(of().is_none());
            assert!(of().is_none(), "asked for only once");
            let (key, colors) = iced::futures::executor::block_on(ready.next()).unwrap();
            highlights.ready(key, colors);
            of().unwrap().spans(0, "fn main() {").unwrap()[0].color
        };
        assert_ne!(color(false), color(true));
    }
}
