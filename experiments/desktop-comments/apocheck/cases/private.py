"""The app's folder for private copies of PDFs being edited, `editing` in its data folder.

Opening a PDF clears what a crash left there. Only drives that cannot open a nameless file again, such as a
pooled one, get files there at all, so run these with APOCHECK_SCRATCH on one as well. `notes` in the result
says which it was.
"""
import ctypes
import fcntl
import signal
import stat

from . import conflict as co
from . import editing as ed
from . import saving as sv
from ..core import *

SECOND, THIRD = sv.SECOND, co.THIRD


def ours(folder, number):
    """A name such as the app gives, from a process that is no more."""
    return folder / f'.edit.apochromatic-4194999-{number}.tmp'


def state(path):
    """What must not change about an entry, without following it."""
    s = path.lstat()
    kind = stat.S_IFMT(s.st_mode)
    inside = path.read_bytes() if kind == stat.S_IFREG else os.readlink(path) if kind == stat.S_IFLNK else None
    return s.st_ino, s.st_mode, s.st_uid, s.st_nlink, s.st_mtime_ns, inside


def folder_of(t):
    folder = t.profile / 'Apochromatic-dev' / 'editing'
    folder.mkdir(parents=True, mode=0o750)
    folder.chmod(0o750)
    return folder


def copies_of(folder, known):
    return {p for p in folder.iterdir() if p not in known}


def raised(v):
    """Bring one of several windows to the front."""
    v.x.x.XRaiseWindow.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    v.x.x.XRaiseWindow(v.x.d, v.wid)
    v.x.x.XSetInputFocus(v.x.d, v.wid, 2, 0)
    v.x.flush(.3)
    v.settle()


def comment(t, v, path, at, *texts):
    """One more comment in the PDF, saved."""
    sv.pdf_comment(v, at, texts[-1], first=len(texts) == 1)
    v.settle()      # Ctrl+Enter does nothing until the card has been drawn with its text
    v.save()
    wait_for(lambda: sorted(c for _, c in (t.annotations(path) or [[]])[0]) == sorted(texts), f'{texts} in {path.name}')
    v.no_card()
    v.settle()


def other_people(t):
    """Two running apps, a crash and a normal exit, among files that are not the app's to remove."""
    folder = folder_of(t)
    outside, beyond = t.scratch / 'outside.pdf', t.scratch / 'beyond'
    outside.write_bytes(b'theirs')
    outside.chmod(0o640)
    beyond.mkdir()
    ours(beyond, 1).write_bytes(b'theirs')
    stale = [ours(folder, n) for n in (1, 2)]
    for path in stale:
        path.write_bytes(b'%PDF-' if path == stale[0] else b'')
    ours(folder, 3).symlink_to(outside)
    ours(folder, 4).symlink_to(beyond)
    ours(folder, 5).symlink_to(t.scratch / 'nowhere')
    ours(folder, 6).mkdir()
    ours(ours(folder, 6), 1).write_bytes(b'deep')
    ours(folder, 7).write_bytes(b'in use')
    (folder / 'notes.txt').write_bytes(b'theirs')
    (folder / 'link.pdf').symlink_to(outside)
    (folder / (ours(folder, 1).name + '.bak')).write_bytes(b'theirs')
    known = set(folder.iterdir()) - set(stale)
    watched = [*known, outside, beyond, ours(beyond, 1), ours(ours(folder, 6), 1)]
    before = {p: state(p) for p in watched}
    mode = folder.stat().st_mode

    def intact(when):
        lost = [p.name for p in watched if not os.path.lexists(p)]
        check(not lost, f'After {when} the app had removed {lost}')
        changed = [p.name for p in watched if state(p) != before[p]]
        check(not changed, f'After {when} these had changed: {changed}')
        check(folder.stat().st_mode == mode, f'After {when} the folder had other permissions')

    second = t.scratch / 'Second.pdf'
    shutil.copyfile(t.pdf, second)
    with open(ours(folder, 7), 'rb') as used:
        fcntl.flock(used, fcntl.LOCK_EX | fcntl.LOCK_NB)
        with t.view() as one:
            wait_for(lambda: not any(p.exists() for p in stale), 'old private copies to go')
            intact('opening a PDF')
            comment(t, one, t.pdf, SECOND, 'one')
            first = copies_of(folder, known)
            t.notes['named'] = len(first)
            check(len(first) <= 1, f'One PDF has {len(first)} private copies')
            for path in first:
                check(stat.S_IMODE(path.lstat().st_mode) == 0o600, 'Others may read the private copy')
            # Another process on the same profile, as from another session.
            (t.scratch / 'r').mkdir(mode=0o700)
            t.env = dict(XDG_RUNTIME_DIR=str(t.scratch / 'r'))
            with t.view(second) as two:
                check(two.app.pid != one.app.pid, 'One process has both windows')
                check(first <= copies_of(folder, known), "A second window took the first one's private copy")
                comment(t, two, second, SECOND, 'two')
                both = copies_of(folder, known)
                check(first <= both and len(both) == 2 * len(first), f'{len(both)} private copies for two PDFs')
                raised(one)
                comment(t, one, t.pdf, THIRD, 'one', 'more')
                raised(two)
                two.close('Control_L', 'w')
            check(copies_of(folder, known) == first, 'A normal exit left its private copy or took another')
            intact('a normal exit')
            raised(one)
            one.app.send_signal(signal.SIGKILL)
            one.app.wait(5)
        check(copies_of(folder, known) == first, 'The crash left no private copy to clear')
        t.env = {}
        with t.view() as v:
            wait_for(lambda: not copies_of(folder, known), 'what the crash left to go')
            check(sorted(c for _, c in t.annotations()[0]) == ['more', 'one'], 'The crash lost a saved comment')
            v.settle()
        intact('a crash and another start')
        check(not copies_of(folder, known), 'Something stayed')
    check(co.notes(t.pdf) == ['more', 'one'], f'The PDF has {co.notes(t.pdf)}')
    check(co.notes(second) == ['two'], f'The second PDF has {co.notes(second)}')


def pipe(t):
    """A pipe under a name like the app's must not hold up a PDF, since opening one waits for a writer."""
    path = ours(folder_of(t), 1)
    os.mkfifo(path)
    before = state(path)
    v = Viewer(t.x, t.binary, t.pdf, t.profile, t.renderer, t.evidence / 'window-1.log', t.evidence)
    try:
        try:
            v.start()
        except HarnessError as error:
            check(not v.running(), f'The PDF never appeared beside a pipe: {error}')
            raise
        t.detected.append(v.renderer)
        comment(t, v, t.pdf, SECOND, 'one')
        v.close('Control_L', 'w')
    finally:
        v.kill()
    check(state(path) == before, 'The pipe changed')


def linked_folder(t):
    """A link in place of the folder is not followed. Editing goes on where the drive needs no such folder."""
    folder = folder_of(t)
    folder.rmdir()
    beyond = t.scratch / 'beyond'
    beyond.mkdir()
    ours(beyond, 1).write_bytes(b'theirs')
    before = state(ours(beyond, 1))
    folder.symlink_to(beyond)
    known = sha256(t.pdf)
    with t.view() as v:
        sv.pdf_comment(v, SECOND, 'one')
        v.save()
        wait_for(lambda: sha256(t.pdf) != known or ed.notice_showing(v), 'a save or a refusal')
        refused = sha256(t.pdf) == known
        t.notes['refused'] = refused
        v.snap('refused' if refused else 'saved')
        check(os.path.lexists(ours(beyond, 1)), 'A file behind the link was removed')
        check(state(ours(beyond, 1)) == before and len(list(beyond.iterdir())) == 1, 'The folder behind the link changed')
        if refused:
            v.kill()
    check(co.notes(t.pdf) == ([] if refused else ['one']), f'The PDF has {co.notes(t.pdf)}')


CASES = [('private-files', other_people), ('private-pipe', pipe), ('private-link', linked_folder)]
