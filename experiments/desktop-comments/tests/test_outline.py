"""Pure checks of the outline detector against real screenshots. No display needed."""
import json
import os
import sys
import unittest
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from apocheck import outline
from apocheck.cases.editing import blank_pin
from apocheck.core import AppDefect

CONTROLS = Path(os.environ.get('APOCHECK_CONTROLS') or ROOT / 'evidence/controls')
DRAG = (395, 248, 525, 307)
WHITE = (255, 255, 255)


class BlankPin(unittest.TestCase):
    def test_clipboard_location_comes_from_the_draft(self):
        for side, expected in [(26.75, (33, 36, 6, 8)), (40.25, (33, 37, 4, 8))]:
            a, b, c, d = expected
            rect, place = blank_pin(dict(tip=[354.75, 160.0], side=side))
            self.assertEqual(place, f"no text, but the area from {a}% to {b}% of the page's width "
                                     f"and {c}% to {d}% of its height")
            self.assertAlmostEqual(rect[2] - rect[0], rect[3] - rect[1])

    def test_rejects_wrong_size_and_bad_tip(self):
        with self.assertRaises(AppDefect):
            blank_pin(dict(tip=[355, 160], side=5))
        with self.assertRaises(AppDefect):
            blank_pin(dict(tip=[339, 144], side=26.75))


def load(name):
    return Image.open(CONTROLS / f'{name}.png').convert('RGB')


def moved(image, dx, dy):
    """`image` with only its outline moved; what it covered becomes paper."""
    x0, y0, x1, y1 = outline.find_outline(image)['ink']
    source = np.array(image)
    chroma = source[..., 2].astype(int) - (source[..., 0].astype(int) + source[..., 1]) / 2 > 8
    chroma[:, :x0 - 3] = chroma[:, x1 + 3:] = False
    chroma[:y0 - 3] = chroma[y1 + 3:] = False
    result = source.copy()
    result[chroma] = WHITE
    ys, xs = np.nonzero(chroma)
    result[ys + dy, xs + dx] = source[ys, xs]
    return Image.fromarray(result)


def erase(image, box):
    image = image.copy()
    ImageDraw.Draw(image).rectangle(box, fill=WHITE)
    return image


class Controls(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.draft_image, cls.posted_image = load('area'), load('posted')
        cls.draft = outline.find_outline(cls.draft_image)['box']

    def against_draft(self, image):
        return outline.compare(outline.find_outline(image)['box'], self.draft)

    def test_draft_is_on_the_drag(self):
        result = outline.compare(self.draft, DRAG)
        self.assertTrue(result['ok'], result)

    def test_real_shifted_outlines_are_rejected(self):
        for name in ('posted', 'again'):
            result = self.against_draft(load(name))
            self.assertFalse(result['ok'], name)
            for offset in result['offsets']:
                self.assertAlmostEqual(offset, -16, delta=0.1)
            self.assertFalse(outline.compare(outline.find_outline(load(name))['box'], DRAG)['ok'])

    def test_agrees_with_the_recorded_crops(self):
        # The recorded boxes bound every tinted pixel; ours bounds the solid ones.
        for name, box in json.loads((CONTROLS / 'alignment.json').read_text()).items():
            ink = outline.find_outline(load(name))['ink']
            self.assertLessEqual(max(abs(a - b) for a, b in zip(ink, box)), 1, name)

    def test_unshifted_posted_outline_is_accepted(self):
        result = self.against_draft(moved(self.posted_image, 16, 16))
        self.assertTrue(result['ok'], result)
        self.assertLess(max(map(abs, result['offsets'])), 0.1)

    def test_one_pixel_is_accepted_and_two_are_rejected(self):
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1)):
            near = self.against_draft(moved(self.posted_image, 16 + dx, 16 + dy))
            far = self.against_draft(moved(self.posted_image, 16 + 2 * dx, 16 + 2 * dy))
            self.assertTrue(near['ok'], near)
            self.assertFalse(far['ok'], far)

    def test_absent_outline(self):
        x0, y0, x1, y1 = outline.find_outline(self.posted_image)['ink']
        for image in (erase(self.posted_image, (x0 - 3, y0 - 3, x1 + 3, y1 + 3)), load('area').crop((0, 320, 1060, 760))):
            with self.assertRaises(outline.OutlineError) as caught:
                outline.find_outline(image)
            self.assertEqual(caught.exception.reason, 'absent')

    def test_partial_outlines(self):
        x0, y0, x1, y1 = outline.find_outline(self.posted_image)['ink']
        cuts = dict(left=(x0 - 3, y0 + 5, x0 + 5, y1 - 5), right=(x1 - 5, y0 + 5, x1 + 3, y1 - 5),
                    top=(x0 + 5, y0 - 3, x1 - 5, y0 + 5), bottom=(x0 + 5, y1 - 5, x1 - 5, y1 + 3),
                    corner=(x1 - 6, y1 - 6, x1 + 3, y1 + 3), notch=(x0 + 40, y0 - 3, x0 + 44, y0 + 5),
                    lower_half=(x0 - 3, (y0 + y1) // 2, x1 + 3, y1 + 3))
        for name, cut in cuts.items():
            with self.subTest(name), self.assertRaises(outline.OutlineError) as caught:
                outline.find_outline(erase(self.posted_image, cut))
            self.assertEqual(caught.exception.reason, 'partial')

    def test_page_mapping_puts_the_stored_rect_on_the_drag(self):
        # Written by the early binary for this very drag.
        rect = (225.59123, 111.97664, 303.02188, 147.11824)
        page = outline.find_page(self.posted_image, 612)
        self.assertTrue(outline.compare(outline.to_screen(rect, page), DRAG)['ok'])
        shifted = [v - 16 / page[2] for v in rect]
        self.assertFalse(outline.compare(outline.to_screen(shifted, page), DRAG)['ok'])


class Drawn(unittest.TestCase):
    def blank(self):
        image = Image.new('RGB', (1060, 760), WHITE)
        return image, ImageDraw.Draw(image)

    def test_highlight_and_text_are_ignored(self):
        image, draw = self.blank()
        draw.rectangle((380, 255, 540, 300), fill=(186, 185, 255))
        draw.rectangle((400, 262, 520, 290), fill=(0, 0, 0))
        with self.assertRaises(outline.OutlineError) as caught:
            outline.find_outline(image)
        self.assertEqual(caught.exception.reason, 'absent')
        draw.rectangle((394, 247, 525, 307), outline=outline.STROKE, width=2)
        self.assertTrue(outline.compare(outline.find_outline(image)['box'], DRAG)['ok'])

    def test_filled_box_and_two_outlines_are_refused(self):
        image, draw = self.blank()
        draw.rectangle((394, 247, 525, 307), fill=outline.STROKE)
        with self.assertRaises(outline.OutlineError):
            outline.find_outline(image)
        image, draw = self.blank()
        draw.rectangle((394, 247, 525, 307), outline=outline.STROKE, width=2)
        draw.rectangle((194, 447, 325, 507), outline=outline.STROKE, width=2)
        with self.assertRaises(outline.OutlineError) as caught:
            outline.find_outline(image)
        self.assertEqual(caught.exception.reason, 'several')

    def bubble(self, x, y, side=27):
        image, draw = self.blank()
        top = y - side
        draw.rounded_rectangle((x, top, x + side - 1, top + round(side * 0.81)), 5, fill=outline.STROKE)
        draw.polygon([(x, top + side // 2), (x, y - 1), (x + side * 0.28, top + side * 0.8)], fill=outline.STROKE)
        return image

    def test_pin_tip(self):
        tip = outline.find_pin(self.bubble(230, 420))['tip']
        self.assertTrue(outline.compare(tip, (230, 420))['ok'], tip)
        self.assertFalse(outline.compare(tip, (232, 420))['ok'])
        self.assertFalse(outline.compare(tip, (230, 418))['ok'])
        for image, reason in ((self.blank()[0], 'absent'), (erase(self.bubble(230, 420), (240, 380, 270, 430)), 'partial')):
            with self.assertRaises(outline.OutlineError) as caught:
                outline.find_pin(image)
            self.assertEqual(caught.exception.reason, reason)


class Renderers(unittest.TestCase):
    def rows(self, cpu, wgpu):
        return [dict(case='a', renderer=r, facts=dict(boxes=b)) for r, b in (('cpu', cpu), ('wgpu', wgpu))]

    def test_agreement_shift_and_missing(self):
        good, bad = [395, 248, 525, 307], [379, 232, 509, 291]
        found = outline.compare_renderers(self.rows(dict(posted=good, draft=good, reopened=good),
                                                    dict(posted=bad, draft=good, reopened=None)))
        self.assertEqual({r['stage']: r['ok'] for r in found}, dict(posted=False, draft=True, reopened=None))
        self.assertEqual(outline.compare_renderers([dict(case='x', renderer='cpu')]), [])


class Tint(unittest.TestCase):
    def image(self, *boxes):
        from PIL import Image, ImageDraw
        im = Image.new('RGB', (1060, 760), 'white')
        for box in boxes:
            x, y, u, v = box
            ImageDraw.Draw(im).rectangle((x, y, u - 1, v - 1), fill=(224, 223, 255))
        return im

    def test_a_shifted_highlight_is_measured_and_rejected(self):
        draft, moved = (outline.find_tint(self.image(b))['box'] for b in ((400, 256, 522, 295), (384, 240, 506, 279)))
        self.assertEqual(draft, [400, 256, 522, 295])
        self.assertFalse(outline.compare(moved, draft)['ok'])
        self.assertTrue(outline.compare(draft, draft)['ok'])

    def test_none_or_two_highlights_are_not_guessed_at(self):
        for boxes in ((), ((100, 200, 200, 230), (400, 256, 522, 295))):
            with self.assertRaises(outline.OutlineError):
                outline.find_tint(self.image(*boxes))


if __name__ == '__main__':
    unittest.main()
