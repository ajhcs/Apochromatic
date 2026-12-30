# Changelog

All notable changes to Apochromatic, and to prev, which it is a fork of,
up to 2.5.0. Versions follow
[Semantic Versioning](https://semver.org).

## [Unreleased]

## [2.9.0] - 2026-12-29

### Comment on a PDF without changing it

- Choose **Comment** (Ctrl+Alt+M) to drop a pin, draw a box around an
  area or comment on selected words. A passage can span several pages.
  Press **Ctrl+Enter** to save or **Escape** to cancel.
- Choose **Local file** to keep comments on this computer. Reopen the PDF
  at the same path to see them. Choose **In the PDF** to share standard
  annotations with anyone who receives the document.
- Highlights and drawings no longer open a note automatically. Double-click
  a PDF mark to add a note. Drawing, highlighting and redacting still
  change the original PDF.
- **Copy marks** (Ctrl+Shift+M) includes local comments as well as PDF
  marks, with page numbers, selected words and nearby text. Check the
  message on the clipboard before sharing it.

### Keep both versions of a PDF

- If another program changes the PDF while you edit it, **Save a Copy**
  puts your edits beside it, for example as `Plans (edited).pdf`.
- If a save fails while closing, you can fix the problem and **Retry**,
  save a separate copy or cancel closing and keep working.
- On Windows and Linux, reopening a PDF after an interrupted save can
  finish a complete write. If the original has changed, look for a
  separate file such as `Plans (recovered).pdf`.

### Reading and search

- Long documents use less memory as you page through them. In a Linux
  comparison with 2.8.0, peak memory over 600 Page Downs in a 1,243-page
  PDF fell from 273 to 96 MiB (median of three runs per build).
- **Find** shows the first matching page as soon as it is ready, then
  groups updates to cut down on redraws when a word occurs many times.

### Linux

- Updated zbus to 6.10.0 for [RUSTSEC-2026-0740](https://rustsec.org/advisories/RUSTSEC-2026-0740.html).
  A malformed message from a local program could interrupt access to
  desktop services such as file dialogs and printing.

## [2.8.0] - 2026-12-27

**If you used 2.7.0 to redact text across several PDF pages, recheck the
saved files before sharing them.** Pages you hadn't scrolled to could be
skipped silently, leaving the text in the file even after you chose **Apply**.
Updating Apochromatic does not change files you already saved.

This release includes Windows and Linux packages. On Windows, choose the
MSI to install Apochromatic or the ZIP to run it from a folder. The Windows
files are unsigned, so Windows may show an unknown publisher warning.

### PDF redaction and selection

- **Redact**, highlights and ink marks now cover the whole text selection,
  including pages you haven't viewed. Apochromatic waits for those pages
  to load. If it can't read a page, it names it. For redaction, use **Redact**
  to drag over the area on that page before choosing **Apply**.
- Copying or dragging selected text into another window includes pages you
  haven't viewed. If you change the selection while a copy is in progress,
  you get the text you originally asked for.
- Copying and extending a selection with Shift and the arrow keys can now
  get past a page that can't be read. Apochromatic tells you which pages
  it skipped when copying.

### Turn PDF marks into editing instructions

- Circle, underline, cross out or highlight text to open a note. Type what
  should change and press Escape to finish. If the last mark is off screen,
  the note opens in the corner with its page number so you keep your place.
- **Copy marks** (Ctrl+Shift+M) puts all your marks in one numbered message
  on the clipboard. Each entry includes the page, the marked words, nearby
  text and your note. You choose where to paste it. If marks are still being
  made, the app asks you to try again.
- **Copy marks** appears as soon as you make the first mark, even when the
  CPU draws the window. You no longer have to hover to see the label.

### Linux

- Updated zbus to 6.9.0 to fix [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724.html).
  A local program could send a D-Bus message that cut Apochromatic off
  from desktop services, including file dialogs and printing.

### Memory and scrolling

- The viewer releases distant PDF pages and frees off-screen tiles after
  five seconds at rest. In a Windows test with a 1,243-page PDF, memory
  use after 600 presses of Page Down fell from 553 MB to 221 MB, measured
  after 14 seconds at rest in one run per build.
- On Windows, opening a document and leaving it in view can avoid loading
  the graphics driver. Scrolling or zooming can still load it. On Linux,
  the viewer skips the driver check when it knows it can't access the GPU.
- CPU scrolling reuses the pixels already on screen. In a 4K window on
  Windows, the test PDF scrolled at 80 frames per second, up from 19, and
  a text-heavy sheet at 173, up from 41.
- The CSV reader adjusts how many threads it uses to the size and contents
  of the file. JPEG previews and PNG exports reuse temporary storage.
- Fixed a black strip that could appear on Windows when another program
  moved the window while Apochromatic was painting it.

## [2.7.0] - 2026-12-24

The first release of Apochromatic, and the first version that sets out to
open everything.

There are packages for Windows and Linux. On macOS, build it from source for
now. The files are not signed, so Windows warns about an unknown publisher
the first time: choose More info, then Run anyway.

### Added

- **PowerPoint** (`.pptx`, `.pptm`, `.ppsx`, `.ppsm`, `.potx`, `.potm`)
  with charts, SmartArt, tables, equations, patterns, 3-D bevels, pictures
  in old Windows formats, and the fonts a deck carries. Each slide is drawn when
  it is first shown, so a large deck opens as fast as a small one.
- **Word** (`.docx`, `.docm`, `.dotx`, `.dotm`), laid out into pages with
  styles, numbering, sections, columns, notes, equations, floating tables
  and pictures, charts, and right-to-left and East Asian text.
- **Spreadsheets and datasets**: Excel including `.xls` and `.xlsb`, CSV
  and TSV of any size, Numbers, Parquet, SPSS and Stata, in a grid that
  reads only the rows on screen.
- **Keynote and Pages**, from iWork '08 to today's files.
- **Books and web pages**: EPUB, MOBI, AZW, FictionBook and HTML, with
  the cover as large as the page.
- **PostScript, EPS, DjVu and TeX output** (`.dvi`).
- **reStructuredText and AsciiDoc**, formatted and with their source, and
  TeX source with its headings as contents.
- **The tray.** On Windows, closing the last window leaves Apochromatic
  running beside the taskbar clock, with no window and little memory. Click
  its icon for the start window, or right-click to quit. A switch in
  Settings, General turns this off.
- Photoshop, JPEG XL, Farbfeld, comics, Mermaid and DICOM previews.
- **Text selection that follows how a page reads**, in PDFs and in every
  other document laid out into pages. A drag stays in its column, fractions
  and matrices are taken whole, and watermarks are left out. Four clicks
  take a paragraph, a drag goes on by words or lines after two or three
  clicks, and Shift extends a selection with a click or the arrow keys.
  The selection is one shape, and copied text comes out in paragraphs.
  Equations are copied on one line in Word's linear notation, with their
  fractions, roots, exponents, sums and matrices: `(a + b)/c`, `x²`,
  `∑_(k=1)^n`.
- Fonts a file asks for but does not carry are matched from the installed
  ones through an index kept between runs.

### Changed

- **A flat interface.** Solid bars, neutral greys and plain buttons take
  the place of the glass look. Controls change in a single frame. The
  Animations setting now covers only gliding while a document scrolls and
  zooms, and the transparency setting is gone.
- **Our own icons**, about 100 of them, take the place of Material Symbols.
- Zoom and page fit are in the middle of the bar. Page layout, rotation,
  hiding the toolbar and Settings are in the More menu, with their names.
- The start window is plain, shows sooner and, on Windows, does not use
  the graphics card. The card is let go when the last document closes.
- **An idle app takes a third of the memory or less on Windows**: 3 to 5 MB
  for the start window instead of 14. A window keeps no second copy of its
  picture, the installed fonts are listed when text needs one, and an app
  left in the tray after documents were open starts itself anew, unseen.
- **Pictures of pages that were read are let go** five seconds after the
  last drawing: a book of photos rests at 70 MB instead of 217 MB after 40
  pages. Pages also take less memory of the graphics card.
- Documents are drawn with Direct3D 12 on Windows, and with Vulkan where
  that does not start.
- On Windows a window draws its first frames on the CPU while the graphics
  driver loads, so it shows without waiting for it.
- Large photos show a first picture at once and sharpen when they are
  zoomed. A camera RAW file shows the camera's own picture until it is
  edited or exported.
- PDFs, Office files, books and photos are sharp on screen two to ten times
  sooner after a launch.
- PNG export uses all processor cores.
- The folders and packages of the source code are named after the app.
- Text files open in the time it takes to show the first screen.

### Fixed

- Spreadsheet cells show in the fonts their file names, columns are sized to
  those fonts, and pale borders stay quiet in the dark theme.
- No light lines between the filled cells of tables in Word, PowerPoint,
  Pages, Keynote and Numbers files.
- Color profiles of JPEG, PNG, WebP, TIFF and HEIC files are applied.
- Quitting while a PDF is still being saved waits for the save.
- A launch no longer waits without end for a copy of the app that was
  stopped a moment ago.
- Vim's visual line mode highlights the last line of the selection, and
  empty ones, as wide as the others.

## [2.5.0] - 2026-12-14

### Added

- Markdown windows have an Edit source button, which shows the file's
  Markdown beside the document, highlighted, to edit. The document
  follows each keystroke, and the file saves a moment after typing
  stops, with the original kept for Revert To. The line between the
  source and the document can be dragged, as far as the window's width
  allows, and the next window opens with it where it was left.
- Markdown can also be edited in the document itself. Click anywhere in
  a heading, paragraph, list item, quote, table cell or code block and
  type: the marks stay hidden, Enter starts a new paragraph or list
  item, and Shift+Enter a new line. Characters Markdown would read as
  marks are escaped in the file. A selection can run across paragraphs,
  code blocks and tables, and copies, cuts and deletes as one.
- Selecting text brings up a format bar for bold, italic,
  strikethrough, code, plain text and links (Ctrl+B, Ctrl+I and Ctrl+K
  work too), and for what the paragraphs are: body text, a heading, a
  bulleted, numbered or task list, a quote or a code block. On an empty
  line it inserts a horizontal line, a table or an image. A click
  selects a horizontal line or an image, and a selection that takes one
  in deletes it whole.
- Links show in the accent color, underlined. Pointing at one shows a
  Go button that opens it in the default browser, as Ctrl+click does.
  A click on a task list box ticks or unticks it.
- Tables have a border and a tinted header row, with the text centered
  in each cell. The bar of the table being edited adds and deletes rows
  and columns, aligns a column and deletes the table.
- The bar of a selected image changes its description, chooses another
  file, opens the image in a window of its own to edit, or deletes it.
- Text files of any kind open in the same editor, without a preview,
  with find, undo and the cursor's line and column under the text.
- In both editors, the caret, clicks, selections and arrow keys follow
  text that mixes right to left and left to right words as it shows.
- Settings has a Fonts section: one for Markdown documents, from the
  installed fonts that draw text, and one for raw text (code blocks,
  inline code, text files and Markdown's source), from the fixed width
  fonts.
- Settings has a Text editor section with Vim motions: vim's modes,
  counts, operators, text objects, search and `:` commands.
- Settings' General tab has Check for Updates, which asks GitHub for
  prev's latest release only when you click it. Update and Restart
  installs the newer one over a copy from the Windows installer or
  zip, the macOS app, or a Linux AppImage, tarball, .deb or .rpm.
  While a window has markup that hasn't been exported, Update and
  Restart waits. A copy from Homebrew, from an Arch package or from
  the Flatpak shows how to update it instead. Each release carries a
  manifest signed with prev's own key, and prev installs nothing that
  doesn't match it. 2.5.0 is the first prev that can update itself, so
  install it by hand over 2.4.3 or older. Releases after it come
  through Check for Updates.

### Changed

- A Markdown document of short lines starts at the same left edge as a
  long one instead of being centered, so its text stays put while it
  is edited.
- List items and quotes whose text reads right to left have their
  bullet, number, box or bar on the right.

### Fixed

- In a narrow window, toolbar buttons move into the More menu instead
  of shrinking, and the full screen and close buttons always stay.
  Markdown windows have a More menu too.
- Text before an image in the same paragraph shows above the image,
  where it was missing, and the text after it below.

## [2.4.3] - 2026-12-11

### Added

- prev runs on the Raspberry Pi 5 with Raspberry Pi OS, from the ARM64
  .deb, AppImage or tarball, and draws with the Pi's GPU. Each release
  checks that its ARM64 builds load on a kernel with 16 KB pages, which
  the Pi 5 has.
- The window with no document open has a Settings button in its top
  right corner.

### Fixed

- A window more than 2048 pixels across no longer stops prev on a GPU
  whose largest texture is under the usual 8192 pixels, such as the
  Raspberry Pi 5's: prev asks for the texture size the GPU has, where
  it fell back to 2048.
- When the GPU can't set up a window's surface, prev draws on the CPU
  instead of quitting at startup, as it did on Windows on ARM without a
  usable GPU.
- On Wayland, a window being resized shows each new size sooner: prev
  draws as soon as the compositor resizes it, and presents the frame
  without waiting for the next refresh.
- A window prev resizes itself, with the set_window tool or to fit the
  monitor, shows at its new size on Wayland; under labwc on Raspberry
  Pi OS it showed its old frame stretched.
- Resizing a PDF window takes less work: the pages keep their tiles
  while the size changes and render at the new size once it rests.

### Security

- serde_json 1.0.157 and url 2.5.9, past RUSTSEC-2026-0649, -0650,
  -0659 and -0592, and rmcp 3.11, past RUSTSEC-2026-0457, -0461 and
  -0462, though prev uses no part of rmcp those reach.

## [2.4.2] - 2026-11-06

### Added

- The panels on the right, the inspectors, the image adjustments and
  the assistant, resize by their left edge as the sidebar does by its
  right, each between a narrowest and a widest width.

### Fixed

- Zooming a PDF with the scroll wheel keeps the page sharp: the page as
  it was drawn stands in, scaled, until the new zoom renders, where a
  blurry preview showed before.

## [2.4.1] - 2026-11-03

### Added

- A disk image for Intel Macs, `prev-X.Y.Z-x86_64.dmg`, beside the one
  for Apple Silicon, signed and notarized the same way.

### Fixed

- The set_zoom tool's width fit fills an image window's width, marked
  up or not; it fitted the whole image and said it had fitted the width.

## [2.4.0] - 2026-10-26

### Added

- The Export button opens a menu, with Export… and Print…, in every
  window. Print… shows the system's print dialog, as Ctrl+P (⌘P on
  macOS) does.
- Images and Markdown documents print. An image prints as export would
  write it, with its edits and markup; an animation prints the frame
  shown. A Markdown document prints light, on Letter or A4 pages as the
  system's region has it, each page ending between lines, and pictures
  that fit on a page kept whole.
- Agents and the assistant can print: the print tool sends what a window
  shows to a printer without the dialog, some pages or copies if asked,
  and list_printers names the printers and the default one. prev asks
  before it prints, the assistant too, as paper is spent; Settings has a
  switch for it, on at first. In Flatpak, the print dialog shows
  instead.
- On Linux, a print that does not go through says what is missing: the
  desktop's print dialog, CUPS or CUPS running, or a printer set up,
  naming one found on the network that is not; a cancelled print says
  so once a run. Nothing is checked until something is printed. The
  packages suggest CUPS and xdg-desktop-portal-gtk without installing
  them.

### Changed

- The rectangular selection, in documents and images, is framed as a
  selected annotation is, with the same box and handles, and dragging a
  handle resizes it.
- A redaction mark is a see-through dark box, outlined in red as a
  selection is, 1 pixel wide at every zoom; selected, it has the same
  handles as other annotations. Other apps show the dark box too. Marks
  made before keep MuPDF's thicker red line until moved or resized.
- A panel on the right, such as the inspector or the assistant, runs
  the window's whole height, and the toolbars end where it begins.

### Fixed

- Panels and floating toolbars slide in by whole pixels, so their icons
  and labels no longer hop against them as they settle.
- The assistant no longer repeats in its answers what it marks for
  redaction or redacts; it says where it was instead.
- With the Redact tool, a redaction mark, the one just drawn or any
  other, can be moved and resized; a press on one started a new mark.
- Printing on Linux prints once a printer is chosen; it failed with an
  error about a missing orientation, as the print dialog's answer was
  read as needing every setting it may hold.
- Printing a document right after an edit includes the edit; it printed
  the file as last saved, up to a second and a half before.

## [2.3.0] - 2026-10-23

### Added

- Every toolbar starts with an Open button, which shows the file dialog
  as Ctrl+O does.
- On Linux desktops that draw no title bar above a window, such as
  Hyprland, a full screen button sits beside the close button; it shows
  Exit Full Screen while the window is full screen, also when the
  window manager made it so. The window's own buttons end the toolbar,
  after More.

### Changed

- The assistant's models and keys are shared with the other Scramble
  Tools apps, such as plaa, in `~/.config/scramble/assistant.toml`: set
  up in one, they are there in the others, and a change in one reaches
  the others while they run. Models set up before move there as prev
  starts; each app keeps its own choice of model.
- The macOS app and its disk image are signed with Scramble Tools'
  Developer ID and notarized by Apple, so macOS opens them without
  asking for Open Anyway first.
- The assistant's prompt sits in a pill like the toolbar's search bar,
  with Send where the search icon is; Stop takes its place while the
  assistant works.
- prev's app ID is `run.prev`, prev.run reversed, in place of
  `io.github.scrambletools.prev`: the desktop file, icons, AppStream
  metadata, Wayland app ID and Mac bundle ID take it. Where prev was
  the default app on Linux or macOS, it stays so: once the old one is
  gone, prev moves the defaults to the new ID as it starts, and macOS
  asks to confirm each file type. Window rules that match prev's class,
  such as Hyprland's, need the new ID; `scripts/install.sh` adds its
  own.
- The Flatpak is `run.prev.Prev`, as Flatpak IDs take three parts, so
  Flatpak installs it beside the old one rather than over it: remove
  `io.github.scrambletools.prev` after installing it. Settings made in
  the old one stay in `~/.var/app/io.github.scrambletools.prev`.

### Fixed

- Ticking a checkbox on a form whose fields sit in groups, as the IRS's
  do, no longer gives the box's value to every other field in its
  group, text fields too.

## [2.2.3] - 2026-10-17

### Added

- Parts of a text box's text can be bold, italic or in a color of their
  own: while typing in a text box, a bar above it styles the selected
  text, and Ctrl+B and Ctrl+I do too. The styles are saved as PDF rich
  text, which other PDF readers show, and those of other apps' files
  are kept.
- Long chats with the assistant are summarized before they outgrow what
  the model can read at once, where prev knows how much that is, such
  as a local model's; the panel shows the summary being written and
  says what happened, and keeps the whole chat in view.
- On Linux desktops that draw no title bar above a window, such as
  Hyprland, niri and river, the toolbar ends with a button that closes
  the window, and a window with no file open has one in its corner.

### Changed

- The assistant sends the model much less with each request: only the
  tools for the window's file, shorter descriptions of them, and the
  page in view and the selected text with each message, so it asks
  fewer questions first; Anthropic is asked to keep what repeats. In
  tests, common questions took about half the tokens they did.
- Settings opens at once, without growing in.

### Fixed

- prev starts on a Windows without the Visual C++ Redistributable,
  where it closed at once: the installer and the zip carry the runtime
  it needs.
- The text box editor lines up with the text as the page draws it, so
  nothing shifts as typing starts and ends.
- Leaving full screen, or showing or hiding the side panel, lays the
  pages out again for the new width rather than leaving them to one
  side.
- Ctrl and the mouse wheel zoom right after scrolling, rather than
  scrolling on.

## [2.2.2] - 2026-10-10

### Fixed

- The names and descriptions of prev's tools, which the assistant and
  outside agents read and prev shows when an agent asks first, are in
  US English like the rest of the interface, such as Adjust Color.

## [2.2.1] - 2026-10-08

### Changed

- The Windows installer and `prev.exe` are signed by Scramble Tools LLC
  with Microsoft's Artifact Signing, so Windows names the publisher
  rather than warning of an unknown one.

## [2.2.0] - 2026-10-06

### Added

- A button on the Markdown toolbar lets the text fill the window, for
  wide tables and long lines, or keeps it to its reading width, as it
  is at first.

### Changed

- The markup bar's menus, the Pages menu, a form field's choices and
  the assistant's model menu have a new look: headings over groups,
  round color swatches, size and alignment buttons in the text style
  menu, and saved signatures shown as pictures.
- Drop-downs in Settings and the assistant's model button are plain
  until pointed at; their menus are as wide as their longest choice,
  and a long value ends in an ellipsis.
- The strokes of a drawn signature thin to a point as the pen lifts, as
  a pen gliding off the page, on the pad and in the saved signature.

### Fixed

- Buttons beside a text field, such as the assistant's send button and
  Storage's Choose and Apply, line up with the field's box.
- The install script reports the version it installed rather than an
  old release's name.

## [2.1.0] - 2026-10-03

### Changed

- The assistant no longer asks before signing, applying redactions or
  anything else: it does what you asked it in the chat. The switches in
  Settings that make prev ask first are for outside agents.
- The pointer stays the plain arrow over buttons, links, annotations and
  form fields, and while panning; it changes only to resize, to select
  text and to draw. prev no longer has hand cursors of its own.
- The assistant opens below the toolbar, where the inspector does, and
  takes its place: a window shows one panel on its right at a time, so
  opening the inspector or Adjust Color closes the assistant.
- In the toolbar the assistant button comes before the markup button,
  and undo and redo sit beside Export, keeping their place while the
  markup bar is open, so the toolbar no longer shifts as it opens.
- A selected annotation's box and handles follow its own outline, which
  a thick line straddles, for every kind of shape, ink and redaction
  mark, and a note's box is its icon.

### Fixed

- Dragging an annotation's handles hides it where it was and draws it as
  it will be: lines keep their width, text boxes wrap their text, and
  rounded corners and arrow heads keep their size.
- A loupe shows what is under it while it is moved or resized, and no
  longer magnifies itself.
- Dragging past the view's edge scrolls the page, and dragged
  annotations stay on their page.
- A note can be dragged to move it; a click still opens it.

## [2.0.0] - 2026-10-03

### Added

- The assistant: a chat panel beside the document, opened with the robot
  head on the toolbar, that answers about the file and works in it with
  prev's own tools, finding and pointing at things, marking up, filling
  in, editing, signing, redacting and exporting, asking first where
  Settings says to. Each window has its own chat, replies stream in as
  Markdown, models that think show their reasoning, and the model can be
  changed mid-chat.
- Settings' new Assistant tab adds models: a local model from a running
  Ollama or other OpenAI-compatible server on this computer or another,
  listed with what each can do, or a cloud model from Anthropic, OpenAI
  or Google Gemini with an API key, kept in the system keychain once per
  provider. Adding a model tries it first, and a problem, such as a key
  turned down or an account with no credit, says what to do.
- AI agents such as Claude Code control the prev you are using over MCP
  with `prev --mcp`: reading, showing, marking up, editing, signing,
  redacting and exporting in your own windows. prev asks before letting
  a new agent in, and Settings chooses which kinds of step ask first.
- The pointing hand over buttons and links is drawn as on macOS on Linux
  and Windows too, like the open and closed hands.

### Changed

- Settings is split into tabs: General, Appearance, Assistant, Agents
  and Storage.
- On Windows and macOS, toolbars, side panels, menus and dialogs take
  the system's title bar color, and on macOS prev's toolbar color runs
  up behind the title bar.
- Colors follow a change of the system accent color straight away.
- The table of contents is 15% closer from line to line.
- The program is larger, 58 MB on Linux, as it now carries the agent
  server and the assistant's connections to its models.
- prev needs Rust 1.95 to build.

### Fixed

- Bold text, as in Markdown, is drawn in Roboto Flex; on macOS it fell
  back to a monospaced font.
- On macOS, prev follows a switch between light and dark in System
  Settings.
- On Linux, prev starts in the desktop's light or dark setting even when
  the settings portal is slow to answer.
- With animations off, buttons and menu rows light up under the pointer
  straight away.
- Fit to width no longer shows a horizontal scrollbar, which rounding
  could bring up by a fraction of a pixel.

## [1.6.0] - 2026-10-01

### Added

- Drag and drop on macOS, both ways, as on Linux and Windows: pictures,
  text, files and pages in; text, areas, pages and images out.
- Images dropped on the page thumbnails, or dragged there as image
  annotations, become pages of their own, fitted to the page size.
- A PDF file dropped on a document's page asks whether to add it to the
  end or open it in its own window.
- Ctrl (Control on macOS) while dropping on the page view sends the drop
  to the sidebar: among the pages, or with an image window's images.
- An image annotation dragged onto an image window's sidebar is saved to
  Downloads and joins the window.

### Changed

- Shift no longer takes dropped images as files; Ctrl sends them to the
  sidebar instead. Shift still moves pages, and on macOS Command does
  too.
- An image file dropped on a page goes on it even with the markup bar
  closed.
- Notices go away by themselves after 10 seconds, and their bar takes
  the theme's colors instead of inverted ones.
- The accent color setting follows the system on every platform: the
  desktop theme's accent on Linux, and the accent color set on Windows
  and macOS. The settings file's `omarchy-palette` is now
  `system-accent`, and the old name still works.
- With the system accent off, or where the system has none, a row of
  colors in Settings picks the one prev's colors are built from; grey
  gives a neutral scheme. It is saved as `accent-color`.
- Ctrl+drag (⌘+drag on macOS) pans a zoomed-in document, whatever tool
  is chosen; the pointer turns into an open hand as soon as the key is
  held, and a closed one while dragging, drawn as on macOS on Linux and
  Windows too.
- The version in Settings and `prev --version` names the commit it was
  built from, and the time for development builds.
- New settings default to no animations, a 20 px corner radius and 25%
  overlay transparency; settings already saved keep their values.

### Fixed

- Animated images no longer flicker while they play.
- Closing the file chooser with Escape no longer shows an error.
- Wheel zoom on macOS moves at the same speed as elsewhere instead of
  barely moving with each notch.

## [1.5.0] - 2026-09-30

### Added

- The interface in 17 more languages, 38 in all: Bengali, Catalan,
  Czech, Finnish, Greek, Hungarian, Indonesian, Malay, Norwegian
  (Bokmål), Portuguese (Portugal), Romanian, Swahili, Swedish, Tamil,
  Thai, Urdu and Vietnamese, laid out right to left for Urdu. They are
  first drafts, like the other translations.

## [1.4.0] - 2026-09-30

### Added

- Keyboard shortcuts can be changed in the `[keys]` table of the
  settings file, for every system or for one; menus on macOS and the
  hints prev shows name the shortcuts in effect.
- A Make Default button in Settings makes prev the system's default app
  for the file types it opens, with a dot showing whether none, some or
  all of them open with prev. On macOS it asks for the common types,
  which macOS confirms one by one; on Windows it opens prev's page in
  Default apps.

### Changed

- A selected annotation shows a thin blue box with square handles,
  the same in every theme.
- On Windows, HEIC and AVIF come from one smaller `heif.dll`.
- On macOS, HEIC and AVIF open without Homebrew: prev.app carries a
  decode-only libheif.
- The tour of prev shows each system's differences and has an
  Inspector section, and page reordering is shown as an animation.

## [1.3.0] - 2026-09-29

### Added

- macOS 11 and later on Apple Silicon, as a disk image: a menu bar laid
  out like Preview's, ⌘ shortcuts, files opened from Finder and the
  Dock, the pasteboard, and printing through the system print panel
  with pages drawn as prev shows them. Not yet notarized.
- The interface in 21 languages, following the system's language or the
  one chosen in Settings, laid out right to left for Arabic, Hebrew and
  Persian. The translations other than English are first drafts.
- An input language setting, following the keyboard layout by default,
  which sets the side an empty text field starts on.
- prev's version at the foot of Settings.

### Changed

- Field labels rise as soon as a field is focused.
- The tour of prev moved to the website, prev.run/guide.html.

### Fixed

- Turning the floating toolbar on or off no longer goes back to the
  first page.
- Two pages side by side fit the width without a sideways scrollbar.
- Switching to two pages keeps the page in view.
- Confirmation dialogs no longer shrink to a narrow bar.
- On Wayland, prev no longer quits when a window closes while another
  app offers it a clipboard or drag.

## [1.2.1] - 2026-09-28

### Fixed

- Showing or hiding the markup bar no longer scrolls PDFs and images
  back to the top.
- Opening markup on a zoomed-in image keeps its zoom and the part in
  view, and closing the markup returns the image to where the markup
  showed it.

## [1.2.0] - 2026-09-28

prev is now built for ARM64 on Linux and Windows, and for RISC-V on
Linux.

### Packages

- Linux on ARM64 (aarch64): .deb, .rpm, AppImage, tarball and Flatpak.
- Linux on RISC-V (riscv64): .deb, .rpm and tarball.
- Windows on ARM64: the installer and the portable zip.
- The Flatpak bundles are named for their architecture:
  `prev-x86_64.flatpak` and `prev-aarch64.flatpak`.

## [1.1.0] - 2026-09-28

prev now runs on Windows 10 and 11.

### Windows

- A per-user installer (MSI) with a Start menu entry, "Open with" and
  Default apps for every file type prev opens, and a portable zip.
- Everything the Linux version does: single instance, the clipboard
  (images, copied files and pages), drag and drop both ways, printing
  through the Windows print dialog, and HEIC and AVIF with libheif
  included.
- Settings and data in `%APPDATA%\prev`.

### Markdown

- A toolbar like the other windows': text size, search with every match
  marked and counted, an inspector, and export as a picture.
- Code colored to suit the light or dark look; pictures at their own
  size, shrunk only to fit the page.

### Images and SVG

- Export asks for the format, JPEG quality and, for SVG drawings, the
  size in prev's own dialog, before the save dialog.
- SVG drawings export as pictures at one, two or four times their size.
- Tools that change pixels are greyed out where nothing can be edited.

### Everywhere

- Smooth scrolling with the mouse wheel.
- prev's website: https://prev.run.
- On Linux, the install script puts the desktop entry where launchers
  look.

## [1.0.0] - 2026-09-27

The first release.

### PDFs

- Continuous, single page and two page layouts, zoom and fit, sharp at
  any zoom, with search, a table of contents, page thumbnails, bookmarks,
  links, text selection, a slideshow and printing.
- Markup with Preview's tools: highlight, underline and strikethrough,
  sketch and draw, shapes (including a loupe and a mask), text boxes,
  notes and signatures, with styles, undo and redo, saved as standard
  annotations.
- Forms, a signature library (drawn, typed or from a photo), and
  redaction that removes the content from the file for good.
- Page editing: reorder, rotate, insert, delete, crop, copy and paste
  pages between documents, and merge by dragging thumbnails.
- Export to PDF (reduced, flattened or encrypted) or to images.
- An inspector with the document's information.

### Images

- PNG, JPEG, GIF, WebP, AVIF, HEIC, TIFF, BMP, ICO, TGA, PNM, QOI,
  JPEG 2000, OpenEXR, Radiance HDR and camera RAW, with RAW photos
  developed to look like the camera's own JPEG.
- Rotate, flip, crop, resize and adjust color, saved in place with EXIF,
  color profiles and XMP kept, and earlier versions to revert to.
- Markup with the PDF tools, drawn into the image on export.
- An inspector with camera details, location removal, keywords and a
  description.

### Everywhere

- Copy and paste, and drag and drop both ways with other windows and
  apps: images, text, files and pages.
- SVG drawings and Markdown documents.
- Autosave, a single running instance, and settings in
  `~/.config/prev.toml`.
- Material 3 design, light and dark, with colors from the desktop theme,
  an optional floating toolbar, and reduced motion.

[2.9.0]: https://github.com/ajhcs/Apochromatic/releases/tag/v2.9.0
[2.8.0]: https://github.com/ajhcs/Apochromatic/releases/tag/v2.8.0
[2.7.0]: https://github.com/ajhcs/Apochromatic/releases/tag/v2.7.0
[2.5.0]: https://github.com/scrambletools/prev/releases/tag/v2.5.0
[2.4.3]: https://github.com/scrambletools/prev/releases/tag/v2.4.3
[2.4.2]: https://github.com/scrambletools/prev/releases/tag/v2.4.2
[2.4.1]: https://github.com/scrambletools/prev/releases/tag/v2.4.1
[2.4.0]: https://github.com/scrambletools/prev/releases/tag/v2.4.0
[2.3.0]: https://github.com/scrambletools/prev/releases/tag/v2.3.0
[2.2.3]: https://github.com/scrambletools/prev/releases/tag/v2.2.3
[2.2.2]: https://github.com/scrambletools/prev/releases/tag/v2.2.2
[2.2.1]: https://github.com/scrambletools/prev/releases/tag/v2.2.1
[2.2.0]: https://github.com/scrambletools/prev/releases/tag/v2.2.0
[2.1.0]: https://github.com/scrambletools/prev/releases/tag/v2.1.0
[2.0.0]: https://github.com/scrambletools/prev/releases/tag/v2.0.0
[1.6.0]: https://github.com/scrambletools/prev/releases/tag/v1.6.0
[1.5.0]: https://github.com/scrambletools/prev/releases/tag/v1.5.0
[1.4.0]: https://github.com/scrambletools/prev/releases/tag/v1.4.0
[1.3.0]: https://github.com/scrambletools/prev/releases/tag/v1.3.0
[1.2.1]: https://github.com/scrambletools/prev/releases/tag/v1.2.1
[1.2.0]: https://github.com/scrambletools/prev/releases/tag/v1.2.0
[1.1.0]: https://github.com/scrambletools/prev/releases/tag/v1.1.0
[1.0.0]: https://github.com/scrambletools/prev/releases/tag/v1.0.0
