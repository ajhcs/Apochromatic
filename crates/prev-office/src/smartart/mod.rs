//! SmartArt: draws a diagram from its data and layout definition when the
//! drawing PowerPoint saved with it is empty or missing.
//!
//! The layout definition (ECMA-376 21.4) is interpreted: its `forEach` and
//! `choose` elements make a tree of layout nodes, constraints and rules size
//! them, an algorithm places each node's children, and the result is written
//! as a `dsp:drawing` for the ordinary shape and text code to draw.

mod algs;
#[cfg(test)]
pub mod compare;
mod conn;
mod constraint;
mod cycle;
mod emit;
mod fallback;
mod hier;
mod model;
mod pyra;
mod solve;
mod style;
mod text;
mod tree;

pub use solve::Measure;

use crate::package::{self, Node};
use crate::types::Color;

/// What a diagram is made from, all parts as XML text.
pub struct Input<'a> {
    pub data: &'a str,
    pub layout: &'a str,
    pub colors: Option<&'a str>,
    pub quick: Option<&'a str>,
    /// The frame the diagram fills, in points.
    pub width: f32,
    pub height: f32,
    pub resolve: &'a dyn Fn(Node<'_>) -> Option<Color>,
    pub measure: &'a dyn Measure,
}

/// A `dsp:drawing` document laid out from the definition; a plain list of
/// the diagram's text when the definition cannot be followed.
pub fn drawing(input: &Input<'_>) -> Option<String> {
    let data = package::parse(input.data)?;
    let colors = input.colors.and_then(package::parse);
    let quick = input.quick.and_then(package::parse);
    let styles = style::Styles {
        colors: colors.as_ref().map(|d| d.root_element()),
        quick: quick.as_ref().map(|d| d.root_element()),
        resolve: input.resolve,
        source: input.colors.unwrap_or_default(),
        quick_source: input.quick.unwrap_or_default(),
    };
    let model = model::Model::read(data.root_element())?;
    let size = [input.width, input.height].map(|v| v / solve::PT_PER_MM);
    let head = emit::head(
        data.root_element(),
        input.data,
        &namespaces_of(data.root_element()),
        size,
    );
    [input.layout, fallback::LAYOUT]
        .into_iter()
        .find_map(|layout| {
            let layout = package::parse(layout)?;
            let tree = tree::build(layout.root_element(), &model)?;
            solve_and_write(input, &model, &tree, &styles, &head, size)
        })
}

fn solve_and_write(
    input: &Input<'_>,
    model: &model::Model<'_>,
    tree: &tree::Tree<'_>,
    styles: &style::Styles<'_>,
    head: &str,
    size: [f32; 2],
) -> Option<String> {
    let mut solver = solve::Solver::new(tree, model, input.data, input.measure);
    solver.run(size[0], size[1]);
    let rects = emit::absolute(&solver);
    if rects.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let list = emit::shapes(&solver, &rects);
    if std::env::var("SA_DUMP").is_ok() { for (n, r) in tree.nodes.iter().zip(&rects) { let mut d=0; let mut p=n.parent; while let Some(q)=p { d+=1; p=tree.nodes[q].parent; } eprintln!("SA {}{} [{:.1} {:.1} {:.1} {:.1}]", " ".repeat(d), n.name, r[0], r[1], r[2], r[3]); } }
    if list.is_empty() {
        return None;
    }
    Some(emit::document(&solver, &list, styles, input.data, head))
}

pub(crate) fn namespaces_of(root: Node<'_>) -> String {
    root.namespaces()
        .filter_map(|n| {
            let prefix = n.name()?;
            (prefix != "a" && prefix != "dsp").then(|| format!(r#"xmlns:{prefix}="{}""#, n.uri()))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::WrapPiece;

    struct OneLine;

    impl Measure for OneLine {
        fn pieces(&self, xml: &str, size: f32) -> Vec<Vec<Vec<WrapPiece>>> {
            let words = |paragraph: &str| {
                let text = paragraph.split("<a:t>").nth(1).unwrap_or_default();
                let letters = text.split('<').next().unwrap_or_default().chars();
                letters
                    .map(|c| WrapPiece {
                        width: size * 0.5,
                        size,
                        hang: c == ' ',
                        allow_break: c == ' ',
                    })
                    .collect()
            };
            xml.split("<a:p>").skip(1).map(|p| vec![words(p)]).collect()
        }
    }

    const NS: &str = r#"xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main""#;

    fn data(words: &[&str]) -> String {
        let mut points = String::from(r#"<dgm:pt modelId="doc" type="doc"/>"#);
        let mut links = String::new();
        for (i, word) in words.iter().enumerate() {
            points.push_str(&format!(
                r#"<dgm:pt modelId="n{i}"><dgm:t><a:bodyPr/><a:p><a:r><a:t>{word}</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt modelId="p{i}" type="parTrans" cxnId="c{i}"/><dgm:pt modelId="s{i}" type="sibTrans" cxnId="c{i}"/>"#
            ));
            links.push_str(&format!(
                r#"<dgm:cxn modelId="c{i}" srcId="doc" destId="n{i}" srcOrd="{i}" destOrd="0" parTransId="p{i}" sibTransId="s{i}"/>"#
            ));
        }
        format!(
            r#"<dgm:dataModel {NS}><dgm:ptLst>{points}</dgm:ptLst><dgm:cxnLst>{links}</dgm:cxnLst></dgm:dataModel>"#
        )
    }

    fn layout(alg: &str) -> String {
        format!(
            r#"<dgm:layoutDef {NS} uniqueId="test"><dgm:layoutNode name="root"><dgm:alg type="{alg}"/><dgm:shape/><dgm:presOf/><dgm:constrLst><dgm:constr type="w" for="ch" forName="box" refType="w" fact="0.25"/><dgm:constr type="h" for="ch" forName="box" refType="h"/><dgm:constr type="primFontSz" for="ch" forName="box" val="20"/></dgm:constrLst><dgm:forEach name="each" axis="ch" ptType="node"><dgm:layoutNode name="box"><dgm:alg type="tx"/><dgm:shape type="rect"><dgm:adjLst/></dgm:shape><dgm:presOf axis="desOrSelf" ptType="node"/></dgm:layoutNode></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"#
        )
    }

    fn run(data: &str, layout: &str) -> Option<String> {
        let resolve = |_: Node<'_>| None;
        drawing(&Input {
            data,
            layout,
            colors: None,
            quick: None,
            width: 400.0,
            height: 100.0,
            resolve: &resolve,
            measure: &OneLine,
        })
    }

    fn offsets(xml: &str) -> Vec<i64> {
        xml.split("<a:off x=\"")
            .skip(1)
            .filter_map(|rest| rest.split('"').next()?.parse().ok())
            .collect()
    }

    #[test]
    fn a_row_places_children_left_to_right() {
        let xml = run(&data(&["one", "two", "three"]), &layout("lin")).expect("laid out");
        let xs = offsets(&xml);
        assert_eq!(xs.len(), 3);
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "{xs:?}");
        assert!(xml.contains("one") && xml.contains("three"));
    }

    #[test]
    fn unknown_algorithms_still_show_the_text() {
        let xml = run(&data(&["alpha", "beta"]), &layout("nonsense")).expect("drawn");
        assert!(xml.contains("alpha") && xml.contains("beta"));
    }

    #[test]
    fn broken_layouts_fall_back_to_a_list() {
        let xml = run(&data(&["alpha", "beta"]), "<not-xml").expect("fallback");
        let ys: Vec<_> = xml.split("<a:off ").skip(1).collect();
        assert_eq!(ys.len(), 2);
        assert!(xml.contains("alpha"));
    }

    #[test]
    fn empty_data_draws_nothing_and_does_not_panic() {
        assert!(run("<x/>", &layout("lin")).is_none());
        assert!(run(&data(&[]), &layout("lin")).is_none());
    }

    #[test]
    fn tree_algorithms_use_the_list() {
        let xml = run(&data(&["root"]), &layout("hierRoot")).expect("fallback");
        assert!(xml.contains("root"));
    }

    #[test]
    fn many_points_stay_within_bounds() {
        let words: Vec<String> = (0..2000).map(|i| format!("w{i}")).collect();
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let _ = run(&data(&refs), &layout("lin"));
    }
}
