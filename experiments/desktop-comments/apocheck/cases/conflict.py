"""Another program saves the PDF while this window has edits for it.

Both versions have to survive: theirs byte for byte under the old name, ours in a copy that takes no
name in use. The faults are simulated by slowdisk.c, the other program is PyMuPDF or a plain write.
"""
import re
import resource
import shlex
import signal

import pypdf

from . import editing as ed
from . import embedded as em
from . import saving as sv
from ..core import *

SECOND, THIRD = sv.SECOND, (420, 560)
LATER = (560, 160)
PASSWORD = 'secret'
# Files the app may leave in its profile. A snapshot of a PDF being edited is not one of them.
KEPT = re.compile(r'p/Apochromatic-dev(\.toml|/(fonts\.index|instance\.sock|versions/\w+/(index\.toml|[\d-]+\.pdf)'
                  r'|reviews/[^/]+\.(toml|lock)))|p/(\.cache/)?mesa_shader_cache.*')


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
    two = sorted(str(a.get('/Contents', '')) for a in found if a['/Subtype'] not in ('/Popup', '/Widget'))
    check(one == two, f'MuPDF reads {one} in {path.name} and pypdf {two}')
    return one


def rich_pdf(path, pages=6, title='Chapter', note=None):
    """Pages no two of which look or read alike, with form fields and an image. Its streams are not compressed."""
    with pymupdf.open() as doc:
        for n in range(1, pages + 1):
            page = doc.new_page(width=612, height=792)
            page.insert_text((72, 135), sentence(n).replace('Chapter', title), fontsize=17)
            for bar in range(n + 1):
                page.draw_rect((72 + 40 * bar, 420, 100 + 40 * bar, 440 + 30 * n), fill=(n / 8, .5, 1 - bar / 8))
            seed = np.random.default_rng([n, *title.encode()]).integers(0, 256, 32 * 32 * 3, np.uint8)
            page.insert_image((400, 640, 496, 736), pixmap=pymupdf.Pixmap(pymupdf.csRGB, 32, 32, seed.tobytes(), False))
        if note:
            doc[0].add_text_annot((90, 330), note)
        else:
            for kind, name, value, rect in ((pymupdf.PDF_WIDGET_TYPE_TEXT, 'name', 'before', (72, 200, 300, 225)),
                                            (pymupdf.PDF_WIDGET_TYPE_CHECKBOX, 'agree', False, (340, 200, 360, 220))):
                box = pymupdf.Widget()
                box.field_type, box.field_name, box.field_value, box.rect = kind, name, value, pymupdf.Rect(rect)
                box.border_color, box.border_width = (.3, .3, .3), 1
                doc[0].add_widget(box)
        doc.save(path, expand=255)
    return path


def drawn(path, password=''):
    """Pages without their comments and form values, as em.pages_drawn, for a file that may be protected."""
    with pymupdf.open(path) as doc:
        doc.needs_pass and doc.authenticate(password)
        return [(np.frombuffer(p.get_pixmap(dpi=72, annots=False).samples, np.uint8).astype(int), p.read_contents(),
                 pymupdf.TextPage(p.get_displaylist(annots=False).get_textpage()).extractText()) for p in doc]


def pages_intact(original, path, password=''):
    now = drawn(path, password)
    em.compare_pages([row[:2] for row in original], [row[:2] for row in now])
    check([row[2] for row in original] == [row[2] for row in now], f'The text of {path.name} changed')


def outside(t, how='replace', password=''):
    """Save another version as a second editor would, and return its hash."""
    before = t.pdf.stat()
    other = t.scratch / 'other.pdf'
    if how == 'same-length':
        other.write_bytes(same_length_edit(t.pdf.read_bytes(), (b'(earlier)', b'(outside)')))
    else:
        with pymupdf.open(t.pdf) as doc:
            doc.needs_pass and doc.authenticate(password)
            doc[0].add_text_annot((90, 330), 'outside')
            doc.save(other, encryption=pymupdf.PDF_ENCRYPT_KEEP)
    other.replace(t.pdf)
    if how == 'same-length':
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
    for n, (ys, xs) in enumerate(ndimage.find_objects(labels), 1):
        size = 60 < xs.stop - xs.start < 260 and 28 < ys.stop - ys.start < 60 and ys.start > 300
        if size and (labels[ys, xs] == n).mean() > .5:      # not the frame of a form field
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


def noted(t):
    """The PDF with a note from before, 'earlier', whose text stands plainly in the file."""
    with pymupdf.open(t.pdf) as doc:
        doc[0].add_text_annot((90, 330), 'earlier')
        doc.save(t.scratch / 'noted.pdf')
    (t.scratch / 'noted.pdf').replace(t.pdf)


def same_length_replaced(t):
    """An edit that keeps the length and even the time of the file is a change too."""
    noted(t)
    original = drawn(t.pdf)
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        external = outside(t, 'same-length')
        v.save()
        asked(v, 'asked')
        left_alone(t, external)
        close_into_copy(t, v)
    left_alone(t, external)
    check(notes(t.pdf) == ['outside'], f'The PDF has {notes(t.pdf)}')
    pages_intact(original, one_copy(t, 'inside', 'earlier'))


# ------------------------------------------------- the open file itself is written into

def same_length_edit(old, *changes):
    for a, b in changes:
        if len(a) != len(b) or old.count(a) != 1:
            raise HarnessError(f'Cannot change {a!r} once in place')
        old = old.replace(a, b)
    return old


def spoken(page, number):
    """The digits after "number" on a page as they stand in its content stream."""
    return f'specimen number {number}'.encode().hex().encode()


def write_into(t, data, known, keep_time=False):
    """What `cp` and some editors do. `known` is the hash the file must still have, so that an edit is pending."""
    before = t.pdf.stat()
    if sha256(t.pdf) != known:
        raise HarnessError('The app saved before the outside program did, so nothing was pending')
    with t.pdf.open('r+b') as f:
        f.truncate(len(data))
        f.write(data)
    if keep_time:
        os.utime(t.pdf, ns=(before.st_atime_ns, before.st_mtime_ns))
    after = t.pdf.stat()
    if after.st_ino != before.st_ino or keep_time and (
            (after.st_size, after.st_mtime_ns) != (before.st_size, before.st_mtime_ns)):
        raise HarnessError('The outside edit did not go as planned')
    (t.evidence / 'External.pdf').write_bytes(data)
    return hashlib.sha256(data).hexdigest()


def relaid(t):
    """The same document and an outside note, with other objects in other places."""
    with pymupdf.open(t.pdf) as doc:
        doc[0].add_text_annot((90, 330), 'outside')
        return doc.tobytes(garbage=4, deflate=True)


def unrelated(t):
    """Another document with as many pages and an outside note."""
    with pymupdf.open(t.pdf) as doc:
        pages = len(doc)
    path = rich_pdf(t.scratch / 'other.pdf', pages, 'Volume', 'outside')
    data = path.read_bytes()
    path.unlink()
    return data


def outside_whole(t, external, title='Chapter'):
    """The outside version, byte for byte and as two readers see it."""
    left_alone(t, external)
    check(notes(t.pdf) == ['outside'], f'The PDF has {notes(t.pdf)}')
    check([name for name, _ in chapters(t.pdf)] == [title] * len(chapters(t.pdf)), 'The outside pages changed')


def chapters(path):
    """[(title, number) of each page], by two readers."""
    with pymupdf.open(path) as doc:
        one = [re.match(r'(\w+) (\d+) contains', page.get_text()) for page in doc]
    two = [re.match(r'(\w+) (\d+) contains', page.extract_text()) for page in pypdf.PdfReader(path, strict=True).pages]
    check(all(one) and all(two), f'{path.name} has a page that does not read as made')
    one, two = ([m.groups() for m in found] for found in (one, two))
    check(one == two, f'MuPDF reads pages {one} in {path.name} and pypdf {two}')
    return one


def marks(path):
    """[{kind, text, rect, ink} on each page] and the form's values. MuPDF and pypdf have to agree on all of it."""
    numbers = lambda text: [round(float(n), 2) for n in re.findall(r'-?\d+\.?\d*', text)]
    with pymupdf.open(path) as doc:
        check(not doc.is_repaired, f'MuPDF had to repair {path.name}')
        one = [sorted((a.type[1], a.info['content'], numbers(doc.xref_get_key(a.xref, 'Rect')[1]),
                       numbers(doc.xref_get_key(a.xref, 'InkList')[1])) for a in page.annots()) for page in doc]
        form = {w.field_name: str(w.field_value) for page in doc for w in page.widgets()}
    reader = pypdf.PdfReader(path, strict=True)
    two = []
    for page in reader.pages:
        found = [a.get_object() for a in page.get('/Annots', [])]
        two.append(sorted((a['/Subtype'][1:], str(a.get('/Contents', '')), [round(float(n), 2) for n in a['/Rect']],
                           [round(float(n), 2) for line in a.get('/InkList', []) for n in line])
                          for a in found if a['/Subtype'] not in ('/Popup', '/Widget')))
    check(one == two, f'MuPDF reads marks {one} in {path.name} and pypdf {two}')
    values = {name: str(field.value).lstrip('/') for name, field in (reader.get_fields() or {}).items()}
    check(form == values, f'MuPDF reads the form of {path.name} as {form} and pypdf as {values}')
    return one, form


def streams(path):
    return [page.get_contents().get_data() for page in pypdf.PdfReader(path, strict=True).pages]


def pages_of(original, order, path):
    """Every page is the original one: text, content by two readers, and pixels without the marks."""
    have = chapters(path)
    check(have == [('Chapter', f'{n:02d}') for n in order], f'{path.name} has pages {have}, not {order}')
    rows, plain = original
    pages_intact([rows[n - 1] for n in order], path)
    check(streams(path) == [plain[n - 1] for n in order], f'pypdf reads other page contents in {path.name}')


def close_into_copy(t, v, letter='w'):
    """Close, choose Save a Copy and expect both to happen."""
    before = copies(t)
    v.key('Control_L', letter)
    time.sleep(.3)
    v.click(*asked(v, 'closing')[:2])
    end = time.monotonic() + 6
    while copies(t) == before:
        if not v.running() or time.monotonic() > end:
            v.running() and v.snap('no-copy')
            check(False, 'No copy of the edits could be saved')
        time.sleep(.05)
    v.wait_exit()


def same_length_in_place(t):
    """Another program changes an old note in the open file, not its length or time. The copy has none of that."""
    noted(t)
    original, known = drawn(t.pdf), sha256(t.pdf)
    data = same_length_edit(t.pdf.read_bytes(), (b'(earlier)', b'(outside)'))
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        v.save()
        v.no_card()
        time.sleep(.2)
        external = write_into(t, data, known, keep_time=True)
        asked(v, 'asked')
        left_alone(t, external)
        close_into_copy(t, v)
    left_alone(t, external)
    check(notes(t.pdf) == ['outside'], f'The PDF has {notes(t.pdf)}')
    pages_intact(original, one_copy(t, 'earlier', 'inside'))


def page_in_place(t):
    """The same with the text of two pages, one of which the window never showed. The object table stays."""
    rich_pdf(t.pdf)
    original, known = (drawn(t.pdf), streams(t.pdf)), sha256(t.pdf)
    old = t.pdf.read_bytes()
    data = same_length_edit(old, *((spoken(n, 1000 + n), spoken(n, 9000 + n)) for n in (1, 5)))
    if data[-1024:] != old[-1024:]:
        raise HarnessError('The object table changed')
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        v.save()
        v.no_card()
        time.sleep(.2)
        external = write_into(t, data, known, keep_time=True)
        asked(v, 'asked')
        close_into_copy(t, v)
    left_alone(t, external)
    path = one_copy(t, 'inside')
    pages_of(original, range(1, 7), path)
    check(marks(path)[1] == {'name': 'before', 'agree': 'Off'}, f'The form became {marks(path)[1]}')


def appended_in_place(t):
    """The usual incremental save of an editor that does not replace the file."""
    original, known = drawn(t.pdf), sha256(t.pdf)
    twin = t.scratch / 'other.pdf'
    shutil.copyfile(t.pdf, twin)
    with pymupdf.open(twin) as doc:
        doc[0].add_text_annot((90, 330), 'outside')
        doc.saveIncr()
    data = twin.read_bytes()
    twin.unlink()
    if not data.startswith(t.pdf.read_bytes()):
        raise HarnessError('The outside edit is not appended')
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        v.save()
        v.no_card()
        time.sleep(.2)
        external = write_into(t, data, known)
        asked(v, 'asked')
        left_alone(t, external)
        close_into_copy(t, v)
    left_alone(t, external)
    pages_intact(original, one_copy(t, 'inside'))


def rewritten_in_place(t):
    """All of the open file is written over, as `cp` does. Close, Quit, Cancel and a failed copy lose nothing."""
    original, known = drawn(t.pdf), sha256(t.pdf)
    taken = t.pdf.with_name('Review (edited).pdf')
    taken.write_bytes(b'not yours')
    data, disk = relaid(t), sv.Disk(t)
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'inside')
        v.save()
        v.no_card()
        time.sleep(.2)
        external = write_into(t, data, known)
        asked(v, 'asked')
        for n, letter in enumerate('wqwq'):
            cancel(v)
            check('inside' in v.copy_marks(), 'The comment is no longer in the window')
            v.settle()
            v.key('Control_L', letter)
            asked(v, f'closing-{n}')
            left_alone(t, external)
            check(copies(t) == [taken], 'A copy was made without being asked for')
        disk.fail('Review (edited)')
        v.click(*button(v)[:2])
        time.sleep(1)
        check(v.running(), 'The window closed although the copy failed')
        wait_for(lambda: button(v), 'the failed copy to be reported', 6)
        x, y, _ = asked(v, 'copy-failed')
        check(copies(t) == [taken], 'A failed copy left a file')
        disk.work()
        v.click(x, y)
        end = time.monotonic() + 6
        while v.running() and time.monotonic() < end:
            time.sleep(.05)
        check(len(copies(t)) == 2, 'No copy of the edits could be saved')
        v.wait_exit()
    outside_whole(t, external)
    check(taken.read_bytes() == b'not yours', 'The copy replaced an existing file')
    path = one_copy(t, 'inside', number=' 2')
    check(copies(t) == sorted([taken, path]), f'Too many copies: {copies(t)}')
    pages_intact(original, path)
    no_leftovers(t)


def fill_form(v):
    v.click(*ed.window_point(186, 212))
    v.settle()
    v.key('Control_L', 'a')
    v.type('after')
    v.key('Return')


def tick(v):
    v.click(*ed.window_point(350, 210))


def draw(v):
    v.key('Control_L', 'Shift_L', 'a')
    v.settle()
    v.click(103, 64)
    v.settle()
    v.drag(200, 600, 420, 640)


def move_page(v):
    """Drag the first page behind the second in the sidebar."""
    v.key('Control_L', 'Alt_L', '2')
    v.settle()
    v.drag(110, 150, 110, 560, steps=16)


def edited(t, last, other):
    """Edits of four kinds. All but `last` are saved, then another document is written over the open file.

    Without `other` nothing interferes, and the PDF itself has to pass the checks meant for the copy.
    """
    rich_pdf(t.pdf)
    original = drawn(t.pdf), streams(t.pdf)
    data, order = other and other(t), [1, 2, 3, 4, 5, 6]
    now = t.evidence / 'Now.pdf'

    def stored(what, good):
        def probe():                    # one state of the file for all readers, as the app may replace it
            shutil.copyfile(t.pdf, now)
            return good()
        wait_for(probe, f'{what} to be saved', 10)

    form = lambda: marks(now)[1]
    kinds = lambda: [m[0] for page in marks(now)[0] for m in page]
    with t.view() as v:
        if last != 'form':
            fill_form(v)
            v.settle()
            tick(v)
            stored('the form', lambda: form() == {'name': 'after', 'agree': 'Yes'})
            v.settle()
        if last != 'drawing':
            draw(v)
            stored('the drawing', lambda: 'Ink' in kinds())
            for _ in range(2):
                v.key('Escape')
                v.settle()
            v.key('Control_L', 'Shift_L', 'a')
            v.settle()
        sv.pdf_comment(v, ed.PIN, 'earlier')
        v.save()
        stored('the comment', lambda: 'Text' in kinds())
        v.settle()
        if last != 'pages':
            move_page(v)
            order[:2] = 2, 1
            stored('the new order', lambda: [int(n) for _, n in chapters(now)] == order)
            v.key('Control_L', 'Alt_L', '1')
            v.settle()
        time.sleep(.3)
        shutil.copyfile(t.pdf, t.evidence / 'Saved.pdf')
        known = sha256(t.pdf)
        # The last one, which the app does not get to save.
        if last == 'form':
            fill_form(v)
        elif last == 'drawing':
            draw(v)
        elif last == 'comment':
            sv.pdf_comment(v, SECOND, 'inside', first=False)
            v.save()
            v.no_card()
        else:
            move_page(v)
            order[:2] = 2, 1
        time.sleep(.25)
        if other:
            external = write_into(t, data, known)
            asked(v, 'asked')
            cancel(v)
            v.snap('kept')
            left_alone(t, external)
        if last == 'comment':           # work goes on, for the copy
            ed.quiet(v)
            sv.pdf_comment(v, LATER, 'later', first=False)
            v.save()
            v.no_card()
            v.settle()
        if other:
            close_into_copy(t, v, 'q')
        else:
            v.close('Control_L', 'q')
    if other:
        outside_whole(t, external, 'Volume')
        path, = copies(t)
    else:
        check(not copies(t), 'An ordinary save made a copy')
        path = t.pdf
    shutil.copyfile(path, t.evidence / 'Copy.pdf')
    pages_of(original, order, path)
    (was, values), (now, filled) = marks(t.evidence / 'Saved.pdf'), marks(path)
    check(filled == dict(name='after', agree='Off' if last == 'form' else 'Yes'), f'The form has {filled}')
    # Nothing but the last edit differs from what had been saved.
    at = order.index(1)
    if last == 'pages':
        was[0], was[1] = was[1], was[0]
    new = [m for m in now[at] if m not in was[at]]
    check([m for m in now[at] if m in was[at]] == was[at] and all(now[n] == was[n] for n in range(6) if n != at),
          f'Saved marks changed from {was} to {now}')
    tips = {'inside': SECOND, 'later': LATER}
    want = dict(drawing=[('Ink', '')], comment=[('Text', 'inside'), ('Text', 'later')]).get(last, [])
    check([m[:2] for m in new] == want, f'The copy has the new marks {new}, not {want}')
    near = lambda a, b: all(abs(x - y) <= 3 for x, y in zip(a, b))
    for kind, text, rect, ink in new:
        if kind == 'Text':
            x, y = tips[text]
            place = (x - ed.ORIGIN[0]) / ed.SCALE, 792 - (y - ed.ORIGIN[1]) / ed.SCALE
            check(near(rect[:2], place), f'{text!r} is at {rect}, not {place}')
        else:
            check(near(ink[:2] + ink[-2:], (109.4, 494.2, 240.5, 470.4)), f'The drawing has the points {ink}')
    same_look(t.evidence / 'Saved.pdf', path, [n for n in range(6) if n != at or last == 'pages'], last == 'pages')


def same_look(saved, path, pages, swapped):
    """Those pages look as they were saved, marks and form included."""
    with pymupdf.open(saved) as a, pymupdf.open(path) as b:
        for n in pages:
            m = 1 - n if swapped and n < 2 else n
            same = a[m].get_pixmap(dpi=72).samples == b[n].get_pixmap(dpi=72).samples
            check(same, f'Page {n + 1} of the copy looks different')


def undisturbed(t):
    """The edits of the next case with no other program: the checks hold for an ordinary save."""
    edited(t, 'comment', None)


def last_comment(t):
    edited(t, 'comment', unrelated)


def last_drawing(t):
    edited(t, 'drawing', unrelated)


def last_form(t):
    edited(t, 'form', unrelated)


def last_pages(t):
    edited(t, 'pages', unrelated)


def draft_kept(t, change, keep_time):
    """The open file is written into before the first edit begins, so the version on screen is gone."""
    rich_pdf(t.pdf)
    data, known = change(t), sha256(t.pdf)
    with t.view() as v:
        external = write_into(t, data, known, keep_time)
        sv.pdf_comment(v, SECOND, 'inside')
        for n, act in enumerate((v.save, v.save, lambda: v.key('Control_L', 'w'), lambda: v.key('Control_L', 'q'))):
            ed.quiet(v)
            act()
            wait_for(lambda: ed.notice_showing(v) or not v.running(), 'the refused comment to be reported', 6)
            check(v.running(), 'The window closed over a draft')
            v.card()
            v.snap(f'refused-{n}')
            time.sleep(1.8)             # longer than an autosave waits
            left_alone(t, external)
            check(not button(v), 'A refused comment asked for a copy')
        v.x.clipboard_reset()
        v.key('Control_L', 'a')
        v.key('Control_L', 'c')
        check(wait_for(v.x.clipboard, 'the draft to be copied') == 'inside', 'The draft changed')
        v.key('Escape')
        v.no_card()
        v.settle()
        v.snap('given-up')
        v.close('Control_L', 'w')
    left_alone(t, external)
    check(not copies(t), 'A refused comment made a copy')
    check(not t.review_files(), 'A refused comment became a local one')


def one_page(t):
    """The same document, length and object table with another number on page 1."""
    return same_length_edit(t.pdf.read_bytes(), (spoken(1, 1001), spoken(1, 9001)))


def refused_draft(t):
    draft_kept(t, unrelated, False)


def refused_draft_same_time(t):
    """The same if neither length nor time of the file tell."""
    draft_kept(t, one_page, True)


def while_typing(t, change, keep_time):
    """The open file is written into while the first comment is typed. The edit has begun, so nothing is lost."""
    rich_pdf(t.pdf)
    original = drawn(t.pdf), streams(t.pdf)
    data, known = change(t), sha256(t.pdf)
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'in')
        v.settle()
        external = write_into(t, data, known, keep_time)
        v.type('side')
        v.save()
        asked(v, 'asked')
        close_into_copy(t, v)
    left_alone(t, external)
    path = one_copy(t, 'inside')
    pages_of(original, range(1, 7), path)
    check(marks(path)[1] == {'name': 'before', 'agree': 'Off'}, f'The form became {marks(path)[1]}')


def typing(t):
    while_typing(t, unrelated, False)


def typing_same_time(t):
    while_typing(t, one_page, True)


def replaced_first(t):
    """The PDF is replaced before the first edit. The version on screen can still be read, so editing goes on."""
    original = drawn(t.pdf)
    with t.view() as v:
        external = outside(t)
        sv.pdf_comment(v, SECOND, 'inside')
        v.save()
        asked(v, 'asked')
        left_alone(t, external)
        close_into_copy(t, v)
    left_alone(t, external)
    check(notes(t.pdf) == ['outside'], f'The PDF has {notes(t.pdf)}')
    pages_intact(original, one_copy(t, 'inside'))


def snapshots(t, v):
    """PDFs other than the document that the app holds open, named or not."""
    found = []
    for fd in Path(f'/proc/{v.app.pid}/fd').iterdir():
        try:
            target = os.readlink(fd)
            if target.startswith(('/', 'memfd')) and target != str(t.pdf) and not target.startswith('/dev/dri'):
                with open(fd, 'rb') as f:
                    if f.read(5) == b'%PDF-':
                        found.append(target)
        except OSError:                 # closed meanwhile, or not to be read
            continue
    return found


def strays(t):
    """Files anywhere in the case's private folder that are neither its own nor kept on purpose."""
    names = (str(p.relative_to(t.scratch)) for p in t.scratch.rglob('*') if not p.is_dir())
    return [n for n in names if not (KEPT.fullmatch(n) or n == 'Review.pdf' or n.startswith(('Review (edited)', 'd/')))]


def clean(t, after, versions):
    """Nothing but the PDF, its copies, reviews and the versions kept on purpose is left."""
    check(not strays(t), f'After {after} these files stayed: {strays(t)}')
    have = len(list(t.profile.glob('**/versions/*/*.pdf')))
    t.notes.setdefault('versions', {})[after] = have
    check(have <= versions, f'After {after} there are {have} versions, not {versions}')


def private_tmp(t):
    (t.scratch / 'tmp').mkdir(mode=0o700)
    t.env = dict(TMPDIR=str(t.scratch / 'tmp'))
    rich_pdf(t.pdf)


# The limit has to leave the renderer alone: a window buffer of 3 MB on the CPU, and all memory of software Vulkan,
# which is one unnamed file of some 80 MB. The PDF is larger.
ROOM = dict(cpu=5 << 20, wgpu=160 << 20)


def big_pdf(t):
    """A PDF above that limit, in an app that gets an error rather than a signal for writing past a file size limit."""
    rich_pdf(t.pdf)
    with pymupdf.open(t.pdf) as doc:
        doc.embfile_add('noise', np.random.default_rng(1).bytes(ROOM[t.renderer] + (3 << 20)))
        doc.save(t.scratch / 'big.pdf')
    (t.scratch / 'big.pdf').replace(t.pdf)
    wrapper = t.evidence / 'app.sh'
    wrapper.write_text(f"#!/bin/bash\ntrap '' XFSZ\nexec {shlex.quote(str(t.binary))} \"$@\"\n")
    wrapper.chmod(0o700)
    t.binary = wrapper


def room(v, limit=resource.RLIM_INFINITY):
    """Simulates a full disk for large files only: writes past `limit` fail with EFBIG, not ENOSPC."""
    status = Path(f'/proc/{v.app.pid}/status').read_text()
    ignored = int(re.search(r'SigIgn:\s*(\w+)', status)[1], 16)
    if not ignored >> signal.SIGXFSZ - 1 & 1:
        raise HarnessError('The app would be killed at the limit')
    resource.prlimit(v.app.pid, resource.RLIMIT_FSIZE, (limit, resource.RLIM_INFINITY))


def no_room(t):
    """No room for the private copy: the first edit is refused and kept, and works once there is room."""
    big_pdf(t)
    original, known = (drawn(t.pdf), streams(t.pdf)), sha256(t.pdf)
    with t.view() as v:
        room(v, ROOM[t.renderer])
        sv.pdf_comment(v, SECOND, 'inside')
        for n in range(2):
            ed.quiet(v)
            v.save()
            wait_for(lambda: ed.notice_showing(v), 'the refused comment to be reported', 6)
            v.card()
            v.settle()
            v.snap(f'refused-{n}')
            time.sleep(1.8)
            check(sha256(t.pdf) == known, 'The PDF changed')
            check(not button(v), 'A refused comment asked for a copy')
            check(not snapshots(t, v) and not strays(t), f'These files stayed: {snapshots(t, v) + strays(t)}')
        room(v)
        ed.quiet(v)
        v.save()
        v.no_card()
        t.wait_annotations(lambda rows: rows[0] == [('Text', 'inside')], 'the kept draft')
    check(not copies(t), 'A copy was made')
    pages_of(original, range(1, 7), t.pdf)
    clean(t, 'a refused and a saved comment', 1)
    t.pdf.unlink()                      # not into the evidence


def no_room_later(t):
    """The room runs out after a first save. The second edit waits in the window and is saved when there is room."""
    big_pdf(t)
    original = drawn(t.pdf), streams(t.pdf)
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'one')
        v.save()
        t.wait_annotations(lambda rows: rows[0] == [('Text', 'one')], 'the first comment')
        v.no_card()
        time.sleep(.3)
        known = sha256(t.pdf)
        room(v, ROOM[t.renderer])
        sv.pdf_comment(v, LATER, 'two', first=False)
        v.save()
        v.no_card()
        wait_for(lambda: ed.notice_showing(v), 'the failed save to be reported', 8)
        v.settle()
        v.snap('failed')
        check(sha256(t.pdf) == known, 'A failed save changed the PDF')
        check(not strays(t), f'A failed save left {strays(t)}')
        check(all(text in v.copy_marks() for text in ('one', 'two')), 'An edit is no longer in the window')
        room(v)
        v.close('Control_L', 'w')
    check(notes(t.pdf) == ['one', 'two'], f'The PDF has {notes(t.pdf)}')
    check(not copies(t), 'A copy was made')
    pages_of(original, range(1, 7), t.pdf)
    clean(t, 'a failed and a repeated save', 2)
    t.pdf.unlink()


def reading(t):
    """Reading, searching and local comments make no snapshot, in a folder or as an open file without a name."""
    private_tmp(t)
    with t.view() as v:
        for _ in range(4):
            v.key('Next')
        v.key('Home')
        v.key('Control_L', 'f')
        v.type('specimen')
        v.settle()
        v.snap('found')
        v.key('Escape')
        v.settle()
        ed.pin(v)
        v.type('local')
        v.save()
        t.wait_comments('local')
        v.no_card()
        v.settle()
        check(not snapshots(t, v) and not strays(t), f'Reading made {snapshots(t, v) + strays(t)}')
    clean(t, 'reading', 0)


def leftovers(t):
    """Editing leaves no private file behind, however the window goes."""
    private_tmp(t)
    with t.view() as v:
        for n, at in enumerate((SECOND, LATER)):
            sv.pdf_comment(v, at, f'edit {n}', first=n == 0)
            v.save()
            t.wait_annotations(lambda rows: len(rows[0]) == n + 1, f'edit {n}')
            v.no_card()
            v.settle()
            t.notes.setdefault('snapshots', []).append(snapshots(t, v))
    clean(t, 'two saves', 1)
    for n, how in enumerate(('a copy', 'Close Anyway', 'a crash'), 2):
        fresh = t.scratch / 'Fresh.pdf'
        rich_pdf(fresh)
        fresh.replace(t.pdf)
        known, data = sha256(t.pdf), unrelated(t)
        with t.view() as v:
            sv.pdf_comment(v, SECOND, 'inside')
            v.save()
            v.no_card()
            time.sleep(.2)
            if how == 'a crash':
                v.app.send_signal(signal.SIGKILL)
                v.app.wait(5)
                continue
            write_into(t, data, known)
            asked(v, how.replace(' ', '-'))
            if how == 'a copy':
                close_into_copy(t, v)
            else:
                cancel(v)
                v.key('Control_L', 'w')
                _, y, left = asked(v, 'anyway')
                v.click(left - 60, y)
                v.wait_exit()
        clean(t, how, n)
    with t.view() as v:                 # the next start may clean up after a crash
        v.settle()
    clean(t, 'a crash and another start', 4)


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
         ('conflict-same-length', same_length_replaced), ('conflict-deleted', deleted), ('conflict-protected', protected),
         ('conflict-own-saves', own_saves), ('conflict-local', local_comments),
         # The open file itself is written into.
         ('conflict-in-place', same_length_in_place), ('conflict-in-place-page', page_in_place),
         ('conflict-appended', appended_in_place), ('conflict-rewritten', rewritten_in_place),
         ('conflict-undisturbed', undisturbed), ('conflict-other-comment', last_comment),
         ('conflict-other-drawing', last_drawing),
         ('conflict-other-form', last_form), ('conflict-other-pages', last_pages),
         ('conflict-draft', refused_draft), ('conflict-draft-same-time', refused_draft_same_time),
         ('conflict-typing', typing), ('conflict-typing-same-time', typing_same_time),
         ('conflict-replaced-first', replaced_first), ('conflict-reading', reading), ('conflict-leftovers', leftovers),
         ('conflict-no-room', no_room), ('conflict-no-room-later', no_room_later)]
