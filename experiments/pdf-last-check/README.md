# When a second editor saves just before replacement

This Linux experiment checks which edits survive in the PDF. It holds the app at two points in an embedded comment save. A second writer adds a comment to the same page and replaces the PDF while the app waits. Each run uses a fresh generated 12-page document and a private display.

| Case | Where the app waits | What must survive |
| --- | --- | --- |
| `before-check` | While syncing the staged file, before the last version check | The outside edit in the PDF and our edit in a copy |
| `after-check` | At the final rename, after the last version check | The same two edits in the same places |

The second writer reads the file back before releasing the app. The test checks the SHA-256 of that version, reads the comments with PyMuPDF and pypdf, checks Cancel and Copy marks, and saves the draft as a copy on close. Each case keeps the PDFs and a screenshot. The runner records an overwrite from the file contents. Failure to see a dialog with the outside file still intact is inconclusive.

## Run

Use the [desktop suite's dependencies](../desktop-comments/README.md) and a new evidence directory outside the checkout. Select the filesystem under test with `APOCHECK_SCRATCH`. Use an existing short scratch path for the app's socket. Set `APOCHECK_PYTHON` if the desktop packages are in a separate Python environment.

```bash
python3 -B experiments/lab.py find pdf-last-check
python3 -B experiments/lab.py idea my-save-check "Does the second editor's version survive the final rename?" --from pdf-last-check
python3 -B experiments/lab.py test my-save-check "Two save timings on CPU and software WGPU" -- \
  python3 -B experiments/pdf-last-check/run.py /path/to/Apochromatic --out /path/to/new-results
```

Use `experiments/lab.py result` to record the outcome and `experiments/lab.py check` to validate the ledger. The runner uses a temporary copy of the desktop driver and extends its simulated disk for this experiment only. It returns 0 for a clean pass, 1 for an observed defect and 2 for an incomplete run. If the save implementation changes system calls, the test must first demonstrate that it can still stop the app at the intended operation.

The timing is deliberate. This test establishes whether an overwrite can happen. It cannot estimate its frequency. Results from the two renderers describe the same file operation.
