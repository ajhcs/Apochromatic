//! The forty named shapes of WordArt, as paths across a box.

use crate::types::Point;

/// Straight pieces a curved path is followed in.
const PIECES: usize = 64;

/// A path as points, with how far along it each is.
pub struct Track {
    points: Vec<Point>,
    along: Vec<f32>,
}

impl Track {
    fn new(points: Vec<Point>) -> Self {
        let mut total = 0.0;
        let mut along = Vec::with_capacity(points.len());
        let mut previous: Option<Point> = None;
        for point in &points {
            if let Some(from) = previous {
                total += (point.x - from.x).hypot(point.y - from.y);
            }
            along.push(total);
            previous = Some(*point);
        }
        Self { points, along }
    }

    /// The path moved sideways by `drop`: down, where it runs to the right.
    pub fn beside(&self, drop: f32) -> Self {
        let moved = |along: &f32| {
            let (place, way) = self.at(*along);
            Point {
                x: place.x - way.y * drop,
                y: place.y + way.x * drop,
            }
        };
        Self::new(self.along.iter().map(moved).collect())
    }

    pub fn length(&self) -> f32 {
        self.along.last().copied().unwrap_or(0.0)
    }

    /// The place `distance` along, and the direction there. Past an end the
    /// path goes on straight.
    pub fn at(&self, distance: f32) -> (Point, Point) {
        let last = self.points.len().saturating_sub(1);
        let next = self
            .along
            .partition_point(|along| *along < distance)
            .clamp(1, last.max(1));
        let (Some(a), Some(b)) = (self.points.get(next - 1), self.points.get(next)) else {
            let only = self.points.first().copied();
            let origin = Point { x: 0.0, y: 0.0 };
            return (only.unwrap_or(origin), Point { x: 1.0, y: 0.0 });
        };
        let step = (self.along[next] - self.along[next - 1]).max(1e-6);
        let share = (distance - self.along[next - 1]) / step;
        let way = Point {
            x: (b.x - a.x) / step,
            y: (b.y - a.y) / step,
        };
        let place = Point {
            x: a.x + (b.x - a.x) * share,
            y: a.y + (b.y - a.y) * share,
        };
        (place, way)
    }
}

/// What holds the text.
pub enum Guides {
    /// Top and bottom of each band.
    Bands(Vec<(Track, Track)>),
    /// Lines to walk along; the text hangs below them when set.
    Lines(Vec<(Track, bool)>),
}

/// The paths of the shape `name` across a box, with its adjustments.
pub fn guides(name: &str, width: f32, height: f32, adjust: [Option<f32>; 2]) -> Option<Guides> {
    let shape = Shape {
        w: width,
        h: height,
        adjust,
    };
    shape
        .straight(name)
        .or_else(|| shape.bent(name))
        .or_else(|| shape.round(name))
}

struct Shape {
    w: f32,
    h: f32,
    adjust: [Option<f32>; 2],
}

/// Turns of less than nothing are whole ones.
fn whole_turn(sweep: f32) -> f32 {
    let sweep = sweep.rem_euclid(360.0);
    if sweep < 0.01 { 360.0 } else { sweep }
}

impl Shape {
    /// The first adjustment as a share, or `other`, kept in its range.
    fn share(&self, other: f32, low: f32, high: f32) -> f32 {
        self.adjust[0].unwrap_or(other).clamp(low, high) / 100_000.0
    }

    /// The first adjustment as an angle in degrees.
    fn angle(&self, other: f32) -> f32 {
        (self.adjust[0].unwrap_or(other) / 60_000.0).rem_euclid(360.0)
    }

    /// The half width of the hole of a poured ring.
    fn hole(&self, other: f32) -> f32 {
        self.adjust[1].unwrap_or(other).clamp(0.0, 100_000.0) / 200_000.0
    }

    /// Straight pieces through points given as shares of the box.
    fn line(&self, points: &[(f32, f32)]) -> Track {
        let place = |(x, y): &(f32, f32)| Point {
            x: x * self.w,
            y: y * self.h,
        };
        Track::new(points.iter().map(place).collect())
    }

    fn flat(&self, y: f32) -> Track {
        self.line(&[(0.0, y), (1.0, y)])
    }

    /// Curves end to end: a start, then two controls and an end each.
    fn curve(&self, points: &[(f32, f32)]) -> Track {
        let mut out: Vec<(f32, f32)> = points.first().copied().into_iter().collect();
        for piece in points.windows(4).step_by(3) {
            for step in 1..=PIECES {
                let t = step as f32 / PIECES as f32;
                let s = 1.0 - t;
                let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
                let (mut x, mut y) = (0.0, 0.0);
                for (point, weight) in piece.iter().zip(weights) {
                    x += point.0 * weight;
                    y += point.1 * weight;
                }
                out.push((x, y));
            }
        }
        self.line(&out)
    }

    /// One arch from `side` at both ends to `middle`.
    fn bow(&self, side: f32, middle: f32) -> Track {
        let control = side + (middle - side) * 4.0 / 3.0;
        self.curve(&[
            (0.0, side),
            (1.0 / 3.0, control),
            (2.0 / 3.0, control),
            (1.0, side),
        ])
    }

    /// Part of the ellipse of half size `rx`, `ry` about the middle of the
    /// box at height `cy`, all shares; degrees run clockwise from the right.
    /// Angles are those seen on the drawn ellipse, not on its circle.
    fn arc(&self, (rx, ry): (f32, f32), cy: f32, from: f32, sweep: f32) -> Track {
        let count = PIECES * 2;
        let points: Vec<(f32, f32)> = (0..=count)
            .map(|step| {
                let turn = from + sweep * step as f32 / count as f32;
                let (sin, cos) = turn.to_radians().sin_cos();
                let (across, down) = (cos * ry * self.h, sin * rx * self.w);
                let length = across.hypot(down).max(1e-6);
                (0.5 + rx * across / length, cy + ry * down / length)
            })
            .collect();
        self.line(&points)
    }

    /// Clockwise from an angle to its mirror image, over the top.
    fn arch_up(&self, radius: f32, start: f32) -> Track {
        let sweep = whole_turn(180.0 - 2.0 * start);
        self.arc((radius, radius), 0.5, start, sweep)
    }

    /// The other way round, under the bottom, ending at an angle.
    fn arch_down(&self, radius: f32, end: f32) -> Track {
        let sweep = whole_turn(180.0 - 2.0 * end);
        self.arc((radius, radius), 0.5, 180.0 - end, -sweep)
    }

    /// Clockwise from an angle to the one below or above it.
    fn circle(&self, radius: f32, start: f32) -> Track {
        self.arc((radius, radius), 0.5, start, whole_turn(-2.0 * start))
    }

    /// `count` waves around the height `middle`, first up when `up`, pushed
    /// sideways by `lean`.
    fn wave(&self, middle: f32, reach: f32, count: usize, up: bool, lean: f32) -> Track {
        let swing = reach * 10.0 / 3.0 * if up { -1.0 } else { 1.0 };
        let (from, to) = (lean.max(0.0), 1.0 + lean.min(0.0));
        let step = (to - from) / (3 * count) as f32;
        let mut points = vec![(from, middle)];
        for wave in 0..count {
            let base = from + step * 3.0 * wave as f32;
            points.push((base + step, middle + swing));
            points.push((base + 2.0 * step, middle - swing));
            points.push((base + 3.0 * step, middle));
        }
        self.curve(&points)
    }

    fn waves(&self, other: f32, most: f32, count: usize, up: bool) -> Guides {
        let reach = self.share(other, 0.0, most);
        let lean = self.adjust[1].unwrap_or(0.0).clamp(-10_000.0, 10_000.0) / 50_000.0;
        Guides::Bands(vec![(
            self.wave(reach, reach, count, up, -lean),
            self.wave(1.0 - reach, reach, count, up, lean),
        )])
    }

    /// Shapes whose lines are straight.
    fn straight(&self, name: &str) -> Option<Guides> {
        let a = |other, low, high| self.share(other, low, high);
        let whole = |y: f32| vec![(0.0, y), (1.0, y)];
        let (top, bottom) = match name {
            "textPlain" => {
                let middle = a(50_000.0, 30_000.0, 70_000.0);
                let reach = 2.0 * middle.min(1.0 - middle);
                let left = |y| vec![(0.0, y), (reach, y)];
                let right = |y| vec![(1.0 - reach, y), (1.0, y)];
                if middle > 0.5 {
                    (left(0.0), right(1.0))
                } else {
                    (right(0.0), left(1.0))
                }
            }
            "textStop" => {
                let y = a(25_000.0, 0.0, 50_000.0);
                let (l, r) = (1.0 / 3.0, 2.0 / 3.0);
                (
                    vec![(0.0, y), (l, 0.0), (r, 0.0), (1.0, y)],
                    vec![(0.0, 1.0 - y), (l, 1.0), (r, 1.0), (1.0, 1.0 - y)],
                )
            }
            "textTriangle" => {
                let y = a(50_000.0, 0.0, 100_000.0);
                (vec![(0.0, y), (0.5, 0.0), (1.0, y)], whole(1.0))
            }
            "textTriangleInverted" => {
                let y = a(50_000.0, 0.0, 100_000.0);
                (whole(0.0), vec![(0.0, y), (0.5, 1.0), (1.0, y)])
            }
            "textChevron" => {
                let y = a(25_000.0, 0.0, 50_000.0);
                (
                    vec![(0.0, y), (0.5, 0.0), (1.0, y)],
                    vec![(0.0, 1.0), (0.5, 1.0 - y), (1.0, 1.0)],
                )
            }
            "textChevronInverted" => {
                let y = a(75_000.0, 50_000.0, 100_000.0);
                (
                    vec![(0.0, 0.0), (0.5, 1.0 - y), (1.0, 0.0)],
                    vec![(0.0, y), (0.5, 1.0), (1.0, y)],
                )
            }
            "textFadeRight" => {
                let y = a(33_333.0, 0.0, 49_999.0);
                (vec![(0.0, 0.0), (1.0, y)], vec![(0.0, 1.0), (1.0, 1.0 - y)])
            }
            "textFadeLeft" => {
                let y = a(33_333.0, 0.0, 49_999.0);
                (vec![(0.0, y), (1.0, 0.0)], vec![(0.0, 1.0 - y), (1.0, 1.0)])
            }
            "textFadeUp" => {
                let x = a(33_333.0, 0.0, 49_999.0);
                (vec![(x, 0.0), (1.0 - x, 0.0)], whole(1.0))
            }
            "textFadeDown" => {
                let x = a(33_333.0, 0.0, 49_999.0);
                (whole(0.0), vec![(x, 1.0), (1.0 - x, 1.0)])
            }
            "textSlantUp" => {
                let y = a(55_556.0, 0.0, 100_000.0);
                (vec![(0.0, y), (1.0, 0.0)], vec![(0.0, 1.0), (1.0, 1.0 - y)])
            }
            "textSlantDown" => {
                let y = a(44_444.0, 0.0, 100_000.0);
                (vec![(0.0, 0.0), (1.0, 1.0 - y)], vec![(0.0, y), (1.0, 1.0)])
            }
            "textCascadeUp" => {
                let y = a(44_444.0, 28_570.0, 100_000.0);
                (vec![(0.0, 0.7143), (1.0, 0.0)], vec![(0.0, 1.0), (1.0, y)])
            }
            "textCascadeDown" => {
                let y = a(44_444.0, 28_570.0, 100_000.0);
                (vec![(0.0, 0.0), (1.0, 0.7143)], vec![(0.0, y), (1.0, 1.0)])
            }
            _ => return None,
        };
        Some(Guides::Bands(vec![(self.line(&top), self.line(&bottom))]))
    }

    /// Shapes made of bows and waves.
    fn bent(&self, name: &str) -> Option<Guides> {
        let a = |other, low, high| self.share(other, low, high);
        let bands = match name {
            "textInflate" => {
                let y = a(18_750.0, 0.0, 20_000.0);
                vec![(self.bow(y, 0.0), self.bow(1.0 - y, 1.0))]
            }
            "textDeflate" => {
                let y = a(18_750.0, 0.0, 37_500.0);
                vec![(self.bow(0.0, y), self.bow(1.0, 1.0 - y))]
            }
            "textInflateTop" => {
                let y = a(40_000.0, 0.0, 50_000.0);
                vec![(self.bow(y, 0.0), self.flat(1.0))]
            }
            "textInflateBottom" => {
                let y = a(60_000.0, 50_000.0, 100_000.0);
                vec![(self.flat(0.0), self.bow(y, 1.0))]
            }
            "textDeflateTop" => {
                let y = a(50_000.0, 0.0, 93_750.0);
                vec![(self.bow(0.0, y), self.flat(1.0))]
            }
            "textDeflateBottom" => {
                let y = a(50_000.0, 6_250.0, 100_000.0);
                vec![(self.flat(0.0), self.bow(1.0, y))]
            }
            "textDeflateInflate" => {
                let y = a(35_000.0, 5_000.0, 95_000.0);
                vec![
                    (self.flat(0.0), self.bow(0.45, y - 0.05)),
                    (self.bow(0.55, y + 0.05), self.flat(1.0)),
                ]
            }
            "textDeflateInflateDeflate" => {
                let y = a(25_000.0, 3_000.0, 47_000.0);
                vec![
                    (self.flat(0.0), self.bow(0.3, y - 0.03)),
                    (self.bow(0.36, y + 0.03), self.bow(0.63, 0.97 - y)),
                    (self.bow(0.7, 1.03 - y), self.flat(1.0)),
                ]
            }
            "textCurveUp" | "textCurveDown" => {
                let y = a(45_977.0, 0.0, 56_338.0);
                let up = name == "textCurveUp";
                vec![(self.slope(0.0, y, up), self.slope(1.0 - y, y, up))]
            }
            "textCanUp" => {
                let y = 1.0 - a(85_714.0, 66_667.0, 100_000.0);
                let half = |at| self.arc((0.5, y.max(1e-4)), at, 180.0, 180.0);
                vec![(half(y), half(1.0))]
            }
            "textCanDown" => {
                let y = a(14_286.0, 0.0, 33_333.0);
                let half = |at| self.arc((0.5, y.max(1e-4)), at, 180.0, -180.0);
                vec![(half(0.0), half(1.0 - y))]
            }
            "textWave1" => return Some(self.waves(12_500.0, 20_000.0, 1, true)),
            "textWave2" => return Some(self.waves(12_500.0, 20_000.0, 1, false)),
            "textDoubleWave1" => return Some(self.waves(6_250.0, 12_500.0, 2, true)),
            "textWave4" => return Some(self.waves(6_250.0, 12_500.0, 2, false)),
            _ => return None,
        };
        Some(Guides::Bands(bands))
    }

    /// A slide that levels out, `drop` deep from the height `from`; mirrored
    /// for `up`.
    fn slope(&self, from: f32, drop: f32, up: bool) -> Track {
        let mut points = [
            (0.0, from),
            (1.0 / 3.0, from + 0.75 * drop),
            (2.0 / 3.0, from + 1.25 * drop),
            (1.0, from + drop),
        ];
        if up {
            points.reverse();
            points = points.map(|(x, y)| (1.0 - x, y));
        }
        self.curve(&points)
    }

    /// Shapes made of parts of ellipses.
    fn round(&self, name: &str) -> Option<Guides> {
        const HALF: f32 = 10_800_000.0;
        let lines = match name {
            "textArchUp" => vec![(self.arch_up(0.5, self.angle(HALF)), false)],
            "textArchDown" => vec![(self.arch_down(0.5, self.angle(0.0)), true)],
            "textCircle" => vec![(self.circle(0.5, self.angle(HALF)), false)],
            "textButton" => {
                let turn = self.angle(HALF);
                vec![
                    (self.arch_up(0.5, turn), false),
                    (self.flat(0.5), false),
                    (self.arch_down(0.5, turn - 180.0), true),
                ]
            }
            _ => return self.poured(name).map(Guides::Bands),
        };
        Some(Guides::Lines(lines))
    }

    fn poured(&self, name: &str) -> Option<Vec<(Track, Track)>> {
        let turn = self.angle(10_800_000.0);
        let ring = |sweep: f32| {
            let half = self.share(60_000.0, 50_000.0, 99_000.0) / 2.0;
            vec![(
                self.arc((0.5, half), half, 180.0, sweep),
                self.arc((0.5, half), 1.0 - half, 180.0, sweep),
            )]
        };
        let hole = self.hole(50_000.0);
        Some(match name {
            "textArchUpPour" => vec![(self.arch_up(0.5, turn), self.arch_up(hole, turn))],
            "textCirclePour" => vec![(self.circle(0.5, turn), self.circle(hole, turn))],
            "textArchDownPour" => {
                let (turn, hole) = (self.angle(0.0), self.hole(25_000.0));
                vec![(self.arch_down(hole, turn), self.arch_down(0.5, turn))]
            }
            "textButtonPour" => {
                let (band, under) = (hole / 2.0, turn - 180.0);
                vec![
                    (self.arch_up(0.5, turn), self.arch_up(hole, turn)),
                    (self.flat(0.5 - band), self.flat(0.5 + band)),
                    (self.arch_down(hole, under), self.arch_down(0.5, under)),
                ]
            }
            "textRingInside" => ring(360.0),
            "textRingOutside" => ring(-360.0),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: &str = "textPlain textStop textTriangle textTriangleInverted textChevron \
        textChevronInverted textRingInside textRingOutside textArchUp textArchDown textCircle \
        textButton textArchUpPour textArchDownPour textCirclePour textButtonPour textCurveUp \
        textCurveDown textCanUp textCanDown textWave1 textWave2 textDoubleWave1 textWave4 \
        textInflate textDeflate textInflateBottom textDeflateBottom textInflateTop \
        textDeflateTop textDeflateInflate textDeflateInflateDeflate textFadeRight textFadeLeft \
        textFadeUp textFadeDown textSlantUp textSlantDown textCascadeUp textCascadeDown";

    fn paths(name: &str, adjust: Option<f32>) -> Vec<Track> {
        match guides(name, 200.0, 100.0, [adjust, None]).expect(name) {
            Guides::Bands(bands) => bands.into_iter().flat_map(|(a, b)| [a, b]).collect(),
            Guides::Lines(lines) => lines.into_iter().map(|line| line.0).collect(),
        }
    }

    #[test]
    fn every_named_shape_has_paths_near_its_box() {
        assert_eq!(NAMES.split_whitespace().count(), 40);
        for name in NAMES.split_whitespace() {
            for adjust in [None, Some(0.0), Some(-1e9), Some(1e12)] {
                for point in paths(name, adjust).iter().flat_map(|track| &track.points) {
                    let near =
                        (-60.0..=260.0).contains(&point.x) && (-60.0..=160.0).contains(&point.y);
                    assert!(near, "{name} {adjust:?} {point:?}");
                }
            }
        }
        assert!(guides("textNoShape", 200.0, 100.0, [None; 2]).is_none());
    }

    #[test]
    fn an_arch_runs_over_the_top_and_a_smile_under_the_bottom() {
        for (name, y) in [("textArchUp", 0.0), ("textArchDown", 100.0)] {
            let track = paths(name, None).remove(0);
            let (middle, way) = track.at(track.length() / 2.0);
            assert!((middle.x - 100.0).abs() < 0.5, "{name} {middle:?}");
            assert!((middle.y - y).abs() < 0.5, "{name} {middle:?}");
            assert!(way.x > 0.99, "{name}");
        }
    }
}
