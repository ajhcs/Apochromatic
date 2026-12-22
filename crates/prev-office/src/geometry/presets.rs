//! The preset shapes of ECMA-376, written compactly in the language the
//! interpreter reads.
//!
//! One block per shape, separated by a blank line, headed by its name:
//! `a name value` is an adjustment with its default; `g` lists guides as
//! `name op arguments`; `t l t r b` is the text rectangle; `p` starts a
//! path (flags: `n` no fill, `s0` no stroke, `lt ll dk dl` fill shades,
//! `w=` `h=` its own size) followed by commands `M L A C Q Z`. Regular
//! polygons, stars, the sun and the numbered callouts are made by the
//! functions at the end.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use super::shapes::{self, Turn};

/// The text of a preset, `None` for names that are not presets.
pub fn definition(name: &str) -> Option<&'static str> {
    library().get(name).copied()
}

#[cfg(test)]
pub fn names() -> Vec<&'static str> {
    let mut found: Vec<&'static str> = library().keys().copied().collect();
    found.sort_unstable();
    found
}

fn library() -> &'static HashMap<&'static str, &'static str> {
    static LIBRARY: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let mut map = HashMap::new();
        for block in SOURCE
            .split("\n\n")
            .chain(SOURCE2.split("\n\n"))
            .chain(SOURCE3.split("\n\n"))
            .chain(shapes::HAND.split("\n\n"))
            .chain(generated().iter().map(String::as_str))
        {
            let block = block.trim_matches(['\n', ' ']);
            if let Some(name) = block.lines().next() {
                map.insert(name.trim(), block);
            }
        }
        map
    })
}

fn generated() -> &'static Vec<String> {
    static GENERATED: OnceLock<Vec<String>> = OnceLock::new();
    GENERATED.get_or_init(|| {
        let mut blocks = vec![
            polygon("pentagon", 5, -90.0),
            polygon("heptagon", 7, -90.0),
            polygon("decagon", 10, 0.0),
            sun(),
        ];
        blocks.push(shapes::gear("gear6", 6, 15000, 3526, 5358));
        blocks.push(shapes::gear("gear9", 9, 10000, 1763, 2679));
        for kind in [
            "Home",
            "Help",
            "Information",
            "BackPrevious",
            "ForwardNext",
            "Beginning",
            "End",
            "Return",
            "Document",
            "Sound",
            "Movie",
            "Blank",
        ] {
            blocks.push(shapes::action_button(kind));
        }
        blocks.push(shapes::ellipse_ribbon("ellipseRibbon", false));
        blocks.push(shapes::ellipse_ribbon("ellipseRibbon2", true));
        let turn = |transpose, flip_x, flip_y| Turn {
            transpose,
            flip_x,
            flip_y,
        };
        blocks.push(shapes::curved_arrow(
            "curvedRightArrow",
            turn(false, false, false),
        ));
        blocks.push(shapes::curved_arrow(
            "curvedLeftArrow",
            turn(false, true, false),
        ));
        blocks.push(shapes::curved_arrow(
            "curvedDownArrow",
            turn(true, false, false),
        ));
        blocks.push(shapes::curved_arrow(
            "curvedUpArrow",
            turn(true, false, true),
        ));
        for (points, adjust) in [
            (4, 12500),
            (5, 19098),
            (6, 28868),
            (7, 34601),
            (8, 37500),
            (10, 42533),
            (12, 37500),
            (16, 37500),
            (24, 37500),
            (32, 37500),
        ] {
            blocks.push(star(points, adjust));
        }
        for kind in [
            "callout",
            "borderCallout",
            "accentCallout",
            "accentBorderCallout",
        ] {
            for lines in 1..=3 {
                blocks.push(line_callout(kind, lines));
            }
        }
        blocks
    })
}

/// A regular polygon stretched to fill its box.
fn polygon(name: &str, count: u32, first_degrees: f64) -> String {
    let points: Vec<(f64, f64)> = (0..count)
        .map(|k| {
            let angle = (first_degrees + 360.0 * f64::from(k) / f64::from(count)).to_radians();
            (angle.cos(), angle.sin())
        })
        .collect();
    let (min_x, max_x) = extent(points.iter().map(|p| p.0));
    let (min_y, max_y) = extent(points.iter().map(|p| p.1));
    let mut text = format!("{name}\ng");
    for (k, (x, y)) in points.iter().enumerate() {
        let u = (x - min_x) / (max_x - min_x);
        let v = (y - min_y) / (max_y - min_y);
        let _ = write!(
            text,
            " x{k} */ w {} 1000000 y{k} */ h {} 1000000",
            (u * 1e6).round() as i64,
            (v * 1e6).round() as i64
        );
    }
    if name == "pentagon" {
        text.push_str(
            "\nt il it ir ib\ng il */ w 1 5 ir */ w 4 5 it */ h 27 100 ib */ h 97 100\np\nM x0 y0",
        );
    } else {
        text.push_str("\nt wd4 hd4 ir ib\ng ir */ w 3 4 ib */ h 3 4\np\nM x0 y0");
    }
    for k in 1..count {
        let _ = write!(text, " L x{k} y{k}");
    }
    text.push_str(" Z");
    text
}

fn extent(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::MAX, f64::MIN), |(low, high), value| {
        (low.min(value), high.max(value))
    })
}

/// A star whose outer points fill its box; `adjust` is the inner radius as
/// a share of the outer, in 50000ths.
fn star(count: u32, adjust: i64) -> String {
    let angles: Vec<f64> = (0..count)
        .map(|k| -90.0 + 360.0 * f64::from(k) / f64::from(count))
        .collect();
    let widest = angles
        .iter()
        .map(|a| a.to_radians().cos().abs())
        .fold(0.0, f64::max);
    let lowest = angles
        .iter()
        .map(|a| a.to_radians().sin())
        .fold(-1.0, f64::max);
    let horizontal = (100_000.0 / widest).round() as i64;
    let vertical = (200_000.0 / (1.0 + lowest)).round() as i64;
    let mut text = format!("star{count}\na adj {adjust}\n");
    let _ = writeln!(
        text,
        "g a pin 0 adj 50000 swd2 */ wd2 {horizontal} 100000 shd2 */ hd2 {vertical} 100000 \
         iwd2 */ swd2 a 50000 ihd2 */ shd2 a 50000"
    );
    text.push('g');
    for (k, angle) in angles.iter().enumerate() {
        let outer = (angle * 60_000.0).round() as i64;
        let inner = ((angle + 180.0 / f64::from(count)) * 60_000.0).round() as i64;
        let _ = write!(
            text,
            " ox{k} cos swd2 {outer} oy{k} sin shd2 {outer} ix{k} cos iwd2 {inner} iy{k} sin ihd2 {inner} \
             px{k} +- hc ox{k} 0 py{k} +- shd2 oy{k} 0 qx{k} +- hc ix{k} 0 qy{k} +- shd2 iy{k} 0"
        );
    }
    text.push_str(
        "\nt il it ir ib\ng il */ w 2 10 ir */ w 8 10 it */ h 2 10 ib */ h 8 10\np\nM px0 py0",
    );
    for k in 0..count {
        let _ = write!(text, " L qx{k} qy{k}");
        let next = (k + 1) % count;
        if next != 0 {
            let _ = write!(text, " L px{next} py{next}");
        }
    }
    text.push_str(" Z");
    text
}

/// Eight rays round a disc whose size is the adjustment. The rays are
/// triangles that do not touch the disc: their tips lie on the shape's
/// ellipse, their bases at 6/10 of it and 29/100 of it wide.
fn sun() -> String {
    let mut text = String::from(
        "sun\na adj 25000\ng a pin 12500 adj 46875 rx */ wd2 a 50000 ry */ hd2 a 50000 x0 +- hc 0 rx \
         dx */ rx 707107 1000000 dy */ ry 707107 1000000 il +- hc 0 dx it +- vc 0 dy \
         ir +- hc dx 0 ib +- vc dy 0\n",
    );
    text.push_str("t il it ir ib\np\nM x0 vc A rx ry cd2 cd4 A rx ry 3cd4 cd4 A rx ry 0 cd4 A rx ry cd4 cd4 Z\n");
    for k in 0..8 {
        let angle = f64::from(k) * 45.0_f64;
        let (sin, cos) = angle.to_radians().sin_cos();
        let (px, py) = (-sin * 0.145, cos * 0.145);
        let scale = |value: f64| (value * 1e6).round() as i64;
        let _ = writeln!(
            text,
            "g tx{k} */ wd2 {} 1000000 ty{k} */ hd2 {} 1000000 \
             ax{k} */ wd2 {} 1000000 ay{k} */ hd2 {} 1000000 \
             bx{k} */ wd2 {} 1000000 by{k} */ hd2 {} 1000000 \
             sx{k} +- hc tx{k} 0 sy{k} +- vc ty{k} 0 \
             mx{k} +- hc ax{k} 0 my{k} +- vc ay{k} 0 nx{k} +- hc bx{k} 0 ny{k} +- vc by{k} 0\n\
             p\nM sx{k} sy{k} L mx{k} my{k} L nx{k} ny{k} Z",
            scale(cos),
            scale(sin),
            scale(0.6 * cos + px),
            scale(0.6 * sin + py),
            scale(0.6 * cos - px),
            scale(0.6 * sin - py),
        );
    }
    text.pop();
    text
}

/// `callout1` to `accentBorderCallout3`: a box and a line of 1 to 3 parts.
fn line_callout(kind: &str, lines: usize) -> String {
    let values: &[i64] = match lines {
        1 => &[18750, -8333, 112_500, -38333],
        2 => &[18750, -8333, 18750, -16667, 112_500, -46667],
        _ => &[18750, -8333, 18750, -16667, 100_000, -16667, 112_963, -8333],
    };
    let mut text = format!("{kind}{lines}\n");
    for (k, value) in values.iter().enumerate() {
        let _ = writeln!(text, "a adj{} {value}", k + 1);
    }
    text.push('g');
    for k in 0..lines + 1 {
        let _ = write!(
            text,
            " y{k} */ h adj{} 100000 x{k} */ w adj{} 100000",
            2 * k + 1,
            2 * k + 2
        );
    }
    let boxed = kind.contains("Border") || kind == "borderCallout";
    text.push_str(if boxed { "\np\n" } else { "\np s0\n" });
    text.push_str("M l t L r t L r b L l b Z\np n\n");
    text.push_str("M x0 y0");
    for k in 1..=lines {
        let _ = write!(text, " L x{k} y{k}");
    }
    if kind.starts_with("accent") {
        text.push_str("\np n\nM x0 t L x0 b");
    }
    text
}

const SOURCE: &str = r"
rect
p
M l t L r t L r b L l b Z

roundRect
a adj 16667
g a pin 0 adj 50000 x1 */ ss a 100000 x2 +- r 0 x1 y2 +- b 0 x1 il */ x1 29289 100000 ir +- r 0 il ib +- b 0 il
t il il ir ib
p
M l x1 A x1 x1 cd2 cd4 L x2 t A x1 x1 3cd4 cd4 L r y2 A x1 x1 0 cd4 L x1 b A x1 x1 cd4 cd4 Z

snip1Rect
a adj 16667
g a pin 0 adj 50000 dx1 */ ss a 100000 x1 +- r 0 dx1 it */ dx1 1 2
t l it r b
p
M l t L x1 t L r dx1 L r b L l b Z

snip2SameRect
a adj1 16667
a adj2 0
g a1 pin 0 adj1 50000 a2 pin 0 adj2 50000 tx1 */ ss a1 100000 tx2 +- r 0 tx1 bx1 */ ss a2 100000 bx2 +- r 0 bx1 by1 +- b 0 bx1 it */ tx1 1 2 ib +- b 0 bx1
t l it r b
p
M tx1 t L tx2 t L r tx1 L r by1 L bx2 b L bx1 b L l by1 L l tx1 Z

snip2DiagRect
a adj1 0
a adj2 16667
g a1 pin 0 adj1 50000 a2 pin 0 adj2 50000 lx1 */ ss a1 100000 lx2 +- r 0 lx1 ly1 +- b 0 lx1 rx1 */ ss a2 100000 rx2 +- r 0 rx1 ry1 +- b 0 rx1
t l t r b
p
M lx1 t L rx2 t L r rx1 L r ly1 L lx2 b L rx1 b L l ry1 L l lx1 Z

snipRoundRect
a adj1 16667
a adj2 16667
g a1 pin 0 adj1 50000 a2 pin 0 adj2 50000 x1 */ ss a1 100000 dx2 */ ss a2 100000 x2 +- r 0 dx2
t l t r b
p
M l x1 A x1 x1 cd2 cd4 L x2 t L r dx2 L r b L l b Z

round1Rect
a adj 16667
g a pin 0 adj 50000 dx1 */ ss a 100000 x1 +- r 0 dx1 idx */ dx1 29289 100000
t l t ir b
g ir +- r 0 idx
p
M l t L x1 t A dx1 dx1 3cd4 cd4 L r b L l b Z

round2SameRect
a adj1 16667
a adj2 0
g a1 pin 0 adj1 50000 a2 pin 0 adj2 50000 tx1 */ ss a1 100000 tx2 +- r 0 tx1 bx1 */ ss a2 100000 by1 +- b 0 bx1 tdx */ tx1 29289 100000 bdx */ bx1 29289 100000 d +- tdx 0 bdx il ?: d tdx bdx ir +- r 0 il ib +- b 0 bdx
t il tdx ir ib
p
M tx1 t L tx2 t A tx1 tx1 3cd4 cd4 L r by1 A bx1 bx1 0 cd4 L bx1 b A bx1 bx1 cd4 cd4 L l tx1 A tx1 tx1 cd2 cd4 Z

round2DiagRect
a adj1 16667
a adj2 0
g a1 pin 0 adj1 50000 a2 pin 0 adj2 50000 x1 */ ss a1 100000 y1 */ ss a2 100000 x2 +- r 0 x1 y2 +- b 0 x1 x3 +- r 0 y1 y3 +- b 0 y1 dx */ x1 29289 100000 dy */ y1 29289 100000 d +- dx 0 dy il ?: d dx dy ir +- r 0 il ib +- b 0 il
t il il ir ib
p
M x1 t L x3 t A y1 y1 3cd4 cd4 L r y2 A x1 x1 0 cd4 L y1 b A y1 y1 cd4 cd4 L l x1 A x1 x1 cd2 cd4 Z

ellipse
g idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
t il it ir ib
p
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z

triangle
a adj 50000
g a pin 0 adj 100000 x1 */ w a 200000 x2 */ w a 100000 x3 +- x1 wd2 0
t x1 vc x3 b
p
M l b L x2 t L r b Z

rtTriangle
g it */ h 7 12 ir */ w 7 12 ib */ h 11 12 il */ w 1 12
t il it ir ib
p
M l b L l t L r b Z

parallelogram
a adj 25000
g maxAdj */ 100000 w ss a pin 0 adj maxAdj x1 */ ss a 200000 x2 */ ss a 100000 x6 +- r 0 x2 x5 +- r 0 x1
t x1 t x5 b
p
M l b L x2 t L r t L x6 b Z

trapezoid
a adj 25000
g maxAdj */ 50000 w ss a pin 0 adj maxAdj x2 */ ss a 100000 x3 +- r 0 x2 il */ wd3 a maxAdj it */ hd3 a maxAdj ir +- r 0 il
t il it ir b
p
M l b L x2 t L x3 t L r b Z

diamond
g ir */ w 3 4 ib */ h 3 4
t wd4 hd4 ir ib
p
M l vc L hc t L r vc L hc b Z

hexagon
a adj 25000
a vf 115470
g maxAdj */ 50000 w ss a pin 0 adj maxAdj x1 */ ss a 100000 x2 +- r 0 x1 shd2 */ hd2 vf 100000 dy1 sin shd2 3600000 y1 +- vc 0 dy1 y2 +- vc dy1 0 q1 */ maxAdj -1 2 q2 +- a q1 0 q3 ?: q2 4 2 q4 ?: q2 3 2 q5 ?: q2 q1 0 q6 +/ a q5 q1 q7 */ q6 q4 -1 q8 +- q3 q7 0 il */ w q8 24 it */ h q8 24 ir +- r 0 il ib +- b 0 it
t il it ir ib
p
M l vc L x1 y1 L x2 y1 L r vc L x2 y2 L x1 y2 Z

octagon
a adj 29289
g a pin 0 adj 50000 x1 */ ss a 100000 x2 +- r 0 x1 y2 +- b 0 x1 il */ x1 1 2 ir +- r 0 il ib +- b 0 il
t il il ir ib
p
M l x1 L x1 t L x2 t L r x1 L r y2 L x2 b L x1 b L l y2 Z

dodecagon
g x1 */ w 2894 21600 x2 */ w 7906 21600 x3 */ w 13694 21600 x4 */ w 18706 21600 y1 */ h 2894 21600 y2 */ h 7906 21600 y3 */ h 13694 21600 y4 */ h 18706 21600
t x1 y1 x4 y4
p
M l y2 L x1 y1 L x2 t L x3 t L x4 y1 L r y2 L r y3 L x4 y4 L x3 b L x2 b L x1 y4 L l y3 Z

pie
a adj1 0
a adj2 16200000
g stAng pin 0 adj1 21599999 enAng pin 0 adj2 21599999 sw1 +- enAng 0 stAng sw2 +- sw1 21600000 0 swAng ?: sw1 sw1 sw2 wt1 sin wd2 stAng ht1 cos hd2 stAng dx1 cat2 wd2 ht1 wt1 dy1 sat2 hd2 ht1 wt1 x1 +- hc dx1 0 y1 +- vc dy1 0
t l t r b
p
M x1 y1 A wd2 hd2 stAng swAng L hc vc Z

pieWedge
g il */ w 2929 10000 it */ h 2929 10000
t il it r b
p
M l b A w h cd2 cd4 L r b Z

chord
a adj1 2700000
a adj2 16200000
g stAng pin 0 adj1 21599999 enAng pin 0 adj2 21599999 sw1 +- enAng 0 stAng sw2 +- sw1 21600000 0 swAng ?: sw1 sw1 sw2 wt1 sin wd2 stAng ht1 cos hd2 stAng dx1 cat2 wd2 ht1 wt1 dy1 sat2 hd2 ht1 wt1 x1 +- hc dx1 0 y1 +- vc dy1 0
t l t r b
p
M x1 y1 A wd2 hd2 stAng swAng Z

teardrop
a adj 100000
g a pin 0 adj 200000 tx */ wd2 a 100000 ty */ hd2 a 100000 x1 +- hc tx 0 y1 +- vc 0 ty x2 +/ hc x1 2 y2 +/ vc y1 2 idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
t il it ir ib
p
M l vc A wd2 hd2 cd2 cd4 Q x2 t x1 y1 Q r y2 r vc A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z

frame
a adj1 12500
g a1 pin 0 adj1 50000 x1 */ ss a1 100000 x4 +- r 0 x1 y4 +- b 0 x1
t x1 x1 x4 y4
p
M l t L r t L r b L l b Z M x1 x1 L x1 y4 L x4 y4 L x4 x1 Z

halfFrame
a adj1 33333
a adj2 33333
g maxAdj2 */ 100000 w ss a2 pin 0 adj2 maxAdj2 maxAdj1 */ 100000 h ss a1 pin 0 adj1 maxAdj1 x1 */ ss a2 100000 y1 */ ss a1 100000 x2 */ w y1 h x3 +- r 0 x2 y2 */ h x1 w y3 +- b 0 y2
t l t r b
p
M l t L r t L x3 y1 L x1 y1 L x1 y3 L l b Z

corner
a adj1 50000
a adj2 50000
g maxAdj1 */ 100000 h ss a1 pin 0 adj1 maxAdj1 maxAdj2 */ 100000 w ss a2 pin 0 adj2 maxAdj2 x1 */ ss a2 100000 dy1 */ ss a1 100000 y1 +- b 0 dy1
t l y1 x1 b
p
M l t L x1 t L x1 y1 L r y1 L r b L l b Z

diagStripe
a adj 50000
g a pin 0 adj 100000 x2 */ w a 100000 y3 */ h a 100000 il */ x2 1 2 it */ y3 1 2
t il it hc vc
p
M l y3 L x2 t L r t L l b Z

plus
a adj 25000
g a pin 0 adj 50000 x1 */ ss a 100000 x2 +- r 0 x1 y2 +- b 0 x1
t x1 x1 x2 y2
p
M l x1 L x1 x1 L x1 t L x2 t L x2 x1 L r x1 L r y2 L x2 y2 L x2 b L x1 b L x1 y2 L l y2 Z

plaque
a adj 16667
g a pin 0 adj 50000 x1 */ ss a 100000 x2 +- r 0 x1 y2 +- b 0 x1 il */ x1 70711 100000 ir +- r 0 il ib +- b 0 il
t il il ir ib
p
M l x1 A x1 x1 cd4 -5400000 L x2 t A x1 x1 cd2 -5400000 L r y2 A x1 x1 3cd4 -5400000 L x1 b A x1 x1 0 -5400000 Z

can
a adj 25000
g maxAdj */ 50000 h ss a pin 0 adj maxAdj y1 */ ss a 200000 y2 +- y1 y1 0 y3 +- b 0 y1
t l y2 r y3
p s0
M l y1 A wd2 y1 cd2 cd2 L r y3 A wd2 y1 0 cd2 Z
p lt s0
M l y1 A wd2 y1 cd2 cd2 A wd2 y1 0 cd2 Z
p n
M l y1 A wd2 y1 cd2 cd2 A wd2 y1 0 cd2 M l y1 L l y3 A wd2 y1 cd2 -10800000 L r y1

cube
a adj 25000
g a pin 0 adj 100000 y1 */ ss a 100000 y4 +- b 0 y1 x4 +- r 0 y1
t l y1 x4 b
p s0
M l y1 L x4 y1 L x4 b L l b Z
p ll s0
M l y1 L y1 t L r t L x4 y1 Z
p dl s0
M x4 y1 L r t L r y4 L x4 b Z
p n
M l y1 L y1 t L r t L r y4 L x4 b L l b Z M l y1 L x4 y1 L r t M x4 y1 L x4 b

bevel
a adj 12500
g a pin 0 adj 50000 x1 */ ss a 100000 x2 +- r 0 x1 y2 +- b 0 x1
t x1 x1 x2 y2
p s0
M x1 x1 L x2 x1 L x2 y2 L x1 y2 Z
p ll s0
M l t L r t L x2 x1 L x1 x1 Z
p lt s0
M l t L x1 x1 L x1 y2 L l b Z
p dl s0
M l b L x1 y2 L x2 y2 L r b Z
p dk s0
M r t L r b L x2 y2 L x2 x1 Z
p n
M l t L r t L r b L l b Z M x1 x1 L x2 x1 L x2 y2 L x1 y2 Z M l t L x1 x1 M r t L x2 x1 M l b L x1 y2 M r b L x2 y2

donut
a adj 25000
g a pin 0 adj 50000 dr */ ss a 100000 iwd2 +- wd2 0 dr ihd2 +- hd2 0 dr idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
t il it ir ib
p
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z M dr vc A iwd2 ihd2 cd2 -5400000 A iwd2 ihd2 cd4 -5400000 A iwd2 ihd2 0 -5400000 A iwd2 ihd2 3cd4 -5400000 Z



blockArc
a adj1 10800000
a adj2 0
a adj3 25000
g stAng pin 0 adj1 21599999 istAng pin 0 adj2 21599999 a3 pin 0 adj3 50000 sw11 +- istAng 0 stAng sw12 +- sw11 21600000 0 swAng ?: sw11 sw11 sw12 iswAng +- 0 0 swAng wt1 sin wd2 stAng ht1 cos hd2 stAng dx1 cat2 wd2 ht1 wt1 dy1 sat2 hd2 ht1 wt1 x1 +- hc dx1 0 y1 +- vc dy1 0 dr */ ss a3 100000 iwd2 +- wd2 0 dr ihd2 +- hd2 0 dr wt2 sin iwd2 istAng ht2 cos ihd2 istAng dx2 cat2 iwd2 ht2 wt2 dy2 sat2 ihd2 ht2 wt2 x2 +- hc dx2 0 y2 +- vc dy2 0 wt3 sin wd2 istAng ht3 cos hd2 istAng dx3 cat2 wd2 ht3 wt3 dy3 sat2 hd2 ht3 wt3 x3 +- hc dx3 0 y3 +- vc dy3 0 wt4 sin iwd2 stAng ht4 cos ihd2 stAng dx4 cat2 iwd2 ht4 wt4 dy4 sat2 ihd2 ht4 wt4 x4 +- hc dx4 0 y4 +- vc dy4 0 hsw */ swAng 1 2 mAng +- stAng hsw 0 wt5 sin wd2 mAng ht5 cos hd2 mAng dx5 cat2 wd2 ht5 wt5 dy5 sat2 hd2 ht5 wt5 x5 +- hc dx5 0 y5 +- vc dy5 0 ma1 min x1 x2 ma2 min ma1 x3 ma3 min ma2 x4 il min ma3 x5 mb1 max x1 x2 mb2 max mb1 x3 mb3 max mb2 x4 ir max mb3 x5 mc1 min y1 y2 mc2 min mc1 y3 mc3 min mc2 y4 it min mc3 y5 md1 max y1 y2 md2 max md1 y3 md3 max md2 y4 ib max md3 y5
t il it ir ib
p
M x1 y1 A wd2 hd2 stAng swAng L x2 y2 A iwd2 ihd2 istAng iswAng Z

foldedCorner
a adj 16667
g a pin 0 adj 50000 dy2 */ ss a 100000 dy1 */ dy2 1 5 x1 +- r 0 dy2 x2 +- x1 dy1 0 y2 +- b 0 dy2 y1 +- y2 dy1 0
t l t r y2
p s0
M l t L r t L r y2 L x1 b L l b Z
p dl s0
M x1 b L x2 y1 L r y2 Z
p n
M x1 b L x2 y1 L r y2 L x1 b L l b L l t L r t L r y2

smileyFace
a adj 4653
g a pin -4653 adj 4653 ex */ w 7330 21600 ex2 */ w 14270 21600 ey */ h 7515 21600 erx */ w 1125 21600 ery */ h 1125 21600 my */ h 72 100 mx1 */ w 22 100 mx2 */ w 78 100 mc */ h a 25850 mcy +- my mc 0 il */ w 146 1000 ir */ w 854 1000 it */ h 146 1000 ib */ h 854 1000 exl +- ex 0 erx ex2l +- ex2 0 erx
t il it ir ib
p
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z
p dl
M exl ey A erx ery cd2 cd2 A erx ery 0 cd2 Z
p dl
M ex2l ey A erx ery cd2 cd2 A erx ery 0 cd2 Z
p n
M mx1 my Q hc mcy mx2 my

heart
g dx1 */ w 49 48 dx2 */ w 10 48 x1 +- hc 0 dx1 x2 +- hc 0 dx2 x3 +- hc dx2 0 x4 +- hc dx1 0 y1 */ h -12 48 ir */ w 3 4 ib */ h 3 4
t wd4 hd4 ir ib
p
M hc hd4 C x3 y1 x4 hd4 hc b C x1 hd4 x2 y1 hc hd4 Z

lightningBolt
t wd4 hd4 ir ib
g ir */ w 3 4 ib */ h 3 4
p w=21600 h=21600
M 8472 0 L 12860 6080 L 11050 6797 L 16577 12007 L 14767 12877 L 21600 21600 L 10450 14630 L 12167 13892 L 4000 10000 L 6000 9000 L 0 3800 L 6290 4800 Z

moon
a adj 50000
g a pin 0 adj 87500 xin */ w a 100000 rxin +- w 0 xin il */ xin 1 4
t il hd4 xin y3
g y3 */ h 3 4
p
M r b A w hd2 cd4 cd2 A rxin hd2 3cd4 -10800000 Z

cloud
g ir */ w 4 5 il */ w 1 5 it */ h 1 5 ib */ h 4 5
t il it ir ib
p w=43200 h=43200
M 3900 14370 A 6753 9190 -11429249 7426832 A 5333 7267 -8646143 5396714 A 4365 5945 -8748475 5983381 A 4857 6595 -7859164 7034504 A 5333 7273 -4722533 6541615 A 6775 9220 -2776035 7816140 A 5785 7867 37501 6842000 A 6752 9215 1347096 6910353 A 7720 10543 3974558 4542661 A 4360 5918 -16496525 8804134 A 4345 5945 -14809710 9151131 Z

arc
a adj1 16200000
a adj2 0
g stAng pin 0 adj1 21599999 enAng pin 0 adj2 21599999 sw11 +- enAng 0 stAng sw12 +- sw11 21600000 0 swAng ?: sw11 sw11 sw12 wt1 sin wd2 stAng ht1 cos hd2 stAng dx1 cat2 wd2 ht1 wt1 dy1 sat2 hd2 ht1 wt1 x1 +- hc dx1 0 y1 +- vc dy1 0
t l t r b
p s0
M x1 y1 A wd2 hd2 stAng swAng L hc vc Z
p n
M x1 y1 A wd2 hd2 stAng swAng

bracketPair
a adj 16667
g a pin 0 adj 50000 x1 */ ss a 100000 x2 +- r 0 x1 y2 +- b 0 x1 il */ x1 29289 100000 ir +- r 0 il ib +- b 0 il
t il il ir ib
p s0
M l x1 A x1 x1 cd2 cd4 L x2 t A x1 x1 3cd4 cd4 L r y2 A x1 x1 0 cd4 L x1 b A x1 x1 cd4 cd4 Z
p n
M x1 b A x1 x1 cd4 cd4 L l x1 A x1 x1 cd2 cd4 M x2 t A x1 x1 3cd4 cd4 L r y2 A x1 x1 0 cd4

bracePair
a adj 8333
g a pin 0 adj 25000 x1 */ ss a 100000 x2 */ x1 2 1 x3 +- r 0 x2 x4 +- r 0 x1 y2 +- vc 0 x1 y3 +- vc x1 0 y4 +- b 0 x1 il */ x1 29289 100000 ir +- r 0 il ib +- b 0 il
t il il ir ib
p s0
M x2 b A x1 x1 cd4 cd4 L x1 y3 A x1 x1 0 -5400000 A x1 x1 cd4 -5400000 L x1 x1 A x1 x1 cd2 cd4 L x3 t A x1 x1 3cd4 cd4 L x4 y2 A x1 x1 cd2 -5400000 A x1 x1 3cd4 -5400000 L x4 y4 A x1 x1 0 cd4 Z
p n
M x2 b A x1 x1 cd4 cd4 L x1 y3 A x1 x1 0 -5400000 A x1 x1 cd4 -5400000 L x1 x1 A x1 x1 cd2 cd4 M x3 t A x1 x1 3cd4 cd4 L x4 y2 A x1 x1 cd2 -5400000 A x1 x1 3cd4 -5400000 L x4 y4 A x1 x1 0 cd4

leftBracket
a adj 8333
g maxAdj */ 50000 h ss a pin 0 adj maxAdj y1 */ ss a 100000 y2 +- b 0 y1 dx1 cos w 2700000 dy1 sin y1 2700000 il +- r 0 dx1 it +- y1 0 dy1 ib +- b dy1 y1
t il it r ib
p s0
M r b A w y1 cd4 cd4 L l y1 A w y1 cd2 cd4 L r t Z
p n
M r b A w y1 cd4 cd4 L l y1 A w y1 cd2 cd4

rightBracket
a adj 8333
g maxAdj */ 50000 h ss a pin 0 adj maxAdj y1 */ ss a 100000 y2 +- b 0 y1 dx1 cos w 2700000 dy1 sin y1 2700000 ir */ dx1 1 1 it +- y1 0 dy1 ib +- b dy1 y1
t l it ir ib
p s0
M l t A w y1 3cd4 cd4 L r y2 A w y1 0 cd4 L l b Z
p n
M l t A w y1 3cd4 cd4 L r y2 A w y1 0 cd4

leftBrace
a adj1 8333
a adj2 50000
g a2 pin 0 adj2 100000 q1 +- 100000 0 a2 q2 min q1 a2 q3 */ q2 1 2 maxAdj1 */ q3 h ss a1 pin 0 adj1 maxAdj1 y1 */ ss a1 100000 y3 */ h a2 100000 y4 +- y3 y1 0 dx1 cos wd2 2700000 dy1 sin y1 2700000 il +- r 0 dx1 it +- y1 0 dy1 ib +- b dy1 y1
t il it r ib
p s0
M r b A wd2 y1 cd4 cd4 L hc y4 A wd2 y1 0 -5400000 A wd2 y1 cd4 -5400000 L hc y1 A wd2 y1 cd2 cd4 L r b Z
p n
M r b A wd2 y1 cd4 cd4 L hc y4 A wd2 y1 0 -5400000 A wd2 y1 cd4 -5400000 L hc y1 A wd2 y1 cd2 cd4

rightBrace
a adj1 8333
a adj2 50000
g a2 pin 0 adj2 100000 q1 +- 100000 0 a2 q2 min q1 a2 q3 */ q2 1 2 maxAdj1 */ q3 h ss a1 pin 0 adj1 maxAdj1 y1 */ ss a1 100000 y3 */ h a2 100000 y4 +- y3 y1 0 dx1 cos wd2 2700000 dy1 sin y1 2700000 ir */ dx1 1 1 it +- y1 0 dy1 ib +- b dy1 y1
t l it ir ib
p s0
M l b A wd2 y1 cd4 -5400000 L hc y4 A wd2 y1 cd2 cd4 A wd2 y1 cd4 cd4 L hc y1 A wd2 y1 0 -5400000 L l b Z
p n
M l b A wd2 y1 cd4 -5400000 L hc y4 A wd2 y1 cd2 cd4 A wd2 y1 cd4 cd4 L hc y1 A wd2 y1 0 -5400000

rightArrow
a adj1 50000
a adj2 50000
g maxAdj2 */ 100000 w ss a1 pin 0 adj1 100000 a2 pin 0 adj2 maxAdj2 dx1 */ ss a2 100000 x1 +- r 0 dx1 dy1 */ h a1 200000 y1 +- vc 0 dy1 y2 +- vc dy1 0 dx2 */ y1 dx1 hd2 x2 +- x1 dx2 0
t l y1 x2 y2
p
M l y1 L x1 y1 L x1 t L r vc L x1 b L x1 y2 L l y2 Z

leftArrow
a adj1 50000
a adj2 50000
g maxAdj2 */ 100000 w ss a1 pin 0 adj1 100000 a2 pin 0 adj2 maxAdj2 dx1 */ ss a2 100000 x1 +- l dx1 0 dy1 */ h a1 200000 y1 +- vc 0 dy1 y2 +- vc dy1 0 dx2 */ y1 dx1 hd2 x2 +- x1 0 dx2
t x2 y1 r y2
p
M l vc L x1 t L x1 y1 L r y1 L r y2 L x1 y2 L x1 b Z

upArrow
a adj1 50000
a adj2 50000
g maxAdj2 */ 100000 h ss a1 pin 0 adj1 100000 a2 pin 0 adj2 maxAdj2 dy2 */ ss a2 100000 y2 +- t dy2 0 dx1 */ w a1 200000 x1 +- hc 0 dx1 x2 +- hc dx1 0 dy1 */ x1 dy2 wd2 y1 +- y2 0 dy1
t x1 y1 x2 b
p
M hc t L r y2 L x2 y2 L x2 b L x1 b L x1 y2 L l y2 Z

downArrow
a adj1 50000
a adj2 50000
g maxAdj2 */ 100000 h ss a1 pin 0 adj1 100000 a2 pin 0 adj2 maxAdj2 dy1 */ ss a2 100000 y1 +- b 0 dy1 dx1 */ w a1 200000 x1 +- hc 0 dx1 x2 +- hc dx1 0 dy2 */ x1 dy1 wd2 y2 +- y1 dy2 0
t x1 t x2 y2
p
M x1 t L x2 t L x2 y1 L r y1 L hc b L l y1 L x1 y1 Z

leftRightArrow
a adj1 50000
a adj2 50000
g maxAdj2 */ 50000 w ss a1 pin 0 adj1 100000 a2 pin 0 adj2 maxAdj2 x1 */ ss a2 100000 x2 +- r 0 x1 dy1 */ h a1 200000 y1 +- vc 0 dy1 y2 +- vc dy1 0 dx1 */ y1 x1 hd2 x3 +- x1 dx1 0 x4 +- x2 0 dx1
t x3 y1 x4 y2
p
M l vc L x1 t L x1 y1 L x2 y1 L x2 t L r vc L x2 b L x2 y2 L x1 y2 L x1 b Z

upDownArrow
a adj1 50000
a adj2 50000
g maxAdj2 */ 50000 h ss a1 pin 0 adj1 100000 a2 pin 0 adj2 maxAdj2 y1 */ ss a2 100000 y4 +- b 0 y1 dx1 */ w a1 200000 x1 +- hc 0 dx1 x2 +- hc dx1 0 dy1 */ x1 y1 wd2 y2 +- y1 dy1 0 y3 +- y4 0 dy1
t x1 y2 x2 y3
p
M hc t L r y1 L x2 y1 L x2 y4 L r y4 L hc b L l y4 L x1 y4 L x1 y1 L l y1 Z

quadArrow
a adj1 22500
a adj2 22500
a adj3 22500
g a2 pin 0 adj2 50000 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 q1 +- 100000 0 a1 maxAdj3 */ q1 1 2 a3 pin 0 adj3 maxAdj3 x1 */ ss a3 100000 dx2 */ ss a2 100000 x2 +- hc 0 dx2 x5 +- hc dx2 0 dx3 */ ss a1 200000 x3 +- hc 0 dx3 x4 +- hc dx3 0 x6 +- r 0 x1 y2 +- vc 0 dx2 y5 +- vc dx2 0 y3 +- vc 0 dx3 y4 +- vc dx3 0 y6 +- b 0 x1
t x3 y3 x4 y4
p
M l vc L x1 y2 L x1 y3 L x3 y3 L x3 x1 L x2 x1 L hc t L x5 x1 L x4 x1 L x4 y3 L x6 y3 L x6 y2 L r vc L x6 y5 L x6 y4 L x4 y4 L x4 y6 L x5 y6 L hc b L x2 y6 L x3 y6 L x3 y4 L x1 y4 L x1 y5 Z

leftRightUpArrow
a adj1 25000
a adj2 25000
a adj3 25000
g a2 pin 0 adj2 50000 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 q1 +- 100000 0 a1 maxAdj3 */ q1 1 2 a3 pin 0 adj3 maxAdj3 x1 */ ss a3 100000 dx2 */ ss a2 100000 x2 +- hc 0 dx2 x5 +- hc dx2 0 dx3 */ ss a1 200000 x3 +- hc 0 dx3 x4 +- hc dx3 0 x6 +- r 0 x1 yc +- b 0 dx2 ya +- yc 0 dx2 yb +- yc 0 dx3 yd +- yc dx3 0
t x3 yb x4 yd
p
M l yc L x1 ya L x1 yb L x3 yb L x3 x1 L x2 x1 L hc t L x5 x1 L x4 x1 L x4 yb L x6 yb L x6 ya L r yc L x6 b L x6 yd L x1 yd L x1 b Z

leftUpArrow
a adj1 25000
a adj2 25000
a adj3 25000
g a2 pin 0 adj2 50000 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 a3 pin 0 adj3 50000 aw */ ss a2 100000 th2 */ ss a1 200000 ah */ ss a3 100000 xc +- r 0 aw yc +- b 0 aw tx1 +- xc th2 0 tx0 +- xc 0 th2 ty1 +- yc th2 0 ty0 +- yc 0 th2 ypt +- yc 0 aw xl +- xc 0 aw
t tx0 ty0 tx1 ty1
p
M xc t L r ah L tx1 ah L tx1 ty1 L ah ty1 L ah b L l yc L ah ypt L ah ty0 L tx0 ty0 L tx0 ah L xl ah Z

bentArrow
a adj1 25000
a adj2 25000
a adj3 25000
a adj4 43750
g a2 pin 0 adj2 50000 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 a3 pin 0 adj3 50000 th */ ss a1 100000 aw2 */ ss a2 100000 th2 */ th 1 2 dh2 +- aw2 0 th2 ah */ ss a3 100000 bw +- r 0 ah bh +- b 0 dh2 bs min bw bh maxAdj4 */ 100000 bs ss a4 pin 0 adj4 maxAdj4 bd */ ss a4 100000 bd3 +- bd 0 th bd2 max bd3 0 x3 +- th bd2 0 x4 +- r 0 ah y3 +- dh2 th 0 y4 +- y3 dh2 0 y5 +- dh2 bd 0
t l y3 x4 b
p
M l b L l y5 A bd bd cd2 cd4 L x4 dh2 L x4 t L r aw2 L x4 y4 L x4 y3 L x3 y3 A bd2 bd2 3cd4 -5400000 L th b Z

uturnArrow
a adj1 25000
a adj2 25000
a adj3 25000
a adj4 43750
a adj5 75000
g a2 pin 0 adj2 25000 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 q2 */ a1 ss h q3 +- 100000 0 q2 maxAdj3 */ q3 h ss a3 pin 0 adj3 maxAdj3 q1 +- a3 a1 0 minAdj5 */ q1 ss h a5 pin minAdj5 adj5 100000 th */ ss a1 100000 aw2 */ ss a2 100000 th2 */ th 1 2 dh2 +- aw2 0 th2 y5 */ h a5 100000 ah */ ss a3 100000 y4 +- y5 0 ah x9 +- r 0 dh2 bw */ x9 1 2 bs min bw y4 maxAdj4 */ bs 100000 ss a4 pin 0 adj4 maxAdj4 bd */ ss a4 100000 bd3 +- bd 0 th bd2 max bd3 0 x3 +- th bd2 0 x8 +- r 0 aw2 x6 +- x8 0 aw2 x7 +- x6 dh2 0 x4 +- x9 0 bd
t l t r b
p
M l b L l bd A bd bd cd2 cd4 L x4 t A bd bd 3cd4 cd4 L x9 y4 L r y4 L x8 y5 L x6 y4 L x7 y4 L x7 x3 A bd2 bd2 0 -5400000 L x3 th A bd2 bd2 3cd4 -5400000 L th b Z

bentUpArrow
a adj1 25000
a adj2 25000
a adj3 25000
g a1 pin 0 adj1 50000 a2 pin 0 adj2 50000 a3 pin 0 adj3 50000 th */ ss a1 100000 aw */ ss a2 100000 ah */ ss a3 100000 th2 */ th 1 2 xc +- r 0 aw tx0 +- xc 0 th2 tx1 +- xc th2 0 xh0 +- xc 0 aw yb +- b 0 th
t l yb tx1 b
p
M l yb L tx0 yb L tx0 ah L xh0 ah L xc t L r ah L tx1 ah L tx1 b L l b Z

stripedRightArrow
a adj1 50000
a adj2 50000
g a1 pin 0 adj1 100000 maxAdj2 */ 84375 w ss a2 pin 0 adj2 maxAdj2 x4 */ ss 5 32 dx5 */ ss a2 100000 x5 +- r 0 dx5 dy1 */ h a1 200000 y1 +- vc 0 dy1 y2 +- vc dy1 0 dx2 */ y1 dx5 hd2 x6 +- x5 dx2 0 x1 */ ss 1 32 x2 */ ss 1 16 x3 */ ss 3 32
t x4 y1 x6 y2
p
M l y1 L x1 y1 L x1 y2 L l y2 Z M x2 y1 L x3 y1 L x3 y2 L x2 y2 Z M x4 y1 L x5 y1 L x5 t L r vc L x5 b L x5 y2 L x4 y2 Z

notchedRightArrow
a adj1 50000
a adj2 50000
g a1 pin 0 adj1 100000 maxAdj2 */ 100000 w ss a2 pin 0 adj2 maxAdj2 dx2 */ ss a2 100000 x2 +- r 0 dx2 dy1 */ h a1 200000 y1 +- vc 0 dy1 y2 +- vc dy1 0 x1 */ dy1 1 1 dx3 */ y1 dx2 hd2 x3 +- x2 dx3 0
t x1 y1 x3 y2
p
M l y1 L x2 y1 L x2 t L r vc L x2 b L x2 y2 L l y2 L x1 vc Z

homePlate
a adj 50000
g maxAdj */ 100000 w ss a pin 0 adj maxAdj dx1 */ ss a 100000 x1 +- r 0 dx1 ir +/ x1 r 2
t l t ir b
p
M l t L x1 t L r vc L x1 b L l b Z

chevron
a adj 50000
g maxAdj */ 100000 w ss a pin 0 adj maxAdj x1 */ ss a 100000 x2 +- r 0 x1 x3 */ x2 1 2 dx +- x2 0 x1 il ?: dx x1 l ir ?: dx x2 r
t il t ir b
p
M l t L x2 t L r vc L x2 b L l b L x1 vc Z

rightArrowCallout
a adj1 25000
a adj2 25000
a adj3 25000
a adj4 64977
g maxAdj2 */ 50000 h ss a2 pin 0 adj2 maxAdj2 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 maxAdj3 */ 100000 w ss a3 pin 0 adj3 maxAdj3 q2 */ a3 ss w maxAdj4 +- 100000 0 q2 a4 pin 0 adj4 maxAdj4 dy1 */ ss a2 100000 dy2 */ ss a1 200000 y1 +- vc 0 dy1 y2 +- vc 0 dy2 y3 +- vc dy2 0 y4 +- vc dy1 0 dx3 */ ss a3 100000 x3 +- r 0 dx3 x2 */ w a4 100000
t l t x2 b
p
M l t L x2 t L x2 y2 L x3 y2 L x3 y1 L r vc L x3 y4 L x3 y3 L x2 y3 L x2 b L l b Z

leftArrowCallout
a adj1 25000
a adj2 25000
a adj3 25000
a adj4 64977
g maxAdj2 */ 50000 h ss a2 pin 0 adj2 maxAdj2 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 maxAdj3 */ 100000 w ss a3 pin 0 adj3 maxAdj3 q2 */ a3 ss w maxAdj4 +- 100000 0 q2 a4 pin 0 adj4 maxAdj4 dy1 */ ss a2 100000 dy2 */ ss a1 200000 y1 +- vc 0 dy1 y2 +- vc 0 dy2 y3 +- vc dy2 0 y4 +- vc dy1 0 x1 */ ss a3 100000 bw */ w a4 100000 x2 +- r 0 bw
t x2 t r b
p
M l vc L x1 y1 L x1 y2 L x2 y2 L x2 t L r t L r b L x2 b L x2 y3 L x1 y3 L x1 y4 Z

upArrowCallout
a adj1 25000
a adj2 25000
a adj3 25000
a adj4 64977
g maxAdj2 */ 50000 w ss a2 pin 0 adj2 maxAdj2 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 maxAdj3 */ 100000 h ss a3 pin 0 adj3 maxAdj3 q2 */ a3 ss h maxAdj4 +- 100000 0 q2 a4 pin 0 adj4 maxAdj4 dx1 */ ss a2 100000 dx2 */ ss a1 200000 x1 +- hc 0 dx1 x2 +- hc 0 dx2 x3 +- hc dx2 0 x4 +- hc dx1 0 dy3 */ ss a3 100000 bh */ h a4 100000 y2 +- b 0 bh
t l y2 r b
p
M l y2 L x2 y2 L x2 dy3 L x1 dy3 L hc t L x4 dy3 L x3 dy3 L x3 y2 L r y2 L r b L l b Z

downArrowCallout
a adj1 25000
a adj2 25000
a adj3 25000
a adj4 64977
g maxAdj2 */ 50000 w ss a2 pin 0 adj2 maxAdj2 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 maxAdj3 */ 100000 h ss a3 pin 0 adj3 maxAdj3 q2 */ a3 ss h maxAdj4 +- 100000 0 q2 a4 pin 0 adj4 maxAdj4 dx1 */ ss a2 100000 dx2 */ ss a1 200000 x1 +- hc 0 dx1 x2 +- hc 0 dx2 x3 +- hc dx2 0 x4 +- hc dx1 0 dy3 */ ss a3 100000 y3 +- b 0 dy3 y2 */ h a4 100000
t l t r y2
p
M l t L r t L r y2 L x3 y2 L x3 y3 L x4 y3 L hc b L x1 y3 L x2 y3 L x2 y2 L l y2 Z

leftRightArrowCallout
a adj1 25000
a adj2 25000
a adj3 25000
a adj4 48123
g maxAdj2 */ 50000 h ss a2 pin 0 adj2 maxAdj2 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 maxAdj3 */ 50000 w ss a3 pin 0 adj3 maxAdj3 q2 */ a3 ss wd2 maxAdj4 +- 100000 0 q2 a4 pin 0 adj4 maxAdj4 dy1 */ ss a2 100000 dy2 */ ss a1 200000 y1 +- vc 0 dy1 y2 +- vc 0 dy2 y3 +- vc dy2 0 y4 +- vc dy1 0 x1 */ ss a3 100000 x4 +- r 0 x1 dx2 */ w a4 200000 x2 +- hc 0 dx2 x3 +- hc dx2 0
t x2 t x3 b
p
M l vc L x1 y1 L x1 y2 L x2 y2 L x2 t L x3 t L x3 y2 L x4 y2 L x4 y1 L r vc L x4 y4 L x4 y3 L x3 y3 L x3 b L x2 b L x2 y3 L x1 y3 L x1 y4 Z

upDownArrowCallout
a adj1 25000
a adj2 25000
a adj3 25000
a adj4 48123
g maxAdj2 */ 50000 w ss a2 pin 0 adj2 maxAdj2 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 maxAdj3 */ 50000 h ss a3 pin 0 adj3 maxAdj3 q2 */ a3 ss hd2 maxAdj4 +- 100000 0 q2 a4 pin 0 adj4 maxAdj4 dx1 */ ss a2 100000 dx2 */ ss a1 200000 x1 +- hc 0 dx1 x2 +- hc 0 dx2 x3 +- hc dx2 0 x4 +- hc dx1 0 y1 */ ss a3 100000 y4 +- b 0 y1 dy2 */ h a4 200000 y2 +- vc 0 dy2 y3 +- vc dy2 0
t l y2 r y3
p
M hc t L x4 y1 L x3 y1 L x3 y2 L r y2 L r y3 L x3 y3 L x3 y4 L x4 y4 L hc b L x1 y4 L x2 y4 L x2 y3 L l y3 L l y2 L x2 y2 L x2 y1 L x1 y1 Z

quadArrowCallout
a adj1 18515
a adj2 18515
a adj3 18515
a adj4 48123
g a2 pin 0 adj2 25000 maxAdj1 */ a2 2 1 a1 pin 0 adj1 maxAdj1 maxAdj3 +- 50000 0 a2 a3 pin 0 adj3 maxAdj3 q2 */ a3 2 1 maxAdj4 +- 100000 0 q2 a4 pin a1 adj4 maxAdj4 x1 */ ss a3 100000 dxh */ ss a2 100000 dxs */ ss a1 200000 xh0 +- hc 0 dxh xh1 +- hc dxh 0 xs0 +- hc 0 dxs xs1 +- hc dxs 0 bw2 */ w a4 200000 bh2 */ h a4 200000 bx0 +- hc 0 bw2 bx1 +- hc bw2 0 by0 +- vc 0 bh2 by1 +- vc bh2 0 x2 +- r 0 x1 y2 +- b 0 x1 yh0 +- vc 0 dxh yh1 +- vc dxh 0 ys0 +- vc 0 dxs ys1 +- vc dxs 0
t bx0 by0 bx1 by1
p
M l vc L x1 yh0 L x1 ys0 L bx0 ys0 L bx0 by0 L xs0 by0 L xs0 x1 L xh0 x1 L hc t L xh1 x1 L xs1 x1 L xs1 by0 L bx1 by0 L bx1 ys0 L x2 ys0 L x2 yh0 L r vc L x2 yh1 L x2 ys1 L bx1 ys1 L bx1 by1 L xs1 by1 L xs1 y2 L xh1 y2 L hc b L xh0 y2 L xs0 y2 L xs0 by1 L bx0 by1 L bx0 ys1 L x1 ys1 L x1 yh1 Z
";

const SOURCE2: &str = r"
flowChartProcess
p
M l t L r t L r b L l b Z

flowChartAlternateProcess
g x2 +- r 0 ssd6 y2 +- b 0 ssd6 il */ ssd6 29289 100000 ir +- r 0 il ib +- b 0 il
t il il ir ib
p
M l ssd6 A ssd6 ssd6 cd2 cd4 L x2 t A ssd6 ssd6 3cd4 cd4 L r y2 A ssd6 ssd6 0 cd4 L ssd6 b A ssd6 ssd6 cd4 cd4 Z

flowChartDecision
g ir */ w 3 4 ib */ h 3 4
t wd4 hd4 ir ib
p
M l vc L hc t L r vc L hc b Z

flowChartInputOutput
g il */ w 1 5 ir */ w 4 5
t il t ir b
p w=5 h=5
M 0 5 L 1 0 L 5 0 L 4 5 Z

flowChartPredefinedProcess
g x2 */ w 1 8 x3 */ w 7 8
t x2 t x3 b
p
M l t L r t L r b L l b Z M x2 t L x2 b M x3 t L x3 b

flowChartInternalStorage
g x2 */ w 1 8 y2 */ h 1 8
t x2 y2 r b
p
M l t L r t L r b L l b Z M x2 t L x2 b M l y2 L r y2

flowChartDocument
g y1 */ h 17322 21600
t l t r y1
p w=21600 h=21600
M 0 0 L 21600 0 L 21600 17322 C 10800 17322 10800 23922 0 20172 Z

flowChartMultidocument
g y1 */ h 16009 21600
t l y2 x2 y1
g y2 */ h 3600 21600 x2 */ w 18600 21600
p s0 w=21600 h=21600
M 0 3600 L 1500 3600 L 1500 1800 L 3000 1800 L 3000 0 L 21600 0 L 21600 14409 L 20100 14409 L 20100 16009 L 18600 16009 L 18600 17810 C 11800 17810 11800 23810 0 20010 Z
p n w=21600 h=21600
M 0 3600 L 1500 3600 L 1500 1800 L 3000 1800 L 3000 0 L 21600 0 L 21600 14409 L 20100 14409 L 20100 16009 L 18600 16009 L 18600 17810 C 11800 17810 11800 23810 0 20010 Z M 1500 3600 L 18600 3600 L 18600 16009 M 3000 1800 L 20100 1800 L 20100 14409

flowChartTerminator
g il */ w 1018 21600 ir */ w 20582 21600 it */ h 3163 21600 ib */ h 18437 21600
t il it ir ib
p w=21600 h=21600
M 3475 0 L 18125 0 A 3475 10800 3cd4 cd2 L 3475 21600 A 3475 10800 cd4 cd2 Z

flowChartPreparation
g il */ w 1 5 ir */ w 4 5
t il t ir b
p w=10 h=10
M 0 5 L 2 0 L 8 0 L 10 5 L 8 10 L 2 10 Z

flowChartManualInput
g it */ h 1 5
t l it r b
p w=5 h=5
M 0 1 L 5 0 L 5 5 L 0 5 Z

flowChartManualOperation
g il */ w 1 5 ir */ w 4 5
t il t ir b
p w=5 h=5
M 0 0 L 5 0 L 4 5 L 1 5 Z

flowChartConnector
g idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
t il it ir ib
p
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z

flowChartOffpageConnector
g ib */ h 4 5
t l t r ib
p w=10 h=10
M 0 0 L 10 0 L 10 8 L 5 10 L 0 8 Z

flowChartPunchedCard
g it */ h 1 5
t l it r b
p w=5 h=5
M 0 1 L 1 0 L 5 0 L 5 5 L 0 5 Z

flowChartPunchedTape
g it */ h 2 10 ib */ h 8 10
t l it r ib
p w=20 h=20
M 0 2 A 5 2 cd2 -10800000 A 5 2 cd2 cd2 L 20 18 A 5 2 0 -10800000 A 5 2 0 cd2 Z

flowChartSummingJunction
g idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
t il it ir ib
p s0
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z
p n
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z M il it L ir ib M ir it L il ib

flowChartOr
g idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
t il it ir ib
p s0
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z
p n
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z M hc t L hc b M l vc L r vc

flowChartCollate
g ir */ w 3 4 ib */ h 3 4
t wd4 hd4 ir ib
p w=2 h=2
M 0 0 L 2 0 L 1 1 L 2 2 L 0 2 L 1 1 Z

flowChartSort
g ir */ w 3 4 ib */ h 3 4
t wd4 hd4 ir ib
p s0
M l vc L hc t L r vc L hc b Z
p n
M l vc L hc t L r vc L hc b Z M l vc L r vc

flowChartExtract
g il */ w 1 4 ir */ w 3 4
t il vc ir b
p w=2 h=2
M 1 0 L 2 2 L 0 2 Z

flowChartMerge
g il */ w 1 4 ir */ w 3 4
t il t ir vc
p w=2 h=2
M 0 0 L 2 0 L 1 2 Z

flowChartOnlineStorage
g il */ w 3 18 ir */ w 15 18
t il t ir b
p w=21600 h=21600
M 3600 0 L 21600 0 A 3600 10800 3cd4 -10800000 L 3600 21600 A 3600 10800 cd4 cd2 Z

flowChartDelay
g ir */ w 3 4
t l t ir b
p w=21600 h=21600
M 0 0 L 10800 0 A 10800 10800 3cd4 cd2 L 0 21600 Z

flowChartMagneticTape
g idx cos wd2 2700000 idy sin hd2 2700000 ang1 at2 w h ib +- vc idy 0 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0
t il it ir ib
p
M hc b A wd2 hd2 cd4 cd4 A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 ang1 L r ib L r b Z

flowChartMagneticDisk
g y1 */ h 1 6 y2 */ h 2 6 y3 */ h 5 6
t l y2 r y3
p s0
M l y1 A wd2 y1 cd2 cd2 L r y3 A wd2 y1 0 cd2 Z
p lt s0
M l y1 A wd2 y1 cd2 cd2 A wd2 y1 0 cd2 Z
p n
M l y1 A wd2 y1 cd2 cd2 A wd2 y1 0 cd2 M l y1 L l y3 A wd2 y1 cd2 -10800000 L r y1

flowChartMagneticDrum
g x1 */ w 1 6 x2 +- r 0 x1 il */ w 1 6 ir */ w 4 6
t il t ir b
p s0
M x1 t L x2 t A x1 hd2 3cd4 cd2 L x1 b A x1 hd2 cd4 cd2 Z
p n
M x1 t L x2 t A x1 hd2 3cd4 cd2 L x1 b A x1 hd2 cd4 cd2 Z M x2 t A x1 hd2 3cd4 -10800000

flowChartDisplay
g il */ w 1 6 ir */ w 5 6
t il t ir b
p w=6 h=6
M 0 3 L 1 0 L 5 0 A 1 3 3cd4 cd2 L 1 6 Z

flowChartSequentialAccessStorage
g idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
t il it ir ib
p
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z M hc b L r b

mathPlus
a adj1 23520
g a1 pin 0 adj1 73490 dx1 */ w 73490 200000 dy1 */ h 73490 200000 dx2 */ ss a1 200000 x1 +- hc 0 dx1 x2 +- hc 0 dx2 x3 +- hc dx2 0 x4 +- hc dx1 0 y1 +- vc 0 dy1 y2 +- vc 0 dx2 y3 +- vc dx2 0 y4 +- vc dy1 0
t x1 y2 x4 y3
p
M x1 y2 L x2 y2 L x2 y1 L x3 y1 L x3 y2 L x4 y2 L x4 y3 L x3 y3 L x3 y4 L x2 y4 L x2 y3 L x1 y3 Z

mathMinus
a adj1 23520
g a1 pin 0 adj1 100000 dy1 */ h a1 200000 dx1 */ w 73490 200000 x1 +- hc 0 dx1 x2 +- hc dx1 0 y1 +- vc 0 dy1 y2 +- vc dy1 0
t x1 y1 x2 y2
p
M x1 y1 L x2 y1 L x2 y2 L x1 y2 Z

mathMultiply
a adj1 23520
g a1 pin 0 adj1 51965 th */ ss a1 100000 t2 */ th 1 2 phi at2 w h dl mod w h 0 hl */ dl 3675 10000 ca cos 1 phi sa sin 1 phi ux */ hl ca 1 uy */ hl sa 1 tx */ t2 sa 1 ty */ t2 ca 1 k */ t2 1 ca m */ t2 1 sa
g x1 +- hc ux 0 y1 +- vc 0 uy x1a +- x1 0 tx x1b +- x1 tx 0 y1a +- y1 0 ty y1b +- y1 ty 0 x2 +- hc 0 ux y2 +- vc uy 0 y2a +- y2 0 ty y2b +- y2 ty 0 x2a +- x2 0 tx x2b +- x2 tx 0 xr +- hc m 0 xl +- hc 0 m yt +- vc 0 k yb +- vc k 0
t l t r b
p
M hc yt L x1a y1a L x1b y1b L xr vc L x1b y2a L x1a y2b L hc yb L x2b y2b L x2a y2a L xl vc L x2a y1b L x2b y1a Z

mathDivide
a adj1 23520
a adj2 5880
a adj3 11760
g a1 pin 1000 adj1 36745 ma1 +- 0 0 a1 ma3h +/ 73490 ma1 4 ma3w */ 36745 w h maxAdj3 min ma3h ma3w a3 pin 1000 adj3 maxAdj3 m4a3 */ -4 a3 1 maxAdj2 +- 73490 m4a3 a1 a2 pin 0 adj2 maxAdj2 dy1 */ h a1 200000 yg */ h a2 100000 rad */ h a3 100000 dx1 */ w 73490 200000 y3 +- vc 0 dy1 y4 +- vc dy1 0 a +- yg rad 0 y2 +- y3 0 a y1 +- y2 0 rad y5 +- b 0 y2 y6 +- y5 0 rad x1 +- hc 0 dx1 x3 +- hc dx1 0
t l t r b
p
M hc y1 A rad rad 3cd4 21599999 Z M hc y6 A rad rad 3cd4 21599999 Z M x1 y3 L x3 y3 L x3 y4 L x1 y4 Z

mathEqual
a adj1 23520
a adj2 11760
g a1 pin 0 adj1 50000 a1x2 */ a1 2 1 mAdj2 +- 100000 0 a1x2 a2 pin 0 adj2 mAdj2 dy1 */ h a1 100000 dy2 */ h a2 200000 dx1 */ w 73490 200000 y2 +- vc 0 dy2 y3 +- vc dy2 0 y1 +- y2 0 dy1 y4 +- y3 dy1 0 x1 +- hc 0 dx1 x2 +- hc dx1 0
t x1 y1 x2 y4
p
M x1 y1 L x2 y1 L x2 y2 L x1 y2 Z M x1 y3 L x2 y3 L x2 y4 L x1 y4 Z

mathNotEqual
a adj1 23520
a adj2 6600000
a adj3 11760
g a1 pin 0 adj1 50000 a2 pin 4200000 adj2 6600000 a1x2 */ a1 2 1 mAdj3 +- 100000 0 a1x2 a3 pin 0 adj3 mAdj3 dy1 */ h a1 100000 dy2 */ h a3 200000 dx1 */ w 73490 200000 y2 +- vc 0 dy2 y3 +- vc dy2 0 y1 +- y2 0 dy1 y4 +- y3 dy1 0 x1 +- hc 0 dx1 x2 +- hc dx1 0
g sn sin 100000 a2 cs cos 100000 a2 acs abs cs hwx */ dy1 50000 sn hwc */ dy1 acs 200000 lhn +- vc 0 hwc lh */ lhn 100000 sn lux */ lh cs 100000 luy */ lh sn 100000 hnx */ dy1 sn 200000 hny */ dy1 cs -200000
g tcx +- hc 0 lux tcy +- vc 0 luy tlx +- tcx 0 hnx tly +- tcy 0 hny trx +- tcx hnx 0 try +- tcy hny 0 bcx +- hc lux 0 bcy +- vc luy 0 blx +- bcx 0 hnx bly +- bcy 0 hny brx +- bcx hnx 0 bry +- bcy hny 0
g d1 +- y1 0 vc k1 */ d1 cs sn c1 +- hc k1 0 l1 +- c1 0 hwx r1 +- c1 hwx 0 d2 +- y2 0 vc k2 */ d2 cs sn c2 +- hc k2 0 l2 +- c2 0 hwx r2 +- c2 hwx 0 d3 +- y3 0 vc k3 */ d3 cs sn c3 +- hc k3 0 l3 +- c3 0 hwx r3 +- c3 hwx 0 d4 +- y4 0 vc k4 */ d4 cs sn c4 +- hc k4 0 l4 +- c4 0 hwx r4 +- c4 hwx 0
t x1 y1 x2 y4
p
M x1 y1 L l1 y1 L tlx tly L trx try L r1 y1 L x2 y1 L x2 y2 L r2 y2 L r3 y3 L x2 y3 L x2 y4 L r4 y4 L brx bry L blx bly L l4 y4 L x1 y4 L x1 y3 L l3 y3 L l2 y2 L x1 y2 Z





wave
a adj1 12500
a adj2 0
g a1 pin 0 adj1 20000 y1 */ h a1 100000 dy2 */ y1 10 3 y2 +- y1 0 dy2 y3 +- y1 dy2 0 y4 +- b 0 y1 dl +- y4 0 y1 y2b +- y2 dl 0 y3b +- y3 dl 0 x1 */ w 1 3 x2 */ w 2 3 ir */ w 9 10 il */ w 1 10
t il y1 ir y4
p
M l y1 C x1 y2 x2 y3 r y1 L r y4 C x2 y3b x1 y2b l y4 Z

doubleWave
a adj1 6250
a adj2 0
g a1 pin 0 adj1 12500 y1 */ h a1 100000 dy2 */ y1 10 3 y2 +- y1 0 dy2 y3 +- y1 dy2 0 y4 +- b 0 y1 dl +- y4 0 y1 y2b +- y2 dl 0 y3b +- y3 dl 0 x1 */ w 1 6 x2 */ w 1 3 x3 */ w 2 3 x4 */ w 5 6 ir */ w 9 10 il */ w 1 10
t il y1 ir y4
p
M l y1 C x1 y2 x2 y3 hc y1 C x3 y2 x4 y3 r y1 L r y4 C x4 y3b x3 y2b hc y4 C x2 y3b x1 y2b l y4 Z

wedgeRectCallout
a adj1 -20833
a adj2 62500
g dxPos */ w adj1 100000 dyPos */ h adj2 100000 xPos +- hc dxPos 0 yPos +- vc dyPos 0 dq */ dxPos h w ady abs dyPos adq abs dq dz +- ady 0 adq xg1 ?: dxPos 7 2 xg2 ?: dxPos 10 5 x1 */ w xg1 12 x2 */ w xg2 12 yg1 ?: dyPos 7 2 yg2 ?: dyPos 10 5 y1 */ h yg1 12 y2 */ h yg2 12 t1 ?: dxPos l xPos xl ?: dz l t1 t2 ?: dyPos x1 xPos xt ?: dz t2 x1 t3 ?: dxPos xPos r xr ?: dz r t3 t4 ?: dyPos xPos x1 xb ?: dz t4 x1 t5 ?: dxPos y1 yPos yl ?: dz y1 t5 t6 ?: dyPos t yPos yt ?: dz t6 t t7 ?: dxPos yPos y1 yr ?: dz y1 t7 t8 ?: dyPos yPos b yb ?: dz t8 b
t l t r b
p
M l t L x1 t L xt yt L x2 t L r t L r y1 L xr yr L r y2 L r b L x2 b L xb yb L x1 b L l b L l y2 L xl yl L l y1 Z

wedgeRoundRectCallout
a adj1 -20833
a adj2 62500
a adj3 16667
g dxPos */ w adj1 100000 dyPos */ h adj2 100000 xPos +- hc dxPos 0 yPos +- vc dyPos 0 dq */ dxPos h w ady abs dyPos adq abs dq dz +- ady 0 adq xg1 ?: dxPos 7 2 xg2 ?: dxPos 10 5 x1 */ w xg1 12 x2 */ w xg2 12 yg1 ?: dyPos 7 2 yg2 ?: dyPos 10 5 y1 */ h yg1 12 y2 */ h yg2 12 t1 ?: dxPos l xPos xl ?: dz l t1 t2 ?: dyPos x1 xPos xt ?: dz t2 x1 t3 ?: dxPos xPos r xr ?: dz r t3 t4 ?: dyPos xPos x1 xb ?: dz t4 x1 t5 ?: dxPos y1 yPos yl ?: dz y1 t5 t6 ?: dyPos t yPos yt ?: dz t6 t t7 ?: dxPos yPos y1 yr ?: dz y1 t7 t8 ?: dyPos yPos b yb ?: dz t8 b u1 */ ss adj3 100000 u2 +- r 0 u1 v2 +- b 0 u1 il */ u1 29289 100000 ir +- r 0 il ib +- b 0 il
t il il ir ib
p
M l u1 A u1 u1 cd2 cd4 L x1 t L xt yt L x2 t L u2 t A u1 u1 3cd4 cd4 L r y1 L xr yr L r y2 L r v2 A u1 u1 0 cd4 L x2 b L xb yb L x1 b L u1 b A u1 u1 cd4 cd4 L l y2 L xl yl L l y1 Z

wedgeEllipseCallout
a adj1 -20833
a adj2 62500
g dxPos */ w adj1 100000 dyPos */ h adj2 100000 xPos +- hc dxPos 0 yPos +- vc dyPos 0 sdx */ dxPos h 1 sdy */ dyPos w 1 pang at2 sdx sdy stAng +- pang 660000 0 enAng +- pang 0 660000 dx1 cos wd2 stAng dy1 sin hd2 stAng x1 +- hc dx1 0 y1 +- vc dy1 0 dx2 cos wd2 enAng dy2 sin hd2 enAng x2 +- hc dx2 0 y2 +- vc dy2 0 stAng1 at2 dx1 dy1 enAng1 at2 dx2 dy2 swAng1 +- enAng1 0 stAng1 swAng2 +- swAng1 21600000 0 swAng ?: swAng1 swAng1 swAng2 idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
t il it ir ib
p
M x1 y1 A wd2 hd2 stAng1 swAng L xPos yPos Z

cloudCallout
a adj1 -20833
a adj2 62500
g dxPos */ w adj1 100000 dyPos */ h adj2 100000 xPos +- hc dxPos 0 yPos +- vc dyPos 0 c1x */ dxPos 62 100 c1y */ dyPos 62 100 c2x */ dxPos 80 100 c2y */ dyPos 80 100 x1 +- hc c1x 0 y1 +- vc c1y 0 x2 +- hc c2x 0 y2 +- vc c2y 0 r1 */ ss 7 100 r2 */ ss 45 1000 r3 */ ss 3 100 x1l +- x1 0 r1 x2l +- x2 0 r2 x3l +- xPos 0 r3 il */ w 1 5 ir */ w 4 5 it */ h 1 5 ib */ h 4 5 sw */ w 80 100 sh */ h 80 100
t il it ir ib
p w=43200 h=43200
M 3900 14370 A 6753 9190 -11429249 7426832 A 5333 7267 -8646143 5396714 A 4365 5945 -8748475 5983381 A 4857 6595 -7859164 7034504 A 5333 7273 -4722533 6541615 A 6775 9220 -2776035 7816140 A 5785 7867 37501 6842000 A 6752 9215 1347096 6910353 A 7720 10543 3974558 4542661 A 4360 5918 -16496525 8804134 A 4345 5945 -14809710 9151131 Z
p
M x1l y1 A r1 r1 cd2 cd4 A r1 r1 3cd4 cd4 A r1 r1 0 cd4 A r1 r1 cd4 cd4 Z M x2l y2 A r2 r2 cd2 cd4 A r2 r2 3cd4 cd4 A r2 r2 0 cd4 A r2 r2 cd4 cd4 Z M x3l yPos A r3 r3 cd2 cd4 A r3 r3 3cd4 cd4 A r3 r3 0 cd4 A r3 r3 cd4 cd4 Z

line
p n
M l t L r b

lineInv
p n
M l b L r t

straightConnector1
p n
M l t L r b

bentConnector2
p n
M l t L r t L r b

bentConnector3
a adj1 50000
g x1 */ w adj1 100000
p n
M l t L x1 t L x1 b L r b

bentConnector4
a adj1 50000
a adj2 50000
g x1 */ w adj1 100000 y2 */ h adj2 100000
p n
M l t L x1 t L x1 y2 L r y2 L r b

bentConnector5
a adj1 50000
a adj2 50000
a adj3 50000
g x1 */ w adj1 100000 x3 */ w adj3 100000 y2 */ h adj2 100000
p n
M l t L x1 t L x1 y2 L x3 y2 L x3 b L r b

curvedConnector2
p n
M l t C wd2 t r hd2 r b

curvedConnector3
a adj1 50000
g x2 */ w adj1 100000 x1 +/ l x2 2 x3 +/ r x2 2 y3 */ h 3 4
p n
M l t C x1 t x2 hd4 x2 vc C x2 y3 x3 b r b

curvedConnector4
a adj1 50000
a adj2 50000
g x2 */ w adj1 100000 x1 +/ l x2 2 x3 +/ r x2 2 x4 +/ x2 x3 2 x5 +/ x3 r 2 y4 */ h adj2 100000 y1 +/ t y4 2 y2 */ y1 1 2 y3 +/ y1 y4 2 y5 +/ b y4 2
p n
M l t C x1 t x2 y2 x2 y1 C x2 y3 x4 y4 x3 y4 C x5 y4 r y5 r b

curvedConnector5
a adj1 50000
a adj2 50000
a adj3 50000
g x3 */ w adj1 100000 x6 */ w adj3 100000 x1 +/ x3 x6 2 x2 +/ l x3 2 x4 +/ x3 x1 2 x5 +/ x6 x1 2 x7 +/ x6 r 2 y4 */ h adj2 100000 y1 +/ t y4 2 y2 +/ t y1 2 y3 +/ y1 y4 2 y5 +/ y4 b 2 y6 +/ y4 y5 2 y7 +/ y5 b 2
p n
M l t C x2 t x3 y2 x3 y1 C x3 y3 x4 y4 x1 y4 C x5 y4 x6 y6 x6 y5 C x6 y7 x7 b r b

chartX
p s0
M l t L r t L r b L l b Z
p n
M l t L r b M r t L l b

chartPlus
p s0
M l t L r t L r b L l b Z
p n
M hc t L hc b M l vc L r vc

chartStar
p s0
M l t L r t L r b L l b Z
p n
M hc t L hc b M l vc L r vc M l t L r b M r t L l b
";

const SOURCE3: &str = r"








circularArrow
a adj1 12500
a adj2 1142319
a adj3 20457681
a adj4 10800000
a adj5 12500
g a5 pin 0 adj5 25000 maxAdj1 */ a5 2 1 a1 pin 0 adj1 maxAdj1 enAng pin 1 adj3 21599999 stAng pin 0 adj4 21599999 th */ ss a1 100000 ah */ ss a5 100000 th2 */ th 1 2 rwm +- wd2 0 ah rhm +- hd2 0 ah rwo +- rwm th2 0 rho +- rhm th2 0 rwi +- rwm 0 th2 rhi +- rhm 0 th2 rwh1 +- rwm ah 0 rhh1 +- rhm ah 0 rwh2 +- rwm 0 ah rhh2 +- rhm 0 ah sw1 +- enAng 0 stAng sw2 +- sw1 21600000 0 swAng ?: sw1 sw1 sw2 iswAng +- 0 0 swAng tipAng +- enAng adj2 0
g sw_s sin rwo stAng sh_s cos rho stAng sdx cat2 rwo sh_s sw_s sdy sat2 rho sh_s sw_s sx +- hc sdx 0 sy +- vc sdy 0
g sw_a sin rwh1 enAng sh_a cos rhh1 enAng adx cat2 rwh1 sh_a sw_a ady sat2 rhh1 sh_a sw_a ax +- hc adx 0 ay +- vc ady 0
g sw_t sin rwm tipAng sh_t cos rhm tipAng tdx cat2 rwm sh_t sw_t tdy sat2 rhm sh_t sw_t tx +- hc tdx 0 ty +- vc tdy 0
g sw_b sin rwh2 enAng sh_b cos rhh2 enAng bdx cat2 rwh2 sh_b sw_b bdy sat2 rhh2 sh_b sw_b bx +- hc bdx 0 by +- vc bdy 0
g sw_i sin rwi enAng sh_i cos rhi enAng idx cat2 rwi sh_i sw_i idy sat2 rhi sh_i sw_i ix +- hc idx 0 iy +- vc idy 0
t l t r b
p
M sx sy A rwo rho stAng swAng L ax ay L tx ty L bx by L ix iy A rwi rhi enAng iswAng Z
";

#[cfg(test)]
mod tests {
    use super::*;

    /// Every name of ECMA-376's `ST_ShapeType`.
    const SHAPE_TYPES: &str = "line lineInv triangle rtTriangle rect diamond parallelogram \
        trapezoid nonIsoscelesTrapezoid pentagon hexagon heptagon octagon decagon dodecagon \
        star4 star5 star6 star7 star8 star10 star12 star16 star24 star32 roundRect round1Rect \
        round2SameRect round2DiagRect snipRoundRect snip1Rect snip2SameRect snip2DiagRect \
        plaque ellipse teardrop homePlate chevron pieWedge pie blockArc donut noSmoking \
        rightArrow leftArrow upArrow downArrow stripedRightArrow notchedRightArrow bentUpArrow \
        leftRightArrow upDownArrow leftUpArrow leftRightUpArrow quadArrow leftArrowCallout \
        rightArrowCallout upArrowCallout downArrowCallout leftRightArrowCallout \
        upDownArrowCallout quadArrowCallout bentArrow uturnArrow circularArrow \
        leftCircularArrow leftRightCircularArrow curvedRightArrow curvedLeftArrow \
        curvedUpArrow curvedDownArrow swooshArrow cube can lightningBolt heart sun moon \
        smileyFace irregularSeal1 irregularSeal2 foldedCorner bevel frame halfFrame corner \
        diagStripe chord arc leftBracket rightBracket leftBrace rightBrace bracketPair \
        bracePair straightConnector1 bentConnector2 bentConnector3 bentConnector4 \
        bentConnector5 curvedConnector2 curvedConnector3 curvedConnector4 curvedConnector5 \
        callout1 callout2 callout3 accentCallout1 accentCallout2 accentCallout3 \
        borderCallout1 borderCallout2 borderCallout3 accentBorderCallout1 \
        accentBorderCallout2 accentBorderCallout3 wedgeRectCallout wedgeRoundRectCallout \
        wedgeEllipseCallout cloudCallout cloud ribbon ribbon2 ellipseRibbon ellipseRibbon2 \
        leftRightRibbon verticalScroll horizontalScroll wave doubleWave plus \
        flowChartProcess flowChartAlternateProcess flowChartDecision flowChartInputOutput \
        flowChartPredefinedProcess flowChartInternalStorage flowChartDocument \
        flowChartMultidocument flowChartTerminator flowChartPreparation flowChartManualInput \
        flowChartManualOperation flowChartConnector flowChartOffpageConnector \
        flowChartPunchedCard flowChartPunchedTape flowChartSummingJunction flowChartOr \
        flowChartCollate flowChartSort flowChartExtract flowChartMerge flowChartOfflineStorage \
        flowChartOnlineStorage flowChartDelay flowChartMagneticTape flowChartMagneticDisk \
        flowChartMagneticDrum flowChartDisplay funnel gear6 gear9 mathPlus mathMinus \
        mathMultiply mathDivide mathEqual mathNotEqual cornerTabs squareTabs plaqueTabs \
        chartX chartStar chartPlus actionButtonHome actionButtonHelp actionButtonInformation \
        actionButtonBackPrevious actionButtonForwardNext actionButtonBeginning \
        actionButtonEnd actionButtonReturn actionButtonDocument actionButtonSound \
        actionButtonMovie actionButtonBlank";

    #[test]
    fn every_shape_type_has_its_own_definition() {
        let all: Vec<&str> = SHAPE_TYPES.split_whitespace().collect();
        assert_eq!(all.len(), 187);
        // A plain rectangle is the one shape whose definition is the fallback.
        let missing: Vec<&&str> = all
            .iter()
            .filter(|name| {
                **name != "rect"
                    && definition(name).is_none_or(|text| text.lines().next() != Some(**name))
            })
            .collect();
        assert!(missing.is_empty(), "{} missing: {missing:?}", missing.len());
    }
}
