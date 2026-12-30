<p align="center">
  <img src="data/icons/hicolor/256x256/apps/io.github.ajhcs.Apochromatic.png" width="88" alt="">
</p>

<h1 align="center">Apochromatic</h1>

<p align="center"><strong>Universal File Viewer</strong><br>Open and view all files, instantly, in one app.</p>

Apochromatic is a native Rust app for **Windows, Linux, and macOS**. Our goal is to open any file, instantly, in one app.

Files come in hundreds of formats, and each one asks for a different app with its own layout and tools. Most of the time, people only want to look. More and more, software and AI agents do the editing, while people read, check, and approve. So a viewer should be the simplest thing on the computer: fast, light, private, and faithful to the original. Your files are read on your computer and are never uploaded.

**We’re looking for contributors.** Our two priorities are [more file formats](#what-opens-today) and [extreme speed](#contribute).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/apochromatic-dark.png">
  <img alt="A PDF with handwritten marks under a flat, compact markup toolbar" src="docs/screenshots/apochromatic-light.png" width="100%">
</picture>

One app and one set of tools, whatever the file. A slide deck, a CSV with millions of rows, a camera RAW and a novel open the same way, and you find everything in the same place.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/formats-dark.png">
  <img alt="A slide deck, a Word report, a spreadsheet and a photo, each in its own window with the same toolbar" src="docs/screenshots/formats-light.png" width="100%">
</picture>

## Review a PDF in 2.9

Open a PDF or choose **Try markup** to practice on a sample. Select a passage and press **Ctrl+Alt+M** to comment on the exact words, even across pages. For a diagram, choose **Comment** first, then click to drop a pin or drag a box around the part you mean.

Before your first comment, choose where it goes.

| Choose | What happens when you save |
| --- | --- |
| **Local file** | The PDF stays unchanged. Reopen it at the same path on this computer to see your comments. Printing or sharing the PDF leaves them out. |
| **In the PDF** | The note becomes a standard annotation in the original PDF. It travels with the file. |

Press **Ctrl+Enter** to save or **Escape** to cancel. Drawing and highlighting still edit the PDF directly. Double-click a mark to add a note when you want one.

**Copy marks** (**Ctrl+Shift+M**) copies a numbered list of page references, marked passages and notes, ready to paste into a message or a prompt. It includes local comments, so check the list before sharing. Nothing is sent automatically. [Learn how comments are stored](docs/GUIDE.md#where-local-comments-live).

## What opens today

More than 140 file extensions, read by the app itself. No Office, no browser engine and no converter runs in the background.

| Kind | Formats | What you can do |
| --- | --- | --- |
| **PDF** | `pdf` | View, search, [comment locally or in the PDF](docs/GUIDE.md#comment-on-a-pdf), mark up, sign, redact, arrange pages, export |
| **Presentations** | PowerPoint `pptx` `pptm` `ppsx` `ppsm` `potx` `potm`<br>Keynote `key` | View, search, print, export |
| **Documents** | Word `docx` `docm` `dotx` `dotm`<br>Pages `pages` | View, search, print, export |
| **Spreadsheets** | Excel `xlsx` `xlsm` `xltx` `xltm` `xlsb` `xls`<br>Numbers `numbers`<br>Delimited text `csv` `tsv` `tab` | View, search, export as CSV |
| **Datasets** | Parquet `parquet`<br>SPSS `sav` `zsav` `por`<br>Stata `dta` | View, search, export as CSV |
| **Books and comics** | EPUB `epub`<br>Kindle and MOBI `mobi` `azw` `azw3` `prc`<br>FictionBook `fb2`<br>Comics `cbz` | Read and export; search in books |
| **Web pages** | `html` `htm` `xhtml` | Read as pages, or edit the source |
| **Print and scans** | PostScript `ps` `eps` `epsf`<br>DjVu `djvu` `djv`<br>TeX output `dvi` | View, search, print, export |
| **Markup languages** | Markdown `md` `markdown`<br>reStructuredText `rst`<br>AsciiDoc `adoc` `asciidoc`<br>TeX `tex` `ltx` | Formatted view and source editor; TeX as source |
| **Diagrams and vectors** | SVG `svg` `svgz`<br>Mermaid `mmd` `mermaid` | View, export |
| **Images** | `png` `jpg` `jpeg` `jpe` `jfif` `gif` `webp` `heic` `heif` `avif` `tif` `tiff` `bmp` `ico` `tga` `pnm` `pbm` `pgm` `ppm` `qoi` `ff` `jp2` `jxl` | View, crop, adjust, mark up, convert |
| **Design and HDR** | Photoshop `psd`<br>OpenEXR `exr`<br>Radiance `hdr` | View, convert |
| **Camera RAW** | `3fr` `arw` `cr2` `cr3` `crw` `dcr` `dng` `erf` `iiq` `kdc` `mef` `mos` `mrw` `nef` `nrw` `orf` `pef` `raf` `rw2` `rwl` `sr2` `srf` `srw` `x3f` | View, adjust, convert |
| **Medical images** | Single-frame DICOM `dcm` `dicom` | View. Not for diagnosis |
| **Text and code** | `txt` `text` `log` `conf` `cfg` `ini` `toml` `yaml` `yml` `json` `xml` `css` `js` `ts` `rs` `py` `rb` `go` `c` `h` `cpp` `hpp` `java` `kt` `swift` `sh` `bash` `zsh` `fish` `ps1` `bat` `sql` `lua` `org`, and other plain text | Edit, with Vim motions if you like |

Office, Apple, book and data files are view only and are never written to. Older Word and PowerPoint files (`doc`, `ppt`), RTF, OpenDocument and password-protected files do not open yet. Support varies by format: see [what each one shows](docs/GUIDE.md#preview-formats).

## Speed

In a [Linux comparison with 2.8.0](experiments/ledger/review-candidate-281.d2a3811eaea4.json), peak memory during 600 Page Downs in a 1,243-page PDF fell from **273 to 96 MiB**. Across 15 files, median memory after opening fell from **54 to 45 MiB**. These measurements used a development build on a virtual display.

The earlier Windows 11 measurements below show the time until a file is sharp on screen, in milliseconds. Medians of 8 and 10 runs.

| File | Opened from the start window | Opened by starting the app |
|---|---:|---:|
| Small PDF | 107 | 163 |
| PDF with 1,243 pages | 68 | 102 |
| Word document | 65 | 204 |
| PowerPoint deck | 155 | 220 |
| Excel workbook | 73 | 178 |
| Photo | 67 | 122 |

- **Large files.** A 45-megapixel JPEG has its first picture after 41 ms of decoding. The first rows of a 1.6 GB CSV come from its first 64 KB, and all 26 million rows can be scrolled after 0.7 s.
- **Camera RAW.** The camera's own picture shows first: 31 ms for a Canon CR2, 33 ms for a Nikon NEF.
- **Memory.** On Windows the start window takes 3 to 5 MB, as Task Manager counts it, whatever its size, and the app in the tray 2 to 5. A start window that stays open after documents were closed keeps 10 to 16 MB. A document you only look at takes 6 to 80 MB. If drawing it proves slow, the graphics card helps, and its driver adds 75 to 100 until that window closes.

The laptop has an i9-14900HX and an RTX 4070, so other computers will differ. [How we measure, and what is still slow](docs/PREVIEW-PERFORMANCE.md#launch-to-first-picture).

## Design

- **Your file is the only loud thing on screen.** Flat bars, neutral greys, one thin line. Buttons, menus and panels change in a single frame and never animate.
- **Our own icons.** About 100, drawn for this app on one grid with one stroke.
- **Same tools, same place.** Zoom sits in the middle and export on the right, for a deck as for a photo.
- **Light on your computer.** An idle window draws nothing. On Windows, the start window does not use the graphics card at all, and a document only when drawing it without one proves slow.
- **Yours to read in.** Light and dark themes, right-to-left layouts, keyboard shortcuts and 38 languages.

## Install

Get the file for your computer from the [latest release](https://github.com/ajhcs/Apochromatic/releases/latest).

| System | File |
| --- | --- |
| **Windows** 10 and 11 | `x64.msi`, or `arm64.msi` for ARM. The `windows.zip` files run without installing |
| **Linux** | `.deb`, `.rpm`, `.AppImage`, `.flatpak` or `.tar.gz`, for x86_64 and ARM64. RISC-V has no AppImage or Flatpak |

The files are not signed yet, so Windows warns about an unknown publisher the first time: choose **More info**, then **Run anyway**. `SHA256SUMS` in the release has the checksums.

There is no download for **macOS** yet. [Build it yourself](docs/BUILDING.md#macos) there, or on any system.

Drop a file into the window or choose **Try markup** to experiment on a sample PDF. You can annotate and sign PDFs, crop and convert images, and edit Markdown and text.

PDF, image and text edits normally save in place a moment after you stop. Keep your own copy of important files. If another app changes a PDF while you edit it, choose **Save a Copy** to [keep both versions](docs/GUIDE.md#if-a-pdf-cannot-be-saved).

## Built on

Apochromatic stands on the work of many open source projects. These are the main ones, and what each one does here.

| Project | How we use it |
| --- | --- |
| [iced](https://iced.rs) | The interface. Five of its crates are changed copies |
| [scramble-ui](https://github.com/scrambletools/scramble-ui) | Controls and desktop integration, in a changed copy with our own look and icons |
| [winit](https://github.com/rust-windowing/winit), [smithay-clipboard](https://github.com/Smithay/smithay-clipboard) | Windows, input and the Wayland clipboard, in changed copies |
| [wgpu](https://wgpu.rs), [tiny-skia](https://github.com/linebender/tiny-skia) | Drawing on the graphics card, and without it |
| [cosmic-text](https://github.com/pop-os/cosmic-text), [rustybuzz](https://github.com/harfbuzz/rustybuzz) | Text in the interface, and text in Office files |
| [MuPDF](https://mupdf.com) | PDFs, books, web pages and JPEG 2000. It also draws the pages of the other documents |
| [stet](https://github.com/AndyCappDev/stet), [djvu-rs](https://github.com/matyushkin/djvu-rs) | PostScript, and DjVu |
| [image](https://github.com/image-rs/image), [jxl-oxide](https://github.com/tirr-c/jxl-oxide) | Most image formats, and JPEG XL |
| [libheif](https://github.com/strukturag/libheif), [libde265](https://github.com/strukturag/libde265), [aom](https://aomedia.googlesource.com/aom) | HEIC and AVIF, as separate libraries loaded when needed |
| [rawler](https://github.com/dnglab/dnglab), [DICOM-rs](https://github.com/Enet4/dicom-rs) | Camera RAW, and medical images |
| [resvg](https://github.com/linebender/resvg), [mermaid-rs-renderer](https://github.com/1jehuang/mermaid-rs-renderer) | SVG, and Mermaid diagrams |
| [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark), [syntect](https://github.com/trishume/syntect) | Markdown, and the colors of code |
| [Rough Notation](https://github.com/rough-stuff/rough-notation) | The hand-drawn marks, adapted to Rust |
| [textglide](https://github.com/exezbcz/textglide) | Text selection in documents, adapted to Rust |
| [Fluent](https://projectfluent.org) | Translations |
| [Roboto Flex](https://github.com/googlefonts/roboto-flex) | The typeface of the interface |

The readers for Word, PowerPoint, Excel, Pages, Keynote, Numbers and data files are our own. What we changed in each copy is in [vendor/PATCHES.md](vendor/PATCHES.md).

Apochromatic began as a fork of [prev](https://github.com/scrambletools/prev) by Scramble Tools and still builds on that work. We are grateful for it. The [credits](docs/CREDITS.md) name every project we use.

## Contribute

[Check past experiments or propose a new one](experiments/README.md). Record what changed in opening time, format support and resource use, including unsuccessful trials.

- **Open one more format.** Start with [file detection](crates/apochromatic/src/filetype.rs). Add a small, shareable test case and show how the viewer handles a damaged file.
- **Make a file open faster.** Measure the time from opening a file to seeing its first page or image. Include the file size, hardware, and before-and-after timings. Report cold starts separately from repeat opens. See [how we measure previews](docs/PREVIEW-PERFORMANCE.md).
- **Refine the experience.** Try a file on your platform. Pay attention to keyboard navigation, small windows, and light and dark themes. [Translation help](docs/TRANSLATING.md) is welcome too.

[Open a pull request](https://github.com/ajhcs/Apochromatic/compare) with one focused change and a short test summary.

[User guide](docs/GUIDE.md) · [Keyboard shortcuts](docs/GUIDE.md#keyboard-shortcuts) · [Format research](docs/FORMAT-RESEARCH.md) · [Credits](docs/CREDITS.md)

[AGPL-3.0-or-later](LICENSE) · [Third-party notices](docs/THIRD-PARTY.md)
