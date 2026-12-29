"""An outside save during fsync or immediately before installing the PDF."""
from functools import partial
from pathlib import Path
import re
import shutil

from ..core import HarnessError, check, sha256, wait_for
from . import conflict, editing, saving


def held_stage(t, disk, late):
    lines = (disk.folder / 'log').read_text().splitlines()
    operation, _, source = lines[0].partition(' ')
    if late:
        if operation not in ('rename', 'renameat2(RENAME_EXCHANGE)') or lines[1:] != [f'held {t.pdf} (install)']:
            raise HarnessError(f'Unexpected replacement operation: {lines}')
        t.notes['destination'] = t.pdf.name
    elif operation != 'held' or len(lines) != 1:
        raise HarnessError(f'Unexpected sync operation: {lines}')
    stage = Path(source)
    # The control writes a single sibling. In a private transaction directory
    # the file is "writing" at fsync and "new" at the exchange.
    sibling = stage.parent if stage.name == ('new' if late else 'writing') else stage
    if not (sibling.parent.samefile(t.pdf.parent) and stage.is_file()
            and re.fullmatch(rf'\.{re.escape(t.pdf.name)}\.apochromatic-[0-9]+-[0-9]+\.tmp', sibling.name)):
        raise HarnessError(f'Hold missed the staged PDF: {lines}')
    t.notes.update(operation=operation if late else 'fsync', stage=str(stage.relative_to(sibling.parent)))


def intervene(t, *, late, in_place=False):
    disk = saving.Disk(t)
    if in_place:
        conflict.noted(t)
    known = sha256(t.pdf)
    with t.view() as v:
        saving.pdf_comment(v, conflict.SECOND if in_place else editing.PIN, 'inside')
        disk.hold('=' + str(t.pdf) + ' (install)' if late else saving.DOCUMENT)
        v.save()
        try:
            disk.wait_held()
            held_stage(t, disk, late)
            if sha256(t.pdf) != known:
                raise HarnessError('The original changed before the outside save')
            if in_place:
                data = conflict.same_length_edit(t.pdf.read_bytes(), (b'(earlier)', b'(outside)'))
                external = conflict.write_into(t, data, known, keep_time=True)
            else:
                external = conflict.outside(t)
            outside = conflict.notes(t.pdf)
            if outside != ['outside'] or sha256(t.pdf) != external:
                raise HarnessError('Cannot verify the outside edit before releasing the hold')
            t.notes.update(outside_sha256=external, outside_notes=outside)
        finally:
            disk.release()
        wait_for(lambda: disk.log('released'), 'the held write to resume', error=HarnessError)
        if late:
            wait_for(lambda: disk.log('install_errno'), 'the installation result', error=HarnessError)
            lines = (disk.folder / 'log').read_text().splitlines()
            t.notes['install_errno'] = int(next(s.split()[1] for s in lines if s.startswith('install_errno ')))

        # Allow time for a writer to put the other version back. A missed dialog
        # alone cannot establish an overwrite. Check the saved bytes first.
        try:
            wait_for(lambda: conflict.button(v), 'a conflict dialog', error=HarnessError)
        except HarnessError:
            check(t.pdf.exists(), 'The original file went missing')
            if sha256(t.pdf) == external:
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
        conflict.left_alone(t, external)
        check(not conflict.copies(t), 'Cancel made an unsolicited copy')
        v.key('Control_L', 'q')
        v.click(*conflict.asked(v, 'copy')[:2])
        v.wait_exit()
    conflict.left_alone(t, external)
    expected = ['earlier', 'inside'] if in_place else ['inside']
    copy = conflict.one_copy(t, *expected)
    check(conflict.copies(t) == [copy], 'Closing produced multiple copies')
    conflict.no_leftovers(t)


CASES = [
    ('before-check', partial(intervene, late=False)),
    ('after-check', partial(intervene, late=True)),
    ('before-check-in-place', partial(intervene, late=False, in_place=True)),
    ('after-check-in-place', partial(intervene, late=True, in_place=True)),
]
