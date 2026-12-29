"""An outside save during fsync or immediately before the final PDF rename."""
from functools import partial
import shutil

from ..core import HarnessError, check, sha256, wait_for
from . import conflict, editing, saving


def intervene(t, *, late):
    disk = saving.Disk(t)
    with t.view() as v:
        saving.pdf_comment(v, editing.PIN, 'inside')
        disk.hold('=' + str(t.pdf) + ' (rename)' if late else saving.DOCUMENT)
        v.save()
        disk.wait_held()
        try:
            external = conflict.outside(t)
            t.notes.update(outside_sha256=external, outside_notes=conflict.notes(t.pdf))
        finally:
            disk.release()
        wait_for(lambda: disk.log('released'), 'the held write to resume', error=HarnessError)

        # Allow time for a writer to put the other version back. A missed dialog
        # alone cannot establish an overwrite. Check the saved bytes first.
        try:
            wait_for(lambda: conflict.button(v), 'a conflict dialog', error=HarnessError)
        except HarnessError:
            if not t.pdf.exists() or sha256(t.pdf) == external:
                raise
        v.settle()
        v.snap('after-save')
        shutil.copyfile(t.pdf, t.evidence / 'After.pdf')
        t.notes.update(final_sha256=sha256(t.pdf), final_notes=conflict.notes(t.pdf),
                       conflict=bool(conflict.button(v)),
                       preserved=[p.name for p in t.pdf.parent.iterdir() if p.is_file() and sha256(p) == external])
        conflict.left_alone(t, external)
        conflict.no_leftovers(t)
        conflict.cancel(v)
        check('inside' in v.copy_marks(), 'The unsaved edit disappeared on Cancel')
        v.key('Control_L', 'q')
        v.click(*conflict.asked(v, 'copy')[:2])
        v.wait_exit()
    conflict.left_alone(t, external)
    conflict.one_copy(t, 'inside')
    conflict.no_leftovers(t)


CASES = [
    ('before-check', partial(intervene, late=False)),
    ('after-check', partial(intervene, late=True)),
]
