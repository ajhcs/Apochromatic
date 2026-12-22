<p align="center">
  <img src="data/icons/hicolor/256x256/apps/io.github.ajhcs.Apochromatic.png" width="88" alt="">
</p>

<h1 align="center">Apochromatic</h1>

<p align="center"><strong>Universal File Viewer</strong><br>Open and view all files, instantly, in one app.</p>

That’s our vision for Apochromatic, a native Rust app for **Windows, Linux, and macOS**. Beautiful, thoughtful design that keeps your file in focus. No fluff.

**We’re looking for contributors.** Our two priorities are [more file formats](#what-opens-today) and [extreme speed](#contribute).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/apochromatic-dark.png">
  <img alt="A PDF with handwritten marks under a flat, compact markup toolbar" src="docs/screenshots/apochromatic-light.png" width="100%">
</picture>

One app and one set of tools, whatever the file. A slide deck, a spreadsheet with millions of rows, a camera RAW and a novel open the same way, and you find everything in the same place.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/formats-dark.png">
  <img alt="A slide deck, a Word report, a spreadsheet and a photo, each in its own window with the same toolbar" src="docs/screenshots/formats-light.png" width="100%">
</picture>

## What opens today

More than 140 file extensions, read by the app itself. No Office, no browser engine and no converter runs in the background.

| Kind | Formats | What you can do |
| --- | --- | --- |
| **PDF** | `pdf` | View, search, mark up, sign, redact, arrange pages, export |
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

<!-- speed -->

## Design

- **Your file is the only loud thing on screen.** Flat bars, neutral greys, one thin line. Buttons, menus and panels change in a single frame and never animate.
- **Our own icons.** About 100, drawn for this app on one grid with one stroke.
- **Same tools, same place.** Zoom sits in the middle and export on the right, for a deck as for a photo.
- **Light on your computer.** An idle window draws nothing. On Windows, the start window does not use the graphics card at all.
- **Yours to read in.** Light and dark themes, right-to-left layouts, keyboard shortcuts and 38 languages.

## Try it

[Build Apochromatic](docs/BUILDING.md) for your platform. Drop a file into the window or choose **Try markup** to experiment on a sample PDF. You can annotate and sign PDFs, crop and convert images, and edit Markdown and text.

PDF and image edits can save in place. Use a copy to keep your original unchanged.

## Contribute

- **Open one more format.** Start with [file detection](crates/prev/src/filetype.rs). Add a small, shareable test case and show how the viewer handles a damaged file.
- **Make a file open faster.** Measure the time from opening a file to seeing its first page or image. Include the file size, hardware, and before-and-after timings. Report cold starts separately from repeat opens. See [how we measure previews](docs/PREVIEW-PERFORMANCE.md).
- **Refine the experience.** Try a file on your platform. Pay attention to keyboard navigation, small windows, and light and dark themes. [Translation help](docs/TRANSLATING.md) is welcome too.

[Open a pull request](https://github.com/ajhcs/Apochromatic/compare) with one focused change and a short test summary.

[User guide](docs/GUIDE.md) · [Keyboard shortcuts](docs/GUIDE.md#keyboard-shortcuts) · [Format research](docs/FORMAT-RESEARCH.md)

Apochromatic is an independent fork of [prev](https://github.com/scrambletools/prev) by Scramble Tools. [AGPL-3.0-or-later](LICENSE) · [Third-party notices](docs/THIRD-PARTY.md)
