"""Another program saves the PDF while this window has edits for it.

Both versions have to survive: theirs byte for byte under the old name, ours in a copy that takes no
name in use. The faults are simulated by slowdisk.c, the other program is PyMuPDF or a plain write.
"""
import pypdf

from . import editing as ed
from . import embedded as em
from . import saving as sv
from ..core import *

SECOND, THIRD = sv.SECOND, (420, 560)
PASSWORD = 'secret'


def notes(path, password=''):
    """The comments on page 1. Two independent readers have to agree, and the file has to be sound."""
    with pymupdf.open(path) as doc:
        check(not doc.needs_pass or doc.authenticate(password), f'{path.name} does not open with its password')
        check(not doc.is_repaired, f'MuPDF had to repair {path.name}')
        one = sorted(a.info['content'] for a in doc[0].annots())
        check(not any(list(page.annots()) for page in list(doc)[1:]), f'{path.name} has comments on other pages')
    reader = pypdf.PdfReader(path, strict=True)
    if reader.is_encrypted:
        check(reader.decrypt(password), f'pypdf cannot decrypt {path.name}')
    found = (a.get_object() for a in reader.pages[0].get('/Annots', []))
    two = sorted(str(a.get('/Contents', '')) for a in found if a['/Subtype'] != '/Popup')
    check(one == two, f'MuPDF reads {one} in {path.name} and pypdf {two}')
    return one


def drawn(path, password=''):
    """Pages without their comments, as em.pages_drawn, for a file that may be protected."""
    with pymupdf.open(path) as doc:
        doc.needs_pass and doc.authenticate(password)
        return [(np.frombuffer(p.get_pixmap(dpi=72, annots=False).samples, np.uint8).astype(int), p.read_contents(),
                 p.get_text()) for p in doc]


def pages_intact(original, path, password=''):
    now = drawn(path, password)
    em.compare_pages([row[:2] for row in original], [row[:2] for row in now])
    check([row[2] for row in original] == [row[2] for row in now], f'The text of {path.name} changed')


def outside(t, how='replace', password=''):
    """Save another version as a second editor would, and return its hash."""
    before = t.pdf.stat()
    other = t.scratch / 'other.pdf'
    if how.startswith('same-length'):
        data = t.pdf.read_bytes()
        check(data.count(b'(earlier)') == 1, 'The note to edit in place is not there once')
        data = data.replace(b'(earlier)', b'(outside)')
        (t.pdf if how.endswith('in-place') else other).write_bytes(data)
    else:
        with pymupdf.open(t.pdf) as doc:
            doc.needs_pass and doc.authenticate(password)
            doc[0].add_text_annot((90, 330), 'outside')
            # A rewrite renumbers and moves the objects.
            if how == 'append-in-place':
                shutil.copyfile(t.pdf, other)
                with pymupdf.open(other) as twin:
                    twin[0].add_text_annot((90, 330), 'outside')
                    twin.saveIncr()
                if not other.read_bytes().startswith(t.pdf.read_bytes()):
                    raise HarnessError('The outside edit is not appended')
            else:
                doc.save(other, encryption=pymupdf.PDF_ENCRYPT_KEEP, garbage=4 * (how == 'rewrite-in-place'))
        if how.endswith('in-place'):
            t.pdf.write_bytes(other.read_bytes())
            other.unlink()
    if other.exists():
        other.replace(t.pdf)
    if how.startswith('same-length'):
        os.utime(t.pdf, ns=(before.st_atime_ns, before.st_mtime_ns))
        after = t.pdf.stat()
        if (after.st_size, after.st_mtime_ns) != (before.st_size, before.st_mtime_ns):
            raise HarnessError('The outside edit did not keep size and time')
    if 'outside' not in notes(t.pdf, password):
        raise HarnessError('The outside version lacks its note')
    shutil.copyfile(t.pdf, t.evidence / 'External.pdf')
    return sha256(t.pdf)


def copies(t):
    return sorted(p for p in t.pdf.parent.glob('Review*.pdf') if p != t.pdf)


def left_alone(t, external):
    check(sha256(t.pdf) == external, f'The outside version was replaced. The PDF now has {notes(t.pdf)}')


def no_leftovers(t):
    stray = [p.name for p in t.pdf.parent.iterdir() if p.name.endswith('.tmp')]
    check(not stray, f'Temporary files stayed: {stray}')


def button(v):
    """The middle of the filled button of a dialog, or None without one."""
    a = pixels(v.grab())
    if a[400, 5].max() > 200:           # nothing dims the page
        return None
    labels, _ = ndimage.label(a.max(2) < 60)
    for ys, xs in ndimage.find_objects(labels):
        if 60 < xs.stop - xs.start < 260 and 28 < ys.stop - ys.start < 60 and ys.start > 300:
            return (xs.start + xs.stop) // 2, (ys.start + ys.stop) // 2, xs.start


def asked(v, name):
    """Wait for the dialog about the conflict."""
    wait_for(lambda: button(v) or not v.running(), 'a dialog about the other version')
    check(v.running(), 'The window closed over an unresolved conflict')
    v.settle()
    v.snap(name)
    return button(v)


def cancel(v):
    v.key('Escape')
    wait_for(lambda: not button(v), 'the dialog to go')
    v.settle()
    check(ed.notice_showing(v), 'Nothing says that the edits are still unsaved')


def failed_comment(t, v, disk, text='inside'):
    """Leave one comment that could not be written."""
    before = sha256(t.pdf)
    sv.pdf_comment(v, ed.PIN, text)
    disk.fail(sv.DOCUMENT)
    v.save()
    wait_for(lambda: disk.log('failed'), 'the PDF write to fail', error=HarnessError)
    wait_for(lambda: ed.notice_showing(v), 'the failed write to be reported')
    disk.work()
    check(sha256(t.pdf) == before, 'A failed write changed the PDF')


def one_copy(t, *want, number='', password=''):
    path = t.pdf.with_name(f'Review (edited){number}.pdf')
    check(path in copies(t), f'No {path.name}, only {[p.name for p in copies(t)]}')
    have = notes(path, password)
    check(have == sorted(want), f'{path.name} has {have}, not {sorted(want)}')
    shutil.copyfile(path, t.evidence / 'Copy.pdf')
    return path


def on_close(t):
    """A failed save, another version, then Close, Cancel and Quit again and again, and at last a copy."""
    original = drawn(t.pdf)
    taken = t.pdf.with_name('Review (edited).pdf')
    taken.write_bytes(b'not yours')
    disk = sv.Disk(t)
    with t.view() as v:
        failed_comment(t, v, disk)
        external = outside(t)
        t.pdf.chmod(0o640)
        for n, letter in enumerate('wqwq'):
            v.key('Control_L', letter)
            asked(v, f'asked-{n}')
            left_alone(t, external)
            check(copies(t) == [taken], 'A copy was made without being asked for')
            if n < 3:
                cancel(v)
        disk.fail('Review (edited)')
        v.click(*button(v)[:2])
        wait_for(lambda: sum('(edited)' in row for row in (disk.folder / 'log').read_text().splitlines()),
                 'the copy to fail', error=HarnessError)
        wait_for(lambda: button(v), 'the dialog to stay')
        v.settle()
        v.snap('copy-failed')
        check(copies(t) == [taken], 'A failed copy left a file')
        disk.work()
        v.click(*button(v)[:2])
        v.wait_exit()
    left_alone(t, external)
    check(taken.read_bytes() == b'not yours', 'The copy replaced an existing file')
    path = one_copy(t, 'inside', number=' 2')
    check(copies(t) == sorted([taken, path]), f'Too many copies: {copies(t)}')
    check(path.stat().st_mode & 0o777 == 0o640, 'The copy has other permissions than the original')
    pages_intact(original, path)
    pages_intact(original, t.pdf)
    no_leftovers(t)
    with t.view(path) as v:
        row, = ed.marks_in(v.copy_marks(), path.name)
        check(row['Change'] == 'inside', f'The copy reopens with {row["Change"]!r}')


def while_staged(t):
    """The other version arrives during an autosave's fsync. Work goes on in the copy, in a new window."""
    original = drawn(t.pdf)
    disk = sv.Disk(t)
    with t.view() as v:
        sv.pdf_comment(v, ed.PIN, 'inside')
        disk.hold(sv.DOCUMENT)
        v.save()
        disk.wait_held()
        external = outside(t)
        disk.release()
        x, y, _ = asked(v, 'asked')
        left_alone(t, external)
        no_leftovers(t)
        first = v.wid
        v.click(x, y)

        def other_window():
            try:
                wid = v._window()
            except AttributeError:      # listed before it has a size
                return False
            return wid and wid != first
        wait_for(other_window, 'the copy to open in a window', 10)
        v.wid = v._window()
        wait_for(lambda: hex(first) not in sp.run(['xwininfo', '-root', '-tree'], text=True, capture_output=True).stdout,
                 'the first window to close')
        path = one_copy(t, 'inside')
        v.x.x.XSetInputFocus(v.x.d, v.wid, 2, 0)
        time.sleep(1)
        v.settle()
        v.snap('copy-window')
        sv.pdf_comment(v, SECOND, 'later')      # a new document asks again
        v.save()
        wait_for(lambda: len(t.annotations(path)[0]) == 2 if t.annotations(path) else False, 'the next edit in the copy')
        v.settle()
        v.close('Control_L', 'w')
    left_alone(t, external)
    one_copy(t, 'inside', 'later')
    check(copies(t) == [path], f'Too many copies: {copies(t)}')
    pages_intact(original, path)
    no_leftovers(t)


def same_length(t, how, kept):
    """An edit that keeps the length and even the time of the file is a change too."""
    with pymupdf.open(t.pdf) as doc:
        doc[0].add_text_annot((90, 330), 'earlier')
        doc.save(t.scratch / 'noted.pdf')
    (t.scratch / 'noted.pdf').replace(t.pdf)
    original = drawn(t.pdf)
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        external = outside(t, how)
        v.save()
        asked(v, 'asked')
        left_alone(t, external)
        v.key('Control_L', 'w')
        time.sleep(.3)
        v.click(*asked(v, 'closing')[:2])
        v.wait_exit()
    left_alone(t, external)
    check(notes(t.pdf) == ['outside'], f'The PDF has {notes(t.pdf)}')
    pages_intact(original, one_copy(t, 'inside', kept))


def same_length_replaced(t):
    same_length(t, 'same-length', 'earlier')


def same_length_in_place(t):
    # The app reads pages from the file as needed, so it sees what is written into it.
    same_length(t, 'same-length-in-place', 'outside')


def appended_in_place(t):
    """The usual incremental save of an editor that does not replace the file."""
    original = drawn(t.pdf)
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        external = outside(t, 'append-in-place')
        v.save()
        asked(v, 'asked')
        left_alone(t, external)
        v.key('Control_L', 'w')
        time.sleep(.3)
        v.click(*asked(v, 'closing')[:2])
        v.wait_exit()
    left_alone(t, external)
    pages_intact(original, one_copy(t, 'inside'))


def rewritten_in_place(t):
    """All of the open file is written over, as `cp` does, and what our edits build on is gone.

    No copy can have them then. The window must say so and keep them, not make a copy without them."""
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        v.save()
        external = outside(t, 'rewrite-in-place')       # before the autosave
        asked(v, 'asked')
        for n, letter in enumerate('wq'):
            cancel(v)
            left_alone(t, external)
            v.key('Control_L', letter)
            asked(v, f'closing-{n}')
        cancel(v)
        check('inside' in v.copy_marks(), 'The comment is no longer in the window')
        v.settle()
        v.snap('kept')
        v.key('Control_L', 'w')
        x, y, _ = asked(v, 'discard')
        v.click(x + 90, y)
        v.wait_exit()
    left_alone(t, external)
    check(not copies(t), f'A copy without the edits: {copies(t)}')


def refused_draft(t):
    """The open file is written over before a comment is posted. It is refused with the text kept."""
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        external = outside(t, 'rewrite-in-place')
        v.save()
        wait_for(lambda: ed.notice_showing(v), 'the refused comment to be reported')
        v.card()
        v.snap('refused')
        v.key('Control_L', 'w')
        v.settle()
        check(v.running(), 'The window closed over a draft')
        v.card()
        v.x.clipboard_reset()
        v.key('Control_L', 'a')
        v.key('Control_L', 'c')
        check(wait_for(v.x.clipboard, 'the draft to be copied') == 'inside', 'The draft changed')
        v.key('Escape')
        v.settle()
        v.kill()
    left_alone(t, external)
    check(not copies(t), 'A refused comment made a copy')


def deleted(t):
    """The original is gone. It is not made again behind the reader's back, and discarding has to be chosen."""
    original = drawn(t.pdf)
    disk = sv.Disk(t)
    for keep in (False, True):
        shutil.copyfile(t.pdf, t.scratch / 'saved.pdf')
        with t.view() as v:
            if keep:
                sv.pdf_comment(v, ed.PIN, 'inside')
                v.save()
                time.sleep(.2)
            else:
                failed_comment(t, v, disk)
            t.pdf.unlink()
            v.key('Control_L', 'w')
            x, y, left = asked(v, f'asked-{keep}')
            check(not t.pdf.exists(), 'The deleted PDF came back')
            v.click(*((x, y) if keep else (left - 60, y)))
            v.wait_exit()
        check(not t.pdf.exists(), 'The deleted PDF came back')
        check(bool(copies(t)) == keep, f'Copies after choosing {"to save" if keep else "to discard"}: {copies(t)}')
        if not keep:
            shutil.copyfile(t.scratch / 'saved.pdf', t.pdf)
    path = one_copy(t, 'inside')
    check(path.stat().st_mode & 0o077 == 0, 'The copy of a file that is gone is open to others')
    pages_intact(original, path)


def protected(t):
    """The same as on_close for a PDF with a password, with a comment after the failure as well."""
    other = t.scratch / 'locked.pdf'
    with pymupdf.open(t.pdf) as doc:
        # pypdf reads AES only with another package. The worker's tests cover AES-256.
        doc.save(other, encryption=pymupdf.PDF_ENCRYPT_RC4_128, user_pw=PASSWORD, owner_pw='owner')
    other.replace(t.pdf)
    original = drawn(t.pdf, PASSWORD)
    disk = sv.Disk(t)
    with t.view(password=PASSWORD) as v:
        failed_comment(t, v, disk)
        external = outside(t, password=PASSWORD)
        v.settle()
        ed.quiet(v)
        sv.pdf_comment(v, SECOND, 'later', first=False)
        v.save()
        asked(v, 'asked')
        cancel(v)
        v.key('Control_L', 'w')
        v.click(*asked(v, 'closing')[:2])
        v.wait_exit()
    check(sha256(t.pdf) == external, 'The outside version was replaced')
    path = one_copy(t, 'inside', 'later', password=PASSWORD)
    with pymupdf.open(path) as doc:
        check(doc.needs_pass, 'The copy lost its password')
    pages_intact(original, path, PASSWORD)


def own_saves(t):
    """Nobody else edits: saves follow each other, over a failed one, changed metadata and a folder that cannot sync."""
    original = drawn(t.pdf)
    disk = sv.Disk(t)
    stored = lambda *want: t.wait_annotations(lambda rows: sorted(c for _, c in rows[0]) == sorted(want), f'{want}')
    with t.view() as v:
        failed_comment(t, v, disk, 'one')
        ed.quiet(v)
        sv.pdf_comment(v, SECOND, 'two', first=False)
        v.save()
        stored('one', 'two')
        t.pdf.chmod(0o600)              # as programs that synchronize do, this changes no content
        os.utime(t.pdf)
        # The rename happens but its folder does not sync, so the save counts as failed.
        disk.fail(f'={t.pdf.parent}')
        v.settle()
        ed.quiet(v)
        sv.pdf_comment(v, THIRD, 'three', first=False)
        v.save()
        stored('one', 'two', 'three')
        wait_for(lambda: ed.notice_showing(v), 'the failed sync to be reported')
        v.snap('folder-failed')
        check(not button(v), 'Our own save was taken for another program\'s')
        disk.work()
        v.close('Control_L', 'w')
    check(notes(t.pdf) == ['one', 'three', 'two'], f'The PDF has {notes(t.pdf)}')
    check(not copies(t), f'Copies of an undisputed file: {copies(t)}')
    check(t.pdf.stat().st_mode & 0o777 == 0o600, 'The PDF lost its permissions')
    pages_intact(original, t.pdf)
    no_leftovers(t)


def local_comments(t):
    """Comments kept outside the PDF write no PDF, so another version brings up no copy."""
    with t.view() as v:
        ed.pin(v)
        v.type('first')
        stored = ed.post(t, v, 'first')
        review = t.review_files()[0].read_bytes()
        external = outside(t)
        ed.pin(v, SECOND, first=False)
        v.type('second')
        v.save()
        wait_for(lambda: ed.notice_showing(v), 'the refused comment to be reported')
        v.card()
        v.snap('refused')
        check(not button(v), 'A local comment asked about the PDF')
        ed.same(stored, t.comments(), 'The review changed')
        check(t.review_files()[0].read_bytes() == review, 'The review file changed')
        v.key('Escape')
        v.settle()
        v.key('Escape')
        v.settle()
        v.kill()
    left_alone(t, external)
    check(not copies(t), 'A local comment made a copy')


CASES = [('conflict-close', on_close), ('conflict-staged', while_staged),
         ('conflict-same-length', same_length_replaced), ('conflict-in-place', same_length_in_place),
         ('conflict-appended', appended_in_place),
         ('conflict-rewritten', rewritten_in_place), ('conflict-draft', refused_draft), ('conflict-deleted', deleted), ('conflict-protected', protected),
         ('conflict-own-saves', own_saves), ('conflict-local', local_comments)]
