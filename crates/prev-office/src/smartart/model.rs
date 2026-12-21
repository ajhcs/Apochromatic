//! The data model of a diagram: its points and how they connect.

use std::collections::HashMap;

use crate::package::{Node, child};

pub const MAX_POINTS: usize = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Doc,
    Node,
    Asst,
    ParTrans,
    SibTrans,
    Pres,
}

pub struct Point<'a> {
    pub kind: Kind,
    /// The `dgm:t` text body, when the point has one.
    pub text: Option<Node<'a>>,
    /// The author fixed the text size (`custT`), so layout must not change it.
    pub custom_size: bool,
}

pub struct Model<'a> {
    pub points: Vec<Point<'a>>,
    index: HashMap<&'a str, usize>,
    /// Children through parent-of connections, in their stated order.
    pub children: Vec<Vec<usize>>,
    pub parent: Vec<Option<usize>>,
    /// The transition that follows a point among its siblings.
    pub sib_trans: Vec<Option<usize>>,
    pub par_trans: Vec<Option<usize>>,
    /// The point a transition belongs to.
    pub owner: Vec<Option<usize>>,
    pub root: usize,
}

fn kind_of(name: Option<&str>) -> Kind {
    match name {
        Some("doc") => Kind::Doc,
        Some("asst") => Kind::Asst,
        Some("parTrans") => Kind::ParTrans,
        Some("sibTrans") => Kind::SibTrans,
        Some("pres") => Kind::Pres,
        _ => Kind::Node,
    }
}

impl<'a> Model<'a> {
    pub fn read(root: Node<'a>) -> Option<Self> {
        let list = child(root, "ptLst")?;
        let mut points = Vec::new();
        let mut index = HashMap::new();
        for node in list.children().filter(|n| n.is_element()) {
            if node.tag_name().name() != "pt" || points.len() >= MAX_POINTS {
                continue;
            }
            let id = node.attribute("modelId")?;
            index.insert(id, points.len());
            points.push(Point {
                kind: kind_of(node.attribute("type")),
                text: child(node, "t"),
                custom_size: child(node, "prSet")
                    .and_then(|p| p.attribute("custT"))
                    .is_some_and(|v| v == "1" || v == "true"),
            });
        }
        let count = points.len();
        let root_index = points.iter().position(|p| p.kind == Kind::Doc)?;
        let mut model = Self {
            points,
            index,
            children: vec![Vec::new(); count],
            parent: vec![None; count],
            sib_trans: vec![None; count],
            par_trans: vec![None; count],
            owner: vec![None; count],
            root: root_index,
        };
        let mut edges: Vec<(usize, usize, f32)> = Vec::new();
        if let Some(list) = child(root, "cxnLst") {
            for cxn in list
                .children()
                .filter(|n| n.is_element())
                .take(MAX_POINTS * 2)
            {
                if !matches!(cxn.attribute("type"), None | Some("parOf")) {
                    continue;
                }
                let (Some(src), Some(dest)) = (
                    cxn.attribute("srcId").and_then(|id| model.find(id)),
                    cxn.attribute("destId").and_then(|id| model.find(id)),
                ) else {
                    continue;
                };
                let order = cxn
                    .attribute("srcOrd")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                edges.push((src, dest, order));
                model.sib_trans[dest] = cxn.attribute("sibTransId").and_then(|id| model.find(id));
                model.par_trans[dest] = cxn.attribute("parTransId").and_then(|id| model.find(id));
                if let Some(t) = model.sib_trans[dest] {
                    model.owner[t] = Some(dest);
                }
                if let Some(t) = model.par_trans[dest] {
                    model.owner[t] = Some(dest);
                }
            }
        }
        edges.sort_by(|a, b| a.2.total_cmp(&b.2));
        for (src, dest, _) in edges {
            if model.parent[dest].is_none() && src != dest {
                model.parent[dest] = Some(src);
                model.children[src].push(dest);
            }
        }
        Some(model)
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.index.get(id).copied()
    }

    pub fn kind(&self, point: usize) -> Kind {
        self.points.get(point).map_or(Kind::Node, |p| p.kind)
    }

    /// Steps from the document point: its children are 1.
    pub fn depth(&self, mut point: usize) -> u32 {
        let mut depth = 0;
        while let Some(parent) = self.parent[point] {
            depth += 1;
            point = parent;
            if depth > 64 {
                break;
            }
        }
        depth
    }

    /// The deepest level at or below `point`, counted as `depth` does.
    pub fn depth_below(&self, point: usize, limit: u32) -> u32 {
        let own = self.depth(point);
        if limit == 0 {
            return own;
        }
        self.children[point]
            .iter()
            .map(|c| self.depth_below(*c, limit - 1))
            .max()
            .unwrap_or(own)
    }

    /// Whether the point is the last of its siblings.
    pub fn is_last(&self, point: usize) -> bool {
        match self.parent[point] {
            Some(parent) => self.children[parent].last() == Some(&point),
            None => true,
        }
    }

    pub fn position(&self, point: usize) -> (usize, usize) {
        match self.parent[point] {
            Some(parent) => {
                let list = &self.children[parent];
                let at = list.iter().position(|p| *p == point).unwrap_or(0);
                (at + 1, list.len())
            }
            None => (1, 1),
        }
    }
}
