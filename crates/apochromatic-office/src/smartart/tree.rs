//! Turns a layout definition and the data into the tree of layout nodes:
//! the `forEach`, `choose` and `presOf` elements are settled here.

use std::collections::HashMap;

use super::constraint::Constraint;
use super::model::{Kind, Model, Tweak};
use crate::package::{Node, child};

const MAX_NODES: usize = 1500;
const MAX_DEPTH: u32 = 24;
const MAX_STEPS: usize = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlgKind {
    Composite,
    Lin,
    Snake,
    Cycle,
    HierRoot,
    HierChild,
    Pyra,
    Conn,
    Tx,
    Sp,
}

#[derive(Debug, Clone, Default)]
pub struct Vars {
    pub reversed: bool,
    pub bullets: bool,
    pub ch_max: i32,
    pub ch_pref: i32,
    pub org_chart: bool,
    pub hier_branch: Option<String>,
}

#[derive(Clone)]
pub struct Shape<'a> {
    pub kind: Option<&'a str>,
    pub rot: f32,
    pub hide_geom: bool,
    pub z_off: i32,
    pub adjust: Vec<(i32, f32)>,
}

pub struct PNode<'a> {
    pub name: &'a str,
    pub point: usize,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub style: &'a str,
    pub style_index: u32,
    pub style_count: u32,
    pub alg: AlgKind,
    pub params: Vec<(&'a str, &'a str)>,
    pub shape: Option<Shape<'a>>,
    /// Data points whose text this node shows.
    pub shows: Vec<usize>,
    pub constraints: Vec<Constraint<'a>>,
    pub rules: Vec<Constraint<'a>>,
    pub vars: Vars,
    pub tweak: Tweak<'a>,
    /// Children are drawn from the last to the first (`chOrder`).
    pub first_on_top: bool,
    /// One past the last node below this one: nodes lie parent first.
    pub end: usize,
}

impl<'a> PNode<'a> {
    /// The author may have picked another outline for a shape.
    fn take_own_outline(&mut self) {
        let own = self.tweak.format.and_then(|f| child(f, "prstGeom"));
        let Some((shape, own)) = self.shape.as_mut().zip(own) else {
            return;
        };
        if shape.kind.is_none_or(|kind| kind == "conn") {
            return;
        }
        shape.kind = own.attribute("prst").or(shape.kind);
        shape.adjust.clear();
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
    }
}

pub struct Tree<'a> {
    pub nodes: Vec<PNode<'a>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Axis {
    Itself,
    Ch,
    Des,
    DesOrSelf,
    Par,
    Root,
    FollowSib,
    PrecedSib,
    None,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Types {
    Plain,
    Only(Kind),
    Any,
    NonAsst,
    NonNorm,
}

fn axis_of(name: &str) -> Axis {
    match name {
        "self" => Axis::Itself,
        "ch" => Axis::Ch,
        "des" => Axis::Des,
        "desOrSelf" => Axis::DesOrSelf,
        "par" => Axis::Par,
        "root" => Axis::Root,
        "followSib" => Axis::FollowSib,
        "precedSib" => Axis::PrecedSib,
        _ => Axis::None,
    }
}

fn types_of(name: &str) -> Types {
    match name {
        "node" => Types::Only(Kind::Node),
        "asst" => Types::Only(Kind::Asst),
        "doc" => Types::Only(Kind::Doc),
        "pres" => Types::Only(Kind::Pres),
        "parTrans" => Types::Only(Kind::ParTrans),
        "sibTrans" => Types::Only(Kind::SibTrans),
        "all" => Types::Any,
        "nonAsst" => Types::NonAsst,
        "nonNorm" => Types::NonNorm,
        _ => Types::Plain,
    }
}

impl Types {
    fn accepts(self, kind: Kind) -> bool {
        match self {
            Self::Plain => matches!(kind, Kind::Node | Kind::Asst | Kind::Doc),
            Self::Only(Kind::Node) => matches!(kind, Kind::Node | Kind::Asst),
            Self::Only(want) => kind == want,
            Self::Any => true,
            Self::NonAsst => kind != Kind::Asst && kind != Kind::Pres,
            Self::NonNorm => !matches!(kind, Kind::Node | Kind::Pres),
        }
    }

    fn transition(self) -> Option<Kind> {
        match self {
            Self::Only(kind @ (Kind::SibTrans | Kind::ParTrans)) => Some(kind),
            _ => None,
        }
    }
}

/// Points an axis reaches from one point.
fn reach(model: &Model<'_>, axis: Axis, from: usize, types: Types) -> Vec<usize> {
    let trans = |p: usize, kind: Kind| -> Option<usize> {
        if kind == Kind::SibTrans {
            model.sib_trans[p]
        } else {
            model.par_trans[p]
        }
    };
    // Transitions stand around their point: one before it, one after.
    let list = |points: &[usize]| -> Vec<usize> {
        match types {
            Types::Only(kind @ (Kind::SibTrans | Kind::ParTrans)) => {
                points.iter().filter_map(|p| trans(*p, kind)).collect()
            }
            Types::Any => points
                .iter()
                .flat_map(|p| {
                    [
                        trans(*p, Kind::ParTrans),
                        Some(*p),
                        trans(*p, Kind::SibTrans),
                    ]
                })
                .flatten()
                .collect(),
            _ => points.to_vec(),
        }
    };
    let mut found = Vec::new();
    match axis {
        Axis::Itself => found.push(from),
        Axis::Ch => found = list(&model.children[from]),
        Axis::Des | Axis::DesOrSelf => {
            let mut stack = vec![from];
            let mut order = Vec::new();
            let mut guard = 0;
            while let Some(top) = stack.pop() {
                guard += 1;
                if guard > MAX_STEPS {
                    break;
                }
                order.push(top);
                stack.extend(model.children[top].iter().rev().copied());
            }
            if axis == Axis::Des {
                order.remove(0);
            }
            found = if types.transition().is_some() {
                list(&order)
            } else {
                order
            };
        }
        Axis::Par => found.extend(model.parent[from]),
        Axis::Root => found.push(model.root),
        Axis::FollowSib | Axis::PrecedSib => {
            let siblings = model.parent[from].map_or(&[][..], |p| &model.children[p]);
            let at = siblings.iter().position(|p| *p == from);
            let Some(at) = at else {
                return found;
            };
            // A point's own transitions count as its neighbours.
            found = if axis == Axis::FollowSib {
                let mut points = list(&siblings[at + 1..]);
                if matches!(types, Types::Any | Types::Only(Kind::SibTrans)) {
                    points.splice(0..0, trans(from, Kind::SibTrans));
                }
                points
            } else {
                let mut points = list(&siblings[..at]);
                if matches!(types, Types::Any | Types::Only(Kind::ParTrans)) {
                    points.extend(trans(from, Kind::ParTrans));
                }
                points
            };
        }
        Axis::None => {}
    }
    found.retain(|p| types.accepts(model.kind(*p)));
    found
}

fn words<'a>(node: Node<'a>, name: &str) -> Vec<&'a str> {
    node.attribute(name)
        .map(|v| v.split_whitespace().collect())
        .unwrap_or_default()
}

/// Points an element's `axis`, `ptType`, `st`, `cnt` and `step` pick out.
pub fn select(model: &Model<'_>, node: Node<'_>, from: usize, hide_last: bool) -> Vec<usize> {
    let axes = words(node, "axis");
    if axes.is_empty() {
        return Vec::new();
    }
    let kinds = words(node, "ptType");
    let starts = words(node, "st");
    let counts = words(node, "cnt");
    let steps = words(node, "step");
    let pick = |list: &[&str], at: usize, default: i32| -> i32 {
        list.get(at.min(list.len().saturating_sub(1)))
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    };
    let mut points = vec![from];
    for (i, axis) in axes.iter().enumerate() {
        let types = kinds
            .get(i.min(kinds.len().saturating_sub(1)))
            .map_or(Types::Any, |t| types_of(t));
        let (st, cnt, step) = (pick(&starts, i, 1), pick(&counts, i, 0), pick(&steps, i, 1));
        let mut next = Vec::new();
        for p in &points {
            let mut part = reach(model, axis_of(axis), *p, types);
            if hide_last && types.transition() == Some(Kind::SibTrans) {
                part.retain(|t| model.owner[*t].is_none_or(|o| !model.is_last(o)));
            }
            let n = part.len() as i32;
            if n == 0 {
                continue;
            }
            let start = if st < 0 { n + st } else { (st - 1).max(0) };
            let direction = if step < 0 { -1 } else { 1 };
            let stride = step.unsigned_abs().max(1) as i32;
            let mut at = start;
            let mut taken = 0;
            while (0..n).contains(&at) && (cnt == 0 || taken < cnt) {
                next.push(part[at as usize]);
                taken += 1;
                at += direction * stride;
            }
        }
        points = next;
        if points.len() > MAX_STEPS {
            points.truncate(MAX_STEPS);
        }
    }
    points
}

fn compare(op: &str, left: f32, right: f32) -> bool {
    match op {
        "neq" => (left - right).abs() > 1e-6,
        "gt" => left > right,
        "lt" => left < right,
        "gte" => left >= right,
        "lte" => left <= right,
        _ => (left - right).abs() < 1e-6,
    }
}

fn truth(text: &str) -> f32 {
    match text {
        "true" | "on" | "1" => 1.0,
        "false" | "off" | "0" => 0.0,
        other => other.parse().unwrap_or(0.0),
    }
}

struct Builder<'a, 'm> {
    model: &'m Model<'a>,
    layout: Node<'a>,
    nodes: Vec<PNode<'a>>,
    steps: usize,
    /// How many nodes a point has had under each name.
    named: HashMap<(usize, &'a str), usize>,
}

pub fn build<'a>(layout_root: Node<'a>, model: &Model<'a>) -> Option<Tree<'a>> {
    let top = child(layout_root, "layoutNode")?;
    let mut builder = Builder {
        model,
        layout: layout_root,
        nodes: Vec::new(),
        steps: 0,
        named: HashMap::new(),
    };
    let vars = Vars {
        ch_max: -1,
        ch_pref: -1,
        ..Vars::default()
    };
    builder.make(top, model.root, None, vars, 0)?;
    let mut nodes = builder.nodes;
    number_styles(&mut nodes);
    Some(Tree { nodes })
}

/// Which of the nodes sharing a style label a node is: the colors part
/// spreads its list over them. Only for nodes the file does not number.
fn number_styles(nodes: &mut [PNode<'_>]) {
    let mut seen: HashMap<&str, Vec<usize>> = HashMap::new();
    let drawn = |node: &PNode<'_>| node.shape.as_ref().is_some_and(|s| s.kind.is_some());
    for node in nodes.iter().filter(|n| drawn(n)) {
        let points = seen.entry(node.style).or_default();
        if points.last() != Some(&node.point) {
            points.push(node.point);
        }
    }
    for node in nodes.iter_mut().filter(|n| n.tweak.style.is_none()) {
        if let Some(points) = seen.get(node.style) {
            let at = points.iter().position(|p| *p == node.point);
            node.style_index = at.unwrap_or(0) as u32;
            node.style_count = points.len() as u32;
        }
    }
}

fn read_var(vars: &mut Vars, name: &str, val: Option<&str>) {
    let on = |default: f32| val.map(truth).unwrap_or(default) > 0.5;
    let count = || val.and_then(|v| v.parse().ok()).unwrap_or(1);
    match name {
        "dir" => vars.reversed = val == Some("rev"),
        "bulletEnabled" => vars.bullets = on(0.0),
        "chMax" => vars.ch_max = count(),
        "chPref" => vars.ch_pref = count(),
        "orgChart" => vars.org_chart = on(1.0),
        "hierBranch" => vars.hier_branch = val.map(str::to_string),
        _ => {}
    }
}

impl<'a> Builder<'a, '_> {
    fn make(
        &mut self,
        def: Node<'a>,
        point: usize,
        parent: Option<usize>,
        vars: Vars,
        depth: u32,
    ) -> Option<usize> {
        self.steps += 1;
        if self.nodes.len() >= MAX_NODES || depth > MAX_DEPTH || self.steps > MAX_STEPS {
            return None;
        }
        let id = self.nodes.len();
        let name = def.attribute("name").unwrap_or("");
        let nth = self.named.entry((point, name)).or_default();
        let tweak = self.model.tweak(point, name, *nth).cloned();
        *nth += 1;
        let tweak = tweak.unwrap_or(Tweak {
            scale: [1.0, 1.0],
            ..Tweak::default()
        });
        let stated = tweak.style;
        self.nodes.push(PNode {
            name,
            point,
            parent,
            children: Vec::new(),
            style: stated
                .map(|(label, ..)| label)
                .or(def.attribute("styleLbl"))
                .unwrap_or("node1"),
            style_index: stated.map_or(0, |s| s.1),
            style_count: stated.map_or(1, |s| s.2),
            alg: AlgKind::Composite,
            params: Vec::new(),
            shape: None,
            shows: Vec::new(),
            constraints: Vec::new(),
            rules: Vec::new(),
            vars,
            tweak,
            first_on_top: match def.attribute("chOrder") {
                Some(order) => order == "t",
                None => parent.is_some_and(|p| self.nodes[p].first_on_top),
            },
            end: id + 1,
        });
        if let Some(parent) = parent {
            self.nodes[parent].children.push(id);
        }
        // Variables first: conditions below may depend on them.
        for list in def
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "varLst")
        {
            for var in list.children().filter(|n| n.is_element()) {
                read_var(
                    &mut self.nodes[id].vars,
                    var.tag_name().name(),
                    var.attribute("val"),
                );
            }
        }
        // The file's own choices come after the layout's defaults.
        for (name, val) in self.nodes[id].tweak.vars.clone() {
            read_var(&mut self.nodes[id].vars, name, val);
        }
        self.fill(def, point, id, depth);
        self.nodes[id].take_own_outline();
        self.nodes[id].end = self.nodes.len();
        Some(id)
    }

    fn fill(&mut self, def: Node<'a>, point: usize, id: usize, depth: u32) {
        self.steps += 1;
        if self.steps > MAX_STEPS || depth > MAX_DEPTH {
            return;
        }
        for element in def.children().filter(|n| n.is_element()) {
            match element.tag_name().name() {
                "alg" => self.read_alg(id, element),
                "shape" => self.nodes[id].shape = Some(read_shape(element)),
                "presOf" => {
                    let hide = element.attribute("hideLastTrans") != Some("0");
                    self.nodes[id].shows = select(self.model, element, point, hide);
                }
                "constrLst" => self.nodes[id]
                    .constraints
                    .extend(element.children().filter_map(Constraint::read)),
                "ruleLst" => self.nodes[id]
                    .rules
                    .extend(element.children().filter_map(Constraint::read)),
                "forEach" => {
                    let source = self.resolve_for_each(element);
                    let hide = source.attribute("hideLastTrans") != Some("0");
                    let points = select(self.model, source, point, hide);
                    for p in points {
                        self.fill(source, p, id, depth + 1);
                    }
                }
                "choose" => {
                    for branch in element.children().filter(|n| n.is_element()) {
                        let take = match branch.tag_name().name() {
                            "if" => self.holds(branch, point, id),
                            "else" => true,
                            _ => false,
                        };
                        if take {
                            self.fill(branch, point, id, depth + 1);
                            break;
                        }
                    }
                }
                "layoutNode" => {
                    let vars = self.nodes[id].vars.clone();
                    self.make(element, point, Some(id), vars, depth + 1);
                }
                _ => {}
            }
        }
    }

    /// A `forEach` that names another one stands for that one.
    fn resolve_for_each(&self, element: Node<'a>) -> Node<'a> {
        match element.attribute("ref") {
            Some(name) if !element.children().any(|n| n.is_element()) => self
                .layout
                .descendants()
                .find(|n| {
                    n.is_element()
                        && n.tag_name().name() == "forEach"
                        && n.attribute("name") == Some(name)
                        && n.children().any(|c| c.is_element())
                })
                .unwrap_or(element),
            _ => element,
        }
    }

    fn read_alg(&mut self, id: usize, element: Node<'a>) {
        let kind = match element.attribute("type") {
            Some("lin") => AlgKind::Lin,
            Some("snake") => AlgKind::Snake,
            Some("cycle") => AlgKind::Cycle,
            Some("hierRoot") => AlgKind::HierRoot,
            Some("hierChild") => AlgKind::HierChild,
            Some("pyra") => AlgKind::Pyra,
            Some("conn") => AlgKind::Conn,
            Some("tx") => AlgKind::Tx,
            Some("sp") => AlgKind::Sp,
            _ => AlgKind::Composite,
        };
        let node = &mut self.nodes[id];
        node.alg = kind;
        node.params = element
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "param")
            .filter_map(|p| Some((p.attribute("type")?, p.attribute("val")?)))
            .collect();
    }

    fn holds(&self, cond: Node<'a>, point: usize, id: usize) -> bool {
        let op = cond.attribute("op").unwrap_or("equ");
        let val = cond.attribute("val").unwrap_or("0");
        let number = |value: f32| compare(op, value, truth(val));
        match cond.attribute("func") {
            Some("cnt") => number(select(self.model, cond, point, false).len() as f32),
            Some("pos") => number(self.model.position(point).0 as f32),
            Some("revPos") => {
                let (at, total) = self.model.position(point);
                number((total + 1 - at) as f32)
            }
            Some("posEven") => number(f32::from(self.model.position(point).0.is_multiple_of(2))),
            Some("posOdd") => number(f32::from(self.model.position(point).0 % 2 == 1)),
            Some("depth") => number(self.model.depth(point) as f32),
            Some("maxDepth") => {
                // Counts the levels among the points picked out.
                let chosen = select(self.model, cond, point, false);
                let levels = chosen.iter().map(|p| self.model.depth(*p));
                let deepest = match (levels.clone().min(), levels.max()) {
                    (Some(first), Some(last)) => last - first + 1,
                    _ => 0,
                };
                number(deepest as f32)
            }
            Some("var") => {
                let vars = &self.nodes[id].vars;
                match cond.attribute("arg") {
                    Some("dir") => {
                        (val == "rev") == vars.reversed && op != "neq"
                            || (op == "neq" && (val == "rev") != vars.reversed)
                    }
                    Some("bulletEnabled") => number(f32::from(vars.bullets)),
                    Some("orgChart") => number(f32::from(vars.org_chart)),
                    Some("chMax") => number(vars.ch_max as f32),
                    Some("chPref") => number(vars.ch_pref as f32),
                    Some("hierBranch") => {
                        let have = vars.hier_branch.as_deref().unwrap_or("std");
                        (have == val) == (op != "neq")
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

fn read_shape(element: Node<'_>) -> Shape<'_> {
    let kind = element.attribute("type").filter(|k| *k != "none");
    Shape {
        kind,
        rot: element
            .attribute("rot")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0),
        hide_geom: element.attribute("hideGeom").map(truth).unwrap_or(0.0) > 0.5,
        z_off: element
            .attribute("zOrderOff")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        adjust: child(element, "adjLst")
            .map(|list| {
                list.children()
                    .filter(|n| n.is_element())
                    .filter_map(|a| {
                        Some((
                            a.attribute("idx")?.parse().ok()?,
                            a.attribute("val")?.parse().ok()?,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}
