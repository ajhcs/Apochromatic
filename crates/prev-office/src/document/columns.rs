//! The widths of the columns of a table of automatic layout, from what its
//! cells ask for and what they hold.

/// What a column asks for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Column {
    /// The widest piece of content that cannot be broken.
    pub least: f32,
    /// The widest line when nothing is broken.
    pub most: f32,
    pub points: Option<f32>,
    /// A share of the table's width.
    pub share: Option<f32>,
}

impl Column {
    /// The width it would like in a table this wide.
    pub fn wants(&self, table: f32) -> f32 {
        let wanted = match (self.share, self.points) {
            (Some(share), _) => share * table,
            (None, Some(points)) => points,
            (None, None) => self.most,
        };
        wanted.max(self.least)
    }

    fn free(&self) -> bool {
        self.share.is_none() && self.points.is_none()
    }

    /// Makes room for one more cell.
    pub fn take(&mut self, cell: &Column) {
        let larger = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.least = self.least.max(cell.least);
        self.most = self.most.max(cell.most);
        self.points = larger(self.points, cell.points);
        self.share = larger(self.share, cell.share);
    }
}

/// Widens `columns` where they are together too narrow for a cell that
/// covers them all, each in proportion to what it has.
pub fn widen(columns: &mut [Column], cell: &Column) {
    let least: f32 = columns.iter().map(|c| c.least).sum();
    let most: f32 = columns.iter().map(|c| c.wants(0.0)).sum();
    let wanted = cell.points.unwrap_or(cell.most).max(cell.least);
    let count = columns.len().max(1) as f32;
    for column in columns {
        let share = if most > 0.0 {
            column.wants(0.0) / most
        } else {
            1.0 / count
        };
        if column.free() {
            column.most = column.most.max(column.least) + (wanted - most).max(0.0) * share;
            if cell.points.is_some() {
                column.points = Some(column.most);
            }
        }
        column.least += (cell.least - least).max(0.0) * share;
    }
}

/// How wide a table is that does not say: as wide as its columns, up to
/// `room`. Columns that ask for a share say how wide the whole would be.
fn natural_width(columns: &[Column], room: f32) -> f32 {
    let shares: f32 = columns.iter().filter_map(|c| c.share).sum();
    let rest: f32 = columns
        .iter()
        .filter(|c| c.share.is_none())
        .map(|c| c.wants(0.0))
        .sum();
    if shares <= 0.0 {
        return rest.min(room);
    }
    let implied = columns
        .iter()
        .filter_map(|c| Some(c.most.max(c.least) / c.share.filter(|s| *s > 0.01)?))
        .fold(rest, f32::max);
    let left = 1.0 - shares;
    if rest > 0.0 && left > 0.01 {
        implied.max(rest / left).min(room)
    } else {
        implied.min(room)
    }
}

/// Settles the widths as Word's automatic layout does: each column gets what
/// its cells ask for, or else what its content takes; the table is as wide as
/// `wanted` says, or as its columns up to `room`; and no column gets narrower
/// than its longest word while there is room for that.
pub fn fit_columns(columns: &[Column], wanted: Option<f32>, room: f32) -> Vec<f32> {
    let least: f32 = columns.iter().map(|c| c.least).sum();
    let table = wanted
        .unwrap_or_else(|| natural_width(columns, room))
        .max(least.min(room));
    let mut widths: Vec<f32> = columns.iter().map(|c| c.wants(table)).collect();
    let total: f32 = widths.iter().sum();
    if total <= 0.0 {
        return vec![table / columns.len().max(1) as f32; columns.len()];
    }
    if total < table {
        // Columns that asked for nothing take what is left.
        let any_free = columns.iter().any(Column::free);
        let grows = |c: &Column| !any_free || c.free();
        let base: f32 = columns
            .iter()
            .zip(&widths)
            .filter(|(c, _)| grows(c))
            .map(|(_, w)| w)
            .sum();
        for (column, width) in columns.iter().zip(&mut widths) {
            if grows(column) && base > 0.0 {
                *width *= 1.0 + (table - total) / base;
            }
        }
        return widths;
    }
    // Too wide: columns that asked for nothing give way first.
    for only_free in [true, false] {
        let over = widths.iter().sum::<f32>() - table;
        let gives = |c: &Column| !only_free || c.free();
        let slack: f32 = columns
            .iter()
            .zip(&widths)
            .filter(|(c, _)| gives(c))
            .map(|(c, w)| w - c.least)
            .sum();
        if over <= 0.01 || slack <= 0.0 {
            continue;
        }
        let share = (over / slack).min(1.0);
        for (column, width) in columns.iter().zip(&mut widths) {
            if gives(column) {
                *width -= (*width - column.least) * share;
            }
        }
    }
    let total: f32 = widths.iter().sum();
    if total > table + 0.01 {
        // Not even the longest words fit: they are broken.
        for width in &mut widths {
            *width *= table / total;
        }
    }
    widths
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content(least: f32, most: f32) -> Column {
        Column {
            least,
            most,
            ..Column::default()
        }
    }

    #[test]
    fn columns_take_what_their_content_needs() {
        let widths = fit_columns(&[content(20.0, 50.0), content(30.0, 100.0)], None, 400.0);
        assert_eq!(widths, vec![50.0, 100.0]);
    }

    #[test]
    fn a_table_too_wide_for_the_room_keeps_its_longest_words_whole() {
        let widths = fit_columns(&[content(60.0, 70.0), content(30.0, 330.0)], None, 200.0);
        assert!((widths.iter().sum::<f32>() - 200.0).abs() < 0.1);
        assert!(widths[0] >= 60.0 && widths[1] > 120.0, "{widths:?}");
    }

    #[test]
    fn a_stated_width_is_shared_by_the_columns_that_ask_for_nothing() {
        let asks = Column {
            points: Some(100.0),
            ..content(20.0, 40.0)
        };
        let widths = fit_columns(&[asks, content(20.0, 50.0)], Some(300.0), 400.0);
        assert_eq!(widths, vec![100.0, 200.0]);
    }

    #[test]
    fn shares_are_of_the_whole_table() {
        let share = |share| Column {
            share: Some(share),
            ..content(10.0, 20.0)
        };
        let widths = fit_columns(&[share(0.25), share(0.75)], Some(200.0), 400.0);
        assert_eq!(widths, vec![50.0, 150.0]);
    }

    #[test]
    fn a_cell_over_two_columns_widens_both() {
        let mut columns = [content(10.0, 20.0), content(10.0, 60.0)];
        widen(&mut columns, &content(100.0, 160.0));
        assert_eq!((columns[0].most, columns[1].most), (40.0, 120.0));
        assert!((columns[0].least + columns[1].least - 100.0).abs() < 0.01);
    }
}
