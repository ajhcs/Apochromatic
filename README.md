# Apochromatic

Apochromatic is a desktop app for reading, annotating, signing and rearranging PDFs, editing images, and working with Markdown and text. It is an independent fork of [prev](https://github.com/scrambletools/prev) by Scramble Tools, based on commit [5538135](https://github.com/scrambletools/prev/commit/5538135).

This fork removes the assistant, model and API key setup, and external agent control. It keeps its own settings, bookmarks, signatures and version history. The GitHub link in Settings opens [this fork's releases](https://github.com/ajhcs/Apochromatic/releases). It does not install upstream updates.

## Windows

For local development, see [Windows setup and tasks](docs/WINDOWS-DEV.md). Build from source using the [Windows instructions](#building) below. Run **Apochromatic.exe** in the build output folder. If using a portable zip, extract the folder first and keep its DLLs beside the executable. Production builds use %APPDATA%\Apochromatic. Development builds use %APPDATA%\Apochromatic-dev.

PDF and photo edits can save in place. Work on copies when you want to keep the originals separate.

## Try the glass interface

Choose **Open file**, press **Ctrl+O**, or drop files into the window. The five illustrated shortcuts open the file picker with a PDF, PNG, JPEG, SVG or text filter. The sun or moon switches themes. Settings also lets you follow the system theme.

**Try markup** opens a local practice PDF with markup enabled. On Windows the sample lives at %APPDATA%\Apochromatic\Markup playground.pdf. Your edits stay there between sessions.

Choose **Markup** and open **Mark** to underline, circle, box, highlight, strike through, cross out or bracket a passage. Drag to draw, or start with a PDF text selection. Hand-drawn strokes use editable PDF ink. The image editor uses the same paths for its markup layer.

On supported GPUs, the toolbar blurs the actual document behind it as you scroll. Hover or activate a tool to see a small glass lens enlarge its icon. The center stays sharp as focus softens in the outer quarter of the lens. Labels retain their original size. Use Settings to switch between docked and floating controls.

Open Inspector to see the filename, size, and PDF page count together. Drag the left edge to resize the panel. Long paths and descriptions wrap below their labels when space is tight.

The welcome screen and frosted panes use [liquid-rust](https://github.com/al1h3n/liquid-rust) with a software fallback. The drawing tools adapt [Rough Notation](https://github.com/rough-stuff/rough-notation) to native Rust. See [third-party notices](docs/THIRD-PARTY.md) for the source revisions and licenses.

## Features

### Available now

- **PDF viewing**
  - Continuous, single page and two page layouts.
  - Zoom, fit to page or width, actual size, Ctrl+scroll zoom.
  - Sharp at any zoom: pages render in tiles on background threads.
  - Password protected documents.
- **Sidebar:** page thumbnails, table of contents and bookmarks, resizable
  by dragging its edge.
- **Search** with every match highlighted and next/previous navigation.
- **PDF markup,** as in Preview's markup toolbar:
  - Highlight, underline and strikethrough text, in five colors.
  - Sketch (strokes become rectangles, ovals and lines when they look like
    one), draw, and shapes: rectangle, rounded rectangle, oval, line,
    arrow, star, polygon, speech bubble, loupe and mask.
  - Text boxes and notes, with fonts, sizes, colors and alignment; in a
    text box, selected text can be bold, italic or a color of its own,
    saved as PDF rich text that other readers show.
  - Border and fill colors, line widths and dashes.
  - Select, move, resize, restyle and delete annotations; undo and redo.
  - Paste an image or text from the clipboard onto the page, whatever
    tool is chosen (on Linux, images need wl-clipboard), or drop one
    where it should go.
  - Everything is saved as standard PDF annotations that other viewers
    show and edit.
- **Drag and drop** both ways, on Linux, Windows and macOS
:
  - Drop images, text, files and pages from other windows and apps
    where they should go: images and text onto pages or an image's
    markup, pages, PDFs and images (as new pages) among the thumbnails,
    image files into an image window, and other files into windows of
    their own. A PDF file dropped on a page asks whether to add it to
    the end or open it on its own.
  - Ctrl (Control on macOS) sends a drop on the page view to the sidebar:
    among the pages, or with an image window's images.
  - Drag an image annotation onto the thumbnails to make it a page, or
    onto an image window's sidebar to save it as an image there.
  - Drag selected text, areas (as images), pages (to another document,
    or to the file manager as a PDF) and sidebar images (as their files)
    out of Apochromatic.
  - Shift (or Command on macOS) moves pages instead of copying them.
  - Pictures from web pages that join an image window are saved to
    Downloads first.
  - Pictures dragged from a browser arrive at full size; where a browser
    gives only their address, Apochromatic downloads them with curl if it is
    installed.
- **Forms:** fill in text fields, checkboxes, radio buttons and drop-down
  menus.
- **Signatures:** draw one (with a choice of ink and pen thickness), type
  your name in a handwriting font, or import a photo or scan; keep as many
  as you like and place them on any page.
- **Page editing:**
  - Select pages in the sidebar (Ctrl+click and Shift+click for more) and
    drag them to reorder.
  - Rotate, delete, crop to a selection, insert a blank page or the pages
    of another PDF, by choosing it or dropping it on the thumbnails.
  - Drag pages to another document window, or out as a PDF file.
  - Copy pages and paste them into the same or another document window,
    with their annotations and form fields.
  - Every page edit can be undone.
- **Redaction:** mark areas or selected text with the Redact tool, then
  apply: the text, images and drawings underneath are removed from the
  file for good, not just covered, and the file is rewritten so no earlier
  revision keeps them.
- **Export** the whole document or selected pages as PDF, optionally
  flattened (markup and filled-in fields drawn into the pages, no longer
  editable), encrypted with a password (AES-256) or made smaller by
  downsampling images, or as PNG, JPEG, multi-page TIFF, WebP or OpenEXR at 72 to
  600 dpi.
- **Highlights and notes** sidebar listing every annotation with its text.
- **Inspector** (Ctrl+I) with the file, the document information (title,
  author, dates, producer, PDF version, encryption) and page size.
- **Autosave:** edits are written in place a moment after you stop, with
  the original kept for Revert To.
- **Text selection and copy**, including across pages; double-click selects a
  word, triple-click a line. A rectangular selection copies an area as an
  image (on Linux, this needs wl-clipboard).
- **Links** inside the document and to the web.
- **Slideshow**, full screen and printing through the system print dialog.
- **Images:** PNG, JPEG, GIF and animated GIF, WebP, AVIF, HEIC, TIFF, BMP,
  ICO, TGA, PNM, QOI, JPEG 2000, OpenEXR, Radiance HDR and camera RAW
  from the cameras [rawler](https://github.com/dnglab/dnglab) supports.
  RAW photos open looking like the camera's own JPEG: Apochromatic matches its
  tone curves to the preview the camera stores in the file.
  - Images opened together share one window with a thumbnail sidebar;
    drop more image files on the window to add them.
  - Zoom, fit, actual size, Ctrl+scroll zoom and drag to pan.
  - Printing through the system print dialog, with edits and markup; an
    animation prints the frame shown.
  - HEIC and AVIF open through libheif: the system's on Linux, built in
    on Windows, macOS and in the Flatpak.
- **Image editing:** rotate, flip, crop, resize and Adjust Color (exposure,
  contrast, saturation, temperature, tint, sepia, sharpness and levels),
  with undo.
  - Edits save automatically, keeping EXIF, color profiles and XMP (in
    JPEG, PNG, WebP and TIFF); the original is kept for Revert To.
  - Inspector with the file's details, camera details, Remove Location
    Info, keywords and description.
  - Markup with the PDF tools (draw, shapes, text, notes, signatures),
    kept while the window is open and drawn into the image on export;
    closing asks first if markup hasn't been exported.
  - Export to PNG, JPEG, WebP, TIFF, BMP, TGA, QOI, PPM or OpenEXR.
- **SVG** drawings, sharp at any zoom; export them as PNG, JPEG and the
  other image formats at one, two or four times their size.
- **Markdown** with tables, task lists, syntax highlighted code and images;
  reloads when the file changes on disk. Text size, search and an
  inspector, as in the other windows, export as a picture, and printing
  on light pages that end between lines. Edit source puts the
  highlighted Markdown beside the document, which follows each
  keystroke; the file saves a moment after typing stops, and the
  original is kept for Revert To. Or click anywhere in the document and
  type there, with the marks hidden: a bar formats the selection and
  inserts tables, images and lines, and tables and images have bars of
  their own. Documents can be shown in a font of their own.
- **Text files** of any kind open straight into the same editor, with
  find, undo and the cursor's line and column under the text. It draws
  in a fixed width font chosen in Settings, where Vim motions can be
  turned on.
- **Material Design 3 interface:** an
  [M3 Expressive](https://m3.material.io) look with Roboto Flex, Material
  Symbols icons, spring motion and keyboard focus (Tab and Shift+Tab).
  - Colors are generated from the system's accent color (the desktop
    theme's on Linux, Windows' and macOS's own), or from Apochromatic's own blue,
    in light or dark.
  - Documents and images share one toolbar layout: what is shown and the
    view on the left, editing, panels and export on the right.
  - In narrow windows, toolbar groups that don't fit move into a More
    menu, which closes once you choose from it.
  - Optionally, the toolbar floats over the document as an M3 floating
    toolbar, with the markup bar along the bottom, and hides while the
    pointer is outside the window.
- **Settings** (the gear button or Ctrl+,), in tabs: appearance, the
  system accent color, the floating toolbar and its transparency,
  animations, corner radius, the interface and input languages, and where
  signatures, version history and bookmarks are kept. They are saved in `~/.config/Apochromatic.toml`
  (`%APPDATA%\Apochromatic\Apochromatic.toml` on Windows,
  `~/Library/Application Support/Apochromatic/Apochromatic.toml` on macOS).
- **Desktop integration**
  - One window per document, with a single running instance.
  - Open files from the file dialog or by dragging them onto a window.
  - Drag and drop with other apps both ways, on Wayland, Windows and
    macOS.
  - On macOS, a menu bar laid out like Preview's, ⌘ shortcuts, and files
    opened from Finder and the Dock go to Apochromatic.
  - Follows the system light or dark setting, accent color and reduced
    motion setting as they change.
  - On Windows and macOS, the toolbars, panels and dialogs take the
    system's title bar color, which runs on into Apochromatic's toolbar.
  - On Linux desktops that draw no title bars, such as Hyprland, niri
    and river, the toolbar ends with a button that closes the window.

## Building

Apochromatic builds with Rust 1.95 or newer. On Linux it needs these build
dependencies:

```sh
# Arch
sudo pacman -S clang pkgconf fontconfig freetype2 libxkbcommon wayland
# Debian and Ubuntu
sudo apt install clang libclang-dev pkg-config libfontconfig1-dev libfreetype-dev libxkbcommon-dev libwayland-dev
```

Then build and run:

```sh
cargo build --release
./target/release/Apochromatic document.pdf
```

MuPDF is compiled from source as part of the build.

On Windows, install the Visual Studio C++ build tools and LLVM, set
`LIBCLANG_PATH` to LLVM's `bin` folder and `BINDGEN_EXTRA_CLANG_ARGS` to
`-isystem "<LLVM>\lib\clang\<version>\include"` (see
`packaging/windows/bindgen-headers.ps1`), then run the same
`cargo build`.
For HEIC and AVIF, put `heif.dll` beside `Apochromatic.exe`; vcpkg builds it from
`packaging/windows/vcpkg` (see the README there). `packaging/windows/build.ps1`
makes the MSI and zip with WiX.

On macOS, install the Xcode Command Line Tools (`xcode-select
--install`), then run the same `cargo build`. `packaging/macos/bundle.sh`
makes `Apochromatic.app` (and with `--dmg` the disk image). For HEIC and AVIF,
`packaging/macos/build-libheif.sh` first builds a decode-only libheif for
it to include (it needs cmake and ninja); without one, `bundle.sh` copies
Homebrew's libheif for use on that Mac.

On Linux, Apochromatic runs without these, but uses them when they are
installed:

- **wl-clipboard** (`wl-copy`, `wl-paste`): pasting images, and copying
  an area as an image. Text copies and pastes without it.
- **libheif**: opening HEIC and AVIF images.
- **curl**: fetching a picture dropped from a browser that gives only
  its web address; without it the address arrives as text.

To install Apochromatic for your user, with a desktop entry so it shows up in the
launcher and "Open With":

```sh
./scripts/install.sh
```

On Linux, this puts the binary in `~/.local/bin` and the desktop entry, icons and
man page under `~/.local/share`, and on Hyprland setups that make windows see-through adds an opacity
rule (set `PREV_NO_HYPRLAND=1` to skip it). Settings are in
`~/.config/Apochromatic.toml`, which also says where signatures, version history
and bookmarks are kept. Builds made with plain `cargo build` or
`cargo run` are development builds: they keep their own settings
(`~/.config/Apochromatic-dev.toml`) and data under `Apochromatic-dev`, show "(dev)" in
window titles, and run alongside the installed copy without handing files
to it. Packages are built with `PREV_PRODUCTION=1`; see
[docs/RELEASING.md](docs/RELEASING.md).

## Keyboard shortcuts

On macOS, use ⌘ in place of Ctrl, and ⌥ in place of Alt; the menu bar
lists each shortcut too.

| Action | Shortcut |
|---|---|
| Open | Ctrl+O |
| Find, next, previous | Ctrl+F, Ctrl+G, Ctrl+Shift+G |
| Zoom in, out, actual size, fit | Ctrl+=, Ctrl+-, Ctrl+0, Ctrl+9 |
| Go to page | Ctrl+Alt+G |
| Bookmark page | Ctrl+D |
| Sidebar: hide, thumbnails, contents, highlights and notes, bookmarks | Ctrl+Alt+1, 2, 3, 4, 5 |
| Show markup toolbar (PDFs and images) | Ctrl+Shift+A |
| Delete the selected annotation or pages | Delete |
| Paste an image or text from the clipboard | Ctrl+V |
| Copy, paste pages (after clicking a thumbnail) | Ctrl+C, Ctrl+V |
| Select all pages (after clicking a thumbnail) | Ctrl+A |
| Slideshow | Ctrl+Shift+F |
| Full screen | F11 |
| Rotate left, right | Ctrl+L, Ctrl+R |
| Crop to selection | Ctrl+K |
| Undo, redo | Ctrl+Z, Ctrl+Shift+Z |
| Adjust Color (images), Inspector | Ctrl+Shift+C, Ctrl+I |
| Bold, italic, while typing in a text box | Ctrl+B, Ctrl+I |
| Export | Ctrl+Shift+S |
| Print | Ctrl+P |
| Settings | Ctrl+, |

### Changing shortcuts

Shortcuts can be changed in the `[keys]` table of the settings file:
`~/.config/Apochromatic.toml`, `%APPDATA%\Apochromatic\Apochromatic.toml` on Windows, or
`~/Library/Application Support/Apochromatic/Apochromatic.toml` on macOS. There is no
place for them in the Settings dialog. Each entry
names an action and gives it one shortcut, a list of them, or an empty
list for none; the action's default shortcuts no longer apply, and a
shortcut given to one action is taken from any other. Entries in a
`linux`, `windows` or `macos` table apply only on that system and win
over the shared ones. Restart Apochromatic after editing the file.

```toml
[keys]
export = "Ctrl+E"
find-next = ["Ctrl+G", "F3"]
crop = []

[keys.macos]
export = "Cmd+Shift+E"
```

A shortcut is modifiers and a key joined by `+`. `Ctrl` and `Cmd` both
mean the command key (⌘ on macOS, where Control is left to the system),
`Alt` and `Option` are the same key, and `Shift`. The key is a single
character or one of `Esc`, `Enter`, `Tab`, `Space`, `Backspace`,
`Delete`, `Insert`, `Home`, `End`, `PageUp`, `PageDown`, `Up`, `Down`,
`Left`, `Right` and `F1` to `F12`. The actions are:
open, close-window, quit, settings, print, full-screen, slideshow,
copy, paste, select-all, find, find-next, find-previous, zoom-in,
zoom-out, actual-size, zoom-to-fit, hide-sidebar, thumbnails, contents,
notes, bookmarks, markup, bookmark, go-to-page, rotate-left,
rotate-right, crop, undo, redo, adjust-color, inspector, export,
next-page, previous-page, first-page, last-page.

Menus on macOS and the hints Apochromatic shows name the shortcuts in effect.
Entries Apochromatic cannot read are listed in the Settings dialog, and the rest
still apply. Escape always closes and cancels.

## Translations

Apochromatic's interface is in 38 languages: Arabic, Bengali, Catalan, Chinese
(Simplified and Traditional), Czech, Danish, Dutch, English (US and UK),
Finnish, French, German, Greek, Hebrew, Hindi, Hungarian, Indonesian,
Italian, Japanese, Korean, Malay, Norwegian (Bokmål), Persian, Polish,
Portuguese (Brazil and Portugal), Romanian, Russian, Spanish, Swahili,
Swedish, Tamil, Thai, Turkish, Ukrainian, Urdu and Vietnamese, laid out
right to left for Arabic, Hebrew, Persian and Urdu. It follows the
system's language, or the one chosen under Language in Settings. The
translations other than English are first drafts open to further review.

All of Apochromatic's text is in `i18n/<language>/apochromatic.ftl`, one file per
language; see [docs/TRANSLATING.md](docs/TRANSLATING.md) to add one.

## License

Apochromatic is licensed under the [GNU Affero General Public License v3.0 or
later](LICENSE), as required by MuPDF.

The bundled fonts keep their own licenses: Roboto Flex and Dancing Script
under the SIL Open Font License 1.1 ([Roboto Flex](crates/prev/assets/fonts/OFL.txt),
[Dancing Script](crates/prev/assets/fonts/OFL-DancingScript.txt)) and Material
Symbols under the [Apache License 2.0](crates/prev/assets/fonts/LICENSE-MaterialSymbols.txt).
Roboto Flex and Material Symbols come with
[scramble-ui](https://github.com/scrambletools/scramble-ui), which builds
them; `scripts/build-fonts.py` rebuilds Dancing Script from its pinned
upstream source.
