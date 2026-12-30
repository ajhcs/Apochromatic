"""Where area outlines and pins are drawn, against where they were put and stored.

Facts in result.json: `boxes` has every measured outline or pin tip by stage,
`checks` every comparison, `stroke` the thickness of each side. Everything is
measured before a case fails, and a failure names display and storage apart.
"""
from .. import outline
from ..core import *

DRAG = (395, 248, 525, 307)
PIN = (230, 420)
AWAY = (930, 560)          # blank paper, so that no hover state is measured
WIDE = 612                 # points across the synthetic page
NOTE = 'use sample'


class Checks:
    """Records every comparison and raises once at the end."""

    def __init__(self, t, find, field):
        self.t, self.find, self.field = t, find, field
        self.boxes = t.notes.setdefault('boxes', {})
        self.rows = t.notes.setdefault('checks', [])
        self.details = t.notes.setdefault('details', {})

    def measure(self, v, stage, timeout=6):
        """Wait for one complete drawn target and record it. None, and a defect, if it never comes."""
        why = []

        def probe():
            image = v.grab()
            try:
                return image, self.find(image)
            except outline.OutlineError as e:
                why[:] = [str(e)]

        v.settle()
        try:
            image, found = wait_for(probe, 'a complete drawn target', timeout, detail=lambda: why[0])
        except AppDefect:
            v.snap(stage)
            self.boxes[stage] = None
            self.rows.append(dict(kind='display', name=f'{stage} drawn', ok=False, reason=why[0]))
            return None
        image.save(v.evidence / f'{stage}.png')
        self.boxes[stage], self.details[stage] = found[self.field], found
        return found[self.field]

    def expect(self, kind, name, got, want):
        if got is None or want is None:
            row = dict(ok=None, reason='not measured')
        else:
            row = dict(outline.compare(got, want), got=list(got), want=list(want))
        self.rows.append(dict(kind=kind, name=name, **row))

    def true(self, kind, name, ok, reason):
        self.rows.append(dict(kind=kind, name=name, ok=bool(ok), **({} if ok else {'reason': reason})))

    def finish(self):
        bad = [r for r in self.rows if r['ok'] is False]
        self.t.notes['display_ok'] = not any(r['kind'] == 'display' for r in bad)
        self.t.notes['storage_ok'] = not any(r['kind'] == 'storage' for r in bad)
        check(not bad, '; '.join(f"[{r['kind']}] {r['name']}: " + (
            f"off by {r['offsets']}" if 'offsets' in r else r['reason']) for r in bad))
        if any(r['ok'] is None for r in self.rows):
            raise HarnessError('A comparison had nothing to compare')


def page_of(v, stage='open'):
    """The page on screen, measured before anything is drawn on it."""
    image = v.snap(stage)
    try:
        return outline.find_page(image, WIDE), outline.find_text(image)
    except outline.OutlineError as e:
        raise HarnessError(f'Cannot find the page or its text on screen: {e}') from e


def post(t, v, kind, draw, c):
    """Draw a target, comment on it and save. Returns the page, its text and the draft box."""
    page, text = page_of(v)
    t.notes['page'] = page
    v.comment_tool()
    draw()
    v.card()
    c.measure(v, 'draft-chooser')
    v.choose('local')
    v.type(NOTE)
    v.move(*AWAY)
    draft = c.measure(v, 'draft-typed')
    v.save()
    mark = t.wait_comments(NOTE)[0]
    v.no_card()
    c.true('storage', 'stored target', mark['target'] == kind and mark['page'] == 0,
           f"{mark['target']} on page {mark['page']}")
    t.notes['stored_rect'] = mark['rect']
    return page, text, draft, mark


def stored_again(t, c, mark):
    c.true('storage', 'stored comment after reopen', t.comments() == [mark], f'changed to {t.comments()}')


def area_outline(t):
    """The outline must be on the dragged box in the draft, after Save and after reopening."""
    c = Checks(t, outline.find_outline, 'box')
    t.notes['requested'] = DRAG
    with t.view() as v:
        page, _, draft, mark = post(t, v, 'area', lambda: v.drag(*DRAG), c)
        c.expect('display', 'chooser draft vs drag', c.boxes['draft-chooser'], DRAG)
        c.expect('display', 'typed draft vs drag', draft, DRAG)
        c.expect('storage', 'stored rect vs drag', outline.to_screen(mark['rect'], page), DRAG)
        c.expect('display', 'posted vs draft', c.measure(v, 'posted'), draft)
    with t.view() as v:
        c.expect('display', 'reopened vs draft', c.measure(v, 'reopened'), draft)
    stored_again(t, c, mark)
    t.unchanged()
    c.finish()


def pin_position(t):
    """A pin's lower-left tip must be on the clicked point in the draft, after Save and after reopening."""
    c = Checks(t, outline.find_pin, 'tip')
    t.notes['requested'] = PIN
    with t.view() as v:
        page, _, draft, mark = post(t, v, 'pin', lambda: v.click(*PIN), c)
        x0, _, _, y1 = mark['rect']
        c.expect('display', 'chooser draft vs click', c.boxes['draft-chooser'], PIN)
        c.expect('display', 'typed draft vs click', draft, PIN)
        c.expect('storage', 'stored point vs click', outline.to_screen([x0, y1], page), PIN)
        c.expect('display', 'posted vs draft', c.measure(v, 'posted'), draft)
    with t.view() as v:
        c.expect('display', 'reopened vs draft', c.measure(v, 'reopened'), draft)
    stored_again(t, c, mark)
    t.unchanged()
    c.finish()


def wheel_down(v, clicks):
    for _ in range(clicks):
        for down in (1, 0):
            v.x.t.XTestFakeButtonEvent(v.x.d, 5, down, 0)
            v.x.flush(0.02)


def moved(v, what, wanted):
    """Wait until the page's text satisfies wanted(box, image), then for the window to be still."""
    def probe():
        image = v.grab()
        try:
            return wanted(outline.find_text(image), image)
        except outline.OutlineError:
            return False
    wait_for(probe, what, error=HarnessError)
    v.settle()


def area_view_changes(t):
    """A saved outline must stay on the same page content as the view scrolls and zooms.

    Expected places come from the stored rect and from where the page's own
    text is in each view, not from the outline's earlier position.
    """
    c = Checks(t, outline.find_outline, 'box')
    t.notes['requested'] = DRAG
    with t.view() as v:
        page, text, _, mark = post(t, v, 'area', lambda: v.drag(*DRAG), c)
        rect = mark['rect']

        def chapter(image):     # 'Chapter 01', which no outline here touches
            x, y, _, w = text
            return pixels(image)[y:w, x:x + 150].max(2) < 110

        first = chapter(Image.open(v.evidence / 'open.png'))

        def on_first(_, image):
            return not (chapter(image) ^ first).any()

        c.expect('storage', 'stored rect vs drag', outline.to_screen(rect, page), DRAG)

        v.key('End')
        moved(v, 'another page after End', lambda box, image: not on_first(box, image))
        image = v.snap('away')
        try:
            stray = outline.find_outline(image)['box']
        except outline.OutlineError as e:
            stray = None if e.reason == 'absent' else str(e)
        c.true('display', 'no outline on the last page', stray is None, f'found {stray}')

        v.key('Home')
        moved(v, 'the first page after Home', on_first)
        c.expect('display', 'back on page 1 vs stored', c.measure(v, 'back'), outline.to_screen(rect, page))

        def here(stage):
            now = outline.follow(page, text, outline.find_text(v.grab()))
            c.details[stage + '-page'] = [round(n, 4) for n in now]
            want = outline.to_screen(rect, now)
            if not (0 < want[0] and outline.TOOLBAR + 20 < want[1] and want[2] < SIZE[0] and want[3] < 690):
                raise HarnessError(f'The {stage} view does not show the whole area: {want}')
            return want

        wheel_down(v, 1)      # the page's top edge leaves the window, the area does not
        moved(v, 'the page to scroll', lambda box, _: box[1] < text[1] - 5)
        want = here('scrolled')
        c.expect('display', 'scrolled vs stored', c.measure(v, 'scrolled'), want)

        v.key('Home')
        moved(v, 'the first page after Home', on_first)
        v.key('Control_L', 'equal')
        moved(v, 'the page to zoom in', lambda box, _: box[2] - box[0] > text[2] - text[0] + 20)
        want = here('zoomed')
        c.expect('display', 'zoomed vs stored', c.measure(v, 'zoomed'), want)
    t.unchanged()
    c.finish()


def rendered_tint(path, page):
    """Where MuPDF itself draws the highlight, in window coordinates.

    A standard Highlight has bowed ends, so it is wider than the flat draft.
    """
    x, y, scale = page
    with pymupdf.open(path) as doc:
        p = doc[0].get_pixmap(matrix=pymupdf.Matrix(scale, scale), alpha=False)
    sheet = Image.new('RGB', SIZE, 'white')
    sheet.paste(Image.frombytes('RGB', (p.width, p.height), p.samples), (round(x), round(y)))
    return outline.find_tint(sheet)['box']


def text_position(t, destination):
    """A comment on a selected word must stay on that word after Save and after reopening."""
    c = Checks(t, outline.find_tint, 'box')
    with t.view() as v:
        page, _ = page_of(v)
        v.click(454, 277, count=2)
        v.settle()
        v.comment_tool()
        v.choose(destination)
        v.type(NOTE)
        v.move(*AWAY)
        draft = c.measure(v, 'draft-typed')
        with pymupdf.open(t.pdf) as doc:
            word, = [w[:4] for w in doc[0].get_text('words') if w[4] == 'specimen']
        # Line height may differ between readers, but the sides are the word's own.
        x0, _, x1, _ = outline.to_screen(word, page)
        c.expect('display', 'draft sides vs word', draft and draft[::2], [x0, x1])
        v.save()
        if destination == 'local':
            mark, = t.wait_comments(NOTE)
            sx0, _, sx1, _ = outline.to_screen(mark['rect'], page)
            c.expect('storage', 'stored sides vs word', [sx0, sx1], [x0, x1])
        else:
            t.wait_annotations(lambda rows: sum(map(len, rows)) == 1, 'one annotation in the PDF')
        v.no_card()
        want, name = (draft, 'draft') if destination == 'local' else (rendered_tint(t.pdf, page), 'MuPDF render')
        c.expect('display', f'posted vs {name}', c.measure(v, 'posted'), want)
    with t.view() as v:
        c.expect('display', f'reopened vs {name}', c.measure(v, 'reopened'), want)
    c.finish()


def text_position_local(t):
    text_position(t, 'local')


def text_position_pdf(t):
    text_position(t, 'pdf')


CASES = [('area-outline', area_outline), ('pin-position', pin_position), ('area-view-changes', area_view_changes),
         ('text-position-local', text_position_local), ('text-position-pdf', text_position_pdf)]
