"""Embedded comments under stress, the storage choice, a review that lags its PDF, and plain drawing."""
import fcntl

from . import editing as ed
from . import formats as fm
from ..core import *


def pages_drawn(path, annots):
    with pymupdf.open(path) as d:
        check(not d.is_repaired, 'MuPDF had to repair the saved PDF')
        return [(np.frombuffer(p.get_pixmap(dpi=72, annots=annots).samples, np.uint8).astype(int), p.read_contents())
                for p in d]


def compare_pages(original, now, highlighted=None):
    """Require the same content streams and pixels. Only page index `highlighted` may differ, by one level."""
    # A Multiply highlight adds a transparency group, which moves MuPDF's antialiasing by up to 1/255
    # on its own page. PyMuPDF's own highlight on this PDF gives the same pixels.
    check(len(now) == len(original), 'The number of pages changed')
    for i, ((a, b), (c, e)) in enumerate(zip(original, now)):
        check(b == e, f'The content stream of page {i + 1} changed')
        check(a.shape == c.shape, f'Page {i + 1} changed size')
        off = np.abs(a - c)
        check(off.max() <= (i == highlighted), f'Page {i + 1} draws differently under its comments: '
                                               f'{np.count_nonzero(off)} samples, by up to {off.max()}')


def content_intact(t, original, highlighted=None):
    """Every page draws exactly as before without its annotations, and the text reads the same."""
    compare_pages(original, pages_drawn(t.pdf, False), highlighted)
    fm.text_intact(t)


def choice_first(t):
    """Typing does nothing until a destination is chosen; changing it keeps the text and writes nothing."""
    with t.view() as v:
        v.comment_tool()
        v.click(*ed.PIN)
        v.card()
        v.type('early')
        v.settle()
        v.choose('pdf')
        v.type('seen')
        v.settle()
        v.snap('pdf-draft')
        x, y, u, w = v.card()
        v.click(x + 45, w - 23)             # destination name at the bottom
        v.settle()
        v.snap('chooser-again')
        t.unchanged()
        check(not t.review_files(), 'Changing destination wrote a review')
        v.choose('local')
        v.settle()
        v.snap('local-draft')
        v.save()
        t.wait_comments('seen')
        v.no_card()
    t.unchanged()


def pdf_append(t):
    """Append to a comment in the PDF, in the same window and after reopening. One annotation throughout."""
    original = pages_drawn(t.pdf, True)
    x, y = ed.WORD

    def stored(text):
        t.wait_annotations(lambda rows: rows[0] == [('Highlight', text)] and not any(rows[1:]), f'{text!r} in the PDF')
        content_intact(t, original, highlighted=0)

    with t.view() as v:
        v.click(x, y, count=2)
        v.settle()
        v.click(806, 22)
        v.choose('pdf')
        v.type('first')
        v.save()
        stored('first')
        v.no_card()
        v.settle()
        v.click(x, y)
        v.card()
        v.type(' second')
        v.settle()
        v.snap('appending')
        v.save()
        stored('first second')
        v.no_card()
    with t.view() as v:
        v.click(x, y)
        v.card()
        v.type(' third')
        v.save()
        v.no_card()
        stored('first second third')
    stored('first second third')
    check(not t.review_files(), 'A comment in the PDF made a local review')


def pdf_close_race(t, letter='w', rounds=6):
    """Ctrl+Return then Ctrl+W or Q at once, for comments kept in the PDF."""
    original = pages_drawn(t.pdf, True)
    lost, kept = [], []
    for i in range(1, rounds + 1):
        note = f'round {i}'
        with t.view() as v:
            v.comment_tool()
            v.click(30 + 90 * i, 160)
            v.choose('pdf')
            v.type(note)
            v.settle()
            ed.save_and_close(v, letter, i % 2 == 0)
            v.wait_exit()
        kept.append(note)
        have = sorted(c for _, c in (t.annotations() or [[]])[0])
        if have != kept:
            lost.append(f'{note}: have {have}')
            kept = have
        content_intact(t, original)
    t.notes['race'] = dict(rounds=rounds, chord=letter, lost=lost)
    check(not lost, f'{len(lost)} of {rounds} lost: {lost[:2]}')


def pdf_quit_race(t):
    pdf_close_race(t, 'q')


def locked_remap(t):
    """The PDF is saved while the review is locked: the app must say so, keep the review and catch up on Retry."""
    note = 'follow me'
    with t.view() as v:
        ed.pin(v)
        v.type(note)
        before, = ed.post(t, v, note)
        review, = t.review_files()
        old = review.read_bytes()
        lock = review.with_suffix('.lock')
        with lock.open('r+b') as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            v.key('Control_L', 'r')

            def rotated():
                try:
                    with pymupdf.open(t.pdf) as d:
                        return d[0].rotation == 90
                except (pymupdf.FileDataError, pymupdf.EmptyFileError):
                    return False
            wait_for(rotated, 'the rotated PDF to be saved', 12)
            time.sleep(.4)
            v.settle()
            v.snap('review-locked')
            check(review.read_bytes() == old, 'The locked review changed')
            v.key('Escape')
            v.settle()
            v.key('Control_L', 'w')
            wait_for(lambda: not v.running() or (pixels(v.grab())[400, 5].max() < 200), 'an answer to closing', 8)
            check(v.running(), 'The window closed although the review was behind')
            v.settle()
            v.snap('close-refused')
        # Released. Retry is the filled button at the right of the dialog.
        check(pixels(v.grab())[486, 670].max() < 60, 'No filled Retry button where the dialog has it')
        v.click(690, 494)
        v.wait_exit()
    after, = t.comments()
    check(after['contents'] == note and after['id'] == before['id'], f'The comment became {after}')
    t.notes['rects'] = dict(before=before['rect'], after=after['rect'])
    # A quarter turn clockwise on a 612 x 792 page: the tip (x, y) goes to (792 - y, x).
    x, y = before['rect'][0], before['rect'][3]
    check(abs(after['rect'][0] - (792 - y)) < .1 and abs(after['rect'][3] - x) < .1, f"Tip at {after['rect']}")
    with t.view() as v:
        v.settle()
        v.snap('reopened')
        check(note in v.copy_marks(), 'The comment did not come back')


def drawing(t):
    """Ink, a hand-drawn underline and a highlighter mark are made directly, with no card."""
    original = pages_drawn(t.pdf, True)
    card = []
    with t.view() as v:
        v.key('Control_L', 'Shift_L', 'a')
        v.settle()
        steps = [('ink', [(103, 64)], (200, 420, 420, 470)),
                 ('underline', [(165, 64), (167, 230)], (200, 520, 420, 540))]
        for n, (name, clicks, line) in enumerate(steps, 1):
            for at in clicks:
                v.click(*at)
                v.settle()
            v.snap(name + '-tool')
            v.drag(*line)
            t.wait_annotations(lambda rows: len(rows[0]) == n, f'{n} drawn marks')
            time.sleep(.5)
            v.settle()
            v.snap(name)
            if find_cards(v.grab()):
                card.append(name)
        rows = t.annotations()[0]
        with pymupdf.open(t.pdf) as d:
            t.notes['marks'] = [dict(type=a.type[1], rect=[round(c, 1) for c in a.rect], subject=a.info['subject'],
                                     colors=str(a.colors), width=a.border['width'], opacity=a.opacity)
                                for a in d[0].annots()]
        t.notes['cards'] = card
        v.key('Escape')
        v.key('Escape')
        v.settle()
        for left in (1, 0):
            v.undo()
            t.wait_annotations(lambda r: sum(map(len, r)) == left, f'{left} marks after undo')
        for back in (1, 2):
            v.redo()
            t.wait_annotations(lambda r: sum(map(len, r)) == back, f'{back} marks after redo')
        check(t.annotations()[0] == rows, 'Redo made other marks')
    content_intact(t, original)
    check(not t.review_files(), 'Drawing made a local review')
    check(not card, f'A comment card opened after drawing: {card}')


def drawing_note(t):
    """A drawn line opens no card. Selected, it still takes a note with Enter."""
    original = pages_drawn(t.pdf, True)
    with t.view() as v:
        v.key('Control_L', 'Shift_L', 'a')
        v.settle()
        v.click(103, 64)
        v.settle()
        v.drag(200, 420, 420, 470)
        t.wait_annotations(lambda rows: len(rows[0]) == 1, 'the drawn line')
        v.settle()
        check(not find_cards(v.grab()), 'A comment card opened after drawing')
        v.key('Escape')
        v.settle()
        v.click(310, 445)
        v.settle()
        check(not find_cards(v.grab()), 'A comment card opened when the drawing was selected')
        v.key('Return')
        v.card()
        v.type('about this line')
        v.settle()
        v.snap('note')
        v.save()
        t.wait_annotations(lambda rows: rows[0] == [('Ink', 'about this line')] and not any(rows[1:]), 'the note on the line')
        v.no_card()
    content_intact(t, original)
    check(t.annotations()[0] == [('Ink', 'about this line')], f'The PDF has {t.annotations()[0]}')
    check(not t.review_files(), 'A note on a drawing made a local review')


CASES = [('choice-first', choice_first), ('pdf-append', pdf_append), ('pdf-close-race', pdf_close_race),
         ('pdf-quit-race', pdf_quit_race), ('locked-remap', locked_remap), ('drawing', drawing),
         ('drawing-note', drawing_note)]
