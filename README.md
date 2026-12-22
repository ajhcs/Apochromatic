<p align="center">
  <img src="data/icons/hicolor/256x256/apps/io.github.ajhcs.Apochromatic.png" width="88" alt="">
</p>

<h1 align="center">Apochromatic</h1>

<p align="center"><strong>Open and view all files, instantly, in one app.</strong></p>

That’s our vision for Apochromatic, a native Rust viewer for **Windows, Linux, and macOS**. Beautiful, thoughtful design that keeps your file in focus. No fluff.

**We’re looking for contributors.** Our two priorities are [more file formats](#what-opens-today) and [extreme speed](#contribute).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/apochromatic-dark.png">
  <img alt="Apochromatic showing a PDF with handwritten marks and a compact markup toolbar" src="docs/screenshots/apochromatic-light.png" width="100%">
</picture>

## What opens today

| Kind | Formats |
| --- | --- |
| Documents | PDF, Markdown, reStructuredText, AsciiDoc, TeX source, UTF-8 text |
| Books and web pages | EPUB, MOBI and Kindle (`.mobi`, `.azw`, `.azw3`), FictionBook (`.fb2`), HTML, view only (HTML source can be edited) |
| Presentations | PowerPoint (`.pptx`, `.pptm`, `.ppsx`, `.ppsm`, `.potx`, `.potm`) and Keynote (`.key`), view only |
| Text documents | Word (`.docx`, `.docm`, `.dotx`, `.dotm`) and Pages (`.pages`), view only |
| DjVu | `.djvu`, `.djv`, view only |
| PostScript | `.ps`, `.eps`, view only |
| TeX output | `.dvi`, view only |
| Spreadsheets | Excel (`.xlsx`, `.xlsm`, `.xltx`, `.xltm`, `.xlsb`, `.xls`), delimited text (`.csv`, `.tsv`), Parquet, SPSS (`.sav`, `.zsav`, `.por`), Stata (`.dta`) and Numbers (`.numbers`), view only |
| Images | JPEG, PNG, GIF, WebP, HEIC, AVIF, TIFF, BMP, SVG, ICO, TGA, PNM, QOI, JPEG 2000, JPEG XL, Farbfeld |
| Photography and design | Camera RAW, OpenEXR, Radiance HDR, Photoshop PSD |
| Comics and diagrams | CBZ, Mermaid |
| Medical images | Single-frame DICOM Part 10 previews |

Support varies by format. See [preview limits and export behavior](docs/GUIDE.md#preview-formats).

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
