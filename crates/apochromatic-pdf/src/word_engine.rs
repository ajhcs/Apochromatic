//! Word documents as documents: each page is laid out when it is first
//! shown, and the rest of the layout goes on in the background.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use apochromatic_office::{Document as Word, Goto, Properties};

use crate::engine::{Document, Error, Growth, Link, LinkTarget, OutlineItem, Result};
use crate::geometry::{Point, Rect};
use crate::made_pages::{MadeDocument, MadePage, PageSource, guard};

/// How long one call of [`PageSource::grow`] lays out.
const STEP: Duration = Duration::from_millis(4);
const DEFAULT_SIZE: (f32, f32) = (612.0, 792.0);

struct WordSource {
    document: Word,
}

impl PageSource for WordSource {
    fn format(&self) -> &str {
        "Word"
    }

    /// Only pages whose start is known, which no later text changes.
    fn count(&self) -> usize {
        self.document.pages_found()
    }

    fn size(&self, page: usize) -> (f32, f32) {
        self.document.page_size(page).unwrap_or(DEFAULT_SIZE)
    }

    fn page(&self, page: usize) -> apochromatic_office::Result<MadePage> {
        let made = self.document.page(page)?;
        Ok(MadePage {
            pdf: made.pdf,
            links: links(&made.links),
            settled: made.settled,
        })
    }

    fn pdf(&self, pages: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
        self.document.pdf(pages)
    }

    fn properties(&self) -> Properties {
        self.document.properties()
    }

    fn outline(&self) -> Vec<OutlineItem> {
        outline(
            self.document
                .outline()
                .into_iter()
                .map(|heading| (heading.level, heading.title, heading.page)),
        )
    }

    fn grow(&mut self) -> Growth {
        let cancel = AtomicBool::new(false);
        self.document.layout_step(&cancel, STEP);
        if self.document.is_complete() {
            Growth::Finished
        } else {
            Growth::More
        }
    }
}

/// The headings as a tree: each under the nearest heading above it of a
/// lower level.
fn outline(headings: impl Iterator<Item = (u8, String, usize)>) -> Vec<OutlineItem> {
    let mut roots: Vec<OutlineItem> = Vec::new();
    // The open items from the outermost down, with their levels.
    let mut open: Vec<u8> = Vec::new();
    for (level, title, page) in headings {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            continue;
        }
        let item = OutlineItem {
            title,
            target: Some(LinkTarget::Page {
                index: page,
                point: None,
            }),
            children: Vec::new(),
        };
        while open.last().is_some_and(|last| *last >= level) {
            open.pop();
        }
        push_at(&mut roots, open.len(), item);
        open.push(level);
    }
    roots
}

/// Adds `item` as the last child, `depth` levels down the last children.
fn push_at(list: &mut Vec<OutlineItem>, depth: usize, item: OutlineItem) {
    match list.last_mut() {
        Some(parent) if depth > 0 => push_at(&mut parent.children, depth - 1, item),
        _ => list.push(item),
    }
}

fn links(links: &[apochromatic_office::DocLink]) -> Vec<Link> {
    links
        .iter()
        .filter_map(|link| {
            let area = link.area;
            let finite = [area.x, area.y, area.width, area.height]
                .iter()
                .all(|value| value.is_finite());
            if !finite {
                return None;
            }
            let target = match &link.target {
                Goto::Address(address) => LinkTarget::Uri(address.clone()),
                Goto::Page(index, y) => LinkTarget::Page {
                    index: *index,
                    point: y.is_finite().then_some(Point { x: 0.0, y: *y }),
                },
            };
            Some(Link {
                bounds: Rect::new(area.x, area.y, area.x + area.width, area.y + area.height),
                target,
            })
        })
        .collect()
}

/// Opens `path` as a Word document, or returns `None` when it is not one.
pub(crate) fn open_word(path: &Path, head: &[u8]) -> Result<Option<Box<dyn Document>>> {
    if !head.starts_with(b"PK\x03\x04") {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
    if !guard(|| Word::recognizes(&bytes)).unwrap_or(false) {
        return Ok(None);
    }
    let opened = guard(|| Word::open(bytes, crate::fonts::book()))
        .ok_or_else(|| Error::Open("the document could not be read".into()))?;
    let document = opened.map_err(|error| Error::Open(error.to_string()))?;
    Ok(Some(Box::new(MadeDocument::new(WordSource { document })?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_nest_under_the_nearest_heading_above() {
        let headings = [
            (0, "One", 0),
            (1, "One A", 0),
            (1, "One B", 1),
            (0, "Two", 2),
            (2, "Deep", 2),
        ];
        let tree = outline(headings.into_iter().map(|(l, t, p)| (l, t.to_string(), p)));
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].children.len(), 2);
        assert_eq!(tree[1].children[0].title, "Deep");
    }

    #[test]
    fn links_that_are_not_finite_are_dropped() {
        let area = |x: f32| apochromatic_office::Rect {
            x,
            y: 1.0,
            width: 2.0,
            height: 3.0,
        };
        let made = links(&[
            apochromatic_office::DocLink {
                area: area(f32::NAN),
                target: Goto::Address("https://example.com".into()),
            },
            apochromatic_office::DocLink {
                area: area(5.0),
                target: Goto::Page(3, 40.0),
            },
        ]);
        assert_eq!(made.len(), 1);
        assert_eq!(
            made[0].target,
            LinkTarget::Page {
                index: 3,
                point: Some(Point { x: 0.0, y: 40.0 })
            }
        );
    }
}
