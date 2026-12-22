# ADR 0005: Books, Apple files, PostScript, scans and datasets

Date: 2026-12-21. Status: accepted.

## Decision

Every format is shown by one of the windows there are already: pages in the
PDF window, rows in the sheet window, text in the text window. A new format is
a reader that makes pages or rows. It gets zoom, search, copying, printing and
export from the window, and no controls of its own.

## How each format is read

| Format | Reader | Shown as |
|---|---|---|
| EPUB, MOBI, AZW, FB2 | MuPDF's own, already part of the app | Pages |
| HTML | MuPDF's own, without scripts or the network | Pages, or its source |
| Pages, Keynote | Ours, onto the page canvas of `apochromatic-office` | Pages |
| Numbers | Ours, as a sheet of `apochromatic-sheet` | Rows |
| RTF | Ours, into the Word document model of `apochromatic-office` | Pages |
| PostScript, EPS | `stet` (MIT or Apache-2.0) | Pages |
| DjVu | `djvu-rs` (MIT) | Pages |
| DVI | Ours | Pages |
| Parquet | Ours, by column chunk and page | Rows |
| XLS, XLSB | Ours, through the reader of `.xlsx` | Rows |
| SPSS, Stata | Ours | Rows |
| reStructuredText, AsciiDoc | Parsers to the text window's own blocks | Text |
| TeX | The source, with its headings as an outline | Text |

## Options considered

| Option | Outcome |
|---|---|
| Readers that feed the windows there are | Chosen |
| A web view (WebView2 through `wry`) for HTML, books and Apple files | Rejected: a browser process of 100 MB or more for each window, slow to start, runs the file's scripts, and has its own search, zoom and printing |
| JavaScript viewers (`iwork-viewer`, `rtf.js`, `foliate-js`, `dvi2html`) | Not as code: each needs a browser. They are references for the formats |
| A library for every format | Only where it does more than we could: a PostScript interpreter and the DjVu decoders |
| The `parquet` crate | Rejected after a trial: it decodes a column chunk up to the row wanted, 36 to 67 ms for a jump where ours takes 9 to 23, and adds 3.4 MB and a C library |
| Running TeX | Rejected: a document needs its packages and fonts, hundreds of megabytes, and a library that covers part of them shows most documents wrong |

## Targets

| | Target |
|---|---|
| First page or first rows | 50 ms; 150 ms for PostScript, whose pages are programs |
| Everything after that | In the background, without holding up scrolling |
| Size of the installer | At most 10 MB more for all of them |

## Consequences

- All of these are view only, and the app never becomes the default for them
  unasked.
- Files may come from anywhere. A reader may fail on a damaged one, but not
  panic, hang, use memory without limit, run what is in it, or reach the
  network.
- A book has no pages of its own. It is laid out for a fixed page size, and
  the place in it is kept when that changes.
- The app says so when it shows a part of a document only.
