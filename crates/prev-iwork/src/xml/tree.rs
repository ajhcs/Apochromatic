//! The elements of an index file, kept in order in a few flat lists.
//!
//! Names are without their prefixes: the few prefixes Apple uses never give
//! two meanings to one name in one place.

use std::collections::HashMap;

/// More elements than any real document has.
const MAX_NODES: u32 = 20_000_000;

#[derive(Debug, Clone, Copy)]
struct Node {
    /// 0 for text.
    name: u32,
    /// The node after this one and all it holds.
    end: u32,
    attributes: (u32, u32),
    text: (u32, u32),
}

#[derive(Debug, Default)]
pub struct Tree {
    values: String,
    names: Vec<Box<str>>,
    nodes: Vec<Node>,
    /// Name, and where the value is.
    attributes: Vec<(u32, u32, u32)>,
    ids: HashMap<Box<str>, u32>,
    /// Style sheets, in order.
    sheets: Vec<Sheet>,
}

#[derive(Debug, Default)]
struct Sheet {
    from: u32,
    to: u32,
    named: HashMap<Box<str>, u32>,
    parent: Option<usize>,
}

impl Tree {
    pub fn read(xml: &str) -> Option<Self> {
        let options = roxmltree::ParsingOptions {
            nodes_limit: MAX_NODES,
            ..Default::default()
        };
        let document = roxmltree::Document::parse_with_options(xml, options).ok()?;
        let mut tree = Self {
            names: vec!["".into()],
            ..Self::default()
        };
        let mut known: HashMap<&str, u32> = HashMap::new();
        // The elements around the node at hand.
        let mut open: Vec<(roxmltree::NodeId, u32)> = Vec::new();
        for node in document.root_element().descendants() {
            let at = tree.nodes.len() as u32;
            let parent = node.parent().map(|parent| parent.id());
            while let Some(&(id, started)) = open.last()
                && Some(id) != parent
            {
                tree.nodes[started as usize].end = at;
                open.pop();
            }
            let mut made = Node {
                name: 0,
                end: at + 1,
                attributes: (0, 0),
                text: (0, 0),
            };
            if node.is_element() {
                let names = &mut tree.names;
                let mut name_of = |name| {
                    *known.entry(name).or_insert_with(|| {
                        names.push(Box::from(name));
                        names.len() as u32 - 1
                    })
                };
                made.name = name_of(node.tag_name().name());
                made.attributes.0 = tree.attributes.len() as u32;
                for attribute in node.attributes() {
                    let from = tree.values.len() as u32;
                    tree.values.push_str(attribute.value());
                    let to = tree.values.len() as u32;
                    let name = name_of(attribute.name());
                    tree.attributes.push((name, from, to));
                    if attribute.name() == "ID" {
                        tree.ids.insert(attribute.value().into(), at);
                    }
                }
                made.attributes.1 = tree.attributes.len() as u32;
                open.push((node.id(), at));
            } else if let Some(text) = node.text().filter(|_| node.is_text()) {
                made.text.0 = tree.values.len() as u32;
                tree.values.push_str(text);
                made.text.1 = tree.values.len() as u32;
            } else {
                continue;
            }
            tree.nodes.push(made);
        }
        let end = tree.nodes.len() as u32;
        for (_, started) in open {
            tree.nodes[started as usize].end = end;
        }
        if tree.nodes.is_empty() {
            return None;
        }
        tree.find_sheets();
        Some(tree)
    }

    fn find_sheets(&mut self) {
        let mut sheets: Vec<Sheet> = Vec::new();
        let mut parents: Vec<Option<u32>> = Vec::new();
        let mut at = 0;
        while let Some(node) = self.node(at) {
            if node.name() != "stylesheet" {
                at += 1;
                continue;
            }
            let mut sheet = Sheet {
                from: at,
                to: node.end(),
                ..Sheet::default()
            };
            for inner in at + 1..sheet.to {
                let Some(name) = self.node(inner).and_then(|style| style.attr("ident")) else {
                    continue;
                };
                sheet.named.entry(name.into()).or_insert(inner);
            }
            parents.push(node.child("parent-ref").map(|parent| parent.follow().at));
            at = sheet.to;
            sheets.push(sheet);
        }
        for (index, parent) in parents.into_iter().enumerate() {
            let found = parent.and_then(|at| sheets.iter().position(|sheet| sheet.from == at));
            // A sheet that builds on itself would never end.
            sheets[index].parent = found.filter(|found| *found != index);
        }
        self.sheets = sheets;
    }

    pub fn root(&self) -> El<'_> {
        El { tree: self, at: 0 }
    }

    pub fn node(&self, at: u32) -> Option<El<'_>> {
        ((at as usize) < self.nodes.len()).then_some(El { tree: self, at })
    }

    /// The style sheet `at` is in, or is.
    pub fn sheet_of(&self, at: u32) -> Option<usize> {
        let index = self.sheets.partition_point(|sheet| sheet.from <= at);
        let index = index.checked_sub(1)?;
        (at < self.sheets[index].to).then_some(index)
    }

    /// The style with this name or number, seen from a style sheet. `not`
    /// is one that means another by its own name.
    pub fn style(&self, name: &str, sheet: Option<usize>, not: Option<u32>) -> Option<El<'_>> {
        if name.is_empty() {
            return None;
        }
        let mut next = sheet;
        for _ in 0..16 {
            let Some(sheet) = next.and_then(|at| self.sheets.get(at)) else {
                break;
            };
            if let Some(at) = sheet.named.get(name)
                && Some(*at) != not
            {
                return self.node(*at);
            }
            next = sheet.parent;
        }
        self.ids.get(name).and_then(|at| self.node(*at))
    }
}

/// An element.
#[derive(Clone, Copy)]
pub struct El<'t> {
    pub tree: &'t Tree,
    pub at: u32,
}

impl<'t> El<'t> {
    fn node(self) -> &'t Node {
        &self.tree.nodes[self.at as usize]
    }

    fn end(self) -> u32 {
        self.node().end
    }

    pub fn name(self) -> &'t str {
        &self.tree.names[self.node().name as usize]
    }

    /// What a text node says; nothing for an element.
    pub fn text(self) -> &'t str {
        let (from, to) = self.node().text;
        &self.tree.values[from as usize..to as usize]
    }

    pub fn attr(self, name: &str) -> Option<&'t str> {
        let (from, to) = self.node().attributes;
        self.tree.attributes[from as usize..to as usize]
            .iter()
            .find(|attribute| &*self.tree.names[attribute.0 as usize] == name)
            .map(|&(_, from, to)| &self.tree.values[from as usize..to as usize])
    }

    pub fn number(self, name: &str) -> Option<f64> {
        let value: f64 = self.attr(name)?.trim().parse().ok()?;
        value.is_finite().then_some(value)
    }

    pub fn float(self, name: &str) -> Option<f32> {
        self.number(name).map(|n| n.clamp(-1e9, 1e9) as f32)
    }

    pub fn count(self, name: &str) -> Option<u32> {
        self.number(name).map(|n| n.clamp(0.0, 4e9) as u32)
    }

    pub fn flag(self, name: &str) -> Option<bool> {
        self.attr(name).map(|value| matches!(value, "true" | "1"))
    }

    /// Elements and texts.
    pub fn nodes(self) -> impl Iterator<Item = El<'t>> {
        let end = self.end();
        let mut at = self.at + 1;
        std::iter::from_fn(move || {
            let next = (at < end).then_some(El {
                tree: self.tree,
                at,
            })?;
            at = next.end();
            Some(next)
        })
    }

    pub fn children(self) -> impl Iterator<Item = El<'t>> {
        self.nodes().filter(|node| node.node().name != 0)
    }

    pub fn child(self, name: &str) -> Option<El<'t>> {
        self.children().find(|child| child.name() == name)
    }

    pub fn first(self) -> Option<El<'t>> {
        self.children().next()
    }

    /// All below this one, in order.
    pub fn below(self) -> impl Iterator<Item = El<'t>> {
        (self.at + 1..self.end()).map(move |at| El {
            tree: self.tree,
            at,
        })
    }

    pub fn find(self, name: &str) -> Option<El<'t>> {
        self.below().find(|node| node.name() == name)
    }

    /// What this refers to, or itself.
    pub fn follow(self) -> El<'t> {
        self.attr("IDREF")
            .and_then(|id| self.tree.ids.get(id))
            .map_or(self, |&at| El {
                tree: self.tree,
                at,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_are_looked_up_through_the_sheets() {
        let tree = Tree::read(
            "<r xmlns:a='x'><stylesheet a:ID='s1'><style ident='body' a:ID='1' size='3'/></stylesheet>\
             <stylesheet a:ID='s2'><style ident='body' parent-ident='body' a:ID='2'/>\
             <parent-ref a:IDREF='s1'/></stylesheet><p>x</p></r>",
        )
        .unwrap();
        let own = tree.style("body", Some(1), None).unwrap();
        assert_eq!(own.attr("ID"), Some("2"));
        assert_eq!(tree.sheet_of(own.at), Some(1));
        let parent = tree.style("body", Some(1), Some(own.at)).unwrap();
        assert_eq!(parent.count("size"), Some(3));
        let last = tree.root().first().unwrap();
        assert_eq!(last.name(), "stylesheet");
        let p = tree.root().find("p").unwrap();
        assert_eq!(p.nodes().next().unwrap().text(), "x");
        assert_eq!(tree.sheet_of(p.at), None);
    }

    #[test]
    fn a_sheet_that_builds_on_itself_ends() {
        let tree = Tree::read(
            "<r><stylesheet ID='a'><parent-ref IDREF='b'/></stylesheet>\
             <stylesheet ID='b'><parent-ref IDREF='a'/></stylesheet></r>",
        )
        .unwrap();
        assert!(tree.style("none", Some(0), None).is_none());
    }
}
