# Apochromatic's interface text in English, the source for every other language.
#
# Each line is `key = text`. Keys stay the same in every language; only the
# text after `=` is translated. `{ $name }` is a value Apochromatic fills in, such
# as a page number or a file name; keep it, and move it where the
# language needs it. Plural and other variants use Fluent's selectors:
# https://projectfluent.org/fluent/guide/selectors.html
#
# Sections follow the parts of the interface. Keys shared by several
# parts are under "Common".

## Language

# This language's name in itself, as the Settings language list shows it,
# such as English, Deutsch or עברית.
language-name = English (US)

## Common

common-cancel = Cancel
common-close = Close
common-save = Save

## Settings

settings-title = Settings
settings-appearance = Appearance
settings-windows = Windows
# The button that makes Apochromatic the system's default app. It changes the
# system's setting, not Apochromatic's.
settings-default-app = Default app
settings-default-app-note = Make Apochromatic the app that opens PDFs, images, SVG drawings and Markdown files.
settings-default-app-note-windows = Windows lets you choose default apps only in its own Settings. This opens Apochromatic's page there.
settings-default-app-note-macos = macOS asks you to confirm each type: PDF, PNG, JPEG, HEIC, GIF, TIFF, WebP and AVIF.
# $set of the $total file types the button covers open with Apochromatic.
settings-default-app-status = { $set } of { $total } file types open with Apochromatic.
settings-default-app-button = Make Default
settings-default-app-button-windows = Open Settings
settings-default-app-no-entry = Apochromatic's desktop entry is not installed, so the system cannot open files with it. Install Apochromatic from a package or with scripts/install.sh.
settings-default-app-no-bundle = Open Apochromatic from Apochromatic.app to make it the default.
settings-default-app-failed = Could not make Apochromatic the default: { $error }
settings-storage = Storage
# The version at the foot of Settings.
settings-version = Apochromatic { $version } ({ $build })
settings-version-development = Apochromatic { $version } (dev build, { $build })

## Markup toolbar

markup-tool-select = Select
markup-tool-area = Rectangular selection
markup-tool-sketch = Sketch
markup-tool-draw = Draw
markup-tool-mark = Mark
markup-tool-notation = Ink
markup-pdf-text = PDF text
markup-notation-help = Select text first or drag on the page.
markup-notation-drag = Drag on the image to place a mark.
markup-notation-bracket = Brackets
markup-notation-crossed-off = Cross out
markup-notation-circle = Circle
markup-notation-box = Box
markup-tool-shapes = Shapes
markup-tool-text-box = Text box
markup-tool-note = Comment
markup-comments-help = Click to pin, drag around an area or select text first.
markup-comments-place = Where should comments go?
markup-comments-local = Local file
markup-comments-local-help = Keep the PDF unchanged. Reopen here.
markup-comments-pdf = In the PDF
markup-comments-pdf-help = Anyone with the PDF can read them.
markup-review-failed = Could not use local comments. { $error }
markup-finish-comment = Save or cancel your comment first.
markup-comment-saving = Still saving your comment. You can keep reading. Editing resumes when this finishes.
pdf-close-unsaved = Close without saving your changes?
markup-copy-combined = Copy PDF marks and local comments
markup-copy-pending = Marks changed. Try copying again in a moment.
markup-review-unsaved = The PDF was saved, but the comments file could not be updated. Retry before closing to keep your local comments available.
markup-retry = Retry
pages-local-copy = Copied the pages. Their local comments stay with the original PDF.
# Opens the menu of saved signatures (a verb).
markup-tool-sign = Sign
# A verb: the tool that marks areas to black out.
markup-tool-redact = Redact
# A short button next to the Redact tool; its tooltip is markup-apply-redactions.
markup-apply = Apply
markup-apply-redactions = Apply redactions
# A button that copies every mark and note, with the words each is about, as
# instructions to paste to an AI model.
markup-copy-marks = Copy marks
markup-marks-copied = { $count ->
    [one] Copied { $count } mark
   *[other] Copied { $count } marks
}
markup-no-marks = There are no marks to copy
markup-marks-failed = The marks could not be read
markup-shape-style = Shape style
markup-border-color = Border color
markup-fill-color = Fill color
markup-text-style = Text style
markup-text-bold = Bold
markup-text-italic = Italic
markup-text-box-color = Box color
markup-delete = Delete
markup-undo = Undo
markup-redo = Redo

## Markup menus

markup-shape-rectangle = Rectangle
markup-shape-rounded-rectangle = Rounded Rectangle
markup-shape-oval = Oval
markup-shape-line = Line
markup-shape-arrow = Arrow
markup-shape-star = Star
markup-shape-polygon = Polygon
markup-shape-speech-bubble = Speech Bubble
# A shape that magnifies the part of the page under it.
markup-shape-loupe = Loupe
# A shape that darkens the page around it.
markup-shape-mask = Mask
# Ways to mark text; also shown in the notes sidebar for marks without text.
markup-style-highlight = Highlight
markup-style-underline = Underline
markup-style-strikethrough = Strikethrough
markup-style-squiggly = Squiggly
# Menu section headings.
markup-menu-color = Color
markup-menu-font = Font
markup-menu-size = Size
markup-menu-alignment = Alignment
# A line thickness; $width is a number of points (1/72 inch).
markup-line-width = { $width } pt
markup-dashed = Dashed

## Notes

# The heading of a note being edited, when it has no author, and the
# notes sidebar's name for an empty note.
markup-kind-note = Note
markup-kind-text-box = Text box
markup-kind-stamp = Stamp
markup-kind-redaction = Redaction
markup-kind-shape = Shape
# Tooltips on a note being edited.
markup-note-delete = Delete note
markup-note-done = Done
markup-note-placeholder = Add a comment…
markup-notes-empty = No highlights or notes
markup-notes-empty-hint = Highlights, notes and text boxes appear here.
# Above each entry in the notes sidebar; $page is the page's label, such as 3 or iv.
markup-notes-page = Page { $page }

## Markup errors

# $error is one of the lowercase reasons below, or a technical message.
# For a drawing tool pressed, or a mark let go, before the PDF was ready.
markup-preparing = Getting this PDF ready to edit. Try again in a moment.
markup-change-failed = Could not change the document: { $error }
markup-copy-area-failed = Could not copy the area: { $error }
# The next two appear once the selected text was marked, but not on every
# page. $pages lists the pages left out, such as 3 or 2–4, 9; $count is how
# many they are.
markup-text-unread = { $count ->
    [one] Nothing was marked on page { $pages }, because its text could not be read.
   *[other] Nothing was marked on pages { $pages }, because their text could not be read.
}
# Redact is the tool of that name, markup-tool-redact.
markup-redact-unread = { $count ->
    [one] The text on page { $pages } could not be read, so it is not marked for redaction. Drag over it with the Redact tool instead.
   *[other] The text on pages { $pages } could not be read, so it is not marked for redaction. Drag over it with the Redact tool instead.
}
# Shown when pages were moved, removed or changed while text was still
# being marked.
markup-pages-changed = The pages changed before the selected text was marked. Select it and mark it again.
# Reasons placed in the messages above and in drag-area-failed.
markup-document-closed = the document closed
markup-render-area-failed = could not render the area
markup-copy-stopped = copying stopped

## Signatures

signature-menu-empty = No signatures yet.
signature-delete = Delete signature
signature-create = Create Signature…
signature-dialog-title = Create Signature
# Tabs of the Create Signature dialog: ways to make a signature.
signature-tab-draw = Draw
signature-tab-type = Type
signature-tab-image = Image
signature-draw-hint = Sign with your mouse, pen or touchpad on the line.
# The placeholder of the field where a signature is typed, and its preview.
signature-your-name = Your name
signature-image-hint = Choose a photo or scan of your signature on white paper.
signature-choose-image = Choose Image…
# Placeholder of the field naming the signature in the library.
signature-description = Description, such as Full name or Initials
# Clears the drawing, typed name or image.
signature-clear = Clear
# The color the signature is drawn or typed in.
signature-ink = Ink
# The pen's width, for drawing.
signature-thickness = Thickness
signature-sign-first = Sign first, then save.
# The name a signature gets when the user gives none; $number counts up from 1.
signature-default-name = Signature { $number }
# $error is one of the lowercase reasons below, or a technical message.
signature-change-failed = Could not change signatures: { $error }
# Reasons shown in the dialog or placed in signature-change-failed. HOME is
# the name of a setting and stays as it is.
signature-no-data-folder = no data folder: HOME is not set
signature-removing-stopped = removing stopped
signature-saving-stopped = saving stopped
signature-reading-stopped = reading stopped
signature-not-an-image = that file is not an image Apochromatic can read
signature-no-frames = the image has no frames
signature-not-found = no signature found in the image

## Dragging

drag-pages-need-document = Pages can be dropped on a document.
drag-image-unsupported = Apochromatic can't open this image.
# $error is a lowercase reason or a technical message.
drag-area-failed = Could not drag the area: { $error }
drag-pages-failed = Could not drag the pages: { $error }
drag-start-failed = Could not start dragging.
# The text was let go before all of it was there.
drag-text-unread = The selected text is still being read. Drag it again in a moment.
# File names for pages dragged out to a file manager; ".pdf" is added
# after them. $name is the document's file name without its extension;
# $page, $first and $last are page labels, such as 3 or iv.
drag-file-pages = Pages
drag-file-one-page = { $name } (page { $page })
drag-file-page-range = { $name } (pages { $first }–{ $last })
# File name, before ".png", for an image annotation dragged to an image
# window's sidebar and saved in Downloads.
drag-file-image = Image
# Asked when PDF files are dropped on a document's page. $name is a
# file name; $count is 2 or more.
drop-pdf-title = Add to This Document?
drop-pdf-body = Add “{ $name }” to the end of this document, or open it in its own window?
drop-pdfs-body = Add these { $count } PDFs to the end of this document, or open them in their own windows?
drop-pdf-add = Add to End
drop-pdf-open = Open Separately

## PDF window

pdf-opening = Opening…
pdf-open-failed = Apochromatic can't open this document
pdf-no-pages = The document has no pages.
# Shown after "Could not save:" and similar when the window closed first.
pdf-document-closed = the document closed
pdf-keep-original-failed = could not keep the original version: { $error }
pdf-save-failed = Could not save: { $error }
# Shown on opening a PDF if Apochromatic or the computer stopped in the middle
# of the last save.
pdf-save-finished = Apochromatic was interrupted while saving this PDF. Your edits are saved now.
# $names is one or more file names.
pdf-save-aside = Apochromatic was interrupted while saving this PDF, and another program had changed it. There is another version in the same folder: { $names }
# Title of a dialog when edits cannot go into the PDF they were made in.
pdf-conflict-title = Your edits are not saved
pdf-conflict-changed = Another program changed this PDF. Apochromatic left that version as it is. Save your edits in a separate copy in the same folder.
pdf-conflict-missing = This PDF was moved or deleted. Save your edits in a separate copy in the folder it was in.
pdf-conflict-unreadable = Apochromatic could not open the PDF it made with your edits, so it stopped saving to this file. A separate copy keeps the edits, but it may need repair.
# Shown after the dialog was put off.
pdf-conflict-waiting = Your edits are not saved. Close the window to save them in a copy.
pdf-save-copy = Save a Copy
# File name of that copy, before its extension.
pdf-copy-name = { $name } (edited)
pdf-nothing-to-paste = There is nothing to paste.
# Appears when selected text was copied or dragged to another window.
# $pages lists the pages left out, such as 3 or 2–4, 9; $count is how many
# they are.
pdf-text-left-out = { $count ->
    [one] The text on page { $pages } could not be read, so it was left out.
   *[other] The text on pages { $pages } could not be read, so it was left out.
}
# Shown after an error prefix when pasting was interrupted.
pdf-pasting-stopped = pasting stopped
pdf-file-dialog-failed = Could not show the file dialog: { $error }
pdf-bookmarks-no-home = Bookmarks cannot be saved: HOME is not set
pdf-bookmarks-save-failed = Could not save bookmarks: { $error }
# Title of a bookmark on a page outside any table of contents entry;
# $page is the page's label, usually its number.
pdf-bookmark-page = Page { $page }

# Password prompt. $name is the file name.
pdf-password-protected = “{ $name }” is password protected
pdf-password = Password
pdf-password-wrong = Incorrect password. Try again.
# Button that opens a locked document.
pdf-unlock = Unlock

# Toolbar tooltips and labels.
pdf-sidebar = Sidebar
# After the page number box: "3 of 12". $count is the number of pages, with a
# plus while more are being laid out: "3 of 412+".
pdf-page-of = of { $count }
pdf-zoom-out = Zoom out
pdf-zoom-in = Zoom in
# The zoom level, such as 150%.
pdf-zoom-percent = { $percent }%
pdf-fit-page = Fit page
pdf-fit-width = Fit width
pdf-actual-size = Actual size
pdf-view-continuous = Continuous scroll
pdf-view-single-page = Single page
pdf-view-two-pages = Two pages
pdf-undo = Undo
pdf-redo = Redo
pdf-rotate-left = Rotate left
pdf-rotate-right = Rotate right
pdf-inspector = Inspector
pdf-markup = Markup
# Tooltip of the button whose menu exports or prints the document.
pdf-export = Export
pdf-settings = Settings

# Search field.
pdf-search = Search
pdf-search-not-found = Not found
pdf-searching = Searching…
# The match shown, of all matches found.
pdf-search-match = { $current } of { $total }
# The same while the search goes on, so more matches may come.
pdf-search-match-more = { $current } of { $total }+

# Inspector: section headings.
pdf-inspector-file = File
pdf-inspector-document = Document
# Inspector: fact labels and values.
pdf-inspector-title = Title
pdf-inspector-author = Author
pdf-inspector-subject = Subject
pdf-inspector-keywords = Keywords
pdf-inspector-created = Created
pdf-inspector-modified = Modified
pdf-inspector-application = Application
pdf-inspector-producer = PDF producer
pdf-inspector-version = Version
pdf-inspector-security = Security
pdf-inspector-not-encrypted = Not encrypted
# $method is the encryption method, such as AES-256.
pdf-inspector-encrypted = Encrypted ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } page
   *[other] { $count } pages
}
pdf-inspector-page-size = Page size
# The current page's size in millimetres and inches.
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } in)
pdf-loading = Loading…

# Sidebar tabs and lists.
pdf-tab-pages = Pages
pdf-tab-contents = Contents
pdf-tab-notes = Highlights and notes
pdf-tab-bookmarks = Bookmarks
pdf-no-outline = No table of contents
pdf-no-outline-detail = This document has no outline.
pdf-no-bookmarks = No bookmarks
# $keys is the shortcut as the platform writes it, such as Ctrl+D.
pdf-no-bookmarks-detail = Press { $keys } to bookmark a page.
# When no shortcut is set for bookmarking.
pdf-no-bookmarks-detail-unbound = Bookmarked pages show here.
pdf-remove-bookmark = Remove bookmark

## Page editing

# Tooltip of the Pages menu button.
pages-menu = Pages
pages-insert-blank = Insert Blank Page
pages-insert-file = Insert from File…
pages-copy = { $count ->
    [one] Copy Page
   *[other] Copy Pages
}
# $count is the number of pages copied earlier.
pages-paste = { $count ->
    [one] Paste Page
   *[other] Paste { $count } Pages
}
pages-crop = Crop to Selection
pages-select-all = Select All Pages
pages-delete = { $count ->
    [one] Delete Page
   *[other] Delete Pages
}
pages-apply-redactions = Apply Redactions…
pages-no-copied = There are no copied pages to paste.
pages-copied = { $count ->
    [one] Copied { $count } page.
   *[other] Copied { $count } pages.
}
pages-copy-failed = Could not copy the pages: { $error }
# Shown after an error prefix when reading files was interrupted.
pages-reading-stopped = reading stopped
# Shown after a file name when an image dropped among the pages could
# not be read.
pages-image-unreadable = not an image Apochromatic can read
pages-read-failed = Could not read the file: { $error }
pages-at-least-one = A document needs at least one page.
pages-crop-needs-area = Choose an area with the rectangular selection tool first.
pages-change-failed = Could not change the pages: { $error }
pages-no-redactions = There were no redactions to apply.
pages-redactions-applied = { $count ->
    [one] Applied { $count } redaction.
   *[other] Applied { $count } redactions.
}
pages-forget-versions-failed = Could not delete earlier versions: { $error }
# Shown instead of the question below, and when marks are copied too soon.
pages-redact-marking = The selected text is still being marked. Try again in a moment.
pages-redact-title = Apply redactions?
pages-redact-body = { $count ->
    [one] Text, images and drawings under the mark are removed from the document for good, and the marks become black boxes. This can't be undone, and the earlier versions of this file that Apochromatic keeps are deleted.
   *[other] Text, images and drawings under the { $count } marks are removed from the document for good, and the marks become black boxes. This can't be undone, and the earlier versions of this file that Apochromatic keeps are deleted.
}
# Button that applies redactions.
pages-redact-apply = Apply

## PDF export

# Heading of the export dialog and title of its file dialog.
pages-export-title = Export
pages-export-format = Format
pages-export-reduce = Reduce file size (images at 150 dpi)
pages-export-flatten = Flatten annotations and form fields
pages-export-flatten-detail = Markup and filled-in fields become part of the pages and can no longer be edited. Redaction marks not yet applied are left out.
pages-export-encrypt = Encrypt with a password
pages-export-password = Password
pages-export-verify-password = Verify password
pages-export-resolution = Resolution
pages-export-dpi = { $dpi } dpi
pages-export-quality = Quality
# JPEG quality choices.
pages-export-quality-low = Low
pages-export-quality-medium = Medium
pages-export-quality-high = High
pages-export-quality-best = Best
pages-export-one-file = All pages go into one file.
pages-export-file-per-page = Each page is saved as its own file, numbered after the name you choose.
pages-export-selected-only = { $count ->
    [one] Only the selected page
   *[other] Only the { $count } selected pages
}
# Button that opens the file dialog to choose where to export.
pages-export-choose = Export…
pages-export-no-password = Enter a password.
pages-export-password-mismatch = The passwords don't match.
# Suggested file name for a whole document exported as PDF; the
# extension is added after it.
pages-export-file-name = { $name } (exported)
# Suggested file name when the document's own name is unknown.
pages-export-untitled = document
pages-export-same-file = Export to a new file; this document saves itself.
pages-export-exporting = Exporting “{ $name }”…
pages-export-done = Exported “{ $name }”.
pages-export-done-images = Exported { $count } images.
pages-export-failed = Could not export: { $error }
# Shown after "Could not export:" when exporting was interrupted.
pages-export-stopped = exporting stopped

## Start window

# Under the app name in a window with no file open.
app-start-hint = Open a file, or drop one here.
app-start-open = Open file
app-start-practice = Try markup
app-start-practice-tip = Practice on a sample PDF
# A window title in a development build; $title is the usual title.
app-title-dev = { $title } (dev)
# $kind is one of the app-kind- names below.
app-viewer-missing = { $kind }: this viewer is not built yet.
app-cannot-open = Apochromatic can't open this kind of file.
app-cannot-read = Apochromatic can't read this file: { $error }
app-kind-pdf = PDF document
# $format is an image format's name, such as Png or Jpeg.
app-kind-image = { $format } image
app-kind-svg = SVG drawing
app-kind-markdown = Markdown document
app-kind-text = Text file
app-file-dialog-failed = Could not show the file dialog: { $error }

## Actions

# Names of actions, shown beside their keyboard shortcuts.
action-open = Open
action-settings = Settings

## Toolbar

app-toolbar-keep-shown = Keep the toolbar shown
app-toolbar-auto-hide = Hide the toolbar when the pointer leaves
# The button that shows the toolbar's hidden tools.
app-toolbar-more = More

## File facts

# Labels in a file's inspector.
app-fact-folder = Folder
app-fact-modified = Modified
# File sizes; $size is a number such as 1.5 or 73.
app-size-bytes = { $count } bytes
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-invalid = Invalid link { $uri }: { $error }
app-link-open-failed = Could not open { $uri }: { $error }
# Shown after a message such as "Could not paste"; wl-clipboard is a program's name.
app-paste-needs-wl-clipboard = install wl-clipboard to paste images
app-copy-needs-wl-clipboard = install wl-clipboard to copy images
app-copy-no-pixels = the area has no pixels
# wl-copy is a program's name.
app-copy-no-input = wl-copy has no input
app-copy-failed = wl-copy failed
app-clipboard-open-failed = Could not open the clipboard: { $error }
app-copy-image-failed = Could not copy the image: { $error }

## Printing

print-failed = Could not print: { $error }
print-stopped = Printing stopped
print-unavailable = Printing is not available on this system yet.
print-no-window = Could not print: no window to show the print dialog over
print-dialog-failed = Could not show the print dialog: { $error }
# Shown after "Could not print:".
print-job-not-started = the printer did not start the job
# Shown after "Could not print:".
print-printer-stopped = the printer stopped
# On Linux, when no desktop portal has a print dialog; the package name
# stays as it is.
print-no-dialog = Printing needs the desktop's print dialog, which comes with an XDG desktop portal such as xdg-desktop-portal-gtk.
# On Linux, after a print that didn't go through: what keeps printers from
# being used. CUPS is the name of the printing service, and localhost:631
# the address of its web page; both stay as they are.
print-no-cups = Only printing to a file works: printers need CUPS, which isn't installed.
print-cups-stopped = Only printing to a file works while CUPS, the printing service, isn't running.
print-no-printer = No printer is set up, so only printing to a file works. Add one in your printer settings, or at localhost:631.
# { $printer } is the printer's name on the network.
print-not-set-up = { $printer } was found on the network but isn't set up, so the print dialog may not reach it. Add it in your printer settings, or at localhost:631.

## File dialogs

dialog-open = Open
dialog-filter-all = All supported files
dialog-filter-pdf = PDF documents
dialog-filter-images = Images
dialog-filter-svg = SVG drawings
dialog-filter-sheets = Spreadsheets
dialog-filter-markdown = Markdown
dialog-filter-text = Text files
dialog-choose-signatures = Choose the signatures folder
dialog-choose-versions = Choose the version history folder
dialog-choose-bookmarks = Choose the bookmarks file
dialog-choose-picture = Choose an image

## Command line

# The text of Apochromatic --help. Keep the option names (-h, --help, -V,
# --version) and "Apochromatic [FILE]..." as they are; reflow the rest freely.
usage-help =
    Usage: Apochromatic [FILE]...

    Universal File Viewer. Files open in windows of the running Apochromatic,
    which starts if needed.

    Options:
      -h, --help     Show this help
      -V, --version  Show the version


## Settings, continued

settings-language = Language
# The first entry of the language list; $language is the language that
# following the system gives, named in itself, such as English.
settings-language-system = System default: { $language }
# The language typed into text fields, which can differ from the
# interface's.
settings-input-language = Input language
settings-input-language-system = Follow the keyboard layout
settings-input-language-note = Sets the side an empty text field starts on. Text you type keeps its own direction.
# The section for editing text files and Markdown's source.
settings-text-editor = Text editor
# The first entry of the editor's font list.
settings-editor-font-system = System fixed width font
# Vim is the name of a text editor; "motions" are its keys for moving
# and editing, which this turns on. Keep "Vim" as it is.
settings-vim = Vim motions
settings-vim-note = Edit with vim's modes and commands: Esc for normal mode, i to type, :w to save.

settings-appearance-system = System
settings-appearance-light = Light
settings-appearance-dark = Dark
settings-document-font = Markdown
settings-document-font-note = The text of Markdown documents.
settings-document-font-default = Default
settings-raw-font = Raw text
settings-raw-font-note = Code blocks, inline code, text files and Markdown's source. Only fixed width fonts are listed.
settings-system-accent = Use the system accent color
# $theme is the Omarchy theme's name.
settings-omarchy-note = Colors are built from the accent of “{ $theme }”.
settings-system-accent-note = Colors are built from the system's accent color.
settings-system-accent-none = The system has no accent color, so Apochromatic uses the one chosen below.
settings-accent-chosen-note = Colors are built from the color chosen below.
settings-auto-hide = Hide the toolbar when the pointer leaves
settings-auto-hide-note = The toolbar floats over the document and hides while the pointer is outside the window.
settings-animations = Animations
settings-animations-note = Documents glide as you scroll and zoom.
settings-animations-reduced = Off while the system asks for reduced motion.
settings-corner-radius = Corner radius
settings-corner-radius-note = For dialogs.
# $radius is a whole number of pixels.
settings-corner-radius-value = { $radius } px
settings-storage-signatures = Signatures folder
settings-storage-versions = Version history folder
settings-storage-bookmarks = Bookmarks file
settings-storage-apply = Apply
settings-storage-choose = Choose…
# $file is where the settings file is.
settings-storage-note = Files already kept at an old place stay there; move them over to keep using them. Apochromatic app settings are saved in { $file }.
settings-save-failed = Could not save settings: { $error }
settings-no-location = No settings location: HOME is not set
settings-full-path = Use a full path, such as ~/Documents/Apochromatic.
settings-path-is-folder = { $path } is a folder, not a file.
settings-folder-missing = There is no folder { $path }. Create it first, or choose one.
settings-path-is-file = { $path } is a file, not a folder.
settings-cannot-write = Apochromatic can't write in { $path }: { $error }.

## Export dialog

# Title of the export dialog, and of the save dialog it opens.
export-title = Export
# Section headings in the export dialog.
export-format = Format
export-quality = Quality
export-size = Size
# Button that goes on to choose where to save the export.
export-choose = Export…
# The export button's menu in every window: the export dialog, and
# the system's print dialog.
export-menu-export = Export…
export-menu-print = Print…
# Format choice; the format name stays as it is.
export-format-webp = WebP (lossless)
# Stands in for a format name in a sentence when the format is unknown.
export-format-unknown = image
# JPEG quality choices.
export-quality-low = Low
export-quality-medium = Medium
export-quality-high = High
export-quality-best = Best
# Size choices: the picture at its own size, or scaled up.
export-size-actual = Actual size
# $scale is how many times larger, such as 2.
export-size-scale = { $scale }×
# Under the size choices: the exported picture's size.
export-size-pixels = { $width } × { $height } pixels
# $error is the system's reason.
export-dialog-failed = Could not show the save dialog: { $error }
# $path is where the file was saved.
export-done = Exported { $path }
export-failed = Could not export: { $error }
# Shown if exporting ends unexpectedly.
export-stopped = exporting stopped

## Image window

# Shown when the user tries to edit (crop, rotate, adjust) an image that has markup.
image-marked-no-edit = Images with markup can't be edited. Export to keep the markup, or delete it and close the markup bar.

# Shown if a background task ends unexpectedly.
image-loading-stopped = loading stopped
image-reverting-stopped = reverting stopped
image-rendering-stopped = rendering stopped
image-saving-stopped = saving stopped
image-markup-stopped = the markup stopped
image-no-version-store = No place to keep versions
image-revert-failed = Could not revert: { $error }
image-read-failed = Could not read { $path }: { $error }
image-keep-original-failed = Could not keep the original version: { $error }
image-save-failed = Could not save { $path }: { $error }
image-markup-start-failed = Could not start the markup: { $error }
image-cannot-edit = Animations and SVG drawings can't be edited.
image-cannot-mark-up = Animations and SVG drawings can't be marked up.
image-mark-up-wait = Wait for the edit to finish, then mark up.
image-crop-needs-selection = Drag a selection first (Select tool), then crop.
image-size-needed = Enter a width and height in pixels.
# $name is a file name.
image-cannot-save-format = Changes to “{ $name }” can't be saved in its format. Use Export ({ $keys }).
# When no shortcut is set for Export.
image-cannot-save-format-unbound = Changes to “{ $name }” can't be saved in its format. Use Export.
image-cannot-export-animation = Animations can't be exported yet.
image-drop-pages = Pages can be dropped on a document.
image-drag-failed = Could not start dragging.
image-picture-save-failed = Could not save the picture in your Downloads folder.
image-open-failed = Apochromatic can't open this image
image-opening = Opening…
# Asked when an export's file name has another format's extension.
image-name-mismatch-title = The name doesn't match the format
# $name is the file name, $format a format name such as PNG, $extension
# the name's extension without the dot.
image-name-mismatch = “{ $name }” will be saved as a { $format } file, but its name ends in .{ $extension }. Other apps may not open it.
image-name-mismatch-no-extension = “{ $name }” will be saved as a { $format } file, but its name has no extension. Other apps may not open it.
image-choose-again = Choose Again
image-save-as-is = Save as Is
# Toolbar details, shown one after another: the image's size in pixels,
# the frame of an animation, the image's place among the window's, and
# whether it has unsaved edits.
image-dimensions = { $width } × { $height }
image-frame-position = frame { $current } of { $total }
image-position = { $current } of { $total }
image-edited = edited
# Toolbar tooltips.
image-sidebar = Sidebar
image-zoom-out = Zoom out
image-zoom-in = Zoom in
image-zoom = { $percent }%
image-fit = Fit to window
image-actual-size = Actual size
image-undo = Undo
image-redo = Redo
image-rotate-left = Rotate left
image-rotate-right = Rotate right
image-flip-horizontal = Flip horizontal
image-flip-vertical = Flip vertical
image-select = Rectangular selection
image-crop = Crop to selection
image-adjust-size-tool = Adjust size
image-adjust-color-tool = Adjust color
# Tooltip and panel title.
image-inspector = Inspector
image-markup = Markup
# Tooltip of the button whose menu exports or prints the image.
image-export = Export
image-settings = Settings
# Panel titles.
image-adjust-color = Adjust Color
image-adjust-size = Adjust Size
# Adjust Color sliders.
image-exposure = Exposure
image-contrast = Contrast
image-saturation = Saturation
image-temperature = Temperature
image-tint = Tint
image-sepia = Sepia
image-sharpness = Sharpness
image-levels = Levels
image-black-point = Black point
image-midtones = Midtones
image-white-point = White point
image-reset-all = Reset All
# Adjust Size panel.
image-current-size = Current size: { $width } × { $height } pixels
image-width = Width
image-height = Height
image-scale-proportionally = Scale proportionally
# Button that applies the new size.
image-resize = Resize
# Inspector panel.
image-inspector-loading = Loading…
image-file = File
image-format = Format
image-dimensions-label = Dimensions
image-pixels = { $width } × { $height } pixels
# Which picture of a camera's RAW file is on screen: the label, and its two
# values. The preview is the JPEG that the camera stored in the file.
image-raw-shown = Picture shown
image-raw-camera = Camera's preview
image-raw-developed = Developed from RAW
image-no-camera = No camera information.
image-location = Location
image-remove-location = Remove Location Info
image-no-location = No location information.
image-keywords-description = Keywords and Description
image-keywords-hint = Keywords, separated by commas
image-description = Description
image-keywords-unsupported = Keywords can be saved in JPEG, PNG and WebP files.
# Heading over the earlier versions of the file.
image-revert-to = Revert To
image-no-versions = No earlier versions.
image-revert = Revert
# A version's file size; $size is a number such as 512 or 1.5.
image-size-kb = { $size } KB
image-size-mb = { $size } MB
# Asked when closing a window whose markup was not exported. $count is
# how many images have such markup.
image-close-title = Close without exporting the markup?
image-close-body = { $count ->
    [one] Markup on an image lasts only while its window is open. Export the image to keep it: the markup is drawn into the copy you save.
   *[other] Markup on images lasts only while their window is open. Export each image to keep it: the markup is drawn into the copy you save.
}
image-close-anyway = Close Anyway

## Markdown

markdown-read-failed = Apochromatic can't read this file
markdown-draw-failed = Could not draw the document
# Under the export's size choices.
markdown-export-size = The whole document, { $width } × { $height } pixels
# Search results.
markdown-not-found = Not found
markdown-match = { $current } of { $total }
# Placeholder of the search field.
markdown-search = Search
# Toolbar tooltips.
markdown-smaller-text = Smaller text
markdown-larger-text = Larger text
markdown-zoom = { $percent }%
markdown-actual-size = Actual size
markdown-limit-width = Limit text width
# Shows the Markdown's text beside the document, to edit it.
markdown-edit-source = Edit source
# The bar over text selected in the document: inline code, and text with its styles taken off.
markdown-format-code = Code
markdown-format-plain = Plain text
# The selection's link, its address and taking it off; then what the selected paragraphs become.
markdown-format-link = Link
markdown-format-link-address = Link address
markdown-format-unlink = Remove link
markdown-format-body = Body text
markdown-format-heading = Heading { $level }
markdown-format-bullets = Bulleted list
markdown-format-numbers = Numbered list
markdown-format-tasks = Task list
markdown-format-quote = Quote
markdown-format-code-block = Code block
markdown-format-rule = Horizontal line
markdown-link-go = Go
markdown-table-insert = Insert table
markdown-table-row = Row
markdown-table-row-above = Insert row above
markdown-table-row-below = Insert row below
markdown-table-row-delete = Delete row
markdown-table-column = Column
markdown-table-column-left = Insert column left
markdown-table-column-right = Insert column right
markdown-table-column-delete = Delete column
markdown-table-align-left = Align left
markdown-table-align-center = Align center
markdown-table-align-right = Align right
markdown-table-delete = Delete table
markdown-image-insert = Insert image
markdown-image-description = Description
markdown-image-edit = Edit image
markdown-image-replace = Choose another image
markdown-image-delete = Delete image
# Tooltip and panel title.
markdown-inspector = Inspector
# Tooltip of the button whose menu exports or prints the document.
markdown-export = Export
markdown-settings = Settings
# Inspector headings and labels.
markdown-file = File
markdown-document = Document
markdown-words = Words
markdown-lines = Lines
markdown-pictures = Pictures

## Spreadsheet window

# The strip under the grid. $shown is the count with separators, $count the number itself.
sheet-rows =
    { $count ->
        [one] { $shown } row
       *[other] { $shown } rows
    }
# While the file is still being counted; the number is a guess.
sheet-rows-estimate = about { $shown } rows
sheet-selection-size = { $rows_text } × { $columns_text } selected
sheet-sum = Sum { $value }
sheet-average = Average { $value }
# The words beside the scroll bar while it is dragged.
sheet-row-bubble = Row { $row }
# Search.
sheet-search = Search
sheet-searching = Searching…
sheet-not-found = Not found
sheet-match = { $current } of { $total }
sheet-match-more = { $current } of { $total }+
# Copying.
sheet-copy-too-much = That is more than can be copied at once. Select up to { $limit } cells.
sheet-copy-failed = Could not copy: { $error }
# Errors.
sheet-read-failed = Apochromatic can't read this spreadsheet
sheet-changed = The file changed
sheet-changed-detail = Another program changed it while it was open. Load it again to see the new contents.
sheet-reload = Load again
# Toolbar.
sheet-go-to = Go to cell or row
sheet-smaller = Smaller
sheet-larger = Larger
sheet-zoom = { $percent }%
sheet-actual-size = Actual size
sheet-open-as-text = Open as text
sheet-settings = Settings
# The menu of the export button.
sheet-export-csv = Export as CSV…
# Shown under the grid while a sheet is written to a file.
sheet-exporting = Exporting { $percent }%
# Shown after "Could not export:".
sheet-export-same-file = choose another name; the sheet is read from this file
sheet-export-too-long = a cell holds more text than can be written
# The card that shows one cell in full.
sheet-cell-empty = This cell is empty
sheet-cell-clipped = Only the first { $count } characters are shown. Copying takes all of them.
# The value as the file stores it, such as 45000.25 for a date.
sheet-cell-value = Stored value
sheet-cell-formula = Formula
# In place of the grid, for a sheet of a workbook that is one large chart.
sheet-chart = This sheet is a chart
sheet-chart-detail = Apochromatic shows the cells of a workbook, not its charts.
# Under the grid, for a file that breaks off.
sheet-cut-off = File damaged: rows after these can't be read
# Under the grid: what the file has that is not drawn. $list is made of the
# phrases below, with commas between them.
sheet-missing = Not shown: { $list }
sheet-missing-charts =
    { $count ->
        [one] { $count } chart
       *[other] { $count } charts
    }
sheet-missing-pictures =
    { $count ->
        [one] { $count } picture
       *[other] { $count } pictures
    }
sheet-missing-shapes =
    { $count ->
        [one] { $count } shape
       *[other] { $count } shapes
    }
sheet-missing-comments =
    { $count ->
        [one] { $count } comment
       *[other] { $count } comments
    }
sheet-missing-conditional = conditional formatting
sheet-missing-sparklines = sparklines
# The colors Excel gives the header and the stripes of a table.
sheet-missing-table-colors = table colors
sheet-missing-sheets =
    { $count ->
        [one] { $count } hidden sheet
       *[other] { $count } hidden sheets
    }

## Text editor
# Text files open in the editor, and Markdown's source can be edited.
# Edits are saved a moment after the typing stops.

# The inspector heading over a text file's counts.
editor-text = Text
# Over the source of a web page that is all script, which Apochromatic does not run.
editor-page-shows-nothing = This page shows nothing without its scripts, so here is its source.
# Where the cursor is, under the editor: line and column numbers.
editor-position = Ln { $line }, Col { $column }
# Vim's modes, shown under the editor as vim shows them.
editor-vim-normal = NORMAL
editor-vim-insert = INSERT
editor-vim-visual = VISUAL
editor-vim-visual-line = VISUAL LINE
# $command is what was typed after a colon.
editor-vim-unknown = Not an editor command: { $command }
editor-vim-not-found = Not found: { $text }
editor-too-large = This file is too large to open as text.
editor-read-only = Read only: a line is too long to edit
editor-changed-elsewhere = Another app changed this file. Your edits replace its text when saved; the text it had is kept in Revert To.
editor-save-failed = Could not save the file: { $error }
editor-keep-failed = Could not keep the file's earlier version: { $error }
# Shown if saving ends unexpectedly.
editor-saving-stopped = Saving stopped
editor-revert-to = Revert To
editor-no-versions-kept = No earlier versions yet. The file as it was is kept when the first edit is saved.
editor-revert = Revert
editor-no-versions = No place to keep versions
editor-revert-failed = Could not revert: { $error }
# Shown if reverting ends unexpectedly.
editor-reverting-stopped = Reverting stopped

## Image details
# The camera's data in the image inspector: group headings, field names
# and the values Apochromatic words itself.

image-meta-camera = Camera
image-meta-exposure = Exposure
image-meta-image = Image
image-meta-make = Make
image-meta-model = Model
image-meta-lens = Lens
image-meta-exposure-time = Exposure time
# The lens aperture, written like f/2.8.
image-meta-f-number = F-number
image-meta-iso = ISO
image-meta-focal-length = Focal length
image-meta-exposure-bias = Exposure bias
image-meta-flash = Flash
image-meta-date-taken = Date taken
image-meta-orientation = Orientation
image-meta-color-space = Color space
image-meta-software = Software
image-meta-artist = Artist
image-meta-copyright = Copyright
# $value is a number or fraction of seconds, such as 1/200.
image-meta-seconds = { $value } s
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
# How the camera was held; $value is the EXIF orientation, 1 to 8.
image-meta-orientation-value = { $value ->
    [1] Normal
    [2] Mirrored horizontally
    [3] Rotated 180°
    [4] Mirrored vertically
    [5] Mirrored horizontally, rotated 90° counterclockwise
    [6] Rotated 90° clockwise
    [7] Mirrored horizontally, rotated 90° clockwise
    [8] Rotated 90° counterclockwise
   *[other] Unknown ({ $value })
}
# $fired is yes or no; $mode is on (forced), off, auto or unknown;
# $redeye is yes when red-eye reduction was used.
image-meta-flash-value = { $fired ->
    [yes] Fired
   *[no] Did not fire
}{ $mode ->
    [on] , forced on
    [off] , off
    [auto] , auto
   *[unknown] {""}
}{ $redeye ->
    [yes] , red-eye reduction
   *[no] {""}
}
# $space names the color space; $code is its EXIF number, for other ones.
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Uncalibrated
   *[other] Other ({ $code })
}

## Errors
# Reasons from Apochromatic's PDF, image and settings code. They are shown inside
# other messages, after a colon, such as "Could not save: { $error }", so
# they start in lower case. $detail is the underlying error, as MuPDF or
# the system gives it, often in English.

error-pdf-open = cannot open document: { $detail }
error-pdf-page-out-of-range = page { $page } does not exist
error-pdf-password-protected = the document is password protected; open it and copy its pages instead
error-pdf-no-pages = no pages to extract
error-pdf-crop-outside = the crop area is outside the page
error-pdf-closed = document closed
error-pdf-saved-unreadable = the saved document no longer opens
error-pdf-overwritten = Another program changed this PDF after you opened it. Its version was left alone. Copy anything you typed, press Escape and open the file again.
error-pdf-unprotected = Apochromatic needs a private copy of the PDF while you edit and could not make one ({ $detail }). Free some disk space and try again.
error-image-read = cannot read the file: { $detail }
error-image-invalid = the image is damaged or invalid: { $detail }
# $library is a program name, such as libheif.
error-image-missing-library = opening this format needs { $library }, which is not installed
# $format is an image format name, such as HEIC.
error-image-unsupported = { $format } images are not supported yet
error-dicom-frames = Only single-frame DICOM images can be opened.
error-animated-jxl = Animated JPEG XL images are not supported yet.
error-dicom-compression = This DICOM image uses unsupported compression or has incomplete pixel data.
error-image-encode = cannot encode the image: { $detail }
error-exif-malformed = the EXIF data is malformed
error-settings-read = cannot read settings: { $detail }
error-settings-invalid = invalid settings: { $detail }
error-remove-location = could not remove the location: { $error }
error-location-unsupported = location info can be removed from JPEG, PNG, WebP and TIFF files
error-xmp-unsupported = keywords and descriptions can only be saved in JPEG, PNG and WebP files

## Formats
# Image format names are the same in every language; this one has a word.

format-camera-raw = Camera RAW

## The macOS menu bar, named as in macOS's own apps.
menu-about = About Apochromatic
menu-settings = Settings…
menu-services = Services
menu-hide = Hide Apochromatic
menu-hide-others = Hide Others
menu-show-all = Show All
menu-quit = Quit Apochromatic
menu-file = File
menu-open = Open…
menu-close = Close Window
menu-export = Export…
menu-print = Print…
menu-edit = Edit
menu-undo = Undo
menu-redo = Redo
menu-cut = Cut
menu-copy = Copy
menu-paste = Paste
menu-select-all = Select All
menu-find = Find
menu-find-next = Find Next
menu-find-previous = Find Previous
menu-view = View
menu-hide-sidebar = Hide Sidebar
menu-thumbnails = Thumbnails
menu-contents = Table of Contents
menu-notes = Highlights and Notes
menu-bookmarks = Bookmarks
menu-zoom-in = Zoom In
menu-zoom-out = Zoom Out
menu-actual-size = Actual Size
menu-zoom-to-fit = Zoom to Fit
menu-inspector = Show Inspector
menu-slideshow = Slideshow
menu-full-screen = Enter Full Screen
menu-exit-full-screen = Exit Full Screen
menu-go = Go
menu-next-page = Next Page
menu-previous-page = Previous Page
menu-go-to-page = Go to Page…
menu-bookmark = Add Bookmark
menu-tools = Tools
menu-markup = Show Markup Toolbar
menu-rotate-left = Rotate Left
menu-rotate-right = Rotate Right
menu-crop = Crop
menu-adjust-color = Adjust Color…
menu-window = Window
menu-minimize = Minimize
menu-zoom = Zoom
menu-bring-all-to-front = Bring All to Front

settings-tab-general = General
# A switch on Windows only. The tray is the notification area of the taskbar.
settings-tray = Keep running in the tray after the last window closes
settings-tray-note = Its icon by the taskbar clock opens a window or quits the app, and shows only while no window is open.

## The icon in the taskbar's notification area, on Windows

# The first entry of its menu; the last is menu-quit.
tray-open = Open Apochromatic
