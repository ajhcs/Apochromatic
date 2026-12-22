# ADR 0002: Presentations

Date: 2026-12-21. Status: accepted.

## Decision

Read PowerPoint files with a renderer of our own, `apochromatic-office`, that turns
each slide into a one page PDF in memory when it is first shown. The PDF
viewer displays it. Presentations are view only; the file is never written.

## Options considered

| Option | Outcome |
|---|---|
| Own renderer to PDF pages | Chosen |
| MuPDF's Office reader | Rejected: keeps the text only, without positions, shapes or backgrounds |
| LibreOffice or PowerPoint in the background | Rejected: seconds to start, converts the whole deck before the first slide, and must be installed |
| Drawing slides straight to the screen | Rejected: search, selection, links, printing and export would each need a second version |

## Reasons

- Opening reads the list of slides only, so the time to the first slide does
  not depend on how many follow.
- JPEG and most PNG data go into the page undecoded. MuPDF decodes them when
  they are drawn, and a JPEG at reduced size.
- Thumbnails, zoom, search, copying text, links, printing and export come
  from the PDF viewer.
- Fonts are looked up in an index kept between runs (`apochromatic-fonts`), in this
  order: fonts inside the deck, installed ones, one with the same metrics,
  one of the same kind. Text with characters a font lacks takes another font
  for those. PDFs that name fonts without embedding them use the same index.

## Consequences

- Fidelity is ours to keep. Compare changes with another renderer on real
  decks.
- Effects PDF cannot express, such as blur, are approximated. Animations,
  transitions, audio and video are not shown.
- `apochromatic-office` knows nothing of MuPDF or the interface and can be tested
  alone.
