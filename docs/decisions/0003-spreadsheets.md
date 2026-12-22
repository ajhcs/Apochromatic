# ADR 0003: Spreadsheets and delimited text

Date: 2026-12-21. Status: accepted.

## Decision

Read CSV, TSV and Excel files with an engine of our own, `apochromatic-sheet`, and
show them in a grid drawn by the app. The file stays on disk: the engine keeps
a small map of where rows are, and reads the rows on screen when they are
needed. Sheets are view only.

## Options considered

| Option | Outcome |
|---|---|
| Own engine with a sparse map of the file | Chosen |
| The text editor, as before | Rejected: 1.75 GB of memory for a 6 MB CSV, and larger files refused |
| Reading the whole file into cells (`calamine`, `csv`) | Rejected: time and memory grow with the file. May serve old formats (XLS, XLSB, ODS) later |
| Memory mapping | Rejected: needs `unsafe`, and a file cut short while open ends the program |
| Pages as PDF, as for presentations | Rejected: a sheet has no pages, and a million rows would make tens of thousands |

## Reasons

- The first rows come from the first 64 KB, so opening does not depend on the
  size of the file.
- Delimited text: the map is one position for every 1,024 rows, 16 bytes each.
  Threads scan separate parts of the file at once. A part does not know if it
  begins inside a quoted field, so it is scanned from both states and the right
  result is chosen when the parts are joined. The count is exact. A prototype
  mapped 26 million rows (1.6 GB, already in the system's file cache) in 0.7
  seconds.
- Excel: a sheet is one compressed stream, which can only be read from its
  start. The first pass saves the decompressor's state every few megabytes, so
  later reads, searches and sorts begin at the nearest one, several at a time.
  Shared strings are read as far as the rows on screen need, then the rest.
- Reading never happens on the interface thread. The grid draws what it has
  and asks for the rest; only the newest request is answered.

## Targets

On a desktop computer, with the file in the system's cache:

| | Target |
|---|---|
| First rows of any file | 10 ms for CSV, 50 ms for Excel |
| Map of a CSV | 2 GB/s |
| Jump to any row | 5 ms for CSV, 30 ms for Excel |
| Memory the engine adds | 16 MB for any CSV, 64 MB for a workbook with a million rows |
| Scrolling | A frame every 8 ms, with no work that depends on the file's size |

Half the cores are used, at most eight, and one when there are only two.

## Consequences

- A position in a sheet is a row and an offset within it, never a distance in
  pixels: `f32` cannot tell apart the pixels of a million rows.
- Until the map is finished the number of rows is an estimate, and is shown
  as one.
- Text files are still editable: the grid offers to open the file as text,
  within the text editor's limit.
- Formulas are shown with the result stored in the file and never computed.
- Table styles, conditional formatting, charts and pictures are not drawn. The
  window says which of them a sheet has.

## Column widths

A value is never shown as `###`. A column is widened for the numbers and dates
that are read, up to a cap, unless a person has set its width. Columns on
screen change only while the view rests, so nothing moves under the pointer.
What still does not fit ends in an ellipsis.

## Drawing without a graphics card

The software renderer redraws each changed region by walking everything in the
window. A scrolled grid made dozens of regions, and a frame took 290 ms. The
grid therefore marks its whole area as one region when it changes. It relies on
content that stays inside its cell, because that renderer does not clip text
that lies partly under a frozen row: the text is shortened before it is drawn,
and frozen parts are painted over what slides under them.

## Export and copying

Export writes the open sheet as CSV, 128 rows at a time, to a file beside the
target that takes its name at the end. Copying stops at a million cells or 64
MB and says so.

## Printing

Not built. It would take:

- Dividing the used cells into pages: paper, margins, scaling to a width, page
  breaks, repeated header rows and columns, and the print area. Excel files
  state all of these; the engine does not read them yet.
- Row heights for wrapped text that was never on screen.
- Writing pages as PDF, a few at a time, with the fonts embedded, so that the
  existing print dialog can take them. The grid draws with the interface's
  renderer, which has no pages.
- A limit with a clear message: a million rows are about 20,000 pages.
