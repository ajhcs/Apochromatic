"""Slow and failed comment saves, held at fsync by slowdisk.c.

The delay is simulated, so these cases show what the app does while it waits, not how long a
real disk takes. A case finishes its file checks before it reports a missing explanation.
"""
import shutil
import subprocess as sp

from . import editing as ed
from . import embedded as em
from ..core import *

REVIEW, DOCUMENT = '/reviews/', '/.Review.pdf.'       # temporary files of the review and the PDF
SECOND = (687, 469)
SOURCE = Path(__file__).resolve().parent.parent / 'slowdisk.c'


class Disk:
    """Decides when, and whether, a save of matching files finishes."""

    def __init__(self, t):
        self.t, self.folder = t, t.scratch / 'd'
        self.folder.mkdir()
        shim = self.folder / 'slowdisk.so'
        if not shutil.which('cc'):
            raise HarnessError('The slow save cases need a C compiler, cc')
        sp.run(['cc', '-O2', '-Wall', '-shared', '-fPIC', '-o', shim, SOURCE, '-ldl'], check=True)
        t.env = dict(LD_PRELOAD=str(shim), APOCHECK_DISK=str(self.folder))

    def log(self, what):
        path = self.folder / 'log'
        rows = path.read_text().splitlines() if path.exists() else []
        return sum(row.startswith(what + ' ') for row in rows)

    def hold(self, what):
        self.held = self.log('held')
        (self.folder / 'hold').write_text(what)

    def wait_held(self, timeout=8):
        wait_for(lambda: self.log('held') > self.held, 'a save to reach the held disk', timeout, error=HarnessError)

    def fail(self, what):
        (self.folder / 'fail').write_text(what)

    def work(self):
        (self.folder / 'fail').unlink(missing_ok=True)

    def release(self):
        (self.folder / 'hold').unlink()


class Gaps(list):
    """Missing explanations and the like, reported once the files were checked."""

    def note(self, good, message):
        if not good:
            self.append(message)

    def explained(self, v, name):
        end = time.monotonic() + 3
        while not ed.notice_showing(v) and time.monotonic() < end:
            time.sleep(.05)
        v.snap(name)
        self.note(ed.notice_showing(v), f'{name}: nothing said that a comment was still being saved')

    def report(self, t):
        t.notes['gaps'] = list(self)
        check(not self, '; '.join(self))


def ignored_input(v):
    """Everything a reader may try meanwhile. None of it may reach the comment or make another one."""
    v.click(*SECOND)
    v.type('lost')
    v.key('Control_L', 'Alt_L', 'm')
    v.click(*SECOND)
    v.undo()
    check(not find_cards(v.grab()), 'A second comment opened during the save')


def still_reads(v):
    before = pixels(v.settle())[60:690]
    v.key('Next')
    v.settle()
    moved = np.abs(pixels(v.grab())[60:690] - before).max(2) > 24
    check(moved.sum() > 500, 'The page did not scroll during the save')
    v.key('Prior')
    v.settle()


def quiet_after(v, gaps, act):
    """An ordinary save shows no message at any time in the next second."""
    ed.quiet(v)
    act()
    end = time.monotonic() + 1.2
    while time.monotonic() < end:
        if ed.notice_showing(v):
            v.snap('fast-save-message')
            gaps.append('An ordinary save showed a message')
            return


def wait_local(t):
    """A new local comment on a slow disk: explained, ignored input stays ignored, stored once."""
    disk, gaps = Disk(t), Gaps()
    with t.view() as v:
        ed.pin(v)
        v.type('first')
        disk.hold(REVIEW)
        v.save()
        disk.wait_held()
        gaps.explained(v, 'waiting')
        ignored_input(v)
        still_reads(v)
        time.sleep(10.5)                # past the time after which messages go by themselves
        gaps.explained(v, 'still-waiting')
        check(not t.comments(), 'The comment was stored before its save finished')
        disk.release()
        first, = t.wait_comments('first')
        time.sleep(.6)
        v.settle()
        v.snap('saved')
        gaps.note(not ed.notice_showing(v), 'The message stayed after the save')
        check(not find_cards(v.grab()), 'A card opened after the save')
        ed.same([first], t.comments(), 'Input during the save changed the comment')
        ed.pin(v, SECOND, first=False)
        v.type('second')
        quiet_after(v, gaps, v.save)
        t.wait_comments('first', 'second')
        ed.step(t, v, v.undo, 'first')
        ed.step(t, v, v.redo, 'first', 'second')
        disk.hold(REVIEW)
        v.undo()
        disk.wait_held()
        gaps.explained(v, 'waiting-for-undo')
        v.undo()                        # ignored, so it must not take away the other comment too
        disk.release()
        t.wait_comments('first')
        time.sleep(.6)
        ed.same([first], t.comments(), 'A second Undo during the save')
    with t.view() as v:
        row, = ed.marks_in(v.copy_marks())
        check(row['Change'] == 'first', f'After reopening the comment reads {row["Change"]!r}')
    t.unchanged()
    gaps.report(t)


def failed_local(t, edit):
    disk, gaps = Disk(t), Gaps()
    with t.view() as v:
        ed.pin(v)
        v.type('first')
        kept = []
        if edit:
            kept = ed.post(t, v, 'first')
            ed.open_saved(v, kept[0])
            v.type(' more')
        disk.hold(REVIEW)
        disk.fail(REVIEW)
        v.save()
        disk.wait_held()
        gaps.explained(v, 'waiting')
        ignored_input(v)
        disk.release()
        v.card()
        v.snap('failed')
        gaps.note(ed.notice_showing(v), 'The failure was not reported')
        ed.same(kept, t.comments(), 'A failed save changed the review')
        v.type(' revised')              # straight on, without a click
        v.settle()
        v.snap('revised')
        disk.work()
        text = 'first more revised' if edit else 'first revised'
        stored, = ed.post(t, v, text)
        x, y = ed.window_point(stored['rect'][0], stored['rect'][3])
        check(abs(x - ed.PIN[0]) <= 2 and abs(y - ed.PIN[1]) <= 2, f'The comment moved to {(x, y)}')
        if edit:
            ed.same([dict(kept[0], contents=text)], [stored], 'More than the text changed')
    with t.view() as v:
        row, = ed.marks_in(v.copy_marks())
        check(row['Change'] == text, f'After reopening the comment reads {row["Change"]!r}')
    t.unchanged()
    gaps.report(t)


def failed_new(t):
    """The save of a new comment fails: draft, target and keyboard come back, and a retry stores it once."""
    failed_local(t, False)


def failed_edit(t):
    """The same for a change to a comment already stored."""
    failed_local(t, True)


def failed_elsewhere(t):
    """The reader went on to Find during the save. A failure must not send the rest of the query to the draft."""
    disk, gaps = Disk(t), Gaps()
    with t.view() as v:
        ed.pin(v)
        v.type('first')
        disk.hold(REVIEW)
        disk.fail(REVIEW)
        v.save()
        disk.wait_held()
        v.key('Control_L', 'f')
        v.type('cha')
        disk.release()
        v.card()
        v.type('pter')
        v.settle()
        v.snap('failed')
        disk.work()
        v.click_save()
        v.no_card()
        got = wait_for(t.comments, 'the retried comment')
        gaps.note(got[0]['contents'] == 'first', f'Typing in Find went into the draft: {got[0]["contents"]!r}')
        check(len(got) == 1, f'{len(got)} comments after one retry')
    t.unchanged()
    gaps.report(t)


def close_during(t):
    """Close during the save waits, says why and stores the comment. A failure keeps the window and the draft."""
    disk, gaps = Disk(t), Gaps()
    with t.view() as v:
        ed.pin(v)
        v.type('first')
        disk.hold(REVIEW)
        v.save()
        disk.wait_held()
        v.key('Control_L', 'w')
        gaps.explained(v, 'closing')
        check(v.running(), 'The window closed before the comment was stored')
        disk.release()
        v.wait_exit()
    first, = t.comments()
    with t.view() as v:
        ed.pin(v, SECOND)
        v.type('second')
        disk.hold(REVIEW)
        disk.fail(REVIEW)
        v.save()
        disk.wait_held()
        v.key('Control_L', 'q')
        time.sleep(.3)
        disk.release()
        v.card()
        v.snap('refused')
        check(v.running(), 'The window closed and lost the comment')
        gaps.note(ed.notice_showing(v), 'The failure was not reported')
        ed.same([first], t.comments(), 'A failed save changed the review')
        disk.work()
        ed.post(t, v, 'first', 'second')
    t.wait_comments('first', 'second')
    t.unchanged()
    gaps.report(t)


def pdf_comment(v, at, text, first=True):
    v.comment_tool()
    v.click(*at)
    if first:
        v.choose('pdf')
    else:
        v.card()
    v.type(text)


def texts(t):
    return sorted(c for _, c in (t.annotations() or [[]])[0])


def wait_pdf(t):
    """A comment in the PDF waits behind a slow write of the one before: a new one, then an edit, then a close."""
    original = em.pages_drawn(t.pdf, True)
    disk, gaps = Disk(t), Gaps()
    stored = lambda *want: t.wait_annotations(lambda rows: sorted(c for _, c in rows[0]) == sorted(want), f'{want} in the PDF')
    with t.view() as v:
        pdf_comment(v, ed.PIN, 'first')
        disk.hold(DOCUMENT)
        v.save()
        v.no_card()
        disk.wait_held()                # the first comment is accepted and its PDF is being written
        v.settle()
        pdf_comment(v, SECOND, 'second', first=False)
        v.save()
        gaps.explained(v, 'waiting')
        ignored_input(v)
        still_reads(v)
        disk.release()
        stored('first', 'second')
        em.content_intact(t, original)
        v.settle()
        gaps.note(not ed.notice_showing(v), 'The message stayed after the save')
        v.click(ed.PIN[0] + 8, ed.PIN[1] - 8)
        v.card()
        v.type(' changed')
        disk.hold(DOCUMENT)
        v.save()
        v.no_card()
        disk.wait_held()
        v.settle()
        v.click(SECOND[0] + 8, SECOND[1] - 8)
        v.card()
        v.type(' changed')
        v.save()
        v.key('Control_L', 'w')
        gaps.explained(v, 'closing')
        check(v.running(), 'The window closed before the PDF was written')
        disk.release()
        v.wait_exit()
    check(texts(t) == ['first changed', 'second changed'], f'The PDF has {texts(t)}')
    em.content_intact(t, original)
    with t.view() as v:
        changes = sorted(row['Change'] for row in ed.marks_in(v.copy_marks()))
        check(changes == ['first changed', 'second changed'], f'After reopening: {changes}')
    check(not t.review_files(), 'A comment in the PDF made a local review')
    gaps.report(t)


def failed_pdf(t):
    """Writing the PDF fails. The file stays whole, nothing retries by itself and the next save writes the edit once."""
    original = em.pages_drawn(t.pdf, True)
    disk, gaps = Disk(t), Gaps()
    with t.view() as v:
        pdf_comment(v, ed.PIN, 'first')
        disk.fail(DOCUMENT)
        v.save()
        wait_for(lambda: disk.log('failed'), 'the PDF write to fail')
        wait_for(lambda: ed.notice_showing(v), 'the failed write to be reported')
        v.settle()
        v.snap('failed')
        t.unchanged()
        disk.work()
        time.sleep(3)
        t.unchanged()                   # no write on its own
        v.click(ed.PIN[0] + 8, ed.PIN[1] - 8)
        v.card()
        v.type(' revised')
        v.settle()
        v.snap('revised')
        v.save()
        t.wait_annotations(lambda rows: [c for _, c in rows[0]] == ['first revised'], 'the revised comment in the PDF')
        em.content_intact(t, original)
    with t.view() as v:
        row, = ed.marks_in(v.copy_marks())
        check(row['Change'] == 'first revised', f'After reopening the comment reads {row["Change"]!r}')
    check(texts(t) == ['first revised'], f'The PDF has {texts(t)}')
    gaps.report(t)


def failed_pdf_close(t):
    """Writing the PDF fails, then the disk works again. Closing without another edit must still write the comment."""
    original = em.pages_drawn(t.pdf, True)
    disk = Disk(t)
    with t.view() as v:
        pdf_comment(v, ed.PIN, 'first')
        disk.fail(DOCUMENT)
        v.save()
        wait_for(lambda: disk.log('failed'), 'the PDF write to fail')
        wait_for(lambda: ed.notice_showing(v), 'the failed write to be reported')
        t.unchanged()
        disk.work()
        v.close('Control_L', 'w')
    check(texts(t) == ['first'], f'The window closed as if saved, and the PDF has {texts(t)}')
    em.content_intact(t, original)


def recovery_buttons(image):
    """Find the two lower buttons only on the two-row English save dialog."""
    level = pixels(image).max(2)
    labels, _ = ndimage.label(level < 253, structure=np.ones((3, 3)))
    boxes = []
    for ys, xs in ndimage.find_objects(labels):
        w, h = xs.stop - xs.start, ys.stop - ys.start
        if 38 <= w <= 145 and 28 <= h <= 36 and 320 < xs.start < xs.stop < 740 and ys.start > 300:
            boxes.append((xs.start, ys.start, xs.stop, ys.stop))
    # The older single-row dialog also had a dark button, Close Anyway.
    if level[400, 5] > 200 or len(boxes) != 4:
        raise HarnessError(f'Cannot identify both rows of save choices: {boxes}')
    top, bottom = boxes[:2], boxes[2:]    # components in scan order
    close, cancel = sorted(top)
    copy, retry = sorted(bottom)
    for left, right in [(close, cancel), (copy, retry)]:
        if abs(left[1] - right[1]) > 2 or not 4 <= right[0] - left[2] <= 12:
            raise HarnessError(f'Misaligned save choices: {boxes}')
    filled = [box for box in boxes if (level[box[1]:box[3], box[0]:box[2]] < 60).mean() > .5]
    if (filled != [retry] or retry[2] - retry[0] > 74 or copy[2] - copy[0] < 78
            or abs(cancel[2] - retry[2]) > 2 or not 4 <= retry[1] - cancel[3] <= 12):
        raise HarnessError(f'Ambiguous Retry or Save a Copy target: {boxes}, filled {filled}')
    return {key: ((x + u) // 2, (y + w) // 2) for key, (x, y, u, w) in [('copy', copy), ('retry', retry)]}


def recover_on_close(t, action, failing=DOCUMENT):
    """Both the comment save and the automatic retry on Close must fail."""
    from . import conflict   # conflict also uses the simulated disk

    original, disk = conflict.drawn(t.pdf), Disk(t)
    with t.view() as v:
        pdf_comment(v, ed.PIN, 'inside')
        disk.fail(failing)
        v.save()
        wait_for(lambda: disk.log('failed'), f'the initial sync of {failing} to fail', error=HarnessError)
        wait_for(lambda: ed.notice_showing(v), 'the failed write to be reported')
        t.unchanged()
        failed = disk.log('failed')
        v.key('Control_L', 'w')
        wait_for(lambda: disk.log('failed') > failed or not v.running(),
                 'the write on Close to fail', error=HarnessError)
        check(v.running(), 'The window closed before resolving the failed save')
        v.settle()
        t.unchanged()
        check(not conflict.copies(t), 'The app made a copy before being asked')
        targets = recovery_buttons(v.snap('save-choices'))
        t.notes.update(failing=failing, failed_syncs=disk.log('failed'), buttons=targets, choice=action)
        if action == 'retry':
            disk.work()
        v.click(*targets[action])
        v.wait_exit()

    if action == 'retry':
        saved = t.pdf
        check(conflict.notes(saved) == ['inside'], 'Retry closed without saving the comment exactly once')
        check(not conflict.copies(t), 'Retry made a copy')
    else:
        t.unchanged()
        saved = conflict.one_copy(t, 'inside')
        check(conflict.copies(t) == [saved], 'Save a Copy made extra copies')
    conflict.pages_intact(original, saved)
    conflict.no_leftovers(t)
    check(not list(t.profile.glob('**/saving-linux/*')), 'A recovery note stayed after the failed save')
    check(not t.review_files(), 'An embedded comment became a local review')


CASES = [('wait-local', wait_local), ('failed-new', failed_new), ('failed-edit', failed_edit),
         ('failed-elsewhere', failed_elsewhere), ('close-during', close_during),
         ('wait-pdf', wait_pdf), ('failed-pdf', failed_pdf),
         ('failed-pdf-close', failed_pdf_close),
         ('failed-pdf-retry', lambda t: recover_on_close(t, 'retry')),
         ('failed-pdf-copy', lambda t: recover_on_close(t, 'copy')),
         ('failed-journal-retry', lambda t: recover_on_close(t, 'retry', '/saving-linux/')),
         ('failed-journal-copy', lambda t: recover_on_close(t, 'copy', '/saving-linux/'))]
