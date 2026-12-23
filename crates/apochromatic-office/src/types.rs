//! Shapes and paint shared by the modules. Lengths are points; y grows down.

/// English Metric Units, as Office writes lengths, in a point.
pub const EMU: f32 = 12700.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// `x' = a*x + c*y + e`, `y' = b*x + d*y + f`, as in PDF.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine(pub [f32; 6]);

impl Affine {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub fn translate(x: f32, y: f32) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub fn scale(x: f32, y: f32) -> Self {
        Self([x, 0.0, 0.0, y, 0.0, 0.0])
    }

    /// Clockwise on screen, in degrees.
    pub fn rotate(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Self([cos, sin, -sin, cos, 0.0, 0.0])
    }

    /// Applies `self` first, then `next`.
    pub fn then(self, next: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [na, nb, nc, nd, ne, nf] = next.0;
        Self([
            a * na + b * nc,
            a * nb + b * nd,
            c * na + d * nc,
            c * nb + d * nd,
            e * na + f * nc + ne,
            e * nb + f * nd + nf,
        ])
    }

    pub fn apply(self, point: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point {
            x: a * point.x + c * point.y + e,
            y: b * point.x + d * point.y + f,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Curve(Point, Point, Point),
    Close,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path(pub Vec<Segment>);

impl Path {
    /// The same outline, further right by `x` and down by `y`.
    pub fn moved(&self, x: f32, y: f32) -> Self {
        let go = |p: Point| Point {
            x: p.x + x,
            y: p.y + y,
        };
        Self(
            self.0
                .iter()
                .map(|step| match *step {
                    Segment::Move(p) => Segment::Move(go(p)),
                    Segment::Line(p) => Segment::Line(go(p)),
                    Segment::Curve(a, b, p) => Segment::Curve(go(a), go(b), go(p)),
                    Segment::Close => Segment::Close,
                })
                .collect(),
        )
    }

    pub fn rect(rect: Rect) -> Self {
        let at = |x, y| Point { x, y };
        let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
        Self(vec![
            Segment::Move(at(rect.x, rect.y)),
            Segment::Line(at(right, rect.y)),
            Segment::Line(at(right, bottom)),
            Segment::Line(at(rect.x, bottom)),
            Segment::Close,
        ])
    }
}

/// Channels from 0 to 1, not premultiplied, in sRGB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}

impl Color {
    pub const BLACK: Self = Self::rgb(0.0, 0.0, 0.0);
    pub const WHITE: Self = Self::rgb(1.0, 1.0, 1.0);

    pub const fn rgb(red: f32, green: f32, blue: f32) -> Self {
        Self {
            red,
            green,
            blue,
            alpha: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Paint {
    Solid(Color),
    Gradient(Gradient),
    Pattern(Hatch),
}

/// A small two color pattern repeated over an area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hatch {
    /// Eight rows of eight pixels from the top, the leftmost the high bit;
    /// set ones are `front`.
    pub rows: [u8; 8],
    pub front: Color,
    pub back: Color,
}

impl Hatch {
    /// The color it has from afar.
    pub fn mean(&self) -> Color {
        let ink = self.rows.iter().map(|row| row.count_ones()).sum::<u32>() as f32 / 64.0;
        let blend = |back: f32, front: f32| back + (front - back) * ink;
        Color {
            red: blend(self.back.red, self.front.red),
            green: blend(self.back.green, self.front.green),
            blue: blend(self.back.blue, self.front.blue),
            alpha: blend(self.back.alpha, self.front.alpha),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    /// Offsets from 0 to 1, ascending; at least two.
    pub stops: Vec<(f32, Color)>,
    pub kind: GradientKind,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GradientKind {
    Linear { from: Point, to: Point },
    Radial { center: Point, radius: f32 },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub width: f32,
    pub paint: Paint,
    pub cap: Cap,
    pub join: Join,
    /// On and off lengths in points; empty for a solid line.
    pub dash: Vec<f32>,
}
