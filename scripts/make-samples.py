#!/usr/bin/env python3
"""Makes the files shown in the README's pictures: a deck, a report, a
workbook, a photo, a book and a note, all about "a night under the stars".

  python scripts/make-samples.py OUT

Everything is made here: the photo is computed, and the people, places and
readings are invented. It needs numpy, Pillow, python-pptx, python-docx and
openpyxl. The test `sample_previews` takes the pictures.
"""

import datetime
import random
import sys
import zipfile
from io import BytesIO
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

INK, VIOLET, BLUE, ORANGE, PINK, MIST = "17194A", "5B45D6", "2C6FE0", "F26B43", "D0306F", "EEECFB"
SERIF, SANS = "Georgia", "Segoe UI"
CLUB = "Comet Hill Observing Club"
FONTS = Path(__file__).resolve().parents[1] / "crates/apochromatic/assets"


# The photo


def noise(rng, height, width, cells, octaves=5):
    """Smooth noise from 0 to 1, `cells` bumps across."""
    total, weight, weights = np.zeros((height, width)), 1.0, 0.0
    for octave in range(octaves):
        across = cells * 2**octave
        grid = rng.random((max(2, across * height // width) + 1, across + 1))
        bumps = Image.fromarray(grid.astype(np.float32)).resize((width, height), Image.BICUBIC)
        total += weight * np.asarray(bumps)
        weights += weight
        weight *= 0.5
    return np.clip(total / weights, 0, 1)


def night(width=2400, height=1600):
    """A lake among mountains under the Milky Way, with a lit tent."""
    rng = np.random.default_rng(12)
    shore = int(height * 0.76)
    y, x = np.mgrid[0:shore, 0:width].astype(np.float32)
    down, across = y / shore, x / width

    # The sky, from deep blue to the last light over the mountains.
    stops = [0, 0.35, 0.62, 0.8, 1]
    colors = [(7, 10, 32), (18, 27, 72), (52, 56, 120), (150, 92, 130), (244, 160, 118)]
    sky = np.stack([np.interp(down, stops, [c[i] for c in colors]) for i in range(3)], -1)
    sky *= (1 - 0.3 * np.abs(across - 0.58) * down)[..., None]

    # The Milky Way: a slanting band, with dust along its middle.
    clouds, dust = noise(rng, shore, width, 7), noise(rng, shore, width, 11)
    along = across * 0.8 + down * 0.62 - 0.76 + (clouds - 0.5) * 0.10
    band = np.exp(-((along / 0.13) ** 2)) * np.clip(1.15 - 1.2 * down, 0, 1)
    lane = np.exp(-(((along + 0.01) / 0.035) ** 2)) * np.clip(dust * 2.4 - 0.7, 0, 1)
    sky += (band * (0.35 + 1.1 * clouds) * (1 - 0.75 * lane))[..., None] * np.array([112, 104, 150])
    sky += (band**3 * clouds * (1 - 0.8 * lane))[..., None] * np.array([96, 62, 46])

    # Stars, more of them in the band; the bright ones have a soft halo.
    tints = np.array([[205, 218, 255], [255, 250, 240], [255, 222, 188]]) / 255
    stars = np.zeros((shore, width, 3), np.float32)
    sy, sx = rng.integers(0, shore, 15000), rng.integers(0, width, 15000)
    keep = rng.random(len(sy)) < 0.25 + 0.9 * band[sy, sx]
    sy, sx = sy[keep], sx[keep]
    light = 50 + 200 * rng.random(len(sy)) ** 5
    np.add.at(stars, (sy, sx), light[:, None] * tints[rng.integers(0, 3, len(sy))])
    bright = np.zeros_like(stars)
    for index in range(620):
        cy, cx = int(rng.integers(8, shore * 0.7)), int(rng.integers(8, width - 8))
        size, light = (3, rng.uniform(150, 255)) if index < 22 else (2, 15 + 170 * rng.random() ** 2.5)
        bright[cy : cy + size, cx : cx + size] += light * tints[rng.integers(3)]
    bright = Image.fromarray(np.clip(bright, 0, 255).astype(np.uint8))
    for blur, strength in ((0.7, 1.6), (5, 3)):
        stars += strength * np.asarray(bright.filter(ImageFilter.GaussianBlur(blur)))
    sky += stars * np.clip(1.25 - 1.2 * down, 0, 1)[..., None]

    # Mountains, each nearer range darker and sharper.
    for base, tall, cells, color in (
        (0.80, 0.150, 5, (112, 80, 130)),
        (0.87, 0.120, 7, (62, 54, 104)),
        (0.95, 0.085, 11, (28, 32, 68)),
    ):
        ridge = noise(rng, 4, width, cells, 7)[1]
        top = (base - tall * 2.1 * (ridge - 0.38)) * shore
        edge = np.clip(y - top + 0.5, 0, 1)[..., None]
        mist = 0.25 * np.clip((y - top) / (shore * 0.16), 0, 1)[..., None]
        slope = np.array(color) * (1 - mist) + np.array([120, 84, 110]) * mist
        sky = sky * (1 - edge) + slope * edge

    # The lake mirrors it all, darker, and broken by ripples.
    rows = height - shore
    ripple = noise(rng, rows, width, 26, 3) - 0.5
    ry, rx = np.mgrid[0:rows, 0:width]
    from_y = np.clip(shore - 1 - ry * 1.7 + ripple * (4 + ry * 0.10), 0, shore - 1).astype(int)
    from_x = np.clip(rx + ripple * (3 + ry * 0.05), 0, width - 1).astype(int)
    lake = sky[from_y, from_x] * np.linspace(0.8, 0.42, rows)[:, None, None] + np.array([4, 7, 18])
    image = Image.fromarray(np.clip(np.concatenate([sky, lake]), 0, 255).astype(np.uint8))

    # The near bank, its pines and the tent, drawn twice as large for clean edges.
    front = Image.new("RGBA", (width * 2, height * 2))
    pen = ImageDraw.Draw(front)
    dark = (7, 10, 24, 255)
    bank = noise(rng, 4, width * 2, 6, 6)[1]
    rise = np.clip(np.linspace(-0.25, 1.45, width * 2), 0, 1)
    top = height * 2 * (0.865 + 0.10 * rise - 0.05 * (bank - 0.5))
    pen.polygon([(0, height * 2), *enumerate(top.tolist()), (width * 2, height * 2)], fill=dark)
    chance = random.Random(4)

    def pine(px, tall):
        foot = top[int(px)] + 14
        pen.line([(px, foot), (px, foot - tall)], fill=dark, width=max(3, int(tall / 55)))
        layers = int(tall / 13)
        for layer in range(1, layers + 1):
            part = layer / layers
            at = foot - tall + tall * 0.93 * part
            for side in (-1, 1):
                reach = side * tall * 0.19 * part**0.85 * chance.uniform(0.7, 1.12)
                pen.polygon([(px, at - tall * 0.05), (px + reach, at + tall * 0.018), (px, at + 5)], fill=dark)

    for px, tall in (
        (70, 900), (215, 1180), (350, 760), (470, 1010), (610, 620), (725, 450), (830, 560), (960, 330),
        (4740, 760), (4610, 540), (4480, 640), (4350, 380), (4230, 300),
    ):  # fmt: skip
        pine(px, tall)
    for _ in range(26):
        pine(chance.choice([chance.uniform(0, 1150), chance.uniform(4080, 4790)]), chance.uniform(120, 260))

    tx, ty = 1560, float(top[1560]) + 14
    warm = Image.new("RGBA", (width // 4, height // 4), (255, 170, 80, 0))
    box = [(tx - 420) / 8, (ty - 330) / 8, (tx + 420) / 8, (ty + 170) / 8]
    ImageDraw.Draw(warm).ellipse(box, fill=(255, 170, 80, 105))
    warm = warm.filter(ImageFilter.GaussianBlur(20))
    pen.polygon([(tx - 170, ty), (tx - 12, ty - 168), (tx + 150, ty)], fill=(255, 190, 92, 255))
    pen.polygon([(tx - 12, ty - 168), (tx + 150, ty), (tx + 232, ty - 14)], fill=(214, 112, 54, 255))
    pen.polygon([(tx - 40, ty), (tx - 12, ty - 118), (tx + 20, ty)], fill=(255, 232, 170, 255))
    image = image.convert("RGBA")
    image.alpha_composite(front.resize((width, height), Image.LANCZOS))
    image.alpha_composite(warm.resize((width, height), Image.BICUBIC))

    # A little grain, as from a real sensor.
    pixels = np.asarray(image.convert("RGB")) + rng.normal(0, 2.2, (height, width, 1))
    return Image.fromarray(np.clip(pixels, 0, 255).astype(np.uint8))


# The deck


def deck(path, photo):
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData
    from pptx.dml.color import RGBColor
    from pptx.enum.chart import XL_CHART_TYPE, XL_LABEL_POSITION, XL_LEGEND_POSITION
    from pptx.enum.shapes import MSO_SHAPE
    from pptx.enum.text import MSO_ANCHOR, PP_ALIGN
    from pptx.util import Inches, Pt

    color = RGBColor.from_string
    show = Presentation()
    show.slide_width, show.slide_height = Inches(13.333), Inches(7.5)
    show.core_properties.title, show.core_properties.author = "A night under the stars", CLUB

    def slide(ground="FFFFFF"):
        made = show.slides.add_slide(show.slide_layouts[6])
        made.background.fill.solid()
        made.background.fill.fore_color.rgb = color(ground)
        return made

    def words(on, x, y, w, h, text, size=18, ink=INK, font=SANS, bold=False, align=None, middle=False):
        frame = on.shapes.add_textbox(Inches(x), Inches(y), Inches(w), Inches(h)).text_frame
        frame.word_wrap = True
        if middle:
            frame.vertical_anchor = MSO_ANCHOR.MIDDLE
        for index, line in enumerate(text.split("\n")):
            paragraph = frame.add_paragraph() if index else frame.paragraphs[0]
            paragraph.alignment = align
            run = paragraph.add_run()
            run.text, run.font.size, run.font.name, run.font.bold = line, Pt(size), font, bold
            run.font.color.rgb = color(ink)

    def shape(on, kind, x, y, w, h, fill):
        made = on.shapes.add_shape(kind, Inches(x), Inches(y), Inches(w), Inches(h))
        made.fill.solid()
        made.fill.fore_color.rgb = color(fill)
        made.line.fill.background()
        made.shadow.inherit = False
        return made

    def heading(on, small, large):
        words(on, 0.8, 0.5, 9, 0.4, small.upper(), 13, VIOLET, bold=True)
        words(on, 0.8, 0.85, 11.7, 0.9, large, 34, INK, SERIF, True)

    first = slide(INK)
    picture = first.shapes.add_picture(str(photo), 0, 0, show.slide_width)
    # The photo is 3:2 and the slide 16:9: cut the rest off its foot and top.
    picture.crop_top, picture.crop_bottom = 0.10, 0.05625
    picture.height = show.slide_height
    words(first, 0.85, 1.05, 9, 0.4, CLUB.upper(), 15, "D9D4FF", bold=True)
    words(first, 0.8, 1.45, 11.8, 1.4, "A night under the stars", 60, "FFFFFF", SERIF, True)
    words(first, 0.85, 2.7, 10, 0.6, "Friday, June 12  ·  9:30 p.m.  ·  bring a blanket", 21, "FFFFFF")

    plan = slide()
    heading(plan, "The plan", "Four stops, one clear sky")
    for index, (time, name, detail, fill) in enumerate(
        [
            ("9:30", "Meet", "Red lights only", BLUE),
            ("10:15", "Find", "Learn three\nconstellations", VIOLET),
            ("11:00", "Look", "Saturn through\nthe telescope", PINK),
            ("12:30", "Wish", "Meteors and\nhot chocolate", ORANGE),
        ]
    ):
        x = 0.8 + index * 2.9
        arrow = shape(plan, MSO_SHAPE.CHEVRON if index else MSO_SHAPE.PENTAGON, x, 2.0, 3.03, 1.05, fill)
        arrow.adjustments[0] = 0.32
        words(plan, x + 0.25, 2.0, 2.5, 1.05, name, 24, "FFFFFF", SERIF, True, PP_ALIGN.CENTER, True)
        words(plan, x + 0.25, 3.2, 2.6, 0.5, time, 22, fill, bold=True)
        words(plan, x + 0.25, 3.65, 2.6, 0.9, detail, 17, "4A4C74")
    card = shape(plan, MSO_SHAPE.ROUNDED_RECTANGLE, 0.8, 5.05, 11.73, 1.65, MIST)
    card.adjustments[0] = 0.12
    rule = "Give your eyes twenty minutes.\nOne look at a bright phone and you start again."
    words(plan, 1.15, 5.2, 11, 1.35, rule, 21, INK, SERIF, middle=True)

    numbers = slide()
    heading(numbers, "Why June", "The shortest nights are the clearest")
    data = CategoryChartData()
    data.categories = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep"]
    data.add_series("Clear nights", (6, 7, 9, 12, 15, 21, 19, 18, 13))
    data.add_series("Cloudy nights", (25, 21, 22, 18, 16, 9, 12, 13, 17))
    place = (Inches(0.7), Inches(1.9), Inches(8.1), Inches(5.0))
    chart = numbers.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, *place, data).chart
    chart.has_legend = True
    chart.legend.position, chart.legend.include_in_layout = XL_LEGEND_POSITION.BOTTOM, False
    chart.font.size, chart.font.name, chart.font.color.rgb = Pt(14), SANS, color("4A4C74")
    plot = chart.plots[0]
    plot.gap_width, plot.overlap = 55, -5
    for series, fill in zip(plot.series, (VIOLET, "D9D4FF")):
        series.format.fill.solid()
        series.format.fill.fore_color.rgb = color(fill)
    labels = plot.series[0].data_labels
    labels.show_value, labels.position = True, XL_LABEL_POSITION.OUTSIDE_END
    labels.font.size, labels.font.bold = Pt(13), True
    axis = chart.value_axis
    axis.major_gridlines.format.line.color.rgb = color("E4E2F2")
    axis.format.line.fill.background()
    axis.maximum_scale, axis.major_unit = 30, 10
    for index, (large, small, fill) in enumerate(
        [
            ("21", "clear nights in June", VIOLET),
            ("4 h 10", "of full darkness", PINK),
            ("5.9", "faintest star by eye", ORANGE),
        ]
    ):
        y = 1.95 + index * 1.65
        shape(numbers, MSO_SHAPE.RECTANGLE, 9.25, y + 0.08, 0.07, 1.2, fill)
        words(numbers, 9.45, y - 0.05, 3.4, 0.8, large, 36, fill, SERIF, True)
        words(numbers, 9.45, y + 0.72, 3.4, 0.5, small, 16, "4A4C74")

    sights = slide()
    heading(sights, "What to look for", "The sky, hour by hour")
    rows = [
        ("Object", "Where", "Best at", "Magnitude", "Seen with"),
        ("Saturn", "South-east", "11:00 p.m.", "0.6", "Telescope"),
        ("Hercules Cluster", "Overhead", "11:20 p.m.", "5.8", "Binoculars"),
        ("Ring Nebula", "East", "11:45 p.m.", "8.8", "Telescope"),
        ("Albireo", "East", "12:00 a.m.", "3.1", "Binoculars"),
        ("Milky Way", "South to north", "12:30 a.m.", "–", "Your eyes"),
    ]
    place = (Inches(0.8), Inches(2.0), Inches(11.73), Inches(4.5))
    grid = sights.shapes.add_table(len(rows), 5, *place).table
    for column, width in enumerate((3.2, 2.6, 2.1, 1.8, 2.03)):
        grid.columns[column].width = Inches(width)
    for r, row in enumerate(rows):
        for c, text in enumerate(row):
            cell = grid.cell(r, c)
            cell.text, cell.vertical_anchor, cell.margin_left = text, MSO_ANCHOR.MIDDLE, Inches(0.18)
            cell.fill.solid()
            cell.fill.fore_color.rgb = color(INK if r == 0 else "FFFFFF" if r % 2 else MIST)
            font = cell.text_frame.paragraphs[0].runs[0].font
            font.size, font.name, font.bold = Pt(18), SANS, r == 0 or c == 0
            font.color.rgb = color(INK if r else "FFFFFF")

    last = slide(INK)
    words(last, 0.8, 0.6, 11.7, 0.9, "See you on Comet Hill", 40, "FFFFFF", SERIF, True, PP_ALIGN.CENTER)
    for x, size, light, fill in (
        (1.1, 2.5, "A8E9FF", BLUE),
        (4.8, 3.7, "E5DCFF", VIOLET),
        (9.8, 2.1, "FFD9A0", ORANGE),
    ):
        ball = shape(last, MSO_SHAPE.OVAL, x, 3.7 - size / 2, size, size, fill)
        ball.fill.gradient()
        ball.fill.gradient_angle = 315
        ball.fill.gradient_stops[0].color.rgb = color(light)
        ball.fill.gradient_stops[1].color.rgb = color(fill)
    rain = "If it rains, we try again on Saturday."
    words(last, 0.8, 6.2, 11.7, 0.6, rain, 20, "D9D4FF", align=PP_ALIGN.CENTER)
    show.save(path)


# The report

FOOTNOTES = """<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>
<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>
<w:footnote w:id="1"><w:p><w:r><w:rPr><w:vertAlign w:val="superscript"/><w:sz w:val="17"/></w:rPr><w:footnoteRef/></w:r>
<w:r><w:rPr><w:sz w:val="17"/></w:rPr><w:t xml:space="preserve"> Magnitude counts backwards: the smaller the number, the brighter the star.</w:t></w:r></w:p></w:footnote>
</w:footnotes>"""


def brightness_chart(path):
    """Sky brightness through the night, drawn as by hand."""
    image = Image.new("RGB", (1950, 720), "white")
    pen = ImageDraw.Draw(image)
    font = ImageFont.truetype(str(FONTS / "fonts/PatrickHand-Regular.ttf"), 46)
    hours = ["9 p.m.", "10", "11", "midnight", "1", "2", "3 a.m."]
    values = [18.2, 20.1, 21.0, 21.4, 21.6, 21.5, 20.8]
    for value in range(18, 23):
        y = 600 - (value - 18) * 140
        pen.line([(130, y), (1850, y)], fill="#E4E2F2", width=3)
        pen.text((40, y - 28), str(value), font=font, fill="#6A6C90")
    dots = [(150 + i * 280, 600 - (value - 18) * 140) for i, value in enumerate(values)]
    pen.polygon([(150, 600), *dots, (dots[-1][0], 600)], fill="#" + MIST)
    pen.line(dots, fill="#" + VIOLET, width=10, joint="curve")
    for (x, y), hour in zip(dots, hours):
        pen.ellipse([x - 14, y - 14, x + 14, y + 14], fill="white", outline="#" + VIOLET, width=8)
        pen.text((x, 622), hour, font=font, fill="#6A6C90", anchor="ma")
    image.save(path, "PNG")


def report(path, photo):
    from docx import Document
    from docx.enum.section import WD_SECTION
    from docx.enum.text import WD_ALIGN_PARAGRAPH
    from docx.opc.constants import RELATIONSHIP_TYPE
    from docx.opc.packuri import PackURI
    from docx.opc.part import Part
    from docx.oxml import parse_xml
    from docx.oxml.ns import nsdecls, qn
    from docx.shared import Cm, Pt, RGBColor

    color = RGBColor.from_string
    doc = Document()
    doc.core_properties.title, doc.core_properties.author = "Field report", CLUB
    page = doc.sections[0]
    page.page_width, page.page_height = Cm(21), Cm(29.7)
    page.left_margin = page.right_margin = Cm(2.3)
    page.top_margin, page.bottom_margin = Cm(1.9), Cm(2)

    def style(name, font, size, ink, bold=False, before=0, after=0):
        made = doc.styles[name]
        made.font.name, made.font.size, made.font.bold, made.font.italic = font, Pt(size), bold, False
        made.font.color.rgb = color(ink)
        fonts = made.element.get_or_add_rPr().get_or_add_rFonts()
        for key in [key for key in fonts.attrib if key.endswith("Theme")]:
            del fonts.attrib[key]
        for key in ("w:ascii", "w:hAnsi", "w:eastAsia", "w:cs"):
            fonts.set(qn(key), font)
        made.paragraph_format.space_before, made.paragraph_format.space_after = Pt(before), Pt(after)

    style("Normal", SANS, 10.5, "2B2D52", after=7)
    doc.styles["Normal"].paragraph_format.line_spacing = 1.18
    style("Title", SERIF, 31, INK, True, after=8)
    for border in doc.styles["Title"].element.pPr.findall(qn("w:pBdr")):
        doc.styles["Title"].element.pPr.remove(border)
    style("Heading 1", SERIF, 17, INK, True, 13, 4)
    style("Caption", SANS, 8.5, "6A6C90", after=8)

    def picture(data, caption):
        doc.add_picture(data, width=Cm(16.4))
        doc.paragraphs[-1].paragraph_format.space_after = Pt(3)
        doc.add_paragraph(caption, style="Caption")

    small = doc.add_paragraph()
    small.paragraph_format.space_after = Pt(2)
    run = small.add_run(CLUB.upper() + "  ·  FIELD REPORT")
    run.bold, run.font.size, run.font.color.rgb = True, Pt(9), color(VIOLET)
    doc.add_paragraph("A night under the stars", style="Title")
    wide = BytesIO()
    with Image.open(photo) as image:
        width, height = image.size
        cut = image.crop((0, int(height * 0.5), width, int(height * 0.5) + int(width * 0.32)))
        cut.resize((1600, 512), Image.LANCZOS).save(wide, "JPEG", quality=90)
    picture(wide, "The lake below Comet Hill at 11:40 p.m., thirty seconds at f/2.8.")

    doc.add_heading("What we saw", 1)
    text = doc.add_paragraph(
        "Forty-two people came up the hill on Friday, June 12, and the clouds left just after "
        "sunset. By eleven the Milky Way ran from one side of the valley to the other, and the "
        "faintest star anyone could make out was of magnitude 5.9."
    )
    text._p.append(
        parse_xml(
            f'<w:r {nsdecls("w")}><w:rPr><w:vertAlign w:val="superscript"/></w:rPr>'
            '<w:footnoteReference w:id="1"/></w:r>'
        )
    )
    text.add_run(" Saturn had the longest queue.").italic = True

    rows = [
        ("Object", "First seen", "Magnitude", "Observers"),
        ("Saturn", "10:52 p.m.", "0.6", "42"),
        ("Hercules Cluster", "11:15 p.m.", "5.8", "31"),
        ("Ring Nebula", "11:48 p.m.", "8.8", "17"),
        ("Meteors", "12:20 a.m.", "bright", "38"),
    ]
    table = doc.add_table(len(rows), 4)
    for r, row in enumerate(rows):
        for c, value in enumerate(row):
            cell = table.cell(r, c)
            line = cell.paragraphs[0]
            line.paragraph_format.space_before = line.paragraph_format.space_after = Pt(3)
            line.alignment = WD_ALIGN_PARAGRAPH.RIGHT if c > 1 else None
            run = line.add_run(value)
            run.bold = r == 0 or c == 0
            run.font.color.rgb = color(INK if r else "FFFFFF")
            fill = INK if r == 0 else "FFFFFF" if r % 2 else "F4F3FC"
            shade = f'<w:shd {nsdecls("w")} w:val="clear" w:fill="{fill}"/>'
            cell._tc.get_or_add_tcPr().append(parse_xml(shade))

    doc.add_heading("How dark it was", 1)
    doc.add_paragraph(
        "The meter reads the brightness of the empty sky. Anything above 21 is as dark as the "
        "countryside gets, and we stayed there for almost four hours."
    )
    graph = BytesIO()
    brightness_chart(graph)
    picture(graph, "Sky brightness through the night, in magnitudes per square arcsecond.")

    doc.add_heading("Notes from the hill", 1)
    quote = doc.add_paragraph()
    quote.paragraph_format.left_indent = Cm(0.5)
    quote._p.get_or_add_pPr().insert(
        0,
        parse_xml(
            f'<w:pBdr {nsdecls("w")}><w:left w:val="single" w:sz="24" w:space="12" '
            f'w:color="{ORANGE}"/></w:pBdr>'
        ),
    )
    run = quote.add_run("“I thought it was a cloud. Then somebody told me it was the galaxy.”")
    run.font.name, run.font.size, run.italic = SERIF, Pt(15), True
    run.font.color.rgb = color(INK)

    # Two columns, as in a newsletter.
    columns = doc.add_section(WD_SECTION.CONTINUOUS)._sectPr.xpath("./w:cols")[0]
    columns.set(qn("w:num"), "2")
    columns.set(qn("w:space"), "560")
    for paragraph in (
        "Red lights worked. Nobody used a white torch after ten, and the last car came up with "
        "its headlamps off. Next time we will mark the path with red tape as well.",
        "The two telescopes were enough for forty people, but only just. A third would let the "
        "queue for Saturn move while somebody hunts for fainter things.",
        "Hot chocolate ran out at half past twelve. We made eight litres; twelve would do.",
        "The next date is Saturday, July 11, when the Moon sets early. If it rains, we try "
        "again the night after.",
    ):
        doc.add_paragraph(paragraph)

    kind = "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"
    notes = Part(PackURI("/word/footnotes.xml"), kind, FOOTNOTES.encode(), doc.part.package)
    doc.part.relate_to(notes, RELATIONSHIP_TYPE.FOOTNOTES)
    doc.save(path)


# The workbook


def workbook(path):
    from openpyxl import Workbook
    from openpyxl.styles import Alignment, Font, PatternFill

    chance = random.Random(7)
    book = Workbook()
    book.remove(book.active)

    def fill(value):
        return PatternFill("solid", fgColor=value)

    def sheet(name, tab, title, note, heads, widths):
        made = book.create_sheet(name)
        made.sheet_properties.tabColor = tab
        for row, text, font, height in (
            (1, title, Font(SERIF, 18, bold=True, color="FFFFFF"), 34),
            (2, note, Font(SANS, 10, color="D9D4FF"), 22),
        ):
            made.merge_cells(start_row=row, end_row=row, start_column=1, end_column=len(heads))
            cell = made.cell(row, 1, text)
            cell.font, cell.fill = font, fill(INK)
            cell.alignment = Alignment(vertical="center", indent=1)
            made.row_dimensions[row].height = height
        made.row_dimensions[3].height = 24
        for column, (head, width) in enumerate(zip(heads, widths), 1):
            cell = made.cell(3, column, head)
            cell.font, cell.fill = Font(SANS, 10, bold=True, color=INK), fill("D9D4FF")
            side = "left" if column < 4 else "right"
            cell.alignment = Alignment(vertical="center", horizontal=side)
            made.column_dimensions[cell.column_letter].width = width
        made.freeze_panes = "A4"
        return made

    def fill_row(on, row, values, formats, bold=1):
        for column, (value, number_format) in enumerate(zip(values, formats), 1):
            cell = on.cell(row, column, value)
            cell.font = Font(SANS, 10, bold=column == bold)
            cell.number_format = number_format or "General"

    objects = [
        ("Saturn", "Planet", 0.6, "7C66F0"),
        ("Vega", "Star", 0.03, BLUE),
        ("Jupiter", "Planet", -2.1, "7C66F0"),
        ("Hercules Cluster", "Cluster", 5.8, PINK),
        ("Ring Nebula", "Nebula", 8.8, "C24E27"),
        ("Albireo", "Star", 3.1, BLUE),
        ("Andromeda Galaxy", "Galaxy", 3.4, "188078"),
        ("Arcturus", "Star", -0.05, BLUE),
        ("Dumbbell Nebula", "Nebula", 7.5, "C24E27"),
        ("Pleiades", "Cluster", 1.6, PINK),
    ]
    heads = ["Night", "Object", "Kind", "Magnitude", "Altitude", "Exposure", "Seeing", "Clear sky", "Cost"]
    formats = ["d mmm yyyy", None, None, "0.00;[Red]-0.00", '0.0"°"', '0 "s"', '0.0"″"', "0%", '"$"#,##0.00;;"–"']
    note = "Comet Hill observing log, every reading since 2024"
    widths = [15, 21, 12, 13, 12, 12, 11, 12, 13]
    log = sheet("Observations", VIOLET, "A night under the stars", note, heads, widths)
    evening = datetime.datetime(2024, 1, 5)
    for row in range(4, 3204):
        name, kind, magnitude, ink = chance.choice(objects)
        clear = chance.betavariate(5, 2)
        values = [
            evening, name, kind, magnitude + chance.gauss(0, 0.05), chance.uniform(18, 88),
            chance.choice([15, 30, 60, 120, 300]), chance.uniform(1.1, 4.2), clear,
            chance.uniform(2, 48) if chance.random() < 0.7 else 0,
        ]  # fmt: skip
        fill_row(log, row, values, formats, bold=2)
        log.cell(row, 1).alignment = Alignment(horizontal="left")
        log.cell(row, 3).font = Font(SANS, 10, color=ink)
        shade = "CFEBDD" if clear > 0.78 else "FCEFC9" if clear > 0.55 else "FADCD3"
        log.cell(row, 8).fill = fill(shade)
        if chance.random() < 0.28:
            evening += datetime.timedelta(days=chance.randint(1, 3))

    heads = ["Month", "Clear", "Cloudy", "Share", "Readings"]
    months = sheet("By month", BLUE, "Clear nights by month", "Counted from the log", heads, [16, 12, 12, 12, 12])
    names = "January February March April May June July August September October November December".split()
    for row, (name, clear) in enumerate(zip(names, (6, 7, 9, 12, 15, 21, 19, 18, 13, 10, 7, 5)), 4):
        values = (name, clear, 30 - clear, clear / 30, clear * 14)
        fill_row(months, row, values, (None, None, None, "0%", "#,##0"))

    heads = ["Item", "Kept in", "State", "Count", "Price"]
    kit = sheet("Equipment", ORANGE, "What we bring", "Shared by the club", heads, [28, 16, 14, 10, 12])
    for row, values in enumerate(
        [
            ("Telescope, 200 mm", "Shed", "Ready", 2, 640),
            ("Binoculars, 10×50", "Shed", "Ready", 6, 89.5),
            ("Red torch", "Box A", "Ready", 24, 4.25),
            ("Sky quality meter", "Box A", "Ready", 1, 135),
            ("Blankets", "Box B", "To wash", 12, 11),
            ("Flask, 4 litres", "Kitchen", "Ready", 2, 27.9),
        ],
        4,
    ):
        fill_row(kit, row, values, (None, None, None, None, '"$"#,##0.00'))
    book.save(path)


# The book

CHAPTERS = [
    (
        "The climb",
        "We left the last street lamp behind at the bend, and for a while there was nothing to see "
        "at all. The path was a paler kind of dark. Somebody ahead was counting steps under their "
        "breath.\n“Look down,” said Wren, “until I tell you.” So we looked at our boots, and at the "
        "red circle of the torch, and listened to the gravel. The hill smelled of thyme and of the "
        "rain that had not come.\nAt the gate Wren put the torch out. “Now,” they said.\nI have "
        "tried since to say what it was like. The best I can do is this: I had thought the sky was "
        "a ceiling, and it was a window. There was no black in it anywhere. Between the stars there "
        "were more stars, and between those a kind of breath, like frost on glass.\nNobody spoke. A "
        "long way below us the lake held the whole of it, upside down and perfectly still, as if it "
        "had been keeping it for us.",
    ),
    (
        "A lamp for Saturn",
        "The telescope was older than any of us. It had a brass ring around its eye, worn bright by "
        "eighty years of eyebrows, and it had to be spoken to kindly.\n“It drifts,” Wren explained. "
        "“Everything drifts. You have to keep finding it again.”",
    ),
    (
        "What the lake kept",
        "By two o’clock the wind had dropped, and you could no longer tell where the water began.",
    ),
]
BOOK_STYLE = """body { font-family: serif; line-height: 1.5; margin: 0 6% }
h1 { font-size: 1.9em; margin: 0.2em 0 1em; text-align: center }
.number { text-align: center; color: #5b45d6; letter-spacing: 0.15em; font-size: 0.8em; margin: 3em 0 0 }
p { margin: 0; text-indent: 1.4em }
p.first, p.number { text-indent: 0 }
.cover { margin: 0; text-align: center }
.cover img { max-width: 100%; max-height: 100% }
"""


def book(path, photo):
    with Image.open(photo) as image:
        width, height = image.size
        left = int(width * 0.16)
        cover = image.crop((left, 0, left + int(height * 0.7), height)).resize((1050, 1500))
    pen = ImageDraw.Draw(cover)
    for y, text, size, ink in (
        (170, "A Night", 150, "white"),
        (320, "Under the", 150, "white"),
        (470, "Stars", 150, "white"),
        (690, "a short story", 48, "#D9D4FF"),
    ):
        font = ImageFont.truetype(str(FONTS / "DMSerifDisplay-Regular.ttf"), size)
        pen.text((525, y), text, font=font, fill=ink, anchor="ma")
    jpeg = BytesIO()
    cover.save(jpeg, "JPEG", quality=88)

    def page(title, body):
        return (
            '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head>'
            f'<title>{title}</title><link rel="stylesheet" type="text/css" href="style.css"/></head>'
            f"<body>{body}</body></html>"
        )

    files = {"style.css": BOOK_STYLE, "cover.jpg": jpeg.getvalue()}
    files["cover.xhtml"] = page("Cover", '<div class="cover"><img src="cover.jpg" alt="Cover"/></div>')
    links = ""
    for number, (title, text) in enumerate(CHAPTERS, 1):
        first, *more = text.split("\n")
        body = f'<p class="number">CHAPTER {number}</p><h1>{title}</h1><p class="first">{first}</p>'
        files[f"chapter{number}.xhtml"] = page(title, body + "".join(f"<p>{text}</p>" for text in more))
        links += f'<li><a href="chapter{number}.xhtml">{title}</a></li>'
    pages = [name for name in files if name.endswith(".xhtml")]
    toc = f'<nav xmlns:epub="http://www.idpf.org/2007/ops" epub:type="toc"><ol>{links}</ol></nav>'
    files["nav.xhtml"] = page("Contents", toc)
    items = "".join(f'<item id="{n[:-6]}" href="{n}" media-type="application/xhtml+xml"/>' for n in pages)
    order = "".join(f'<itemref idref="{name[:-6]}"/>' for name in pages)
    files["book.opf"] = f"""<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">night-under-the-stars</dc:identifier>
<dc:title>A Night Under the Stars</dc:title><dc:creator>{CLUB}</dc:creator><dc:language>en</dc:language>
<meta property="dcterms:modified">2026-06-12T21:30:00Z</meta></metadata>
<manifest>{items}<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="css" href="style.css" media-type="text/css"/>
<item id="picture" href="cover.jpg" media-type="image/jpeg" properties="cover-image"/></manifest>
<spine>{order}</spine></package>"""
    container = """<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>
<rootfile full-path="OEBPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"""
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as out:
        out.writestr("mimetype", "application/epub+zip", zipfile.ZIP_STORED)
        out.writestr("META-INF/container.xml", container)
        for name, data in files.items():
            out.writestr("OEBPS/" + name, data)


NOTE = """# Observing list

A clear night on **Friday, June 12**, from Comet Hill. Sunset is at 9:04 p.m. and the
Moon stays below the horizon until three.

## Before we go

- [x] Charge the red torches
- [x] Check the forecast twice
- [ ] Align the mount on Polaris
- [ ] Fill both flasks

> Give your eyes twenty minutes. One look at a bright phone and you start again.

## Tonight's targets

| Object | Best at | Magnitude | Seen with |
|---|---|---:|---|
| Saturn | 11:00 p.m. | 0.6 | Telescope |
| Hercules Cluster | 11:20 p.m. | 5.8 | Binoculars |
| Ring Nebula | 11:45 p.m. | 8.8 | Telescope |
| Milky Way | 12:30 a.m. | – | Your eyes |

## Longest exposure

Before stars turn into streaks:

```python
def longest(focal_length_mm):
    return 500 / focal_length_mm  # seconds
```
"""


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    photo = out / "Comet Hill.jpg"
    night().save(photo, quality=92, subsampling=0)
    deck(out / "Night under the stars.pptx", photo)
    report(out / "Field report.docx", photo)
    workbook(out / "Observing log.xlsx")
    book(out / "A Night Under the Stars.epub", photo)
    (out / "Observing list.md").write_text(NOTE, encoding="utf-8")


if __name__ == "__main__":
    main()
