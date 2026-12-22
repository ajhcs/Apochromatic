//! Presentations as documents: each slide is a page.

use std::path::Path;

use apochromatic_office::{Presentation, Properties, Target};

use crate::engine::{Document, Error, Form, Link, LinkTarget, OutlineItem, Result};
use crate::geometry::Rect;
use crate::made_pages::{MadeDocument, MadePage, PageSource, guard};

impl PageSource for Presentation {
    fn format(&self) -> &str {
        "PowerPoint"
    }

    fn form(&self) -> Form {
        Form::Slides
    }

    fn count(&self) -> usize {
        self.slide_count()
    }

    fn size(&self, _page: usize) -> (f32, f32) {
        Presentation::size(self)
    }

    fn page(&self, page: usize) -> apochromatic_office::Result<MadePage> {
        let slide = self.slide(page)?;
        Ok(MadePage {
            pdf: slide.pdf,
            links: links(&slide.links, self.slide_count()),
            settled: true,
        })
    }

    fn pdf(&self, pages: &[usize]) -> apochromatic_office::Result<Vec<u8>> {
        Presentation::pdf(self, pages)
    }

    fn properties(&self) -> Properties {
        Presentation::properties(self)
    }

    /// The titled slides; empty when none has a title.
    fn outline(&self) -> Vec<OutlineItem> {
        outline((0..self.slide_count()).map(|slide| self.slide_title(slide)))
    }
}

fn outline(titles: impl Iterator<Item = Option<String>>) -> Vec<OutlineItem> {
    titles
        .enumerate()
        .filter_map(|(index, title)| {
            let title = title?.split_whitespace().collect::<Vec<_>>().join(" ");
            (!title.is_empty()).then(|| OutlineItem {
                title,
                target: Some(LinkTarget::Page { index, point: None }),
                children: Vec::new(),
            })
        })
        .collect()
}

/// The links of a page in a document of `count` pages, without those that
/// lead nowhere.
pub(crate) fn links(links: &[apochromatic_office::Link], count: usize) -> Vec<Link> {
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
                Target::Slide(index) if *index < count => LinkTarget::Page {
                    index: *index,
                    point: None,
                },
                Target::Slide(_) => return None,
                Target::Address(address) => LinkTarget::Uri(address.clone()),
            };
            Some(Link {
                bounds: Rect::new(area.x, area.y, area.x + area.width, area.y + area.height),
                target,
            })
        })
        .collect()
}

/// Opens `path` as a presentation, or returns `None` when it is not one.
pub(crate) fn open_presentation(path: &Path, head: &[u8]) -> Result<Option<Box<dyn Document>>> {
    if !head.starts_with(b"PK\x03\x04") {
        return Ok(None);
    }
    let bytes = std::fs::read(path).map_err(|error| Error::Open(error.to_string()))?;
    if !guard(|| Presentation::recognizes(&bytes)).unwrap_or(false) {
        return Ok(None);
    }
    let opened = guard(|| Presentation::open(bytes, crate::fonts::book()))
        .ok_or_else(|| Error::Open("the presentation could not be read".into()))?;
    let deck = opened.map_err(|error| Error::Open(error.to_string()))?;
    Ok(Some(Box::new(MadeDocument::new(deck)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_lists_titled_slides_only() {
        let titles = [Some("Slide  1"), None, Some("Slide 3"), Some("  ")];
        let outline = outline(titles.into_iter().map(|title| title.map(str::to_owned)));
        let titles: Vec<&str> = outline.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["Slide 1", "Slide 3"]);
        assert_eq!(
            outline[1].target,
            Some(LinkTarget::Page {
                index: 2,
                point: None
            })
        );
    }

    #[test]
    fn links_that_lead_nowhere_are_dropped() {
        let link = |x: f32, target| apochromatic_office::Link {
            area: apochromatic_office::Rect {
                x,
                y: 20.0,
                width: 30.0,
                height: 40.0,
            },
            target,
        };
        let made = links(
            &[
                link(10.0, Target::Slide(3)),
                link(10.0, Target::Slide(99)),
                link(f32::NAN, Target::Address("https://example.com".into())),
            ],
            6,
        );
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].bounds, Rect::new(10.0, 20.0, 40.0, 60.0));
        assert_eq!(
            made[0].target,
            LinkTarget::Page {
                index: 3,
                point: None
            }
        );
    }
}
