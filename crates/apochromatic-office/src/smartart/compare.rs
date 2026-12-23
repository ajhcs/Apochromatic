//! Measures the layout engine against PowerPoint: every diagram that has a
//! saved drawing is also laid out from its definition, and the two compared.
//!
//! `SMARTART_DECKS=list.txt cargo test -p apochromatic-office --release -- --ignored
//! --nocapture saved_drawings`, where the list holds one deck path a line.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::time::Instant;

use crate::package::{self, Node, child};

struct Pair {
    saved: String,
    made: Option<String>,
    millis: f32,
}

thread_local! {
    static PAIRS: RefCell<Option<Vec<Pair>>> = const { RefCell::new(None) };
}

/// Called by the slide code for a diagram with a saved drawing.
pub fn record(saved: &str, make: impl FnOnce() -> Option<String>) {
    if PAIRS.with_borrow(Option::is_none) {
        return;
    }
    let start = Instant::now();
    let made = make();
    let millis = start.elapsed().as_secs_f32() * 1000.0;
    let saved = saved.to_string();
    PAIRS.with_borrow_mut(|pairs| {
        if let Some(pairs) = pairs {
            pairs.push(Pair {
                saved,
                made,
                millis,
            });
        }
    });
}

struct Drawn {
    key: (String, String),
    /// Edges: left, top, right, bottom.
    edges: [f32; 4],
    words: Option<[f32; 4]>,
    size: Option<f32>,
}

fn edges(xfrm: Node<'_>) -> Option<[f32; 4]> {
    let (off, ext) = (child(xfrm, "off")?, child(xfrm, "ext")?);
    let n = |node: Node<'_>, name: &str| node.attribute(name)?.parse::<f32>().ok();
    let (x, y) = (n(off, "x")?, n(off, "y")?);
    Some([x, y, x + n(ext, "cx")?, y + n(ext, "cy")?])
}

fn shapes(xml: &str) -> Vec<Drawn> {
    let Some(document) = package::parse(xml) else {
        return Vec::new();
    };
    let list = document
        .descendants()
        .filter(|n| n.tag_name().name() == "sp");
    list.filter_map(|sp| {
        let properties = child(sp, "spPr")?;
        let words: String = child(sp, "txBody")
            .into_iter()
            .flat_map(|b| b.descendants())
            .filter(|n| n.tag_name().name() == "t")
            .filter_map(|n| n.text())
            .collect();
        let size = (!words.trim().is_empty())
            .then(|| {
                child(sp, "txBody")?
                    .descendants()
                    .find_map(|n| n.attribute("sz")?.parse::<f32>().ok())
            })
            .flatten();
        let kind = child(properties, "prstGeom")
            .and_then(|g| g.attribute("prst"))
            .unwrap_or("custom");
        let words_box = child(sp, "txXfrm").and_then(edges);
        Some(Drawn {
            edges: edges(child(properties, "xfrm")?)?,
            words: size.is_some().then_some(words_box).flatten(),
            key: (kind.to_string(), words.split_whitespace().collect()),
            size,
        })
    })
    .collect()
}

fn distance(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum::<f32>() / 4.0
}

/// Totals of one or more diagrams.
#[derive(Default, Clone, Copy)]
struct Score {
    diagrams: usize,
    shapes: f32,
    /// Shapes only one of the two has.
    odd: f32,
    place: f32,
    texts: f32,
    size: f32,
    boxes: f32,
    boxed: f32,
}

impl Score {
    fn of(pair: &Pair) -> Self {
        let saved = shapes(&pair.saved);
        let mut made = shapes(pair.made.as_deref().unwrap_or_default());
        let far = |i: usize| saved.iter().map(|s| s.edges[i]).fold(1.0, f32::max);
        let whole = far(2).max(far(3));
        let mut score = Self {
            diagrams: 1,
            ..Self::default()
        };
        for shape in &saved {
            score.shapes += 1.0;
            let near = |same_kind: bool| {
                made.iter()
                    .enumerate()
                    .filter(|(_, m)| m.key.1 == shape.key.1)
                    .filter(|(_, m)| !same_kind || m.key.0 == shape.key.0)
                    .min_by(|(_, a), (_, b)| {
                        distance(&a.edges, &shape.edges)
                            .total_cmp(&distance(&b.edges, &shape.edges))
                    })
                    .map(|(i, _)| i)
            };
            let Some(at) = near(true).or_else(|| near(false)) else {
                score.odd += 1.0;
                score.place += 1.0;
                continue;
            };
            let found = made.swap_remove(at);
            score.place += (distance(&found.edges, &shape.edges) / whole).min(1.0);
            if let (Some(have), Some(want)) = (found.size, shape.size) {
                score.texts += 1.0;
                score.size += (have - want).abs() / want;
            }
            if let Some(want) = shape.words {
                score.boxes += 1.0;
                let have = found.words.unwrap_or(found.edges);
                score.boxed += (distance(&have, &want) / whole).min(1.0);
            }
        }
        score.odd += made.len() as f32;
        score
    }

    fn add(&mut self, other: &Self) {
        self.diagrams += other.diagrams;
        self.shapes += other.shapes;
        self.odd += other.odd;
        self.place += other.place;
        self.texts += other.texts;
        self.size += other.size;
        self.boxes += other.boxes;
        self.boxed += other.boxed;
    }

    fn line(&self) -> String {
        let share = |sum: f32, count: f32| 100.0 * sum / count.max(1.0);
        format!(
            "{:3} diagrams {:4} shapes {:3} odd  place {:5.1}%  text size {:5.1}%  text box {:5.1}%",
            self.diagrams,
            self.shapes,
            self.odd,
            share(self.place, self.shapes),
            share(self.size, self.texts),
            share(self.boxed, self.boxes),
        )
    }
}

fn layout_name(pair: &Pair) -> String {
    let text = pair.made.as_deref().unwrap_or("not drawn");
    text.split("<!--layout ")
        .nth(1)
        .and_then(|rest| rest.split("-->").next())
        .unwrap_or(text.get(..9).unwrap_or("?"))
        .to_string()
}

#[test]
#[ignore = "needs a list of decks"]
fn saved_drawings_match_the_layout() {
    let Ok(list) = std::env::var("SMARTART_DECKS") else {
        return;
    };
    let decks = std::fs::read_to_string(list).expect("the list of decks");
    let book = apochromatic_fonts::FontBook::system(None);
    let mut layouts: BTreeMap<String, Score> = BTreeMap::new();
    let mut all = Score::default();
    for (number, path) in decks.lines().enumerate() {
        let Ok(bytes) = std::fs::read(path.trim()) else {
            continue;
        };
        let Ok(deck) = crate::Presentation::open(bytes, book.clone()) else {
            continue;
        };
        for slide in 0..deck.slide_count() {
            PAIRS.set(Some(Vec::new()));
            let _ = deck.slide(slide);
            for pair in PAIRS.take().unwrap_or_default() {
                let (score, name) = (Score::of(&pair), layout_name(&pair));
                let at = format!("{number}:{}", slide + 1);
                if let Ok(folder) = std::env::var("SMARTART_OUT") {
                    let file = format!("{folder}/{number}_{}_{name}", slide + 1);
                    let _ = std::fs::write(format!("{file}.saved.xml"), &pair.saved);
                    let _ = std::fs::write(
                        format!("{file}.made.xml"),
                        pair.made.as_deref().unwrap_or_default(),
                    );
                }
                println!("{at:8} {name:28} {} {:5.1} ms", score.line(), pair.millis);
                layouts.entry(name).or_default().add(&score);
                all.add(&score);
            }
        }
    }
    for (name, score) in &layouts {
        println!("{name:37} {}", score.line());
    }
    println!("{:37} {}", "all", all.line());
}
