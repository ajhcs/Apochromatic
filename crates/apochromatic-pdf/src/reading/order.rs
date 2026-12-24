//! The order of the runs on a line, with the parts of its equations.

use super::accents::is_combining;
use super::build::Piece;
use super::copy::is_unspaced;
use super::math::{self, Side};
use super::stacks::Stacked;
use super::{Letter, Part, Shape};
use crate::geometry::Rect;

/// Letters at the end of a word that is no name of a quantity: what is set
/// high after it is a mark of a note.
const WORD: usize = 4;

/// Puts the runs of a line in reading order.
pub(super) struct Order<'a> {
    letters: &'a [Letter],
    em: f32,
    /// Whether small letters may be indices and exponents.
    scripts: bool,
    /// The number of the first run of the line.
    start: usize,
    pub pieces: Vec<Piece>,
    /// Pieces with a space before them because they start a row.
    pub row_starts: Vec<usize>,
    pub parts: Vec<Part>,
}

impl<'a> Order<'a> {
    pub fn new(letters: &'a [Letter], em: f32, start: usize, scripts: bool) -> Self {
        Self {
            letters,
            em,
            scripts,
            start,
            pieces: Vec::new(),
            row_starts: Vec::new(),
            parts: Vec::new(),
        }
    }

    /// Adds the pieces of a line or of a row in a group.
    pub fn expand(&mut self, line: Vec<Piece>) {
        // The full-size piece before, and the index or exponent on it that
        // is still open.
        let mut base: Option<Base> = None;
        // Its indices and exponents, which may be above each other.
        let mut scripts: Vec<(Shape, Vec<Piece>)> = Vec::new();
        let mut after_stack = false;
        let mut end = f32::MIN;
        let mut last = usize::MAX;
        for piece in line {
            // Letters that lean leave a gap that MuPDF takes for a space.
            let gap = piece.rect.x0 - end;
            let spaced = piece.spaced && last == piece.letters.start && gap > self.em * 0.22;
            let shape = (base.as_ref())
                .filter(|base| {
                    // Room is left around the signs in "n → ∞".
                    let most = if scripts.is_empty() { 0.35 } else { 0.55 };
                    // Letters that start before the last ones end are on
                    // another line, or drawn into them as in "LaTeX". An
                    // index and an exponent both start behind their base.
                    let behind = |x: f32| piece.rect.x0 > x - self.em * 0.25;
                    gap < self.em * most
                        && !spaced
                        && (behind(end) || !scripts.is_empty() && behind(base.rect.x1))
                })
                .and_then(|base| base.shape_of(&piece, self.letters));
            (end, last) = (piece.rect.x1, piece.letters.end);
            if let Some(shape) = shape {
                match scripts.iter_mut().find(|(other, _)| *other == shape) {
                    Some((_, pieces)) => pieces.push(piece),
                    None => scripts.push((shape, vec![piece])),
                }
                continue;
            }
            self.close(&mut scripts);
            base = Base::new(&piece, self.letters, self.em).filter(|_| self.scripts);
            if after_stack {
                self.row_starts.push(piece.id);
            }
            after_stack = matches!(
                piece.stacked,
                Some(Stacked::Fraction(_) | Stacked::Limits(_))
            );
            self.piece(piece);
        }
        self.close(&mut scripts);
    }

    /// Adds the indices and exponents of one base, the lower ones first.
    fn close(&mut self, scripts: &mut Vec<(Shape, Vec<Piece>)>) {
        let (lower, upper): (Vec<_>, Vec<_>) = scripts
            .drain(..)
            .partition(|(shape, _)| *shape == Shape::Lower);
        for (shape, pieces) in lower.into_iter().chain(upper) {
            self.script(shape, pieces);
        }
    }

    /// Adds an index or an exponent, which may have some of its own.
    fn script(&mut self, shape: Shape, pieces: Vec<Piece>) {
        let place = self.open(shape);
        self.expand(pieces);
        self.parts[place].to = self.start + self.pieces.len() - 1;
    }

    fn piece(&mut self, mut piece: Piece) {
        let rows = std::mem::take(&mut piece.rows);
        let Some(stacked) = piece.stacked else {
            self.pieces.push(piece);
            return;
        };
        let from = self.start + self.pieces.len();
        let whole = match stacked {
            Stacked::Fraction(_) => Some(Shape::Fraction { bar: from }),
            Stacked::Root { degree: false } => Some(Shape::Root),
            Stacked::Root { .. } | Stacked::Matrix | Stacked::Limits(_) => None,
        };
        let mut whole = whole.map(|shape| self.open(shape));
        let closed = (rows.last()).is_some_and(|row| row[0].bracket == Some(Side::Close));
        let end = rows.len() - usize::from(closed);
        let mut limit = None;
        for (at, row) in rows.into_iter().enumerate() {
            let from = self.start + self.pieces.len();
            // A row of a matrix follows the bracket without a space; a limit
            // or a further row does not.
            let spaced = match stacked {
                Stacked::Matrix => at > 1 && row[0].bracket != Some(Side::Close),
                Stacked::Root { .. } => false,
                Stacked::Limits(_) | Stacked::Fraction(_) => at > 0,
            };
            if spaced {
                self.row_starts.push(row[0].id);
            }
            let shape = match stacked {
                Stacked::Matrix if at > 1 && at < end => Some(Shape::Row),
                Stacked::Root { degree: true } if at == 0 => Some(Shape::Degree),
                Stacked::Limits(1..) if at == 1 => Some(Shape::Lower),
                Stacked::Limits(below) if at == below + 1 => Some(Shape::Upper),
                _ => None,
            };
            let part = shape.map(|shape| self.open(shape));
            // A limit may have several rows.
            if matches!(stacked, Stacked::Limits(_)) {
                limit = part.or(limit);
            }
            if at == 1 && stacked == (Stacked::Root { degree: true }) {
                whole = Some(self.open(Shape::Root));
            }
            if let Some(whole) = whole
                && stacked == Stacked::Fraction(at)
            {
                self.parts[whole].shape = Shape::Fraction { bar: from };
            }
            self.expand(row);
            for part in part.or(limit).into_iter().chain(whole) {
                self.parts[part].to = self.start + self.pieces.len() - 1;
            }
        }
    }

    /// Starts a part at the next run, and returns its place in the list.
    fn open(&mut self, shape: Shape) -> usize {
        let from = self.start + self.pieces.len();
        self.parts.push(Part {
            shape,
            from,
            to: from,
        });
        self.parts.len() - 1
    }
}

/// What an index or an exponent may stand on.
struct Base {
    rect: Rect,
    /// How tall its letters are.
    size: f32,
    word: bool,
}

impl Base {
    fn new(piece: &Piece, letters: &[Letter], em: f32) -> Option<Self> {
        if piece.tilted || piece.rtl {
            return None;
        }
        let tall = piece.tall || !piece.rows.is_empty();
        if tall && !piece.closes() && !(piece.operator && piece.rows.is_empty()) {
            return None;
        }
        let ending = (letters[piece.letters.clone()].iter().rev())
            .take_while(|letter| letter.character.is_ascii_alphabetic())
            .take(WORD);
        let last = letters[piece.letters.end - 1].character;
        let stands = last.is_alphanumeric()
            || is_combining(last)
            || math::side(last) == Some(Side::Close)
            || math::is_operator(last)
            || "|‖∥∣!%*†‡′″‴’∂∇∅∞ℓ".contains(last);
        if !tall && !stands {
            return None;
        }
        Some(Self {
            rect: piece.rect,
            size: if tall { em } else { piece.rect.height() },
            word: !tall && (ending.count() == WORD || is_unspaced(last)),
        })
    }

    /// Whether `piece` is an index or an exponent.
    fn shape_of(&self, piece: &Piece, letters: &[Letter]) -> Option<Shape> {
        let (rect, base) = (&piece.rect, &self.rect);
        let size = rect.height() / self.size;
        // What is far smaller is the text beside a large initial.
        let small = size < 0.86 && size > 0.4 || piece.tall && size < 1.2;
        let figures = || {
            let mut letters = letters[piece.letters.clone()].iter();
            letters.all(|letter| letter.character.is_ascii_digit())
        };
        let part = piece.bracket.is_some() || "⎪⏞⏟".contains(piece.first);
        if part
            || self.word && !figures()
            || !small
            || piece.stacked.is_some() && rect.height() > self.size * 1.3
        {
            return None;
        }
        // Above the foot of the base, or below its head.
        let (foot, head) = (base.y1 - rect.y1, rect.y0 - base.y0);
        if foot > self.size * 0.18 && foot >= head {
            Some(Shape::Upper)
        } else if head > self.size * 0.25 {
            Some(Shape::Lower)
        } else {
            None
        }
    }
}
