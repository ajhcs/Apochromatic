# Desktop regression runner

Checks PDF comments, geometry, persistence, privacy, highlights, redaction, drawing and Find in any Linux
build of Apochromatic that supports Comment. It uses a fresh private Xvfb display, its own clipboard, a temporary
profile per case and a generated 12-page PDF. It opens no user files.

From the repository root, use a new ledger topic or a topic you already opened for this change.

```bash
python3 -B experiments/lab.py find desktop-regression-runner
python3 -B experiments/lab.py idea my-comment-check "Do local and embedded comments survive the changes?" --from desktop-regression-runner
python3 -B experiments/lab.py test my-comment-check "Desktop comment checks" -- \
  experiments/desktop-comments/run.sh /path/to/Apochromatic
```

Record the outcome with `python3 -B experiments/lab.py result` and verify it with
`python3 -B experiments/lab.py check`. Keep raw evidence local.

Results and evidence go to a new `runs/<time>/` folder, or to `--out NEW_DIR`. The full suite takes
about 25 minutes. `--renderers cpu` halves it. `--only area-outline,redaction` runs named cases, and
`--only geometry`, `editing`, `formats`, `embedded`, `saving`, `conflict`, `pending`, `private` or `find` runs
a group.

## Reading the result

`result.json` has the binary's SHA-256, the renderer actually detected, totals and one row per case
with its message, measurements (`facts`) and evidence folder. Each folder has screenshots, app
output, the PDF and the local review. Failures also have a screenshot and `traceback.txt`.

| Status | Meaning | Exit |
|---|---|---|
| `pass` | Every expectation held | 0 if all pass |
| `app_defect` | The app did something observable that contradicts an expectation | 1 |
| `harness_error` | The runner could not drive or observe the app. Says nothing about the app | 2 |
| `unsupported` | The build does not react to the Comment shortcut | 2 |

Exit 2 wins over 1. Every run first tests its own detectors, including the real shifted WGPU
screenshots in `evidence/controls`, which must be rejected. If that fails nothing else runs.

Both renderers are checked against the intended location before they are compared. WGPU runs on llvmpipe, which is software Vulkan and is reported as such.

The blank-pin check measures the draft before saving. It recognizes both the original 24-point pin
and the compact 16-point icon, checks the tip against the click and predicts the exact location
text in **Copy marks**. The locked-review case checks Unix permissions, holds the review lock
through one save, then releases it and retries without retyping. Both comments must survive a
restart and the original PDF must stay byte-for-byte identical.

The `saving` cases hold or fail `fsync` through a small preloaded library, `apocheck/slowdisk.c`. They show
what the app does while a save is slow or fails. The delay is simulated and says nothing about real disks.
Run `--only failed-pdf-retry,failed-pdf-copy` to fail an embedded comment save and the automatic retry on
Close. Both cases require the two-row dialog before clicking. Retry must write the comment once after the
disk recovers. Save a Copy must work while writes to the original still fail and leave the original intact.
The `failed-journal-retry` and `failed-journal-copy` cases instead fail the recovery note sync
before the PDF can be staged. The tests also check for abandoned notes.
An ambiguous button layout produces a harness error and a `save-choices.png` capture.

The `conflict` cases save the PDF from a second program while the app has edits for it: before a retry, during
`fsync`, with the same length and time, deleted and with a password. They also write into the open file itself: a
note or page text with length and time kept, an appended edit, and a whole other document with as many pages. The
outside version must stay byte for byte. The copy must have the original pages and every edit, saved earlier or
not, and nothing from outside. MuPDF and pypdf have to agree on both. Comments, a drawing, a form entry and a
moved page each get a case as the last edit. `conflict-undisturbed` makes the same edits with no second program, to
test the checks. A write before the first edit begins means that edit is refused and stays in its card. A write while
the comment is typed must still end in a complete copy. The `no-room` cases
simulate a lack of space with a file size limit, not with a full disk. `KEPT` in `conflict.py` lists the
files the app may leave in its profile. Any other file left behind fails `conflict-reading` or `conflict-leftovers`.

The `pending` cases hold the private copy the app makes before the first edit, then let it go, fail it or write into
the PDF meanwhile. A mark that cannot be kept must not appear on the page, and the tool and the message must say
so. Reading has to go on. `destination-changed` types a comment as soon as **Local file** or **In the PDF** is
chosen, and checks the text, where it went and that the other file did not change.

With annotations hidden, embedded pages must match the original exactly. Only the highlighted page of `pdf-append` may
differ, by one level in 255, as it does with a highlight made by PyMuPDF.

"Timed out waiting for one comment card" deserves a look at the failure screenshot before blaming
the app. The detector needs the whole card to lie on the page.

The `private` cases fill the app's folder for private copies of edited PDFs with stale, active, linked and
unrelated files. Only the stale ones the app made may go, with two apps running, after a normal exit and after a
crash. Local drives need no files there, so run these on a pooled drive too, with `APOCHECK_SCRATCH` on it.
`facts.named` is 1 where the app did keep its private copy under a name.

## Dependencies

- Python 3.12 with tkinter, Pillow, NumPy, SciPy, PyMuPDF and pypdf. Set `APOCHECK_PYTHON` to another
  interpreter if needed. The default is the first `python3` on PATH.
- `xvfb-run`, `xwininfo`, `xprop`, `libX11`, `libXtst`, and Mesa's `lvp_icd` for WGPU.
- A C compiler, `cc`, for the `saving`, `conflict` and `pending` cases.
- Optional: `pdftotext` beside the interpreter or on PATH as a third text reader, and `python-job`
  for the memory guard. Both are used when present.
- `APOCHECK_SCRATCH` sets the scratch root. Keep it short, because the app's socket path is limited
  to 107 bytes. The default is `TMPDIR` or `/tmp`.

## Layout

`run.sh` makes the display, `run.py` runs cases and writes results, `apocheck/core.py` drives the
app, `outline.py` measures marks on screen, `readers.py` reads files independently of the app, and
`cases/` holds the checks. A new `cases/NAME.py` with a `CASES` list is picked up automatically.

## Not covered

Hardware GPU, Wayland, window managers, Windows, dark theme, scale factors other than 1, other
languages, rotated, cropped or reordered pages and private text
written outside the profile. Toolbar positions assume the English 1060 by 760 window.
