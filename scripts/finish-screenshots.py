#!/usr/bin/env python3
"""Turns the app's test pictures into the ones in docs/screenshots.

  python scripts/make-samples.py NIGHT
  python scripts/make-guide-samples.py GARDEN
  APOCHROMATIC_SAMPLES=NIGHT APOCHROMATIC_PREVIEWS=A \\
    cargo test --bin Apochromatic sample_previews -- --ignored
  APOCHROMATIC_SAMPLES=GARDEN APOCHROMATIC_PREVIEWS=B \\
    cargo test --bin Apochromatic guide_previews -- --ignored
  python scripts/finish-screenshots.py A B

NIGHT, GARDEN, A and B are folders outside the repository, given as full
paths. It names the README's pictures, puts four windows side by side for
one of them, and stores all of them small. It needs Pillow.
"""

import sys
from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parents[1] / "docs/screenshots"
NAMES = {
    "apochromatic": "apochromatic",
    "start": "start",
    "Night under the stars": "slides",
    "Field report": "document",
    "Observing log": "spreadsheet",
    "Comet Hill": "photo",
    "A Night Under the Stars": "book",
    "Observing list": "markdown",
}
FOUR = ["Night under the stars", "Field report", "Observing log", "Comet Hill"]
# Past this many bytes, a picture is kept in 256 colors, and past the second
# number made smaller too, which only the photo needs.
LARGE, LARGEST = 300_000, 580_000


def limited(image):
    """The picture in 256 colors: those of the controls and text as they
    are, and the rest shared out over the photo's many shades. The photo has
    grain of its own, so its shades need no dithering."""
    counts = image.getcolors(image.width * image.height)
    ordered = [color for _, color in sorted(counts, reverse=True)]
    common = [color for color in ordered if max(color) - min(color) < 3][:36] + ordered[:12]
    rest = Image.new("RGB", (len(counts), 1))
    rest.putdata([color for _, color in counts])
    shades = rest.quantize(208, Image.Quantize.MEDIANCUT, kmeans=3).getpalette()[: 208 * 3]
    palette = Image.new("P", (1, 1))
    palette.putpalette([part for color in common for part in color] + shades)
    return image.quantize(palette=palette, dither=Image.Dither.NONE)


def store(image, path):
    image = image.convert("RGB")
    image.save(path, optimize=True)
    if path.stat().st_size > LARGE:
        limited(image).save(path, optimize=True)
    if path.stat().st_size > LARGEST:
        size = (image.width * 3 // 4, image.height * 3 // 4)
        image = image.resize(size, Image.LANCZOS)
        limited(image).save(path, optimize=True)
    print(f"{path.stat().st_size // 1000:4} KB {image.width}x{image.height} {path.relative_to(OUT)}")


def rounded(size, radius):
    """A smooth mask with rounded corners."""
    mask = Image.new("L", (size[0] * 4, size[1] * 4))
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, mask.width - 1, mask.height - 1], radius * 4, fill=255)
    return mask.resize(size, Image.LANCZOS)


def four(folder, theme):
    """Four windows on a plain ground, each with a hairline around it."""
    ground, line = ("#f4f4f4", "#dedede") if theme == "light" else ("#0d0d0d", "#363636")
    windows = [Image.open(folder / f"{name} small-{theme}.png").convert("RGB") for name in FOUR]
    width, height = windows[0].size
    gap = 20
    sheet = Image.new("RGB", (width * 2 + gap * 3, height * 2 + gap * 3), ground)
    for index, window in enumerate(windows):
        x, y = gap + index % 2 * (width + gap), gap + index // 2 * (height + gap)
        edge = (width + 4, height + 4)
        sheet.paste(Image.new("RGB", edge, line), (x - 2, y - 2), rounded(edge, 26))
        sheet.paste(window, (x, y), rounded(window.size, 24))
    return sheet


def main():
    night, garden = Path(sys.argv[1]), Path(sys.argv[2])
    for theme in ("light", "dark"):
        for name, short in NAMES.items():
            store(Image.open(night / f"{name}-{theme}.png"), OUT / f"{short}-{theme}.png")
        store(four(night, theme), OUT / f"formats-{theme}.png")
    for path in sorted(garden.rglob("*.png")):
        store(Image.open(path), OUT / path.relative_to(garden))


if __name__ == "__main__":
    main()
