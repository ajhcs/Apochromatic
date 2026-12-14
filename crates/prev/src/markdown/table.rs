//! Tables as written in Markdown: found around a byte, changed a row or column at a time, and written back with their
//! columns lined up.

use std::ops::Range;

use super::block;
use super::inline::{Change, EMPTY};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    None,
    Left,
    Center,
    Right,
}

impl Align {
    fn of(alignment: pulldown_cmark::Alignment) -> Self {
        match alignment {
            pulldown_cmark::Alignment::None => Align::None,
            pulldown_cmark::Alignment::Left => Align::Left,
            pulldown_cmark::Alignment::Center => Align::Center,
            pulldown_cmark::Alignment::Right => Align::Right,
        }
    }

    /// The column's line under the header, `width` wide.
    fn rule(self, width: usize) -> String {
        let dashes = |count: usize| "-".repeat(count);
        match self {
            Align::None => dashes(width),
            Align::Left => format!(":{}", dashes(width - 1)),
            Align::Center => format!(":{}:", dashes(width - 2)),
            Align::Right => format!("{}:", dashes(width - 1)),
        }
    }
}

/// A change to a table, at the cell the caret is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    RowAbove,
    RowBelow,
    DeleteRow,
    ColumnLeft,
    ColumnRight,
    DeleteColumn,
    Align(Align),
    Delete,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// From its first line's start, after any quote marks, to its last line's end.
    pub range: Range<usize>,
    /// What starts each line after the first: quote marks or a list item's indent.
    prefix: String,
    /// Some row leaves cells out, which have no paragraphs to edit until the table is written out whole.
    pub ragged: bool,
    pub aligns: Vec<Align>,
    /// The header row, then the others; each cell as written, without the spaces around it.
    pub rows: Vec<Vec<String>>,
    /// Where each cell's text is in the Markdown, by row as above; an empty cell's is where typing goes.
    pub cells: Vec<Vec<Range<usize>>>,
}

/// Where a cell is: its row, the header's 0, and its column.
pub type Spot = (usize, usize);

impl Table {
    /// The table that byte `at` is in.
    pub fn find(markdown: &str, at: usize) -> Option<Self> {
        use pulldown_cmark::{Event, Parser, Tag, TagEnd};
        let mut events = Parser::new_ext(markdown, block::options()).into_offset_iter();
        let (aligns, range) = events.find_map(|(event, range)| match event {
            Event::Start(Tag::Table(aligns)) if range.start <= at && at <= range.end => {
                Some((aligns, range))
            }
            _ => None,
        })?;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut cells: Vec<Vec<Range<usize>>> = Vec::new();
        let mut ragged = false;
        for (event, cell) in events {
            match event {
                Event::Start(Tag::TableHead | Tag::TableRow) => {
                    rows.push(Vec::new());
                    cells.push(Vec::new());
                }
                Event::Start(Tag::TableCell) => {
                    let written = &markdown[cell.clone()];
                    let text = written.trim();
                    ragged |= written.is_empty()
                        && (cell.start == markdown.len() || markdown[..cell.start].ends_with('\n'));
                    let start = if text.is_empty() {
                        cell.start + usize::from(!written.is_empty())
                    } else {
                        cell.start + written.len() - written.trim_start().len()
                    };
                    rows.last_mut()?.push(text.to_owned());
                    cells.last_mut()?.push(start..start + text.len());
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        let end = markdown[..range.end].trim_end_matches(['\n', '\r']).len();
        let second = block::line_end(markdown, range.start) + 1;
        let prefix = markdown
            .get(second..)
            .map(|rest| {
                let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
                let lead = line.len() - line.trim_start_matches([' ', '\t', '>']).len();
                line[..lead].to_owned()
            })
            .unwrap_or_default();
        let columns = aligns.len();
        // A row that leaves cells out gets empty ones, and cells past the header's are dropped, as they don't show.
        for row in &mut rows {
            row.resize(columns, String::new());
        }
        Some(Self {
            range: range.start..end,
            prefix,
            ragged,
            aligns: aligns.into_iter().map(Align::of).collect(),
            rows,
            cells,
        })
    }

    /// An empty table of `columns` columns and `rows` rows besides the header.
    pub fn empty(columns: usize, rows: usize) -> Self {
        Self {
            range: 0..0,
            prefix: String::new(),
            ragged: false,
            aligns: vec![Align::None; columns],
            rows: vec![vec![String::new(); columns]; rows + 1],
            cells: Vec::new(),
        }
    }

    /// The cell holding byte `at`, or the nearest before it.
    pub fn spot(&self, at: usize) -> Option<Spot> {
        let mut found = None;
        for (row, cells) in self.cells.iter().enumerate() {
            for (column, cell) in cells.iter().enumerate() {
                if cell.start <= at && column < self.aligns.len() {
                    found = Some((row, column));
                }
            }
        }
        found
    }

    pub fn columns(&self) -> usize {
        self.aligns.len()
    }

    /// The table written out, its lines after the first starting with `prefix`, and where each cell's text is in it.
    pub fn write(&self) -> (String, Vec<Vec<Range<usize>>>) {
        let width = |column: usize| {
            self.rows
                .iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
                .max(3)
        };
        let widths: Vec<usize> = (0..self.columns()).map(width).collect();
        let mut out = String::new();
        let mut cells = Vec::new();
        let line = |out: &mut String, texts: &[String], places: Option<&mut Vec<Range<usize>>>| {
            let mut places = places;
            out.push('|');
            for (text, width) in texts.iter().zip(&widths) {
                out.push(' ');
                if let Some(places) = places.as_deref_mut() {
                    places.push(out.len()..out.len() + text.len());
                }
                out.push_str(text);
                out.push_str(&" ".repeat(width.saturating_sub(text.chars().count())));
                out.push_str(" |");
            }
        };
        for (index, row) in self.rows.iter().enumerate() {
            if index > 0 {
                out.push('\n');
                out.push_str(&self.prefix);
            }
            let mut places = Vec::new();
            line(&mut out, row, Some(&mut places));
            cells.push(places);
            if index == 0 {
                out.push('\n');
                out.push_str(&self.prefix);
                let rules: Vec<String> = self
                    .aligns
                    .iter()
                    .zip(&widths)
                    .map(|(align, width)| align.rule(*width))
                    .collect();
                line(&mut out, &rules, None);
            }
        }
        (out, cells)
    }

    /// The table changed by `edit` at the cell `spot`, with the caret at the end of the cell it goes on in.
    pub fn edit(&self, markdown: &str, edit: Edit, spot: Spot) -> Option<Change> {
        let (row, column) = spot;
        let mut table = self.clone();
        let columns = self.columns();
        let to = match edit {
            Edit::RowAbove | Edit::RowBelow => {
                // Nothing goes above the header, which is the table's first row.
                if row == 0 && edit == Edit::RowAbove {
                    return None;
                }
                let at = row + usize::from(edit == Edit::RowBelow);
                table.rows.insert(at, vec![String::new(); columns]);
                (at, column)
            }
            Edit::DeleteRow => {
                if row == 0 {
                    return None;
                }
                table.rows.remove(row);
                (row.min(table.rows.len() - 1), column)
            }
            Edit::ColumnLeft | Edit::ColumnRight => {
                let at = column + usize::from(edit == Edit::ColumnRight);
                for cells in &mut table.rows {
                    cells.insert(at, String::new());
                }
                table.aligns.insert(at, Align::None);
                (row, at)
            }
            Edit::DeleteColumn => {
                if columns < 2 {
                    return self.edit(markdown, Edit::Delete, spot);
                }
                for cells in &mut table.rows {
                    cells.remove(column);
                }
                table.aligns.remove(column);
                (row, column.min(columns - 2))
            }
            Edit::Align(align) => {
                *table.aligns.get_mut(column)? = align;
                (row, column)
            }
            Edit::Delete => return block::replace_lines(markdown, self.range.clone(), ""),
        };
        Some(table.rewrite(to))
    }

    /// A change writing the table in its place again, with the caret at the end of cell `to`'s text.
    pub fn rewrite(&self, to: Spot) -> Change {
        let (text, cells) = self.write();
        let caret = cells
            .get(to.0)
            .and_then(|row| row.get(to.1))
            .map_or(0, |cell| cell.end);
        Change {
            range: self.range.clone(),
            text,
            caret: self.range.start + caret,
            leaf: None,
        }
    }

    /// A change making an empty paragraph after the table, inside what holds it, with the caret there.
    pub fn paragraph_after(&self) -> Change {
        let gap = self.prefix.trim_end();
        let text = format!("\n{gap}\n{}{EMPTY}", self.prefix);
        Change {
            caret: self.range.end + 2 + gap.len() + self.prefix.len(),
            range: self.range.end..self.range.end,
            text,
            leaf: None,
        }
    }

    /// A change adding an empty row at the end, with the caret in its cell `column`.
    pub fn add_row(&self, column: usize) -> Change {
        let mut table = self.clone();
        table.rows.push(vec![String::new(); self.columns()]);
        table.rewrite((table.rows.len() - 1, column))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(markdown: &str, change: &Change) -> String {
        let mut text = markdown.to_owned();
        text.replace_range(change.range.clone(), &change.text);
        text
    }

    const TABLE: &str =
        "Above.\n\n| Name | Size |\n| --- | :-: |\n| apple | 3 |\n|  | 12 |\n\nBelow.\n";

    #[test]
    fn tables_are_read_with_their_cells() {
        let at = TABLE.find("apple").expect("apple");
        let table = Table::find(TABLE, at).expect("a table");
        assert_eq!(
            &TABLE[table.range.clone()],
            "| Name | Size |\n| --- | :-: |\n| apple | 3 |\n|  | 12 |"
        );
        assert_eq!(table.aligns, vec![Align::None, Align::Center]);
        assert_eq!(table.rows[1], vec!["apple".to_owned(), "3".to_owned()]);
        assert_eq!(table.spot(at + 2), Some((1, 0)));
        let empty = table.cells[2][0].clone();
        assert!(empty.is_empty());
        assert_eq!(&TABLE[empty.start - 2..empty.start + 1], "|  ");
        assert_eq!(table.spot(TABLE.find("12").expect("12")), Some((2, 1)));
        assert!(Table::find(TABLE, 2).is_none());
    }

    #[test]
    fn tables_are_written_lined_up() {
        let at = TABLE.find("apple").expect("apple");
        let table = Table::find(TABLE, at).expect("a table");
        let (text, cells) = table.write();
        assert_eq!(
            text,
            "| Name  | Size |\n| ----- | :--: |\n| apple | 3    |\n|       | 12   |"
        );
        assert_eq!(&text[cells[1][0].clone()], "apple");
        assert_eq!(cells[2][0].start, text.find("|       |").expect("row") + 2);
    }

    #[test]
    fn rows_and_columns_come_and_go() {
        let at = TABLE.find("apple").expect("apple");
        let table = Table::find(TABLE, at).expect("a table");
        let below = table.edit(TABLE, Edit::RowBelow, (1, 1)).expect("a row");
        let after = apply(TABLE, &below);
        assert!(
            after.contains("| apple | 3    |\n|       |      |\n|       | 12   |"),
            "{after}"
        );
        assert!(table.edit(TABLE, Edit::RowAbove, (0, 0)).is_none());
        assert!(table.edit(TABLE, Edit::DeleteRow, (0, 0)).is_none());
        let removed = apply(
            TABLE,
            &table.edit(TABLE, Edit::DeleteRow, (1, 0)).expect("gone"),
        );
        assert!(!removed.contains("apple"), "{removed}");
        let right = apply(
            TABLE,
            &table
                .edit(TABLE, Edit::ColumnRight, (1, 0))
                .expect("a column"),
        );
        assert!(
            right.contains("| Name  |     | Size |\n| ----- | --- | :--: |"),
            "{right}"
        );
        let narrow = apply(
            TABLE,
            &table.edit(TABLE, Edit::DeleteColumn, (1, 1)).expect("gone"),
        );
        assert!(
            narrow.contains("| Name  |\n| ----- |\n| apple |"),
            "{narrow}"
        );
        let aligned = apply(
            TABLE,
            &table
                .edit(TABLE, Edit::Align(Align::Right), (1, 0))
                .expect("set"),
        );
        assert!(aligned.contains("| ----: | :--: |"), "{aligned}");
        let deleted = apply(
            TABLE,
            &table.edit(TABLE, Edit::Delete, (1, 0)).expect("gone"),
        );
        assert_eq!(deleted, "Above.\n\nBelow.\n");
    }

    #[test]
    fn short_rows_are_found_and_filled() {
        let markdown = "| a | b |\n|---|---|\n| c |\n";
        let table = Table::find(markdown, markdown.find('c').expect("c")).expect("a table");
        assert!(table.ragged);
        assert!(
            !Table::find(TABLE, TABLE.find("apple").expect("apple"))
                .expect("a table")
                .ragged
        );
        let filled = apply(markdown, &table.rewrite((1, 1)));
        assert_eq!(filled, "| a   | b   |\n| --- | --- |\n| c   |     |\n");
    }

    #[test]
    fn a_paragraph_goes_after_a_table_in_a_quote() {
        let markdown = "> | a |\n> | - |\n> | b |";
        let table = Table::find(markdown, markdown.find('b').expect("b")).expect("a table");
        let change = table.paragraph_after();
        let after = apply(markdown, &change);
        assert_eq!(after, format!("> | a |\n> | - |\n> | b |\n>\n> {EMPTY}"));
        assert_eq!(&after[change.caret..], EMPTY);
    }

    #[test]
    fn tables_in_quotes_keep_their_marks() {
        let markdown = "> | a | b |\n> | - | - |\n> | c | d |\n";
        let table = Table::find(markdown, markdown.find('c').expect("c")).expect("a table");
        let change = table.edit(markdown, Edit::RowBelow, (1, 0)).expect("a row");
        assert_eq!(
            apply(markdown, &change),
            "> | a   | b   |\n> | --- | --- |\n> | c   | d   |\n> |     |     |\n"
        );
    }
}
