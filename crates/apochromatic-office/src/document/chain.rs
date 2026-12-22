//! Text that runs on from one text box into the next.
//!
//! The first shape of a chain holds all the text, in a `wps:txbx` with an id;
//! those after it name that id in a `wps:linkedTxbx`.

use crate::package::{Node, number};
use crate::types::EMU;

/// The most shapes one text may run through.
const MAX_LINKS: usize = 200;

/// Whether shapes take over the text of the box named `id`.
pub fn follows(text: &str, id: &str) -> bool {
    text.contains(&format!("<wps:linkedTxbx id=\"{id}\""))
}

/// Where the text of the chain stands that `link` belongs to, and the room in
/// the shapes before this one.
pub fn start(text: &str, link: Node<'_>) -> Option<(usize, Vec<f32>)> {
    let id = link.attribute("id")?;
    let place = number(link, "seq")?.clamp(1.0, MAX_LINKS as f32) as usize;
    let first = text.find(&format!("<wps:txbx id=\"{id}\""))?;
    let content = first + text[first..].find("<w:txbxContent")?;
    let mut rooms = vec![room(text, first)?];
    for place in 1..place {
        let shape = format!("<wps:linkedTxbx id=\"{id}\" seq=\"{place}\"");
        rooms.push(text.find(&shape).and_then(|at| room(text, at))?);
    }
    Some((content, rooms))
}

/// The height inside the shape whose text box stands at `at`.
fn room(text: &str, at: usize) -> Option<f32> {
    let head = &text[text[..at].rfind("<wps:spPr")?..at];
    let size = &head[head.find("<a:ext ")?..];
    let height = value(size, "cy")?;
    let body = &text[at + text[at..].find("<wps:bodyPr")?..];
    let inset = |key: &str| value(body, key).unwrap_or(3.6);
    Some((height - inset("tIns") - inset("bIns")).max(0.0))
}

/// The length `key` states in the tag that starts `text`, in points.
fn value(text: &str, key: &str) -> Option<f32> {
    let tag = &text[..text.find('>')?];
    let rest = &tag[tag.find(&format!(" {key}=\""))? + key.len() + 3..];
    let value: f32 = rest[..rest.find('"')?].parse().ok()?;
    value.is_finite().then_some(value / EMU)
}

/// How far down text that may be cut at `cuts` the rooms `rooms` reach
/// together. A line too tall for its room is cut through.
pub fn reached(cuts: &[f32], rooms: &[f32]) -> f32 {
    rooms.iter().fold(0.0, |from, room| {
        let end = from + room;
        cuts.iter()
            .copied()
            .filter(|cut| *cut > from + 0.01 && *cut <= end + 0.01)
            .fold(None, |best: Option<f32>, cut| {
                Some(best.map_or(cut, |best| best.max(cut)))
            })
            .unwrap_or(end)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package;

    #[test]
    fn text_goes_on_after_the_last_whole_line_of_the_box_before() {
        assert_eq!(reached(&[10.0, 20.0, 30.0, 40.0], &[25.0]), 20.0);
        assert_eq!(reached(&[10.0, 20.0, 30.0, 40.0], &[25.0, 15.0]), 30.0);
        assert_eq!(reached(&[50.0], &[25.0]), 25.0);
    }

    #[test]
    fn a_linked_box_finds_the_text_and_the_rooms_before_it() {
        let text = r#"<x xmlns:wps="p" xmlns:w="w" xmlns:a="a"><wps:spPr><a:ext cx="1" cy="1270000"/></wps:spPr><wps:txbx id="4"><w:txbxContent/></wps:txbx><wps:bodyPr tIns="0" bIns="127000"/><wps:linkedTxbx id="4" seq="1"/></x>"#;
        let document = package::parse(text).unwrap();
        let link = document.root_element().last_element_child().unwrap();
        let (at, rooms) = start(text, link).unwrap();
        assert!(text[at..].starts_with("<w:txbxContent"));
        assert_eq!(rooms, [90.0]);
        assert!(follows(text, "4") && !follows(text, "5"));
    }
}
