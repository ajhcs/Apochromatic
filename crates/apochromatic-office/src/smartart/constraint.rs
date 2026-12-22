//! The constraints and rules of a layout node, read once.

use super::model::Kind;
use crate::package::Node;

pub const W: usize = 0;
pub const H: usize = 1;
pub const L: usize = 2;
pub const T: usize = 3;
pub const R: usize = 4;
pub const B: usize = 5;
pub const CTR_X: usize = 6;
pub const CTR_Y: usize = 7;
pub const L_OFF: usize = 8;
pub const T_OFF: usize = 9;
pub const R_OFF: usize = 10;
pub const B_OFF: usize = 11;
pub const CTR_X_OFF: usize = 12;
pub const CTR_Y_OFF: usize = 13;
pub const W_OFF: usize = 14;
pub const H_OFF: usize = 15;
pub const DIAM: usize = 16;
pub const PRIM: usize = 17;
pub const SEC: usize = 18;
pub const SP: usize = 19;
pub const SIB_SP: usize = 20;
pub const SEC_SIB_SP: usize = 21;
pub const L_MARG: usize = 22;
pub const T_MARG: usize = 23;
pub const R_MARG: usize = 24;
pub const B_MARG: usize = 25;
pub const BEG_PAD: usize = 26;
pub const END_PAD: usize = 27;
pub const BEND_DIST: usize = 28;
pub const CONN_DIST: usize = 29;
pub const ALIGN_OFF: usize = 30;
pub const ACCENT: usize = 31;
/// The first of the names a definition may use as it likes.
pub const USER: usize = 34;
pub const COUNT: usize = 48;

const NAMES: [&str; COUNT] = [
    "w",
    "h",
    "l",
    "t",
    "r",
    "b",
    "ctrX",
    "ctrY",
    "lOff",
    "tOff",
    "rOff",
    "bOff",
    "ctrXOff",
    "ctrYOff",
    "wOff",
    "hOff",
    "diam",
    "primFontSz",
    "secFontSz",
    "sp",
    "sibSp",
    "secSibSp",
    "lMarg",
    "tMarg",
    "rMarg",
    "bMarg",
    "begPad",
    "endPad",
    "bendDist",
    "connDist",
    "alignOff",
    "pyraAcctRatio",
    "hArH",
    "wArH",
    "stemThick",
    "userA",
    "userB",
    "userC",
    "userD",
    "userE",
    "userF",
    "userG",
    "userH",
    "userP",
    "userT",
    "userS",
    "userX",
    "userY",
];

/// 0 for lengths across, 1 for lengths down, none for the rest.
pub fn axis(prop: usize) -> Option<usize> {
    match prop {
        W | L | R | CTR_X | L_OFF | R_OFF | CTR_X_OFF | W_OFF => Some(0),
        H | T | B | CTR_Y | T_OFF | B_OFF | CTR_Y_OFF | H_OFF => Some(1),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reach {
    Own,
    Children,
    Below,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Set,
    Equal,
    AtLeast,
    AtMost,
}

/// Which nodes a constraint speaks of, seen from the node that holds it.
#[derive(Clone, Copy, Debug)]
pub struct Target<'a> {
    pub reach: Reach,
    pub name: Option<&'a str>,
    pub kind: Option<&'a str>,
}

impl Target<'_> {
    pub fn accepts(&self, name: &str, kind: Kind) -> bool {
        self.name.is_none_or(|want| want == name)
            && match self.kind {
                Some("node") => matches!(kind, Kind::Node | Kind::Doc | Kind::Asst),
                Some("sibTrans") => kind == Kind::SibTrans,
                Some("parTrans") => kind == Kind::ParTrans,
                Some("asst") => kind == Kind::Asst,
                Some("doc") => kind == Kind::Doc,
                Some("nonAsst") => kind != Kind::Asst,
                _ => true,
            }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Constraint<'a> {
    pub prop: usize,
    pub op: Op,
    pub target: Target<'a>,
    pub reference: Option<(usize, Target<'a>)>,
    pub factor: Option<f32>,
    pub value: Option<f32>,
    pub max: Option<f32>,
}

fn number(node: Node<'_>, name: &str) -> Option<f32> {
    match node.attribute(name)? {
        "INF" => Some(f32::INFINITY),
        text => text.parse::<f32>().ok().filter(|v| v.is_finite()),
    }
}

impl<'a> Constraint<'a> {
    pub fn read(node: Node<'a>) -> Option<Self> {
        if !node.is_element() {
            return None;
        }
        let property = |name: &str| NAMES.iter().position(|n| *n == name);
        let reach = |name: &str| match node.attribute(name) {
            Some("ch") => Reach::Children,
            Some("des") => Reach::Below,
            _ => Reach::Own,
        };
        let known = |name: &str| node.attribute(name).filter(|v| !v.is_empty());
        Some(Self {
            prop: property(node.attribute("type")?)?,
            op: match node.attribute("op") {
                Some("equ") => Op::Equal,
                Some("gte") => Op::AtLeast,
                Some("lte") => Op::AtMost,
                _ => Op::Set,
            },
            target: Target {
                reach: reach("for"),
                name: known("forName"),
                kind: known("ptType"),
            },
            reference: known("refType").and_then(property).map(|prop| {
                let target = Target {
                    reach: reach("refFor"),
                    name: known("refForName"),
                    kind: known("refPtType"),
                };
                (prop, target)
            }),
            factor: number(node, "fact"),
            value: number(node, "val"),
            max: number(node, "max"),
        })
    }
}
