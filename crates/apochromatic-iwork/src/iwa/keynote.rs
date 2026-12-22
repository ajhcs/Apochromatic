//! Presentations (the `KN` messages).

use std::collections::HashSet;

use super::{Reader, look};
use crate::model::{Drawable, Fill, Slide};
use crate::wire::Msg;

const MAX_SLIDES: usize = 20_000;

/// The slides of a presentation, each read when asked for.
pub struct Deck {
    reader: Reader,
    pub size: (f32, f32),
    slides: Vec<u64>,
}

impl Deck {
    pub fn open(reader: Reader) -> Option<Self> {
        let document = reader.objects.get(1)?;
        let show = reader.objects.of(document.msg().id(2), &[2])?;
        let show = show.msg();
        let size = look::point(show.msg(4));
        let tree = show.msg(3);
        let mut slides = Vec::new();
        // Older files keep slides as a tree of indented ones, newer ones as
        // a list.
        let mut nodes: Vec<u64> = tree.ids(2).collect();
        nodes.extend(tree.id(1).filter(|_| nodes.is_empty()));
        nodes.reverse();
        let mut seen = HashSet::new();
        while let Some(id) = nodes.pop() {
            let Some(node) = reader.objects.of(Some(id), &[4]) else {
                continue;
            };
            if !seen.insert(id) || slides.len() >= MAX_SLIDES {
                continue;
            }
            slides.extend(node.msg().id(2));
            let children: Vec<u64> = node.msg().ids(1).collect();
            nodes.extend(children.into_iter().rev());
        }
        Some(Self {
            reader,
            size: if size.x > 1.0 && size.y > 1.0 {
                (size.x.min(20_000.0), size.y.min(20_000.0))
            } else {
                (1024.0, 768.0)
            },
            slides,
        })
    }

    pub fn count(&self) -> usize {
        self.slides.len()
    }

    pub fn title(&self, index: usize) -> Option<String> {
        let reader = &self.reader;
        let slide = reader.objects.of(self.slides.get(index).copied(), &[5])?;
        let title = reader.objects.of(slide.msg().id(5), &[7])?;
        let shape = title.msg().msg(1);
        let story = reader.story(shape.id(4).or_else(|| shape.id(2)), 1);
        Some(story.plain()).filter(|title| !title.is_empty())
    }

    pub fn slide(&self, index: usize) -> Option<Slide> {
        let reader = &self.reader;
        let object = reader.objects.of(self.slides.get(index).copied(), &[5])?;
        let slide = object.msg();
        let master = reader.objects.of(slide.id(17), &[5]);
        let mut fill = Fill::None;
        let mut items = Vec::new();
        if let Some(master) = &master {
            let master = master.msg();
            fill = reader.slide_fill(master.id(1)).unwrap_or(fill);
            // What a master holds for slides to fill in is not shown.
            let mut skip: HashSet<u64> = [5, 6, 20, 30]
                .into_iter()
                .filter_map(|field| master.id(field))
                .collect();
            skip.extend(master.all(28).filter_map(|tagged| tagged.id(2)));
            reader.items(master, &skip, &mut items);
        }
        fill = reader.slide_fill(slide.id(1)).unwrap_or(fill);
        reader.items(slide, &HashSet::new(), &mut items);
        Some(Slide { fill, items })
    }
}

impl Reader {
    fn slide_fill(&self, style: Option<u64>) -> Option<Fill> {
        self.chain(style, &[1])
            .iter()
            .rev()
            .find_map(|object| object.msg().msg(11).get(1).map(|fill| self.fill(fill)))
    }

    /// The things on a slide or master, from back to front.
    fn items(&self, slide: Msg<'_>, skip: &HashSet<u64>, items: &mut Vec<Drawable>) {
        let mut order: Vec<u64> = slide.ids(42).collect();
        if order.is_empty() {
            order = slide.ids(7).collect();
            for placeholder in [6, 5].into_iter().filter_map(|field| slide.id(field)) {
                if !order.contains(&placeholder) {
                    order.insert(0, placeholder);
                }
            }
        }
        let wanted = order.into_iter().filter(|id| !skip.contains(id));
        items.extend(wanted.filter_map(|id| self.drawable(Some(id), 0)));
    }
}
