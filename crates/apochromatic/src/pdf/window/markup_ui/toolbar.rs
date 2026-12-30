//! The markup strip shared by PDF windows and the image editor.
//! Build menu contents only while visible. In particular canvas previews
//! and font samples should cost nothing while a pen is moving.

use apochromatic_pdf::annotation::{Align, Font, Kind, Rgb, Style, TextMarkup};
use iced::Element;
use iced::widget::{container, text};

use super::{
    Menu, Message, PdfViewer, PdfWindow, Shape, Tool, edit, markup_label, page_face, sample,
    shape_icon, swatch, to_color,
};
use crate::pdf::notation::Notation;
use crate::pdf::viewer::editing::{
    EditMessage, FONT_SIZES, HIGHLIGHT_COLORS, LINE_WIDTHS, SWATCHES, StyleChange,
};
use crate::pdf::window::Bar;
use crate::ui::button::Kind as ButtonKind;
use crate::ui::component::{self, GROUP_GAP, TOOL_WIDTH};
use crate::ui::dropdown::{self, Entry, Segment};
use crate::ui::toolbar::{Priority, Tool as Command, Toolbar};
use crate::ui::{self, Icon, Type};

/// Labelled menus keep the same hit box while a style is selected.
/// Collapse a long translation to its icon before it can crowd the next tool.
fn label_width(label: &str, room: f32) -> Option<f32> {
    let width = ui::font::measure(label, Type::LabelLarge).ceil() + 62.0;
    (width <= room).then_some(width)
}

fn tabs(current: Menu, choices: [(String, Menu); 2]) -> Entry<Message> {
    Entry::segments(
        choices
            .into_iter()
            .map(|(label, menu)| Segment {
                icon: None,
                label,
                selected: current == menu,
                message: Message::Menu(Some(menu)),
            })
            .collect(),
    )
    .keep_open()
}

fn mark_mode(open: Option<Menu>, tool: Tool, image: bool) -> Menu {
    if image {
        return Menu::Notation;
    }
    match open {
        Some(mode @ (Menu::Highlight | Menu::Notation)) => mode,
        _ if matches!(tool, Tool::Highlight(_)) => Menu::Highlight,
        _ => Menu::Notation,
    }
}

fn highlight_swatches(current: Rgb) -> Entry<Message> {
    Entry::swatches(
        HIGHLIGHT_COLORS
            .iter()
            .map(|&(tint, ink)| {
                // PDF lines use the deeper member of the highlighter pair.
                swatch(
                    Some(tint),
                    current == tint || current == ink,
                    edit(EditMessage::MarkupColor(tint)),
                )
            })
            .collect(),
        HIGHLIGHT_COLORS.len(),
    )
    .keep_open()
}

fn ink_choice(kind: Notation, viewer: &PdfViewer) -> Entry<Message> {
    let label = match kind {
        Notation::Underline => crate::fl!("markup-style-underline"),
        Notation::Highlight => crate::fl!("markup-style-highlight"),
        Notation::Circle => crate::fl!("markup-notation-circle"),
        Notation::Box => crate::fl!("markup-notation-box"),
        Notation::StrikeThrough => crate::fl!("markup-style-strikethrough"),
        Notation::CrossedOff => crate::fl!("markup-notation-crossed-off"),
        Notation::Bracket => crate::fl!("markup-notation-bracket"),
    };
    let tool = Tool::Notation(kind);
    let ink = viewer.edit.style;
    let color = to_color(ink.color.unwrap_or(ink.text_color));
    Entry::item(label, edit(EditMessage::SetTool(tool)))
        .preview(48., sample(kind, color))
        .checked(viewer.edit.tool == tool)
}

fn marks(viewer: &PdfViewer, image: bool, mode: Menu) -> Vec<Entry<Message>> {
    let mut items = vec![];
    if !image {
        items.push(tabs(
            mode,
            [
                (crate::fl!("markup-tool-notation"), Menu::Notation),
                (crate::fl!("markup-pdf-text"), Menu::Highlight),
            ],
        ));
    }
    if mode == Menu::Highlight {
        items.push(highlight_swatches(viewer.edit.markup_color));
        items.push(Entry::divider());
        for style in [
            TextMarkup::Highlight,
            TextMarkup::Underline,
            TextMarkup::StrikeOut,
        ] {
            let (label, glyph) = markup_label(style);
            let tool = Tool::Highlight(style);
            items.push(
                Entry::item(label, edit(EditMessage::SetTool(tool)))
                    .icon(glyph)
                    .checked(viewer.edit.tool == tool),
            );
        }
    } else {
        items.push(Entry::note(if image {
            crate::fl!("markup-notation-drag")
        } else {
            crate::fl!("markup-notation-help")
        }));
        items.push(
            Entry::swatches(
                SWATCHES
                    .iter()
                    .skip(4)
                    .map(|&(color, _)| {
                        swatch(
                            Some(color),
                            viewer.edit.style.color == Some(color),
                            edit(EditMessage::NotationColor(color)),
                        )
                    })
                    .collect(),
                7,
            )
            .keep_open(),
        );
        items.push(Entry::divider());
        items.extend(
            Notation::ALL
                .into_iter()
                .map(|kind| ink_choice(kind, viewer)),
        );
    }
    items
}

fn shapes(tool: Tool) -> Vec<Entry<Message>> {
    let mut items = vec![
        Entry::item(
            crate::fl!("markup-tool-sketch"),
            edit(EditMessage::SetTool(Tool::Sketch)),
        )
        .icon(Icon::Gesture)
        .checked(tool == Tool::Sketch),
        Entry::divider(),
    ];
    items.extend(Shape::ALL.into_iter().map(|shape| {
        let this = Tool::Shape(shape);
        Entry::item(shape.label(), edit(EditMessage::SetTool(this)))
            .icon(shape_icon(shape))
            .checked(tool == this)
    }));
    items
}

fn colors(current: Option<Rgb>, make: fn(Option<Rgb>) -> StyleChange) -> Entry<Message> {
    let options = std::iter::once(None).chain(SWATCHES.iter().map(|&(color, _)| Some(color)));
    Entry::swatches(
        options
            .map(|color| {
                swatch(
                    color,
                    color == current,
                    edit(EditMessage::Style(make(color))),
                )
            })
            .collect(),
        6,
    )
    .keep_open()
}

fn line_styles(style: Style, fill: bool) -> Vec<Entry<Message>> {
    let mut items = vec![
        Entry::heading(crate::fl!("markup-border-color")),
        colors(style.color, StyleChange::Color),
    ];
    if fill {
        items.push(Entry::heading(crate::fl!("markup-fill-color")));
        items.push(colors(style.fill, StyleChange::Fill));
    }
    items.push(Entry::divider());
    let ink = to_color(style.color.unwrap_or(style.text_color));
    for width in LINE_WIDTHS {
        let line = container(iced::widget::space())
            .width(54)
            .height(width.max(1.0))
            .style(move |_| container::Style {
                background: Some(ink.into()),
                border: iced::border::rounded(8),
                ..Default::default()
            });
        items.push(
            Entry::item(
                crate::fl!("markup-line-width", width = width),
                edit(EditMessage::Style(StyleChange::LineWidth(width))),
            )
            .preview(54., line.into())
            .checked(style.line_width == width)
            .keep_open(),
        );
    }
    items.push(
        Entry::item(
            crate::fl!("markup-dashed"),
            edit(EditMessage::Style(StyleChange::Dashed(!style.dashed))),
        )
        .icon(Icon::LineStyle)
        .checked(style.dashed)
        .keep_open(),
    );
    items
}

fn text_styles(style: Style) -> Vec<Entry<Message>> {
    let change = |style| edit(EditMessage::Style(style));
    let mut items = vec![
        Entry::heading(crate::fl!("markup-menu-size")),
        Entry::segments(
            FONT_SIZES
                .into_iter()
                .map(|size| Segment {
                    icon: None,
                    label: size.to_string(),
                    selected: style.font_size == size,
                    message: change(StyleChange::FontSize(size)),
                })
                .collect(),
        )
        .keep_open(),
        Entry::heading(crate::fl!("markup-menu-color")),
        Entry::swatches(
            SWATCHES
                .iter()
                .map(|&(color, _)| {
                    swatch(
                        Some(color),
                        style.text_color == color,
                        change(StyleChange::TextColor(color)),
                    )
                })
                .collect(),
            6,
        )
        .keep_open(),
        Entry::heading(crate::fl!("markup-menu-alignment")),
        Entry::segments(
            [
                (Align::Left, Icon::FormatAlignLeft),
                (Align::Center, Icon::FormatAlignCenter),
                (Align::Right, Icon::FormatAlignRight),
            ]
            .into_iter()
            .map(|(align, glyph)| Segment {
                icon: Some(glyph),
                label: String::new(),
                selected: style.align == align,
                message: change(StyleChange::Align(align)),
            })
            .collect(),
        )
        .keep_open(),
        Entry::heading(crate::fl!("markup-menu-font")),
    ];
    for (font, label) in [
        (Font::RobotoFlex, "Roboto Flex"),
        (Font::DmSerif, "DM Serif Display"),
        (Font::PatrickHand, "Patrick Hand"),
        (Font::DancingScript, "Dancing Script"),
        (Font::Helvetica, "Helvetica"),
        (Font::Times, "Times"),
        (Font::Courier, "Courier"),
    ] {
        let preview = container(text("Aa 123").font(page_face(font).font).size(17))
            .center_x(76)
            .center_y(32);
        items.push(
            Entry::item(label, change(StyleChange::Font(font)))
                .preview(76., preview.into())
                .checked(style.font == font)
                .keep_open(),
        );
    }
    items
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Inspector {
    /// No selection or a text box. Both type and frame settings are relevant.
    Frame,
    Type,
    Shape,
    Stroke,
    TextMark,
    Note,
}

impl Inspector {
    fn for_target(tool: Tool, kind: Option<&Kind>, open: Option<Menu>) -> Option<Self> {
        let inspector = match kind {
            Some(Kind::Stamp | Kind::Other(_) | Kind::Redact) => return None,
            Some(Kind::Note) => Self::Note,
            Some(Kind::Markup { .. }) => Self::TextMark,
            Some(Kind::Ink(_) | Kind::Line { .. } | Kind::PolyLine(_)) => Self::Stroke,
            Some(Kind::Square | Kind::Circle | Kind::Polygon(_)) => Self::Shape,
            Some(Kind::FreeText) => Self::Type,
            None => match tool {
                Tool::Select | Tool::Area => Self::Frame,
                Tool::Shape(shape) if !shape.is_line() => Self::Shape,
                Tool::Shape(_) | Tool::Sketch | Tool::Draw | Tool::Notation(_) => Self::Stroke,
                Tool::TextBox => Self::Type,
                Tool::Highlight(_) => Self::TextMark,
                Tool::Comment | Tool::Redact => return None,
            },
        };
        Some(match (inspector, open) {
            (Self::Frame, Some(Menu::TextStyle)) => Self::Type,
            (Self::Type, Some(Menu::LineStyle)) => Self::Frame,
            _ => inspector,
        })
    }

    fn menu(self) -> Menu {
        if self == Self::Type {
            Menu::TextStyle
        } else {
            Menu::LineStyle
        }
    }

    fn entries(self, style: Style, text_style: Style, markup_color: Rgb) -> Vec<Entry<Message>> {
        let mut options = vec![];
        if matches!(self, Self::Type | Self::Frame) {
            options.push(tabs(
                self.menu(),
                [
                    (crate::fl!("markup-shape-style"), Menu::LineStyle),
                    (crate::fl!("markup-text-style"), Menu::TextStyle),
                ],
            ));
        }
        match self {
            Self::Type => options.extend(text_styles(text_style)),
            Self::TextMark => options.push(highlight_swatches(markup_color)),
            Self::Note => options.push(colors(style.color, StyleChange::Color)),
            Self::Frame | Self::Shape | Self::Stroke => {
                options.extend(line_styles(style, self != Self::Stroke))
            }
        }
        options
    }
}

impl PdfWindow {
    /// Only one row of controls is active at a time. A delayed tooltip
    /// from an adjacent tool must never cover an open menu.
    fn hint<'a>(
        &self,
        control: ui::button::Button<'a, Message>,
        label: String,
    ) -> Element<'a, Message> {
        if self.menu.is_some() {
            control.into()
        } else {
            component::tip(control, label)
        }
    }

    /// Use the same trigger geometry for both labelled menus. Mark has
    /// priority at compact widths. The label never shifts as the tool changes.
    fn picker<'a>(
        &self,
        menu: Menu,
        glyph: Icon,
        label: String,
        selected: bool,
        room: f32,
        entries: impl FnOnce() -> Vec<Entry<Message>>,
    ) -> (Element<'a, Message>, f32) {
        let open = self.menu == Some(menu);
        let entries = if open { entries() } else { Vec::new() };
        let (control, width) = if let Some(width) = label_width(&label, room) {
            (
                dropdown::menu(label, entries)
                    .leading_icon(glyph)
                    .width(width),
                width,
            )
        } else {
            let icon = dropdown::icon_menu(glyph, entries);
            let icon = if self.menu.is_some() {
                icon
            } else {
                icon.tip(label)
            };
            (icon, TOOL_WIDTH)
        };
        let menu_width = match menu {
            Menu::Signatures => 300.,
            Menu::Notation | Menu::Highlight => 268.,
            _ => 250.,
        };
        (
            control
                .selected(selected)
                .menu_width(menu_width)
                .open(open, move |show| Message::Menu(show.then_some(menu)))
                .into(),
            width,
        )
    }

    pub(super) fn markup_bar_at<'a>(
        &'a self,
        viewer: &'a PdfViewer,
        width: f32,
    ) -> Element<'a, Message> {
        let tool = viewer.edit.tool;
        let toggle = |glyph: Icon, label: String, this: Tool| {
            Command::new(glyph, label, Some(edit(EditMessage::SetTool(this))))
                .selected(tool == this)
                .untold(self.menu.is_some())
        };
        let mut bar = Toolbar::secondary(width);
        let _fixed = ui::dir::fixed();

        let mut selection = vec![toggle(
            Icon::ArrowSelector,
            crate::fl!("markup-tool-select"),
            Tool::Select,
        )];
        if !self.image_mode {
            selection.push(toggle(
                Icon::HighlightAlt,
                crate::fl!("markup-tool-area"),
                Tool::Area,
            ));
        }
        bar.group(selection, Priority::Open);

        let mode = mark_mode(self.menu, tool, self.image_mode);
        let (mark, mark_width) = self.picker(
            mode,
            Icon::InkHighlighter,
            crate::fl!("markup-tool-mark"),
            matches!(tool, Tool::Highlight(_) | Tool::Notation(_)),
            width * 0.21,
            || marks(viewer, self.image_mode, mode),
        );
        let (shape, shape_width) = self.picker(
            Menu::Shapes,
            Icon::Shapes,
            crate::fl!("markup-tool-shapes"),
            matches!(tool, Tool::Shape(_) | Tool::Sketch),
            if mark_width > TOOL_WIDTH {
                width * 0.17
            } else {
                0.
            },
            || shapes(tool),
        );
        let drawing = component::group([
            self.hint(
                ui::icon_button(Icon::Draw)
                    .selected(tool == Tool::Draw)
                    .on_press(edit(EditMessage::SetTool(Tool::Draw))),
                crate::fl!("markup-tool-draw"),
            ),
            mark,
            shape,
        ]);
        bar.push(
            drawing,
            TOOL_WIDTH + mark_width + shape_width + 2. * GROUP_GAP,
            Priority::Edit,
        );
        bar.divided();
        let mut text = vec![toggle(
            Icon::TextFields,
            crate::fl!("markup-tool-text-box"),
            Tool::TextBox,
        )];
        // PDFs offer Comment directly in the main toolbar. The image
        // editor only has this strip.
        if self.image_mode {
            text.push(toggle(
                Icon::ChatBubble,
                crate::fl!("markup-tool-note"),
                Tool::Comment,
            ));
        }
        bar.group(text, Priority::Page);

        bar.push(
            self.picker(
                Menu::Signatures,
                Icon::Signature,
                crate::fl!("markup-tool-sign"),
                false,
                0.,
                || self.signature_menu(),
            )
            .0,
            TOOL_WIDTH,
            Priority::Options,
        );
        if !self.image_mode {
            bar.tool(
                toggle(
                    Icon::RemoveSelection,
                    crate::fl!("markup-tool-redact"),
                    Tool::Redact,
                ),
                Priority::Options,
            );
        }
        if !self.image_mode && self.redaction_count() > 0 {
            let apply = crate::fl!("markup-apply");
            let width = ui::font::measure(&apply, Type::LabelLarge).ceil() + 32.;
            bar.push(
                self.hint(
                    ui::button(ButtonKind::Plain, apply)
                        .width(width)
                        .on_press(Message::ConfirmRedactions(true)),
                    crate::fl!("markup-apply-redactions"),
                ),
                width,
                Priority::Export,
            );
        }

        if !self.image_mode && self.mark_count() > 0 {
            let label = crate::fl!("markup-copy-marks");
            let hint = if viewer.edit.comments.pages.is_empty() {
                label.clone()
            } else {
                crate::fl!("markup-copy-combined")
            };
            let named = ui::font::measure(&label, Type::LabelLarge).ceil() + 32.;
            // With its name while there is room, as what marks are for.
            if width >= 760. + named {
                bar.push(
                    self.hint(
                        ui::button(ButtonKind::Plain, label)
                            .width(named)
                            .on_press(Message::CopyMarks),
                        hint,
                    ),
                    named,
                    Priority::Page,
                );
            } else {
                bar.tool(
                    Command::new(Icon::ContentCopy, hint, Some(Message::CopyMarks))
                        .untold(self.menu.is_some()),
                    Priority::Page,
                );
            }
        }

        bar.actions();
        let selected = viewer
            .selected_annotation()
            .map(|(_, annotation)| annotation);
        if let Some(inspector) = Inspector::for_target(tool, selected.map(|a| &a.kind), self.menu) {
            let (glyph, title) = match inspector {
                Inspector::Type => (Icon::TextFormat, crate::fl!("markup-text-style")),
                Inspector::TextMark | Inspector::Note => {
                    (Icon::BorderColor, crate::fl!("markup-menu-color"))
                }
                _ => (Icon::Tune, crate::fl!("markup-shape-style")),
            };
            bar.push(
                self.picker(inspector.menu(), glyph, title, false, 0., || {
                    let style = selected.map_or(viewer.edit.style, |a| a.style);
                    let text_style = selected
                        .filter(|a| a.kind == Kind::FreeText)
                        .map_or(viewer.edit.text_style, |a| a.style);
                    let highlight = selected
                        .and_then(|a| a.style.color)
                        .unwrap_or(viewer.edit.markup_color);
                    inspector.entries(style, text_style, highlight)
                })
                .0,
                TOOL_WIDTH,
                Priority::Adjust,
            );
        }
        let command = |glyph: Icon, label: String, does: Option<EditMessage>| {
            Command::new(glyph, label, does.map(edit)).untold(self.menu.is_some())
        };
        if selected.is_some() {
            bar.tool(
                command(
                    Icon::Delete,
                    crate::fl!("markup-delete"),
                    Some(EditMessage::Delete),
                ),
                Priority::Adjust,
            );
        }
        let history = &viewer.edit.history;
        bar.group(
            [
                command(
                    Icon::Undo,
                    crate::fl!("markup-undo"),
                    viewer.edit.can_undo().then_some(EditMessage::Undo),
                ),
                command(
                    Icon::Redo,
                    crate::fl!("markup-redo"),
                    history.can_redo().then_some(EditMessage::Redo),
                ),
            ],
            Priority::History,
        );
        let open = self.overflow == Some(Bar::Markup);
        bar.finish(
            open,
            Message::Overflow((!open).then_some(Bar::Markup)),
            Message::Overflow(None),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_run_controls_move_below_the_top_edge_and_stay_inside_the_view() {
        let viewport = (420., 260.);
        let (x, y) = super::super::run_bar_position((392., 12.), 28., viewport);
        assert!(x + 3. * TOOL_WIDTH + 2. * GROUP_GAP <= viewport.0);
        assert!(y > 40.);
        let (x, y) = super::super::run_bar_position((8., 190.), 24., viewport);
        assert_eq!(x, 8.);
        assert!(y + TOOL_WIDTH < 190.);
    }

    #[test]
    fn ink_is_default_and_images_do_not_offer_pdf_text_actions() {
        assert_eq!(mark_mode(None, Tool::Select, false), Menu::Notation);
        let text = Tool::Highlight(TextMarkup::Underline);
        assert_eq!(mark_mode(None, text, false), Menu::Highlight);
        assert_eq!(mark_mode(Some(Menu::Notation), text, false), Menu::Notation);
        assert_eq!(mark_mode(Some(Menu::Highlight), text, true), Menu::Notation);
    }

    #[test]
    fn highlighter_and_pdf_underline_share_one_active_swatch() {
        for (index, &(tint, ink)) in HIGHLIGHT_COLORS.iter().enumerate() {
            for color in [tint, ink] {
                let Entry::Swatches { swatches, .. } = highlight_swatches(color) else {
                    panic!("Expected the PDF text palette");
                };
                assert!(swatches[index].selected);
                assert_eq!(swatches.iter().filter(|s| s.selected).count(), 1);
            }
        }
    }

    #[test]
    fn contextual_inspector_tracks_selection_and_text_frame_tabs() {
        fn mode(kind: &Kind, open: Option<Menu>) -> Option<Inspector> {
            Inspector::for_target(Tool::Select, Some(kind), open)
        }
        assert_eq!(mode(&Kind::FreeText, None), Some(Inspector::Type));
        assert_eq!(
            mode(&Kind::FreeText, Some(Menu::LineStyle)),
            Some(Inspector::Frame)
        );
        assert_eq!(mode(&Kind::Note, None), Some(Inspector::Note));
        assert_eq!(mode(&Kind::Ink(vec![]), None), Some(Inspector::Stroke));
        assert_eq!(mode(&Kind::Stamp, None), None);
        assert_eq!(mode(&Kind::Square, None), Some(Inspector::Shape));
    }
}
