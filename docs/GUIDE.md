# Using Apochromatic

Open a file with **Ctrl+O** (**⌘O** on Mac) or drop it into the window. The shortcuts on the welcome screen filter the picker by file type. **Try markup** opens a local practice PDF. In the Windows production build it lives at `%APPDATA%\Apochromatic\Markup playground.pdf`. Your changes stay there between sessions.

**Keep a copy of important originals.** PDF and image edits can save directly to the file you opened.

## Read and edit

- **PDFs.** Use the sidebar for thumbnails, bookmarks, and the table of contents. Search a document, fill out a form, sign it, or drag thumbnails to rearrange pages. Select several pages to copy, rotate, or export them together. Applying a redaction permanently removes the selected content.
- **Selecting text.** Drag over text to select it, across pages if you like. The selection stays in its column, takes fractions and other math as a whole, and leaves out watermarks and page stamps. Two clicks select a word, three a line and four a paragraph, and a drag after them goes on by as much. Hold Shift and click to extend a selection, or move its end with the arrow keys. Copied text comes out in paragraphs, with the words that were divided at the end of a line whole again. Equations come out on one line, in the linear notation that Word uses for typing equations: `(a + b)/c`, `√(x² + 1)`, `∑_(k=1)^n`. The rows of a matrix are apart by semicolons: `(0 1; 1 0)`.
- **Markup.** Choose **Markup** and open **Mark** to underline, circle, box, highlight, strike through, cross out, or bracket a passage. Drag over the page or start with a text selection. Hand-drawn marks are editable PDF ink. Image markup is drawn into the exported pixels.
- **Comments.** Choose **Comment** to pin a note, point out an area or comment on selected text. [Choose where your comments go](#comment-on-a-pdf) before writing the first one.
- **Images.** Open several photos together to browse them in the sidebar. Crop, resize, adjust color, and export to another format. HEIC and AVIF need libheif. Camera RAW support depends on the camera models supported by [rawler](https://github.com/dnglab/dnglab).
- **Text and Markdown.** Find text, edit source files, or work in a formatted Markdown view. reStructuredText and AsciiDoc files open laid out, with their source to edit a step away; TeX files open as source, with their headings as contents. Choose the editor font and enable Vim motions in Settings.
- **Web pages.** An HTML file opens as pages. **Edit source** turns the window to its text, to edit it as before, and back to the pages.
- **Inspector.** Press **Ctrl+I** outside a text box to see file details. Drag the panel’s left edge to resize it. Long paths and descriptions wrap below their labels.

## Comment on a PDF

Choose **Comment** or press **Ctrl+Alt+M**. Click to pin a comment or drag around an area. For a passage, select the words first, then choose **Comment**. A selection can cross pages.

The first time you comment in a window, choose where to save it.

- **Local file** keeps your comments on this computer. Reopen the same PDF in Apochromatic to see them. Sharing, printing or exporting the PDF leaves them out.
- **In the PDF** writes standard annotations into the document. Anyone who receives that PDF can read them.

Type the comment, then click **Save** or press **Ctrl+Enter**. Clicking elsewhere on the page also saves a nonempty comment. Press **Escape** or click **×** to cancel. Change the destination at the bottom of a new comment before saving. Existing comments stay where you saved them. Drawing, highlighting and redacting still edit the PDF directly and leave the comment box closed.

Click a local comment to edit it. Double-click a PDF mark or press **Enter** with it selected to add or change its note. Open **Highlights and notes** with **Ctrl+Alt+4** to find entries by page.

**Copy marks** (**Ctrl+Shift+M**) puts both local comments and PDF marks on the clipboard. The numbered message includes the page, marked text, surrounding words and your note. For a scan or picture without text, it gives the location on the page. Check the message before pasting it elsewhere. Apochromatic sends nothing automatically.

### Where local comments live

Apochromatic stores your comments and their page positions as plain text in a small file under `reviews` in the app’s data folder. The file holds up to 4 MiB. It leaves out the selected words from the PDF. The defaults are `~/.local/share/Apochromatic/reviews` on Linux, `%LOCALAPPDATA%\Apochromatic\reviews` on Windows and `~/Library/Application Support/Apochromatic/reviews` on macOS. Development builds use `Apochromatic-dev`.

Keep the PDF at the same path. Moving or renaming it breaks the link. If the file changes outside Apochromatic, the app can decline to load the review to avoid pointing at the wrong words. The comments file stays on disk. Keep a backup of it if your review is important.

## If a PDF cannot be saved

If another app changes the PDF, choose **Save a Copy** to keep your edits in the same folder. For example, if you were working on `Plans.pdf`, look for `Plans (edited).pdf`. The other app's version keeps the original name.

If a save fails while closing, fix the problem and choose **Retry** when available, or choose **Save a Copy**. **Cancel** keeps the window open with your edits. **Close Anyway** discards unsaved changes.

After an interruption during a save on Windows or Linux, reopen the PDF in Apochromatic. If a complete edit was written, the app can finish the save or put that edit beside a newer version as `Plans (recovered).pdf`. Check the message when the file opens. Keep backups of important originals.

## Preview formats

| Files | What you see |
| --- | --- |
| JPEG XL (`.jxl`) | Still images, including grayscale and transparency. Animation is unsupported. |
| Photoshop (`.psd`) | The saved 8-bit RGB or grayscale composite with raw or RLE compression. The viewer skips the layer stack. |
| Farbfeld (`.ff`) | 16-bit channels converted to 8-bit display pixels. |
| Word (`.docx`, `.docm`, `.dotx`, `.dotm`) | View only: the file is never written. Pages are laid out as you read, so a long document opens at once; the number of pages is an estimate until the end is reached. You can page through, search, copy text, follow links and headings, print, and export the pages as a PDF or images. Fonts the document carries are used, then installed ones, then the closest match, and lines can break elsewhere than in Word. Tracked changes are shown as if accepted, comments are left out, and fields show the result Word saved, except page numbers. Text a document takes in from another file is not shown. Macros are never run. Password-protected documents and the older `.doc` format do not open. |
| PowerPoint (`.pptx`, `.pptm`, `.ppsx`, `.ppsm`, `.potx`, `.potm`) | View only: the file is never written. Each slide is drawn when you first show it, so a large deck opens at once, and you can page through, search, copy text, follow links, print, and export the slides as a PDF or images. Fonts the deck carries are used, then installed ones, then the closest match. Animations, transitions, audio and video are not shown. SmartArt appears as PowerPoint saved it, equations are set anew so that they can be selected and copied, and charts are drawn from the values saved in the file. Macros are never run. Password-protected decks and the older `.ppt` format do not open. |
| Spreadsheets, CSV and datasets (`.xlsx`, `.xlsm`, `.xltx`, `.xltm`, `.xlsb`, `.xls`, `.csv`, `.tsv`, `.parquet`, `.sav`, `.zsav`, `.por`, `.dta`, `.numbers`) | View only: the file is never written. A grid with column letters (or the header row's names), row numbers, frozen rows and columns, merged cells and the colours the file states. Only the part on screen is read, so a very large file opens at once and the scroll bar goes to any row immediately. Space, Enter or a double click opens a cell in full, with the stored value and the formula in Excel files. Drag a column's edge to resize it, or double click the edge to fit it. **Export as CSV** writes the open sheet to a file. Select cells, rows and columns, copy them as tab separated text, search, jump with Go to, and use Ctrl+arrows. **Open as text** shows a CSV or TSV in the text editor. Macros and formulas are never run; Excel shows the values the file saved. Every table of a Numbers document has a tab of its own; its charts and pictures are not shown. |
| Keynote (`.key`), Pages (`.pages`) | View only, from iWork '08 to today's files. Slides, text flowing over pages, footnotes, tables, shapes and charts are drawn as PowerPoint files are; builds are shown finished. Apple's fonts are replaced by the closest installed ones, so lines can break elsewhere. A file that cannot be read shows the preview picture saved in it, and says so. Password-protected files do not open. |
| Books (`.epub`, `.mobi`, `.azw`, `.azw3`, `.prc`, `.fb2`) | View only. The text is laid out for a page of 6 by 9 inches, with the look the book gives it. The first page shows at once and the others come in behind it. Contents, links, notes, the cover, search, printing and export as a PDF work. Right-to-left books read from the right. Books protected against copying do not open. |
| Web pages (`.html`, `.htm`, `.xhtml`) | Laid out as pages like a book, with the headings as contents. Scripts are not run and nothing is fetched from the network: only pictures in the page's own folder, or below it, are shown. Pages made for a browser window look plain, and formulas read as a line of text. A page that shows nothing without its scripts opens as source. |
| DjVu (`.djvu`, `.djv`) | View only. Page through scanned books, search and copy the text that was recognized in them, follow links and the outline, print, and export pages as a PDF or images. |
| PostScript (`.ps`, `.eps`) | View only. The first page shows at once and the others join as the program in the file makes them. The program cannot reach other files, the network or your settings, and is stopped if it takes too long or too much memory. An EPS picture is shown at its own bounds. Fonts the file does not carry are replaced with the closest of the standard ones, and the information panel names them. Text set in bitmap fonts, as in old TeX files, cannot be searched or copied. |
| TeX output (`.dvi`) | View only. Fonts and their widths come from the TeX installed on this computer; where there is none, or it has no outlines for a font, the closest installed font is used and the information panel names what was replaced. Colors, rules, and EPS and PDF pictures in the folder of the file are shown. Drawings made with PostScript or tpic commands are left out, and the information panel says so. |
| Comics (`.cbz`) | Stored or deflated ZIP archives containing PNG, JPEG, WebP, GIF, or BMP pages. Use the arrow keys or sidebar to turn pages. Export saves the current page. |
| Mermaid (`.mmd`, `.mermaid`) | Standalone UTF-8 diagrams in the scalable SVG viewer. Syntax coverage varies. External images are disabled. |
| DICOM (`.dcm`, `.dicom`) | Single-frame Part 10 images with supported compression. Multi-frame studies are unsupported. |

**DICOM previews have no diagnostic validation.** PNG export preserves the displayed 8-bit pixels. It omits DICOM tags, but identifying text embedded in the image remains visible. Treat exported images as sensitive.

[Preview performance and limits](PREVIEW-PERFORMANCE.md) covers file sizes, pixel limits, and sample measurements.

## Appearance

Use the sun or moon on the start screen to switch themes, or choose **System** in Settings. You can dock the toolbar above the document or let it float over it and hide when the pointer leaves the window. **Animations** makes documents glide as you scroll and zoom; the controls themselves never move.

## In the tray (Windows)

Closing the last window leaves Apochromatic running, with an icon beside the taskbar clock and little memory in use. Click the icon for the start window, or right-click it for a menu to open or quit. The icon shows only while no window is open. Ctrl+Q always quits. About ten seconds after the last document closed, the app in the tray restarts itself to give back the memory the document took; you may see the icon blink. To have the app end with its last window, turn off **Keep running in the tray after the last window closes** in Settings, under General.

## Keyboard shortcuts

On macOS, use ⌘ in place of Ctrl, and ⌥ in place of Alt. The menu bar
lists each shortcut too.

| Action | Shortcut |
|---|---|
| Open | Ctrl+O |
| Find, next, previous | Ctrl+F, Ctrl+G, Ctrl+Shift+G |
| Zoom in, out, actual size, fit | Ctrl+=, Ctrl+-, Ctrl+0, Ctrl+9 |
| Go to page | Ctrl+Alt+G |
| Bookmark page | Ctrl+D |
| Sidebar controls for hide, thumbnails, contents, highlights and notes, bookmarks | Ctrl+Alt+1, 2, 3, 4, 5 |
| Show markup toolbar (PDFs and images) | Ctrl+Shift+A |
| Comment on a point, area or selected text (PDFs) | Ctrl+Alt+M |
| Save or cancel the open comment | Ctrl+Enter, Escape |
| Copy marks and notes as instructions (PDFs) | Ctrl+Shift+M |
| Delete the selected annotation or pages | Delete |
| Paste an image or text from the clipboard | Ctrl+V |
| Copy, paste pages (after clicking a thumbnail) | Ctrl+C, Ctrl+V |
| Select all pages (after clicking a thumbnail) | Ctrl+A |
| Extend the text selection by a letter or a line | Shift+arrow keys |
| Extend the text selection by a word | Ctrl+Shift+Left, Ctrl+Shift+Right |
| Extend the text selection to the end of the line, of the document | Shift+Home or End, Ctrl+Shift+Home or End |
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

Shortcuts can be changed in the `[keys]` table of the settings file. Use
`~/.config/Apochromatic.toml`, `%APPDATA%\Apochromatic\Apochromatic.toml` on Windows, or
`~/Library/Application Support/Apochromatic/Apochromatic.toml` on macOS. There is no
place for them in the Settings dialog. Each entry
names an action and gives it one shortcut, a list of them, or an empty
list for none. The action's default shortcuts no longer apply, and a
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
`Left`, `Right` and `F1` to `F12`. The available actions include
open, close-window, quit, settings, print, full-screen, slideshow,
copy, paste, select-all, find, find-next, find-previous, zoom-in,
zoom-out, actual-size, zoom-to-fit, hide-sidebar, thumbnails, contents,
notes, bookmarks, markup, comment, copy-marks, bookmark, go-to-page, rotate-left,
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
language. See [docs/TRANSLATING.md](TRANSLATING.md) to add one.

## About the project

Apochromatic builds on [prev by Scramble Tools](https://github.com/scrambletools/prev/commit/5538135). It keeps its own settings, bookmarks, signatures, and version history. The fork removes the assistant, model services, API key setup, and external agent control.

The markup tools adapt [Rough Notation](https://github.com/rough-stuff/rough-notation) to native Rust, and text selection adapts [textglide](https://github.com/exezbcz/textglide). See [third-party notices](THIRD-PARTY.md) for sources and licenses.
