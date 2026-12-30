"""Find returns to a page that is no longer on screen: indicator, page and match agree.

A first match can put the view at exactly the top of the document without a
scroll callback. The window then kept the old page number, and could show the
highlights on an empty page.
"""
from ..core import *

FAR = 15                       # one-based page with the first query
PAGE_NUMBER = (87, 6, 124, 38)
WORDS = ('amber', 'cobalt')    # only on page 1, only on page 15


def book(path):
    with pymupdf.open() as doc:
        for i in range(1, 41):
            page = doc.new_page(width=612, height=792)
            word = {1: WORDS[0], FAR: WORDS[1]}.get(i, 'plain')
            page.insert_text((72, 90), f'Page {i:02d} holds the {word} word twice: {word}.', fontsize=17)
            for row in range(18):
                page.insert_text((72, 130 + row * 24), f'Row {row + 1} of page {i}. ' + 'Body text stays on the page. ' * 2, fontsize=11)
        doc.save(path)
    return path


def number(image):
    return image.crop(PAGE_NUMBER).tobytes()


def active(image):
    """Pixels in the colour of the selected match, which no other match has."""
    r, g, b = np.moveaxis(pixels(image)[45:], 2, 0)
    return int(((r > 245) & (g > 165) & (g < 230) & (b > 77) & (b < 210) & (g - b > 12)).sum())


def look_for(v, word):
    v.key('Control_L', 'f')
    v.key('Control_L', 'a')
    v.type(word)


def first_match_on_cover(t):
    path = book(t.scratch / 'Book.pdf')
    before = sha256(path)
    with t.view(path) as v:
        cover = v.snap('opened')
        ink = pixels(cover).min(2) < 110
        ink[:45] = False
        if ink.sum() < 2000:
            raise HarnessError('The cover shows too little text to compare')
        look_for(v, WORDS[1])
        wait_for(lambda: active(v.grab()) > 100, 'the match on the far page')
        v.settle()
        far = v.snap('far-page')
        check(number(far) != number(cover), 'The page number did not follow the first match')
        look_for(v, 'qxjzx')
        wait_for(lambda: not active(v.grab()), 'the old match to go')
        v.settle()
        look_for(v, WORDS[0])
        wait_for(lambda: active(v.grab()) > 100, 'the match on the cover')
        v.settle()
        for stage in ('cover', 'cover-next'):
            image = v.snap(stage)
            kept = float((pixels(image).min(2)[ink] < 150).mean())
            t.notes[stage] = dict(text_kept=round(kept, 3), active=active(image))
            check(active(image) > 100, f'{stage}: no selected match on screen')
            check(kept > .9, f'{stage}: only {kept:.0%} of the page text is drawn under the matches')
            check(number(image) == number(cover), f'{stage}: the page number is not that of page 1')
            v.key('Control_L', 'g')
            v.settle()
    check(sha256(path) == before, 'Find changed the PDF')


CASES = [('find-cover', first_match_on_cover)]
