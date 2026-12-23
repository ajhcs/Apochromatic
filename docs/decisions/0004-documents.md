# ADR 0004: Word documents

Date: 2026-12-21. Status: accepted.

## Decision

Read Word files (`.docx`, `.docm`, `.dotx`) with `apochromatic-office`, the renderer
that shows presentations. It lays the text out into pages and turns each page
into a one page PDF when it is shown. Documents are view only.

## Options considered

| Option | Outcome |
|---|---|
| Own page layout on the presentation renderer | Chosen |
| F-Office as a library (MIT) | Not as a dependency: about 450,000 lines for layout alone, tests included, with its own fonts, PDF writer and rasterizer beside ours. Used to compare results and speed, and its recorded Word rules are a source |
| MuPDF's Office reader | Rejected: keeps the text only |
| Converting to HTML or Markdown | Rejected: loses pages, headers, columns and floating pictures |

## Reasons

- Text shaping, fonts, pictures, shapes, charts, SmartArt and tables exist for
  presentations already. Word adds styles, numbering, sections, headers and
  footers, notes, columns, fields and text flowing around objects.
- Zoom, search, copying text, links, printing and export come from the PDF
  viewer.
- The first page needs only the start of the text, so it does not wait for the
  rest. Layout goes on in the background and notes where each page begins, so
  a page can be made again without keeping it.

## Targets

| | Target |
|---|---|
| First page of any document | 50 ms |
| Layout after that | 500 pages a second |
| Memory for a 1,000 page document | 64 MB above the viewer's own |

## Consequences

- The number of pages grows while the layout runs. The viewer must accept
  that. The count the file states is shown until then, marked as an estimate.
- Word's line height comes from the font, PowerPoint's from the size alone, so
  the text layout takes that rule from the caller.
- Page breaks may differ from Word's. Compare them on real documents.
