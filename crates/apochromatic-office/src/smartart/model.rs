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
    /// The author's own fill and outline for what shows the point.
    pub format: Option<Node<'a>>,
    /// The author fixed the text size (`custT`), so layout must not change it.
    pub custom_size: bool,
}

/// What the author changed about one drawn node, and which variant of its
/// layout it uses. PowerPoint keeps these on presentation points.
#[derive(Clone, Default)]
pub struct Tweak<'a> {
    /// The style label, with the node's place among all that share it.
    pub style: Option<(&'a str, u32, u32)>,
    pub vars: Vec<(&'a str, Option<&'a str>)>,
    pub scale: [f32; 2],
    /// A move, as a share of the node's own size before `scale`.
    pub shift: [f32; 2],
    /// A further move, which in a line of nodes is a share of the next one's
    /// size, and elsewhere of the node's own.
    pub beside: [f32; 2],
    pub turn: f32,
    /// Mirrored left to right, and top to bottom.
    pub flip: [bool; 2],
    /// The author's own fill, outline and shape.
    pub format: Option<Node<'a>>,
}

pub struct Model<'a> {
    /// By the point a presentation point stands for and its layout node name.
    tweaks: HashMap<(usize, &'a str), Vec<Tweak<'a>>>,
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

fn tweak<'a>(node: Node<'a>, set: Node<'a>) -> Tweak<'a> {
    // Shares come as thousandths of a percent, or as text with a percent sign.
    let share = |name: &str| -> Option<f32> {
        let text = set.attribute(name)?;
        let value = match text.strip_suffix('%') {
            Some(percent) => percent.parse::<f32>().ok()? / 100.0,
            None => text.parse::<f32>().ok()? / 100_000.0,
        };
        value.is_finite().then_some(value.clamp(-100.0, 100.0))
    };
    let count = |name: &str| set.attribute(name).and_then(|v| v.parse::<u32>().ok());
    Tweak {
        format: child(node, "spPr"),
        style: set.attribute("presStyleLbl").map(|label| {
            (
                label,
                count("presStyleIdx").unwrap_or(0),
                count("presStyleCnt").unwrap_or(1),
            )
        }),
        vars: child(set, "presLayoutVars")
            .into_iter()
            .flat_map(|list| list.children())
            .filter(|n| n.is_element())
            .map(|n| (n.tag_name().name(), n.attribute("val")))
            .collect(),
        scale: [
            share("custScaleX").unwrap_or(1.0).max(0.001),
            share("custScaleY").unwrap_or(1.0).max(0.001),
        ],
        shift: ["custLinFactX", "custLinFactY"].map(|name| share(name).unwrap_or(0.0)),
        beside: ["custLinFactNeighborX", "custLinFactNeighborY"]
            .map(|name| share(name).unwrap_or(0.0)),
        turn: set
            .attribute("custAng")
            .and_then(|v| v.parse::<f32>().ok())
            .map_or(0.0, |v| v / 60_000.0),
        flip: ["custFlipHor", "custFlipVert"]
            .map(|name| matches!(set.attribute(name), Some("1" | "true"))),
    }
}

impl Tweak<'_> {
    /// How far a node of this size, outside of a line, was moved.
    pub fn moved(&self, size: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|a| (self.shift[a] + self.beside[a]) * size[a] / self.scale[a])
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
                format: child(node, "spPr"),
                custom_size: child(node, "prSet")
                    .and_then(|p| p.attribute("custT"))
                    .is_some_and(|v| v == "1" || v == "true"),
            });
        }
        let count = points.len();
        let root_index = points.iter().position(|p| p.kind == Kind::Doc)?;
        let mut model = Self {
            tweaks: HashMap::new(),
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
        model.read_tweaks(list);
        Some(model)
    }

    fn read_tweaks(&mut self, list: Node<'a>) {
        for node in list.children().filter(|n| n.is_element()).take(MAX_POINTS) {
            let Some(set) = child(node, "prSet").filter(|_| node.attribute("type") == Some("pres"))
            else {
                continue;
            };
            let of = set.attribute("presAssocID").and_then(|id| self.find(id));
            let (Some(of), Some(name)) = (of, set.attribute("presName")) else {
                continue;
            };
            self.tweaks
                .entry((of, name))
                .or_default()
                .push(tweak(node, set));
        }
    }

    /// The `nth` presentation point of `point` for layout nodes called `name`.
    pub fn tweak(&self, point: usize, name: &'a str, nth: usize) -> Option<&Tweak<'a>> {
        self.tweaks.get(&(point, name))?.get(nth)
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

    /// Whether the point is the last of its siblings.
    pub fn is_last(&self, point: usize) -> bool {
        match self.parent[point] {
            Some(parent) => self.children[parent].last() == Some(&point),
            None => true,
        }
    }

    /// The place of a point among its siblings, from one, and their number.
    pub fn position(&self, point: usize) -> (usize, usize) {
        let own = self.owner[point].unwrap_or(point);
        let Some(parent) = self.parent[own] else {
            return (1, 1);
        };
        let list = &self.children[parent];
        let at = list.iter().position(|p| *p == own).unwrap_or(0) + 1;
        // What follows the last sibling does not count.
        let hidden = usize::from(self.kind(point) == Kind::SibTrans);
        (at, (list.len() - hidden).max(at))
    }
}
