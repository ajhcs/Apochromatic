"""Marks made while the private copy of the PDF is held, fails, or finds the file changed.

slowdisk.c holds the copy the app makes before the first edit. What cannot be kept must not look as if it
was: no stroke on the page, no mark in a new place, and the tool and the message have to say so.
"""
import shutil

from . import conflict as cf
from . import editing as ed
from . import embedded as em
from . import saving as sv
from ..core import *

COPY = ' (private copy)'                # as slowdisk.c calls it, with or without a name
PAPER = (150, 520, 520, 660)            # blank on page 1, where all marks here go, above any message
START, END = (200, 580), (420, 640)     # pressed and let go, below the markup bar
# Name, the clicks in the markup bar, what the PDF gets.
TOOLS = [('pen', [(103, 64)], 'Ink'), ('underline', [(165, 64), (167, 230)], 'Ink')]


class Copy(sv.Disk):
    def __init__(self, t):
        super().__init__(t)
        self.hold(COPY)

    def ready(self):
        self.release()
        time.sleep(.3)

    def broken(self):
        self.fail(COPY)
        self.release()
        wait_for(lambda: self.log('failed'), 'the copy to fail', error=HarnessError)


def paper(v):
    return pixels(v.grab().crop(PAPER))


def ink(v, before):
    """How many pixels of the paper changed."""
    return int((np.abs(paper(v) - before).max(2) > 40).sum())


def arm(v, clicks):
    for at in clicks:
        v.click(*at)
        v.settle()


def bar(v):
    v.key('Control_L', 'Shift_L', 'a')
    v.settle()


def lit(v, at):
    """Whether the button of a tool in the markup bar shows as chosen."""
    x, y = at
    v.move(700, 350)                    # a button under the pointer looks chosen
    time.sleep(.4)
    return bool(pixels(v.grab().crop((x - 14, y - 12, x - 11, y + 12))).mean() < 244)


def press(v, start=START, end=END, steps=10):
    v.move(*start)
    v.x.button(True)
    for i in range(1, steps + 1):
        v.move(*(round(a + (b - a) * i / steps) for a, b in zip(start, end)))


def kinds(t):
    return [kind for page in t.annotations() or [] for kind, _ in page]


def still_reading(v):
    """The view turns, zooms and comes back while the copy is held."""
    first = pixels(v.grab())
    for there, back in ((('Next',), lambda: v.key('Prior')),
                        (('Control_L', 'equal'), lambda: v.click(376, 22))):    # to the width again
        v.key(*there)
        wait_for(lambda: (np.abs(pixels(v.grab()) - first).max(2) > 40).sum() > 500, 'the view to answer', 2)
        back()
        time.sleep(.3)
    v.key('Home')
    v.settle()


def finish(t, original, *want):
    """What is on disk in the end: the original pages and exactly these marks."""
    check(sorted(kinds(t)) == sorted(want), f'The PDF has {kinds(t)}, not {list(want)}')
    cf.pages_of(original, range(1, 7), t.pdf)
    check(not cf.copies(t), 'A copy was made')


def prepared(t):
    cf.rich_pdf(t.pdf)
    return cf.drawn(t.pdf), cf.streams(t.pdf)


def waiting(t):
    """A tool pressed too soon draws nothing, says so and works a moment later."""
    for name, clicks, kind in TOOLS:
        original, known = prepared(t), sha256(t.pdf)
        shutil.rmtree(t.scratch / 'd', ignore_errors=True)
        disk = Copy(t)
        with t.view() as v:
            bar(v)
            before = paper(v)
            arm(v, clicks)
            disk.wait_held()
            press(v)
            v.snap(name + '-pressed')
            drawn = ink(v, before)
            v.x.button(False)
            time.sleep(.3)
            v.snap(name + '-let-go')
            check(drawn < 30, f'{name}: {drawn} pixels were drawn although the PDF could not take them')
            check(ed.notice_showing(v), f'{name}: nothing says that the PDF is not ready')
            still_reading(v)
            check(sha256(t.pdf) == known, 'The PDF changed')
            v.settle()
            disk.ready()
            v.settle()
            check(not ed.notice_showing(v), f'{name}: the message stays when it is no longer true')
            check(ink(v, before) < 30, f'{name}: the refused stroke appeared later')
            press(v)
            check(ink(v, before) > 100, f'{name}: the next stroke does not show')
            v.x.button(False)
            wait_for(lambda: kinds(t) == [kind], f'one {name} in the PDF', 8, detail=lambda: str(kinds(t)))
        finish(t, original, kind)


def let_through(t):
    """The copy is ready in the middle of a press. The rest of that press is no stroke."""
    original, disk = prepared(t), Copy(t)
    with t.view() as v:
        bar(v)
        before = paper(v)
        arm(v, TOOLS[0][1])
        disk.wait_held()
        press(v)
        disk.ready()
        for x, y in ((300, 600), (240, 560), (380, 650)):
            v.move(x, y)
        v.snap('late')
        check(ink(v, before) < 30, 'Half a stroke was drawn')
        v.x.button(False)
        time.sleep(2)
        check(not kinds(t), f'Half a stroke was saved: {kinds(t)}')
    finish(t, original)


def failing(t):
    """The copy fails. The tool is put down, the reason shows, and choosing it again works."""
    original, known, disk = prepared(t), sha256(t.pdf), Copy(t)
    pen = TOOLS[0][1]
    with t.view() as v:
        bar(v)
        before = paper(v)
        arm(v, pen)
        disk.wait_held()
        v.snap('chosen')
        check(lit(v, pen[0]), 'The pen does not show as chosen')
        press(v)
        v.snap('pressed')
        drawn = ink(v, before)
        disk.broken()
        wait_for(lambda: ed.notice_showing(v), 'the failure to be reported')
        for x, y in ((300, 600), (240, 560)):
            v.move(x, y)
        v.x.button(False)
        v.settle()
        v.snap('failed')
        check(drawn < 30, f'{drawn} pixels were drawn and then lost')
        check(not lit(v, pen[0]), 'The pen still shows as chosen')
        press(v)
        v.x.button(False)
        v.settle()
        check(ink(v, before) < 30, 'A pen that was put down draws')
        check(sha256(t.pdf) == known, 'The PDF changed')
        disk.work()
        ed.quiet(v)
        arm(v, pen)
        v.settle()
        press(v)
        v.x.button(False)
        wait_for(lambda: kinds(t) == ['Ink'], 'the stroke of the second try', 8)
    finish(t, original, 'Ink')


def outside(t):
    """Another program writes over the PDF while the copy is held. Nothing drawn goes there or seems kept."""
    prepared(t)
    data, known = cf.unrelated(t), sha256(t.pdf)
    disk, pen = Copy(t), TOOLS[0][1]
    with t.view() as v:
        bar(v)
        before = paper(v)
        arm(v, pen)
        disk.wait_held()
        press(v)
        v.snap('pressed')
        drawn = ink(v, before)
        external = cf.write_into(t, data, known)
        disk.release()
        v.x.button(False)
        wait_for(lambda: ed.notice_showing(v), 'the refusal to be reported')
        time.sleep(1.8)
        v.settle()
        v.snap('refused')
        check(drawn < 30, f'{drawn} pixels were drawn and then lost')
        check(not lit(v, pen[0]), 'The pen still shows as chosen')
        for _ in range(2):              # each new try is refused the same way
            ed.quiet(v)
            arm(v, pen)
            press(v)
            check(ink(v, before) < 30, 'A stroke was drawn for a PDF that is gone')
            v.x.button(False)
            wait_for(lambda: ed.notice_showing(v), 'the refusal to be reported again')
        cf.left_alone(t, external)
        check(not cf.button(v), 'Nothing was edited, but a copy is offered')
    cf.outside_whole(t, external, 'Volume')
    check(not cf.copies(t), 'A copy was made')


GRIP, GOAL = (300, 578), (420, 640)     # on the line of `with_line` and where it goes


def with_line(t):
    """A PDF with a thick line on page 1 to move."""
    prepared(t)
    with pymupdf.open(t.pdf) as doc:
        line = doc[0].add_ink_annot([[(110, 297), (240, 320)]])
        line.set_border(width=6)
        line.set_colors(stroke=(.8, .1, .1))
        line.update()
        doc.save(t.scratch / 'line.pdf')
    (t.scratch / 'line.pdf').replace(t.pdf)
    return cf.drawn(t.pdf), cf.streams(t.pdf)


def place(t):
    return cf.marks(t.pdf)[0][0][0][3]


def moving(t):
    """An old mark is moved while the copy is held: let go too soon it stays, held on it follows."""
    original, at, known = with_line(t), None, sha256(t.pdf)
    at, disk = place(t), Copy(t)
    with t.view() as v:
        before = paper(v)
        press(v, GRIP, GOAL)
        time.sleep(.4)
        v.snap('held')
        moved = ink(v, before)
        v.x.button(False)
        disk.wait_held()
        time.sleep(.3)
        v.snap('let-go')
        t.notes['moved'] = moved
        check(moved < 900, f'The mark moved although the PDF could not take it ({moved} pixels)')
        check(ed.notice_showing(v), 'Nothing says that the PDF is not ready')
        check(not find_cards(v.grab()), 'A move that was let go counted as a click')
        press(v, GRIP, GOAL)
        disk.ready()
        v.settle()
        v.snap('follows')
        check(ink(v, before) > 900, 'The mark does not follow the pointer once it can')
        check(sha256(t.pdf) == known, 'The PDF changed before the mark was let go')
        v.x.button(False)
        wait_for(lambda: place(t) != at, 'the moved mark in the PDF', 8)
    now, scale = place(t), ed.SCALE
    dx, dy = (GOAL[0] - GRIP[0]) / scale, -(GOAL[1] - GRIP[1]) / scale
    shift = [b - a for a, b in zip(at, now)]
    check(all(abs(s - (dy if i % 2 else dx)) < 2 for i, s in enumerate(shift)), f'The mark went by {shift[:2]}')
    finish(t, original, 'Ink')


def moving_fails(t):
    """The copy fails under a move. The mark is shown where it is."""
    original, known = with_line(t), sha256(t.pdf)
    disk = Copy(t)
    with t.view() as v:
        before = paper(v)
        press(v, GRIP, GOAL)
        time.sleep(.4)
        v.x.button(False)
        disk.wait_held()
        disk.broken()
        time.sleep(.5)                  # by now the message that it is not ready has gone
        v.snap('reason')
        check(ed.notice_showing(v), 'The failure was not reported')
        time.sleep(1.3)
        ed.quiet(v)
        v.key('Escape')
        v.settle()
        v.snap('failed')
        check(sha256(t.pdf) == known, 'The PDF changed')
        check(ink(v, before) < 30, 'The mark is shown where it is not')
        disk.work()
        at = place(t)
        press(v, GRIP, GOAL)
        time.sleep(.3)
        v.x.button(False)
        wait_for(lambda: place(t) != at, 'the move of the second try', 8)
    finish(t, original, 'Ink')


def destination(t):
    """The destination is changed in the card of a comment, with text in it or not, and typing goes straight on."""
    cf.rich_pdf(t.pdf)
    kept = dict(pdf=[], local=[])
    row = dict(local=66, pdf=118)
    for n, (first, then, text) in enumerate((('local', 'pdf', ''), ('pdf', 'local', ''), ('local', 'pdf', 'old '),
                                             ('pdf', 'local', 'old '))):
        with t.view() as v:
            v.comment_tool()
            v.click(150 + 180 * n, 160)
            x, y, _, w = v.card()
            v.choose(first)
            v.type(text)
            v.click(x + 45, w - 23)     # the menu of the card, then the other row
            v.settle()
            v.snap(f'menu-{n}')
            v.click(x + 150, y + row[then])
            v.type(f'typed {n}')        # with no pause
            v.settle()
            v.snap(f'typed-{n}')
            before = dict(pdf=sha256(t.pdf), local=[p.read_bytes() for p in t.review_files()])
            v.save()
            v.no_card()
            kept[then].append(f'{text}typed {n}')
            wait_for(lambda: cf.notes(t.pdf) == sorted(kept['pdf']) and
                     sorted(c['contents'] for c in t.comments()) == sorted(kept['local']),
                     'the comment where it was sent', 8)
            time.sleep(1.8)
        # An unsaved remap of the review may follow a changed PDF, a local comment never touches the PDF.
        if then == 'local':
            check(sha256(t.pdf) == before['pdf'], 'A local comment changed the PDF')
        with t.view() as v:
            v.settle()
            marks = v.copy_marks()
            check(all(c in marks for c in kept['pdf'] + kept['local']), f'Reopened, it has {marks!r}')
    check(sorted(c['contents'] for c in t.comments()) == sorted(kept['local']), f'The review has {t.comments()}')


def let_go(case):
    """A failure with the button down would leave it down for the cases after this one."""
    def run(t):
        try:
            case(t)
        finally:
            t.x.button(False)
    return run


CASES = [('pending-tools', waiting), ('pending-let-through', let_through), ('pending-fails', failing),
         ('pending-outside', outside), ('pending-move', moving), ('pending-move-fails', moving_fails),
         ('destination-changed', destination)]
CASES = [(name, let_go(case)) for name, case in CASES]
