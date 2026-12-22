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

/// The diagram's own fill and outline, when it has any, as a `dsp:drawing` of
/// this size in points to go behind the drawing that was saved.
pub fn background(data: &str, width: f32, height: f32) -> Option<String> {
    let document = package::parse(data)?;
    let root = document.root_element();
    let size = [width, height].map(|v| v / solve::PT_PER_MM);
    emit::background_only(root, data, &namespaces_of(root), size)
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

    #[test]
    fn a_row_places_children_left_to_right() {
        let xml = run(&data(&["one", "two", "three"]), &layout("lin")).expect("laid out");
        let xs: Vec<f64> = boxes(&xml).iter().map(|(_, r)| r[0]).collect();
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
        assert_eq!(boxes(&xml).len(), 2);
        assert!(xml.contains("alpha"));
    }

    #[test]
    fn empty_data_draws_nothing_and_does_not_panic() {
        assert!(run("<x/>", &layout("lin")).is_none());
        assert!(run(&data(&[]), &layout("lin")).is_none());
    }

    /// Nodes named by letter below one another: `(name, parent)`.
    fn family(links: &[(&str, &str)], more: &str) -> String {
        let mut points = String::from(r#"<dgm:pt modelId="doc" type="doc"/>"#);
        let mut lines = String::new();
        for (i, (name, parent)) in links.iter().enumerate() {
            points.push_str(&format!(
                r#"<dgm:pt modelId="{name}"><dgm:t><a:bodyPr/><a:p><a:r><a:t>{name}</a:t></a:r></a:p></dgm:t></dgm:pt><dgm:pt modelId="p{i}" type="parTrans" cxnId="c{i}"/><dgm:pt modelId="s{i}" type="sibTrans" cxnId="c{i}"/>"#
            ));
            lines.push_str(&format!(
                r#"<dgm:cxn modelId="c{i}" srcId="{parent}" destId="{name}" srcOrd="{i}" destOrd="0" parTransId="p{i}" sibTransId="s{i}"/>"#
            ));
        }
        format!(
            r#"<dgm:dataModel {NS}><dgm:ptLst>{points}{more}</dgm:ptLst><dgm:cxnLst>{lines}</dgm:cxnLst></dgm:dataModel>"#
        )
    }

    /// Left, top, width and height of each shape that shows a word.
    fn boxes(xml: &str) -> Vec<(String, [f64; 4])> {
        let doc = package::parse(xml).expect("well formed");
        let shapes = doc.descendants().filter(|n| n.tag_name().name() == "sp");
        let mut out = Vec::new();
        for shape in shapes {
            let find = |name: &str| shape.descendants().find(|n| n.tag_name().name() == name);
            let Some(word) = find("t").and_then(|t| t.text()) else {
                continue;
            };
            let read = |name: &str, key: &str| -> f64 {
                find(name)
                    .and_then(|n| n.attribute(key)?.parse().ok())
                    .unwrap_or(f64::NAN)
            };
            let rect = [
                read("off", "x"),
                read("off", "y"),
                read("ext", "cx"),
                read("ext", "cy"),
            ];
            out.push((word.to_owned(), rect));
        }
        out
    }

    fn rect_of(boxes: &[(String, [f64; 4])], word: &str) -> [f64; 4] {
        boxes.iter().find(|(w, _)| w == word).expect("drawn").1
    }

    const TREE: &str = r#"<dgm:layoutNode name="root"><dgm:alg type="hierChild"/><dgm:shape/><dgm:presOf/><dgm:constrLst><dgm:constr type="w" for="des" forName="box" refType="w"/><dgm:constr type="h" for="des" forName="box" refType="w" refFor="des" refForName="box" fact="0.5"/><dgm:constr type="sibSp" refType="w" refFor="des" refForName="box" fact="0.2"/><dgm:constr type="sibSp" for="des" refType="w" refFor="des" refForName="box" fact="0.2"/><dgm:constr type="sp" for="des" refType="w" refFor="des" refForName="box" fact="0.2"/><dgm:constr type="primFontSz" for="des" forName="box" val="20"/></dgm:constrLst><dgm:forEach name="loop" axis="ch" ptType="node"><dgm:layoutNode name="branch"><dgm:alg type="hierRoot"/><dgm:shape/><dgm:presOf/><dgm:layoutNode name="box"><dgm:alg type="tx"/><dgm:shape type="rect"/><dgm:presOf axis="self"/></dgm:layoutNode><dgm:layoutNode name="below"><dgm:alg type="hierChild"/><dgm:shape/><dgm:presOf/><dgm:forEach name="again" ref="loop"/></dgm:layoutNode></dgm:layoutNode></dgm:forEach></dgm:layoutNode>"#;

    #[test]
    fn a_tree_puts_children_below_their_parent() {
        let layout = format!(r#"<dgm:layoutDef {NS} uniqueId="test">{TREE}</dgm:layoutDef>"#);
        let data = family(&[("a", "doc"), ("b", "a"), ("c", "a")], "");
        let boxes = boxes(&run(&data, &layout).expect("laid out"));
        let [a, b, c] = ["a", "b", "c"].map(|w| rect_of(&boxes, w));
        assert!(b[1] >= a[1] + a[3] && c[1] == b[1], "{boxes:?}");
        assert!(c[0] >= b[0] + b[2], "{boxes:?}");
        let middle = (b[0] + c[0] + c[2]) / 2.0;
        assert!((a[0] + a[2] / 2.0 - middle).abs() < 2000.0, "{boxes:?}");
    }

    #[test]
    fn a_pyramid_widens_downwards() {
        let layout = format!(
            r#"<dgm:layoutDef {NS} uniqueId="test"><dgm:layoutNode name="root"><dgm:alg type="pyra"><dgm:param type="linDir" val="fromB"/><dgm:param type="pyraLvlNode" val="level"/></dgm:alg><dgm:shape/><dgm:presOf/><dgm:forEach name="e" axis="ch" ptType="node"><dgm:layoutNode name="row"><dgm:alg type="composite"/><dgm:shape/><dgm:presOf/><dgm:layoutNode name="level"><dgm:alg type="tx"/><dgm:shape type="trapezoid"/><dgm:presOf axis="self"/></dgm:layoutNode></dgm:layoutNode></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"#
        );
        let boxes = boxes(&run(&data(&["a", "b", "c"]), &layout).expect("laid out"));
        let widths = ["a", "b", "c"].map(|w| rect_of(&boxes, w)[2]);
        assert!(widths[0] < widths[1] && widths[1] < widths[2], "{widths:?}");
    }

    #[test]
    fn the_authors_scale_changes_one_box() {
        let own = r#"<dgm:pt modelId="x" type="pres"><dgm:prSet presAssocID="a" presName="box" custScaleX="50000"/></dgm:pt>"#;
        let data = family(&[("a", "doc"), ("b", "doc")], own);
        let boxes = boxes(&run(&data, &layout("lin")).expect("laid out"));
        let (a, b) = (rect_of(&boxes, "a"), rect_of(&boxes, "b"));
        assert!((a[2] * 2.0 - b[2]).abs() < 2000.0, "{boxes:?}");
    }

    #[test]
    fn the_background_of_the_diagram_is_drawn() {
        let fill = r#"<dgm:bg><a:solidFill><a:srgbClr val="123456"/></a:solidFill></dgm:bg>"#;
        let data = data(&["a"]).replace("</dgm:dataModel>", &format!("{fill}</dgm:dataModel>"));
        assert!(
            run(&data, &layout("lin"))
                .expect("drawn")
                .contains("123456")
        );
    }

    #[test]
    fn a_saved_drawing_gets_only_the_background() {
        let plain = data(&["a"]);
        assert!(background(&plain, 100.0, 50.0).is_none());
        let fill = r#"<dgm:bg><a:solidFill><a:srgbClr val="123456"/></a:solidFill></dgm:bg>"#;
        let filled = plain.replace("</dgm:dataModel>", &format!("{fill}</dgm:dataModel>"));
        let xml = background(&filled, 100.0, 50.0).expect("a background");
        assert!(package::parse(&xml).is_some());
        assert_eq!(xml.matches("<dsp:sp ").count(), 1);
    }

    /// Each node is a label and an arrow from it, set right to left.
    fn arrows(own: &str, rtl: bool) -> (String, String) {
        let (from, rot) = if rtl { ("fromR", 180) } else { ("fromL", 0) };
        let layout = format!(
            r#"<dgm:layoutDef {NS} uniqueId="test"><dgm:layoutNode name="root"><dgm:alg type="lin"><dgm:param type="linDir" val="fromT"/></dgm:alg><dgm:shape/><dgm:presOf/><dgm:constrLst><dgm:constr type="w" for="ch" forName="row" refType="w"/><dgm:constr type="h" for="ch" forName="row" refType="h"/></dgm:constrLst><dgm:forEach name="e" axis="ch" ptType="node"><dgm:layoutNode name="row"><dgm:alg type="lin"><dgm:param type="linDir" val="{from}"/></dgm:alg><dgm:shape/><dgm:presOf/><dgm:constrLst><dgm:constr type="w" for="ch" forName="label" refType="w" fact="0.4"/><dgm:constr type="h" for="ch" forName="label" refType="h"/><dgm:constr type="w" for="ch" forName="arrow" refType="w" fact="0.6"/><dgm:constr type="h" for="ch" forName="arrow" refType="h"/><dgm:constr type="primFontSz" for="ch" forName="label" val="10"/><dgm:constr type="primFontSz" for="ch" forName="arrow" val="10"/></dgm:constrLst><dgm:layoutNode name="label"><dgm:alg type="tx"/><dgm:shape type="rect"/><dgm:presOf axis="self"/></dgm:layoutNode><dgm:layoutNode name="arrow"><dgm:alg type="tx"/><dgm:shape rot="{rot}" type="rightArrow"/><dgm:presOf axis="ch"/></dgm:layoutNode></dgm:layoutNode></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"#
        );
        (family(&[("a", "doc"), ("b", "a")], own), layout)
    }

    /// Left and right edge of the area the words of a shape have.
    fn words_of(xml: &str, word: &str) -> [f64; 2] {
        let doc = package::parse(xml).expect("well formed");
        let mut areas = doc
            .descendants()
            .filter(|n| n.tag_name().name() == "txXfrm")
            .filter(|n| {
                let mut near = n.parent().into_iter().flat_map(|p| p.descendants());
                near.any(|t| t.tag_name().name() == "t" && t.text() == Some(word))
            });
        let area = areas.next().expect("words");
        let read = |name: &str, key: &str| -> f64 {
            let node = area.children().find(|n| n.tag_name().name() == name);
            node.and_then(|n| n.attribute(key)?.parse().ok())
                .unwrap_or(f64::NAN)
        };
        [read("off", "x"), read("off", "x") + read("ext", "cx")]
    }

    #[test]
    fn right_to_left_arrows_keep_their_words_clear_of_the_label() {
        for rtl in [false, true] {
            let (data, layout) = arrows("", rtl);
            let xml = run(&data, &layout).expect("laid out");
            let boxes = boxes(&xml);
            let (label, arrow) = (rect_of(&boxes, "a"), rect_of(&boxes, "b"));
            let words = words_of(&xml, "b");
            // The head, which holds fewer words, is on the side away from
            // the label.
            let ends = [words[0] - arrow[0], arrow[0] + arrow[2] - words[1]];
            if rtl {
                assert!(words[1] <= label[0] + 2.0 && ends[0] > ends[1], "{boxes:?}");
            } else {
                assert!(words[0] >= label[0] + label[2] - 2.0 && ends[1] > ends[0]);
            }
        }
    }

    #[test]
    fn a_row_the_author_mirrored_by_hand_does_not_overlap() {
        // The label is moved past the arrow and the arrow back by the
        // label's size, both before the author's scale.
        let own = r#"<dgm:pt modelId="x" type="pres"><dgm:prSet presAssocID="a" presName="label" custScaleX="50000" custLinFactX="50000" custLinFactNeighborX="100000"/></dgm:pt><dgm:pt modelId="y" type="pres"><dgm:prSet presAssocID="a" presName="arrow" custFlipHor="1" custScaleX="120000" custLinFactNeighborX="-60000"/></dgm:pt>"#;
        let (data, layout) = arrows(own, false);
        let xml = run(&data, &layout).expect("laid out");
        let boxes = boxes(&xml);
        let (label, arrow) = (rect_of(&boxes, "a"), rect_of(&boxes, "b"));
        assert!(arrow[0] + arrow[2] <= label[0] + 2.0, "{boxes:?}");
        assert!(xml.contains(r#"flipH="1""#));
        let words = words_of(&xml, "b");
        assert!(words[0] - arrow[0] > arrow[0] + arrow[2] - words[1]);
    }

    #[test]
    fn odd_numbers_and_loops_do_no_harm() {
        let ring = family(&[("a", "b"), ("b", "a"), ("c", "doc")], "");
        let own = r#"<dgm:pt modelId="x" type="pres"><dgm:prSet presAssocID="a" presName="box" custScaleX="-9999999999" custScaleY="NaN" custLinFactX="1e39"/></dgm:pt>"#;
        let odd = family(&[("a", "doc")], own);
        for alg in [
            "lin",
            "snake",
            "cycle",
            "composite",
            "conn",
            "hierRoot",
            "hierChild",
            "pyra",
            "tx",
        ] {
            for fact in ["0", "-1", "1e38", "NaN", "INF"] {
                let layout = layout(alg).replace("0.25", fact);
                for data in [&ring, &odd] {
                    let _ = run(data, &layout);
                }
            }
        }
    }

    #[test]
    fn many_points_stay_within_bounds() {
        let words: Vec<String> = (0..2000).map(|i| format!("w{i}")).collect();
        let refs: Vec<&str> = words.iter().map(String::as_str).collect();
        let _ = run(&data(&refs), &layout("lin"));
    }
}
