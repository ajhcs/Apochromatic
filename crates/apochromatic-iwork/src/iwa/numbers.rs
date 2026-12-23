//! Spreadsheets (the `TN` messages).

use super::Reader;
use crate::model::Table;

/// A table of a spreadsheet, not read yet.
struct Place {
    sheet: String,
    name: String,
    info: u64,
}

pub struct Book {
    reader: Reader,
    tables: Vec<Place>,
}

impl Book {
    pub fn open(reader: Reader) -> Option<Self> {
        let document = reader.objects.get(1)?;
        let mut tables = Vec::new();
        for id in document.msg().ids(1).take(10_000) {
            let Some(sheet) = reader.objects.of(Some(id), &[2]) else {
                continue;
            };
            let title = sheet.msg().text(1).unwrap_or("");
            // Tables may be in groups.
            let mut waiting: Vec<u64> = sheet.msg().ids(2).collect();
            waiting.reverse();
            let mut steps = 0;
            while let Some(id) = waiting.pop() {
                steps += 1;
                if steps > 100_000 {
                    break;
                }
                let Some(object) = reader.objects.get(id) else {
                    continue;
                };
                if object.kind == 3008 {
                    let children: Vec<u64> = object.msg().ids(2).collect();
                    waiting.extend(children.into_iter().rev());
                }
                if object.kind != 6000 {
                    continue;
                }
                let Some(model) = reader.objects.of(object.msg().id(2), &[6001]) else {
                    continue;
                };
                tables.push(Place {
                    sheet: title.to_owned(),
                    name: model.msg().text(8).unwrap_or("").to_owned(),
                    info: id,
                });
            }
        }
        Some(Self { reader, tables })
    }

    /// The names of the sheet and the table, in order.
    pub fn names(&self) -> impl Iterator<Item = (&str, &str)> {
        self.tables.iter().map(|t| (&*t.sheet, &*t.name))
    }

    pub fn table(&self, index: usize) -> Option<Table> {
        let info = self.reader.objects.get(self.tables.get(index)?.info)?;
        self.reader.table(info.msg())
    }
}
