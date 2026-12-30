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

## Checking the replacement fix

Tested on Linux x86-64 with generated PDFs on local ext4 and on a mergerfs mount. Each release-profile build used a development profile for application data. All desktop cases ran at 1060 × 760 under Xvfb on CPU (tiny-skia) and software WGPU (Vulkan llvmpipe).

| Application source | Binary SHA-256 |
| --- | --- |
| Earlier `5ac7dbb` | `1d85e311909cbf00a20feb93bdd091520998556dc4aca802d94ed406e9cd6fcf` |
| First fix `fe4b9a7` | `4326762ada63320356e34225038a423f0ebf07bcb3d5ba72df9f958a8686edff` |
| Follow-up `3fbd4de` | `c55e5e943bda43955ca7ccbcdb7a0685819499533e9a0752e78ce3ce936fe415` |

With the four cases above, the earlier executable passed all four early interventions on ext4 and overwrote the other editor's version in all four late ones. The follow-up passed all eight cases on each mount. The late cases saw exchange succeed on ext4 and return `EINVAL` on mergerfs. On the pooled drive the app moves the PDF aside and installs into a free name. If neither exchange, non-replacing rename nor a hard link is available, the app refuses the save before displacing the original.

The [Linux store tests](../../crates/apochromatic-store/src/linux_save_test.rs) also interrupt a child while staging, installing and restoring, including a gap where both versions have identical contents. One test pauses startup recovery with the document name temporarily empty. Opening the same PDF waits for its name, while an unrelated PDF can still open. Two sets of 200 races on the follow-up lost no completed outside write. A writer that continues writing to an old open descriptor after replacement is outside this test. The interruptions model process termination. Power loss remains untested.

A separate [desktop case](../desktop-comments/apocheck/cases/conflict.py) caught a regression on both renderers in `fe4b9a7`. A directory sync failed after installation, and closing the window mistook the app's write for somebody else's. The follow-up remembers the installed version even when syncing fails. An actual intervening edit must still prevent a retry from replacing it.

### Linux CPU measurements

With a fresh temporary profile for each launch and both files cached, the two builds alternated order across 24 pairs per PDF. The timer ran from launch to the first complete pages. RSS was sampled after the window settled.

| Generated document | Earlier median | Follow-up median | Earlier RSS | Follow-up RSS |
| --- | ---: | ---: | ---: | ---: |
| 12 text pages, 5,368 bytes | 17.25 ms | 17.60 ms | 42.90 MiB | 42.95 MiB |
| 100 pages with images, 209,739,894 bytes | 18.65 ms | 19.10 ms | 48.90 MiB | 49.15 MiB |

In four further launches per size and build, two embedded comments were saved and checked in independent readers. The large document's median first and second save times were 2.091 and 1.897 s earlier, 2.112 and 1.981 s on the follow-up. This includes the autosave delay. CPU time for those saves was 360 and 325 ms earlier, 425 and 340 ms on the follow-up. Median peak RSS was about 507 MiB on both. The small sample gives a rough cost on this host. It does not measure long reading or predict other formats.

### Regression checks on the follow-up

The full [desktop suite](../desktop-comments/README.md) passed 87 cases on each renderer. Both now close correctly after the folder-sync failure. All 19 geometry comparisons agreed. On mergerfs, 16 additional runs passed across the two renderers with `--only private,conflict-own-saves,failed-pdf-copy,failed-pdf-retry,failed-journal-copy,failed-journal-retry`. These cover interrupted writes and private-file handling on that filesystem. The timing cases above ran separately.

The Linux workspace passed 1,301 tests with 10 ignored. The four vendor crates passed 337. The 67 store checks are included in the workspace count and also ran separately with temporary folders on both drives. The render corpus of 21 files was required. Formatting, strict Clippy, the experiment ledger and the list of Flatpak dependencies passed. The Windows storage code and recovery driver passed cross-target Clippy. [Native Windows checks](../windows-recovery/JOURNAL-CHECKS.md) remain outstanding.
