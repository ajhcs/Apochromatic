"""What is written where: local reviews, PDF annotations, highlights and redaction.

Files are judged by readers.py, never by the app itself.
"""
from .. import readers
from ..core import *

COMMENT = (806, 22)            # toolbar button
NOTE = 'zebra memo'            # shares no word with the document or the app
WORD = (454, 277)              # over "specimen" on page 1 without the markup bar


def clean(problems, what):
    check(not problems, f'{what}: ' + '; '.join(problems[:4]) + (f' and {len(problems) - 4} more' if problems[4:] else ''))


def text_intact(t):
    problems, t.notes['text_readers'] = readers.text_problems(t.pdf, [sentence(i) for i in range(1, PAGES + 1)])
    clean(problems, 'Page text')


def prepare(t):
    """Word positions, and proof that the scanners can see this document's text."""
    problems, _ = readers.text_problems(t.pdf, [sentence(i) for i in range(1, PAGES + 1)])
    found = readers.terms_in_pdf(t.pdf.read_bytes())
    missing = {*readers.WORDS, *readers.numbers(PAGES)} - set(found)
    if problems or missing:
        raise HarnessError(f'The generated PDF cannot be verified: {problems[:2]} {sorted(missing)}')
    return readers.word_boxes(t.pdf)


def select_all(v):
    before = pixels(v.grab())
    v.key('Control_L', 'a')
    wait_for(lambda: tinted(v, before), 'the selection to show')


def tinted(v, before):
    """The sentence on page 1 changed, as when selected."""
    return (np.abs(pixels(v.grab()) - before).max(2)[255:340, 140:830] > 8).mean() > .3


def select_word(v):
    before = pixels(v.grab())
    v.click(*WORD, count=2)
    wait_for(lambda: (np.abs(pixels(v.grab()) - before).max(2)[255:300, 400:520] > 8).mean() > .3,
             'the word selection to show')


def compose(v, note, destination=None, label=None):
    """Comment on the selection. Name a destination in a window's first comment only."""
    v.click(*COMMENT)
    v.choose(destination) if destination else v.card()
    v.type(note)
    if label:
        v.snap(label)
    v.save()
    v.no_card(12)


def specimen(words):
    return [w for w in words[0] if w[0] == 'specimen']


def wait_total(t, n, what=''):
    return t.wait_annotations(lambda rows: sum(map(len, rows)) == n, f'{n} annotations in the PDF{what}', 12)


# ---------------------------------------------------------------- cases

def swept(t, when, secret=NOTE, allowed=None):
    """Search the profile and the app's own output."""
    names = [str(t.pdf), str(t.pdf.resolve()), t.pdf.name]
    problems, files = readers.sweep(t.profile, secret, t.review_files() if allowed is None else allowed, names)
    for log in sorted(t.evidence.glob('window-*.log')):
        text = re.sub(r'^\s*[\d.]+ ms', '', log.read_text(errors='replace'), flags=re.M)    # trace times
        for name in names:
            text = text.replace(name, '')
        words = [w for w in readers.WORDS if w != 'review']
        if (found := readers.terms_in(text, PAGES, words)) or secret in text:
            problems.append(f'app output {log.name}: {sorted(found) or "the note"}')
    own = [f for f in files if not f['file'].startswith('mesa_shader_cache/')]      # the driver's, searched too
    t.notes.setdefault('profile', {})[when] = dict(files=own, shader_cache_files=len(files) - len(own))
    clean(problems, f'Private text outside the review file, {when}')


def local_privacy(t):
    words = prepare(t)
    old = os.umask(0o022)       # the usual one, as run.sh's would hide a lax file mode
    try:
        with t.view() as v:
            select_word(v)
            compose(v, NOTE, 'local', 'word-draft')
            t.wait_comments(NOTE)
            t.unchanged()
            one = [(0, 'text', NOTE)]
            clean(readers.review_problems(t.review_files()[0].read_text(), one), 'Local review of a word')
            problem = readers.target_problem(readers.review_quads(t.comments()[0]), specimen(words))
            check(not problem, f'The word target {problem}')
            swept(t, 'after the word')

            select_all(v)
            compose(v, NOTE + ' two', label='all-draft')
            t.wait_comments(NOTE, *[NOTE + ' two'] * PAGES)
            t.unchanged()
            v.settle()
            v.snap('posted')
            swept(t, 'after all pages')
        every = one + [(i, 'text', NOTE + ' two') for i in range(PAGES)]

        def stored():
            clean(readers.review_problems(t.review_files()[0].read_text(), every), 'Local review')
            for c in t.comments():
                target = specimen(words) if c['contents'] == NOTE else words[c['page']]
                problem = readers.target_problem(readers.review_quads(c), target)
                check(not problem, f'The target on page {c["page"] + 1} {problem}')
        stored()
        t.unchanged()
        swept(t, 'after closing')
        with t.view() as v:
            # Nothing on screen says the file was read, but the clipboard does.
            check(v.copy_marks().count('Change: ' + NOTE) == PAGES + 1, 'Not all local comments came back')
        stored()
        t.unchanged()
        swept(t, 'after reopening')
    finally:
        os.umask(old)
    file, = t.review_files()
    modes = [p.stat().st_mode & 0o777 for p in (file, file.parent)]
    t.notes['modes'] = dict(review=oct(modes[0]), folder=oct(modes[1]), umask='0o22')
    check(not modes[0] & 0o077 or not modes[1] & 0o077,
          f'Other users can read the local review: file {modes[0]:o} in folder {modes[1]:o}')


def pdf_comments(t):
    words = prepare(t)
    every = [[(NOTE, row)] for row in words]
    marks = [(i, sentence(i), NOTE) for i in range(1, PAGES + 1)]

    def written():
        wait_total(t, PAGES)
        clean(readers.annotation_problems(t.pdf, every), 'Comments in the PDF')
        text_intact(t)
        check(not t.review_files(), 'A local review was made for a comment in the PDF')

    with t.view() as v:
        select_all(v)
        compose(v, NOTE, 'pdf', 'draft')
        written()
        v.settle()
        v.snap('posted')
        first = v.copy_marks()
        clean(readers.marks_problems(first, marks), 'Copy marks')
        v.undo()
        wait_total(t, 0, ' after one undo')
        text_intact(t)
        v.redo()
        written()
    written()
    with t.view() as v:
        again = v.copy_marks()
        (t.evidence / 'marks.txt').write_text(first)
        (t.evidence / 'marks-reopened.txt').write_text(again)
        check(again == first, 'Copy marks differs after reopening')
        v.snap('reopened')
    written()


def pdf_word(t):
    words = prepare(t)
    want = [[(NOTE, specimen(words))]] + [[] for _ in range(PAGES - 1)]
    with t.view() as v:
        select_word(v)
        compose(v, NOTE, 'pdf', 'draft')
        wait_total(t, 1)
        first = v.copy_marks()
        clean(readers.marks_problems(first, [(1, 'specimen', NOTE)]), 'Copy marks')
    with t.view() as v:
        check(v.copy_marks() == first, 'Copy marks differs after reopening')
        v.snap('reopened')
    clean(readers.annotation_problems(t.pdf, want), 'Comment in the PDF')
    text_intact(t)
    check(not t.review_files(), 'A local review was made for a comment in the PDF')


def mixed(t):
    words = prepare(t)
    secret, public = 'quiet walrus', 'loud giraffe'
    want = [[(public, specimen(words))]] + [[] for _ in range(PAGES - 1)]

    def apart():
        clean(readers.annotation_problems(t.pdf, want), 'Comment in the PDF')
        text_intact(t)
        data = t.pdf.read_bytes()
        if not readers.phrase_in_pdf(data, public):
            raise HarnessError('The scanner cannot find the note known to be in the PDF')
        clean(readers.phrase_in_pdf(data, secret), 'The local note is in the PDF')
        clean(readers.review_problems(t.review_files()[0].read_text(), [(0, 'area', secret)]), 'Local review')

    def both(text):
        check(text.count(secret) == 1 and text.count(public) == 1, f'Copy marks lacks a comment: {text[:300]!r}')
        return text

    with t.view() as v:
        v.comment_tool()
        v.drag(395, 380, 525, 440)
        v.choose('local')
        v.type(secret)
        v.save()
        t.wait_comments(secret)
        v.no_card()
        t.unchanged()
    with t.view() as v:
        select_word(v)
        compose(v, public, 'pdf', 'pdf-draft')
        wait_total(t, 1)
        first = both(v.copy_marks())
        v.settle()
        v.snap('both')
    apart()
    with t.view() as v:
        check(both(v.copy_marks()) == first, 'Copy marks differs after reopening')
        v.snap('reopened')
    apart()


def outside_text(v, before):
    """Share of the page away from the sentence that changed. An editor of any size would show."""
    changed = np.abs(pixels(v.grab()) - before).max(2)[90:690, 20:1040] > 8
    changed[200:255] = False
    return changed.mean()


def highlights(t):
    words = prepare(t)
    every = [[(sentence(i), row)] for i, row in enumerate(words, 1)]
    marks = [(i, sentence(i), None) for i in range(1, PAGES + 1)]

    def written():
        wait_total(t, PAGES)
        clean(readers.annotation_problems(t.pdf, every), 'Highlights')
        text_intact(t)

    with t.view() as v:
        v.key('Control_L', 'Shift_L', 'a')
        v.settle()
        before = pixels(v.snap('markup'))
        select_all(v)
        v.click(165, 65)
        v.settle()
        v.snap('mark-menu')
        v.click(203, 107)
        v.settle()
        v.snap('highlight-menu')
        v.click(204, 194)

        def saved():
            check(not find_cards(v.grab()), 'A highlight opened a comment card')
            return sum(map(len, t.annotations() or [])) == PAGES
        wait_for(saved, '12 highlights in the PDF', 12, detail=lambda: f'have {str(t.annotations())[:200]}')
        v.settle()
        v.snap('highlighted')
        check(outside_text(v, before) < .002, 'Something opened over the page after highlighting')
        written()
        first = v.copy_marks()
        clean(readers.marks_problems(first, marks), 'Copy marks')
        v.undo()
        wait_total(t, PAGES - 1, ' after one undo')
        v.redo()
        written()
    written()
    with t.view() as v:
        v.snap('reopened')
        check(not find_cards(v.grab()), 'Reopening showed a comment card')
        check(v.copy_marks() == first, 'Copy marks differs after reopening')
        # The same detector does see a card when there is one.
        v.key('Control_L', 'a')
        v.settle()
        v.click(*COMMENT)
        v.card()
        v.key('Escape')
        v.no_card()
    written()
    check(not t.review_files(), 'A highlight made a local review')


def redaction(t):
    prepare(t)

    def intact(what):
        problems, _ = readers.text_problems(t.pdf, [sentence(i) for i in range(1, PAGES + 1)])
        clean(problems, what)

    def gone(when):
        problems, t.notes['text_readers'] = readers.text_problems(t.pdf, [''] * PAGES)
        clean(problems, f'Redacted text can be read {when}')
        found = readers.terms_in_pdf(t.pdf.read_bytes())
        clean([f'{k} in {v[0]}' for k, v in sorted(found.items())], f'Redacted words are left in the file {when}')
        for name, read in (('PyMuPDF', readers.mupdf_annotations), ('pypdf', readers.pypdf_annotations)):
            left = sum(map(len, read(t.pdf)))
            check(not left, f'{name} finds {left} annotations {when}')

    with t.view() as v:
        v.key('Control_L', 'Shift_L', 'a')
        v.settle()
        select_all(v)
        v.click(413, 65)
        # The marks are saved by themselves, so the file holds them but still all text.
        t.wait_annotations(lambda rows: [[a[0] for a in r] for r in rows] == [['Redact']] * PAGES,
                           'a redaction mark on each page', 12)
        intact('Marking for redaction changed the text')
        v.settle()
        v.snap('marked')
        marked = sha256(t.pdf)
        before = pixels(v.grab())
        v.click(462, 64)
        wait_for(lambda: (np.abs(pixels(v.grab()) - before).max(2) > 8).mean() > .5, 'the confirmation dialog')
        v.settle()
        v.snap('dialog')
        # A kept copy of the original makes the sweep after applying a real test.
        t.notes['versions_before'] = sorted(p.name for p in t.profile.rglob('*.pdf'))
        check(sha256(t.pdf) == marked, 'The PDF changed before redaction was confirmed')
        intact('Text was destroyed before redaction was confirmed')
        v.click(690, 475)
        t.wait_annotations(lambda rows: not any(rows), 'the redactions to be applied and saved', 12)
        v.settle()
        v.snap('applied')
        gone('after applying')
    gone('after closing')
    # The app promises that no earlier version survives a redaction either.
    swept(t, 'after redaction', allowed=[])
    with t.view() as v:
        v.settle()
        v.snap('reopened')
    gone('after reopening')
    swept(t, 'after reopening', allowed=[])


CASES = [('local-privacy', local_privacy), ('pdf-comments', pdf_comments), ('pdf-word', pdf_word),
         ('mixed', mixed), ('highlights', highlights), ('redaction', redaction)]
