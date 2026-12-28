//! The markup toolbar and its menus, text and form editors over the page,
//! the notes sidebar, and the signature library and its dialog.

use std::sync::Arc;

use crate::ui::dir::{column, row};
use crate::{column, row};
use apochromatic_pdf::annotation::{FieldKind, Font, Kind, Rgb, TextMarkup};
use apochromatic_pdf::engine::Bitmap;
use apochromatic_pdf::rich::RunChange;
use apochromatic_store::signatures::{Signature, SignatureStore};
use iced::widget::image::Handle as ImageHandle;
use iced::widget::{container, image, pin, space, stack, text, text_editor, text_input};
use iced::{Center, Color, Element, Fill, Length, Task, Theme};

use super::{Message, PdfWindow, Sidebar, State};
use crate::dialog;
use crate::i18n::Describe;
use crate::image::editor::spawn;
use crate::pdf::layout;
use crate::pdf::marks;
use crate::pdf::markup::{Shape, Tool};
use crate::pdf::notation::Notation;
use crate::pdf::signature;
use crate::pdf::signature_pad::signature_pad;
use crate::pdf::viewer::PdfMessage;
use crate::pdf::viewer::PdfViewer;
use crate::pdf::viewer::editing::{EditMessage, SWATCHES};
use crate::ui::button::{self, Kind as ButtonKind};
use crate::ui::component;
use crate::ui::dropdown::{self, Entry, Swatch};
use crate::ui::{self, Icon, Scheme, Type, shape, style};

mod notes;
mod toolbar;
use notes::{note_card, note_entry};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Pages,
    Export,
    Shapes,
    Notation,
    Highlight,
    Signatures,
    LineStyle,
    TextStyle,
}

/// Whether every page's annotations are being listed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum NotesLoading {
    #[default]
    No,
    Yes,
    /// They are, and changed since.
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureTab {
    Draw,
    Type,
    Image,
}

#[derive(Debug, Clone)]
pub struct LoadedSignature {
    pub signature: Signature,
    pub bitmap: Arc<Bitmap>,
    pub handle: ImageHandle,
}

pub struct SignatureDialog {
    tab: SignatureTab,
    strokes: Vec<Vec<(f32, f32)>>,
    typed: String,
    /// An imported image, already turned into a transparent PNG.
    image: Option<(Vec<u8>, ImageHandle)>,
    description: String,
    error: Option<String>,
    saving: bool,
    /// Pen width in pad pixels, for drawn signatures.
    pen_width: f32,
    /// Ink for drawn and typed signatures.
    ink: [u8; 3],
    /// Labels the dialog lends to widgets that borrow their text.
    text: DialogText,
}

/// The dialog's text that widgets borrow rather than own, looked up when
/// the dialog opens.
struct DialogText {
    draw: String,
    type_: String,
    image: String,
    your_name: String,
    description: String,
}

impl DialogText {
    fn new() -> Self {
        Self {
            draw: crate::fl!("signature-tab-draw"),
            type_: crate::fl!("signature-tab-type"),
            image: crate::fl!("signature-tab-image"),
            your_name: crate::fl!("signature-your-name"),
            description: crate::fl!("signature-description"),
        }
    }
}

pub(super) const MARKUP_BAR_HEIGHT: f32 = component::SECONDARY_HEIGHT;

const PAD: iced::Size = iced::Size::new(460.0, 170.0);

fn to_color(rgb: Rgb) -> Color {
    Color::from_rgb(rgb.red, rgb.green, rgb.blue)
}

fn shape_icon(shape: Shape) -> Icon {
    match shape {
        Shape::Rectangle => Icon::Rectangle,
        Shape::RoundedRectangle => Icon::RoundedCorner,
        Shape::Oval => Icon::Circle,
        Shape::Line => Icon::HorizontalRule,
        Shape::Arrow => Icon::ArrowRightAlt,
        Shape::Star => Icon::Star,
        Shape::Polygon => Icon::Hexagon,
        Shape::SpeechBubble => Icon::ChatBubble,
        Shape::Loupe => Icon::Loupe,
        Shape::Mask => Icon::Vignette,
    }
}

fn markup_label(style: TextMarkup) -> (String, Icon) {
    let label = match style {
        TextMarkup::Highlight => crate::fl!("markup-style-highlight"),
        TextMarkup::Underline => crate::fl!("markup-style-underline"),
        TextMarkup::StrikeOut => crate::fl!("markup-style-strikethrough"),
        TextMarkup::Squiggly => crate::fl!("markup-style-squiggly"),
    };
    (label, markup_icon(style))
}

fn markup_icon(style: TextMarkup) -> Icon {
    match style {
        TextMarkup::Highlight => Icon::InkHighlighter,
        TextMarkup::Underline | TextMarkup::Squiggly => Icon::FormatUnderlined,
        TextMarkup::StrikeOut => Icon::FormatStrikethrough,
    }
}

/// The menu renders the very same page-space paths that will be stored in
/// the PDF. No raster thumbnails, document edits or animation timer needed.
struct NotationSample(Notation, Color);

impl iced::widget::canvas::Program<std::convert::Infallible> for NotationSample {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &iced::Renderer,
        _: &Theme,
        bounds: iced::Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::widget::canvas::{Frame, LineCap, Path, Stroke};
        let mut frame = Frame::new(renderer, bounds.size());
        let highlight = self.0 == Notation::Highlight;
        let pen = Stroke::default()
            .with_width(if highlight { 12.0 } else { 1.4 })
            .with_line_cap(LineCap::Round)
            .with_color(if highlight {
                ui::faded(self.1, 0.32)
            } else {
                self.1
            });
        let rect = apochromatic_pdf::geometry::Rect::new(9., 9., 39., 23.);
        for line in self.0.strokes(rect, 42) {
            let path = Path::new(|builder| {
                let mut points = line.iter().map(|p| iced::Point::new(p.x, p.y));
                if let Some(start) = points.next() {
                    builder.move_to(start);
                    for point in points {
                        builder.line_to(point);
                    }
                }
            });
            frame.stroke(&path, pen);
        }
        vec![frame.into_geometry()]
    }
}

fn sample(kind: Notation, color: Color) -> Element<'static, std::convert::Infallible> {
    stack![
        container(text("Aa").font(ui::font::TEXT).size(15))
            .center_x(48)
            .center_y(32),
        iced::widget::canvas(NotationSample(kind, color))
            .width(48)
            .height(32),
    ]
    .into()
}

/// A menu's color swatch; `None` stands for no color.
fn swatch(color: Option<Rgb>, selected: bool, message: Message) -> Swatch<Message> {
    Swatch {
        color: color.map(to_color),
        selected,
        message,
    }
}

/// Room between the editor's frame and its text, in pixels: more than the
/// frame is wide, so the frame stays clear of the text.
const EDITOR_PAD: f32 = 3.0;

/// The spacing of a text box's lines, in sizes, as MuPDF lays them out.
const LINE_HEIGHT: f32 = 1.2;

/// Where MuPDF puts a plain text box's first baseline, in sizes below the
/// top of its text.
const MUPDF_PLAIN_BASELINE: f32 = 0.8;

/// The ascent of MuPDF's own Helvetica, URW's Nimbus Sans, in sizes: the
/// first baseline of the rich text it lays out as HTML.
const MUPDF_SANS_ASCENT: f32 = 0.729;

/// The system font a text box is typed in, matching the one the page is
/// drawn in, and its ascent in sizes: the editor puts its first baseline
/// that far below the top, with the rest of the line below it.
struct Face {
    font: iced::Font,
    ascent: f32,
}

/// The page fonts' look-alikes each system has: URW's, as MuPDF draws
/// with, on Linux; Arial and its kin on Windows; the originals on macOS.
fn page_face(font: Font) -> Face {
    // Embedded faces use the same files as the page renderer. System
    // substitutes are only needed for the three legacy PDF families.
    if let Some(font) = crate::pdf::markup::bundled_font(font) {
        return Face {
            font,
            ascent: MUPDF_PLAIN_BASELINE,
        };
    }
    let (name, ascent) = if cfg!(windows) {
        // Measured on Windows 11 against MuPDF's drawing: the editor's
        // first baseline falls 0.145 sizes above the fonts' ascents there.
        match font {
            Font::Helvetica => ("Arial", 0.76),
            Font::Times => ("Times New Roman", 0.746),
            Font::Courier => ("Courier New", 0.688),
            _ => unreachable!("embedded font handled above"),
        }
    } else if cfg!(target_os = "macos") {
        // Measured on macOS 26 against MuPDF's drawing: the editor's first
        // baseline falls 0.11 sizes above the fonts' ascents there.
        match font {
            Font::Helvetica => ("Helvetica", 0.66),
            Font::Times => ("Times", 0.64),
            Font::Courier => ("Courier", 0.644),
            _ => unreachable!("embedded font handled above"),
        }
    } else {
        match font {
            Font::Helvetica => ("Nimbus Sans", 0.729),
            Font::Times => ("Nimbus Roman", 0.683),
            Font::Courier => ("Nimbus Mono PS", 0.603),
            _ => unreachable!("embedded font handled above"),
        }
    };
    Face {
        font: iced::Font::with_name(name),
        ascent,
    }
}

/// Around the buttons of the bar over a text being edited.
const RUN_BAR_PADDING: f32 = 4.;

/// Keep the editor on the exact PDF baseline, even if the formatting
/// controls need to move below the text or away from the right edge.
fn run_bar_position(origin: (f32, f32), field_height: f32, viewport: (f32, f32)) -> (f32, f32) {
    use component::{GROUP_GAP, TOOL_WIDTH};
    let bar_width = 3. * TOOL_WIDTH + 2. * GROUP_GAP + 2. * RUN_BAR_PADDING;
    let bar_height = TOOL_WIDTH + 2. * RUN_BAR_PADDING;
    let gap = 6.;
    let top = origin.1 - bar_height - gap;
    let y = if top >= 0. {
        top
    } else {
        origin.1 + field_height + gap
    };
    (
        origin.0.clamp(0., (viewport.0 - bar_width).max(0.)),
        y.clamp(0., (viewport.1 - bar_height).max(0.)),
    )
}

fn text_run_bar<'a>() -> Element<'a, Message> {
    let change = |change| edit(EditMessage::TextRun(change));
    let tool = |glyph, label, message| {
        component::tip_above(ui::icon_button(glyph).on_press(message), label)
    };
    let colors = SWATCHES
        .iter()
        .map(|&(color, _)| swatch(Some(color), false, change(RunChange::Color(Some(color)))))
        .collect();
    let palette = dropdown::icon_menu(
        Icon::FormatColorText,
        vec![
            Entry::swatches(colors, 6),
            Entry::item(
                crate::fl!("markup-text-box-color"),
                change(RunChange::Color(None)),
            )
            .icon(Icon::Close),
        ],
    )
    .tip(crate::fl!("markup-menu-color"));
    // This bar lies over the document and needs a surface of its own.
    container(component::group([
        tool(
            Icon::FormatBold,
            crate::fl!("markup-text-bold"),
            change(RunChange::Bold),
        ),
        tool(
            Icon::FormatItalic,
            crate::fl!("markup-text-italic"),
            change(RunChange::Italic),
        ),
        palette.into(),
    ]))
    .padding(RUN_BAR_PADDING)
    .style(style::menu)
    .into()
}

fn edit(message: EditMessage) -> Message {
    Message::Edit(message)
}

impl PdfWindow {
    pub(super) fn markup_update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleMarkupBar => {
                self.markup_bar = !self.markup_bar;
                self.menu = None;
                if self.markup_bar {
                    let signatures = if self.signatures.is_empty() {
                        load_signatures()
                    } else {
                        Task::none()
                    };
                    // The bar offers to apply redaction marks.
                    return Task::batch([signatures, self.load_notes()]);
                }
                if !self.markup_bar {
                    return self
                        .viewer_update(PdfMessage::Editing(EditMessage::SetTool(Tool::Select)));
                }
                Task::none()
            }
            Message::Menu(menu) => {
                // Dropdown anchors already send the requested open state.
                // Mode tabs inside one popover may reselect the active tab.
                self.menu = menu;
                if self.menu == Some(Menu::Signatures) {
                    return load_signatures();
                }
                Task::none()
            }
            Message::Edit(message) => {
                // Choosing from a menu closes it, except for styles, which
                // stay open to try a few.
                if matches!(
                    message,
                    EditMessage::SetTool(_) | EditMessage::Delete | EditMessage::PlaceStamp { .. }
                ) {
                    self.menu = None;
                    self.overflow = None;
                }
                if let EditMessage::OpenLocal(page, ref id) = message {
                    let State::Ready(viewer) = &self.state else {
                        return Task::none();
                    };
                    let point = viewer
                        .edit
                        .comments
                        .pages
                        .get(&page)
                        .and_then(|entries| entries.iter().find(|e| e.id == *id))
                        .map(|entry| {
                            apochromatic_pdf::geometry::Point::new(
                                0.,
                                (entry.rect.y0 - 72.).max(0.),
                            )
                        });
                    let jump = self.viewer_update(PdfMessage::GoTo { page, point });
                    return Task::batch([jump, self.viewer_update(PdfMessage::Editing(message))]);
                }
                self.viewer_update(PdfMessage::Editing(message))
            }
            Message::NotesLoaded(notes) => {
                self.notes = notes;
                if std::mem::take(&mut self.notes_loading) == NotesLoading::Stale {
                    return self.load_notes();
                }
                Task::none()
            }
            Message::ShowAnnotation(page, id) => {
                let commit = self.viewer_update(PdfMessage::Editing(EditMessage::CommitText));
                let State::Ready(viewer) = &mut self.state else {
                    return commit;
                };
                if viewer.edit.text.is_some() {
                    return commit;
                }
                let point = viewer.annotation(page, &id).map(|annotation| {
                    apochromatic_pdf::geometry::Point::new(
                        0.0,
                        (annotation.rect.y0 - 72.0).max(0.0),
                    )
                });
                viewer.edit.selected = Some((page, id));
                Task::batch([commit, self.viewer_update(PdfMessage::GoTo { page, point })])
            }
            Message::SignaturesLoaded(signatures) => {
                self.signatures = signatures;
                Task::none()
            }
            Message::PlaceSignature(index) => {
                let Some(loaded) = self.signatures.get(index) else {
                    return Task::none();
                };
                let image = Arc::clone(&loaded.bitmap);
                self.menu = None;
                self.viewer_update(PdfMessage::Editing(EditMessage::PlaceStamp {
                    image,
                    // Saved in the file, so it stays in English.
                    subject: "Signature".into(),
                }))
            }
            Message::RemoveSignature(index) => {
                let Some(loaded) = self.signatures.get(index).cloned() else {
                    return Task::none();
                };
                Task::perform(
                    spawn(move || {
                        let store = SignatureStore::default_location()
                            .ok_or_else(|| crate::fl!("signature-no-data-folder"))?;
                        store
                            .remove(&loaded.signature)
                            .map_err(|error| error.to_string())
                    }),
                    |result| {
                        Message::SignatureSaved(
                            result
                                .unwrap_or_else(|_| Err(crate::fl!("signature-removing-stopped"))),
                        )
                    },
                )
            }
            Message::NewSignature => {
                self.menu = None;
                self.signature_dialog = Some(SignatureDialog {
                    tab: SignatureTab::Draw,
                    strokes: Vec::new(),
                    typed: String::new(),
                    image: None,
                    description: String::new(),
                    error: None,
                    saving: false,
                    pen_width: signature::PEN_WIDTH,
                    ink: signature::INK,
                    text: DialogText::new(),
                });
                Task::none()
            }
            Message::SignatureTab(tab) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.tab = tab;
                    dialog.error = None;
                }
                Task::none()
            }
            Message::SignatureStroke(stroke) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.strokes.push(stroke);
                }
                Task::none()
            }
            Message::ClearSignature => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    match dialog.tab {
                        SignatureTab::Draw => dialog.strokes.clear(),
                        SignatureTab::Type => dialog.typed.clear(),
                        SignatureTab::Image => dialog.image = None,
                    }
                }
                Task::none()
            }
            Message::SignatureText(text) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.typed = text;
                }
                Task::none()
            }
            Message::SignaturePenWidth(width) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.pen_width = width;
                }
                Task::none()
            }
            Message::SignatureInk(ink) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.ink = ink;
                }
                Task::none()
            }
            Message::SignatureDescription(text) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    dialog.description = text;
                }
                Task::none()
            }
            Message::ChooseSignatureImage => {
                Task::perform(dialog::open_files(), Message::SignatureImageChosen)
            }
            Message::SignatureImageChosen(result) => match result {
                Ok(paths) => {
                    let Some(path) = paths.into_iter().next() else {
                        return Task::none();
                    };
                    Task::perform(
                        spawn(move || {
                            let format = match crate::filetype::detect_path(&path) {
                                Ok(Some(crate::filetype::FileKind::Image(format))) => format,
                                _ => return Err(crate::fl!("signature-not-an-image")),
                            };
                            let decoded = apochromatic_image::decode::decode_file(&path, format)
                                .map_err(|error| error.describe())?;
                            let frame = decoded
                                .frames
                                .into_iter()
                                .next()
                                .ok_or_else(|| crate::fl!("signature-no-frames"))?;
                            let bitmap = Bitmap {
                                width: frame.width,
                                height: frame.height,
                                pixels: frame.pixels.to_vec(),
                            };
                            signature::from_image(&bitmap)
                                .ok_or_else(|| crate::fl!("signature-not-found"))
                        }),
                        |result| {
                            Message::SignatureImageMade(
                                result.unwrap_or_else(|_| {
                                    Err(crate::fl!("signature-reading-stopped"))
                                }),
                            )
                        },
                    )
                }
                Err(error) => {
                    if let Some(dialog) = self.signature_dialog.as_mut() {
                        dialog.error = Some(error);
                    }
                    Task::none()
                }
            },
            Message::SignatureImageMade(result) => {
                if let Some(dialog) = self.signature_dialog.as_mut() {
                    match result {
                        Ok(png) => {
                            let handle = ImageHandle::from_bytes(png.clone());
                            dialog.image = Some((png, handle));
                            dialog.error = None;
                        }
                        Err(error) => dialog.error = Some(error),
                    }
                }
                Task::none()
            }
            Message::SaveSignature => {
                let Some(dialog) = self.signature_dialog.as_mut() else {
                    return Task::none();
                };
                let png = match dialog.tab {
                    SignatureTab::Draw => {
                        signature::from_strokes(&dialog.strokes, dialog.pen_width, dialog.ink)
                    }
                    SignatureTab::Type => signature::from_text(&dialog.typed, dialog.ink),
                    SignatureTab::Image => dialog.image.as_ref().map(|(png, _)| png.clone()),
                };
                let Some(png) = png else {
                    dialog.error = Some(crate::fl!("signature-sign-first"));
                    return Task::none();
                };
                let description = match dialog.description.trim() {
                    "" if dialog.tab == SignatureTab::Type => dialog.typed.trim().to_owned(),
                    "" => {
                        let number = self.signatures.len() + 1;
                        crate::fl!("signature-default-name", number = number)
                    }
                    description => description.to_owned(),
                };
                dialog.saving = true;
                Task::perform(
                    spawn(move || {
                        let store = SignatureStore::default_location()
                            .ok_or_else(|| crate::fl!("signature-no-data-folder"))?;
                        store
                            .add(&description, &png)
                            .map(|_| ())
                            .map_err(|error| error.to_string())
                    }),
                    |result| {
                        Message::SignatureSaved(
                            result.unwrap_or_else(|_| Err(crate::fl!("signature-saving-stopped"))),
                        )
                    },
                )
            }
            Message::SignatureSaved(result) => {
                match result {
                    Ok(()) => {
                        let placing = self.signature_dialog.take().is_some();
                        let reload = load_signatures();
                        if placing {
                            // Show the library with the new signature to place.
                            self.markup_bar = true;
                            self.menu = Some(Menu::Signatures);
                        }
                        return reload;
                    }
                    Err(error) => match self.signature_dialog.as_mut() {
                        Some(dialog) => {
                            dialog.saving = false;
                            dialog.error = Some(error);
                        }
                        None => {
                            self.notice = Some(crate::fl!("signature-change-failed", error = error))
                        }
                    },
                }
                Task::none()
            }
            Message::CancelSignature => {
                self.signature_dialog = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Reloads the notes sidebar when it shows.
    pub(super) fn load_notes(&mut self) -> Task<Message> {
        let State::Ready(viewer) = &self.state else {
            return Task::none();
        };
        // Listing every page's annotations can be slow, so only while
        // something shows them: the notes sidebar, or the markup bar with
        // its count of redaction marks.
        if self.sidebar != Some(Sidebar::Notes) && !self.markup_bar {
            return Task::none();
        }
        // Nor more than once at a time. Marking a long document makes
        // thousands of changes, and saving would wait for as many lists.
        if self.notes_loading != NotesLoading::No {
            self.notes_loading = NotesLoading::Stale;
            return Task::none();
        }
        self.notes_loading = NotesLoading::Yes;
        let receiver = viewer.handle.all_annotations();
        Task::perform(receiver, |result| {
            Message::NotesLoaded(result.ok().and_then(Result::ok).unwrap_or_default())
        })
    }

    /// How many marks there are to copy, from the notes list.
    fn mark_count(&self) -> usize {
        let local = match &self.state {
            State::Ready(viewer) => viewer.edit.comments.pages.values().map(Vec::len).sum(),
            _ => 0,
        };
        local
            + (self.notes.iter())
                .flat_map(|(_, annotations)| annotations)
                .filter(|annotation| marks::is_mark(annotation))
                .count()
    }

    /// Puts every mark into one message on the clipboard, with the note
    /// being typed.
    pub(super) fn copy_marks(&mut self) -> Task<Message> {
        if let State::Ready(viewer) = &self.state
            && viewer.edit.awaiting_changes()
        {
            // Those still on their way would be left out.
            self.notice = Some(if viewer.is_marking() {
                crate::fl!("pages-redact-marking")
            } else {
                crate::fl!("markup-copy-pending")
            });
            return Task::none();
        }
        // Sent to the document first, so what is read back has it.
        let commit = self.viewer_update(PdfMessage::Editing(EditMessage::CommitText));
        let State::Ready(viewer) = &self.state else {
            return commit;
        };
        if viewer.edit.text.is_some() {
            return commit;
        }
        if viewer.edit.awaiting_changes() {
            return commit.chain(Task::done(Message::CopyAfterEdit));
        }
        let revision = (self.save_generation, viewer.edit.comments.revision);
        let file = self.path.file_name().unwrap_or_default();
        let gathered = viewer.gather_marks(file.to_string_lossy().into_owned());
        Task::batch([
            commit,
            Task::perform(gathered, move |result| {
                Message::MarksCopied(revision, result)
            }),
        ])
    }

    pub(super) fn markup_toolbar<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        component::secondary_toolbar(
            iced::widget::responsive(move |size| self.markup_bar_at(viewer, size.width)),
            MARKUP_BAR_HEIGHT,
        )
    }

    fn signature_menu(&self) -> Vec<Entry<Message>> {
        let mut entries = Vec::new();
        if self.signatures.is_empty() {
            entries.push(Entry::note(crate::fl!("signature-menu-empty")));
        }
        for (index, loaded) in self.signatures.iter().enumerate() {
            entries.push(
                Entry::picture(
                    loaded.handle.clone(),
                    &loaded.signature.description,
                    Message::PlaceSignature(index),
                )
                .action(
                    Icon::Delete,
                    crate::fl!("signature-delete"),
                    Message::RemoveSignature(index),
                ),
            );
        }
        entries.push(Entry::divider());
        entries.push(
            Entry::item(crate::fl!("signature-create"), Message::NewSignature).icon(Icon::Add),
        );
        entries
    }

    /// Editors floating over the page: a text box or note being typed, a
    /// form field being filled in, or a drop-down's choices.
    pub(super) fn page_editors<'a>(
        &'a self,
        viewer: &'a PdfViewer,
    ) -> Option<Element<'a, Message>> {
        let scale = layout::points_to_pixels(viewer.layout.zoom);
        let to_view = |page: usize, point: apochromatic_pdf::geometry::Point| {
            let (x, y) = viewer.layout.to_document(page, point)?;
            Some((x - viewer.view.x, y - viewer.view.y))
        };
        let placed = |element: Element<'a, Message>, (x, y): (f32, f32)| -> Element<'a, Message> {
            pin(element)
                .x(x.max(0.0))
                .y(y.max(0.0))
                .width(Fill)
                .height(Fill)
                .into()
        };
        if let Some(edit) = &viewer.edit.text {
            let annotation = &edit.annotation;
            let editor = text_editor(&edit.content)
                .id(self.text_editor_id.clone())
                .on_action(|action| Message::Edit(EditMessage::TextAction(action)));
            if annotation.kind != Kind::FreeText {
                let card =
                    notes::mark_position(&viewer.layout, viewer.view, edit.page, edit.keep_clear);
                return Some(placed(
                    note_card(editor, viewer, edit, card.offscreen),
                    card.at,
                ));
            }
            let origin = to_view(
                edit.page,
                apochromatic_pdf::geometry::Point::new(annotation.rect.x0, annotation.rect.y0),
            )?;
            {
                let face = page_face(annotation.style.font);
                let font = face.font;
                let text_color = to_color(annotation.style.text_color);
                let lines = crate::pdf::rich_editor::Lines::new(&edit.runs, font);
                let editor = editor
                    .key_binding(|press| {
                        // Ctrl+B and Ctrl+I style the selection, as in a
                        // word processor; other keys do what they always do.
                        let change = match press.key.as_ref() {
                            iced::keyboard::Key::Character("b") if press.modifiers.command() => {
                                Some(RunChange::Bold)
                            }
                            iced::keyboard::Key::Character("i") if press.modifiers.command() => {
                                Some(RunChange::Italic)
                            }
                            _ => None,
                        };
                        match change {
                            Some(change) => Some(iced::widget::text_editor::Binding::Custom(
                                Message::Edit(EditMessage::TextRun(change)),
                            )),
                            None => iced::widget::text_editor::Binding::from_key_press(press),
                        }
                    })
                    .highlight_with::<crate::pdf::rich_editor::RunHighlighter>(
                        lines,
                        crate::pdf::rich_editor::format,
                    );
                // The editor's text sits where the page draws it: inside
                // twice the border, as MuPDF insets it, with its lines 1.2
                // sizes apart and its first baseline where MuPDF's falls.
                let size = annotation.style.font_size * scale;
                let border = if annotation.style.color.is_some() {
                    annotation.style.line_width
                } else {
                    0.0
                };
                let inset = 2.0 * border * scale;
                // Rich text is laid out as HTML, which places its first
                // line as the editor does, by the font's ascent; plain
                // text at a fixed 0.8 sizes. (Measured: the box and its
                // editor then fall within a pixel of each other.)
                let page_baseline = if apochromatic_pdf::rich::is_styled(&edit.runs) {
                    MUPDF_SANS_ASCENT
                } else {
                    MUPDF_PLAIN_BASELINE
                };
                let drop = (page_baseline - face.ascent) * size;
                let field = container(
                    editor
                        .font(font)
                        .size(size)
                        .line_height(iced::widget::text::LineHeight::Relative(LINE_HEIGHT))
                        .padding(EDITOR_PAD)
                        .height(Length::Shrink)
                        .style(move |theme: &Theme, _status| {
                            let scheme = Scheme::of(theme);
                            iced::widget::text_editor::Style {
                                background: Color::WHITE.into(),
                                border: iced::Border {
                                    color: scheme.primary,
                                    width: 2.0,
                                    radius: 2.0.into(),
                                },
                                placeholder: scheme.outline,
                                value: text_color,
                                selection: crate::ui::faded(scheme.primary, 0.3),
                            }
                        }),
                )
                .width((annotation.rect.width() * scale - 2.0 * inset).max(0.0) + 2.0 * EDITOR_PAD);
                let at = (
                    origin.0 + inset - EDITOR_PAD,
                    origin.1 + inset - EDITOR_PAD + drop,
                );
                let bar = run_bar_position(
                    at,
                    annotation.rect.height() * scale,
                    (viewer.view.width, viewer.view.height),
                );
                return Some(stack![placed(field.into(), at), placed(text_run_bar(), bar)].into());
            }
        }
        if let Some(edit) = &viewer.edit.field {
            let field = &edit.field;
            let origin = to_view(
                edit.page,
                apochromatic_pdf::geometry::Point::new(field.rect.x0, field.rect.y0),
            )?;
            let size = if field.font_size > 0.0 {
                field.font_size
            } else {
                (field.rect.height() * 0.65).clamp(8.0, 14.0)
            };
            let secure = matches!(field.kind, FieldKind::Text { password: true, .. });
            let input = text_input("", &edit.value)
                .id(self.field_input_id.clone())
                .on_input(|value| Message::Edit(EditMessage::FieldInput(value)))
                .on_submit(Message::Edit(EditMessage::CommitField))
                .secure(secure)
                .size(size * scale)
                .padding([0.0, 2.0 * scale])
                .width(field.rect.width() * scale)
                .style(|theme: &Theme, _| {
                    let scheme = Scheme::of(theme);
                    iced::widget::text_input::Style {
                        background: Color::WHITE.into(),
                        border: iced::Border {
                            color: scheme.primary,
                            width: 2.0,
                            radius: 2.0.into(),
                        },
                        icon: scheme.on_surface_variant,
                        placeholder: scheme.outline,
                        value: Color::BLACK,
                        selection: crate::ui::faded(scheme.primary, 0.3),
                    }
                });
            let input = container(input)
                .height(field.rect.height() * scale)
                .align_y(Center);
            return Some(placed(input.into(), origin));
        }
        if let Some((page, field)) = &viewer.edit.choice {
            let FieldKind::Choice { options, .. } = &field.kind else {
                return None;
            };
            let origin = to_view(
                *page,
                apochromatic_pdf::geometry::Point::new(field.rect.x0, field.rect.y1),
            )?;
            let menu = dropdown::surface(
                options
                    .iter()
                    .map(|option| {
                        Entry::item(
                            option.as_str(),
                            Message::Edit(EditMessage::Choose(option.clone())),
                        )
                        .checked(field.value == *option)
                    })
                    .collect(),
                (field.rect.width() * scale).max(160.0),
            );
            return Some(placed(menu, (origin.0, origin.1 + 2.0)));
        }
        None
    }

    pub(super) fn notes_view<'a>(&'a self, viewer: &'a PdfViewer) -> Element<'a, Message> {
        let mut pages: Vec<_> = self
            .notes
            .iter()
            .map(|(page, annotations)| (*page, annotations, false))
            .chain(
                viewer
                    .edit
                    .comments
                    .pages
                    .iter()
                    .map(|(&page, annotations)| (page, annotations, true)),
            )
            .collect();
        pages.sort_by_key(|(page, _, _)| *page);
        let entries: Vec<Element<'a, Message>> = pages
            .into_iter()
            .flat_map(|(page, annotations, local)| {
                annotations
                    .iter()
                    .filter(|annotation| {
                        annotation.kind.is_editable()
                            && (!annotation.contents.trim().is_empty()
                                || matches!(annotation.kind, Kind::Markup { .. } | Kind::Note))
                    })
                    .map(move |annotation| note_entry(viewer, page, annotation, local))
            })
            .collect();
        if entries.is_empty() {
            return component::empty_state(
                Icon::StickyNote,
                crate::fl!("markup-notes-empty"),
                crate::fl!("markup-notes-empty-hint"),
            );
        }
        component::scroll(column(entries).spacing(4).padding(12).width(Fill))
            .height(Fill)
            .into()
    }

    pub(super) fn signature_dialog_view<'a>(
        &'a self,
        base: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(dialog) = &self.signature_dialog else {
            return base;
        };
        let tab = |label: &'a str, which: SignatureTab| component::Tab {
            label,
            icon: None,
            selected: dialog.tab == which,
            on_press: Message::SignatureTab(which),
        };
        let surface: Element<'a, Message> = match dialog.tab {
            SignatureTab::Draw => column![
                signature_pad(&dialog.strokes, PAD, Message::SignatureStroke)
                    .scale(self.device_scale.unwrap_or(1.0))
                    .pen(dialog.pen_width, dialog.ink),
                ui::aligned(
                    ui::styled(crate::fl!("signature-draw-hint"), Type::BodySmall)
                        .style(style::on_surface_variant)
                ),
                pen_controls(dialog, true),
            ]
            .spacing(8)
            .into(),
            SignatureTab::Type => column![
                component::text_field(&dialog.text.your_name, &dialog.typed, |input| {
                    input.on_input(Message::SignatureText)
                }),
                container(
                    text(if dialog.typed.is_empty() {
                        dialog.text.your_name.clone()
                    } else {
                        dialog.typed.clone()
                    })
                    .font(crate::pdf::signature::FONT)
                    .size(48)
                    .color(if dialog.typed.is_empty() {
                        Color::from_rgb(0.7, 0.7, 0.7)
                    } else {
                        Color::from_rgb8(dialog.ink[0], dialog.ink[1], dialog.ink[2])
                    })
                    .wrapping(text::Wrapping::None)
                )
                .center_x(Fill)
                .center_y(110)
                .clip(true)
                .style(|_| iced::widget::container::Style {
                    background: Some(Color::WHITE.into()),
                    border: iced::border::rounded(shape::MEDIUM),
                    ..Default::default()
                }),
                pen_controls(dialog, false),
            ]
            .spacing(8)
            .width(PAD.width)
            .into(),
            SignatureTab::Image => {
                let preview: Element<'a, Message> = match &dialog.image {
                    Some((_, handle)) => image(handle.clone())
                        .content_fit(iced::ContentFit::Contain)
                        .height(120)
                        .into(),
                    None => ui::aligned(
                        ui::styled(crate::fl!("signature-image-hint"), Type::BodyMedium).style(
                            |_| iced::widget::text::Style {
                                color: Some(Color::from_rgb(0.4, 0.4, 0.4)),
                            },
                        ),
                    ),
                };
                column![
                    container(preview)
                        .center_x(PAD.width)
                        .center_y(PAD.height)
                        .style(|_| iced::widget::container::Style {
                            background: Some(Color::WHITE.into()),
                            border: iced::border::rounded(shape::MEDIUM),
                            ..Default::default()
                        }),
                    ui::with_icon(
                        ButtonKind::Outlined,
                        Icon::Upload,
                        crate::fl!("signature-choose-image"),
                    )
                    .on_press(Message::ChooseSignatureImage),
                ]
                .spacing(8)
                .into()
            }
        };
        let mut body = column![
            ui::styled(crate::fl!("signature-dialog-title"), Type::TitleLarge),
            component::tabs(vec![
                tab(&dialog.text.draw, SignatureTab::Draw),
                tab(&dialog.text.type_, SignatureTab::Type),
                tab(&dialog.text.image, SignatureTab::Image),
            ]),
            surface,
            component::text_field(&dialog.text.description, &dialog.description, |input| input
                .on_input(Message::SignatureDescription)),
        ]
        .spacing(16)
        .width(PAD.width);
        if let Some(error) = &dialog.error {
            body = body.push(ui::aligned(
                ui::styled(error.as_str(), Type::BodyMedium).style(style::error_text),
            ));
        }
        body = body.push(
            row![
                ui::button(ButtonKind::Outlined, crate::fl!("signature-clear"))
                    .on_press(Message::ClearSignature),
                space::horizontal(),
                ui::button(ButtonKind::Outlined, crate::fl!("common-cancel"))
                    .on_press(Message::CancelSignature),
                ui::button(ButtonKind::Filled, crate::fl!("common-save"))
                    .on_press_maybe((!dialog.saving).then_some(Message::SaveSignature)),
            ]
            .spacing(8),
        );
        let card = container(body).padding(24).style(style::dialog);
        stack![
            base,
            iced::widget::opaque(container(card).center(Fill).style(style::scrim))
        ]
        .into()
    }
}

/// Ink swatches and, for drawing, a pen width slider.
fn pen_controls<'a>(dialog: &SignatureDialog, width: bool) -> Element<'a, Message> {
    let inks = row(signature::INKS.iter().map(|(ink, _)| {
        component::swatch(
            Some(Color::from_rgb8(ink[0], ink[1], ink[2])),
            dialog.ink == *ink,
            Message::SignatureInk(*ink),
        )
    }))
    .spacing(2)
    .align_y(Center);
    let mut controls = crate::line![
        ui::styled(crate::fl!("signature-ink"), Type::LabelLarge).style(style::on_surface_variant),
        inks
    ]
    .spacing(8)
    .align_y(Center);
    if width {
        controls = controls.push(space::horizontal()).push(
            row![
                ui::styled(crate::fl!("signature-thickness"), Type::LabelLarge)
                    .style(style::on_surface_variant),
                iced::widget::slider(
                    signature::PEN_WIDTHS,
                    dialog.pen_width,
                    Message::SignaturePenWidth
                )
                .step(0.5_f32)
                .width(120)
                .height(style::SLIDER_HEIGHT)
                .style(style::slider),
            ]
            .spacing(8)
            .align_y(Center),
        );
    }
    controls.width(PAD.width).into()
}

fn load_signatures() -> Task<Message> {
    Task::perform(
        spawn(|| {
            let Some(store) = SignatureStore::default_location() else {
                return Vec::new();
            };
            store
                .list()
                .into_iter()
                .filter_map(|signature| {
                    let png = store.read(&signature).ok()?;
                    let bitmap = signature::decode(&png)?;
                    Some(LoadedSignature {
                        handle: ImageHandle::from_bytes(png),
                        bitmap: Arc::new(bitmap),
                        signature,
                    })
                })
                .collect()
        }),
        |result| Message::SignaturesLoaded(result.unwrap_or_default()),
    )
}
