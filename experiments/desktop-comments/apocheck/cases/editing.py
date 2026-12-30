"""Create, cancel, edit, delete, undo and close: what a comment is after each step.

All of these use the separate Local file, so the PDF must keep its bytes.
Page coordinates become window coordinates through the layout the app opens
with (fit width at 1060x760), which SCALE and ORIGIN describe.
"""
import fcntl
import re
import signal

from .. import outline
from ..core import *

# Fit reserves half a pixel against overflow and centres the sheet. Rounding
# the scale to 1.68 puts the pin's top on the other side of the 5.5% boundary.
PAGE_WIDTH = SIZE[0] - 2 * 16 - 0.5
SCALE, ORIGIN = PAGE_WIDTH / 612, ((SIZE[0] - PAGE_WIDTH) / 2, 60)
WORD = (454, 272)                   # on "specimen", page 1
PIN = (355, 160)                    # blank paper above the sentence
AREA = (395, 248, 525, 307)         # around "specimen"
NOTICE = (240, 706, 780, 738)       # inside the message strip at the bottom


# ------------------------------------------------------------------ helpers

def window_point(x, y):
    return round(ORIGIN[0] + x * SCALE), round(ORIGIN[1] + y * SCALE)


def notice_showing(v):
    """Whether the bottom strip holds a message. The paper there is blank."""
    return int((pixels(v.grab().crop(NOTICE)).max(2) < 110).sum()) > 60


def quiet(v):
    """Dismiss the message at the bottom, if any."""
    if notice_showing(v):
        v.click(806, 722)
        wait_for(lambda: not notice_showing(v), 'the dismissed message to go')
        v.move(SIZE[0] // 2, 500)
        v.settle()


def pin(v, at=PIN, first=True):
    """Arm and click. `first`: this window has not been told where comments go."""
    v.comment_tool()
    v.click(*at)
    if first:
        return v.choose('local')
    return v.card()


def area(v):
    v.comment_tool()
    v.drag(*AREA)
    return v.choose('local')


def word(v, first=True):
    v.click(*WORD, count=2)
    v.settle()
    v.click(806, 22)
    return v.choose('local') if first else v.card()


def all_pages(v):
    v.key('Control_L', 'Shift_L', 'a')
    v.settle()
    v.key('Control_L', 'a')
    v.settle()
    v.snap('selected')
    v.click(806, 22)
    v.card(timeout=15)              # it waits for the text of all pages
    return v.choose('local')


def post(t, v, *texts):
    """Save the open card and wait until exactly `texts` are stored and shown."""
    v.save()
    stored = t.wait_comments(*texts)
    v.no_card()
    v.settle()
    return stored


def step(t, v, action, *texts):
    """Undo or redo, then wait for the stored result and the screen."""
    action()
    stored = t.wait_comments(*texts)
    v.settle()
    return stored


def open_saved(v, mark):
    """Click a stored comment's target on page 1 and wait for its card."""
    check(mark['page'] == 0, f'The comment moved to page {mark["page"] + 1}')
    x0, y0, x1, y1 = mark['rect']
    v.settle()
    v.click(*window_point((x0 + x1) / 2, (y0 + y1) / 2))
    return v.card()


def marks_in(clip, pdf='Review.pdf'):
    """Copy marks text as [{page, does, Marked, Before, After, Within, Change}]."""
    head, *blocks = re.split(r'\n(?=\d+\. Page )', clip)
    found = []
    for n, block in enumerate(blocks, 1):
        m = re.match(r'(\d+)\. Page (\d+), (.+)', block)
        check(m and int(m[1]) == n, f'Copy marks entry {n} reads {block[:80]!r}')
        row = dict(page=int(m[2]), does=m[3])
        for name, value in re.findall(r'^   (\w+): +(.*)$', block, re.M):
            row[name] = value
        found.append(row)
    want = f'{len(found)} mark{"" if len(found) == 1 else "s"} to act on in {pdf}'
    check(found and head.strip() == want, f'Copy marks starts {head[:80]!r} for {len(found)} entries')
    return found


def same(before, after, what):
    key = lambda m: m['id']
    check(sorted(before, key=key) == sorted(after, key=key), f'{what}: {before[:2]} became {after[:2]}')


def nothing_stored(t):
    t.unchanged()
    check(not t.review_files(), f'A cancelled comment left a review file: {t.comments()}')
    rows = t.annotations()
    check(rows is not None and not any(rows), f'A cancelled comment is in the PDF: {rows}')


def blank_window(t, v, before=None):
    """No marks here: Copy marks says so and copies nothing."""
    v.move(SIZE[0] // 2, 500)
    now = v.settle()
    if before is not None:
        top = (0, 44, 1040, 690)
        moved = np.abs(pixels(now.crop(top)) - pixels(before.crop(top))).max(2) > 24
        check(not moved.any(), f'{int(moved.sum())} page pixels differ after cancelling')
    quiet(v)
    v.x.clipboard_reset()
    v.key('Control_L', 'Shift_L', 'm')
    wait_for(lambda: notice_showing(v), 'the message that there are no marks')
    check(v.x.clipboard() is None, f'Copy marks found something: {v.x.clipboard()!r}')


def cancelled(t, act):
    """Run `act` in a window, then require no trace of it there, after closing and after reopening."""
    with t.view() as v:
        v.move(SIZE[0] // 2, 500)
        clean = v.settle()
        act(v)
        v.no_card()
        v.snap('cancelled')
        blank_window(t, v, clean)
    nothing_stored(t)
    with t.view() as v:
        blank_window(t, v, clean)
        v.snap('reopened')
    nothing_stored(t)


# ------------------------------------------------------------------- cancel

def cancel_armed(t):
    def act(v):
        v.comment_tool()
        v.key('Escape')
        v.settle()
        v.click(*PIN)               # no longer places anything
        v.settle()
        check(not find_cards(v.grab()), 'A click still placed a comment after Escape')
        v.comment_tool()            # the same click does when armed
        v.click(*PIN)
        v.card()
        v.key('Escape')
    cancelled(t, act)


def cancel_chooser(t):
    def act(v):
        v.comment_tool()
        v.click(*PIN)
        v.card()
        v.snap('chooser')
        v.key('Escape')
    cancelled(t, act)


def cancel_draft(t):
    def act(v):
        pin(v)
        v.type('never keep this')
        v.settle()
        v.snap('draft')
        v.key('Escape')
    cancelled(t, act)


def close_refused(v, *chord):
    """before_close(): a typed draft needs its own Save or Cancel, so the window stays and says so."""
    # Let an earlier message expire by itself: dismissing it would take the focus from the card.
    wait_for(lambda: not notice_showing(v), 'the last message to go', 15)
    v.key(*chord)
    wait_for(lambda: not v.running() or notice_showing(v), 'the app to answer a close request')
    v.settle()
    check(v.running(), f'{"+".join(chord)} closed the app and lost an unsaved comment')
    v.card()


def close_with_draft(t):
    with t.view() as v:
        word(v)
        v.type('keep this draft')
        v.settle()
        close_refused(v, 'Control_L', 'w')
        v.snap('refused-close')
        close_refused(v, 'Control_L', 'q')
        v.snap('refused-quit')
        check(not t.review_files(), 'An unsaved draft was stored by a refused close')
        post(t, v, 'keep this draft')       # still all there
    t.wait_comments('keep this draft')
    t.unchanged()


def close_after_cancel(t):
    with t.view() as v:
        word(v)
        v.type('drop this draft')
        v.settle()
        close_refused(v, 'Control_L', 'w')
        v.key('Escape')
        v.no_card()
        v.settle()
        v.close('Control_L', 'w')
    nothing_stored(t)


# ------------------------------------------------------------------- create

def created(t, begin, note, kind, expect):
    """Derive expectations before saving, then check storage and Copy marks twice."""
    with t.view() as v:
        begin(v)
        v.type(note)
        v.settle()
        draft = v.snap('draft')
        if callable(expect):
            expect = expect(draft)
        stored = post(t, v, *([note] * len(expect)))
        v.snap('saved')
        t.unchanged()
        pages = sorted(m['page'] + 1 for m in stored)
        check(pages == [row['page'] for row in expect], f'Comments are stored on pages {pages}')
        kinds = {m['target'] for m in stored}
        check(kinds == {kind}, f'Stored targets are {kinds}, not {kind}')
        clip = v.copy_marks()
        t.notes['copy_marks'] = clip if len(clip) < 1500 else clip[:1500] + ' [...]'
        found = marks_in(clip)
        want = [dict(row, Change=note) for row in expect]
        check(found == want, f'Copy marks has {[f for f in found if f not in want][:2]}, not '
                             f'{[w for w in want if w not in found][:2]} ({len(found)} of {len(want)})')
    t.unchanged()
    with t.view() as v:
        same(stored, t.comments(), 'Comments after reopening')
        v.snap('reopened')
        again = v.copy_marks()
        check(again == clip, f'Copy marks after reopening differs: {again[:300]!r}')
    same(stored, t.comments(), 'Comments after closing again')
    t.unchanged()
    return stored


def on_words(t, mark, words):
    """The stored target covers `words` on its page, as MuPDF finds them, and no more."""
    with pymupdf.open(t.pdf) as doc:
        rect, = doc[mark['page']].search_for(words)
    x0, y0, x1, y1 = mark['rect']
    check(abs(x0 - rect.x0) < 3 and abs(x1 - rect.x1) < 3 and y0 < rect.y1 - 5 and y1 > rect.y0 + 5,
          f'The target {mark["rect"]} on page {mark["page"] + 1} is not on {words!r} at {tuple(rect)}')


SPECIMEN = dict(page=1, Marked='“specimen”', Before='“Chapter 01 contains”', After='“number 1001 for review.”')


def blank_pin(measurement):
    """Predict the pin from the click and the draft, independently of the file and clipboard."""
    # The prototype used 24 pt. The compact pin follows the 16 pt PDF icon.
    side = round(measurement['side'] / SCALE)
    check(side in (16, 24), f'Unexpected pin size in the draft: {measurement}')
    check(max(abs(a - b) for a, b in zip(measurement['tip'], PIN)) <= outline.TOLERANCE,
          f'Draft tip {measurement["tip"]} missed the click at {PIN}')
    x, y = (PIN[0] - ORIGIN[0]) / SCALE, (PIN[1] - ORIGIN[1]) / SCALE
    rect = [x, y - side, x + side, y]
    a, c, b, d = (round(n * 100 / length) for n, length in zip(rect, (612, 792, 612, 792)))
    place = f"no text, but the area from {a}% to {b}% of the page's width and {c}% to {d}% of its height"
    return rect, place


def create_pin(t):
    def expect(draft):
        measurement = outline.find_pin(draft)
        t.notes['pin_draft'] = measurement
        t.notes['expected_rect'], place = blank_pin(measurement)
        return [dict(page=1, does='note placed here', Marked=place)]

    mark, = created(t, pin, 'check item', 'pin', expect)
    expected = t.notes['expected_rect']
    check(len(mark['rect']) == 4 and all(abs(a - b) < 1 for a, b in zip(mark['rect'], expected)),
          f'Expected pin at {expected}, stored {mark["rect"]}')


def create_pin_on_text(t):
    created(t, lambda v: pin(v, WORD), 'check this one', 'pin',
            [dict(page=1, does='note placed here', Marked=f'“{sentence(1)}”')])


def create_area(t):
    created(t, area, 'use sample', 'area', [dict(SPECIMEN, does='boxed')])


def create_word(t):
    mark, = created(t, word, 'new word', 'text', [dict(SPECIMEN, does='highlighted')])
    on_words(t, mark, 'specimen')


def create_all(t):
    marks = created(t, all_pages, 'all twelve', 'text',
                    [dict(page=i, does='highlighted', Marked=f'“{sentence(i)}”') for i in range(1, PAGES + 1)])
    for mark in marks:
        on_words(t, mark, sentence(mark['page'] + 1))


# --------------------------------------------------------------------- edit

def texts_of(t):
    return [m['contents'] for m in t.comments()]


def edit_twice(t):
    a, b, c = 'use one sample', 'use one sample and write', 'use one sample and write the result'
    with t.view() as v:
        word(v)
        v.type(a)
        first, = post(t, v, a)
        for chord, old, new in ((('Control_L', 'End'), a, b), (('End',), b, c)):
            open_saved(v, t.comments()[0])
            v.key(*chord)           # edit-caret looks at where it opens
            v.type(new[len(old):])
            v.settle()
            v.snap(f'edit-{len(new)}')
            mark, = post(t, v, new)
            same([dict(first, contents=new)], [mark], 'More than the text changed')
        for action, text in ((v.undo, b), (v.undo, a), (v.undo, None),
                             (v.redo, a), (v.redo, b), (v.redo, c)):
            marks = step(t, v, action, *([text] if text else []))
            if text:
                same([dict(first, contents=text)], marks, 'Undo or redo changed more than the text')
        v.snap('redone')
        row, = marks_in(v.copy_marks())
        check(row['Change'] == c, f'Copy marks has the text {row["Change"]!r}')
    with t.view() as v:
        same([dict(first, contents=c)], t.comments(), 'The edited comment after reopening')
        open_saved(v, t.comments()[0])
        v.snap('reopened')
    t.unchanged()


def edit_caret(t):
    """open_text() puts the caret at the end of a saved comment, so typing extends it."""
    with t.view() as v:
        word(v)
        v.type('first part')
        mark, = post(t, v, 'first part')
        open_saved(v, mark)
        v.type(' second part')
        v.settle()
        v.snap('typed')
        v.save()
        got, = wait_for(lambda: texts_of(t) != ['first part'] and texts_of(t), 'the edit to be stored')
        t.notes['stored'] = got
        check(got == 'first part second part', f'Typing in a reopened comment made {got!r}')
        v.no_card()


def locked_review(t):
    """A failed local save keeps the draft and the last committed review."""
    first, second = 'keep this', 'new draft'
    with t.view() as v:
        pin(v)
        v.type(first)
        post(t, v, first)
        review, = t.review_files()
        lock = review.with_suffix('.lock')
        for path in (review, lock, review.parent):
            check(path.stat().st_mode & 0o077 == 0, f'{path.name} is readable outside the account')
        before = review.read_bytes()
        pin(v, (687, 469), first=False)
        v.type(second)
        with lock.open('r+b') as held:
            fcntl.flock(held, fcntl.LOCK_EX | fcntl.LOCK_NB)
            v.save()
            wait_for(lambda: notice_showing(v), 'a failed save notice')
            v.card()
            v.snap('locked')
            check(review.read_bytes() == before, 'A locked review changed')
            t.unchanged()
        # Retry without typing the draft again.
        stored = post(t, v, first, second)
        v.snap('retried')
    with t.view() as v:
        same(stored, t.comments(), 'Comments after retry and reopen')
        copied = sorted(m['Change'] for m in marks_in(v.copy_marks()))
        check(copied == sorted([first, second]), f'Unexpected comments after retry: {copied}')
    t.unchanged()


def edit_after_reopen(t):
    """The same edit when the comment was read back from the local file."""
    with t.view() as v:
        pin(v)
        v.type('check item')
        first, = post(t, v, 'check item')
    with t.view() as v:
        open_saved(v, first)
        v.key('Control_L', 'End')
        v.type(' please')
        mark, = post(t, v, 'check item please')
        same([dict(first, contents='check item please')], [mark], 'More than the text changed')
    same([mark], t.comments(), 'Comments after closing')
    t.unchanged()


def edit_cancel(t):
    """Escape in a saved comment keeps the saved text."""
    with t.view() as v:
        word(v)
        v.type('saved text')
        mark, = post(t, v, 'saved text')
        open_saved(v, mark)
        v.type(' not this')
        v.settle()
        v.key('Escape')
        v.no_card()
        v.settle()
        row, = marks_in(v.copy_marks())
        check(row['Change'] == 'saved text', f'Copy marks has the cancelled text {row["Change"]!r}')
    same([mark], t.comments(), 'The comment after a cancelled edit')
    t.unchanged()


# ------------------------------------------------------------- delete, undo

def delete(t):
    with t.view() as v:
        pin(v)
        v.type('stays here')
        post(t, v, 'stays here')
        word(v, first=False)
        v.type('goes away')
        both = post(t, v, 'stays here', 'goes away')
        kept, = (m for m in both if m['target'] == 'pin')
        gone, = (m for m in both if m['target'] == 'text')
        open_saved(v, gone)
        v.snap('before-delete')
        v.click_delete()
        t.wait_comments('stays here')
        v.no_card()
        v.settle()
        same([kept], t.comments(), 'The other comment')
        same(both, step(t, v, v.undo, 'stays here', 'goes away'), 'Undoing a deletion')
        v.snap('undone')
        same([kept], step(t, v, v.redo, 'stays here'), 'Redoing a deletion')
        t.unchanged()
    with t.view() as v:
        same([kept], t.comments(), 'Comments after reopening')
        row, = marks_in(v.copy_marks())
        check(row['Change'] == 'stays here', f'Copy marks still has {row["Change"]!r}')
        v.snap('reopened')
    same([kept], t.comments(), 'Comments after closing again')
    t.unchanged()


def create_undo_redo(t, begin=word, count=1):
    texts = ['take this back'] * count
    with t.view() as v:
        begin(v)
        v.type(texts[0])
        stored = post(t, v, *texts)
        step(t, v, v.undo)
        blank_window(t, v)
        same(stored, step(t, v, v.redo, *texts), 'Redoing a new comment')
        check(len(marks_in(v.copy_marks())) == count, 'Copy marks lost comments after redo')
        step(t, v, v.undo)
    check(not t.comments(), 'An undone comment came back on closing')
    with t.view() as v:
        blank_window(t, v)
    check(not t.comments(), 'An undone comment came back on reopening')
    t.unchanged()


def undo_all_pages(t):
    create_undo_redo(t, all_pages, PAGES)


# --------------------------------------------------------------- close race

def save_and_close(v, letter, held):
    """Ctrl+Return then Ctrl+letter with nothing in between.

    `held` keeps Ctrl down for both, a few milliseconds apart, as quick
    fingers do. Otherwise they are two whole chords, about 60 ms apart.
    """
    if not held:
        v.key('Control_L', 'Return', pause=0)
        v.key('Control_L', letter, pause=0)
        return
    d = v.x
    control, *codes = (d.code(k) for k in ('Control_L', 'Return', letter))
    d.t.XTestFakeKeyEvent(d.d, control, 1, 0)
    d.flush(0.02)
    for code in codes:
        d.t.XTestFakeKeyEvent(d.d, code, 1, 0)
        d.t.XTestFakeKeyEvent(d.d, code, 0, 0)
        d.flush(0.003)
    d.flush(0.02)
    d.t.XTestFakeKeyEvent(d.d, control, 0, 0)
    d.flush()


def close_race(t, letter, rounds=8):
    """Every round is a new window, a new pin and a new race, so a loss shows which one."""
    lost, kept = [], []
    for i in range(1, rounds + 1):
        note, held = f'round {i}', i % 2 == 0
        with t.view() as v:
            check(sorted(texts_of(t)) == kept, f'Reopening found {texts_of(t)}, not {kept}')
            # Far enough left that the card stays on the page, where card() can see it.
            pin(v, (30 + 70 * i, 160))
            v.type(note)
            v.settle()
            save_and_close(v, letter, held)
            try:
                v.wait_exit()
                check(sorted(texts_of(t)) == kept + [note], f'{note} is not stored after exit: {texts_of(t)}')
            except AppDefect as e:
                lost.append(f'round {i} ({"held" if held else "separate"} chords): {e}')
                if v.running():
                    v.snap(f'lost-{i}')
                    v.kill()
        kept = sorted(texts_of(t))
        t.notes['race'] = dict(chord=f'Ctrl+Return, Ctrl+{letter}', rounds=i, failed=lost)
    with t.view() as v:
        changes = sorted(row['Change'] for row in marks_in(v.copy_marks()))
        check(changes == kept, f'Copy marks after reopening has {changes}, not {kept}')
        v.snap('reopened')
    t.unchanged()
    check(not lost, f'{len(lost)} of {rounds} closes right after Save failed; {lost[0] if lost else ""}')


def close_window_after_save(t):
    close_race(t, 'w')


def quit_after_save(t):
    close_race(t, 'q')


def save_in_a_stall(t):
    """Text and Ctrl+Enter that reach a window together, as after a stall, save the comment. An empty card stays."""
    from . import saving as sv
    with t.view() as v:
        for n, text in enumerate(('one', 'more')):
            v.comment_tool()
            v.click(*(sv.SECOND, (420, 560))[n])
            v.choose('pdf') if n == 0 else v.card()
            v.save()
            v.settle()
            check(find_cards(v.grab()), 'Ctrl+Enter closed an empty card')
            v.app.send_signal(signal.SIGSTOP)
            try:
                v.type(text)
                v.save()
                time.sleep(.2)
            finally:
                v.app.send_signal(signal.SIGCONT)
            v.no_card()
            t.wait_annotations(lambda rows: sorted(c for _, c in rows[0]) == sorted(('one', 'more')[:n + 1]),
                               f'{text} in the PDF')
            v.settle()
        v.snap('saved')


CASES = [
    ('cancel-armed', cancel_armed),
    ('cancel-chooser', cancel_chooser),
    ('cancel-draft', cancel_draft),
    ('close-with-draft', close_with_draft),
    ('close-after-cancel', close_after_cancel),
    ('create-pin', create_pin),
    ('create-pin-on-text', create_pin_on_text),
    ('create-area', create_area),
    ('create-word', create_word),
    ('create-all-pages', create_all),
    ('edit-twice', edit_twice),
    ('edit-caret', edit_caret),
    ('edit-after-reopen', edit_after_reopen),
    ('locked-review', locked_review),
    ('edit-cancel', edit_cancel),
    ('delete-undo-redo', delete),
    ('create-undo-redo', create_undo_redo),
    ('undo-redo-all-pages', undo_all_pages),
    ('save-then-close-window', close_window_after_save),
    ('save-then-quit', quit_after_save),
    ('save-in-a-stall', save_in_a_stall),
]
