//! A paragraph's shown text mapped to the Markdown it came from, so edits where it shows change the file.

use std::ops::Range;

use iced::widget::markdown;

/// Holds the place of an empty paragraph, which Markdown has no way to write.
pub const EMPTY: &str = "\u{200b}";
/// The span of spaces typed at a paragraph's end, which has none of its own.
pub const TRAILING: usize = usize::MAX;

/// How a piece of text looks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Style {
    pub strong: bool,
    pub emphasis: bool,
    pub strikethrough: bool,
    pub code: bool,
    pub link: Option<String>,
}

impl Style {
    /// This with every style but its link taken off.
    pub fn plain(&self) -> Self {
        Self {
            link: self.link.clone(),
            ..Self::default()
        }
    }

    fn of(source: &markdown::Source) -> Self {
        Self {
            strong: source.strong,
            emphasis: source.emphasis,
            strikethrough: source.strikethrough,
            code: source.code,
            link: source.link.clone(),
        }
    }

    /// Written between marks that must not have spaces just inside them.
    fn delimited(&self) -> bool {
        self.strong || self.emphasis || self.strikethrough
    }
}

/// A style that Ctrl+B and the like turn on and off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    Strong,
    Emphasis,
    Strikethrough,
    Code,
}

impl Toggle {
    pub const ALL: [Toggle; 4] = [
        Toggle::Strong,
        Toggle::Emphasis,
        Toggle::Strikethrough,
        Toggle::Code,
    ];

    pub fn get(self, style: &Style) -> bool {
        match self {
            Toggle::Strong => style.strong,
            Toggle::Emphasis => style.emphasis,
            Toggle::Strikethrough => style.strikethrough,
            Toggle::Code => style.code,
        }
    }

    /// `style` with this turned the other way.
    pub fn flipped(self, style: &Style) -> Style {
        let mut style = style.clone();
        let on = !self.get(&style);
        self.set(&mut style, on);
        style
    }

    fn set(self, style: &mut Style, on: bool) {
        match self {
            Toggle::Strong => style.strong = on,
            Toggle::Emphasis => style.emphasis = on,
            Toggle::Strikethrough => style.strikethrough = on,
            Toggle::Code => style.code = on,
        }
    }

    fn turn(self, run: &mut Run, on: bool) {
        self.set(&mut run.style, on);
        if self == Toggle::Code {
            run.kept = on;
            if on {
                run.raw = None;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Written as it shows, byte for byte.
    Literal,
    /// Written otherwise, as an escape, an entity or a line break is, so changed whole.
    Fixed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Its bytes in the text shown.
    pub shown: Range<usize>,
    /// Its bytes in the Markdown.
    pub source: Range<usize>,
    pub kind: Kind,
    pub style: Style,
    /// The parsed span it came from, whose look it shows in.
    pub span: usize,
}

/// Where a paragraph's text sits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Place {
    /// A line of a code block, written as it shows.
    pub code: bool,
    /// A table cell, where `|` ends the cell.
    pub table: bool,
    /// A horizontal rule or a picture, which has no text and is selected whole.
    pub whole: bool,
    /// Of those, a picture.
    pub picture: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    pub text: String,
    pub pieces: Vec<Piece>,
    pub place: Place,
}

/// What an edit does to the Markdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The bytes replaced.
    pub range: Range<usize>,
    pub text: String,
    /// Where the caret goes in the Markdown once it is changed.
    pub caret: usize,
    /// The paragraph after the change, when it is known without reading the Markdown again.
    pub leaf: Option<Leaf>,
}

impl Leaf {
    pub fn new(markdown: &str, sources: &[markdown::Source], place: Place) -> Self {
        let mut leaf = Self {
            text: String::new(),
            pieces: Vec::new(),
            place,
        };
        for (span, source) in sources.iter().enumerate() {
            let style = Style::of(source);
            if place.code {
                let written = markdown.get(source.range.clone()) == Some(source.text.as_str());
                let kind = if written { Kind::Literal } else { Kind::Fixed };
                leaf.push(&source.text, source.range.clone(), kind, style, span);
                continue;
            }
            for (text, range, kind) in pieces_of(markdown, source) {
                leaf.push(&text, range, kind, style.clone(), span);
            }
        }
        // An empty list item keeps where its text would start.
        if leaf.pieces.is_empty()
            && let [source] = sources
            && source.text.is_empty()
        {
            leaf.pieces.push(Piece {
                shown: 0..0,
                source: source.range.clone(),
                kind: Kind::Literal,
                style: Style::of(source),
                span: 0,
            });
        }
        leaf.extend_breaks(markdown);
        leaf
    }

    fn push(&mut self, text: &str, source: Range<usize>, kind: Kind, style: Style, span: usize) {
        if text.is_empty() && !self.place.code {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        self.pieces.push(Piece {
            shown: start..self.text.len(),
            source,
            kind,
            style,
            span,
        });
    }

    /// A line break also takes the quote marks and indent that start the next line.
    fn extend_breaks(&mut self, markdown: &str) {
        for index in 0..self.pieces.len().saturating_sub(1) {
            let next = self.pieces[index + 1].source.start;
            let piece = &mut self.pieces[index];
            if piece.kind != Kind::Fixed || !is_break(markdown, piece) {
                continue;
            }
            let Some(rest) = markdown.get(piece.source.end..next) else {
                continue;
            };
            let prefix = rest.len() - rest.trim_start_matches([' ', '\t', '>']).len();
            piece.source.end += prefix;
        }
    }

    /// The style typing at shown byte `at` takes: the text's before it, or else after it.
    pub fn style_at(&self, at: usize) -> Style {
        let line = |piece: &&Piece| !self.text[piece.shown.clone()].contains('\n');
        self.pieces
            .iter()
            .filter(line)
            .rfind(|piece| piece.shown.start < at && at <= piece.shown.end)
            .or_else(|| {
                self.pieces
                    .iter()
                    .filter(line)
                    .find(|piece| piece.shown.start >= at)
            })
            .map(|piece| piece.style.clone())
            .unwrap_or_default()
    }

    /// Takes in the spaces from the paragraph's end to Markdown byte `at`, which don't show but the caret stands after.
    pub fn extend_to(&mut self, markdown: &str, at: usize) {
        if self.place.code || self.pieces.is_empty() {
            return;
        }
        let end = self.bounds(markdown).end;
        let Some(gap) = markdown.get(end..at) else {
            return;
        };
        if !gap.is_empty()
            && gap
                .chars()
                .all(|character| character == ' ' || character == '\t')
        {
            self.push(gap, end..at, Kind::Literal, Style::default(), TRAILING);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty() || self.text == EMPTY
    }

    /// Where shown byte `at` is in the Markdown, inside the piece before it at a boundary.
    pub fn to_source(&self, at: usize) -> usize {
        for piece in &self.pieces {
            if at <= piece.shown.end {
                let into = at.saturating_sub(piece.shown.start);
                return match piece.kind {
                    Kind::Literal => piece.source.start + into,
                    Kind::Fixed if into == 0 => piece.source.start,
                    Kind::Fixed => piece.source.end,
                };
            }
        }
        self.pieces.last().map_or(0, |piece| piece.source.end)
    }

    /// Where Markdown byte `at` shows, or the nearest place that does.
    pub fn to_shown(&self, at: usize) -> usize {
        for piece in &self.pieces {
            if at <= piece.source.start {
                return piece.shown.start;
            }
            if at <= piece.source.end {
                return match piece.kind {
                    Kind::Literal => {
                        let mut shown = piece.shown.start + (at - piece.source.start);
                        while !self.text.is_char_boundary(shown) {
                            shown -= 1;
                        }
                        shown
                    }
                    Kind::Fixed if at < piece.source.end => piece.shown.start,
                    Kind::Fixed => piece.shown.end,
                };
            }
        }
        self.text.len()
    }

    /// A horizontal rule written at `source`, or with `picture` a picture.
    pub fn whole(source: Range<usize>, picture: bool) -> Self {
        Self {
            text: String::new(),
            pieces: vec![Piece {
                shown: 0..0,
                source,
                kind: Kind::Fixed,
                style: Style::default(),
                span: 0,
            }],
            place: Place {
                whole: true,
                picture,
                ..Place::default()
            },
        }
    }

    /// The Markdown from the paragraph's first mark to its last.
    pub fn bounds(&self, markdown: &str) -> Range<usize> {
        let (Some(first), Some(last)) = (self.pieces.first(), self.pieces.last()) else {
            return 0..0;
        };
        if self.place.code || self.place.whole {
            return first.source.start..last.source.end;
        }
        let bytes = markdown.as_bytes();
        let mut start = first.source.start;
        while start > 0 && matches!(bytes[start - 1], b'*' | b'_' | b'~' | b'`' | b'[' | b'<') {
            start -= 1;
        }
        let end = last.source.end + closing(&markdown[last.source.end..]);
        start..end
    }

    /// Everything around the pieces is marks this module writes again.
    fn plain_marks(&self, markdown: &str) -> bool {
        if self.place.code || self.place.whole {
            return false;
        }
        let bounds = self.bounds(markdown);
        let mut at = bounds.start;
        for piece in &self.pieces {
            if !marks_only(&markdown[at..piece.source.start]) {
                return false;
            }
            at = piece.source.end;
        }
        marks_only(&markdown[at..bounds.end])
    }

    /// The text in runs of one look, ready to write again.
    fn runs(&self, markdown: &str) -> Vec<Run> {
        let mut runs: Vec<Run> = self
            .pieces
            .iter()
            .map(|piece| {
                let text = self.text[piece.shown.clone()].to_owned();
                let raw = (piece.kind == Kind::Fixed && !piece.style.code)
                    .then(|| markdown[piece.source.clone()].to_owned());
                Run {
                    kept: raw.is_none() && (piece.kind == Kind::Literal || piece.style.code),
                    text,
                    style: piece.style.clone(),
                    raw,
                    tail: None,
                }
            })
            .collect();
        // Each link's runs keep how it was written after its text.
        let mut index = 0;
        while index < runs.len() {
            let Some(link) = runs[index].style.link.clone() else {
                index += 1;
                continue;
            };
            let mut end = index;
            while end + 1 < runs.len() && runs[end + 1].style.link.as_ref() == Some(&link) {
                end += 1;
            }
            let after = &markdown[self.pieces[end].source.end..];
            let marks = after.len() - after.trim_start_matches(['*', '_', '~', '`']).len();
            let tail =
                link_tail(&after[marks..]).map(|length| after[marks..marks + length].to_owned());
            for run in &mut runs[index..=end] {
                run.tail.clone_from(&tail);
            }
            index = end + 1;
        }
        runs.retain(|run| run.text != EMPTY);
        runs
    }

    /// Replaces the shown `range` with `inserted`, in `style` or the style around it.
    pub fn edit(
        &self,
        markdown: &str,
        range: Range<usize>,
        inserted: &str,
        style: Option<&Style>,
    ) -> Option<Change> {
        if self.place.whole {
            return None;
        }
        let range = if self.text == EMPTY {
            0..self.text.len()
        } else {
            range
        };
        if let Some(change) = self.quick(markdown, range.clone(), inserted, style) {
            return Some(change);
        }
        if self.plain_marks(markdown) {
            let (runs, caret) = apply(&self.runs(markdown), range, inserted, style);
            return Some(self.rewrite(markdown, &runs, caret));
        }
        // Text between marks this module doesn't know stays as it is.
        let start = self.to_source(range.start);
        let end = self.to_source(range.end).max(start);
        let text = if self.place.code {
            inserted.to_owned()
        } else {
            let before = self.text[..range.start.min(self.text.len())]
                .chars()
                .next_back();
            let after = self
                .text
                .get(range.end..)
                .and_then(|rest| rest.chars().next());
            escape(inserted, before, after, self.place.table)
        };
        Some(Change {
            caret: start + text.len(),
            range: start..end,
            text,
            leaf: None,
        })
    }

    /// The edit as a change to one piece's bytes, when nothing else needs to change.
    fn quick(
        &self,
        markdown: &str,
        range: Range<usize>,
        inserted: &str,
        style: Option<&Style>,
    ) -> Option<Change> {
        if inserted.contains('\n') {
            return None;
        }
        let index = self.pieces.iter().position(|piece| {
            piece.kind == Kind::Literal
                && piece.shown.start <= range.start
                && range.end <= piece.shown.end
                && style.is_none_or(|style| *style == piece.style)
                && !is_break(markdown, piece)
        })?;
        let piece = &self.pieces[index];
        // At a boundary, typing goes with the piece before unless a style says otherwise.
        if range.is_empty() && range.start == piece.shown.start && index > 0 {
            let before = &self.pieces[index - 1];
            if before.shown.end == range.start && style.is_none() && !is_break(markdown, before) {
                return None;
            }
        }
        let into = range.start - piece.shown.start..range.end - piece.shown.start;
        let mut text = self.text[piece.shown.clone()].to_owned();
        text.replace_range(into.clone(), inserted);
        if text.is_empty() && !self.place.code {
            return None;
        }
        let written = if self.place.code || piece.style.code {
            if inserted.contains('`') && !self.place.code {
                return None;
            }
            inserted.to_owned()
        } else {
            let line_start = index == 0 || is_break(markdown, &self.pieces[index - 1]);
            if (line_start && into.start == 0)
                || text.contains('\\')
                || (piece.style.delimited() && text.trim() != text)
            {
                return None;
            }
            let before = self.text[..range.start].chars().next_back();
            let after = self.text[range.end..].chars().next();
            escape(inserted, before, after, self.place.table)
        };
        let start = piece.source.start + into.start;
        let end = piece.source.start + into.end;
        let change = Change {
            caret: start + written.len(),
            range: start..end,
            text: written.clone(),
            leaf: None,
        };
        // Escaped text no longer reads byte for byte, so the paragraph is read again.
        if written != inserted {
            return Some(change);
        }
        let mut leaf = self.clone();
        leaf.text.replace_range(range.clone(), inserted);
        let shift = inserted.len() as isize - range.len() as isize;
        for (other, edited) in leaf.pieces.iter_mut().enumerate() {
            if other == index {
                edited.shown.end = moved(edited.shown.end, shift);
                edited.source.end = moved(edited.source.end, shift);
            } else if other > index {
                edited.shown = moved(edited.shown.start, shift)..moved(edited.shown.end, shift);
                edited.source = moved(edited.source.start, shift)..moved(edited.source.end, shift);
            }
        }
        Some(Change {
            leaf: Some(leaf),
            ..change
        })
    }

    /// Writes `runs` over the paragraph's text, the caret at shown byte `caret` of them.
    fn rewrite(&self, markdown: &str, runs: &[Run], caret: usize) -> Change {
        let bounds = self.bounds(markdown);
        // An emptied paragraph keeps a placeholder, or it would leave the Markdown; a list item and a table cell stay.
        let placeholder = [Run {
            text: EMPTY.to_owned(),
            ..Run::default()
        }];
        let runs = if runs.iter().all(|run| run.text.is_empty())
            && !self.place.table
            && Prefix::of(line_prefix(markdown, bounds.start))
                .item
                .is_none()
        {
            &placeholder[..]
        } else {
            runs
        };
        let (text, places) = write(runs, self.place.table);
        Change {
            caret: bounds.start + places.get(caret).copied().unwrap_or(text.len()),
            range: bounds,
            text,
            leaf: None,
        }
    }

    /// Turns a style on for the shown `range`, or off if all of it has it.
    pub fn restyle(&self, markdown: &str, range: Range<usize>, toggle: Toggle) -> Option<Change> {
        let all = self.styled(markdown, range.clone(), toggle)?;
        self.restyle_as(markdown, range, toggle, !all)
    }

    /// Whether all of the shown `range` has the style, if it can be restyled.
    pub fn styled(&self, markdown: &str, range: Range<usize>, toggle: Toggle) -> Option<bool> {
        if range.is_empty() || !self.plain_marks(markdown) {
            return None;
        }
        let runs = split_at(&self.runs(markdown), &[range.start, range.end]);
        let mut at = 0;
        let mut all = true;
        for run in &runs {
            let span = at..at + run.text.len();
            at = span.end;
            if restyled(&range, &span, run) {
                all &= toggle.get(&run.style);
            }
        }
        Some(all)
    }

    /// Turns a style on for the shown `range`, or with `on` false off.
    pub fn restyle_as(
        &self,
        markdown: &str,
        range: Range<usize>,
        toggle: Toggle,
        on: bool,
    ) -> Option<Change> {
        self.restyle_with(markdown, range, |run| toggle.turn(run, on))
    }

    /// Takes every style but links off the shown `range`, if any of it has one.
    pub fn plain(&self, markdown: &str, range: Range<usize>) -> Option<Change> {
        let styled = Toggle::ALL
            .iter()
            .any(|toggle| self.styled_any(markdown, range.clone(), *toggle));
        if !styled {
            return None;
        }
        self.restyle_with(markdown, range, |run| {
            for toggle in Toggle::ALL {
                toggle.turn(run, false);
            }
        })
    }

    /// Links the shown `range` to `link`, or with none takes its links off.
    pub fn relink(
        &self,
        markdown: &str,
        range: Range<usize>,
        link: Option<&str>,
    ) -> Option<Change> {
        self.restyle_with(markdown, range, |run| {
            run.style.link = link.map(str::to_owned);
            run.tail = None;
        })
    }

    /// The link all of the shown `range` goes to, if it is one link and can be restyled.
    pub fn link_of(&self, markdown: &str, range: Range<usize>) -> Option<String> {
        if range.is_empty() || !self.plain_marks(markdown) {
            return None;
        }
        let runs = split_at(&self.runs(markdown), &[range.start, range.end]);
        let mut at = 0;
        let mut links = runs.iter().filter_map(|run| {
            let span = at..at + run.text.len();
            at = span.end;
            restyled(&range, &span, run).then_some(run.style.link.as_deref())
        });
        let first = links.next()??;
        links
            .all(|link| link == Some(first))
            .then(|| first.to_owned())
    }

    /// Whether any of the shown `range` has the style.
    pub fn styled_any(&self, markdown: &str, range: Range<usize>, toggle: Toggle) -> bool {
        if range.is_empty() || !self.plain_marks(markdown) {
            return false;
        }
        let runs = split_at(&self.runs(markdown), &[range.start, range.end]);
        let mut at = 0;
        runs.iter().any(|run| {
            let span = at..at + run.text.len();
            at = span.end;
            restyled(&range, &span, run) && toggle.get(&run.style)
        })
    }

    fn restyle_with(
        &self,
        markdown: &str,
        range: Range<usize>,
        change: impl Fn(&mut Run),
    ) -> Option<Change> {
        if range.is_empty() || !self.plain_marks(markdown) {
            return None;
        }
        let mut runs = split_at(&self.runs(markdown), &[range.start, range.end]);
        let mut at = 0;
        for run in &mut runs {
            let span = at..at + run.text.len();
            at = span.end;
            if restyled(&range, &span, run) {
                change(run);
            }
        }
        Some(self.rewrite(markdown, &runs, range.end))
    }

    /// Replaces the text from shown byte `from` of this paragraph to shown byte `to` of `last`, a paragraph further on,
    /// with `inserted`, what is left of `last` joining this one.
    pub fn edit_through(
        &self,
        markdown: &str,
        from: usize,
        last: &Leaf,
        to: usize,
        inserted: &str,
        style: Option<&Style>,
    ) -> Option<Change> {
        let first = self.bounds(markdown);
        let second = last.bounds(markdown);
        if first.end > second.start
            || self.place.table
            || last.place.table
            || self.place.whole
            || last.place.whole
        {
            return None;
        }
        if self.place.code || last.place.code {
            let start = self.to_source(from);
            let end = last.to_source(to).max(start);
            // Lines of one code block are written as typed; across a fence the blocks would come apart.
            let fence = markdown[start..end].lines().skip(1).any(|line| {
                let line = line.trim_start_matches([' ', '\t', '>']);
                line.starts_with("```") || line.starts_with("~~~")
            });
            if !(self.place.code && last.place.code) || fence {
                return None;
            }
            return Some(Change {
                caret: start + inserted.len(),
                range: start..end,
                text: inserted.to_owned(),
                leaf: None,
            });
        }
        let shown = |leaf: &Leaf, at: usize| {
            if leaf.text == EMPTY {
                0
            } else {
                at.min(leaf.text.len())
            }
        };
        let (from, to) = (shown(self, from), shown(last, to));
        // Text between marks this module doesn't know stays as it is.
        if !self.plain_marks(markdown) || !last.plain_marks(markdown) {
            let start = self.to_source(from);
            let end = last.to_source(to).max(start);
            let before = self.text[..from].chars().next_back();
            let after = last.text.get(to..).and_then(|rest| rest.chars().next());
            let text = escape(inserted, before, after, false);
            return Some(Change {
                caret: start + text.len(),
                range: start..end,
                text,
                leaf: None,
            });
        }
        let (mut runs, caret) = apply(
            &self.runs(markdown),
            from..shown(self, self.text.len()),
            inserted,
            style,
        );
        runs.extend(apply(&last.runs(markdown), 0..to, "", None).0);
        // An emptied paragraph keeps a placeholder, or it would leave the Markdown; a list item stays.
        if runs.iter().all(|run| run.text.is_empty())
            && Prefix::of(line_prefix(markdown, first.start))
                .item
                .is_none()
        {
            runs = vec![Run {
                text: EMPTY.to_owned(),
                ..Run::default()
            }];
        }
        let (text, places) = write(&runs, false);
        Some(Change {
            caret: first.start + places.get(caret).copied().unwrap_or(text.len()),
            range: first.start..second.end,
            text,
            leaf: None,
        })
    }

    /// Breaks the paragraph at shown byte `at`: a new paragraph or list item, or with `hard` a new line in it.
    pub fn split(&self, markdown: &str, at: usize, hard: bool) -> Option<Change> {
        if self.place.whole {
            return None;
        }
        let bounds = self.bounds(markdown);
        let prefix = Prefix::of(line_prefix(markdown, bounds.start));
        if self.place.code {
            let source = self.to_source(at);
            let indent: String = self
                .text
                .chars()
                .take_while(|character| *character == ' ' || *character == '\t')
                .collect();
            let text = format!("\n{}{indent}", prefix.container);
            return Some(Change {
                caret: source + text.len(),
                range: source..source,
                text,
                leaf: None,
            });
        }
        if self.place.table
            || self.is_empty()
            || !self.plain_marks(markdown)
            || (hard && prefix.heading)
        {
            return None;
        }
        let runs = split_at(&self.runs(markdown), &[at]);
        let mut length = 0;
        let index = runs
            .iter()
            .take_while(|run| {
                let fits = length + run.text.len() <= at;
                if fits {
                    length += run.text.len();
                }
                fits
            })
            .count();
        let (left, right) = runs.split_at(index);
        let separator = if hard {
            format!("\\\n{}", prefix.container)
        } else {
            match &prefix.item {
                Some(item) => format!("\n{item}"),
                None => format!("\n{}\n{}", prefix.container.trim_end(), prefix.container),
            }
        };
        let written = |runs: &[Run]| {
            if runs.is_empty() {
                EMPTY.to_owned()
            } else {
                write(runs, false).0
            }
        };
        let first = written(left);
        let first = first.trim_end_matches([' ', '\t']);
        let second = written(right);
        Some(Change {
            caret: bounds.start + first.len() + separator.len(),
            range: bounds,
            text: format!("{first}{separator}{second}"),
            leaf: None,
        })
    }

    /// Joins `next` onto the end of this paragraph, as Backspace at its start does.
    pub fn join(&self, markdown: &str, next: &Leaf) -> Option<Change> {
        let first = self.bounds(markdown);
        let second = next.bounds(markdown);
        if first.end > second.start {
            return None;
        }
        let between = &markdown[first.end..second.start];
        if self.place.code && next.place.code {
            if !between.contains('\n') || !between.chars().all(char::is_whitespace) {
                return None;
            }
            return Some(Change {
                range: first.end..second.start,
                text: String::new(),
                caret: first.end,
                leaf: None,
            });
        }
        let markers = |character: char| {
            character.is_whitespace()
                || "*+->#[]xX.)".contains(character)
                || character.is_ascii_digit()
        };
        if self.place != next.place
            || !between.contains('\n')
            || !between.chars().all(markers)
            || !self.plain_marks(markdown)
            || !next.plain_marks(markdown)
        {
            return None;
        }
        let mut runs = self.runs(markdown);
        let caret: usize = runs.iter().map(|run| run.text.len()).sum();
        runs.extend(next.runs(markdown));
        if runs.is_empty() {
            runs.push(Run {
                text: EMPTY.to_owned(),
                ..Run::default()
            });
        }
        let (text, places) = write(&runs, self.place.table);
        Some(Change {
            caret: first.start + places.get(caret).copied().unwrap_or(text.len()),
            range: first.start..second.end,
            text,
            leaf: None,
        })
    }

    /// Makes this empty paragraph a horizontal rule, with an empty paragraph after it for the caret.
    pub fn to_rule(&self, markdown: &str) -> Option<Change> {
        self.to_block(markdown, &["---"], None)
    }

    /// Puts `lines` in the empty paragraph's place, inside the quotes around it, with the caret at byte `caret` of
    /// the first line, or else in an empty paragraph after them.
    pub fn to_block(&self, markdown: &str, lines: &[&str], caret: Option<usize>) -> Option<Change> {
        if !self.is_empty() || self.pieces.is_empty() || self.place != Place::default() {
            return None;
        }
        let bounds = self.bounds(markdown);
        let start = markdown[..bounds.start]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        let prefix = Prefix::of(&markdown[start..bounds.start]);
        if prefix.item.is_some() {
            return None;
        }
        let container = prefix.container.as_str();
        let gap = format!("{}\n", container.trim_end());
        // Straight under a paragraph's line, a rule would underline it as a heading, and a table would join it.
        let above = start > 0 && {
            let line = line_prefix(markdown, start - 1);
            !line.trim_matches([' ', '\t', '>', '\r']).is_empty()
        };
        let mut text = if above { gap.clone() } else { String::new() };
        let first = start + text.len() + container.len();
        let written: Vec<String> = lines
            .iter()
            .map(|line| format!("{container}{line}"))
            .collect();
        text.push_str(&written.join("\n"));
        if let Some(at) = caret {
            return Some(Change {
                caret: first + at,
                range: start..bounds.end,
                text,
                leaf: None,
            });
        }
        text.push('\n');
        text.push_str(&gap);
        text.push_str(container);
        let caret = start + text.len();
        text.push_str(EMPTY);
        Some(Change {
            caret,
            range: start..bounds.end,
            text,
            leaf: None,
        })
    }

    /// Takes an empty paragraph out again, with the blank lines before it.
    pub fn remove_empty(&self, markdown: &str) -> Option<Change> {
        // A table cell's line is its row, which stays.
        if self.text != EMPTY || self.place.table {
            return None;
        }
        let bounds = self.bounds(markdown);
        let mut start = markdown[..bounds.start]
            .rfind('\n')
            .map_or(0, |index| index + 1);
        while start > 0 {
            let line = markdown[..start - 1]
                .rfind('\n')
                .map_or(0, |index| index + 1);
            if markdown[line..start - 1]
                .trim_matches([' ', '\t', '>', '\r'])
                .is_empty()
            {
                start = line;
                continue;
            }
            start -= 1;
            if markdown[..start].ends_with('\r') {
                start -= 1;
            }
            break;
        }
        Some(Change {
            range: start..bounds.end,
            text: String::new(),
            caret: start,
            leaf: None,
        })
    }
}

/// Whether a restyle of shown `range` takes in the run at `span`; a line break stays as it is.
fn restyled(range: &Range<usize>, span: &Range<usize>, run: &Run) -> bool {
    span.start >= range.start
        && span.end <= range.end
        && run.raw.as_ref().is_none_or(|raw| !raw.contains('\n'))
}

fn moved(at: usize, by: isize) -> usize {
    at.saturating_add_signed(by)
}

/// The pieces a parsed piece of text shows as.
fn pieces_of(markdown: &str, source: &markdown::Source) -> Vec<(String, Range<usize>, Kind)> {
    let range = source.range.clone();
    let text = source.text.as_str();
    let Some(written) = markdown.get(range.clone()) else {
        return vec![(text.to_owned(), range, Kind::Fixed)];
    };
    if written == text {
        // An escaped character's text starts after its backslash.
        if escaped(markdown, range.start)
            && let Some(first) = text.chars().next()
        {
            let split = first.len_utf8();
            let mut pieces = vec![(
                text[..split].to_owned(),
                range.start - 1..range.start + split,
                Kind::Fixed,
            )];
            if split < text.len() {
                pieces.push((
                    text[split..].to_owned(),
                    range.start + split..range.end,
                    Kind::Literal,
                ));
            }
            return pieces;
        }
        return vec![(text.to_owned(), range, Kind::Literal)];
    }
    if source.code {
        let fence = written.len() - written.trim_start_matches('`').len();
        if fence > 0 && written.len() >= 2 * fence {
            let inner = &written[fence..written.len() - fence];
            let start = range.start + fence;
            if inner == text {
                return vec![(text.to_owned(), start..start + text.len(), Kind::Literal)];
            }
            if inner.len() >= 2
                && inner.starts_with(' ')
                && inner.ends_with(' ')
                && &inner[1..inner.len() - 1] == text
            {
                return vec![(
                    text.to_owned(),
                    start + 1..start + 1 + text.len(),
                    Kind::Literal,
                )];
            }
        }
        return vec![(text.to_owned(), range, Kind::Fixed)];
    }
    if let Some(inner) = written
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        && inner == text
    {
        return vec![(
            text.to_owned(),
            range.start + 1..range.end - 1,
            Kind::Literal,
        )];
    }
    vec![(text.to_owned(), range, Kind::Fixed)]
}

/// Whether the character at `at` follows a backslash that escapes it.
fn escaped(markdown: &str, at: usize) -> bool {
    let backslashes = markdown.as_bytes()[..at]
        .iter()
        .rev()
        .take_while(|byte| **byte == b'\\')
        .count();
    backslashes % 2 == 1
        && markdown[at..].starts_with(|character: char| character.is_ascii_punctuation())
}

fn is_break(markdown: &str, piece: &Piece) -> bool {
    piece.kind == Kind::Fixed
        && markdown
            .get(piece.source.clone())
            .is_some_and(|written| written.contains('\n'))
}

/// How many bytes of `rest` close the marks of the text before it.
fn closing(rest: &str) -> usize {
    let mut at = 0;
    loop {
        let marks = rest[at..].len()
            - rest[at..]
                .trim_start_matches(['*', '_', '~', '`', '>'])
                .len();
        at += marks;
        if rest[at..].starts_with(']')
            && let Some(length) = link_tail(&rest[at..])
        {
            at += length;
            continue;
        }
        if marks == 0 {
            return at;
        }
    }
}

/// The length of a link's end, from its `]` through its destination or label.
fn link_tail(rest: &str) -> Option<usize> {
    let after = rest.strip_prefix(']')?;
    if let Some(inside) = after.strip_prefix('(') {
        let mut depth = 0;
        let mut quote = None;
        let mut escape = false;
        for (index, character) in inside.char_indices() {
            if escape {
                escape = false;
                continue;
            }
            match (character, quote) {
                ('\\', _) => escape = true,
                (_, Some(open)) if character == open => quote = None,
                (_, Some(_)) => {}
                ('"' | '\'', None) => quote = Some(character),
                ('(', None) => depth += 1,
                (')', None) if depth == 0 => return Some(2 + index + 1),
                (')', None) => depth -= 1,
                _ => {}
            }
        }
        return None;
    }
    if let Some(inside) = after.strip_prefix('[') {
        return inside.find(']').map(|index| 2 + index + 1);
    }
    Some(1)
}

/// Whether text between pieces holds nothing but marks and spaces.
fn marks_only(gap: &str) -> bool {
    let mut rest = gap;
    while let Some(character) = rest.chars().next() {
        if matches!(
            character,
            '*' | '_' | '~' | '`' | '[' | '<' | '>' | ' ' | '\t'
        ) {
            rest = &rest[1..];
            continue;
        }
        if character == ']'
            && let Some(length) = link_tail(rest)
        {
            rest = &rest[length..];
            continue;
        }
        return false;
    }
    true
}

/// The text of the line before byte `at`.
fn line_prefix(markdown: &str, at: usize) -> &str {
    let start = markdown[..at].rfind('\n').map_or(0, |index| index + 1);
    &markdown[start..at]
}

/// What starts a paragraph's first line: the quote marks, list marker and heading marks before its text.
#[derive(Debug, Default, PartialEq, Eq)]
struct Prefix {
    /// What starts the paragraph's other lines.
    container: String,
    /// What starts a new item after it, in a list.
    item: Option<String>,
    heading: bool,
}

impl Prefix {
    fn of(line: &str) -> Self {
        let mut prefix = Prefix::default();
        let mut item = String::new();
        let mut rest = line;
        while let Some(character) = rest.chars().next() {
            if character == ' ' || character == '\t' || character == '>' {
                prefix.container.push(character);
                item.push(character);
                rest = &rest[1..];
                continue;
            }
            let digits = rest.len()
                - rest
                    .trim_start_matches(|character: char| character.is_ascii_digit())
                    .len();
            let marker = match character {
                '-' | '*' | '+' => 1,
                _ if digits > 0 && rest[digits..].starts_with(['.', ')']) => digits + 1,
                _ => 0,
            };
            if marker > 0 && rest[marker..].starts_with([' ', '\t']) {
                let spaces =
                    rest[marker..].len() - rest[marker..].trim_start_matches([' ', '\t']).len();
                prefix.container.push_str(&" ".repeat(marker + spaces));
                item.push_str(&rest[..marker + spaces]);
                rest = &rest[marker + spaces..];
                for task in ["[ ]", "[x]", "[X]"] {
                    if let Some(after) = rest.strip_prefix(task)
                        && after.starts_with(' ')
                    {
                        prefix.container.push_str("    ");
                        item.push_str("[ ] ");
                        rest = &after[1..];
                    }
                }
                prefix.item = Some(item.clone());
                continue;
            }
            if character == '#' {
                prefix.heading = true;
                rest = rest.trim_start_matches('#').trim_start_matches([' ', '\t']);
                continue;
            }
            break;
        }
        prefix
    }
}

/// Text of one look on its way to being written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Run {
    text: String,
    style: Style,
    /// Written as it was, being an escape, entity or line break.
    raw: Option<String>,
    /// Text that was written as it shows, so it needs no new escapes.
    kept: bool,
    /// How its link was written after the link's text.
    tail: Option<String>,
}

/// Splits runs so that each of `places` falls between two of them.
fn split_at(runs: &[Run], places: &[usize]) -> Vec<Run> {
    let mut split = Vec::new();
    let mut at = 0;
    for run in runs {
        let end = at + run.text.len();
        let mut cuts: Vec<usize> = places
            .iter()
            .filter(|place| **place > at && **place < end && run.raw.is_none())
            .map(|place| place - at)
            .filter(|cut| run.text.is_char_boundary(*cut))
            .collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut from = 0;
        for cut in cuts.into_iter().chain([run.text.len()]) {
            if cut > from {
                split.push(Run {
                    text: run.text[from..cut].to_owned(),
                    ..run.clone()
                });
            }
            from = cut;
        }
        at = end;
    }
    split
}

/// Replaces the shown `range` of `runs` with `inserted`; the caret goes after it.
fn apply(
    runs: &[Run],
    range: Range<usize>,
    inserted: &str,
    style: Option<&Style>,
) -> (Vec<Run>, usize) {
    let runs = split_at(runs, &[range.start, range.end]);
    let mut kept = Vec::new();
    let mut at = 0;
    let mut start = range.start;
    let mut place = None;
    for run in runs {
        let span = at..at + run.text.len();
        at = span.end;
        let touched = span.start < range.end && range.start < span.end;
        if touched {
            start = start.min(span.start);
            place.get_or_insert(kept.len());
            continue;
        }
        if place.is_none() && span.start >= range.end && !range.is_empty() {
            place = Some(kept.len());
        }
        if place.is_none() && span.start >= range.start && range.is_empty() {
            place = Some(kept.len());
        }
        kept.push(run);
    }
    let index = place.unwrap_or(kept.len());
    // Spaces typed in this style were written after its marks, which can't close after a space.
    if let Some(style) = style.filter(|_| !inserted.trim().is_empty()) {
        let spaces =
            |run: &Run| run.raw.is_none() && run.text.trim().is_empty() && !run.text.contains('\n');
        let back = kept[..index]
            .iter()
            .rposition(|run| !spaces(run))
            .map_or(0, |found| found + 1);
        if back > 0 && back < index && kept[back - 1].style == *style {
            for run in &mut kept[back..index] {
                run.style = style.clone();
            }
        }
    }
    if !inserted.is_empty() {
        let around = |run: &Run| run.raw.as_ref().is_none_or(|raw| !raw.contains('\n'));
        let inherited = style.cloned().or_else(|| {
            let before = index
                .checked_sub(1)
                .and_then(|index| kept.get(index))
                .filter(|run| around(run));
            let after = kept.get(index).filter(|run| around(run));
            before.or(after).map(|run| run.style.clone())
        });
        let style = inherited.unwrap_or_default();
        let tail = kept
            .iter()
            .find(|run| run.style.link.is_some() && run.style.link == style.link)
            .and_then(|run| run.tail.clone());
        kept.insert(
            index,
            Run {
                text: inserted.to_owned(),
                style,
                raw: None,
                kept: false,
                tail,
            },
        );
    }
    (kept, start + inserted.len())
}

/// One layer of marks, outermost first.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Layer {
    Link(String, Option<String>),
    Strikethrough,
    Strong,
    Emphasis,
    Code,
}

impl Layer {
    fn delimited(&self) -> bool {
        matches!(self, Layer::Strikethrough | Layer::Strong | Layer::Emphasis)
    }
}

fn layers(run: &Run) -> Vec<Layer> {
    let style = &run.style;
    let mut layers = Vec::new();
    if let Some(link) = &style.link {
        layers.push(Layer::Link(link.clone(), run.tail.clone()));
    }
    if style.strikethrough {
        layers.push(Layer::Strikethrough);
    }
    if style.strong {
        layers.push(Layer::Strong);
    }
    if style.emphasis {
        layers.push(Layer::Emphasis);
    }
    if style.code {
        layers.push(Layer::Code);
    }
    layers
}

fn same_layer(first: &Layer, second: &Layer) -> bool {
    match (first, second) {
        (Layer::Link(first, _), Layer::Link(second, _)) => first == second,
        _ => first == second,
    }
}

/// Joins runs that look alike, giving spaces between two alike runs their look.
fn normalize(runs: &[Run]) -> Vec<Run> {
    let mut runs = runs.to_vec();
    for index in 1..runs.len().saturating_sub(1) {
        let blank = runs[index].raw.is_none() && runs[index].text.trim().is_empty();
        let before = &runs[index - 1];
        let after = &runs[index + 1];
        if blank
            && before.raw.is_none()
            && after.raw.is_none()
            && before.style == after.style
            && !before.style.code
        {
            let (style, tail) = (before.style.clone(), before.tail.clone());
            runs[index].style = style;
            runs[index].tail = tail;
        }
    }
    let mut joined: Vec<Run> = Vec::new();
    for run in runs {
        if run.text.is_empty() {
            continue;
        }
        if let Some(last) = joined.last_mut()
            && last.raw.is_none()
            && run.raw.is_none()
            && last.style == run.style
            && (last.kept == run.kept || run.style.code)
        {
            last.text.push_str(&run.text);
            continue;
        }
        joined.push(run);
    }
    joined
}

fn common(first: &[Layer], second: &[Layer]) -> usize {
    first
        .iter()
        .zip(second)
        .take_while(|(first, second)| same_layer(first, second))
        .count()
}

/// Markdown being written, with where each shown byte goes in it.
struct Writer {
    out: String,
    places: Vec<usize>,
    shown: usize,
    line_start: bool,
    /// Spaces held back until the marks before them close.
    deferred: String,
    deferred_at: usize,
    table: bool,
}

impl Writer {
    fn mark(&mut self) {
        self.places[self.shown] = self.out.len();
    }

    /// Spaces before opening marks, dropped at the start of a line as Markdown would drop them.
    fn spaces(&mut self, spaces: &str) {
        for character in spaces.chars() {
            self.mark();
            if !self.line_start {
                self.out.push(character);
            }
            self.shown += character.len_utf8();
        }
        self.mark();
    }

    fn raw(&mut self, raw: &str, shown: usize) {
        self.mark();
        self.out.push_str(raw);
        self.shown += shown;
        self.mark();
        self.line_start = raw.contains('\n');
    }

    fn code(&mut self, body: &str) {
        let fence = "`".repeat(longest_run(body, '`') + 1);
        let pad = body.starts_with('`')
            || body.ends_with('`')
            || (body.starts_with(' ') && body.ends_with(' ') && !body.trim().is_empty());
        let pad = if pad { " " } else { "" };
        self.out.push_str(&fence);
        self.out.push_str(pad);
        for character in body.chars() {
            self.mark();
            self.out.push(character);
            self.shown += character.len_utf8();
        }
        self.mark();
        self.out.push_str(pad);
        self.out.push_str(&fence);
        self.line_start = false;
    }

    fn text(&mut self, body: &str, kept: bool) {
        let mut escape_at = None;
        let mut before = self.out.chars().next_back();
        for (offset, character) in body.char_indices() {
            self.mark();
            if self.line_start && (character == ' ' || character == '\t') {
                self.shown += 1;
                continue;
            }
            if self.line_start {
                escape_at = line_escape(&body[offset..]).map(|at| offset + at);
                self.line_start = false;
            }
            let after = body[offset + character.len_utf8()..].chars().next();
            if escape_at == Some(offset)
                || (!kept && must_escape(character, before, after, self.table))
            {
                self.out.push('\\');
            }
            self.out.push(character);
            self.shown += character.len_utf8();
            before = Some(character);
        }
        self.mark();
    }

    fn defer(&mut self, trailing: &str) {
        if trailing.is_empty() {
            return;
        }
        if self.deferred.is_empty() {
            self.deferred_at = self.shown;
        }
        self.deferred.push_str(trailing);
        self.shown += trailing.len();
    }

    fn flush(&mut self) {
        let mut at = self.deferred_at;
        for character in std::mem::take(&mut self.deferred).chars() {
            self.places[at] = self.out.len();
            self.out.push(character);
            at += character.len_utf8();
            self.places[at] = self.out.len();
        }
    }
}

/// Writes runs as Markdown, with where each shown byte went.
fn write(runs: &[Run], table: bool) -> (String, Vec<usize>) {
    let runs = normalize(runs);
    let length: usize = runs.iter().map(|run| run.text.len()).sum();
    let mut writer = Writer {
        out: String::new(),
        places: vec![0; length + 1],
        shown: 0,
        line_start: true,
        deferred: String::new(),
        deferred_at: 0,
        table,
    };
    let mut open: Vec<Layer> = Vec::new();
    for (index, run) in runs.iter().enumerate() {
        let next = runs.get(index + 1).map(layers).unwrap_or_default();
        let breaks = run.raw.as_ref().is_some_and(|raw| raw.contains('\n'));
        // Marks that end at a line break close before it.
        let mut target = if breaks {
            open[..common(&open, &next)].to_vec()
        } else {
            layers(run)
        };
        if run.raw.is_none() && run.text.trim().is_empty() {
            target.truncate(common(&open, &target));
        }
        let keep = common(&open, &target);
        for layer in open[keep..].iter().rev() {
            writer.out.push_str(&closer(layer));
        }
        open.truncate(keep);
        writer.flush();
        let code = target.last() == Some(&Layer::Code);
        let mut text = run.text.as_str();
        if run.raw.is_none() && !code && target[keep..].iter().any(Layer::delimited) {
            let body = text.trim_start();
            writer.spaces(&text[..text.len() - body.len()]);
            text = body;
        }
        for layer in &target[keep..] {
            if *layer != Layer::Code {
                writer.out.push_str(&opener(layer));
                writer.line_start = false;
                open.push(layer.clone());
            }
        }
        if let Some(raw) = &run.raw {
            writer.raw(raw, run.text.len());
            continue;
        }
        // Spaces before marks that close after this run go after them.
        let staying = common(&open, &next);
        let (body, trailing) = if !code && open[staying..].iter().any(Layer::delimited) {
            let body = text.trim_end();
            (body, &text[body.len()..])
        } else {
            (text, "")
        };
        if code {
            writer.code(body);
        } else {
            writer.text(body, run.kept);
        }
        writer.defer(trailing);
    }
    for layer in open.iter().rev() {
        writer.out.push_str(&closer(layer));
    }
    writer.flush();
    (writer.out, writer.places)
}

fn opener(layer: &Layer) -> String {
    match layer {
        Layer::Link(..) => "[".into(),
        Layer::Strikethrough => "~~".into(),
        Layer::Strong => "**".into(),
        Layer::Emphasis => "*".into(),
        Layer::Code => String::new(),
    }
}

fn closer(layer: &Layer) -> String {
    match layer {
        Layer::Link(_, Some(tail)) => tail.clone(),
        Layer::Link(url, None) => {
            if url.is_empty()
                || url.contains(|character: char| {
                    character.is_whitespace() || "()<>".contains(character)
                })
            {
                format!("](<{}>)", url.replace('<', "%3C").replace('>', "%3E"))
            } else {
                format!("]({url})")
            }
        }
        Layer::Strikethrough => "~~".into(),
        Layer::Strong => "**".into(),
        Layer::Emphasis => "*".into(),
        Layer::Code => String::new(),
    }
}

fn longest_run(text: &str, of: char) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for character in text.chars() {
        if character == of {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}

/// Where a backslash keeps text that starts a line from reading as a heading, quote or list.
fn line_escape(text: &str) -> Option<usize> {
    let first = text.chars().next()?;
    if matches!(
        first,
        '#' | '>' | '-' | '+' | '=' | '*' | '_' | '`' | '~' | '|' | '<'
    ) {
        return Some(0);
    }
    let digits = text.len()
        - text
            .trim_start_matches(|character: char| character.is_ascii_digit())
            .len();
    (digits > 0 && digits < 10 && text[digits..].starts_with(['.', ')'])).then_some(digits)
}

/// Whether a typed character needs a backslash to show as itself.
fn must_escape(character: char, before: Option<char>, after: Option<char>, table: bool) -> bool {
    match character {
        '\\' | '`' | '*' | '[' | ']' | '<' | '~' => true,
        '|' => table,
        '_' => {
            !(before.is_some_and(char::is_alphanumeric) && after.is_some_and(char::is_alphanumeric))
        }
        '&' => after.is_some_and(|next| next.is_ascii_alphanumeric() || next == '#'),
        _ => false,
    }
}

/// A line of text written as a paragraph's, so nothing at its start makes it a heading, quote or list.
pub fn escape_line(text: &str) -> String {
    let mut written = escape(text, None, None, false);
    if let Some(at) = line_escape(&written) {
        written.insert(at, '\\');
    }
    written
}

/// Typed text written so it shows as typed, between the characters `before` and `after`.
pub fn escape(text: &str, before: Option<char>, after: Option<char>, table: bool) -> String {
    let mut out = String::new();
    let mut previous = before;
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        let next = chars.peek().copied().or(after);
        if must_escape(character, previous, next, table) {
            out.push('\\');
        }
        out.push(character);
        previous = Some(character);
    }
    out
}

/// Every paragraph, code line, horizontal rule and picture of a document, in order, with where each sits; rules
/// and pictures have no text.
pub fn leaves(items: &[markdown::Item]) -> Vec<(Option<&markdown::Text>, Place)> {
    walked(items).0
}

/// The address of every picture, in the order `leaves` has them.
pub fn pictures(items: &[markdown::Item]) -> Vec<&markdown::Uri> {
    walked(items).1
}

type Walked<'a> = (
    Vec<(Option<&'a markdown::Text>, Place)>,
    Vec<&'a markdown::Uri>,
);

fn walked(items: &[markdown::Item]) -> Walked<'_> {
    fn walk<'a>(items: &'a [markdown::Item], table: bool, out: &mut Walked<'a>) {
        for item in items {
            match item {
                markdown::Item::Heading(_, text) | markdown::Item::Paragraph(text) => {
                    out.0.push((
                        Some(text),
                        Place {
                            table,
                            ..Place::default()
                        },
                    ));
                }
                markdown::Item::CodeBlock { lines, .. } => {
                    for line in lines {
                        out.0.push((
                            Some(line),
                            Place {
                                code: true,
                                table,
                                ..Place::default()
                            },
                        ));
                    }
                }
                markdown::Item::List { bullets, .. } => {
                    for bullet in bullets {
                        let (markdown::Bullet::Point { items }
                        | markdown::Bullet::Task { items, .. }) = bullet;
                        walk(items, table, out);
                    }
                }
                markdown::Item::Quote(items) => walk(items, table, out),
                markdown::Item::Table { columns, rows } => {
                    for column in columns {
                        walk(&column.header, true, out);
                    }
                    for row in rows {
                        for cell in row.cells() {
                            walk(cell, true, out);
                        }
                    }
                }
                markdown::Item::Rule => out.0.push((
                    None,
                    Place {
                        whole: true,
                        table,
                        ..Place::default()
                    },
                )),
                markdown::Item::Image { url, .. } => {
                    out.0.push((
                        None,
                        Place {
                            whole: true,
                            picture: true,
                            table,
                            ..Place::default()
                        },
                    ));
                    out.1.push(url);
                }
            }
        }
    }
    let mut out = (Vec::new(), Vec::new());
    walk(items, false, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_through_paragraphs_join_what_is_left() {
        let markdown = "Some **bold** text.\n\n- First item\n- Second\n";
        let (first, last) = (leaf_of(markdown, 0), leaf_of(markdown, 1));
        let change = first
            .edit_through(markdown, 7, &last, 8, "", None)
            .expect("a change");
        let joined = apply_change(markdown, &change);
        assert_eq!(shown(&joined), ["Some boem", "Second"]);
        assert_eq!(
            styles(&joined, 0)[1],
            (
                "bo".to_owned(),
                Style {
                    strong: true,
                    ..Style::default()
                }
            )
        );
        // Typing over all of it keeps the first paragraph's place.
        let change = first
            .edit_through(markdown, 0, &last, 10, "New", None)
            .expect("a change");
        assert_eq!(apply_change(markdown, &change), "New\n- Second\n");
        assert_eq!(change.caret, 3);
    }

    #[test]
    fn edits_through_code_lines_stay_in_their_block() {
        let markdown = "```\nlet x = 1;\nlet y = 2;\n```\n\nAfter\n";
        let (first, second) = (leaf_of(markdown, 0), leaf_of(markdown, 1));
        let change = first
            .edit_through(markdown, 4, &second, 4, "", None)
            .expect("a change");
        assert_eq!(
            apply_change(markdown, &change),
            "```\nlet y = 2;\n```\n\nAfter\n"
        );
        // Out of the block, the fence would go, so nothing changes.
        assert!(
            first
                .edit_through(markdown, 4, &leaf_of(markdown, 2), 2, "", None)
                .is_none()
        );
    }

    #[test]
    fn restyles_through_paragraphs_as_one() {
        let markdown = "One **two**\n\nthree\n";
        let (first, last) = (leaf_of(markdown, 0), leaf_of(markdown, 1));
        // Not all of it is bold, so all of it becomes bold.
        assert_eq!(first.styled(markdown, 0..7, Toggle::Strong), Some(false));
        assert_eq!(last.styled(markdown, 0..5, Toggle::Strong), Some(false));
        assert_eq!(first.styled(markdown, 4..7, Toggle::Strong), Some(true));
        let change = first
            .restyle_as(markdown, 4..7, Toggle::Strong, true)
            .expect("a change");
        assert_eq!(apply_change(markdown, &change), markdown);
        let change = last
            .restyle_as(markdown, 0..5, Toggle::Strong, true)
            .expect("a change");
        assert_eq!(
            apply_change(markdown, &change),
            "One **two**\n\n**three**\n"
        );
    }

    #[test]
    fn plain_takes_every_style_but_links_off() {
        let markdown = "Some **bold**, *it*, `code` and ~~gone~~ [link](u).\n";
        let leaf = leaf_of(markdown, 0);
        let change = leaf.plain(markdown, 0..leaf.text.len()).expect("a change");
        assert_eq!(
            apply_change(markdown, &change),
            "Some bold, it, code and gone [link](u).\n"
        );
        // The rest of a word stays bold.
        let change = leaf.plain(markdown, 7..9).expect("a change");
        assert_eq!(
            apply_change(markdown, &change),
            "Some **bo**ld, *it*, `code` and ~~gone~~ [link](u).\n"
        );
        assert!(leaf.plain(markdown, 0..4).is_none());
    }

    #[test]
    fn emptied_table_cells_stay_blank() {
        let markdown = "| a | b |\n|---|---|\n| c | d |\n";
        let leaf = leaf_of(markdown, 2);
        assert_eq!(leaf.text, "c");
        let change = leaf.edit(markdown, 0..1, "", None).expect("a change");
        let emptied = apply_change(markdown, &change);
        assert_eq!(emptied, "| a | b |\n|---|---|\n|  | d |\n");
        let blank = leaf_of(&emptied, 2);
        assert!(blank.remove_empty(&emptied).is_none());
        // Typing goes back into the cell.
        let typed = blank.edit(&emptied, 0..0, "e", None).expect("a change");
        assert_eq!(
            apply_change(&emptied, &typed),
            "| a | b |\n|---|---|\n| e | d |\n"
        );
    }

    #[test]
    fn empty_paragraphs_take_blocks_with_the_caret_inside() {
        let lines = ["| a |", "| - |"];
        let markdown = "A\n\n\u{200b}\n\nB\n";
        let change = leaf_of(markdown, 1)
            .to_block(markdown, &lines, Some(2))
            .expect("a change");
        let made = apply_change(markdown, &change);
        assert_eq!(made, "A\n\n| a |\n| - |\n\nB\n");
        assert_eq!(&made[change.caret..change.caret + 1], "a");
        let quoted = "> \u{200b}\n";
        let change = leaf_of(quoted, 0)
            .to_block(quoted, &lines, Some(2))
            .expect("a change");
        assert_eq!(apply_change(quoted, &change), "> | a |\n> | - |\n");
    }

    #[test]
    fn empty_paragraphs_become_rules() {
        let made = |markdown: &str, nth: usize| {
            leaf_of(markdown, nth)
                .to_rule(markdown)
                .map(|change| apply_change(markdown, &change))
        };
        assert_eq!(
            made("A\n\n\u{200b}\n\nB\n", 1).as_deref(),
            Some("A\n\n---\n\n\u{200b}\n\nB\n")
        );
        assert_eq!(
            made("> A\n>\n> \u{200b}\n", 1).as_deref(),
            Some("> A\n>\n> ---\n>\n> \u{200b}\n")
        );
        assert_eq!(
            made("# \u{200b}\n", 0).as_deref(),
            Some("---\n\n\u{200b}\n")
        );
        assert_eq!(made("- \u{200b}\n", 0), None);
        assert_eq!(made("A\n", 0), None);
        // Rules are listed with no text, and stay out of what shows.
        let items: Vec<markdown::Item> = markdown::parse("A\n\n---\n\nB\n").collect();
        let found = leaves(&items);
        assert!(found.len() == 3 && found[1].0.is_none() && found[1].1.whole);
        assert_eq!(shown("A\n\n---\n\nB\n"), ["A", "B"]);
        assert_eq!(Leaf::whole(3..7, false).bounds("A\n\n---\n\nB\n"), 3..7);
    }

    #[test]
    fn pictures_part_the_text_around_them() {
        let markdown = "See ![x](a.png) here.\n";
        let items: Vec<markdown::Item> = markdown::parse(markdown).collect();
        let found = leaves(&items);
        assert_eq!(found.len(), 3);
        assert!(found[1].1.picture);
        assert_eq!(shown(markdown), ["See ", "here."]);
        let after = Leaf::new(markdown, &found[2].0.unwrap().sources(), found[2].1);
        assert_eq!(after.bounds(markdown), 16..21);
        assert_eq!(shown("# Logo ![x](a.png)\n"), ["Logo "]);
        assert_eq!(shown("- One ![x](a.png)\n  two\n"), ["One ", "two"]);
        // Badges in a row add no paragraphs between them.
        let badges = "[![a](a.svg)](https://a.example) [![b](b.svg)](https://b.example)\n";
        let items: Vec<markdown::Item> = markdown::parse(badges).collect();
        assert_eq!(leaves(&items).len(), 2);
    }

    #[test]
    fn empty_table_cells_take_typing() {
        let markdown = "| a | b |\n|---|---|\n|  | x |\n";
        let items: Vec<markdown::Item> = markdown::parse(markdown).collect();
        assert_eq!(leaves(&items).len(), 4);
        let leaf = leaf_of(markdown, 2);
        assert!(leaf.place.table);
        let change = leaf.edit(markdown, 0..0, "y", None).expect("an edit");
        assert_eq!(
            apply_change(markdown, &change),
            "| a | b |\n|---|---|\n| y | x |\n"
        );
    }

    fn leaf_of(markdown: &str, nth: usize) -> Leaf {
        let items: Vec<markdown::Item> = markdown::parse(markdown).collect();
        let (text, place) = leaves(&items)[nth];
        Leaf::new(markdown, &text.expect("text").sources(), place)
    }

    fn apply_change(markdown: &str, change: &Change) -> String {
        let mut text = markdown.to_owned();
        text.replace_range(change.range.clone(), &change.text);
        text
    }

    /// The shown text of every paragraph, to check a change reads back as meant.
    fn shown(markdown: &str) -> Vec<String> {
        let items: Vec<markdown::Item> = markdown::parse(markdown).collect();
        leaves(&items)
            .into_iter()
            .filter_map(|(text, place)| Some(Leaf::new(markdown, &text?.sources(), place).text))
            .collect()
    }

    fn styles(markdown: &str, nth: usize) -> Vec<(String, Style)> {
        let leaf = leaf_of(markdown, nth);
        leaf.pieces
            .iter()
            .map(|piece| {
                (
                    leaf.text[piece.shown.clone()].to_owned(),
                    piece.style.clone(),
                )
            })
            .collect()
    }

    fn typed(markdown: &str, nth: usize, at: usize, text: &str) -> (String, Change) {
        let leaf = leaf_of(markdown, nth);
        let change = leaf.edit(markdown, at..at, text, None).expect("an edit");
        (apply_change(markdown, &change), change)
    }

    #[test]
    fn pieces_map_to_their_bytes() {
        let markdown = "Some **bold** and `code` with \\* and &amp; here\nnext line";
        let leaf = leaf_of(markdown, 0);
        assert_eq!(leaf.text, "Some bold and code with * and & here next line");
        for piece in &leaf.pieces {
            if piece.kind == Kind::Literal {
                assert_eq!(
                    &markdown[piece.source.clone()],
                    &leaf.text[piece.shown.clone()]
                );
            }
        }
        let star = leaf.text.find('*').expect("a star");
        assert_eq!(
            leaf.to_source(star),
            markdown.find("\\*").expect("the escape")
        );
        assert_eq!(
            leaf.to_shown(markdown.find("next").expect("next")),
            leaf.text.find("next").expect("next")
        );
    }

    #[test]
    fn typing_in_a_word_changes_only_its_bytes() {
        let markdown = "Hello **bold** world";
        let (after, change) = typed(markdown, 0, 3, "p");
        assert_eq!(after, "Helplo **bold** world");
        assert_eq!(change.range, 3..3);
        let leaf = change.leaf.expect("known without parsing");
        assert_eq!(leaf, leaf_of(&after, 0));
        let (after, _) = typed(markdown, 0, 10, "er");
        assert_eq!(after, "Hello **bolder** world");
    }

    #[test]
    fn typed_marks_are_escaped() {
        for (typed_text, shows) in [
            ("*", "a*b c"),
            ("_x_", "a_x_b c"),
            ("[", "a[b c"),
            ("`", "a`b c"),
        ] {
            let (after, _) = typed("ab c", 0, 1, typed_text);
            assert_eq!(shown(&after), vec![shows.to_owned()], "{after}");
        }
        let (after, _) = typed("snake case", 0, 5, "_");
        assert_eq!(after, "snake_ case".replace("_ ", "\\_ "));
        let (after, _) = typed("ab", 0, 1, "_");
        assert_eq!(after, "a_b");
    }

    #[test]
    fn a_line_start_stays_text() {
        let (after, _) = typed("a heading", 0, 0, "# ");
        assert_eq!(shown(&after), vec!["# a heading".to_owned()], "{after}");
        let leaf = leaf_of("x# not a heading", 0);
        let change = leaf
            .edit("x# not a heading", 0..1, "", None)
            .expect("an edit");
        let after = apply_change("x# not a heading", &change);
        assert_eq!(shown(&after), vec!["# not a heading".to_owned()], "{after}");
        let markdown = "x1. not a list";
        let change = leaf_of(markdown, 0)
            .edit(markdown, 0..1, "", None)
            .expect("an edit");
        let after = apply_change(markdown, &change);
        assert_eq!(shown(&after), vec!["1. not a list".to_owned()], "{after}");
    }

    #[test]
    fn a_space_at_the_edge_of_bold_goes_outside_it() {
        let markdown = "a **bold** b";
        let (after, change) = typed(markdown, 0, 6, " ");
        assert_eq!(shown(&after), vec!["a bold  b".to_owned()], "{after}");
        assert_eq!(
            styles(&after, 0)[1],
            (
                "bold".to_owned(),
                Style {
                    strong: true,
                    ..Style::default()
                }
            )
        );
        assert_eq!(leaf_of(&after, 0).to_shown(change.caret), 7);
    }

    #[test]
    fn typing_in_a_style_keeps_it_past_spaces() {
        let bold = Style {
            strong: true,
            ..Style::default()
        };
        let mut markdown = "\u{200b}\n".to_owned();
        let mut leaf = leaf_of(&markdown, 0);
        let mut caret = 0;
        for typed in "bold words".chars() {
            let change = leaf
                .edit(&markdown, caret..caret, &typed.to_string(), Some(&bold))
                .expect("an edit");
            markdown = apply_change(&markdown, &change);
            leaf = change.leaf.clone().unwrap_or_else(|| {
                let mut leaf = leaf_of(&markdown, 0);
                leaf.extend_to(&markdown, change.caret);
                leaf
            });
            caret = leaf.to_shown(change.caret);
        }
        assert_eq!(markdown, "**bold words**\n");
    }

    #[test]
    fn deleting_across_styles_keeps_the_rest_styled() {
        let markdown = "foo **bar** baz";
        let leaf = leaf_of(markdown, 0);
        let change = leaf.edit(markdown, 2..6, "", None).expect("an edit");
        let after = apply_change(markdown, &change);
        assert_eq!(shown(&after), vec!["for baz".to_owned()], "{after}");
        assert!(
            styles(&after, 0)
                .iter()
                .any(|(text, style)| text == "r" && style.strong),
            "{after}"
        );
        assert_eq!(leaf_of(&after, 0).to_shown(change.caret), 2);
    }

    #[test]
    fn deleting_all_of_a_bold_word_takes_its_marks() {
        let markdown = "foo **b** baz";
        let change = leaf_of(markdown, 0)
            .edit(markdown, 4..5, "", None)
            .expect("an edit");
        let after = apply_change(markdown, &change);
        assert_eq!(after, "foo  baz");
    }

    #[test]
    fn bold_turns_on_and_off() {
        let markdown = "one two three";
        let change = leaf_of(markdown, 0)
            .restyle(markdown, 4..7, Toggle::Strong)
            .expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(after, "one **two** three");
        let change = leaf_of(&after, 0)
            .restyle(&after, 4..7, Toggle::Strong)
            .expect("a change");
        assert_eq!(apply_change(&after, &change), markdown);
        let change = leaf_of(markdown, 0)
            .restyle(markdown, 2..9, Toggle::Emphasis)
            .expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(shown(&after), vec![markdown.to_owned()], "{after}");
        assert_eq!(after, "on*e two t*hree");
    }

    #[test]
    fn styling_part_of_a_link_keeps_the_link() {
        let markdown = "see [the docs](https://example.com \"Docs\") now";
        let change = leaf_of(markdown, 0)
            .restyle(markdown, 4..7, Toggle::Strong)
            .expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(
            after,
            "see [**the** docs](https://example.com \"Docs\") now"
        );
    }

    #[test]
    fn enter_makes_a_paragraph_or_an_item() {
        let markdown = "first second";
        let change = leaf_of(markdown, 0)
            .split(markdown, 6, false)
            .expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(after, "first\n\nsecond");
        assert_eq!(change.caret, after.find("second").expect("second"));
        let markdown = "- [x] one two\n- three";
        let change = leaf_of(markdown, 0)
            .split(markdown, 4, false)
            .expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(after, "- [x] one\n- [ ] two\n- three");
        let markdown = "> quoted *text here*";
        let change = leaf_of(markdown, 0)
            .split(markdown, 11, false)
            .expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(after, "> quoted *text*\n>\n> *here*");
        assert_eq!(
            shown(&after),
            vec!["quoted text".to_owned(), "here".to_owned()]
        );
    }

    #[test]
    fn enter_at_the_end_leaves_an_empty_paragraph() {
        let markdown = "# Title\n\nbody";
        let change = leaf_of(markdown, 0)
            .split(markdown, 5, false)
            .expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(after, format!("# Title\n\n{EMPTY}\n\nbody"));
        let empty = leaf_of(&after, 1);
        assert_eq!(empty.text, EMPTY);
        let (typed_after, _) = typed(&after, 1, 0, "x");
        assert_eq!(typed_after, "# Title\n\nx\n\nbody");
        let removed = empty.remove_empty(&after).expect("a change");
        assert_eq!(apply_change(&after, &removed), "# Title\n\nbody");
    }

    #[test]
    fn deleting_all_the_text_keeps_the_paragraph() {
        for (markdown, nth, emptied) in [
            (
                "one\n\nHi\n\n- item",
                1,
                format!("one\n\n{EMPTY}\n\n- item"),
            ),
            (
                "one\n\n**Hi**\n\n- item",
                1,
                format!("one\n\n{EMPTY}\n\n- item"),
            ),
        ] {
            let change = leaf_of(markdown, nth)
                .edit(markdown, 0..2, "", None)
                .expect("an edit");
            let after = apply_change(markdown, &change);
            assert_eq!(after, emptied);
            let empty = leaf_of(&after, nth);
            assert_eq!(empty.text, EMPTY);
            assert_eq!(empty.to_shown(change.caret), 0);
        }
    }

    #[test]
    fn an_empty_list_item_takes_typing() {
        let markdown = "- First\n- \n- Second";
        assert_eq!(shown(markdown), vec!["First", "", "Second"]);
        let (after, _) = typed(markdown, 1, 0, "x*");
        assert_eq!(after, "- First\n- x\\*\n- Second");
        let typed_leaf = leaf_of(&after, 1);
        let change = typed_leaf
            .edit(&after, 0..typed_leaf.text.len(), "", None)
            .expect("an edit");
        let emptied = apply_change(&after, &change);
        assert_eq!(emptied, markdown);
        assert_eq!(leaf_of(&emptied, 1).text, "");
        let (task, _) = typed("- [ ] \n- b", 0, 0, "a");
        assert_eq!(task, "- [ ] a\n- b");
    }

    #[test]
    fn shift_enter_breaks_the_line() {
        let markdown = "> one two";
        let change = leaf_of(markdown, 0)
            .split(markdown, 4, true)
            .expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(after, "> one\\\n> two");
        assert_eq!(shown(&after), vec!["one\ntwo".to_owned()]);
    }

    #[test]
    fn backspace_at_the_start_joins_paragraphs() {
        let markdown = "**one**\n\n**two** three";
        let first = leaf_of(markdown, 0);
        let second = leaf_of(markdown, 1);
        let change = first.join(markdown, &second).expect("a change");
        let after = apply_change(markdown, &change);
        assert_eq!(after, "**onetwo** three");
        assert_eq!(leaf_of(&after, 0).to_shown(change.caret), 3);
        let markdown = "- one\n- two";
        let change = leaf_of(markdown, 0)
            .join(markdown, &leaf_of(markdown, 1))
            .expect("a change");
        assert_eq!(apply_change(markdown, &change), "- onetwo");
    }

    #[test]
    fn code_lines_are_written_as_typed() {
        let markdown = "```\nlet x = 1;\n    y\n```\n";
        let (after, change) = typed(markdown, 0, 4, "*_");
        assert_eq!(after, "```\nlet *_x = 1;\n    y\n```\n");
        assert!(change.leaf.is_some());
        let change = leaf_of(markdown, 1)
            .split(markdown, 5, false)
            .expect("a change");
        assert_eq!(
            apply_change(markdown, &change),
            "```\nlet x = 1;\n    y\n    \n```\n"
        );
        let change = leaf_of(markdown, 0)
            .join(markdown, &leaf_of(markdown, 1))
            .expect("a change");
        assert_eq!(
            apply_change(markdown, &change),
            "```\nlet x = 1;    y\n```\n"
        );
    }

    #[test]
    fn unknown_marks_are_left_alone() {
        let markdown = "a <b>c</b> d";
        let leaf = leaf_of(markdown, 0);
        assert!(!leaf.plain_marks(markdown));
        let last = leaf.text.len();
        let change = leaf
            .edit(markdown, last..last, " e", None)
            .expect("an edit");
        assert_eq!(apply_change(markdown, &change), "a <b>c</b> d e");
        assert!(leaf.restyle(markdown, 0..1, Toggle::Strong).is_none());
    }

    #[test]
    fn pipes_in_tables_are_escaped() {
        let markdown = "| a | b |\n|---|---|\n| c | d |\n";
        let (after, _) = typed(markdown, 2, 1, "|");
        assert_eq!(after, "| a | b |\n|---|---|\n| c\\| | d |\n");
    }
}
