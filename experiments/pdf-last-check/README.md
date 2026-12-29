# When a second editor saves just before replacement

This Linux experiment checks which edits survive in the PDF. It holds the app at two points in an embedded comment save. At each point the second writer either replaces the PDF with another file or changes the open file in place. Each case uses a fresh generated 12-page document on a private display.

| Case | Where the app waits | What must survive |
| --- | --- | --- |
| `before-check` | While syncing the staged file, before the last version check | The outside edit in the PDF and our edit in a copy |
| `after-check` | Immediately before installing the staged PDF | The same two edits in the same places |
| `before-check-in-place` | During the staged file sync | The outside change in the PDF and the original note plus our edit in a copy |
| `after-check-in-place` | Immediately before installing the staged PDF | The same three notes in the same places |

The in-place writer changes `earlier` to `outside` and verifies that the inode, size and modification time stayed the same. The second writer reads the file back before releasing the app. The test checks the SHA-256 of that version, reads the comments with PyMuPDF and pypdf, checks Cancel and Copy marks, and saves the draft as a copy on close. Each case keeps the PDFs and a screenshot. The runner records an overwrite from the file contents. Failure to see a dialog with the outside file still intact is inconclusive.

The late cases hold only the first attempt to install the staged file at the exact PDF path. The control uses a temporary file beside the PDF. With a private staging directory, the expected source is `writing` during sync and `new` during exchange. Each case records the operation and relative stage path in `result.json` under `facts`. The late cases also record the destination and `install_errno`. A zero means the call succeeded. For example, 22 means the filesystem returned `EINVAL` and the app had to handle the rejected exchange. Subsequent rollback or fallback operations run freely. A missed hold or unexpected source is a harness error.

## Run

Use the [desktop suite's dependencies](../desktop-comments/README.md) and a new evidence directory outside the checkout. Select the filesystem under test with `APOCHECK_SCRATCH`. Use an existing short scratch path for the app's socket. Set `APOCHECK_PYTHON` if the desktop packages are in a separate Python environment.

```bash
python3 -B experiments/lab.py find pdf-last-check
python3 -B experiments/lab.py idea my-save-check "Does the second editor's version survive the final rename?" --from pdf-last-check
python3 -B experiments/lab.py test my-save-check "Two save timings on CPU and software WGPU" -- \
  python3 -B experiments/pdf-last-check/run.py /path/to/Apochromatic --out /path/to/new-results
```

The default run covers four cases on each of CPU and software WGPU. Use `experiments/lab.py result` to record the outcome and `experiments/lab.py check` to validate the ledger. The runner uses a temporary copy of the desktop driver and extends its simulated disk for this experiment only. It intercepts `rename` on the original build and `renameat2` with `RENAME_EXCHANGE` on the exchange build. It returns 0 for a clean pass, 1 for an observed defect and 2 for an incomplete run. If the save implementation changes system calls, the test must first demonstrate that it can still stop the app at the intended operation.

The timing is deliberate. This test establishes whether an overwrite can happen. It cannot estimate its frequency. Results from the two renderers describe the same file operation.

## Observations on Linux before adding the in-place desktop cases

The application source at `5ac7dbb` produced release-profile binary SHA-256 `1d85e311909cbf00a20feb93bdd091520998556dc4aca802d94ed406e9cd6fcf`. The earlier `5603f3c` control was `245ae069048de8648818a9d0e3b1265e7f4195f3195abfda88ece1b39ee77956`.

Both builds gave the same result on ext4 with 1060 × 760 Xvfb windows. Each of the four combinations of build and renderer ran once per timing. CPU used tiny-skia and WGPU used Vulkan llvmpipe. The runner reported no harness errors.

| Intervention | Outcome on both builds and both renderers |
| --- | --- |
| Before the final check | The PDF matched the outside version byte for byte. Cancel kept the draft and Save a Copy preserved it separately. |
| After the final check | Only the inside comment remained. No sibling matched the outside version. |

A separate Linux store test on `5ac7dbb` used the [existing step hook](../../crates/apochromatic-store/src/atomic.rs) in `Original::replace_while`. With equal-length `opened`, `theirs` and `inside` byte strings, both replacement by rename and an in-place write at `Step::Staged` returned a conflict and kept `theirs`. Both at `Step::Checked` returned success and left only `inside`. The desktop cases in this original run exercised replacement by rename in the unmodified executable.
