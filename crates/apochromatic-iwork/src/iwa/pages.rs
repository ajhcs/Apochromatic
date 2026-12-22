//! Text documents (the `TP` messages).

use std::sync::Arc;

use super::{Reader, text};
use crate::lists::Numbering;
use crate::model::{Band, Margin, Pages, Section, Start, Story};
use crate::wire::Msg;

impl Reader {
    fn margin(&self, id: Option<u64>) -> Margin {
        let Some(template) = self.objects.of(id, &[10143]) else {
            return Margin::default();
        };
        let msg = template.msg();
        let band = |field: u32| {
            let mut band = Band::default();
            for (slot, id) in band.iter_mut().zip(msg.ids(field)) {
                *slot = self.story(Some(id), 1);
            }
            band
        };
        Margin {
            header: band(1),
            footer: band(2),
            items: msg
                .ids(3)
                .take(10_000)
                .filter_map(|id| self.drawable(Some(id), 0))
                .collect(),
        }
    }

    fn section(&self, id: Option<u64>, before: Option<&Section>) -> Section {
        let Some(object) = self.objects.of(id, &[10011]) else {
            return before.cloned().unwrap_or_default();
        };
        let msg = object.msg();
        let blank = |margin: &Margin| {
            let texts = margin.header.iter().chain(&margin.footer);
            margin.items.is_empty() && texts.into_iter().all(Story::is_blank)
        };
        let mut pages = [23, 24, 25].map(|field| Arc::new(self.margin(msg.id(field))));
        if let Some(before) = before.filter(|_| msg.flag(17) == Some(true))
            && pages.iter().all(|margin| blank(margin))
        {
            pages = before.pages.clone();
        }
        Section {
            first_differs: msg.flag(18) == Some(true),
            sides_differ: msg.flag(19) == Some(true),
            pages,
            start: match msg.int(20) {
                Some(1) => Start::Right,
                Some(2) => Start::Left,
                _ => Start::Next,
            },
            number: msg.small(22).filter(|_| msg.int(21) == Some(1)),
            numbering: Numbering::Decimal,
        }
    }

    /// The columns the text starts with: `TSWP.ColumnStyleArchive`.
    fn columns(&self, storage: Option<u64>) -> crate::model::Columns {
        let style = self
            .objects
            .of(storage, &[2001])
            .and_then(|storage| storage.msg().msg(11).all(1).next()?.id(2));
        let mut found = crate::model::Columns::default();
        for object in self.chain(style, &[1]) {
            if let Some(columns) = object.msg().msg(11).get(7) {
                found = text::columns_of(columns);
            }
        }
        found
    }

    pub fn pages(&self) -> Option<Pages> {
        let object = self.objects.of(Some(1), &[10000])?;
        let document = object.msg();
        let settings = self.objects.get(document.id(7).unwrap_or(0));
        let settings = settings.as_ref().map(|s| s.msg()).unwrap_or_default();
        let length = |field: u32, usual: f32| {
            let value = document.float(field).unwrap_or(usual);
            if value.is_finite() {
                value.clamp(0.0, 20_000.0)
            } else {
                usual
            }
        };
        let body = document.id(4);
        let mut sections: Vec<Section> = Vec::new();
        if let Some(storage) = self.objects.of(body, &[2001]) {
            for row in storage.msg().msg(17).all(1).take(10_000) {
                let section = self.section(row.id(2), sections.last());
                sections.push(section);
            }
        }
        let floating = self
            .objects
            .of(document.id(3), &[10010])
            .map(|object| self.floating(object.msg()))
            .unwrap_or_default();
        Some(Pages {
            width: length(30, 595.0).max(10.0),
            height: length(31, 842.0).max(10.0),
            margins: [
                length(32, 56.0),
                length(34, 56.0),
                length(33, 56.0),
                length(35, 56.0),
            ],
            header: length(36, 36.0),
            footer: length(37, 36.0),
            body: (settings.flag(1) != Some(false)).then(|| self.story(body, 0)),
            columns: self.columns(body),
            sections,
            floating,
            endnotes: settings.int(30).unwrap_or(0) != 0,
        })
    }

    fn floating(&self, groups: Msg<'_>) -> Vec<(usize, bool, crate::model::Drawable)> {
        let mut found = Vec::new();
        for group in groups.all(1).take(100_000) {
            let page = group.small(1).unwrap_or(0) as usize;
            let entries = [2, 3, 4]
                .into_iter()
                .flat_map(|field| group.all(field).map(move |entry| (field == 2, entry)));
            for (behind, entry) in entries {
                if found.len() < 100_000
                    && let Some(drawable) = self.drawable(entry.id(1), 0)
                {
                    found.push((page, behind, drawable));
                }
            }
        }
        found
    }
}
